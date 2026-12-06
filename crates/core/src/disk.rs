//! Phase-4 disk model (WINDOWS_APIS §11-§12): volumes, the one-directory
//! lister the scanner is built on, path classification (cleanup categories and
//! game libraries) and storage findings. Everything here is read-only: cleanup
//! categories are **proposals**; nothing is deleted (that is phase 7).

use crate::SysError;
use crate::diagnose::Severity;
use crate::scan::{ScanResult, Sizes};

const GIB: u64 = 1024 * 1024 * 1024;

/// Physical medium behind a volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaKind {
    Hdd,
    SataSsd,
    NvmeSsd,
    /// Solid state on another bus (USB, SAS, RAID...).
    OtherSsd,
    Removable,
    Network,
    Unknown,
}

impl MediaKind {
    /// Rotational media pay for every seek: the scanner uses fewer threads.
    pub fn is_rotational(self) -> bool {
        self == MediaKind::Hdd
    }
}

/// One mounted volume with a drive letter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    /// Root path, e.g. `C:\`.
    pub root: String,
    pub label: String,
    pub file_system: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub media: MediaKind,
    /// Holds the running Windows installation.
    pub system: bool,
}

/// Drive letters, space and medium. Read-only, no admin needed.
pub trait VolumeSource: Send + Sync {
    fn volumes(&self) -> Result<Vec<Volume>, SysError>;

    /// Existing game library folders (from [`GAME_LIBRARY_CANDIDATES`]) on the
    /// given volumes, as absolute paths. Only checks that they exist: cheap.
    fn game_libraries(&self, volumes: &[Volume]) -> Vec<String> {
        let _ = volumes;
        Vec::new()
    }
}

/// Usual game library folders, relative to a volume root (PLAN phase 7).
/// A quick existence check, not a scan: sizes come from the disk view.
pub const GAME_LIBRARY_CANDIDATES: &[&str] = &[
    r"Program Files (x86)\Steam\steamapps\common",
    r"Program Files\Steam\steamapps\common",
    r"SteamLibrary\steamapps\common",
    r"Steam\steamapps\common",
    r"Program Files\Epic Games",
    r"Epic Games",
    r"XboxGames",
    r"Program Files\EA Games",
    r"Riot Games",
    r"GOG Games",
];

/// Volumes worth looking for game libraries on (local, fixed media).
pub fn holds_local_data(v: &Volume) -> bool {
    !matches!(v.media, MediaKind::Removable | MediaKind::Network)
}

/// One child of a listed directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirEntry<'a> {
    pub name: &'a str,
    pub is_dir: bool,
    /// Logical size (end of file). 0 for directories.
    pub logical: u64,
    /// Size on disk (allocation). Equal to `logical` when the lister cannot tell.
    pub allocated: u64,
    /// Junction, symlink, cloud placeholder...: directories with it are never followed.
    pub reparse: bool,
    /// Volume-unique file id, when known: hard links are counted once.
    pub file_id: Option<u128>,
}

/// Lists the direct children of one directory (no recursion). The scanner in
/// [`crate::scan`] runs many of these in parallel.
pub trait DirLister: Send + Sync {
    /// `path` is absolute with `\` separators (`C:\` or `C:\Users`). Must skip `.` and `..`.
    fn list(&self, path: &str, visit: &mut dyn FnMut(&DirEntry<'_>)) -> Result<(), SysError>;
    /// Whether `allocated` is a real on-disk size (false: it repeats `logical`).
    fn reports_allocation(&self) -> bool;
}

/// Space that can usually be reclaimed. Only proposals in this phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CleanupKind {
    UserTemp,
    WindowsTemp,
    BrowserCache,
    ShaderCache,
    AppCache,
    UpdateCache,
    DeliveryOptimization,
    CrashDumps,
    ErrorReports,
    WindowsOld,
    RecycleBin,
    /// Installer files (`.exe`, `.msi`...) directly in a Downloads folder.
    Installers,
}

impl CleanupKind {
    pub const ALL: [CleanupKind; 12] = [
        CleanupKind::UserTemp,
        CleanupKind::WindowsTemp,
        CleanupKind::BrowserCache,
        CleanupKind::ShaderCache,
        CleanupKind::AppCache,
        CleanupKind::UpdateCache,
        CleanupKind::DeliveryOptimization,
        CleanupKind::CrashDumps,
        CleanupKind::ErrorReports,
        CleanupKind::WindowsOld,
        CleanupKind::RecycleBin,
        CleanupKind::Installers,
    ];

