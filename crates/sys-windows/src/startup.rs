//! Startup entries (WINDOWS_APIS §10): `Run`/`RunOnce` keys (both registry
//! views), the two Startup folders, policy `Run` keys and non-default
//! `Winlogon` values, with Task Manager's enabled state from `StartupApproved`.
//! Read-only: keys are opened with `KEY_READ`, shortcuts with `STGM_READ`.

use std::collections::HashMap;
use std::path::PathBuf;

use pcu_core::SysError;
use pcu_core::inventory::{Listing, StartupItem, StartupLocation, image_from_command, startup_approved_state};
use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile, STGM_READ};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_EXPAND_SZ,
    REG_SAM_FLAGS, REG_SZ, RegCloseKey, RegEnumValueW, RegOpenKeyExW, RegQueryInfoKeyW,
};
use windows::Win32::UI::Shell::{
    FOLDERID_CommonStartup, FOLDERID_Startup, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, SLGP_RAWPATH,
    ShellLink,
};
use windows::core::{GUID, HSTRING, Interface, PCWSTR, PWSTR};

use crate::com::ComApartment;
use crate::registry::{map_win32, read_string};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_ONCE: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
const POLICY_RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
const WINLOGON: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon";

/// One registry value: name, type and raw bytes.
struct RegValue {
    name: String,
    kind: u32,
    data: Vec<u8>,
}

impl RegValue {
    fn as_string(&self) -> Option<String> {
        if self.kind != REG_SZ.0 && self.kind != REG_EXPAND_SZ.0 {
            return None;
        }
        let units: Vec<u16> = self.data.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
        let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
        Some(String::from_utf16_lossy(&units[..end]).trim().to_owned())
    }
}

/// Every value of a key. `Err(NotFound)` if the key does not exist.
fn values(root: HKEY, subkey: &str, view: REG_SAM_FLAGS) -> Result<Vec<RegValue>, SysError> {
    let path = HSTRING::from(subkey);
    let mut key = HKEY::default();
    // SAFETY: valid root, NUL-terminated path, read-only access, valid out pointer.
    let rc = unsafe { RegOpenKeyExW(root, &path, None, KEY_READ | view, &mut key) };
    if rc != ERROR_SUCCESS {
        return Err(map_win32(rc, "RegOpenKeyExW"));
    }
    let result = enum_values(key);
    // SAFETY: `key` was opened above and is closed exactly once.
    let _ = unsafe { RegCloseKey(key) };
    result
}

fn enum_values(key: HKEY) -> Result<Vec<RegValue>, SysError> {
    let (mut count, mut max_name, mut max_data) = (0u32, 0u32, 0u32);
    // SAFETY: valid open key; only the requested out pointers are written.
    let rc = unsafe {
        RegQueryInfoKeyW(
            key,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(&mut count),
            Some(&mut max_name),
            Some(&mut max_data),
            None,
            None,
        )
    };
    if rc != ERROR_SUCCESS {
        return Err(map_win32(rc, "RegQueryInfoKeyW"));
    }
    let mut name = vec![0u16; max_name as usize + 1];
    let mut data = vec![0u8; max_data as usize + 2];
    let mut out = Vec::with_capacity(count as usize);
    for index in 0.. {
        let mut name_len = u32::try_from(name.len()).unwrap_or(u32::MAX);
        let mut data_len = u32::try_from(data.len()).unwrap_or(u32::MAX);
        let mut kind = 0u32;
        // SAFETY: both buffers are writable with the lengths passed in.
        let rc = unsafe {
            RegEnumValueW(
                key,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &mut name_len,
                None,
                Some(&mut kind),
                Some(data.as_mut_ptr()),
                Some(&mut data_len),
            )
        };
        if rc == ERROR_NO_MORE_ITEMS {
            break;
        }
        if rc != ERROR_SUCCESS {
            // A value added or grown since RegQueryInfoKeyW: skip it rather than fail.
            continue;
        }
        let n = (name_len as usize).min(name.len());
        let d = (data_len as usize).min(data.len());
        out.push(RegValue { name: String::from_utf16_lossy(&name[..n]), kind, data: data[..d].to_vec() });
    }
    Ok(out)
}

/// Lower-case name → raw `StartupApproved` bytes for one sub-key.
fn approved(root: HKEY, sub: &str) -> HashMap<String, Vec<u8>> {
    values(root, &format!(r"{APPROVED}\{sub}"), KEY_WOW64_64KEY)
        .unwrap_or_default()
        .into_iter()
        .map(|v| (v.name.to_lowercase(), v.data))
        .collect()
}

