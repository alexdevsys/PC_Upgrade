//! One-directory listers for the scanner (WINDOWS_APIS §12). Read-only.
//!
//! - [`HandleLister`] (option B, the default): opens the directory and reads it
//!   in 64 KiB batches with `GetFileInformationByHandleEx(FileIdExtdDirectoryInfo)`,
//!   which also gives the size on disk and the file id (hard links counted once).
//!   Falls back to `FileFullDirectoryInfo` (no ids) on file systems without it.
//! - [`FindLister`] (option A): `FindFirstFileExW` with `FindExInfoBasic` and
//!   `FIND_FIRST_EX_LARGE_FETCH`. Logical size only. Kept for the measurement (ADR-019).
//!
//! Paths get the `\\?\` prefix (no MAX_PATH limit). Reparse points are reported,
//! never followed (the scanner decides).

use std::cell::RefCell;
use std::mem::offset_of;

use pcu_core::SysError;
use pcu_core::disk::{DirEntry, DirLister};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES,
    ERROR_NOT_SUPPORTED, ERROR_PATH_NOT_FOUND, HANDLE,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FULL_DIR_INFO, FILE_ID_EXTD_DIR_INFO, FILE_INFO_BY_HANDLE_CLASS, FILE_LIST_DIRECTORY, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FIND_FIRST_EX_LARGE_FETCH, FileFullDirectoryInfo, FileIdExtdDirectoryInfo,
    FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW, GetFileInformationByHandleEx,
    OPEN_EXISTING, WIN32_FIND_DATAW,
};
use windows::core::PCWSTR;

/// 64 KiB, 8-byte aligned (the records are aligned on 8 bytes).
const BUF_WORDS: usize = 8 * 1024;

thread_local! {
    static BUF: RefCell<Vec<u64>> = RefCell::new(vec![0; BUF_WORDS]);
}

fn map_err(e: &windows::core::Error, context: &'static str) -> SysError {
    let code = e.code();
    if code == ERROR_ACCESS_DENIED.to_hresult() {
        SysError::AccessDenied
    } else if code == ERROR_FILE_NOT_FOUND.to_hresult() || code == ERROR_PATH_NOT_FOUND.to_hresult() {
        SysError::NotFound
    } else {
        SysError::Other { code: i64::from(code.0), context }
    }
}

/// `C:\x` → `\\?\C:\x` plus a NUL; `suffix` is appended first (e.g. `*`).
fn long_path(path: &str, suffix: &str) -> Vec<u16> {
    let mut s = String::with_capacity(path.len() + 8);
    if !path.starts_with(r"\\") {
        s.push_str(r"\\?\");
    }
    s.push_str(path);
    if !suffix.is_empty() {
        if !s.ends_with('\\') {
            s.push('\\');
        }
        s.push_str(suffix);
    }
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Decodes UTF-16 into a reused buffer (no allocation per entry).
fn decode_into(out: &mut String, units: &[u16]) {
    out.clear();
    out.extend(char::decode_utf16(units.iter().copied()).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)));
}

fn is_dot(units: &[u16]) -> bool {
    matches!(units, [0x2e] | [0x2e, 0x2e])
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: opened by a successful CreateFileW and closed exactly once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Option B: batched handle-based enumeration with size on disk and file ids.
#[derive(Debug, Default, Clone, Copy)]
pub struct HandleLister;

impl DirLister for HandleLister {
    fn list(&self, path: &str, visit: &mut dyn FnMut(&DirEntry<'_>)) -> Result<(), SysError> {
        let wide = long_path(path, "");
        // SAFETY: NUL-terminated path; FILE_LIST_DIRECTORY is read access to the
        // listing only. Sharing everything so no other program is blocked.
        let handle = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                None,
            )
        }
        .map_err(|e| map_err(&e, "CreateFileW"))?;
        let handle = Handle(handle);
        BUF.with_borrow_mut(|buf| read_all(&handle, buf, visit))
    }

    fn reports_allocation(&self) -> bool {
        true
    }
}