    pub fn risk(self) -> Risk {
        match self {
            CleanupKind::UserTemp
            | CleanupKind::BrowserCache
            | CleanupKind::ShaderCache
            | CleanupKind::AppCache
            | CleanupKind::DeliveryOptimization
            | CleanupKind::CrashDumps
            | CleanupKind::ErrorReports => Risk::Low,
            CleanupKind::WindowsTemp | CleanupKind::UpdateCache | CleanupKind::RecycleBin => Risk::Medium,
            // Rollback to the previous Windows / files the user may still want.
            CleanupKind::WindowsOld | CleanupKind::Installers => Risk::High,
        }
    }
}

/// How careful the user should be with a proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Risk {
    Low,
    Medium,
    High,
}

/// Classification of a directory found while scanning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tag {
    Cleanup(CleanupKind),
    /// A Downloads folder: its installer files are a [`CleanupKind::Installers`] proposal.
    Downloads,
    /// A game library (Steam, Epic...). Matters on hard disks.
    GameLibrary,
}

/// How a rule matches the lower-case path segments (drive letter excluded).
#[derive(Debug, Clone, Copy)]
enum At {
    /// From the volume root.
    Root,
    /// At the end of the path, at any depth.
    Suffix,
}

struct Rule {
    tag: Tag,
    at: At,
    /// `*` matches any one segment.
    segs: &'static [&'static str],
}

const fn r(tag: Tag, at: At, segs: &'static [&'static str]) -> Rule {
    Rule { tag, at, segs }
}

use CleanupKind as K;

const APPDATA: &str = "appdata";

