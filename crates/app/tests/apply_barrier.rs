//! `apply` barrier (ARCHITECTURE §12, SAFETY §2).
//!
//! Parses the import table of the `pc_upgrade.exe` that cargo built for this
//! test run and fails if a build **without** the `apply` feature imports any
//! Windows API that writes system state.
//!
//! Limits (why the `#[cfg(feature = "apply")]` modules still matter):
//! - COM writes (Task Scheduler, `IFileOperation`) go through vtables, not imports.
//! - `GetProcAddress` lookups are invisible here.
//! - Generic APIs that `std` or the CRT import themselves (`DeleteFileW`,
//!   `MoveFileExW`, `TerminateProcess`...) cannot be blacklisted; code review of
//!   the `apply` modules covers them.

use std::collections::BTreeSet;

/// Write APIs that no read-only build may import. Keep sorted by area.
#[cfg(not(feature = "apply"))]
const BLACKLIST: &[&str] = &[
    // Registry writes
    "RegCreateKeyExW",
    "RegCreateKeyW",
    "RegSetValueExW",
    "RegSetValueExA",
    "RegSetKeyValueW",
    "RegDeleteValueW",
    "RegDeleteKeyW",
    "RegDeleteKeyExW",
    "RegDeleteTreeW",
    "RegRestoreKeyW",
    "RegLoadKeyW",
    "RegReplaceKeyW",
    // Services
    "ChangeServiceConfigW",
    "ChangeServiceConfig2W",
    "ControlService",
    "ControlServiceExW",
    "CreateServiceW",
    "DeleteService",
    "StartServiceW",
    "SetServiceObjectSecurity",
    // Shell: recycle bin, file operations, launching elevated processes
    "SHEmptyRecycleBinW",
    "SHFileOperationW",
    // Cleanup engine (phase 7): shell items for `IFileOperation`. (`IFileOperation` is COM
    // and invisible here, and `SetFileInformationByHandle`, used to delete by handle, cannot
    // be listed: `std` imports it; see ADR-016 and ADR-022.)
    "SHCreateItemFromParsingName",
    "ShellExecuteExW",
    "ShellExecuteW",
    // System restore, privileges, power plans, shutdown
    "SRSetRestorePointW",
    "AdjustTokenPrivileges",
    "PowerSetActiveScheme",
    "PowerWriteACValueIndex",
    "PowerWriteDCValueIndex",
    "InitiateSystemShutdownExW",
    "ExitWindowsEx",
    // Process manipulation of other processes. (`TerminateProcess` cannot be listed:
    // the static CRT imports it for `abort`.)
    "SetPriorityClass",
    "SetProcessWorkingSetSizeEx",
    "EmptyWorkingSet",
    // Named-pipe server (elevated broker channel, phase 6)
    "CreateNamedPipeW",
    "ConnectNamedPipe",
];

#[cfg(not(feature = "apply"))]
#[test]
fn read_only_build_imports_no_write_api() {
    let imports = exe_imports();
    let hits: Vec<_> = imports.iter().filter(|(_, func)| BLACKLIST.contains(&func.as_str())).collect();
    assert!(hits.is_empty(), "write APIs imported without `apply`: {hits:?}");
}

/// Positive control: the parser must see the read APIs the backend really uses,
/// otherwise an empty result would make the barrier pass vacuously.
#[test]
fn parser_sees_known_read_imports() {
    let funcs: BTreeSet<String> = exe_imports().into_iter().map(|(_, f)| f).collect();
    for expected in ["RegGetValueW", "GlobalMemoryStatusEx", "GetActiveProcessorCount"] {
        assert!(funcs.contains(expected), "missing {expected}; parser broken?");
    }
}

/// Portability: the exe must run on a clean Windows 10/11 without the Visual C++
/// Redistributable (static CRT, see `.cargo/config.toml`).
#[test]
fn exe_needs_no_vc_redistributable() {
    let dlls: BTreeSet<String> = exe_imports().into_iter().map(|(d, _)| d).collect();
    let bad: Vec<_> = dlls
        .iter()
        .filter(|d| d.starts_with("vcruntime") || d.starts_with("msvcp") || d.starts_with("api-ms-win-crt-"))
        .collect();
    assert!(bad.is_empty(), "dynamic CRT dependency: {bad:?}");
}

/// Prints the full import list: `cargo test -p pc_upgrade --test apply_barrier -- --ignored --nocapture`.
#[test]
#[ignore = "diagnostic dump, run by hand when updating the blacklist"]
fn dump_imports() {
    for (dll, func) in exe_imports() {
        println!("{dll}!{func}");
    }
}

fn exe_imports() -> BTreeSet<(String, String)> {
    let path = env!("CARGO_BIN_EXE_pc_upgrade");
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    pe::imports(&bytes).unwrap_or_else(|e| panic!("parse {path}: {e}"))
}

/// Minimal PE32+ import-table reader (regular and delay-load imports).
mod pe {
    use std::collections::BTreeSet;

    type Res<T> = Result<T, String>;

    struct Section {
        va: u32,
        vsize: u32,
        raw_ptr: u32,
        raw_size: u32,
    }