/// Root, path, registry view, location and its `StartupApproved` states.
type KeySpec<'a> = (HKEY, &'a str, REG_SAM_FLAGS, StartupLocation, &'a HashMap<String, Vec<u8>>);

pub(crate) fn startup_items() -> Result<Listing<StartupItem>, SysError> {
    let mut list = Listing::default();
    let user_run = approved(HKEY_CURRENT_USER, "Run");
    let machine_run = approved(HKEY_LOCAL_MACHINE, "Run");
    let machine_run32 = approved(HKEY_LOCAL_MACHINE, "Run32");
    let user_folder = approved(HKEY_CURRENT_USER, "StartupFolder");
    let common_folder = approved(HKEY_LOCAL_MACHINE, "StartupFolder");
    let none = HashMap::new();

    let keys: [KeySpec<'_>; 8] = [
        (HKEY_CURRENT_USER, RUN, KEY_WOW64_64KEY, StartupLocation::UserRun { once: false }, &user_run),
        (HKEY_CURRENT_USER, RUN_ONCE, KEY_WOW64_64KEY, StartupLocation::UserRun { once: true }, &none),
        (
            HKEY_LOCAL_MACHINE,
            RUN,
            KEY_WOW64_64KEY,
            StartupLocation::MachineRun { once: false, wow64: false },
            &machine_run,
        ),
        (
            HKEY_LOCAL_MACHINE,
            RUN,
            KEY_WOW64_32KEY,
            StartupLocation::MachineRun { once: false, wow64: true },
            &machine_run32,
        ),
        (
            HKEY_LOCAL_MACHINE,
            RUN_ONCE,
            KEY_WOW64_64KEY,
            StartupLocation::MachineRun { once: true, wow64: false },
            &none,
        ),
        (HKEY_LOCAL_MACHINE, RUN_ONCE, KEY_WOW64_32KEY, StartupLocation::MachineRun { once: true, wow64: true }, &none),
        (HKEY_CURRENT_USER, POLICY_RUN, KEY_WOW64_64KEY, StartupLocation::Policy, &none),
        (HKEY_LOCAL_MACHINE, POLICY_RUN, KEY_WOW64_64KEY, StartupLocation::Policy, &none),
    ];
    for (root, path, view, location, states) in keys {
        match values(root, path, view) {
            Ok(vals) => {
                for v in vals {
                    let Some(command) = v.as_string().filter(|c| !c.is_empty()) else { continue };
                    list.items.push(StartupItem {
                        location,
                        image: image_from_command(&command),
                        state: startup_approved_state(states.get(&v.name.to_lowercase()).map(Vec::as_slice)),
                        name: v.name,
                        command,
                    });
                }
            }
            Err(SysError::NotFound) => {}
            Err(SysError::AccessDenied) => list.inaccessible += 1,
            Err(e) => return Err(e),
        }
    }

    let com = ComApartment::init();
    for (folder, location, states) in [
        (FOLDERID_Startup, StartupLocation::UserFolder, &user_folder),
        (FOLDERID_CommonStartup, StartupLocation::CommonFolder, &common_folder),
    ] {
        let Some(dir) = known_folder(&folder) else { continue };
        let Ok(entries) = std::fs::read_dir(&dir) else {
            list.inaccessible += 1;
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.eq_ignore_ascii_case("desktop.ini") || entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let path = entry.path();
            let is_link = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
            let command = if is_link && com.is_ok() {
                shortcut_command(&path).unwrap_or_default()
            } else {
                path.to_string_lossy().into_owned()
            };
            list.items.push(StartupItem {
                location,
                image: image_from_command(&command),
                state: startup_approved_state(states.get(&name.to_lowercase()).map(Vec::as_slice)),
                name,
                command,
            });
        }
    }
    drop(com);

    winlogon(&mut list);
    Ok(list)
}

/// `Shell` and `Userinit` are listed only when they differ from Windows' defaults
/// (a classic persistence spot). Never edited.
fn winlogon(list: &mut Listing<StartupItem>) {
    let key = HSTRING::from(WINLOGON);
    for (value, default) in [("Shell", "explorer.exe"), ("Userinit", r"c:\windows\system32\userinit.exe,")] {
        let name = HSTRING::from(value);
        match read_string(HKEY_LOCAL_MACHINE, PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr())) {
            Ok(v) if !v.eq_ignore_ascii_case(default) && !v.is_empty() => list.items.push(StartupItem {
                location: StartupLocation::Winlogon,
                name: value.to_owned(),
                image: image_from_command(&v),
                command: v,
                state: pcu_core::inventory::StartupState::Enabled,
            }),
            Err(SysError::AccessDenied) => list.inaccessible += 1,
            _ => {}
        }
    }
}

