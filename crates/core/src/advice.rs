//! Memory, storage and game-library recommendations (PLAN phase 7).
//!
//! Pure rules over what the app already reads (RAM size, startup entries,
//! volumes, game library folders). They explain and point to an action the
//! user can take; none of them changes anything. Text lives in the UI (i18n).
//!
//! Deliberately absent (LEGACY_REVIEW §7): "RAM cleaners", emptying the
//! standby list, disabling the page file or Prefetch. Windows uses free RAM
//! as a cache on purpose; emptying it makes the next loads slower.

use crate::diagnose::Severity;
use crate::disk::{MediaKind, StorageFinding, Volume, holds_local_data, storage_findings};
use crate::kb::Profile;

const GIB: u64 = 1024 * 1024 * 1024;

/// Thresholds, reviewable in one place. Windows reports usable memory, a bit
/// below the installed amount (8 GB installed ≈ 7.8 GiB usable).
pub mod thresholds {
    use super::GIB;
    /// Below this, everyday multitasking pages to disk.
    pub const LOW_RAM: u64 = 7 * GIB;
    /// Below this, current games plus a browser and chat often do not fit.
    pub const GAMING_RAM: u64 = 15 * GIB;
    /// More enabled startup entries than this is worth a review.
    pub const MANY_STARTUP: usize = 10;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recommendation {
    /// Why the app has no "free RAM" button.
    NoRamCleaners,
    /// Keep the page file managed by Windows.
    KeepPageFile,
    LowRam {
        total: u64,
    },
    /// Gaming profile with modest RAM: close background apps before playing.
    RamForGaming {
        total: u64,
    },
    ManyStartupApps {
        enabled: usize,
    },
    /// Low free space or Windows on a hard disk.
    Storage(StorageFinding),
    /// Turn on Storage Sense (Windows' own cleanup) when space is short.
    StorageSense,
    /// A game library on a hard disk while an SSD exists (or not).
    GameLibraryOnHdd {
        path: String,
        ssd_available: bool,
    },
}

impl Recommendation {
    pub fn severity(&self) -> Severity {
        match self {
            Self::Storage(f) => f.severity(),
            Self::LowRam { .. } | Self::ManyStartupApps { .. } => Severity::Warning,
            Self::NoRamCleaners
            | Self::KeepPageFile
            | Self::RamForGaming { .. }
            | Self::StorageSense
            | Self::GameLibraryOnHdd { .. } => Severity::Info,
        }
    }

