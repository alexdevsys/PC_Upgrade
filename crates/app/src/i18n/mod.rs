//! UI strings (ADR-010): one `Strings` struct, one `static` per language.
//! A text missing in a language is a compile error.

mod en;
mod es;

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
    fn phase_placeholder_mentions_the_phase() {
        assert!(coming_in_phase(Lang::En, 4).ends_with(" 4."));
    }
}