fn read_all(handle: &Handle, buf: &mut [u64], visit: &mut dyn FnMut(&DirEntry<'_>)) -> Result<(), SysError> {
    let mut class: FILE_INFO_BY_HANDLE_CLASS = FileIdExtdDirectoryInfo;
    let mut first = true;
    let mut name = String::new();
    let bytes_len = size_of_val(buf);
    loop {
        // SAFETY: `buf` is writable for `bytes_len` bytes and 8-byte aligned.
        let rc = unsafe {
            GetFileInformationByHandleEx(
                handle.0,
                class,
                buf.as_mut_ptr().cast(),
                u32::try_from(bytes_len).unwrap_or(0),
            )
        };
        if let Err(e) = rc {
            let code = e.code();
            if code == ERROR_NO_MORE_FILES.to_hresult() {
                return Ok(());
            }
            // FAT/exFAT and some network file systems lack the extended class.
            if first
                && class == FileIdExtdDirectoryInfo
                && (code == ERROR_INVALID_PARAMETER.to_hresult() || code == ERROR_NOT_SUPPORTED.to_hresult())
            {
                class = FileFullDirectoryInfo;
                continue;
            }
            return Err(map_err(&e, "GetFileInformationByHandleEx"));
        }
        first = false;
        // SAFETY: plain bytes view of the same buffer, same length.
        let bytes: &[u8] = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast(), bytes_len) };
        if class == FileIdExtdDirectoryInfo {
            parse_extd(bytes, &mut name, visit);
        } else {
            parse_full(bytes, &mut name, visit);
        }
    }
}

/// Fixed fields shared by both record layouts.
struct Record {
    next: usize,
    end_of_file: i64,
    allocation: i64,
    attributes: u32,
    file_id: Option<u128>,
}

/// Walks the `NextEntryOffset` chain with bounds checks; `read` returns the
/// header fields and the name's (offset, byte length) for a record start.
fn walk(
    bytes: &[u8],
    name: &mut String,
    visit: &mut dyn FnMut(&DirEntry<'_>),
    header_len: usize,
    read: impl Fn(&[u8]) -> (Record, usize, usize),
) {
    let mut off = 0usize;
    loop {
        let Some(rec_bytes) = bytes.get(off..).filter(|b| b.len() >= header_len) else { return };
        let (rec, name_off, name_len) = read(rec_bytes);
        let Some(raw) = rec_bytes.get(name_off..name_off + name_len) else { return };
        if !matches!(raw, [0x2e, 0] | [0x2e, 0, 0x2e, 0]) {
            name.clear();
            let units = raw.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c));
            name.extend(char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)));
            let is_dir = rec.attributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
            visit(&DirEntry {
                name,
                is_dir,
                logical: if is_dir { 0 } else { u64::try_from(rec.end_of_file).unwrap_or(0) },
                allocated: if is_dir { 0 } else { u64::try_from(rec.allocation).unwrap_or(0) },
                reparse: rec.attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0,
                file_id: if is_dir { None } else { rec.file_id.filter(|&id| id != 0) },
            });
        }
        if rec.next == 0 {
            return;
        }
        off += rec.next;
    }
}

