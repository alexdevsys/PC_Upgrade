//! Typed actions (SAFETY §3, ARCHITECTURE §6).
//!
//! Every change the app can make is one variant of the closed [`Action`] enum.
//! An action names a *subject* (a service, a task, a startup entry, a known
//! registry value, the power plan) and the state it should end up in. The
//! backend only has to read and write the subject's [`State`]: applying is
//! "read the prior state, write the target", reverting is "write the prior
//! state back". Nothing here touches Windows.

use serde::{Deserialize, Serialize};

use crate::SysError;
use crate::disk::Risk;
use crate::inventory::{StartKind, StartupLocation};

/// Start types the app may set. Boot/system drivers are never touched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceStart {
    Auto,
    AutoDelayed,
    Manual,
    Disabled,
}

impl ServiceStart {
    pub const ALL: [ServiceStart; 4] = [Self::Auto, Self::AutoDelayed, Self::Manual, Self::Disabled];

    /// `None` for drivers (`Boot`/`System`), which the app never changes. A
    /// trigger-started service is "manual": changing it keeps its triggers.
    pub fn from_kind(kind: StartKind) -> Option<Self> {
        match kind {
            StartKind::Auto => Some(Self::Auto),
            StartKind::AutoDelayed => Some(Self::AutoDelayed),
            StartKind::Manual | StartKind::ManualTrigger => Some(Self::Manual),
            StartKind::Disabled => Some(Self::Disabled),
            StartKind::Boot | StartKind::System => None,
        }
    }

    pub fn kind(self) -> StartKind {
        match self {
            Self::Auto => StartKind::Auto,
            Self::AutoDelayed => StartKind::AutoDelayed,
            Self::Manual => StartKind::Manual,
            Self::Disabled => StartKind::Disabled,
        }
    }
}

/// Registry hive of a [`KnownKey`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hive {
    CurrentUser,
    LocalMachine,
}

/// The closed list of registry values the app may write (WINDOWS_APIS §17).
/// Free registry paths are never accepted, from the UI or from the broker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KnownKey {
    /// Game Bar background recording (Game DVR).
    GameDvrEnabled,
    /// Game Bar app capture.
    AppCaptureEnabled,
    /// Visual effects preset (0 = let Windows choose ... 3 = custom).
    VisualFxSetting,
    /// Activity history policy.
    PublishUserActivities,
    /// Diagnostic data level policy.
    AllowTelemetry,
}

impl KnownKey {
    pub const ALL: [KnownKey; 5] = [
        Self::GameDvrEnabled,
        Self::AppCaptureEnabled,
        Self::VisualFxSetting,
        Self::PublishUserActivities,
        Self::AllowTelemetry,
    ];

    pub fn hive(self) -> Hive {
        match self {
            Self::GameDvrEnabled | Self::AppCaptureEnabled | Self::VisualFxSetting => Hive::CurrentUser,
            Self::PublishUserActivities | Self::AllowTelemetry => Hive::LocalMachine,
        }
    }

    /// Key path under the hive.
    pub fn path(self) -> &'static str {
        match self {
            Self::GameDvrEnabled => r"System\GameConfigStore",
            Self::AppCaptureEnabled => r"Software\Microsoft\Windows\CurrentVersion\GameDVR",
            Self::VisualFxSetting => r"Software\Microsoft\Windows\CurrentVersion\Explorer\VisualEffects",
            Self::PublishUserActivities => r"SOFTWARE\Policies\Microsoft\Windows\System",
            Self::AllowTelemetry => r"SOFTWARE\Policies\Microsoft\Windows\DataCollection",
        }
    }

    pub fn value_name(self) -> &'static str {
        match self {
            Self::GameDvrEnabled => "GameDVR_Enabled",
            Self::AppCaptureEnabled => "AppCaptureEnabled",
            Self::VisualFxSetting => "VisualFXSetting",
            Self::PublishUserActivities => "PublishUserActivities",
            Self::AllowTelemetry => "AllowTelemetry",
        }
    }

    /// Values the app may write (DWORD).
    pub fn allows(self, value: u32) -> bool {
        match self {
            Self::GameDvrEnabled | Self::AppCaptureEnabled | Self::PublishUserActivities => value <= 1,
            Self::VisualFxSetting | Self::AllowTelemetry => value <= 3,
        }
    }
}

