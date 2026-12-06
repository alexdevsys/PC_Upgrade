//! Cleanup engine, write side (PLAN phase 7, WINDOWS_APIS §13). Compiled only
//! with `apply`; never run by the tests.
//!
//! - User locations (no admin): the app itself, unelevated, sends the selected
//!   files to the Recycle Bin with `IFileOperation` (`FOFX_RECYCLEONDELETE`),
//!   or deletes them if the user chose permanent deletion on an entry that
//!   allows it.
//! - System locations (admin, inside the broker): `Windows\Temp` and friends
//!   are writable by every user, so an elevated delete by *path* could be
//!   redirected with a junction (a classic privilege escalation). Each file is
//!   opened by handle without following reparse points, its final path is
//!   checked to still be inside the expected folder, and only then is it
//!   deleted through that handle. Those deletions are permanent (ADR-022).

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use pcu_core::SysError;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FileDispositionInfo, GetFileAttributesW, GetFinalPathNameByHandleW, INVALID_FILE_ATTRIBUTES,
    OPEN_EXISTING, SetFileInformationByHandle,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{
    FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOFX_RECYCLEONDELETE, FileOperation, IFileOperation,
    IShellItem, SHCreateItemFromParsingName,
};
use windows::core::HSTRING;

use super::win_err;
use crate::cleanup::{check_owners, entry, folders, visit};
use crate::com::ComApartment;

/// Items per `PerformOperations` call: one failure (a file in use) only costs its chunk.
const CHUNK: usize = 256;

/// Cleans the entry `id` (see the module docs for how).
pub(super) fn clean(id: &str, admin: bool, permanent: bool) -> Result<(), SysError> {
    let e = entry(id, admin)?;
    let spec = &e.spec;
    if admin && !permanent {
        return Err(SysError::Invalid("system locations are deleted by handle, not recycled"));
    }
    if permanent && !admin && !spec.permanent_allowed {
        return Err(SysError::Invalid("permanent deletion is not allowed for this entry"));
    }
    check_owners(spec)?;
    let now = SystemTime::now();
    if admin {
        let mut first_error = None;
        let mut deleted = 0u64;
        for folder in folders(spec)? {
            let Some(prefix) = final_path(&folder, true) else { continue };
            let mut files = Vec::new();
            visit(std::slice::from_ref(&folder), spec, now, &mut |p, _| files.push(p.to_path_buf()))?;
            for f in files {
                match delete_by_handle(&f, &prefix) {
                    Ok(()) => deleted += 1,
                    Err(err) => {
                        first_error.get_or_insert(err);
                    }
                }
            }
        }
        // Files in use are expected: only an all-failed run is an error.
        return match first_error {
            Some(err) if deleted == 0 => Err(err),
            _ => Ok(()),
        };
    }
    let mut files: Vec<PathBuf> = Vec::new();
    visit(&folders(spec)?, spec, now, &mut |p, _| files.push(p.to_path_buf()))?;
    shell_delete(&files, !permanent)
}

/// `\\?\`-normalised, lower-case final path of an open-able item, without
/// following a reparse point at the item itself.
fn final_path(path: &Path, directory: bool) -> Option<String> {
    let h = open(path, FILE_READ_ATTRIBUTES.0, directory).ok()?;
    let out = handle_path(h);
    // SAFETY: closes the handle opened above exactly once.
    let _ = unsafe { CloseHandle(h) };
    out
}

fn open(path: &Path, access: u32, directory: bool) -> Result<HANDLE, SysError> {
    let mut flags = FILE_FLAG_OPEN_REPARSE_POINT;
    if directory {
        flags |= FILE_FLAG_BACKUP_SEMANTICS;
    }
    // SAFETY: NUL-terminated path; no security attributes or template.
    unsafe {
        CreateFileW(
            &HSTRING::from(path.as_os_str()),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            flags,
            None,
        )
    }
    .map_err(|e| win_err(&e, "CreateFileW"))
}

fn handle_path(h: HANDLE) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    // SAFETY: valid handle; `buf` is writable for its length.
    let n = unsafe { GetFinalPathNameByHandleW(h, &mut buf, FILE_NAME_NORMALIZED) } as usize;
    (n > 0 && n < buf.len()).then(|| String::from_utf16_lossy(&buf[..n]).to_lowercase())
}

/// Deletes one file through its handle after checking that it really lies
/// inside `prefix` (the folder's own final path) and is not a link.
fn delete_by_handle(path: &Path, prefix: &str) -> Result<(), SysError> {
    let h = open(path, DELETE.0 | FILE_READ_ATTRIBUTES.0, false)?;
    let result = (|| {
        let actual = handle_path(h).ok_or(SysError::Other { code: 0, context: "GetFinalPathNameByHandleW" })?;
        let inside =
            actual.len() > prefix.len() + 1 && actual.starts_with(prefix) && actual.as_bytes()[prefix.len()] == b'\\';
        if !inside {
            return Err(SysError::Invalid("file moved outside the cleanup folder"));
        }
        // SAFETY: NUL-terminated path; attribute query only.
        let attrs = unsafe { GetFileAttributesW(&HSTRING::from(path.as_os_str())) };
        if attrs == INVALID_FILE_ATTRIBUTES || attrs & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return Err(SysError::Invalid("not a plain file"));
        }
        let info = FILE_DISPOSITION_INFO { DeleteFile: 1 };
        // SAFETY: valid handle opened with DELETE access; `info` outlives the call.
        unsafe {
            SetFileInformationByHandle(
                h,
                FileDispositionInfo,
                (&raw const info).cast(),
                u32::try_from(size_of::<FILE_DISPOSITION_INFO>()).unwrap_or(1),
            )
        }
        .map_err(|e| win_err(&e, "SetFileInformationByHandle"))
    })();
    // SAFETY: closes the handle opened above exactly once (the delete happens here).
    let _ = unsafe { CloseHandle(h) };
    result
}

/// Recycles (or deletes) `files` with the shell, in chunks. Files the shell
/// cannot remove (in use) are skipped; only an all-failed run is an error.
fn shell_delete(files: &[PathBuf], recycle: bool) -> Result<(), SysError> {
    if files.is_empty() {
        return Ok(());
    }
    let com = ComApartment::init();
    if !com.is_ok() {
        return Err(SysError::Other { code: 0, context: "CoInitializeEx" });
    }
    let mut flags = FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI;
    if recycle {
        flags |= FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE;
    }
    let mut first_error = None;
    let mut ok_chunks = 0usize;
    for chunk in files.chunks(CHUNK) {
        // SAFETY: COM is initialised on this thread; the operation object and
        // the shell items are released by Drop.
        let r = unsafe {
            (|| -> windows::core::Result<()> {
                let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
                op.SetOperationFlags(flags)?;
                for f in chunk {
                    let item: windows::core::Result<IShellItem> =
                        SHCreateItemFromParsingName(&HSTRING::from(f.as_os_str()), None);
                    if let Ok(item) = item {
                        op.DeleteItem(&item, None)?;
                    }
                }
                op.PerformOperations()
            })()
        };
        match r {
            Ok(()) => ok_chunks += 1,
            Err(e) => {
                first_error.get_or_insert(win_err(&e, "IFileOperation::PerformOperations"));
            }
        }
    }
    match first_error {
        Some(e) if ok_chunks == 0 => Err(e),
        _ => Ok(()),
    }
}
