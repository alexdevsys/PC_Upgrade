//! UI strings (ADR-010): one `Strings` struct, one `static` per language.
//! A text missing in a language is a compile error.

mod changes;
mod disk;
mod en;
mod es;
mod findings;
mod inventory;

pub use changes::{describe, error_text, mode_label, restore_point_text, revert_text, state_text, step_text};
pub use disk::{cleanup_text, format_count, media_label, risk_label, storage_finding_text};
pub use findings::{FindingText, finding_text};
pub use inventory::{
    advice_label, condition_label, format_datetime, location_label, profile_label, service_state_label, start_label,
    startup_state_label, task_state_label, trigger_label,
};

use pcu_core::UiLanguage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Es,
    En,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::Es, Lang::En];

    pub fn strings(self) -> &'static Strings {
        match self {
            Lang::Es => &es::ES,
            Lang::En => &en::EN,
        }
    }

    /// Name of the language in itself (for the selector).
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::Es => "Español",
            Lang::En => "English",
        }
    }

    pub fn from_system(lang: UiLanguage) -> Self {
        match lang {
            UiLanguage::Spanish => Lang::Es,
            UiLanguage::English => Lang::En,
        }
    }

    pub fn decimal_separator(self) -> char {
        match self {
            Lang::Es => ',',
            Lang::En => '.',
        }
    }
}

/// Every fixed UI text. Field names are the keys.
#[derive(Debug)]
pub struct Strings {
    // Navigation
    pub nav_summary: &'static str,
    pub nav_performance: &'static str,
    pub nav_disks: &'static str,
    pub nav_startup: &'static str,
    pub nav_services: &'static str,
    pub nav_optimize: &'static str,
    pub nav_history: &'static str,
    pub nav_settings: &'static str,

    // Mode badge (SAFETY §1)
    pub mode_read_only: &'static str,
    pub mode_dry_run: &'static str,
    pub mode_apply: &'static str,
    pub mode_tooltip_no_apply: &'static str,
    pub mode_tooltip_apply: &'static str,
    pub demo_badge: &'static str,
    pub demo_tooltip: &'static str,

    // Summary
    pub summary_title: &'static str,
    pub loading: &'static str,
    pub field_os: &'static str,
    pub field_build: &'static str,
    pub field_cpu: &'static str,
    pub field_threads: &'static str,
    pub field_ram: &'static str,
    pub field_chassis: &'static str,
    pub chassis_laptop: &'static str,
    pub chassis_desktop: &'static str,
    pub chassis_unknown: &'static str,
    pub error_loading: &'static str,
    pub requires_admin: &'static str,
    pub retry: &'static str,

    // Placeholders
    pub coming_soon: &'static str,

    // Settings
    pub settings_language: &'static str,
    pub settings_theme: &'static str,
    pub theme_system: &'static str,
    pub theme_light: &'static str,
    pub theme_dark: &'static str,
    pub settings_about: &'static str,
    pub about_text: &'static str,

    // Performance view
    pub tab_apps: &'static str,
    pub tab_processes: &'static str,
    pub tab_system: &'static str,
    pub tab_diagnosis: &'static str,
    pub perf_interval: &'static str,
    pub perf_gpu: &'static str,
    pub perf_gpu_tooltip: &'static str,
    pub perf_waiting: &'static str,
    pub perf_error: &'static str,
    pub col_name: &'static str,
    pub col_publisher: &'static str,
    pub col_processes: &'static str,
    pub col_cpu: &'static str,
    pub col_memory: &'static str,
    pub col_memory_tooltip: &'static str,
    pub col_working_set: &'static str,
    pub col_commit: &'static str,
    pub col_io: &'static str,
    pub col_io_tooltip: &'static str,
    pub col_gpu: &'static str,
    pub col_pid: &'static str,
    pub col_threads: &'static str,
    pub col_handles: &'static str,
    pub kind_service: &'static str,
    pub kind_windows: &'static str,
    pub filter_hint: &'static str,
    pub group_processes_of: &'static str,
    pub select_group_hint: &'static str,
    pub sys_cpu: &'static str,
    pub sys_memory: &'static str,
    pub sys_in_use: &'static str,
    pub sys_available: &'static str,
    pub sys_commit: &'static str,
    pub sys_standby: &'static str,
    pub sys_modified: &'static str,
    pub sys_free: &'static str,
    pub sys_hard_faults: &'static str,
    pub sys_hard_faults_tooltip: &'static str,
    pub sys_disks: &'static str,
    pub sys_disk: &'static str,
    pub sys_disk_active: &'static str,
    pub sys_disk_queue: &'static str,
    pub sys_disk_throughput: &'static str,
    pub sys_network: &'static str,
    pub sys_net_rx: &'static str,
    pub sys_net_tx: &'static str,
    pub sys_net_note: &'static str,
    pub sys_gpu_top: &'static str,
    pub not_available: &'static str,