fn parse_extd(bytes: &[u8], name: &mut String, visit: &mut dyn FnMut(&DirEntry<'_>)) {
    let header = offset_of!(FILE_ID_EXTD_DIR_INFO, FileName);
    walk(bytes, name, visit, header, |b| {
        // SAFETY: `walk` guarantees at least `header` readable bytes; the
        // struct is plain data and read unaligned.
        let r: FILE_ID_EXTD_DIR_INFO = unsafe { std::ptr::read_unaligned(b.as_ptr().cast()) };
        (
            Record {
                next: r.NextEntryOffset as usize,
                end_of_file: r.EndOfFile,
                allocation: r.AllocationSize,
                attributes: r.FileAttributes,
                file_id: Some(u128::from_le_bytes(r.FileId.Identifier)),
            },
            header,
            r.FileNameLength as usize,
        )
    });
}

fn parse_full(bytes: &[u8], name: &mut String, visit: &mut dyn FnMut(&DirEntry<'_>)) {
    let header = offset_of!(FILE_FULL_DIR_INFO, FileName);
    walk(bytes, name, visit, header, |b| {
        // SAFETY: as in `parse_extd`.
        let r: FILE_FULL_DIR_INFO = unsafe { std::ptr::read_unaligned(b.as_ptr().cast()) };
        (
            Record {
                next: r.NextEntryOffset as usize,
                end_of_file: r.EndOfFile,
                allocation: r.AllocationSize,
                attributes: r.FileAttributes,
                file_id: None,
            },
            header,
            r.FileNameLength as usize,
        )
    });
}

/// Option A: `FindFirstFileExW` (logical sizes only).
#[derive(Debug, Default, Clone, Copy)]
pub struct FindLister;

struct FindHandle(HANDLE);

impl Drop for FindHandle {
    fn drop(&mut self) {
        // SAFETY: returned by a successful FindFirstFileExW, closed once.
        let _ = unsafe { FindClose(self.0) };
    }
}

impl DirLister for FindLister {
    fn list(&self, path: &str, visit: &mut dyn FnMut(&DirEntry<'_>)) -> Result<(), SysError> {
        let pattern = long_path(path, "*");
        let mut data = WIN32_FIND_DATAW::default();
        // SAFETY: NUL-terminated pattern; `data` is a writable WIN32_FIND_DATAW.
        let handle = match unsafe {
            FindFirstFileExW(
                PCWSTR(pattern.as_ptr()),
                FindExInfoBasic,
                (&raw mut data).cast(),
                FindExSearchNameMatch,
                None,
                FIND_FIRST_EX_LARGE_FETCH,
            )
        } {
            Ok(h) => FindHandle(h),
            Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => return Ok(()),
            Err(e) => return Err(map_err(&e, "FindFirstFileExW")),
        };
        let mut name = String::new();
        loop {
            let len = data.cFileName.iter().position(|&c| c == 0).unwrap_or(data.cFileName.len());
            let units = &data.cFileName[..len];
            if !is_dot(units) {
                decode_into(&mut name, units);
                let is_dir = data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
                let size =
                    if is_dir { 0 } else { (u64::from(data.nFileSizeHigh) << 32) | u64::from(data.nFileSizeLow) };
                visit(&DirEntry {
                    name: &name,
                    is_dir,
                    logical: size,
                    allocated: size,
                    reparse: data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0,
                    file_id: None,
                });
            }
            // SAFETY: valid find handle and writable `data`.
            if let Err(e) = unsafe { FindNextFileW(handle.0, &mut data) } {
                return if e.code() == ERROR_NO_MORE_FILES.to_hresult() {
                    Ok(())
                } else {
                    Err(map_err(&e, "FindNextFileW"))
                };
            }
        }
    }

    fn reports_allocation(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pcu_core::scan::{ScanOptions, ScanProgress, scan};

    fn temp_tree() -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("pcu-scan-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sub").join("deep")).unwrap();
        std::fs::write(root.join("a.bin"), vec![1u8; 10_000]).unwrap();
        std::fs::write(root.join("sub").join("b.bin"), vec![2u8; 5_000]).unwrap();
        std::fs::write(root.join("sub").join("deep").join("c.txt"), b"hello").unwrap();
        // Same file twice through a hard link: counted once by option B.
        std::fs::hard_link(root.join("a.bin"), root.join("sub").join("a-link.bin")).unwrap();
        root
    }

    #[test]
    fn both_listers_agree_on_a_temp_tree() {
        let root = temp_tree();
        let path = root.to_string_lossy().into_owned();
        let opts = ScanOptions { threads: 2, files_per_dir: 8, top_files: 10 };
        let b = scan(&HandleLister, &path, &opts, &ScanProgress::default()).unwrap();
        let a = scan(&FindLister, &path, &opts, &ScanProgress::default()).unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(b.root().total.logical, 15_005);
        assert_eq!(b.stats.hardlink_dupes, 1);
        // Option A cannot see hard links: the linked file is counted twice.
        assert_eq!(a.root().total.logical, 25_005);
        assert_eq!(a.root().file_count, 4);
        assert_eq!(b.root().dir_count, 2);
        assert!(b.root().total.allocated >= 15_005 || b.root().total.allocated == 0);
    }

    #[test]
    fn missing_directory_is_not_found() {
        let r = HandleLister.list(r"C:\definitely\not\here\pcu", &mut |_| {});
        assert_eq!(r, Err(SysError::NotFound));
    }

    /// Option A vs B on real folders (read-only). Run by hand:
    /// `cargo test -p pcu-sys-windows --release -- --ignored --nocapture measure_listers`
    #[test]
    #[ignore = "measurement, run by hand (ADR-019)"]
    fn measure_listers() {
        let targets = [
            std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()),
            std::env::var("USERPROFILE").unwrap_or_default(),
        ];
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
        for target in targets.iter().filter(|t| !t.is_empty()) {
            for round in 0..3 {
                for (name, lister) in [("A find", &FindLister as &dyn DirLister), ("B handle", &HandleLister)] {
                    let opts = ScanOptions { threads, files_per_dir: 16, top_files: 100 };
                    let r = scan(lister, target, &opts, &ScanProgress::default()).unwrap();
                    println!(
                        "{target} round {round} {name}: {:>7.0} ms, {} dirs, {} files, logical {} MB, on disk {} MB, dupes {}, denied {}",
                        r.stats.elapsed.as_secs_f64() * 1000.0,
                        r.nodes.len(),
                        r.root().file_count,
                        r.root().total.logical >> 20,
                        r.root().total.allocated >> 20,
                        r.stats.hardlink_dupes,
                        r.stats.denied,
                    );
                }
            }
        }
    }
}