/// The classification rules, reviewable in one place. Segments are lower case.
#[rustfmt::skip]
const RULES: &[Rule] = &[
    r(Tag::Cleanup(K::WindowsTemp), At::Root, &["windows", "temp"]),
    r(Tag::Cleanup(K::UserTemp), At::Root, &["users", "*", APPDATA, "local", "temp"]),
    // Chromium browsers keep one cache per profile.
    r(Tag::Cleanup(K::BrowserCache), At::Root, &["users", "*", APPDATA, "local", "google", "chrome", "user data", "*", "cache"]),
    r(Tag::Cleanup(K::BrowserCache), At::Root, &["users", "*", APPDATA, "local", "google", "chrome", "user data", "*", "code cache"]),
    r(Tag::Cleanup(K::BrowserCache), At::Root, &["users", "*", APPDATA, "local", "google", "chrome", "user data", "*", "gpucache"]),
    r(Tag::Cleanup(K::BrowserCache), At::Root, &["users", "*", APPDATA, "local", "microsoft", "edge", "user data", "*", "cache"]),
    r(Tag::Cleanup(K::BrowserCache), At::Root, &["users", "*", APPDATA, "local", "microsoft", "edge", "user data", "*", "code cache"]),
    r(Tag::Cleanup(K::BrowserCache), At::Root, &["users", "*", APPDATA, "local", "microsoft", "edge", "user data", "*", "gpucache"]),
    r(Tag::Cleanup(K::BrowserCache), At::Root, &["users", "*", APPDATA, "local", "bravesoftware", "brave-browser", "user data", "*", "cache"]),
    r(Tag::Cleanup(K::BrowserCache), At::Root, &["users", "*", APPDATA, "local", "bravesoftware", "brave-browser", "user data", "*", "code cache"]),
    r(Tag::Cleanup(K::BrowserCache), At::Root, &["users", "*", APPDATA, "local", "mozilla", "firefox", "profiles", "*", "cache2"]),
    r(Tag::Cleanup(K::BrowserCache), At::Root, &["users", "*", APPDATA, "local", "opera software", "opera stable", "cache"]),
    r(Tag::Cleanup(K::BrowserCache), At::Root, &["users", "*", APPDATA, "local", "microsoft", "windows", "inetcache"]),
    // Shader caches are rebuilt by the driver/game (first launch a bit slower).
    r(Tag::Cleanup(K::ShaderCache), At::Root, &["users", "*", APPDATA, "local", "d3dscache"]),
    r(Tag::Cleanup(K::ShaderCache), At::Root, &["users", "*", APPDATA, "local", "nvidia", "dxcache"]),
    r(Tag::Cleanup(K::ShaderCache), At::Root, &["users", "*", APPDATA, "local", "nvidia", "glcache"]),
    r(Tag::Cleanup(K::ShaderCache), At::Root, &["users", "*", APPDATA, "local", "amd", "dxcache"]),
    r(Tag::Cleanup(K::ShaderCache), At::Root, &["users", "*", APPDATA, "local", "amd", "glcache"]),
    r(Tag::Cleanup(K::AppCache), At::Root, &["users", "*", APPDATA, "roaming", "discord", "cache"]),
    r(Tag::Cleanup(K::AppCache), At::Root, &["users", "*", APPDATA, "roaming", "discord", "code cache"]),
    r(Tag::Cleanup(K::AppCache), At::Root, &["users", "*", APPDATA, "roaming", "code", "cache"]),
    r(Tag::Cleanup(K::AppCache), At::Root, &["users", "*", APPDATA, "roaming", "code", "cacheddata"]),
    r(Tag::Cleanup(K::AppCache), At::Root, &["users", "*", APPDATA, "local", "spotify", "data"]),
    r(Tag::Cleanup(K::UpdateCache), At::Root, &["windows", "softwaredistribution", "download"]),
    r(Tag::Cleanup(K::DeliveryOptimization), At::Root, &["windows", "serviceprofiles", "networkservice", APPDATA, "local", "microsoft", "windows", "deliveryoptimization", "cache"]),
    r(Tag::Cleanup(K::CrashDumps), At::Root, &["windows", "minidump"]),
    r(Tag::Cleanup(K::CrashDumps), At::Root, &["windows", "livekernelreports"]),
    r(Tag::Cleanup(K::CrashDumps), At::Root, &["users", "*", APPDATA, "local", "crashdumps"]),
    r(Tag::Cleanup(K::ErrorReports), At::Root, &["programdata", "microsoft", "windows", "wer", "reportarchive"]),
    r(Tag::Cleanup(K::ErrorReports), At::Root, &["programdata", "microsoft", "windows", "wer", "reportqueue"]),
    r(Tag::Cleanup(K::WindowsOld), At::Root, &["windows.old"]),
    r(Tag::Cleanup(K::RecycleBin), At::Root, &["$recycle.bin"]),
    r(Tag::Downloads, At::Root, &["users", "*", "downloads"]),
    r(Tag::GameLibrary, At::Suffix, &["steamapps", "common"]),
    r(Tag::GameLibrary, At::Suffix, &["epic games"]),
    r(Tag::GameLibrary, At::Suffix, &["gog games"]),
    r(Tag::GameLibrary, At::Suffix, &["xboxgames"]),
    r(Tag::GameLibrary, At::Suffix, &["ea games"]),
    r(Tag::GameLibrary, At::Suffix, &["ubisoft game launcher", "games"]),
    r(Tag::GameLibrary, At::Suffix, &["riot games"]),
];

