//! Built-in knowledge base (ADR-013, KNOWLEDGE_BASE.md).
//!
//! `build.rs` validates `data/*.toml` and generates sorted `static` arrays:
//! no parser and no I/O at run time. Lookups are a binary search (services,
//! processes) or a short linear scan (tasks and startup entries, which match
//! by prefix). Anything not found is shown as "unknown", without advice.

#![forbid(unsafe_code)]

pub mod plan;

use pcu_core::action::KnownKey;
use pcu_core::cleanup::{CleanupSpec, KnownFolder};
use pcu_core::disk::CleanupKind;
use pcu_core::inventory::StartKind;
use pcu_core::kb::{
    Advice, ByProfile, CleanupEntry, Condition, DefaultStart, Entry, ProcessCategory, ProcessEntry, Risk, ServiceEntry,
    StartupEntry, TaskEntry, Text, TweakAction, TweakEntry,
};
use pcu_core::known::{KnownKind, KnownProcess};

include!(concat!(env!("OUT_DIR"), "/kb.rs"));

/// Service by name (any case). For per-user instances pass the template name.
pub fn service(name: &str) -> Option<&'static ServiceEntry> {
    let lower = name.to_lowercase();
    SERVICES.binary_search_by(|e| e.name.cmp(lower.as_str())).ok().map(|i| &SERVICES[i])
}

/// Executable by image name (any case), only if its publisher check passes.
pub fn process(image: &str, publisher: Option<&str>) -> Option<&'static ProcessEntry> {
    let lower = image.to_lowercase();
    let i = PROCESSES.binary_search_by(|e| e.image.cmp(lower.as_str())).ok()?;
    let e = &PROCESSES[i];
    e.publisher_matches(publisher).then_some(e)
}

/// The detectors' view of an executable ([`pcu_core::known::KnownLookup`]).
pub fn known_process(image: &str, publisher: Option<&str>) -> Option<KnownProcess> {
    let e = process(image, publisher)?;
    let kind = match e.category {
        ProcessCategory::Overlay => KnownKind::Overlay,
        ProcessCategory::Browser => KnownKind::Browser,
        _ => return None,
    };
    Some(KnownProcess { image: e.image, kind, product: e.product })
}

/// Scheduled task by full path (any case). An exact entry wins over a folder
/// prefix, and a longer prefix over a shorter one.
pub fn task(path: &str) -> Option<&'static TaskEntry> {
    let lower = path.to_lowercase();
    TASKS.iter().filter(|e| e.matches(&lower)).max_by_key(|e| (!e.prefix, e.path.len()))
}

/// Tweak by id.
pub fn tweak(id: &str) -> Option<&'static TweakEntry> {
    TWEAKS.binary_search_by(|e| e.entry.id.cmp(id)).ok().map(|i| &TWEAKS[i])
}

/// Cleanup entry by id: the only locations the cleanup engine may touch.
pub fn cleanup(id: &str) -> Option<&'static CleanupEntry> {
    CLEANUP.binary_search_by(|e| e.entry.id.cmp(id)).ok().map(|i| &CLEANUP[i])
}

