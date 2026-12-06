//! Current state of an action's subject (PLAN phase 6). Read-only and part of
//! every build: previews and dry runs work without the `apply` feature.

use pcu_core::SysError;
use pcu_core::action::{Action, Hive, KnownKey, ServiceStart, State};
use pcu_core::batch::StateReader;
use windows::Win32::Foundation::{ERROR_SUCCESS, HLOCAL, LocalFree};
use windows::Win32::System::Power::PowerGetActiveScheme;
use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows::core::{GUID, HSTRING, PCWSTR};

use crate::registry::{map_win32, read_dword};

#[derive(Debug, Clone, Copy, Default)]
pub struct WindowsActionState;

pub(crate) fn hive(key: KnownKey) -> HKEY {
    match key.hive() {
        Hive::CurrentUser => HKEY_CURRENT_USER,
        Hive::LocalMachine => HKEY_LOCAL_MACHINE,
    }
}

/// `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx` in lower case (the form actions use).
pub(crate) fn guid_string(g: &GUID) -> String {
    let d = g.data4;
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g.data1, g.data2, g.data3, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]
    )
}

/// Inverse of [`guid_string`]; `None` unless the text is a valid GUID.
#[cfg(any(feature = "apply", test))]
pub(crate) fn parse_guid(s: &str) -> Option<GUID> {
    if !pcu_core::action::is_guid(s) {
        return None;
    }
    let hex: String = s.chars().filter(|c| *c != '-').collect();
    u128::from_str_radix(&hex, 16).ok().map(GUID::from_u128)
}

fn active_power_scheme() -> Result<String, SysError> {
    let mut p: *mut GUID = std::ptr::null_mut();
    // SAFETY: `p` is a valid out pointer; on success it points to a GUID
    // allocated by the system that must be released with LocalFree.
    let rc = unsafe { PowerGetActiveScheme(None, &mut p) };
    if rc != ERROR_SUCCESS || p.is_null() {
        return Err(map_win32(rc, "PowerGetActiveScheme"));
    }
    // SAFETY: `p` is non-null and points to a GUID (checked above).
    let text = guid_string(unsafe { &*p });
    // SAFETY: frees the system allocation exactly once.
    unsafe { LocalFree(Some(HLOCAL(p.cast()))) };
    Ok(text)
}

impl StateReader for WindowsActionState {
    fn read_state(&self, action: &Action) -> Result<State, SysError> {
        action.validate()?;
        match action {
            Action::SetServiceStart { service, .. } => {
                let kind = crate::services::service_start(service)?;
                ServiceStart::from_kind(kind).map(State::ServiceStart).ok_or(SysError::Unsupported)
            }
            Action::SetTaskEnabled { path, .. } => crate::tasks::task_enabled(path).map(State::Enabled),
            Action::SetStartupEnabled { location, name, .. } => {
                crate::startup::entry_enabled(*location, name).map(State::Enabled)
            }
            Action::SetRegistryDword { key, .. } => {
                let path = HSTRING::from(key.path());
                let name = HSTRING::from(key.value_name());
                match read_dword(hive(*key), PCWSTR(path.as_ptr()), PCWSTR(name.as_ptr())) {
                    Ok(v) => Ok(State::Dword(Some(v))),
                    Err(SysError::NotFound) => Ok(State::Dword(None)),
                    Err(e) => Err(e),
                }
            }
            Action::SetPowerScheme { .. } => active_power_scheme().map(State::PowerScheme),
            Action::CleanFolder { id, admin, .. } => {
                crate::cleanup::tally(id, *admin).map(|t| State::Files { files: t.files, bytes: t.bytes })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use pcu_core::inventory::InventorySource;

    use super::*;
    use crate::WindowsInventory;

    #[test]
    fn guid_text_round_trip() {
        let s = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
        assert_eq!(guid_string(&parse_guid(s).unwrap()), s);
        assert!(parse_guid("{8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c}").is_none());
    }

    /// Live, read-only: previews of real subjects can be read without admin.
    #[test]
    fn reads_live_states() {
        let r = WindowsActionState;
        let scheme = r.read_state(&Action::SetPowerScheme { scheme: "381b4222-f694-41f0-9685-ff5bb260df2e".into() });
        assert!(matches!(scheme, Ok(State::PowerScheme(ref g)) if pcu_core::action::is_guid(g)), "{scheme:?}");
        for key in KnownKey::ALL {
            let s = r.read_state(&Action::SetRegistryDword { key, value: 0 });
            assert!(matches!(s, Ok(State::Dword(_))), "{key:?}: {s:?}");
        }
        let missing = Action::SetServiceStart { service: "pcu-no-such-service".into(), to: ServiceStart::Manual };
        assert_eq!(r.read_state(&missing), Err(SysError::NotFound));
        let inv = WindowsInventory;
        let svc = inv.services().unwrap().items.into_iter().find(|s| s.name.eq_ignore_ascii_case("Spooler"));
        if let Some(svc) = svc.filter(|s| !s.config_denied) {
            let a = Action::SetServiceStart { service: svc.name.clone(), to: ServiceStart::Manual };
            let expected = svc.start.and_then(ServiceStart::from_kind).map(State::ServiceStart);
            assert_eq!(r.read_state(&a).ok(), expected);
        }
        let ghost_task = Action::SetTaskEnabled { path: r"\pcu-no-such-task".into(), enabled: false };
        assert_eq!(r.read_state(&ghost_task), Err(SysError::NotFound));
        for item in inv.startup_items().unwrap().items.into_iter().filter(|i| !i.location.display_only()) {
            let a = Action::SetStartupEnabled { location: item.location, name: item.name.clone(), enabled: true };
            let expected = item.state == pcu_core::inventory::StartupState::Enabled;
            assert_eq!(r.read_state(&a), Ok(State::Enabled(expected)), "{}", item.name);
        }
    }
}
