//! Services (WINDOWS_APIS §2 and §8). Read-only: the SCM is opened with
//! `SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE` and each service with
//! `SERVICE_QUERY_CONFIG` only.

use pcu_core::SysError;
use pcu_core::inventory::{Listing, ServiceInfo, ServiceState, StartKind, fill_dependents};
use pcu_core::perf::ServiceProcess;
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SERVICE_DOES_NOT_EXIST};
use windows::Win32::System::Services::{
    CloseServiceHandle, ENUM_SERVICE_STATE, ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW, OpenSCManagerW,
    OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfig2W, QueryServiceConfigW, SC_ENUM_PROCESS_INFO, SC_HANDLE,
    SC_MANAGER_CONNECT, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_ACTIVE, SERVICE_AUTO_START, SERVICE_CONFIG,
    SERVICE_CONFIG_DELAYED_AUTO_START_INFO, SERVICE_CONFIG_DESCRIPTION, SERVICE_CONFIG_TRIGGER_INFO,
    SERVICE_DELAYED_AUTO_START_INFO, SERVICE_DEMAND_START, SERVICE_DESCRIPTIONW, SERVICE_PAUSED, SERVICE_QUERY_CONFIG,
    SERVICE_RUNNING, SERVICE_STATE_ALL, SERVICE_STOPPED, SERVICE_TRIGGER_INFO, SERVICE_WIN32,
};
use windows::Win32::UI::Shell::SHLoadIndirectString;
use windows::core::{PCWSTR, PWSTR};

/// `SERVICE_USER_SERVICE` and `SERVICE_USERSERVICE_INSTANCE` type bits.
const USER_SERVICE_BITS: u32 = 0x40 | 0x80;

/// Owns an SCM or service handle.
pub(crate) struct Handle(pub(crate) SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is valid and closed exactly once.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

fn open_scm() -> Result<Handle, SysError> {
    // SAFETY: local machine, default database, connect + enumerate access only.
    unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE) }
        .map(Handle)
        .map_err(|e| SysError::Other { code: i64::from(e.code().0), context: "OpenSCManagerW" })
}

struct RawService {
    name: String,
    display_name: String,
    pid: u32,
    state: u32,
    service_type: u32,
}

fn enumerate(scm: &Handle, which: ENUM_SERVICE_STATE) -> Result<Vec<RawService>, SysError> {
    // ~300 services × ~100 bytes: 64 KiB usually suffices; grow on demand.
    let mut buf = vec![0u64; 64 * 1024 / 8];
    for _ in 0..3 {
        let (mut needed, mut count, mut resume) = (0u32, 0u32, 0u32);
        // SAFETY: the byte view of `buf` is valid and writable; out pointers are valid.
        let bytes = unsafe { std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), buf.len() * 8) };
        // SAFETY: valid SCM handle; `bytes` and the out pointers outlive the call.
        let rc = unsafe {
            EnumServicesStatusExW(
                scm.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                which,
                Some(bytes),
                &mut needed,
                &mut count,
                Some(&mut resume),
                PCWSTR::null(),
            )
        };
        if rc.is_err() && needed > 0 {
            buf = vec![0u64; (needed as usize + 4096).div_ceil(8)];
            continue;
        }
        rc.map_err(|e| SysError::Other { code: i64::from(e.code().0), context: "EnumServicesStatusExW" })?;
        // SAFETY: the API wrote `count` records at the start of `buf` (u64-aligned).
        let items =
            unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(), count as usize) };
        return Ok(items
            .iter()
            .map(|s| RawService {
                // SAFETY: both point at NUL-terminated strings inside `buf`.
                name: unsafe { s.lpServiceName.to_string() }.unwrap_or_default(),
                // SAFETY: as above.
                display_name: unsafe { s.lpDisplayName.to_string() }.unwrap_or_default(),
                pid: s.ServiceStatusProcess.dwProcessId,
                state: s.ServiceStatusProcess.dwCurrentState.0,
                service_type: s.ServiceStatusProcess.dwServiceType.0,
            })
            .collect());
    }
    Err(SysError::Other { code: 0xEA, context: "EnumServicesStatusExW" })
}

/// Running services with their host PID (to name `svchost.exe` instances).
pub(crate) fn running_services() -> Result<Vec<ServiceProcess>, SysError> {
    let scm = open_scm()?;
    Ok(enumerate(&scm, SERVICE_ACTIVE)?
        .into_iter()
        .filter(|s| s.pid != 0)
        .map(|s| ServiceProcess { pid: s.pid, name: s.name, display_name: s.display_name })
        .collect())
}

