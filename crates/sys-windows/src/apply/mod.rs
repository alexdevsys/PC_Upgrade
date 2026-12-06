//! Write paths (SAFETY §2): compiled only with the `apply` feature.
//!
//! [`LocalApplier`] writes in the current process: unelevated in the app for
//! actions that do not need administrator rights, elevated inside the broker
//! for the rest. [`ElevationRouter`] is what the app uses: it sends each
//! action to the right one and starts the broker (one UAC prompt per run) the
//! first time an elevated action or a restore point is needed (ADR-005).
//!
//! Nothing here is ever run by the tests against the real system.

mod broker;
mod clean;

use std::sync::{Mutex, PoisonError};

use pcu_core::SysError;
use pcu_core::action::{Action, ServiceStart, State};
use pcu_core::batch::{Applier, StateReader};
use pcu_core::broker::BrokerClient;
use pcu_core::journal::RestorePoint;
use windows::Win32::Foundation::VARIANT_BOOL;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_SERVICE_DISABLED, ERROR_SUCCESS, FILETIME, HANDLE, WIN32_ERROR,
};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Power::PowerSetActiveScheme;
use windows::Win32::System::Registry::{
    HKEY, KEY_SET_VALUE, KEY_WOW64_64KEY, REG_BINARY, REG_DWORD, REG_OPTION_NON_VOLATILE, RegCloseKey, RegCreateKeyExW,
    RegDeleteValueW, RegSetValueExW,
};
use windows::Win32::System::Restore::{
    BEGIN_SYSTEM_CHANGE, END_SYSTEM_CHANGE, MODIFY_SETTINGS, RESTOREPOINTINFOW, SRSetRestorePointW, STATEMGRSTATUS,
};
use windows::Win32::System::Services::{
    ChangeServiceConfig2W, ChangeServiceConfigW, ENUM_SERVICE_TYPE, OpenSCManagerW, OpenServiceW, SC_MANAGER_CONNECT,
    SERVICE_AUTO_START, SERVICE_CHANGE_CONFIG, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, SERVICE_DELAYED_AUTO_START_INFO,
    SERVICE_DEMAND_START, SERVICE_DISABLED, SERVICE_ERROR, SERVICE_NO_CHANGE, SERVICE_QUERY_CONFIG,
};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{HSTRING, PCWSTR};

pub use broker::run_broker;

use crate::registry::map_win32;
use crate::services::Handle;
use crate::state::{WindowsActionState, hive, parse_guid};

/// Version both ends of the pipe must share (same exe).
pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Whether this process already runs elevated (e.g. "Run as administrator").
pub fn process_is_elevated() -> bool {
    let mut token = HANDLE::default();
    // SAFETY: query-only token of the current process; closed below.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.is_err() {
        return false;
    }
    let mut elevation = TOKEN_ELEVATION::default();
    let mut len = 0u32;
    // SAFETY: `elevation` is a writable TOKEN_ELEVATION of the size passed.
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            u32::try_from(size_of::<TOKEN_ELEVATION>()).unwrap_or(4),
            &mut len,
        )
    }
    .is_ok();
    // SAFETY: closes the token opened above exactly once.
    let _ = unsafe { CloseHandle(token) };
    ok && elevation.TokenIsElevated != 0
}

/// Writes in the current process, with whatever rights it has.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalApplier;

fn check(rc: WIN32_ERROR, context: &'static str) -> Result<(), SysError> {
    if rc == ERROR_SUCCESS { Ok(()) } else { Err(map_win32(rc, context)) }
}

fn win_err(e: &windows::core::Error, context: &'static str) -> SysError {
    match WIN32_ERROR::from_error(e) {
        Some(w) => map_win32(w, context),
        None => SysError::Other { code: i64::from(e.code().0), context },
    }
}

/// Opens (creating if needed) `path` under `root` for writing values, 64-bit view.
fn create_key(root: HKEY, path: &str) -> Result<HKEY, SysError> {
    let mut key = HKEY::default();
    // SAFETY: valid root and NUL-terminated path; `key` is a valid out pointer
    // and is closed by the caller.
    let rc = unsafe {
        RegCreateKeyExW(
            root,
            &HSTRING::from(path),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            None,
            &mut key,
            None,
        )
    };
    check(rc, "RegCreateKeyExW").map(|()| key)
}

fn with_key(root: HKEY, path: &str, f: impl FnOnce(HKEY) -> Result<(), SysError>) -> Result<(), SysError> {
    let key = create_key(root, path)?;
    let r = f(key);
    // SAFETY: closes the key opened by `create_key` exactly once.
    let _ = unsafe { RegCloseKey(key) };
    r
}

