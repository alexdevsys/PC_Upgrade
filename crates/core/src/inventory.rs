//! Read-only inventory of what starts with Windows (PLAN phase 5): startup
//! entries, scheduled tasks and services (WINDOWS_APIS §8-§10).
//!
//! Backends fill the raw lists; the helpers here (dependents, per-user
//! services, image names, `StartupApproved` decoding) are pure and tested
//! without Windows.

use std::collections::HashMap;

use crate::SysError;

/// Where a startup entry is registered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupLocation {
    /// `...\CurrentVersion\Run` (or `RunOnce`) of the current user.
    UserRun { once: bool },
    /// `HKLM\...\Run` (or `RunOnce`); `wow64` = the 32-bit view.
    MachineRun { once: bool, wow64: bool },
    /// The user's Startup folder.
    UserFolder,
    /// The all-users Startup folder.
    CommonFolder,
    /// `Policies\Explorer\Run` (set by policy: shown, never edited).
    Policy,
    /// `Winlogon` `Shell`/`Userinit` with a non-default value (shown, never edited).
    Winlogon,
}

impl StartupLocation {
    /// Changing it would need administrator rights.
    pub fn machine_wide(self) -> bool {
        matches!(self, Self::MachineRun { .. } | Self::CommonFolder | Self::Winlogon | Self::Policy)
    }

    /// Listed for the full picture only; the app never offers to change it.
    pub fn display_only(self) -> bool {
        matches!(
            self,
            Self::Policy | Self::Winlogon | Self::UserRun { once: true } | Self::MachineRun { once: true, .. }
        )
    }
}

/// Enabled state as Task Manager stores it in `Explorer\StartupApproved`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupState {
    Enabled,
    Disabled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupItem {
    pub location: StartupLocation,
    /// Registry value name, or the file name in a Startup folder.
    pub name: String,
    /// Command line (registry) or shortcut target + arguments (folder).
    pub command: String,
    /// Lower-case executable name parsed from the command, if any.
    pub image: Option<String>,
    pub state: StartupState,
}

/// Decodes a `StartupApproved` value: 12 bytes, the first one even = enabled,
/// odd = disabled (`0x02`/`0x03` in practice), then a FILETIME. A missing or
/// malformed value means "enabled" (Windows' own behaviour).
pub fn startup_approved_state(data: Option<&[u8]>) -> StartupState {
    match data.and_then(|d| d.first()) {
        Some(b) if b & 1 == 1 => StartupState::Disabled,
        _ => StartupState::Enabled,
    }
}

/// Lower-case executable name from a command line: the quoted path, or the
/// shortest prefix that ends in `.exe`/`.com`/`.bat`/`.cmd`, or the first token.
pub fn image_from_command(command: &str) -> Option<String> {
    let cmd = command.trim();
    let path = if let Some(rest) = cmd.strip_prefix('"') {
        rest.split('"').next().unwrap_or(rest)
    } else {
        let lower = cmd.to_ascii_lowercase();
        let end = [".exe", ".com", ".bat", ".cmd"]
            .iter()
            .filter_map(|ext| lower.find(ext).map(|i| i + ext.len()))
            .filter(|&i| lower.len() == i || lower.as_bytes()[i] == b' ')
            .min();
        match end {
            Some(i) => &cmd[..i],
            None => cmd.split(' ').next().unwrap_or(cmd),
        }
    };
    let name = path.rsplit(['\\', '/']).next()?.trim();
    (!name.is_empty()).then(|| name.to_ascii_lowercase())
}

