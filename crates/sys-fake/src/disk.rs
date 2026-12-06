//! Simulated volumes and file tree for the disk analyser (`--demo` and tests).

use std::collections::HashMap;

use pcu_core::SysError;
use pcu_core::disk::{DirEntry, MediaKind, Volume};

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

/// One item of the simulated tree, by absolute path.
#[derive(Debug, Clone)]
pub enum FakeItem {
    /// A file; `id` makes hard links (same id in two places).
    File { path: String, size: u64, id: Option<u128> },
    /// A junction/symlink directory (never followed).
    Junction { path: String },
    /// A directory that answers "access denied".
    Denied { path: String },
}

/// Volumes plus their content.
#[derive(Debug, Clone, Default)]
pub struct FakeDisks {
    pub volumes: Vec<Volume>,
    pub items: Vec<FakeItem>,
}

#[derive(Debug, Clone)]
struct Entry {
    name: String,
    is_dir: bool,
    size: u64,
    reparse: bool,
    id: Option<u128>,
}

/// Directory index built once: lower-case path → children.
#[derive(Debug, Default)]
pub(crate) struct FakeFs {
    dirs: HashMap<String, Vec<Entry>>,
    denied: Vec<String>,
}

fn parent_and_name(path: &str) -> Option<(&str, &str)> {
    let trimmed = path.trim_end_matches('\\');
    let cut = trimmed.rfind('\\')?;
    let parent = &trimmed[..cut];
    // Keep the root as `C:\`.
    let parent = if parent.ends_with(':') { &trimmed[..=cut] } else { parent };
    Some((parent, &trimmed[cut + 1..]))
}

fn key(path: &str) -> String {
    let lower = path.to_lowercase();
    if lower.ends_with(":\\") { lower } else { lower.trim_end_matches('\\').to_owned() }
}

impl FakeFs {
    pub(crate) fn new(disks: &FakeDisks) -> Self {
        let mut fs = FakeFs::default();
        for v in &disks.volumes {
            fs.dirs.entry(key(&v.root)).or_default();
        }
        for item in &disks.items {
            match item {
                FakeItem::File { path, size, id } => fs.add(path, false, *size, false, *id),
                FakeItem::Junction { path } => fs.add(path, true, 0, true, None),
                FakeItem::Denied { path } => {
                    fs.add(path, true, 0, false, None);
                    fs.denied.push(key(path));
                }
            }
        }
        fs
    }

    fn add(&mut self, path: &str, is_dir: bool, size: u64, reparse: bool, id: Option<u128>) {
        let Some((parent, name)) = parent_and_name(path) else { return };
        self.ensure_dir(parent);
        let children = self.dirs.entry(key(parent)).or_default();
        if is_dir && children.iter().any(|e| e.is_dir && e.name.eq_ignore_ascii_case(name)) {
            return;
        }
        children.push(Entry { name: name.to_owned(), is_dir, size, reparse, id });
        if is_dir && !reparse {
            self.dirs.entry(key(path)).or_default();
        }
    }

    fn ensure_dir(&mut self, path: &str) {
        if self.dirs.contains_key(&key(path)) {
            return;
        }
        self.dirs.insert(key(path), Vec::new());
        if let Some((parent, name)) = parent_and_name(path) {
            self.ensure_dir(parent);
            let siblings = self.dirs.entry(key(parent)).or_default();
            siblings.push(Entry { name: name.to_owned(), is_dir: true, size: 0, reparse: false, id: None });
        }
    }

