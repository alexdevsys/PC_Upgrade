//! Small built-in table of well-known executables used by the phase-3 detectors.
//!
//! Temporary home: the knowledge base (ADR-013, phase 5) replaces this table and
//! adds publisher checks so a renamed executable does not inherit a known entry.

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

const fn k(image: &'static str, kind: KnownKind, product: &'static str) -> KnownProcess {
    KnownProcess { image, kind, product }
}

/// Sorted by image name (checked by a test) for binary search.
pub static KNOWN: &[KnownProcess] = &[
    k("brave.exe", KnownKind::Browser, "Brave"),
    k("chrome.exe", KnownKind::Browser, "Google Chrome"),
    k("firefox.exe", KnownKind::Browser, "Mozilla Firefox"),
    k("gamebar.exe", KnownKind::Overlay, "Xbox Game Bar"),
    k("gamebarftserver.exe", KnownKind::Overlay, "Xbox Game Bar"),
    k("gameoverlayui.exe", KnownKind::Overlay, "Steam Overlay"),
    k("msedge.exe", KnownKind::Browser, "Microsoft Edge"),
    k("nvidia overlay.exe", KnownKind::Overlay, "NVIDIA Overlay"),
    k("nvidia share.exe", KnownKind::Overlay, "NVIDIA Share (GeForce Experience)"),
    k("opera.exe", KnownKind::Browser, "Opera"),
    k("overwolf.exe", KnownKind::Overlay, "Overwolf"),
    k("rtss.exe", KnownKind::Overlay, "RivaTuner Statistics Server"),
    k("vivaldi.exe", KnownKind::Browser, "Vivaldi"),
];

/// Looks up an image name (any case).
pub fn lookup(image_name: &str) -> Option<&'static KnownProcess> {
    let lower = image_name.to_ascii_lowercase();
    KNOWN.binary_search_by(|e| e.image.cmp(lower.as_str())).ok().map(|i| &KNOWN[i])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_sorted_and_unique() {
        assert!(KNOWN.windows(2).all(|w| w[0].image < w[1].image));
        assert!(KNOWN.iter().all(|e| e.image == e.image.to_ascii_lowercase()));
    }

    #[test]
    fn lookup_ignores_case() {
        assert_eq!(lookup("Chrome.EXE").map(|e| e.kind), Some(KnownKind::Browser));
        assert_eq!(lookup("RTSS.exe").map(|e| e.kind), Some(KnownKind::Overlay));
        assert!(lookup("notepad.exe").is_none());
    }
}