/// Root and `StartupApproved` sub-key that hold the enabled state of entries
/// in `location`. `None` for display-only locations (never edited).
pub(crate) fn approved_key(location: StartupLocation) -> Option<(HKEY, String)> {
    let (root, sub) = match location {
        StartupLocation::UserRun { once: false } => (HKEY_CURRENT_USER, "Run"),
        StartupLocation::MachineRun { once: false, wow64: false } => (HKEY_LOCAL_MACHINE, "Run"),
        StartupLocation::MachineRun { once: false, wow64: true } => (HKEY_LOCAL_MACHINE, "Run32"),
        StartupLocation::UserFolder => (HKEY_CURRENT_USER, "StartupFolder"),
        StartupLocation::CommonFolder => (HKEY_LOCAL_MACHINE, "StartupFolder"),
        _ => return None,
    };
    Some((root, format!(r"{APPROVED}\{sub}")))
}

/// Whether the entry `name` exists in `location` (registry value or file).
fn entry_exists(location: StartupLocation, name: &str) -> Result<bool, SysError> {
    let (root, path, view) = match location {
        StartupLocation::UserRun { once: false } => (HKEY_CURRENT_USER, RUN, KEY_WOW64_64KEY),
        StartupLocation::MachineRun { once: false, wow64 } => {
            (HKEY_LOCAL_MACHINE, RUN, if wow64 { KEY_WOW64_32KEY } else { KEY_WOW64_64KEY })
        }
        StartupLocation::UserFolder | StartupLocation::CommonFolder => {
            let id = if location == StartupLocation::UserFolder { FOLDERID_Startup } else { FOLDERID_CommonStartup };
            let dir = known_folder(&id).ok_or(SysError::NotFound)?;
            // Only a plain file name inside the folder (validated by the action as well).
            if name.contains(['\\', '/']) || name == ".." {
                return Err(SysError::Invalid("startup entry name"));
            }
            return Ok(dir.join(name).is_file());
        }
        _ => return Err(SysError::Unsupported),
    };
    match values(root, path, view) {
        Ok(vals) => Ok(vals.iter().any(|v| v.name.eq_ignore_ascii_case(name))),
        Err(SysError::NotFound) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Enabled state of one editable startup entry, as Task Manager shows it.
pub(crate) fn entry_enabled(location: StartupLocation, name: &str) -> Result<bool, SysError> {
    let (root, key) = approved_key(location).ok_or(SysError::Unsupported)?;
    if !entry_exists(location, name)? {
        return Err(SysError::NotFound);
    }
    let data = match values(root, &key, KEY_WOW64_64KEY) {
        Ok(vals) => vals.into_iter().find(|v| v.name.eq_ignore_ascii_case(name)).map(|v| v.data),
        Err(SysError::NotFound) => None,
        Err(e) => return Err(e),
    };
    Ok(startup_approved_state(data.as_deref()) == pcu_core::inventory::StartupState::Enabled)
}

pub(crate) fn known_folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: valid GUID; the returned buffer is freed with CoTaskMemFree below.
    let p = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok()?;
    // SAFETY: `p` is a valid NUL-terminated string from the shell.
    let s = unsafe { p.to_string() }.ok();
    // SAFETY: frees the shell-allocated buffer exactly once.
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s.map(PathBuf::from)
}

/// Target and arguments of a `.lnk`, without resolving or touching the target.
fn shortcut_command(path: &std::path::Path) -> Option<String> {
    // SAFETY: COM is initialised on this thread (checked by the caller); the
    // shortcut is opened read-only and the interfaces are released by Drop.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        file.Load(&HSTRING::from(path.as_os_str()), STGM_READ).ok()?;
        let mut target = vec![0u16; 1024];
        link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32).ok()?;
        let mut args = vec![0u16; 2048];
        let _ = link.GetArguments(&mut args);
        let z = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]);
        let (target, args) = (z(&target), z(&args));
        if target.is_empty() {
            return None;
        }
        Some(if args.is_empty() { format!("\"{target}\"") } else { format!("\"{target}\" {args}") })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Live, read-only: reading the startup locations must not fail.
    #[test]
    fn reads_startup_locations() {
        let list = startup_items().expect("startup");
        assert!(list.items.iter().all(|i| !i.name.is_empty()));
    }
}