/// One change, with the state its subject should end up in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    SetServiceStart {
        service: String,
        to: ServiceStart,
    },
    SetTaskEnabled {
        path: String,
        enabled: bool,
    },
    SetStartupEnabled {
        location: StartupLocation,
        name: String,
        enabled: bool,
    },
    SetRegistryDword {
        key: KnownKey,
        value: u32,
    },
    /// Power plan GUID, lower case `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`.
    SetPowerScheme {
        scheme: String,
    },
    /// Removes the selected content of a `cleanup.toml` entry (PLAN phase 7).
    /// Only the id crosses to the backend: the location comes from the
    /// built-in knowledge base, so no free path is ever accepted. `admin`
    /// must equal the entry's `needs_admin` (the backend checks it).
    CleanFolder {
        id: String,
        admin: bool,
        /// Delete instead of sending to the Recycle Bin (entry must allow it).
        permanent: bool,
    },
}

/// State of an action's subject: what is read before applying (the prior
/// state, kept in the journal) and what is written to apply or revert.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum State {
    ServiceStart(ServiceStart),
    Enabled(bool),
    /// `None` = the value does not exist (reverting deletes it again).
    Dword(Option<u32>),
    PowerScheme(String),
    /// What a cleanup entry currently selects. The target is zero: a step that
    /// finds nothing to clean is "no change".
    Files {
        files: u64,
        bytes: u64,
    },
}

/// Whether an applied action can be undone by the app (SAFETY §3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reversibility {
    Full,
    Partial,
    None,
}

impl Action {
    /// The state this action writes.
    pub fn target(&self) -> State {
        match self {
            Self::SetServiceStart { to, .. } => State::ServiceStart(*to),
            Self::SetTaskEnabled { enabled, .. } | Self::SetStartupEnabled { enabled, .. } => State::Enabled(*enabled),
            Self::SetRegistryDword { value, .. } => State::Dword(Some(*value)),
            Self::SetPowerScheme { scheme } => State::PowerScheme(scheme.clone()),
            Self::CleanFolder { .. } => State::Files { files: 0, bytes: 0 },
        }
    }

    /// Whether `state` is something this action's subject may be set to
    /// (its target, or a prior state being restored).
    pub fn accepts(&self, state: &State) -> bool {
        match (self, state) {
            (Self::SetServiceStart { .. }, State::ServiceStart(_)) => true,
            (Self::SetTaskEnabled { .. } | Self::SetStartupEnabled { .. }, State::Enabled(_)) => true,
            (Self::SetRegistryDword { key, .. }, State::Dword(v)) => v.is_none_or(|v| key.allows(v)),
            (Self::SetPowerScheme { .. }, State::PowerScheme(g)) => is_guid(g),
            // Files cannot be "written back": only the target (clean) is accepted.
            (Self::CleanFolder { .. }, State::Files { files: 0, bytes: 0 }) => true,
            _ => false,
        }
    }

    /// Intrinsic risk of the change itself. The UI raises it to the risk the
    /// knowledge base gives the subject, if higher.
    pub fn risk(&self) -> Risk {
        match self {
            Self::SetServiceStart { to: ServiceStart::Disabled, .. } => Risk::Medium,
            Self::SetTaskEnabled { path, enabled: false } if is_microsoft_task(path) => Risk::Medium,
            Self::CleanFolder { permanent: true, .. } => Risk::Medium,
            _ => Risk::Low,
        }
    }

    /// Settings write back exactly what they read. A cleanup cannot be undone
    /// by the app: recycled files are restored from the Recycle Bin by the user.
    pub fn reversibility(&self) -> Reversibility {
        match self {
            Self::CleanFolder { permanent: false, .. } => Reversibility::Partial,
            Self::CleanFolder { permanent: true, .. } => Reversibility::None,
            _ => Reversibility::Full,
        }
    }

    /// The app can restore the prior state itself.
    pub fn revertible(&self) -> bool {
        self.reversibility() == Reversibility::Full
    }

    /// Needs the elevated broker (ADR-005). Tasks are always routed there:
    /// most belong to the system or were registered by an elevated installer.
    pub fn needs_elevation(&self) -> bool {
        match self {
            Self::SetServiceStart { .. } | Self::SetTaskEnabled { .. } => true,
            Self::SetStartupEnabled { location, .. } => location.machine_wide(),
            Self::SetRegistryDword { key, .. } => key.hive() == Hive::LocalMachine,
            Self::SetPowerScheme { .. } => false,
            Self::CleanFolder { admin, .. } => *admin,
        }
    }