/// Every Win32 service with its configuration (WINDOWS_APIS §8).
pub(crate) fn all_services() -> Result<Listing<ServiceInfo>, SysError> {
    let scm = open_scm()?;
    let raw = enumerate(&scm, SERVICE_STATE_ALL)?;
    let mut inaccessible = 0;
    let mut items: Vec<ServiceInfo> = raw
        .into_iter()
        .map(|r| {
            let mut info = ServiceInfo {
                state: match r.state {
                    s if s == SERVICE_STOPPED.0 => ServiceState::Stopped,
                    s if s == SERVICE_RUNNING.0 => ServiceState::Running,
                    s if s == SERVICE_PAUSED.0 => ServiceState::Paused,
                    _ => ServiceState::Pending,
                },
                pid: r.pid,
                per_user: r.service_type & USER_SERVICE_BITS != 0,
                name: r.name,
                display_name: r.display_name,
                description: String::new(),
                start: None,
                binary_path: String::new(),
                account: String::new(),
                dependencies: Vec::new(),
                dependents: Vec::new(),
                config_denied: false,
            };
            if let Err(e) = read_config(&scm, &mut info) {
                info.config_denied = e == SysError::AccessDenied;
                inaccessible += u32::from(info.config_denied);
            }
            info
        })
        .collect();
    fill_dependents(&mut items);
    items.sort_by_key(|s| s.display_name.to_lowercase());
    Ok(Listing { items, inaccessible })
}

fn read_config(scm: &Handle, info: &mut ServiceInfo) -> Result<(), SysError> {
    let name: Vec<u16> = info.name.encode_utf16().chain([0]).collect();
    // SAFETY: valid SCM handle and NUL-terminated name; query access only.
    let svc = unsafe { OpenServiceW(scm.0, PCWSTR(name.as_ptr()), SERVICE_QUERY_CONFIG) }.map(Handle).map_err(|e| {
        if e.code() == ERROR_ACCESS_DENIED.to_hresult() {
            SysError::AccessDenied
        } else if e.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() {
            SysError::NotFound
        } else {
            SysError::Other { code: i64::from(e.code().0), context: "OpenServiceW" }
        }
    })?;

    // QueryServiceConfigW: size query, then the real call (8 KiB max per the docs).
    let mut buf = vec![0u64; 1024];
    let mut needed = 0u32;
    let cfg_ptr = buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    // SAFETY: `buf` holds 8 KiB, u64-aligned, writable; `needed` is a valid out pointer.
    unsafe { QueryServiceConfigW(svc.0, Some(cfg_ptr), 8 * 1024, &mut needed) }
        .map_err(|e| SysError::Other { code: i64::from(e.code().0), context: "QueryServiceConfigW" })?;
    // SAFETY: the call succeeded, so `buf` starts with a filled QUERY_SERVICE_CONFIGW
    // whose string pointers point inside `buf`.
    let cfg = unsafe { &*cfg_ptr };
    info.binary_path = pwstr(cfg.lpBinaryPathName);
    info.account = pwstr(cfg.lpServiceStartName);
    info.dependencies = multi_sz(cfg.lpDependencies);
    let delayed = query2::<SERVICE_DELAYED_AUTO_START_INFO>(&svc, SERVICE_CONFIG_DELAYED_AUTO_START_INFO)
        .is_some_and(|d| d.fDelayedAutostart.as_bool());
    let triggered = query2::<SERVICE_TRIGGER_INFO>(&svc, SERVICE_CONFIG_TRIGGER_INFO).is_some_and(|t| t.cTriggers > 0);
    info.start = Some(match cfg.dwStartType.0 {
        0 => StartKind::Boot,
        1 => StartKind::System,
        s if s == SERVICE_AUTO_START.0 && delayed => StartKind::AutoDelayed,
        s if s == SERVICE_AUTO_START.0 => StartKind::Auto,
        s if s == SERVICE_DEMAND_START.0 && triggered => StartKind::ManualTrigger,
        s if s == SERVICE_DEMAND_START.0 => StartKind::Manual,
        _ => StartKind::Disabled,
    });
    info.description = description(&svc);
    Ok(())
}

/// Start type of one service (preview and prior state of an action).
pub(crate) fn service_start(name: &str) -> Result<StartKind, SysError> {
    let scm = open_scm()?;
    let mut info = ServiceInfo {
        name: name.to_owned(),
        display_name: String::new(),
        description: String::new(),
        start: None,
        state: ServiceState::Stopped,
        pid: 0,
        binary_path: String::new(),
        account: String::new(),
        dependencies: Vec::new(),
        dependents: Vec::new(),
        per_user: false,
        config_denied: false,
    };
    read_config(&scm, &mut info)?;
    info.start.ok_or(SysError::NotFound)
}