/// Classifies an absolute directory path (`C:\Users\x\AppData\Local\Temp`).
/// Case-insensitive; the drive letter is ignored.
pub fn classify(path: &str) -> Option<Tag> {
    let lower = path.to_lowercase();
    let mut segs: Vec<&str> = lower.split('\\').filter(|s| !s.is_empty()).collect();
    // Drop the drive (`c:`); also tolerate a `\\?\` prefix.
    if segs.first() == Some(&"?") {
        segs.remove(0);
    }
    if segs.first().is_some_and(|s| s.ends_with(':')) {
        segs.remove(0);
    }
    RULES.iter().find(|rule| rule_matches(rule, &segs)).map(|rule| rule.tag)
}

fn rule_matches(rule: &Rule, segs: &[&str]) -> bool {
    let candidate = match rule.at {
        At::Root if segs.len() == rule.segs.len() => segs,
        At::Suffix if segs.len() >= rule.segs.len() => &segs[segs.len() - rule.segs.len()..],
        _ => return false,
    };
    candidate.iter().zip(rule.segs).all(|(s, p)| *p == "*" || s == p)
}

/// File extensions counted as installers in a Downloads folder.
pub fn is_installer(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".exe", ".msi", ".msix", ".msixbundle", ".appx", ".appxbundle"].iter().any(|ext| lower.ends_with(ext))
}

/// A cleanup proposal: one tagged directory and the space it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Proposal {
    pub kind: CleanupKind,
    /// Node in the scan tree.
    pub node: u32,
    pub size: Sizes,
}

/// Every non-empty proposal of a scan, largest first. Nested matches are
/// impossible: the scanner does not classify below a tagged directory.
pub fn proposals(result: &ScanResult) -> Vec<Proposal> {
    let mut out: Vec<Proposal> = result
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| {
            let (kind, size) = match n.tag? {
                Tag::Cleanup(kind) => (kind, n.total),
                Tag::Downloads => (CleanupKind::Installers, n.installers),
                Tag::GameLibrary => return None,
            };
            (size.logical > 0 || size.allocated > 0).then_some(Proposal { kind, node: i as u32, size })
        })
        .collect();
    out.sort_by_key(|p| std::cmp::Reverse(p.size.allocated.max(p.size.logical)));
    out
}

/// Thresholds for storage findings, reviewable in one place.
pub mod thresholds {
    /// Below this share of free space a volume is "almost full".
    pub const LOW_FREE_SHARE: f64 = 0.10;
    /// Below this share it is a problem (Windows Update and the page file need room).
    pub const CRITICAL_FREE_SHARE: f64 = 0.05;
    /// Game libraries smaller than this on a hard disk are not worth a warning.
    pub const GAMES_ON_HDD_BYTES: u64 = 5 * super::GIB;
}

/// Storage observations. Text lives in the UI (i18n).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StorageFinding {
    LowFreeSpace {
        root: String,
        free: u64,
        total: u64,
        critical: bool,
    },
    /// Windows itself runs from a hard disk: an SSD is the single biggest upgrade.
    SystemOnHdd {
        root: String,
    },
    /// A game library on a hard disk (long loads, stutter while streaming assets).
    GamesOnHdd {
        path: String,
        size: u64,
        ssd_available: bool,
    },
}

impl StorageFinding {
    pub fn severity(&self) -> Severity {
        match self {
            StorageFinding::LowFreeSpace { critical: true, .. } => Severity::Problem,
            StorageFinding::LowFreeSpace { .. } | StorageFinding::SystemOnHdd { .. } => Severity::Warning,
            StorageFinding::GamesOnHdd { .. } => Severity::Info,
        }
    }
}

