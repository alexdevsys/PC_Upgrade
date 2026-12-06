//! Types of the built-in knowledge base (KNOWLEDGE_BASE.md, ADR-013).
//!
//! The data itself lives in the `pcu-knowledge` crate, whose `build.rs` turns
//! TOML files into `static` values of these types. Everything here is plain
//! data plus the pure rule that turns a recommendation into advice for one
//! machine and profile.

use crate::action::{Action, KnownKey};
use crate::cleanup::CleanupSpec;
pub use crate::disk::Risk;
use crate::inventory::StartKind;

/// A text in both UI languages (ADR-007).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Text {
    pub es: &'static str,
    pub en: &'static str,
}

/// Optimisation profile (PLAN phase 7). Phase 5 only shows recommendations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Profile {
    Conservative,
    Balanced,
    Gaming,
}

impl Profile {
    pub const ALL: [Profile; 3] = [Profile::Conservative, Profile::Balanced, Profile::Gaming];
}

/// What the knowledge base recommends doing with an item. Which values are
/// valid depends on the kind of entry; `build.rs` enforces it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Advice {
    /// Leave it as it is.
    Keep,
    /// Service: start only on demand.
    Manual,
    /// Service, task or startup entry: turn it off.
    Disabled,
    /// Startup entry: start later (not offered yet).
    Delay,
    /// Process: close it before playing.
    CloseWhenGaming,
    /// Process: stop it from starting with Windows.
    DisableStartup,
    /// Worth a look, no automatic action.
    Review,
    /// Tweak: apply it.
    Apply,
    /// Cleanup: propose it.
    Propose,
}

/// One recommendation per profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByProfile {
    pub conservative: Advice,
    pub balanced: Advice,
    pub gaming: Advice,
}

impl ByProfile {
    pub const fn all(advice: Advice) -> Self {
        Self { conservative: advice, balanced: advice, gaming: advice }
    }

    pub fn get(&self, profile: Profile) -> Advice {
        match profile {
            Profile::Conservative => self.conservative,
            Profile::Balanced => self.balanced,
            Profile::Gaming => self.gaming,
        }
    }
}

/// When a non-`keep` recommendation applies. All listed conditions must hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Condition {
    Laptop,
    Desktop,
    NoPrinter,
    NoBluetooth,
    HddSystem,
    Win10,
    Win11,
}

/// What is known about the machine when judging conditions. `None` = unknown,
/// and an unknown fact never satisfies a condition (conservative by design).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MachineFacts {
    pub laptop: Option<bool>,
    pub win11: Option<bool>,
    pub has_printer: Option<bool>,
    pub has_bluetooth: Option<bool>,
    pub system_on_hdd: Option<bool>,
}

impl MachineFacts {
    pub fn satisfies(&self, c: Condition) -> bool {
        match c {
            Condition::Laptop => self.laptop == Some(true),
            Condition::Desktop => self.laptop == Some(false),
            Condition::NoPrinter => self.has_printer == Some(false),
            Condition::NoBluetooth => self.has_bluetooth == Some(false),
            Condition::HddSystem => self.system_on_hdd == Some(true),
            Condition::Win10 => self.win11 == Some(false),
            Condition::Win11 => self.win11 == Some(true),
        }
    }
}

/// Fields shared by every kind of entry (KNOWLEDGE_BASE §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub id: &'static str,
    pub title: Text,
    pub what: Text,
    pub impact: Text,
    pub risk: Risk,
    pub recommend: ByProfile,
    pub conditions: &'static [Condition],
    pub revert: Text,
    /// Extra note (services: what stops working).
    pub note: Option<Text>,
    pub sources: &'static [&'static str],
    /// `YYYY-MM-DD`.
    pub reviewed: &'static str,
}

impl Entry {
    /// The recommendation for `profile` on this machine: `Keep` unless every
    /// condition is known to hold.
    pub fn advice(&self, profile: Profile, facts: &MachineFacts) -> Advice {
        let advice = self.recommend.get(profile);
        if advice != Advice::Keep && !self.conditions.iter().all(|&c| facts.satisfies(c)) {
            Advice::Keep
        } else {
            advice
        }
    }
}

/// Factory start type of a service per Windows version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefaultStart {
    pub win10: StartKind,
    pub win11: StartKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServiceEntry {
    /// Lower-case service name (template name for per-user services).
    pub name: &'static str,
    pub default_start: Option<DefaultStart>,
    pub entry: Entry,
}

/// Category of a known executable (feeds the detectors).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProcessCategory {
    Antivirus,
    Overlay,
    Browser,
    Launcher,
    Updater,
    System,
    DriverTool,
    Sync,
    Rgb,
    Chat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessEntry {
    /// Lower-case image name.
    pub image: &'static str,
    /// Lower-case fragment that the `CompanyName` must contain, if any.
    pub publisher: Option<&'static str>,
    pub category: ProcessCategory,
    /// Product name (a brand: not translated).
    pub product: &'static str,
    pub entry: Entry,
}

