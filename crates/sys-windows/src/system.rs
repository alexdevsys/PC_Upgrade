//! `SystemInfoSource` for Windows: registry + a few cheap kernel32 queries.

use pcu_core::{ChassisKind, SysError, SystemInfo, SystemInfoSource, UiLanguage};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount};
use windows::core::w;

use crate::registry::{read_dword, read_string};

const CURRENT_VERSION: windows::core::PCWSTR = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
const CPU0: windows::core::PCWSTR = w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0");

/// First build number of Windows 11; `ProductName` still says "Windows 10" there.
const WIN11_FIRST_BUILD: u32 = 22000;
const LANG_SPANISH: u16 = 0x0a;
/// `SYSTEM_POWER_STATUS::BatteryFlag` values.
const BATTERY_NONE: u8 = 128;
const BATTERY_UNKNOWN: u8 = 255;

/// Read-only system information from the live machine.
#[derive(Debug, Clone, Copy, Default)]
pub struct WindowsSystem;

impl SystemInfoSource for WindowsSystem {
    fn system_info(&self) -> Result<SystemInfo, SysError> {
        let build: u32 =
            read_string(HKEY_LOCAL_MACHINE, CURRENT_VERSION, w!("CurrentBuildNumber"))?.parse().unwrap_or(0);
        let edition = read_string(HKEY_LOCAL_MACHINE, CURRENT_VERSION, w!("EditionID")).unwrap_or_default();

        Ok(SystemInfo {
            os_name: os_name(build).to_owned(),
            os_edition: readable_edition(&edition).to_owned(),
            os_display_version: read_string(HKEY_LOCAL_MACHINE, CURRENT_VERSION, w!("DisplayVersion"))
                .unwrap_or_default(),
            os_build: build,
            os_revision: read_dword(HKEY_LOCAL_MACHINE, CURRENT_VERSION, w!("UBR")).unwrap_or(0),
            cpu_name: read_string(HKEY_LOCAL_MACHINE, CPU0, w!("ProcessorNameString")).unwrap_or_default(),
            // SAFETY: no pointers involved.
            logical_cpus: unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) },
            total_ram_bytes: total_ram()?,
            chassis: chassis(),
        })
    }

    fn ui_language(&self) -> UiLanguage {
        // SAFETY: no arguments, no pointers.
        let langid = unsafe { GetUserDefaultUILanguage() };
        language_from_langid(langid)
    }
}

fn os_name(build: u32) -> &'static str {
    if build >= WIN11_FIRST_BUILD { "Windows 11" } else { "Windows 10" }
}

fn readable_edition(edition_id: &str) -> &str {
    match edition_id {
        "Core" => "Home",
        "CoreSingleLanguage" => "Home Single Language",
        "CoreN" => "Home N",
        "Professional" => "Pro",
        "ProfessionalN" => "Pro N",
        "ProfessionalWorkstation" => "Pro for Workstations",
        "ProfessionalEducation" => "Pro Education",
        other => other,
    }
}

fn language_from_langid(langid: u16) -> UiLanguage {
    // PRIMARYLANGID: low 10 bits.
    if langid & 0x3ff == LANG_SPANISH { UiLanguage::Spanish } else { UiLanguage::English }
}

fn total_ram() -> Result<u64, SysError> {
    let mut status =
        MEMORYSTATUSEX { dwLength: u32::try_from(size_of::<MEMORYSTATUSEX>()).unwrap_or(0), ..Default::default() };
    // SAFETY: `status` is a valid MEMORYSTATUSEX with `dwLength` set, as the API requires.
    unsafe { GlobalMemoryStatusEx(&mut status) }
        .map_err(|e| SysError::Other { code: i64::from(e.code().0), context: "GlobalMemoryStatusEx" })?;
    Ok(status.ullTotalPhys)
}

fn chassis() -> ChassisKind {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: `status` is a valid, writable SYSTEM_POWER_STATUS.
    if unsafe { GetSystemPowerStatus(&mut status) }.is_err() {
        return ChassisKind::Unknown;
    }
    match status.BatteryFlag {
        BATTERY_NONE => ChassisKind::Desktop,
        BATTERY_UNKNOWN => ChassisKind::Unknown,
        _ => ChassisKind::Laptop,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_11_is_detected_by_build() {
        assert_eq!(os_name(19045), "Windows 10");
        assert_eq!(os_name(22000), "Windows 11");
        assert_eq!(os_name(26100), "Windows 11");
    }

    #[test]
    fn editions_are_made_readable() {
        assert_eq!(readable_edition("Core"), "Home");
        assert_eq!(readable_edition("Professional"), "Pro");
        assert_eq!(readable_edition("Enterprise"), "Enterprise");
    }

    #[test]
    fn spanish_variants_map_to_spanish() {
        assert_eq!(language_from_langid(0x0c0a), UiLanguage::Spanish); // es-ES
        assert_eq!(language_from_langid(0x080a), UiLanguage::Spanish); // es-MX
        assert_eq!(language_from_langid(0x0409), UiLanguage::English); // en-US
        assert_eq!(language_from_langid(0x040c), UiLanguage::English); // fr-FR -> fallback
    }

    /// Reads the live machine. Read-only: registry queries and kernel32 getters.
    #[test]
    fn live_system_info_is_plausible() {
        let info = WindowsSystem.system_info().expect("system info");
        assert!(info.os_build >= 10240, "build {}", info.os_build);
        assert!(info.logical_cpus >= 1);
        assert!(info.total_ram_bytes >= 512 * 1024 * 1024);
        assert!(!info.cpu_name.is_empty());
    }
}
