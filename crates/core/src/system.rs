use crate::SysError;

/// Static description of the machine, shown in the Summary view.
///
/// Deliberately excludes personal data (computer name, user name, serials).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemInfo {
    /// "Windows 11", "Windows 10"...
    pub os_name: String,
    /// "Pro", "Home"... (the registry `EditionID`, made readable).
    pub os_edition: String,
    /// Feature update, e.g. "23H2". Empty if unknown.
    pub os_display_version: String,
    /// Build and revision, e.g. 22631 and 4602.
    pub os_build: u32,
    pub os_revision: u32,
    pub cpu_name: String,
    pub logical_cpus: u32,
    pub total_ram_bytes: u64,
    pub chassis: ChassisKind,
}

/// Laptop vs desktop, inferred from the presence of a system battery.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChassisKind {
    Laptop,
    Desktop,
    Unknown,
}

/// UI language preferred by the user's Windows profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UiLanguage {
    Spanish,
    #[default]
    English,
}

/// Read-only source of [`SystemInfo`] (ARCHITECTURE §3).
pub trait SystemInfoSource: Send + Sync {
    /// May take a few milliseconds: call it from a worker thread, never from the UI thread.
    fn system_info(&self) -> Result<SystemInfo, SysError>;

    /// Cheap (no I/O): safe to call on the UI thread at start-up.
    fn ui_language(&self) -> UiLanguage;
}