fn set_dword(root: HKEY, path: &str, name: &str, value: Option<u32>) -> Result<(), SysError> {
    with_key(root, path, |key| {
        let name = HSTRING::from(name);
        match value {
            Some(v) => {
                let data = v.to_le_bytes();
                // SAFETY: open key, NUL-terminated name, 4 bytes of data.
                let rc = unsafe { RegSetValueExW(key, &name, None, REG_DWORD, Some(&data)) };
                check(rc, "RegSetValueExW")
            }
            None => {
                // SAFETY: open key, NUL-terminated name.
                let rc = unsafe { RegDeleteValueW(key, &name) };
                if rc == ERROR_FILE_NOT_FOUND { Ok(()) } else { check(rc, "RegDeleteValueW") }
            }
        }
    })
}

/// Task Manager's format: 12 bytes, `0x02` (enabled) or `0x03` (disabled),
/// three zero bytes, then the FILETIME of the change (zero when enabling).
fn set_startup_approved(root: HKEY, key: &str, name: &str, enabled: bool) -> Result<(), SysError> {
    let mut data = [0u8; 12];
    if enabled {
        data[0] = 0x02;
    } else {
        data[0] = 0x03;
        // SAFETY: plain call that only returns the current time.
        let FILETIME { dwLowDateTime: lo, dwHighDateTime: hi } = unsafe { GetSystemTimeAsFileTime() };
        data[4..8].copy_from_slice(&lo.to_le_bytes());
        data[8..12].copy_from_slice(&hi.to_le_bytes());
    }
    with_key(root, key, |k| {
        // SAFETY: open key, NUL-terminated name, 12 bytes of data.
        check(unsafe { RegSetValueExW(k, &HSTRING::from(name), None, REG_BINARY, Some(&data)) }, "RegSetValueExW")
    })
}

fn set_service_start(name: &str, to: ServiceStart) -> Result<(), SysError> {
    // SAFETY: local SCM, connect access only.
    let scm = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }
        .map(Handle)
        .map_err(|e| win_err(&e, "OpenSCManagerW"))?;
    // SAFETY: valid SCM handle and NUL-terminated name; change-config access only.
    let svc = unsafe { OpenServiceW(scm.0, &HSTRING::from(name), SERVICE_CHANGE_CONFIG | SERVICE_QUERY_CONFIG) }
        .map(Handle)
        .map_err(|e| win_err(&e, "OpenServiceW"))?;
    let start = match to {
        ServiceStart::Auto | ServiceStart::AutoDelayed => SERVICE_AUTO_START,
        ServiceStart::Manual => SERVICE_DEMAND_START,
        ServiceStart::Disabled => SERVICE_DISABLED,
    };
    // SAFETY: valid service handle; every other setting is left unchanged
    // (SERVICE_NO_CHANGE / null pointers), triggers included.
    unsafe {
        ChangeServiceConfigW(
            svc.0,
            ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
            start,
            SERVICE_ERROR(SERVICE_NO_CHANGE),
            PCWSTR::null(),
            PCWSTR::null(),
            None,
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
        )
    }
    .map_err(|e| win_err(&e, "ChangeServiceConfigW"))?;
    // The delayed flag only means something for automatic services.
    if matches!(to, ServiceStart::Auto | ServiceStart::AutoDelayed) {
        let info = SERVICE_DELAYED_AUTO_START_INFO { fDelayedAutostart: (to == ServiceStart::AutoDelayed).into() };
        // SAFETY: valid handle; `info` outlives the call.
        unsafe { ChangeServiceConfig2W(svc.0, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, Some((&raw const info).cast())) }
            .map_err(|e| win_err(&e, "ChangeServiceConfig2W"))?;
    }
    Ok(())
}

fn set_task_enabled(path: &str, enabled: bool) -> Result<(), SysError> {
    let root = crate::tasks::connect()?;
    let task = root.task(path)?;
    // SAFETY: setter on a valid registered task. Tasks are never deleted.
    unsafe { task.SetEnabled(VARIANT_BOOL::from(enabled)) }
        .map_err(|e| crate::tasks::com_err(&e, "IRegisteredTask::put_Enabled"))
}

fn set_power_scheme(guid: &str) -> Result<(), SysError> {
    let g = parse_guid(guid).ok_or(SysError::Invalid("power scheme GUID"))?;
    // SAFETY: `g` is a valid GUID that outlives the call.
    check(unsafe { PowerSetActiveScheme(None, Some(&raw const g)) }, "PowerSetActiveScheme")
}