    struct Image<'a> {
        bytes: &'a [u8],
        sections: Vec<Section>,
    }

    fn u16_at(b: &[u8], off: usize) -> Res<u16> {
        b.get(off..off + 2)
            .map(|s| u16::from_le_bytes([s[0], s[1]]))
            .ok_or_else(|| format!("u16 out of bounds at {off:#x}"))
    }

    fn u32_at(b: &[u8], off: usize) -> Res<u32> {
        b.get(off..off + 4)
            .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
            .ok_or_else(|| format!("u32 out of bounds at {off:#x}"))
    }

    fn u64_at(b: &[u8], off: usize) -> Res<u64> {
        let lo = u64::from(u32_at(b, off)?);
        let hi = u64::from(u32_at(b, off + 4)?);
        Ok(lo | (hi << 32))
    }

    impl Image<'_> {
        fn offset(&self, rva: u32) -> Res<usize> {
            self.sections
                .iter()
                .find(|s| rva >= s.va && rva < s.va + s.vsize.max(s.raw_size))
                .map(|s| (rva - s.va + s.raw_ptr) as usize)
                .ok_or_else(|| format!("rva {rva:#x} not in any section"))
        }

        fn c_str(&self, rva: u32) -> Res<String> {
            let start = self.offset(rva)?;
            let rest = self.bytes.get(start..).ok_or("string out of bounds")?;
            let end = rest.iter().position(|&c| c == 0).ok_or("unterminated string")?;
            Ok(String::from_utf8_lossy(&rest[..end]).into_owned())
        }

        /// Walks a null-terminated array of 64-bit thunks (import name table).
        fn names(&self, dll: &str, table_rva: u32, out: &mut BTreeSet<(String, String)>) -> Res<()> {
            let mut off = self.offset(table_rva)?;
            loop {
                let thunk = u64_at(self.bytes, off)?;
                if thunk == 0 {
                    return Ok(());
                }
                let name = if thunk & (1 << 63) != 0 {
                    format!("#{}", thunk & 0xffff)
                } else {
                    // IMAGE_IMPORT_BY_NAME: u16 hint, then the name.
                    let rva = u32::try_from(thunk & 0x7fff_ffff).map_err(|e| e.to_string())?;
                    self.c_str(rva + 2)?
                };
                out.insert((dll.to_ascii_lowercase(), name));
                off += 8;
            }
        }
    }

    pub fn imports(bytes: &[u8]) -> Res<BTreeSet<(String, String)>> {
        if bytes.get(0..2) != Some(b"MZ") {
            return Err("not an MZ file".into());
        }
        let pe = u32_at(bytes, 0x3c)? as usize;
        if bytes.get(pe..pe + 4) != Some(b"PE\0\0") {
            return Err("missing PE signature".into());
        }
        let coff = pe + 4;
        let n_sections = usize::from(u16_at(bytes, coff + 2)?);
        let opt = coff + 20;
        let opt_size = usize::from(u16_at(bytes, coff + 16)?);
        if u16_at(bytes, opt)? != 0x20b {
            return Err("not PE32+ (64-bit)".into());
        }
        let dirs = opt + 112;
        let dir =
            |i: usize| -> Res<(u32, u32)> { Ok((u32_at(bytes, dirs + i * 8)?, u32_at(bytes, dirs + i * 8 + 4)?)) };

        let mut sections = Vec::with_capacity(n_sections);
        let table = opt + opt_size;
        for i in 0..n_sections {
            let s = table + i * 40;
            sections.push(Section {
                vsize: u32_at(bytes, s + 8)?,
                va: u32_at(bytes, s + 12)?,
                raw_size: u32_at(bytes, s + 16)?,
                raw_ptr: u32_at(bytes, s + 20)?,
            });
        }
        let img = Image { bytes, sections };
        let mut out = BTreeSet::new();

        // Regular imports: IMAGE_IMPORT_DESCRIPTOR, 20 bytes each.
        let (rva, size) = dir(1)?;
        if rva != 0 && size != 0 {
            let mut d = img.offset(rva)?;
            loop {
                let original_first_thunk = u32_at(bytes, d)?;
                let name_rva = u32_at(bytes, d + 12)?;
                let first_thunk = u32_at(bytes, d + 16)?;
                if name_rva == 0 {
                    break;
                }
                let dll = img.c_str(name_rva)?;
                let names = if original_first_thunk != 0 { original_first_thunk } else { first_thunk };
                img.names(&dll, names, &mut out)?;
                d += 20;
            }
        }

        // Delay-load imports: IMAGE_DELAYLOAD_DESCRIPTOR, 32 bytes each (RVA-based).
        let (rva, size) = dir(13)?;
        if rva != 0 && size != 0 {
            let mut d = img.offset(rva)?;
            loop {
                let name_rva = u32_at(bytes, d + 4)?;
                let int_rva = u32_at(bytes, d + 16)?;
                if name_rva == 0 {
                    break;
                }
                let dll = img.c_str(name_rva)?;
                img.names(&dll, int_rva, &mut out)?;
                d += 32;
            }
        }
        Ok(out)
    }
}