impl ProcessEntry {
    /// An entry with an expected publisher only applies when the process'
    /// publisher is known and contains it (ADR-013).
    pub fn publisher_matches(&self, actual: Option<&str>) -> bool {
        match self.publisher {
            None => true,
            Some(expected) => actual.is_some_and(|a| a.to_lowercase().contains(expected)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskEntry {
    /// Lower-case task path; when `prefix`, the `*` was removed and any path
    /// starting with it matches.
    pub path: &'static str,
    pub prefix: bool,
    pub entry: Entry,
}

impl TaskEntry {
    pub fn matches(&self, lower_path: &str) -> bool {
        if self.prefix { lower_path.starts_with(self.path) } else { lower_path == self.path }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartupEntry {
    /// Lower-case target image name.
    pub image: Option<&'static str>,
    /// Lower-case value name; a trailing `*` (removed) makes it a prefix.
    pub value_name: Option<&'static str>,
    pub value_prefix: bool,
    pub entry: Entry,
}

impl StartupEntry {
    /// Both given fields must match (`build.rs` requires at least one).
    pub fn matches(&self, lower_image: Option<&str>, lower_name: &str) -> bool {
        let image_ok = self.image.is_none_or(|i| lower_image == Some(i));
        let name_ok = match self.value_name {
            None => true,
            Some(n) if self.value_prefix => lower_name.starts_with(n),
            Some(n) => lower_name == n,
        };
        image_ok && name_ok
    }
}

/// One change of a tweak, from the closed list of actions (`tweaks.toml`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TweakAction {
    Registry(KnownKey, u32),
    /// Lower-case power plan GUID.
    PowerScheme(&'static str),
}

impl TweakAction {
    pub fn action(self) -> Action {
        match self {
            Self::Registry(key, value) => Action::SetRegistryDword { key, value },
            Self::PowerScheme(g) => Action::SetPowerScheme { scheme: g.to_owned() },
        }
    }
}

/// A named system setting built from typed actions (PLAN phase 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TweakEntry {
    pub actions: &'static [TweakAction],
    pub entry: Entry,
}

/// A cleanable location (`cleanup.toml`, KNOWLEDGE_BASE §3.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CleanupEntry {
    pub spec: CleanupSpec,
    pub entry: Entry,
}

impl CleanupEntry {
    /// The action that cleans it: to the Recycle Bin unless `permanent` is
    /// asked for and allowed. System folders are always deleted for good by
    /// the elevated helper, through checked handles (ADR-022).
    pub fn action(&self, permanent: bool) -> Action {
        Action::CleanFolder {
            id: self.entry.id.to_owned(),
            admin: self.spec.needs_admin,
            permanent: self.spec.needs_admin || (permanent && self.spec.permanent_allowed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: Text = Text { es: "x", en: "x" };

    fn entry(gaming: Advice, conditions: &'static [Condition]) -> Entry {
        Entry {
            id: "e",
            title: T,
            what: T,
            impact: T,
            risk: Risk::Low,
            recommend: ByProfile { conservative: Advice::Keep, balanced: Advice::Keep, gaming },
            conditions,
            revert: T,
            note: None,
            sources: &["https://example.invalid"],
            reviewed: "2026-12-06",
        }
    }

    #[test]
    fn unknown_facts_turn_advice_into_keep() {
        let e = entry(Advice::Disabled, &[Condition::NoPrinter]);
        assert_eq!(e.advice(Profile::Gaming, &MachineFacts::default()), Advice::Keep);
        let facts = MachineFacts { has_printer: Some(false), ..MachineFacts::default() };
        assert_eq!(e.advice(Profile::Gaming, &facts), Advice::Disabled);
        assert_eq!(e.advice(Profile::Conservative, &facts), Advice::Keep);
    }

    #[test]
    fn no_conditions_means_always() {
        let e = entry(Advice::Manual, &[]);
        assert_eq!(e.advice(Profile::Gaming, &MachineFacts::default()), Advice::Manual);
    }

    #[test]
    fn publisher_check_requires_a_known_matching_publisher() {
        let p = ProcessEntry {
            image: "chrome.exe",
            publisher: Some("google"),
            category: ProcessCategory::Browser,
            product: "Chrome",
            entry: entry(Advice::Keep, &[]),
        };
        assert!(p.publisher_matches(Some("Google LLC")));
        assert!(!p.publisher_matches(Some("Evil Corp")));
        assert!(!p.publisher_matches(None));
    }

    #[test]
    fn task_and_startup_matching() {
        let t = TaskEntry { path: r"\microsoft\windows\defrag\", prefix: true, entry: entry(Advice::Keep, &[]) };
        assert!(t.matches(r"\microsoft\windows\defrag\scheduleddefrag"));
        assert!(!t.matches(r"\microsoft\windows\defragx"));
        let s = StartupEntry {
            image: Some("msedge.exe"),
            value_name: Some("microsoftedgeautolaunch_"),
            value_prefix: true,
            entry: entry(Advice::Keep, &[]),
        };
        assert!(s.matches(Some("msedge.exe"), "microsoftedgeautolaunch_0a1b"));
        assert!(!s.matches(Some("chrome.exe"), "microsoftedgeautolaunch_0a1b"));
    }
}