/// `QueryServiceConfig2W` for small fixed-layout records. The returned copy
/// owns no pointers into the temporary buffer that are used afterwards.
fn query2<T: Copy>(svc: &Handle, level: SERVICE_CONFIG) -> Option<T> {
    let mut buf = vec![0u64; 512];
    let mut needed = 0u32;
    // SAFETY: the byte view of `buf` is valid and writable for the call.
    let bytes = unsafe { std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), buf.len() * 8) };
    // SAFETY: valid service handle opened with SERVICE_QUERY_CONFIG.
    unsafe { QueryServiceConfig2W(svc.0, level, Some(bytes), &mut needed) }.ok()?;
    // SAFETY: on success the buffer starts with a `T` (u64-aligned buffer).
    Some(unsafe { *buf.as_ptr().cast::<T>() })
}

fn description(svc: &Handle) -> String {
    let mut buf = vec![0u64; 1024];
    let mut needed = 0u32;
    for _ in 0..2 {
        // SAFETY: the byte view of `buf` is valid and writable for the call.
        let bytes = unsafe { std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), buf.len() * 8) };
        // SAFETY: valid service handle opened with SERVICE_QUERY_CONFIG.
        match unsafe { QueryServiceConfig2W(svc.0, SERVICE_CONFIG_DESCRIPTION, Some(bytes), &mut needed) } {
            Ok(()) => {
                // SAFETY: the buffer starts with a SERVICE_DESCRIPTIONW pointing inside it.
                let d = unsafe { &*buf.as_ptr().cast::<SERVICE_DESCRIPTIONW>() };
                return resolve_indirect(&pwstr(d.lpDescription));
            }
            Err(_) if needed as usize > buf.len() * 8 => buf = vec![0u64; (needed as usize).div_ceil(8)],
            Err(_) => break,
        }
    }
    String::new()
}

/// Resolves `@%SystemRoot%\system32\foo.dll,-123` references.
pub(crate) fn resolve_indirect(text: &str) -> String {
    if !text.starts_with('@') {
        return text.to_owned();
    }
    let src: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let mut out = vec![0u16; 1024];
    // SAFETY: NUL-terminated source and a writable output buffer; may load a
    // resource-only DLL (LOAD_LIBRARY_AS_DATAFILE), no code runs.
    match unsafe { SHLoadIndirectString(PCWSTR(src.as_ptr()), &mut out, None) } {
        Ok(()) => {
            let end = out.iter().position(|&c| c == 0).unwrap_or(out.len());
            String::from_utf16_lossy(&out[..end])
        }
        Err(_) => String::new(),
    }
}

fn pwstr(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: non-null, NUL-terminated string inside a buffer owned by the caller.
    unsafe { p.to_string() }.unwrap_or_default()
}

/// Double-NUL-terminated list.
fn multi_sz(p: PWSTR) -> Vec<String> {
    let mut out = Vec::new();
    if p.is_null() {
        return out;
    }
    let mut cur = p.0;
    loop {
        // SAFETY: `cur` points inside the list, which ends with an empty string.
        let s = unsafe { PWSTR(cur).to_string() }.unwrap_or_default();
        if s.is_empty() {
            break;
        }
        // SAFETY: skip the string and its NUL; still inside the list.
        cur = unsafe { cur.add(s.encode_utf16().count() + 1) };
        out.push(s);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Live, read-only: every Windows machine runs a few services in svchost.
    #[test]
    fn lists_running_services_with_pids() {
        let s = running_services().expect("service list");
        assert!(s.len() > 10, "{} services", s.len());
        assert!(s.iter().all(|x| x.pid != 0 && !x.name.is_empty()));
    }

    /// Live, read-only: the full inventory reads configurations without admin.
    #[test]
    fn full_inventory_reads_configuration() {
        let list = all_services().expect("services");
        assert!(list.items.len() > 100, "{} services", list.items.len());
        let configured = list.items.iter().filter(|s| s.start.is_some()).count();
        assert!(configured * 10 >= list.items.len() * 9, "{configured} of {} configured", list.items.len());
        let rpc = list.items.iter().find(|s| s.name.eq_ignore_ascii_case("RpcSs")).expect("RpcSs");
        assert_eq!(rpc.start, Some(StartKind::Auto));
        assert!(!rpc.dependents.is_empty(), "RpcSs has dependents");
        assert!(list.items.iter().any(|s| !s.description.is_empty() && !s.description.starts_with('@')));
    }

    #[test]
    fn indirect_strings_pass_plain_text_through() {
        assert_eq!(resolve_indirect("plain"), "plain");
    }
}
