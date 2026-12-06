//! Well-known executables as the phase-3 detectors see them.
//!
//! The data lives in the knowledge base (`pcu-knowledge`, `processes.toml`),
//! which also checks the publisher so a renamed executable does not inherit a
//! known entry (ADR-013). `core` cannot depend on it, so the detectors receive
//! a [`KnownLookup`] function.

/// What a known executable is, for the detectors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownKind {
    /// In-game overlay or on-screen display.
    Overlay,
    Browser,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownProcess {
    /// Lower-case image name.
    pub image: &'static str,
    pub kind: KnownKind,
    /// Product name shown to the user (not translated: it is a brand).
    pub product: &'static str,
}

/// `(image name in any case, CompanyName if known)` → detector view of it.
pub type KnownLookup = fn(&str, Option<&str>) -> Option<KnownProcess>;

/// A lookup that knows nothing (detectors that need it stay quiet).
pub fn none(_image: &str, _publisher: Option<&str>) -> Option<KnownProcess> {
    None
}

/// Small table for `core`'s own tests.
#[cfg(test)]
pub(crate) fn test_lookup(image: &str, _publisher: Option<&str>) -> Option<KnownProcess> {
    const TABLE: &[KnownProcess] = &[
        KnownProcess { image: "chrome.exe", kind: KnownKind::Browser, product: "Google Chrome" },
        KnownProcess { image: "gamebar.exe", kind: KnownKind::Overlay, product: "Xbox Game Bar" },
        KnownProcess { image: "gamebarftserver.exe", kind: KnownKind::Overlay, product: "Xbox Game Bar" },
        KnownProcess { image: "rtss.exe", kind: KnownKind::Overlay, product: "RivaTuner Statistics Server" },
    ];
    TABLE.iter().find(|k| k.image.eq_ignore_ascii_case(image)).copied()
}