/// Creates a restore point (WINDOWS_APIS §14). Needs elevation.
fn restore_point(description: &str) -> Result<RestorePoint, SysError> {
    // The struct is packed: build the text apart and copy it in whole.
    let mut text = [0u16; 256];
    for (dst, src) in text.iter_mut().zip(description.encode_utf16().take(63)) {
        *dst = src;
    }
    let mut info = RESTOREPOINTINFOW {
        dwEventType: BEGIN_SYSTEM_CHANGE,
        dwRestorePtType: MODIFY_SETTINGS,
        llSequenceNumber: 0,
        szDescription: text,
    };
    let mut status = STATEMGRSTATUS::default();
    // SAFETY: both structs are valid and live for the call.
    if !unsafe { SRSetRestorePointW(&raw const info, &raw mut status) }.as_bool() {
        let code = { status.nStatus };
        return if code == ERROR_SERVICE_DISABLED {
            Ok(RestorePoint::ProtectionDisabled)
        } else {
            Err(map_win32(code, "SRSetRestorePointW"))
        };
    }
    info.dwEventType = END_SYSTEM_CHANGE;
    info.llSequenceNumber = status.llSequenceNumber;
    // SAFETY: as above; closes the change opened by the first call.
    let _ = unsafe { SRSetRestorePointW(&raw const info, &raw mut status) };
    Ok(RestorePoint::Created)
}

impl StateReader for LocalApplier {
    fn read_state(&self, action: &Action) -> Result<State, SysError> {
        WindowsActionState.read_state(action)
    }
}

impl Applier for LocalApplier {
    fn write_state(&self, action: &Action, state: &State) -> Result<(), SysError> {
        action.validate()?;
        if !action.accepts(state) {
            return Err(SysError::Invalid("state"));
        }
        match (action, state) {
            (Action::SetServiceStart { service, .. }, State::ServiceStart(to)) => set_service_start(service, *to),
            (Action::SetTaskEnabled { path, .. }, State::Enabled(on)) => set_task_enabled(path, *on),
            (Action::SetStartupEnabled { location, name, .. }, State::Enabled(on)) => {
                // The entry must exist: the app never creates startup entries.
                crate::startup::entry_enabled(*location, name)?;
                let (root, key) = crate::startup::approved_key(*location).ok_or(SysError::Unsupported)?;
                set_startup_approved(root, &key, name, *on)
            }
            (Action::SetRegistryDword { key, .. }, State::Dword(v)) => {
                set_dword(hive(*key), key.path(), key.value_name(), *v)
            }
            (Action::SetPowerScheme { .. }, State::PowerScheme(g)) => set_power_scheme(g),
            (Action::CleanFolder { id, admin, permanent }, State::Files { .. }) => clean::clean(id, *admin, *permanent),
            _ => Err(SysError::Invalid("state")),
        }
    }

    fn create_restore_point(&self, description: &str) -> Result<RestorePoint, SysError> {
        restore_point(description)
    }

    fn elevated(&self) -> bool {
        process_is_elevated()
    }
}

/// The app's [`Applier`]: unelevated actions run here, the rest (and restore
/// points) go to the broker, started on first need.
#[derive(Debug, Default)]
pub struct ElevationRouter {
    broker: Mutex<Option<BrokerClient<broker::PipeStream>>>,
}

impl ElevationRouter {
    pub fn new() -> Self {
        Self::default()
    }

    fn elevated_call<T>(&self, f: impl FnOnce(&dyn Applier) -> Result<T, SysError>) -> Result<T, SysError> {
        if process_is_elevated() {
            return f(&LocalApplier);
        }
        let mut guard = self.broker.lock().unwrap_or_else(PoisonError::into_inner);
        if guard.is_none() {
            *guard = Some(broker::launch()?);
        }
        let client = guard.as_ref().ok_or(SysError::Cancelled)?;
        let result = f(client);
        // A broken pipe (broker gone): drop it so the next call can start a new one.
        if matches!(
            result,
            Err(SysError::Other { context: "elevated helper connection" | "elevated helper closed", .. })
        ) {
            *guard = None;
        }
        result
    }
}

impl StateReader for ElevationRouter {
    fn read_state(&self, action: &Action) -> Result<State, SysError> {
        // Reading never needs the broker, except where Windows denies it to a standard user.
        match LocalApplier.read_state(action) {
            Err(SysError::AccessDenied) if action.needs_elevation() => self.elevated_call(|a| a.read_state(action)),
            other => other,
        }
    }
}

impl Applier for ElevationRouter {
    fn write_state(&self, action: &Action, state: &State) -> Result<(), SysError> {
        if action.needs_elevation() {
            self.elevated_call(|a| a.write_state(action, state))
        } else {
            LocalApplier.write_state(action, state)
        }
    }

    fn create_restore_point(&self, description: &str) -> Result<RestorePoint, SysError> {
        self.elevated_call(|a| a.create_restore_point(description))
    }

    fn elevated(&self) -> bool {
        process_is_elevated() || self.broker.lock().unwrap_or_else(PoisonError::into_inner).is_some()
    }
}