    pub(crate) fn list(&self, path: &str, visit: &mut dyn FnMut(&DirEntry<'_>)) -> Result<(), SysError> {
        let k = key(path);
        if self.denied.contains(&k) {
            return Err(SysError::AccessDenied);
        }
        let entries = self.dirs.get(&k).ok_or(SysError::NotFound)?;
        for e in entries {
            visit(&DirEntry {
                name: &e.name,
                is_dir: e.is_dir,
                logical: e.size,
                // 4 KiB clusters; tiny files live in the MFT record (0 on disk).
                allocated: if e.size <= 700 { 0 } else { e.size.div_ceil(4096) * 4096 },
                reparse: e.reparse,
                file_id: e.id,
            });
        }
        Ok(())
    }
}

fn file(path: impl Into<String>, size: u64) -> FakeItem {
    FakeItem::File { path: path.into(), size, id: None }
}

/// Deterministic pseudo-random sizes (no RNG dependency).
fn spread(i: u64, base: u64) -> u64 {
    base / 2 + (i.wrapping_mul(2_654_435_761) % base)
}

fn windows_tree(drive: &str, items: &mut Vec<FakeItem>) {
    // System32 files hard-linked from WinSxS (counted once).
    for i in 0..300u64 {
        let id = Some(u128::from(i) + 1);
        let size = spread(i, 2 * MIB);
        items.push(FakeItem::File { path: format!(r"{drive}\Windows\System32\lib{i:03}.dll"), size, id });
        items.push(FakeItem::File {
            path: format!(r"{drive}\Windows\WinSxS\amd64_component_{:02}\lib{i:03}.dll", i % 40),
            size,
            id,
        });
    }
    for i in 0..60u64 {
        items.push(file(format!(r"{drive}\Windows\WinSxS\Backup\pkg{i:02}.cab"), spread(i, 40 * MIB)));
    }
    items.push(file(format!(r"{drive}\Windows\Fonts\segoeui.ttf"), 900_000));
    for i in 0..30u64 {
        items.push(file(format!(r"{drive}\Windows\Installer\{{GUID-{i:02}}}.msi"), spread(i, 60 * MIB)));
        items.push(file(format!(r"{drive}\Windows\Temp\cab_{i}.tmp"), spread(i, 8 * MIB)));
        items.push(file(format!(r"{drive}\Windows\SoftwareDistribution\Download\kb{i:04}.psf"), spread(i, 50 * MIB)));
    }
    items.push(file(format!(r"{drive}\Windows\Minidump\120626-01.dmp"), 1_200_000));
    items.push(file(format!(r"{drive}\Windows\LiveKernelReports\WATCHDOG-20261130.dmp"), 380 * MIB));
    items.push(file(format!(r"{drive}\pagefile.sys"), 16 * GIB));
    items.push(file(format!(r"{drive}\hiberfil.sys"), 6 * GIB));
    items.push(FakeItem::Denied { path: format!(r"{drive}\System Volume Information") });
    items.push(FakeItem::Junction { path: format!(r"{drive}\Documents and Settings") });
    items.push(FakeItem::Denied { path: format!(r"{drive}\ProgramData\Microsoft\Windows\WER\ReportQueue") });
    for i in 0..12u64 {
        items.push(file(
            format!(r"{drive}\ProgramData\Microsoft\Windows\WER\ReportArchive\AppCrash_{i}\Report.wer"),
            spread(i, 3 * MIB),
        ));
    }
}

fn user_tree(drive: &str, user: &str, items: &mut Vec<FakeItem>) {
    let home = format!(r"{drive}\Users\{user}");
    let local = format!(r"{home}\AppData\Local");
    for i in 0..400u64 {
        items.push(file(format!(r"{local}\Temp\tmp{i:04}.tmp"), spread(i, 6 * MIB)));
    }
    items.push(file(format!(r"{local}\Temp\NVIDIA Corporation\installer.log"), 300));
    for (profile, n) in [("Default", 600u64), ("Profile 1", 200)] {
        for i in 0..n {
            items.push(file(
                format!(r"{local}\Google\Chrome\User Data\{profile}\Cache\Cache_Data\f_{i:06x}"),
                spread(i, 900_000),
            ));
        }
        for i in 0..80u64 {
            items.push(file(
                format!(r"{local}\Google\Chrome\User Data\{profile}\Code Cache\js\{i:016x}"),
                spread(i, 400_000),
            ));
        }
        items.push(file(format!(r"{local}\Google\Chrome\User Data\{profile}\History"), 45 * MIB));
    }
    for i in 0..120u64 {
        items.push(file(format!(r"{local}\NVIDIA\DXCache\{i:08x}.nvph"), spread(i, 4 * MIB)));
        items.push(file(format!(r"{local}\D3DSCache\{i:08x}\shader.idx"), spread(i, 1_500_000)));
    }
    for i in 0..3u64 {
        items.push(file(format!(r"{local}\CrashDumps\game.exe.{i}.dmp"), spread(i, 900 * MIB)));
    }
    for i in 0..90u64 {
        items.push(file(format!(r"{home}\AppData\Roaming\discord\Cache\Cache_Data\f_{i:06x}"), spread(i, 3 * MIB)));
    }
    for (name, size) in [
        ("SteamSetup.exe", 2_400_000),
        ("ChromeSetup.exe", 1_400_000),
        ("NVIDIA-Driver-566.36.exe", 690 * MIB),
        ("VSCodeUserSetup-x64.exe", 98 * MIB),
        ("python-3.13.0-amd64.exe", 27 * MIB),
        ("Ubuntu-24.04.iso", 6 * GIB),
        ("factura.pdf", 180_000),
    ] {
        items.push(file(format!(r"{home}\Downloads\{name}"), size));
    }
    for i in 0..800u64 {
        items.push(file(format!(r"{home}\Pictures\2026\IMG_{i:04}.jpg"), spread(i, 5 * MIB)));
    }
    for i in 0..40u64 {
        items.push(file(format!(r"{home}\Videos\Captures\clip_{i:02}.mp4"), spread(i, 900 * MIB)));
    }
    items.push(file(format!(r"{home}\Documents\notas.txt"), 4_000));
    items.push(FakeItem::Junction { path: format!(r"{home}\Application Data") });
    items.push(FakeItem::Denied { path: format!(r"{drive}\Users\Otro usuario") });
}

fn program_files(drive: &str, items: &mut Vec<FakeItem>) {
    for (app, files, base) in [
        (r"Program Files\Google\Chrome\Application", 40u64, 8 * MIB),
        (r"Program Files\NVIDIA Corporation\NVIDIA app", 60, 6 * MIB),
        (r"Program Files\Microsoft Office\root\Office16", 200, 9 * MIB),
        (r"Program Files (x86)\Steam", 50, 4 * MIB),
        (r"Program Files (x86)\Steam\steamapps\common\Counter-Strike 2\game", 120, 300 * MIB),
    ] {
        for i in 0..files {
            items.push(file(format!(r"{drive}\{app}\file{i:03}.bin"), spread(i, base)));
        }
    }
}

fn game(root: &str, name: &str, files: u64, base: u64, items: &mut Vec<FakeItem>) {
    for i in 0..files {
        items.push(file(format!(r"{root}\{name}\data\pak{i:03}.pak"), spread(i, base)));
    }
    items.push(file(format!(r"{root}\{name}\{name}.exe"), 85 * MIB));
}

fn vol(root: &str, label: &str, total: u64, used: u64, media: MediaKind, system: bool) -> Volume {
    Volume {
        root: root.into(),
        label: label.into(),
        file_system: "NTFS".into(),
        total_bytes: total,
        free_bytes: total.saturating_sub(used),
        media,
        system,
    }
}

impl FakeDisks {
    /// NVMe system disk plus a big, slow HDD full of games.
    pub fn gaming_desktop() -> Self {
        let mut items = Vec::new();
        windows_tree("C:", &mut items);
        user_tree("C:", "demo", &mut items);
        program_files("C:", &mut items);
        for i in 0..40u64 {
            items.push(file(format!(r"C:\Windows.old\Windows\System32\old{i:02}.dll"), spread(i, 400 * MIB)));
        }
        for i in 0..6u64 {
            items.push(file(format!(r"C:\$Recycle.Bin\S-1-5-21-1000\$R{i}.zip"), spread(i, 700 * MIB)));
        }
        let lib = r"D:\SteamLibrary\steamapps\common";
        game(lib, "Space Frontier", 160, 900 * MIB, &mut items);
        game(lib, "Racing Pro 2026", 90, 700 * MIB, &mut items);
        game(lib, "Indie Puzzle", 20, 30 * MIB, &mut items);
        game(r"D:\Epic Games", "Battle Royale X", 110, 800 * MIB, &mut items);
        for i in 0..300u64 {
            items.push(file(format!(r"D:\Backups\Fotos 2019\IMG_{i:04}.jpg"), spread(i, 6 * MIB)));
        }
        Self {
            volumes: vec![
                vol(r"C:\", "Windows", 1000 * GIB, 412 * GIB, MediaKind::NvmeSsd, true),
                vol(r"D:\", "Juegos", 2000 * GIB, 1890 * GIB, MediaKind::Hdd, false),
                vol(r"E:\", "USB", 64 * GIB, 12 * GIB, MediaKind::Removable, false),
            ],
            items,
        }
    }

    /// Old laptop: Windows on a nearly full hard disk.
    pub fn low_ram_laptop() -> Self {
        let mut items = Vec::new();
        windows_tree("C:", &mut items);
        user_tree("C:", "laura", &mut items);
        program_files("C:", &mut items);
        Self { volumes: vec![vol(r"C:\", "", 500 * GIB, 468 * GIB, MediaKind::Hdd, true)], items }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_keeps_its_backslash() {
        assert_eq!(parent_and_name(r"C:\Windows"), Some((r"C:\", "Windows")));
        assert_eq!(parent_and_name(r"C:\Windows\Temp"), Some((r"C:\Windows", "Temp")));
        assert_eq!(parent_and_name(r"C:\"), None);
    }

    #[test]
    fn demo_scan_finds_proposals_and_games_on_hdd() {
        use pcu_core::disk::{CleanupKind as K, StorageFinding, proposals, storage_findings};
        use pcu_core::scan::{ScanOptions, ScanProgress, scan};
        let sys = crate::FakeSystem::new(crate::Scenario::gaming_desktop());
        let opts = ScanOptions { threads: 4, files_per_dir: 16, top_files: 50 };
        let c = scan(&sys, r"C:\", &opts, &ScanProgress::default()).unwrap();
        let kinds: Vec<K> = proposals(&c).iter().map(|p| p.kind).collect();
        for k in [
            K::UserTemp,
            K::WindowsTemp,
            K::BrowserCache,
            K::ShaderCache,
            K::AppCache,
            K::UpdateCache,
            K::CrashDumps,
            K::ErrorReports,
            K::WindowsOld,
            K::RecycleBin,
            K::Installers,
        ] {
            assert!(kinds.contains(&k), "missing {k:?}");
        }
        assert_eq!(c.stats.hardlink_dupes, 300);
        assert!(c.stats.denied >= 3 && c.stats.reparse_skipped >= 2);

        let disks = FakeDisks::gaming_desktop();
        let d = scan(&sys, r"D:\", &opts, &ScanProgress::default()).unwrap();
        let f = storage_findings(&disks.volumes, Some((&disks.volumes[1], &d)));
        let games = f.iter().filter(|x| matches!(x, StorageFinding::GamesOnHdd { ssd_available: true, .. })).count();
        assert_eq!(games, 2, "{f:?}");
        assert!(f.iter().any(|x| matches!(x, StorageFinding::LowFreeSpace { critical: false, .. })));
    }

    #[test]
    fn index_lists_children_once() {
        let fs = FakeFs::new(&FakeDisks::gaming_desktop());
        let mut names = Vec::new();
        fs.list(r"C:\", &mut |e| names.push((e.name.to_owned(), e.is_dir))).unwrap();
        assert_eq!(names.iter().filter(|(n, _)| n == "Windows").count(), 1);
        assert!(names.contains(&("pagefile.sys".to_owned(), false)));
        assert_eq!(fs.list(r"C:\System Volume Information", &mut |_| {}), Err(SysError::AccessDenied));
        assert_eq!(fs.list(r"C:\nope", &mut |_| {}), Err(SysError::NotFound));
    }
}