    /// Identifies the subject: two actions with the same key change the same thing.
    pub fn subject_key(&self) -> String {
        match self {
            Self::SetServiceStart { service, .. } => format!("svc:{}", service.to_ascii_lowercase()),
            Self::SetTaskEnabled { path, .. } => format!("task:{}", path.to_ascii_lowercase()),
            Self::SetStartupEnabled { location, name, .. } => format!("run:{location:?}:{}", name.to_ascii_lowercase()),
            Self::SetRegistryDword { key, .. } => format!("reg:{key:?}"),
            Self::SetPowerScheme { .. } => "power".to_owned(),
            Self::CleanFolder { id, .. } => format!("clean:{id}"),
        }
    }

    /// Checks every field before anything is read or written. The broker runs
    /// this on every request (ARCHITECTURE §7.4).
    pub fn validate(&self) -> Result<(), SysError> {
        match self {
            Self::SetServiceStart { service, .. } => {
                if !plain_text(service, 256) || service.contains(['\\', '/']) {
                    return Err(SysError::Invalid("service name"));
                }
            }
            Self::SetTaskEnabled { path, .. } => {
                let ok = plain_text(path, 1024)
                    && path.starts_with('\\')
                    && !path.contains('/')
                    && path[1..].split('\\').all(|part| !part.is_empty() && part != "." && part != "..");
                if !ok {
                    return Err(SysError::Invalid("task path"));
                }
            }
            Self::SetStartupEnabled { location, name, .. } => {
                if location.display_only() {
                    return Err(SysError::Invalid("startup location is display-only"));
                }
                if !plain_text(name, 260) {
                    return Err(SysError::Invalid("startup entry name"));
                }
            }
            Self::SetRegistryDword { key, value } => {
                if !key.allows(*value) {
                    return Err(SysError::Invalid("registry value out of range"));
                }
            }
            Self::SetPowerScheme { scheme } => {
                if !is_guid(scheme) {
                    return Err(SysError::Invalid("power scheme GUID"));
                }
            }
            Self::CleanFolder { id, .. } => {
                let kebab = id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
                if id.is_empty() || id.len() > 64 || !kebab {
                    return Err(SysError::Invalid("cleanup id"));
                }
            }
        }
        Ok(())
    }
}

