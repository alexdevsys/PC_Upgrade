//! Running services and the process that hosts each one (WINDOWS_APIS §2), to
//! name `svchost.exe` instances. Read-only: `SC_MANAGER_ENUMERATE_SERVICE` only.

use pcu_core::SysError;
use pcu_core::perf::ServiceProcess;
use windows::Win32::System::Services::{
    CloseServiceHandle, ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW, OpenSCManagerW, SC_ENUM_PROCESS_INFO,
    SC_MANAGER_ENUMERATE_SERVICE, SERVICE_ACTIVE, SERVICE_WIN32,
};
use windows::core::PCWSTR;

pub(crate) fn running_services() -> Result<Vec<ServiceProcess>, SysError> {
    // SAFETY: local machine, default database, enumerate-only access.
    let scm = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ENUMERATE_SERVICE) }
        .map_err(|e| SysError::Other { code: i64::from(e.code().0), context: "OpenSCManagerW" })?;
    let result = enumerate(scm);
    // SAFETY: `scm` is a valid handle closed exactly once.
    let _ = unsafe { CloseServiceHandle(scm) };
    result
}

fn enumerate(scm: windows::Win32::System::Services::SC_HANDLE) -> Result<Vec<ServiceProcess>, SysError> {
    // ~300 services × ~100 bytes: 64 KiB usually suffices; grow on demand.
    let mut buf = vec![0u64; 64 * 1024 / 8];
    for _ in 0..3 {
        let (mut needed, mut count, mut resume) = (0u32, 0u32, 0u32);
        // SAFETY: the byte view of `buf` is valid and writable; out pointers are valid.
        let bytes = unsafe { std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), buf.len() * 8) };
        // SAFETY: valid SCM handle; `bytes` and the out pointers outlive the call.
        let rc = unsafe {
            EnumServicesStatusExW(
                scm,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_ACTIVE,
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
            .filter(|s| s.ServiceStatusProcess.dwProcessId != 0)
            .map(|s| ServiceProcess {
                pid: s.ServiceStatusProcess.dwProcessId,
                // SAFETY: both point at NUL-terminated strings inside `buf`.
                name: unsafe { s.lpServiceName.to_string() }.unwrap_or_default(),
                // SAFETY: as above.
                display_name: unsafe { s.lpDisplayName.to_string() }.unwrap_or_default(),
            })
            .collect());
    }
    Err(SysError::Other { code: 0xEA, context: "EnumServicesStatusExW" })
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
}