    /// Which area it belongs to (the view groups them).
    pub fn area(&self) -> Area {
        match self {
            Self::NoRamCleaners | Self::KeepPageFile | Self::LowRam { .. } | Self::RamForGaming { .. } => Area::Memory,
            Self::ManyStartupApps { .. } => Area::Startup,
            Self::Storage(_) | Self::StorageSense => Area::Storage,
            Self::GameLibraryOnHdd { .. } => Area::Games,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Area {
    Memory,
    Startup,
    Storage,
    Games,
}

/// What the recommendations are computed from. `None` = not read (yet).
#[derive(Debug, Clone, Copy)]
pub struct AdviceInput<'a> {
    pub total_ram: Option<u64>,
    pub profile: Profile,
    pub enabled_startup: Option<usize>,
    pub volumes: &'a [Volume],
    pub game_libraries: &'a [String],
}

/// Every recommendation for `input`, grouped by area, most severe first within each.
pub fn recommendations(input: &AdviceInput<'_>) -> Vec<Recommendation> {
    let mut out = vec![Recommendation::NoRamCleaners, Recommendation::KeepPageFile];
    if let Some(total) = input.total_ram {
        if total < thresholds::LOW_RAM {
            out.push(Recommendation::LowRam { total });
        } else if input.profile == Profile::Gaming && total < thresholds::GAMING_RAM {
            out.push(Recommendation::RamForGaming { total });
        }
    }
    if let Some(n) = input.enabled_startup.filter(|&n| n > thresholds::MANY_STARTUP) {
        out.push(Recommendation::ManyStartupApps { enabled: n });
    }
    let storage = storage_findings(input.volumes, None);
    let short = storage.iter().any(|f| matches!(f, StorageFinding::LowFreeSpace { .. }));
    out.extend(storage.into_iter().map(Recommendation::Storage));
    if short {
        out.push(Recommendation::StorageSense);
    }
    let ssd_available = input.volumes.iter().any(|v| {
        holds_local_data(v) && matches!(v.media, MediaKind::SataSsd | MediaKind::NvmeSsd | MediaKind::OtherSsd)
    });
    for path in input.game_libraries {
        let on_hdd = input.volumes.iter().any(|v| v.media == MediaKind::Hdd && starts_with_root(path, &v.root));
        if on_hdd {
            out.push(Recommendation::GameLibraryOnHdd { path: path.clone(), ssd_available });
        }
    }
    out.sort_by_key(|r| (r.area(), std::cmp::Reverse(r.severity())));
    out
}

fn starts_with_root(path: &str, root: &str) -> bool {
    path.get(..root.len()).is_some_and(|p| p.eq_ignore_ascii_case(root))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vol(root: &str, media: MediaKind, free_share: f64, system: bool) -> Volume {
        let total = 500 * GIB;
        Volume {
            root: root.into(),
            label: String::new(),
            file_system: "NTFS".into(),
            total_bytes: total,
            free_bytes: (total as f64 * free_share) as u64,
            media,
            system,
        }
    }

    fn input<'a>(ram: u64, profile: Profile, volumes: &'a [Volume], libs: &'a [String]) -> AdviceInput<'a> {
        AdviceInput { total_ram: Some(ram), profile, enabled_startup: Some(4), volumes, game_libraries: libs }
    }

    #[test]
    fn healthy_machine_gets_only_the_explanations() {
        let v = [vol(r"C:\", MediaKind::NvmeSsd, 0.5, true)];
        let r = recommendations(&input(32 * GIB, Profile::Gaming, &v, &[]));
        assert_eq!(r, [Recommendation::NoRamCleaners, Recommendation::KeepPageFile]);
    }

    #[test]
    fn ram_rules_depend_on_size_and_profile() {
        let v = [vol(r"C:\", MediaKind::NvmeSsd, 0.5, true)];
        let low = recommendations(&input(4 * GIB, Profile::Balanced, &v, &[]));
        assert!(low.contains(&Recommendation::LowRam { total: 4 * GIB }));
        let mid = 8 * GIB - GIB / 4;
        assert!(
            recommendations(&input(mid, Profile::Gaming, &v, &[]))
                .contains(&Recommendation::RamForGaming { total: mid })
        );
        assert!(
            !recommendations(&input(mid, Profile::Balanced, &v, &[])).iter().any(|r| r.area() == Area::Memory
                && !matches!(r, Recommendation::NoRamCleaners | Recommendation::KeepPageFile))
        );
    }

    #[test]
    fn storage_and_games() {
        let v = [vol(r"C:\", MediaKind::Hdd, 0.04, true), vol(r"D:\", MediaKind::SataSsd, 0.6, false)];
        let libs = [
            r"C:\Program Files (x86)\Steam\steamapps\common".to_owned(),
            r"D:\SteamLibrary\steamapps\common".to_owned(),
        ];
        let r = recommendations(&input(16 * GIB, Profile::Gaming, &v, &libs));
        assert!(r.contains(&Recommendation::StorageSense));
        assert!(r.iter().any(|x| matches!(x, Recommendation::Storage(StorageFinding::SystemOnHdd { .. }))));
        let games: Vec<_> = r.iter().filter(|x| x.area() == Area::Games).collect();
        assert_eq!(games, [&Recommendation::GameLibraryOnHdd { path: libs[0].clone(), ssd_available: true }]);
    }

    #[test]
    fn many_startup_entries() {
        let v = [];
        let mut i = input(16 * GIB, Profile::Balanced, &v, &[]);
        i.enabled_startup = Some(14);
        assert!(recommendations(&i).contains(&Recommendation::ManyStartupApps { enabled: 14 }));
    }
}