    // Diagnosis
    pub diag_none: &'static str,
    pub diag_collecting: &'static str,
    pub sev_info: &'static str,
    pub sev_warning: &'static str,
    pub sev_problem: &'static str,
    pub diag_recommendation: &'static str,
    pub diag_antivirus: &'static str,
    pub diag_antivirus_loading: &'static str,
    pub diag_antivirus_unavailable: &'static str,
    pub av_enabled: &'static str,
    pub av_disabled: &'static str,
    pub av_outdated: &'static str,

    // Report export
    pub export_title: &'static str,
    pub export_markdown: &'static str,
    pub export_json: &'static str,
    pub export_privacy: &'static str,
    pub export_saved: &'static str,
    pub export_failed: &'static str,
    pub export_no_data: &'static str,
    pub export_dialog_title: &'static str,
    pub export_filter_md: &'static str,
    pub export_filter_json: &'static str,
    pub report_title: &'static str,
    pub report_generated: &'static str,
    pub report_source_demo: &'static str,
    pub report_system: &'static str,
    pub report_state: &'static str,
    pub report_findings: &'static str,
    pub report_top_memory: &'static str,
    pub report_top_cpu: &'static str,
    pub report_none: &'static str,
    pub report_privacy_note: &'static str,
}

/// Percentage with one decimal and the local separator ("12,5 %" / "12.5%").
pub fn format_percent(lang: Lang, value: f32) -> String {
    let text = format!("{value:.1}").replace('.', &lang.decimal_separator().to_string());
    match lang {
        Lang::Es => format!("{text} %"),
        Lang::En => format!("{text}%"),
    }
}

/// Bytes per second with binary units.
pub fn format_rate(lang: Lang, bytes_per_sec: f64) -> String {
    format!("{}/s", format_bytes(lang, bytes_per_sec.max(0.0) as u64))
}

/// "Available in phase N" for a not-yet-built section.
pub fn coming_in_phase(lang: Lang, phase: u8) -> String {
    format!("{} {phase}.", lang.strings().coming_soon)
}

/// Human-readable size with binary units (KiB = 1024 B), one decimal, localised separator.
pub fn format_bytes(lang: Lang, bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let text = format!("{value:.1}");
    let text = text.replace('.', &lang.decimal_separator().to_string());
    format!("{text} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_use_binary_units_and_local_separator() {
        assert_eq!(format_bytes(Lang::En, 512), "512 B");
        assert_eq!(format_bytes(Lang::En, 1536), "1.5 KB");
        assert_eq!(format_bytes(Lang::Es, 1536), "1,5 KB");
        assert_eq!(format_bytes(Lang::Es, 16 * 1024 * 1024 * 1024), "16,0 GB");
    }

    #[test]
    fn languages_differ_and_are_not_empty() {
        let (es, en) = (Lang::Es.strings(), Lang::En.strings());
        for (a, b) in [
            (es.nav_summary, en.nav_summary),
            (es.mode_read_only, en.mode_read_only),
            (es.coming_soon, en.coming_soon),
            (es.about_text, en.about_text),
        ] {
            assert!(!a.is_empty() && !b.is_empty());
            assert_ne!(a, b);
        }
    }

    #[test]
    fn percent_and_rate_formats() {
        assert_eq!(format_percent(Lang::Es, 12.34), "12,3 %");
        assert_eq!(format_percent(Lang::En, 12.34), "12.3%");
        assert_eq!(format_rate(Lang::En, 1536.0), "1.5 KB/s");
    }

    #[test]
    fn phase_placeholder_mentions_the_phase() {
        assert!(coming_in_phase(Lang::En, 4).ends_with(" 4."));
    }
}