/// What triggers a scheduled task (only the kinds the UI distinguishes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TriggerKind {
    Boot,
    Logon,
    Idle,
    Time,
    Event,
    SessionChange,
    Registration,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    Unknown,
    Disabled,
    Queued,
    Ready,
    Running,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledTask {
    /// Full path, e.g. `\Microsoft\Windows\Defrag\ScheduledDefrag`.
    pub path: String,
    pub enabled: bool,
    pub state: TaskState,
    pub hidden: bool,
    pub author: String,
    /// Executable actions (`path args`); COM handlers etc. are summarised.
    pub actions: Vec<String>,
    pub triggers: Vec<TriggerKind>,
    /// Runs with highest privileges.
    pub elevated: bool,
    /// Account it runs as (`SYSTEM`, a user, a group...).
    pub user: String,
    /// Seconds since the Unix epoch, if it ever ran / will run.
    pub last_run: Option<i64>,
    pub next_run: Option<i64>,
}

impl ScheduledTask {
    pub fn name(&self) -> &str {
        self.path.rsplit('\\').next().unwrap_or(&self.path)
    }

    /// Lives under `\Microsoft\` (Windows' own tasks).
    pub fn is_microsoft(&self) -> bool {
        self.path.get(..11).is_some_and(|p| p.eq_ignore_ascii_case(r"\Microsoft\"))
    }

    /// Starts at boot or logon: also shown next to the startup entries.
    pub fn runs_at_startup(&self) -> bool {
        self.triggers.iter().any(|t| matches!(t, TriggerKind::Boot | TriggerKind::Logon))
    }
}

/// Service start type, as shown in `services.msc`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StartKind {
    Boot,
    System,
    Auto,
    AutoDelayed,
    Manual,
    ManualTrigger,
    Disabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceState {
    Stopped,
    Running,
    Paused,
    /// Start, stop, pause or continue pending.
    Pending,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceInfo {
    pub name: String,
    pub display_name: String,
    /// Already resolved from `@dll,-id` references; may be empty.
    pub description: String,
    /// `None` if the configuration could not be read (access denied).
    pub start: Option<StartKind>,
    pub state: ServiceState,
    pub pid: u32,
    pub binary_path: String,
    pub account: String,
    /// Services this one needs (`+Group` entries are load-order groups).
    pub dependencies: Vec<String>,
    /// Services that need this one (filled by [`fill_dependents`]).
    pub dependents: Vec<String>,
    /// Per-user instance (`CDPUserSvc_1a2b3`) or its template.
    pub per_user: bool,
    pub config_denied: bool,
}

impl ServiceInfo {
    /// Name to look up in the knowledge base: the template for per-user instances.
    pub fn template_name(&self) -> &str {
        if self.per_user { user_service_template(&self.name) } else { &self.name }
    }

    /// Microsoft's own service, judged by its binary living in the Windows folder.
    pub fn in_windows_folder(&self) -> bool {
        let p = self.binary_path.trim_start_matches('"').to_ascii_lowercase();
        p.starts_with(r"c:\windows\") || p.starts_with(r"%systemroot%\") || p.starts_with(r"\systemroot\")
    }
}

/// `CDPUserSvc_1a2b3c` → `CDPUserSvc` (the suffix is the session LUID in hex).
pub fn user_service_template(name: &str) -> &str {
    match name.rsplit_once('_') {
        Some((base, suffix))
            if !base.is_empty() && !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            base
        }
        _ => name,
    }
}

/// Fills `dependents` from everybody's `dependencies` (cheaper than one
/// `EnumDependentServicesW` per service). Names compare case-insensitively.
pub fn fill_dependents(services: &mut [ServiceInfo]) {
    let index: HashMap<String, usize> =
        services.iter().enumerate().map(|(i, s)| (s.name.to_ascii_lowercase(), i)).collect();
    let mut found: Vec<Vec<String>> = vec![Vec::new(); services.len()];
    for s in services.iter() {
        for dep in &s.dependencies {
            if let Some(&i) = index.get(&dep.to_ascii_lowercase()) {
                found[i].push(s.name.clone());
            }
        }
    }
    for (s, mut deps) in services.iter_mut().zip(found) {
        deps.sort_by_key(|d| d.to_ascii_lowercase());
        s.dependents = deps;
    }
}

/// A list plus how many places could not be read (shown as "requires administrator").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing<T> {
    pub items: Vec<T>,
    pub inaccessible: u32,
}

impl<T> Default for Listing<T> {
    fn default() -> Self {
        Self { items: Vec::new(), inaccessible: 0 }
    }
}

/// Read-only inventories (ARCHITECTURE §3). Each call may take a second or
/// two (COM, ~300 services): always called from a worker thread.
pub trait InventorySource: Send + Sync {
    fn startup_items(&self) -> Result<Listing<StartupItem>, SysError>;
    fn scheduled_tasks(&self) -> Result<Listing<ScheduledTask>, SysError>;
    fn services(&self) -> Result<Listing<ServiceInfo>, SysError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_approved_bytes() {
        assert_eq!(startup_approved_state(Some(&[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])), StartupState::Enabled);
        assert_eq!(startup_approved_state(Some(&[3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8])), StartupState::Disabled);
        assert_eq!(startup_approved_state(Some(&[])), StartupState::Enabled);
        assert_eq!(startup_approved_state(None), StartupState::Enabled);
    }

    #[test]
    fn image_names_from_commands() {
        let cases = [
            (r#""C:\Program Files\Steam\steam.exe" -silent"#, Some("steam.exe")),
            (r"C:\Program Files\Realtek\Audio\RtkAudUService64.exe -background", Some("rtkauduservice64.exe")),
            (r"C:\Windows\system32\SecurityHealthSystray.exe", Some("securityhealthsystray.exe")),
            (r"C:\Users\x\AppData\Local\Discord\Update.exe --processStart Discord.exe", Some("update.exe")),
            ("rundll32.exe shell32.dll,Foo", Some("rundll32.exe")),
            ("notepad", Some("notepad")),
            ("   ", None),
        ];
        for (cmd, want) in cases {
            assert_eq!(image_from_command(cmd).as_deref(), want, "{cmd}");
        }
    }

    #[test]
    fn per_user_service_templates() {
        assert_eq!(user_service_template("CDPUserSvc_1a2b3c"), "CDPUserSvc");
        assert_eq!(user_service_template("Some_Service"), "Some_Service");
        assert_eq!(user_service_template("Plain"), "Plain");
        assert_eq!(user_service_template("_abc"), "_abc");
    }

    fn svc(name: &str, deps: &[&str]) -> ServiceInfo {
        ServiceInfo {
            name: name.into(),
            display_name: name.into(),
            description: String::new(),
            start: Some(StartKind::Manual),
            state: ServiceState::Stopped,
            pid: 0,
            binary_path: String::new(),
            account: String::new(),
            dependencies: deps.iter().map(|d| (*d).to_owned()).collect(),
            dependents: Vec::new(),
            per_user: false,
            config_denied: false,
        }
    }

    #[test]
    fn dependents_are_the_reverse_of_dependencies() {
        let mut list = vec![svc("RpcSs", &[]), svc("Spooler", &["rpcss", "http"]), svc("Fax", &["Spooler"])];
        fill_dependents(&mut list);
        assert_eq!(list[0].dependents, ["Spooler"]);
        assert_eq!(list[1].dependents, ["Fax"]);
        assert!(list[2].dependents.is_empty());
    }

    #[test]
    fn task_helpers() {
        let t = ScheduledTask {
            path: r"\Microsoft\Windows\Defrag\ScheduledDefrag".into(),
            enabled: true,
            state: TaskState::Ready,
            hidden: false,
            author: String::new(),
            actions: vec![],
            triggers: vec![TriggerKind::Time],
            elevated: true,
            user: "SYSTEM".into(),
            last_run: None,
            next_run: None,
        };
        assert_eq!(t.name(), "ScheduledDefrag");
        assert!(t.is_microsoft());
        assert!(!t.runs_at_startup());
    }

    #[test]
    fn location_flags() {
        assert!(StartupLocation::Policy.display_only() && StartupLocation::Policy.machine_wide());
        assert!(!StartupLocation::UserRun { once: false }.machine_wide());
        assert!(StartupLocation::CommonFolder.machine_wide() && !StartupLocation::CommonFolder.display_only());
    }
}
