//! Simulated backend (ARCHITECTURE §2): deterministic, in-memory scenarios used
//! by tests and by the `--demo` mode. Never touches the real system.

#![forbid(unsafe_code)]

use std::sync::Arc;

use pcu_core::{Backend, ChassisKind, SysError, SystemInfo, SystemInfoSource, UiLanguage};

const GIB: u64 = 1024 * 1024 * 1024;

/// A named machine description. Later phases add processes, disks, services...
#[derive(Debug, Clone)]
pub struct Scenario {
    pub system: SystemInfo,
    pub language: UiLanguage,
}

impl Scenario {
    /// Mid-range gaming desktop on Windows 11.
    pub fn gaming_desktop() -> Self {
        Self {
            system: SystemInfo {
                os_name: "Windows 11".into(),
                os_edition: "Pro".into(),
                os_display_version: "24H2".into(),
                os_build: 26100,
                os_revision: 2605,
                cpu_name: "Demo CPU 8-Core @ 3.8 GHz".into(),
                logical_cpus: 16,
                total_ram_bytes: 32 * GIB,
                chassis: ChassisKind::Desktop,
            },
            language: UiLanguage::Spanish,
        }
    }

    /// Older laptop with little RAM on Windows 10.
    pub fn low_ram_laptop() -> Self {
        Self {
            system: SystemInfo {
                os_name: "Windows 10".into(),
                os_edition: "Home".into(),
                os_display_version: "22H2".into(),
                os_build: 19045,
                os_revision: 5011,
                cpu_name: "Demo CPU 2-Core @ 2.1 GHz".into(),
                logical_cpus: 4,
                total_ram_bytes: 4 * GIB,
                chassis: ChassisKind::Laptop,
            },
            language: UiLanguage::English,
        }
    }
}

/// In-memory implementation of every read-only source.
#[derive(Debug)]
pub struct FakeSystem {
    scenario: Scenario,
    fail_with: Option<SysError>,
}

impl FakeSystem {
    pub fn new(scenario: Scenario) -> Self {
        Self { scenario, fail_with: None }
    }

    /// Makes every fallible call return `err`, to test error paths in the UI.
    pub fn failing(scenario: Scenario, err: SysError) -> Self {
        Self { scenario, fail_with: Some(err) }
    }
}

impl SystemInfoSource for FakeSystem {
    fn system_info(&self) -> Result<SystemInfo, SysError> {
        match &self.fail_with {
            Some(e) => Err(e.clone()),
            None => Ok(self.scenario.system.clone()),
        }
    }

    fn ui_language(&self) -> UiLanguage {
        self.scenario.language
    }
}

/// Builds a complete [`Backend`] from a scenario.
pub fn backend(scenario: Scenario) -> Backend {
    Backend { name: "demo", system: Arc::new(FakeSystem::new(scenario)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenarios_are_plausible() {
        for s in [Scenario::gaming_desktop(), Scenario::low_ram_laptop()] {
            let info = FakeSystem::new(s).system_info().unwrap();
            assert!(info.logical_cpus > 0);
            assert!(info.total_ram_bytes >= GIB);
            assert!(info.os_build >= 10240, "Windows 10 or later");
        }
    }

    #[test]
    fn failing_backend_reports_the_configured_error() {
        let f = FakeSystem::failing(Scenario::gaming_desktop(), SysError::AccessDenied);
        assert_eq!(f.system_info(), Err(SysError::AccessDenied));
    }

    #[test]
    fn backend_is_named_demo() {
        assert_eq!(backend(Scenario::low_ram_laptop()).name, "demo");
    }
}