/// Findings for the volume list and, when available, one scan of `volume`.
pub fn storage_findings(volumes: &[Volume], scanned: Option<(&Volume, &ScanResult)>) -> Vec<StorageFinding> {
    let mut out = Vec::new();
    for v in volumes {
        if v.total_bytes > 0
            && matches!(
                v.media,
                MediaKind::Hdd | MediaKind::SataSsd | MediaKind::NvmeSsd | MediaKind::OtherSsd | MediaKind::Unknown
            )
        {
            let share = v.free_bytes as f64 / v.total_bytes as f64;
            if share < thresholds::LOW_FREE_SHARE {
                out.push(StorageFinding::LowFreeSpace {
                    root: v.root.clone(),
                    free: v.free_bytes,
                    total: v.total_bytes,
                    critical: share < thresholds::CRITICAL_FREE_SHARE,
                });
            }
        }
        if v.system && v.media == MediaKind::Hdd {
            out.push(StorageFinding::SystemOnHdd { root: v.root.clone() });
        }
    }
    if let Some((volume, result)) = scanned
        && volume.media == MediaKind::Hdd
    {
        let ssd_available = volumes.iter().any(|v| matches!(v.media, MediaKind::SataSsd | MediaKind::NvmeSsd));
        for (i, n) in result.nodes.iter().enumerate() {
            let size = n.total.allocated.max(n.total.logical);
            if n.tag == Some(Tag::GameLibrary) && size >= thresholds::GAMES_ON_HDD_BYTES {
                out.push(StorageFinding::GamesOnHdd { path: result.path(i as u32), size, ssd_available });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_known_folders_case_insensitively() {
        assert_eq!(classify(r"C:\Users\Ana\AppData\Local\Temp"), Some(Tag::Cleanup(K::UserTemp)));
        assert_eq!(classify(r"c:\WINDOWS\Temp"), Some(Tag::Cleanup(K::WindowsTemp)));
        assert_eq!(
            classify(r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Profile 1\Cache"),
            Some(Tag::Cleanup(K::BrowserCache))
        );
        assert_eq!(classify(r"\\?\D:\Windows.old"), Some(Tag::Cleanup(K::WindowsOld)));
        assert_eq!(classify(r"D:\Juegos\SteamLibrary\steamapps\common"), Some(Tag::GameLibrary));
        assert_eq!(classify(r"C:\Users\Ana\Downloads"), Some(Tag::Downloads));
    }

    #[test]
    fn similar_but_different_paths_are_not_classified() {
        // Anchored rules only match from the volume root.
        assert_eq!(classify(r"C:\Backup\Windows\Temp"), None);
        assert_eq!(classify(r"C:\Users\Ana\AppData\Local\Temp\sub"), None);
        assert_eq!(classify(r"C:\Users\Ana\Documents"), None);
        assert_eq!(classify(r"C:\"), None);
    }

    #[test]
    fn installers_by_extension() {
        assert!(is_installer("Setup.EXE"));
        assert!(is_installer("tool.msi"));
        assert!(!is_installer("photo.jpg"));
    }

    #[test]
    fn every_kind_has_a_risk_and_old_windows_is_high() {
        for k in CleanupKind::ALL {
            let _ = k.risk();
        }
        assert_eq!(CleanupKind::WindowsOld.risk(), Risk::High);
        assert_eq!(CleanupKind::UserTemp.risk(), Risk::Low);
    }

    fn vol(root: &str, media: MediaKind, free: u64, system: bool) -> Volume {
        Volume {
            root: root.into(),
            label: String::new(),
            file_system: "NTFS".into(),
            total_bytes: 100 * GIB,
            free_bytes: free,
            media,
            system,
        }
    }

    #[test]
    fn volume_findings() {
        let vols = [vol(r"C:\", MediaKind::Hdd, 4 * GIB, true), vol(r"D:\", MediaKind::NvmeSsd, 50 * GIB, false)];
        let f = storage_findings(&vols, None);
        assert!(f.contains(&StorageFinding::LowFreeSpace {
            root: r"C:\".into(),
            free: 4 * GIB,
            total: 100 * GIB,
            critical: true
        }));
        assert!(f.contains(&StorageFinding::SystemOnHdd { root: r"C:\".into() }));
        assert_eq!(f.len(), 2);
    }
}