/// Startup entry by target image and value/file name (any case). Entries that
/// match on both fields win over single-field ones.
pub fn startup(image: Option<&str>, name: &str) -> Option<&'static StartupEntry> {
    let image = image.map(str::to_lowercase);
    let name = name.to_lowercase();
    STARTUP
        .iter()
        .filter(|e| e.matches(image.as_deref(), &name))
        .max_by_key(|e| usize::from(e.image.is_some()) + usize::from(e.value_name.is_some()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_entries() -> impl Iterator<Item = &'static Entry> {
        SERVICES
            .iter()
            .map(|e| &e.entry)
            .chain(PROCESSES.iter().map(|e| &e.entry))
            .chain(TASKS.iter().map(|e| &e.entry))
            .chain(STARTUP.iter().map(|e| &e.entry))
            .chain(TWEAKS.iter().map(|e| &e.entry))
            .chain(CLEANUP.iter().map(|e| &e.entry))
    }

    #[test]
    fn tables_are_sorted_for_binary_search() {
        assert!(SERVICES.windows(2).all(|w| w[0].name < w[1].name));
        assert!(PROCESSES.windows(2).all(|w| w[0].image < w[1].image));
    }

    #[test]
    fn every_entry_is_complete_and_conservative_by_default() {
        for e in all_entries() {
            assert!(!e.sources.is_empty(), "{}", e.id);
            // "Ante la duda, keep" (KNOWLEDGE_BASE §5): the conservative profile never turns
            // anything off, and high-risk entries are kept in every profile.
            // Cleanup proposals go to the Recycle Bin and turn nothing off.
            let ok = matches!(e.recommend.conservative, Advice::Keep | Advice::Review | Advice::Propose);
            assert!(ok, "{}", e.id);
            if e.risk == Risk::High {
                assert_eq!(e.recommend, ByProfile::all(Advice::Keep), "{} is high risk", e.id);
            }
        }
    }

    #[test]
    fn lookups_ignore_case() {
        assert!(service("sysmain").is_some());
        assert!(service("SYSMAIN").is_some());
        assert!(service("definitely-not-a-service").is_none());
        assert_eq!(task(r"\MICROSOFT\Windows\Defrag\ScheduledDefrag").map(|t| t.entry.id), Some("task-defrag"));
    }

    #[test]
    fn publisher_check_protects_detector_entries() {
        let k = known_process("Chrome.exe", Some("Google LLC")).expect("chrome");
        assert_eq!(k.kind, KnownKind::Browser);
        assert!(known_process("chrome.exe", Some("Someone Else")).is_none());
        assert!(known_process("chrome.exe", None).is_none());
        assert_eq!(known_process("RTSS.exe", None).map(|k| k.kind), Some(KnownKind::Overlay));
    }

    #[test]
    fn tweaks_are_valid_actions_from_the_closed_list() {
        assert!(TWEAKS.windows(2).all(|w| w[0].entry.id < w[1].entry.id));
        for t in TWEAKS {
            assert!(!t.actions.is_empty());
            for a in t.actions {
                let action = a.action();
                assert!(action.validate().is_ok(), "{}: {action:?}", t.entry.id);
                assert!(action.revertible(), "{}", t.entry.id);
            }
        }
        assert!(tweak("game-dvr-off").is_some());
    }

    #[test]
    fn cleanup_locations_pass_the_fixed_rules() {
        assert!(CLEANUP.windows(2).all(|w| w[0].entry.id < w[1].entry.id));
        for c in CLEANUP {
            let s = &c.spec;
            assert_eq!(pcu_core::cleanup::check_location(s.folder, s.subpath), Ok(()), "{}", c.entry.id);
            assert!(c.action(false).validate().is_ok(), "{}", c.entry.id);
            // Admin locations are exactly the system folders.
            let system = matches!(s.folder, KnownFolder::Windows | KnownFolder::ProgramData);
            assert_eq!(s.needs_admin, system, "{}", c.entry.id);
            // Caches of running programs are never touched while they run.
            if s.kind == Some(CleanupKind::BrowserCache) {
                assert!(!s.owner_processes.is_empty(), "{}", c.entry.id);
            }
            // Only rebuildable data may be deleted for good, except system folders (ADR-022).
            assert!(!s.permanent_allowed || s.regenerates || s.needs_admin, "{}", c.entry.id);
            assert_eq!(c.action(false), c.action(s.needs_admin), "{}", c.entry.id);
        }
        assert!(cleanup("user-temp").is_some_and(|c| !c.spec.needs_admin));
        assert!(cleanup("nope").is_none());
    }

    #[test]
    fn edge_startup_boost_matches_by_prefix() {
        let e = startup(Some("msedge.exe"), "MicrosoftEdgeAutoLaunch_0123ABCD").expect("edge");
        assert_eq!(e.entry.id, "startup-edge-boost");
        assert!(startup(Some("unknown.exe"), "Whatever").is_none());
    }
}