fn is_microsoft_task(path: &str) -> bool {
    path.get(..11).is_some_and(|p| p.eq_ignore_ascii_case(r"\Microsoft\"))
}

/// Non-empty, at most `max` chars, no control characters.
fn plain_text(s: &str, max: usize) -> bool {
    !s.is_empty() && s.chars().count() <= max && !s.chars().any(char::is_control)
}

/// Lower-case `8-4-4-4-12` hex GUID, without braces.
pub fn is_guid(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    parts.len() == 5
        && parts
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(p, n)| p.len() == n && p.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn svc(name: &str) -> Action {
        Action::SetServiceStart { service: name.into(), to: ServiceStart::Manual }
    }

    #[test]
    fn json_round_trip_of_every_kind() {
        let actions = [
            svc("SysMain"),
            Action::SetTaskEnabled { path: r"\Vendor\Updater".into(), enabled: false },
            Action::SetStartupEnabled {
                location: StartupLocation::MachineRun { once: false, wow64: true },
                name: "Steam".into(),
                enabled: false,
            },
            Action::SetRegistryDword { key: KnownKey::GameDvrEnabled, value: 0 },
            Action::SetPowerScheme { scheme: "381b4222-f694-41f0-9685-ff5bb260df2e".into() },
        ];
        for a in actions {
            let json = serde_json::to_string(&a).unwrap();
            assert_eq!(serde_json::from_str::<Action>(&json).unwrap(), a, "{json}");
            assert!(a.validate().is_ok());
            assert!(a.accepts(&a.target()));
        }
        let s = serde_json::to_string(&State::Dword(None)).unwrap();
        assert_eq!(serde_json::from_str::<State>(&s).unwrap(), State::Dword(None));
    }

    #[test]
    fn unknown_kinds_and_free_registry_paths_do_not_deserialize() {
        assert!(serde_json::from_str::<Action>(r#"{"kind":"run_command","cmd":"x"}"#).is_err());
        let free = r#"{"kind":"set_registry_dword","key":"HKLM\\SOFTWARE\\X","value":1}"#;
        assert!(serde_json::from_str::<Action>(free).is_err());
    }

    #[test]
    fn validation_rejects_bad_fields() {
        assert!(svc("").validate().is_err());
        assert!(svc(r"..\evil").validate().is_err());
        assert!(svc("a\u{0}b").validate().is_err());
        for path in [r"Vendor\Task", r"\Vendor\..\Task", r"\Vendor\\Task", r"\Vendor/Task", r"\"] {
            let a = Action::SetTaskEnabled { path: path.into(), enabled: false };
            assert!(a.validate().is_err(), "{path}");
        }
        let policy = Action::SetStartupEnabled { location: StartupLocation::Policy, name: "x".into(), enabled: false };
        assert!(policy.validate().is_err());
        assert!(Action::SetRegistryDword { key: KnownKey::GameDvrEnabled, value: 2 }.validate().is_err());
        for g in ["{381b4222-f694-41f0-9685-ff5bb260df2e}", "381B4222-F694-41F0-9685-FF5BB260DF2E", "x"] {
            assert!(Action::SetPowerScheme { scheme: g.into() }.validate().is_err(), "{g}");
        }
    }

    #[test]
    fn accepts_only_matching_states() {
        let reg = Action::SetRegistryDword { key: KnownKey::AllowTelemetry, value: 1 };
        assert!(reg.accepts(&State::Dword(None)));
        assert!(reg.accepts(&State::Dword(Some(3))));
        assert!(!reg.accepts(&State::Dword(Some(4))));
        assert!(!reg.accepts(&State::Enabled(true)));
        assert!(!svc("x").accepts(&State::Enabled(false)));
    }

    #[test]
    fn elevation_and_risk() {
        assert!(svc("x").needs_elevation());
        let user_run = Action::SetStartupEnabled {
            location: StartupLocation::UserRun { once: false },
            name: "x".into(),
            enabled: false,
        };
        assert!(!user_run.needs_elevation());
        assert!(Action::SetRegistryDword { key: KnownKey::AllowTelemetry, value: 1 }.needs_elevation());
        assert!(!Action::SetRegistryDword { key: KnownKey::GameDvrEnabled, value: 0 }.needs_elevation());
        let ms = Action::SetTaskEnabled { path: r"\Microsoft\Windows\Defrag\ScheduledDefrag".into(), enabled: false };
        assert_eq!(ms.risk(), Risk::Medium);
        assert_eq!(Action::SetServiceStart { service: "x".into(), to: ServiceStart::Disabled }.risk(), Risk::Medium);
        assert_eq!(user_run.risk(), Risk::Low);
    }

    #[test]
    fn drivers_have_no_settable_start_type() {
        assert_eq!(ServiceStart::from_kind(StartKind::Boot), None);
        assert_eq!(ServiceStart::from_kind(StartKind::ManualTrigger), Some(ServiceStart::Manual));
        for s in ServiceStart::ALL {
            assert_eq!(ServiceStart::from_kind(s.kind()), Some(s));
        }
    }

    #[test]
    fn cleanup_actions_are_not_revertible_and_only_accept_clean() {
        let clean = Action::CleanFolder { id: "user-temp".into(), admin: false, permanent: false };
        assert!(clean.validate().is_ok());
        assert!(!clean.revertible());
        assert_eq!(clean.reversibility(), Reversibility::Partial);
        assert!(clean.accepts(&clean.target()));
        assert!(!clean.accepts(&State::Files { files: 3, bytes: 10 }));
        assert!(!clean.needs_elevation());
        let perm = Action::CleanFolder { id: "windows-temp".into(), admin: true, permanent: true };
        assert_eq!(perm.reversibility(), Reversibility::None);
        assert_eq!(perm.risk(), Risk::Medium);
        assert!(perm.needs_elevation());
        for bad in ["", "User-Temp", r"..\x", "a b"] {
            let a = Action::CleanFolder { id: bad.into(), admin: false, permanent: false };
            assert!(a.validate().is_err(), "{bad}");
        }
        let json = serde_json::to_string(&perm).unwrap();
        assert_eq!(serde_json::from_str::<Action>(&json).unwrap(), perm);
        let s = serde_json::to_string(&State::Files { files: 1, bytes: 2 }).unwrap();
        assert_eq!(serde_json::from_str::<State>(&s).unwrap(), State::Files { files: 1, bytes: 2 });
        // Free paths never deserialize.
        assert!(serde_json::from_str::<Action>(r#"{"kind":"clean_folder","path":"C:\\Windows"}"#).is_err());
    }

    #[test]
    fn subject_keys_ignore_case() {
        assert_eq!(svc("SysMain").subject_key(), svc("sysmain").subject_key());
    }
}
