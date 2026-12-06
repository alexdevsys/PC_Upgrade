//! Phase-3 detectors (WINDOWS_APIS §18). Pure functions over samples, groups
//! and a few one-off readings; the UI translates each [`Finding`].

use crate::SysError;
use crate::group::{AppGroup, AppKind, CpuAverager};
use crate::known::{KnownKind, KnownLookup};
use crate::perf::{PerfSample, SystemPoint};

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

/// Thresholds, in one place so they can be reviewed and tuned.
pub mod thresholds {
    /// Points of history needed before judging a sustained condition (≈ seconds at 1 Hz).
    pub const MIN_HISTORY: usize = 10;
    /// Window of history used for sustained conditions.
    pub const WINDOW: usize = 15;
    /// Share of the window that must meet a condition to call it sustained.
    pub const SUSTAINED_SHARE: f32 = 0.8;
    pub const DISK_ACTIVE_PERCENT: f32 = 90.0;
    /// Available RAM below this share of total is "low".
    pub const LOW_AVAILABLE_SHARE: f32 = 0.10;
    /// Hard faults resolved from disk (`Pages Input/sec`) above this mean real paging.
    pub const PAGING_PAGES_PER_SEC: f32 = 100.0;
    pub const BROWSER_PROCESSES: usize = 20;
    pub const BROWSER_MEMORY_SHARE: f32 = 0.25;
    pub const BROWSER_EXTENSIONS: usize = 15;
    pub const SERVICE_CPU_PERCENT: f32 = 10.0;
    pub const SERVICE_MEMORY_BYTES: u64 = 500 * super::MIB;
}

/// How much a finding matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Info,
    Warning,
    Problem,
}

/// One antivirus product registered in Windows Security Center.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AntivirusProduct {
    pub name: String,
    pub enabled: bool,
    pub up_to_date: bool,
}

impl AntivirusProduct {
    /// Decodes Security Center's undocumented-but-stable `productState`:
    /// bits 12-15 = scanner state (1 = on), bits 4-7 = signatures (0 = up to date).
    pub fn from_product_state(name: String, state: u32) -> Self {
        Self { name, enabled: (state >> 12) & 0xF == 1, up_to_date: (state >> 4) & 0xF == 0 }
    }
}

/// Number of extensions installed in a browser (all profiles).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserExtensions {
    /// Lower-case image name of the browser, e.g. `chrome.exe`.
    pub browser_image: &'static str,
    pub count: usize,
}

/// One-off readings for the detectors (WMI, profile folders). Read-only.
pub trait DiagnosticsSource: Send + Sync {
    /// `Err(Unsupported)` on server editions, which have no Security Center.
    fn antivirus_products(&self) -> Result<Vec<AntivirusProduct>, SysError>;
    /// Only counts folders/files: no browsing data is read.
    fn browser_extensions(&self) -> Vec<BrowserExtensions>;
}

/// A detector result. Text lives in the UI (i18n); this carries the evidence.
#[derive(Debug, Clone, PartialEq)]
pub enum Finding {
    MultipleAntivirus { active: Vec<String> },
    OverlaysRunning { products: Vec<&'static str> },
    BrowserHeavy { browser: &'static str, processes: usize, memory: u64, extensions: Option<usize> },
    HeavyService { name: String, cpu_percent: f32, memory: u64 },
    LowMemory { available: u64, total: u64, hard_faults_per_sec: f32, paging: bool },
    DiskSaturated { disk: String, active_percent: f32, top_app: Option<String> },
}

impl Finding {
    pub fn severity(&self) -> Severity {
        match self {
            Finding::MultipleAntivirus { .. } | Finding::DiskSaturated { .. } => Severity::Problem,
            Finding::LowMemory { paging: true, .. } => Severity::Problem,
            Finding::OverlaysRunning { products } if products.len() < 2 => Severity::Info,
            Finding::OverlaysRunning { .. }
            | Finding::BrowserHeavy { .. }
            | Finding::HeavyService { .. }
            | Finding::LowMemory { .. } => Severity::Warning,
        }
    }

    /// Stable identifier for reports (JSON) and tests.
    pub fn id(&self) -> &'static str {
        match self {
            Finding::MultipleAntivirus { .. } => "multiple_antivirus",
            Finding::OverlaysRunning { .. } => "overlays_running",
            Finding::BrowserHeavy { .. } => "browser_heavy",
            Finding::HeavyService { .. } => "heavy_service",
            Finding::LowMemory { .. } => "low_memory",
            Finding::DiskSaturated { .. } => "disk_saturated",
        }
    }
}

/// Inputs of [`diagnose`].
#[derive(Debug, Clone, Copy)]
pub struct DiagnosticContext<'a> {
    pub sample: &'a PerfSample,
    pub groups: &'a [AppGroup],
    /// Oldest first.
    pub history: &'a [SystemPoint],
    pub cpu: &'a CpuAverager,
    /// `None` while not read yet or unavailable.
    pub antivirus: Option<&'a [AntivirusProduct]>,
    pub extensions: &'a [BrowserExtensions],
    /// Knowledge-base lookup of executables (`pcu_knowledge::known_process`).
    pub known: KnownLookup,
}

/// Runs every detector. Cheap (linear in the number of groups): fine once per sample.
pub fn diagnose(ctx: &DiagnosticContext<'_>) -> Vec<Finding> {
    let mut out = Vec::new();
    antivirus(ctx, &mut out);
    overlays(ctx, &mut out);
    browsers(ctx, &mut out);
    services(ctx, &mut out);
    memory(ctx, &mut out);
    disk(ctx, &mut out);
    out.sort_by_key(|f| std::cmp::Reverse(f.severity()));
    out
}

fn antivirus(ctx: &DiagnosticContext<'_>, out: &mut Vec<Finding>) {
    let Some(products) = ctx.antivirus else { return };
    let mut active: Vec<String> = products.iter().filter(|p| p.enabled).map(|p| p.name.clone()).collect();
    active.sort();
    active.dedup();
    if active.len() >= 2 {
        out.push(Finding::MultipleAntivirus { active });
    }
}

fn overlays(ctx: &DiagnosticContext<'_>, out: &mut Vec<Finding>) {
    let mut products: Vec<&'static str> = ctx
        .sample
        .processes
        .iter()
        .filter_map(|p| (ctx.known)(&p.name, p.image.as_ref().and_then(|i| i.publisher.as_deref())))
        .filter(|k| k.kind == KnownKind::Overlay)
        .map(|k| k.product)
        .collect();
    products.sort_unstable();
    products.dedup();
    if !products.is_empty() {
        out.push(Finding::OverlaysRunning { products });
    }
}

fn browsers(ctx: &DiagnosticContext<'_>, out: &mut Vec<Finding>) {
    let total = ctx.sample.memory.total;
    for g in ctx.groups.iter().filter(|g| g.kind() == AppKind::App) {
        let Some(k) = (ctx.known)(&g.image_name, g.publisher.as_deref()).filter(|k| k.kind == KnownKind::Browser)
        else {
            continue;
        };
        let extensions = ctx.extensions.iter().find(|e| e.browser_image == k.image).map(|e| e.count);
        let memory_heavy =
            total > 0 && g.private_working_set as f64 >= total as f64 * f64::from(thresholds::BROWSER_MEMORY_SHARE);
        if g.pids.len() >= thresholds::BROWSER_PROCESSES
            || memory_heavy
            || g.private_working_set >= 2 * GIB
            || extensions.is_some_and(|n| n >= thresholds::BROWSER_EXTENSIONS)
        {
            out.push(Finding::BrowserHeavy {
                browser: k.product,
                processes: g.pids.len(),
                memory: g.private_working_set,
                extensions,
            });
        }
    }
}

fn services(ctx: &DiagnosticContext<'_>, out: &mut Vec<Finding>) {
    for g in ctx.groups.iter().filter(|g| g.kind() == AppKind::Service) {
        let cpu = ctx.cpu.get(&g.key).unwrap_or(0.0);
        if cpu >= thresholds::SERVICE_CPU_PERCENT || g.private_working_set >= thresholds::SERVICE_MEMORY_BYTES {
            out.push(Finding::HeavyService { name: g.name.clone(), cpu_percent: cpu, memory: g.private_working_set });
        }
    }
}

fn window(history: &[SystemPoint]) -> Option<&[SystemPoint]> {
    (history.len() >= thresholds::MIN_HISTORY).then(|| &history[history.len().saturating_sub(thresholds::WINDOW)..])
}

fn sustained(points: &[SystemPoint], cond: impl Fn(&SystemPoint) -> bool) -> bool {
    let hits = points.iter().filter(|p| cond(p)).count();
    hits as f32 >= points.len() as f32 * thresholds::SUSTAINED_SHARE
}

fn memory(ctx: &DiagnosticContext<'_>, out: &mut Vec<Finding>) {
    let Some(points) = window(ctx.history) else { return };
    let total = ctx.sample.memory.total;
    if total == 0 {
        return;
    }
    let low_limit = (total as f64 * f64::from(thresholds::LOW_AVAILABLE_SHARE)) as u64;
    if !sustained(points, |p| p.available < low_limit) {
        return;
    }
    let faults = points.iter().map(|p| p.hard_faults_per_sec).sum::<f32>() / points.len() as f32;
    out.push(Finding::LowMemory {
        available: ctx.sample.memory.available,
        total,
        hard_faults_per_sec: faults,
        paging: faults >= thresholds::PAGING_PAGES_PER_SEC,
    });
}

fn disk(ctx: &DiagnosticContext<'_>, out: &mut Vec<Finding>) {
    let Some(points) = window(ctx.history) else { return };
    if !sustained(points, |p| p.max_disk_active >= thresholds::DISK_ACTIVE_PERCENT) {
        return;
    }
    let busiest = ctx.sample.disks.iter().max_by(|a, b| a.active_percent.total_cmp(&b.active_percent));
    let top_app = ctx
        .groups
        .iter()
        .filter(|g| g.io_bytes_per_sec > 0.0)
        .max_by(|a, b| a.io_bytes_per_sec.total_cmp(&b.io_bytes_per_sec))
        .map(|g| g.name.clone());
    out.push(Finding::DiskSaturated {
        disk: busiest.map(|d| d.name.clone()).unwrap_or_default(),
        active_percent: busiest.map_or(100.0, |d| d.active_percent),
        top_app,
    });
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::group::group_processes;
    use crate::perf::{DiskActivity, ImageInfo, MemoryStatus, ProcessStat, ServiceProcess};

    fn proc(pid: u32, name: &str, path: &str, pws: u64) -> ProcessStat {
        ProcessStat {
            pid,
            parent_pid: 1,
            name: name.into(),
            image: Some(Arc::new(ImageInfo { path: path.into(), ..Default::default() })),
            private_working_set: pws,
            ..Default::default()
        }
    }

    fn run(sample: &PerfSample, history: &[SystemPoint], av: Option<&[AntivirusProduct]>) -> Vec<Finding> {
        let groups = group_processes(sample);
        let mut cpu = CpuAverager::new();
        cpu.update(&groups);
        diagnose(&DiagnosticContext {
            sample,
            groups: &groups,
            history,
            cpu: &cpu,
            antivirus: av,
            extensions: &[],
            known: crate::known::test_lookup,
        })
    }

    fn base() -> PerfSample {
        PerfSample {
            memory: MemoryStatus { total: 16 * GIB, available: 8 * GIB, ..Default::default() },
            ..Default::default()
        }
    }

    #[test]
    fn healthy_machine_has_no_findings() {
        let mut s = base();
        s.processes = vec![proc(10, "notepad.exe", r"C:\Windows\notepad.exe", 10 * MIB)];
        let history = vec![SystemPoint { available: 8 * GIB, ..Default::default() }; 20];
        assert!(run(&s, &history, Some(&[])).is_empty());
    }

    #[test]
    fn product_state_decoding() {
        // Typical values: 0x61100 Defender on/up to date, 0x60100 off, 0x61110 on/outdated.
        assert!(AntivirusProduct::from_product_state("a".into(), 0x61100).enabled);
        assert!(!AntivirusProduct::from_product_state("a".into(), 0x60100).enabled);
        let outdated = AntivirusProduct::from_product_state("a".into(), 0x61110);
        assert!(outdated.enabled && !outdated.up_to_date);
    }

    #[test]
    fn two_enabled_antivirus_are_a_problem_but_a_passive_one_is_not() {
        let s = base();
        let on = |n: &str| AntivirusProduct { name: n.into(), enabled: true, up_to_date: true };
        let off = AntivirusProduct { name: "Defender".into(), enabled: false, up_to_date: true };
        let f = run(&s, &[], Some(&[on("A"), on("B")]));
        assert_eq!(f[0].id(), "multiple_antivirus");
        assert_eq!(f[0].severity(), Severity::Problem);
        assert!(run(&s, &[], Some(&[on("A"), off])).is_empty());
    }

    #[test]
    fn overlays_are_listed_once_per_product() {
        let mut s = base();
        s.processes = vec![
            proc(1, "GameBar.exe", r"C:\Program Files\WindowsApps\gb\GameBar.exe", MIB),
            proc(2, "GameBarFTServer.exe", r"C:\Program Files\WindowsApps\gb\GameBarFTServer.exe", MIB),
            proc(3, "RTSS.exe", r"C:\RTSS\RTSS.exe", MIB),
        ];
        let f = run(&s, &[], None);
        assert_eq!(
            f,
            vec![Finding::OverlaysRunning { products: vec!["RivaTuner Statistics Server", "Xbox Game Bar"] }]
        );
        assert_eq!(f[0].severity(), Severity::Warning);
    }

    #[test]
    fn browser_with_many_processes_is_flagged() {
        let mut s = base();
        let path = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
        s.processes = (0..25).map(|i| proc(100 + i, "chrome.exe", path, 50 * MIB)).collect();
        let f = run(&s, &[], None);
        assert!(matches!(&f[0], Finding::BrowserHeavy { browser: "Google Chrome", processes: 25, .. }));
    }

    #[test]
    fn heavy_service_by_memory() {
        let mut s = base();
        s.processes = vec![proc(500, "svchost.exe", r"C:\Windows\System32\svchost.exe", 800 * MIB)];
        s.services =
            Arc::new(vec![ServiceProcess { pid: 500, name: "SysMain".into(), display_name: "SysMain".into() }]);
        let f = run(&s, &[], None);
        assert!(matches!(&f[0], Finding::HeavyService { name, .. } if name == "SysMain"));
    }

    #[test]
    fn low_memory_needs_sustained_low_available_and_paging_for_problem() {
        let s = PerfSample {
            memory: MemoryStatus { total: 4 * GIB, available: 200 * MIB, ..Default::default() },
            ..base()
        };
        let low = SystemPoint { available: 200 * MIB, hard_faults_per_sec: 400.0, ..Default::default() };
        let f = run(&s, &[low; 15], None);
        assert_eq!(f[0].severity(), Severity::Problem);
        let no_paging = SystemPoint { hard_faults_per_sec: 0.0, ..low };
        assert_eq!(run(&s, &[no_paging; 15], None)[0].severity(), Severity::Warning);
        // Too little history: no judgement yet.
        assert!(run(&s, &[low; 5], None).is_empty());
    }

    #[test]
    fn disk_at_100_percent_names_the_busiest_app() {
        let mut s = base();
        s.disks = vec![DiskActivity { name: "0 C:".into(), active_percent: 100.0, ..Default::default() }];
        let mut a = proc(10, "indexer.exe", r"C:\App\indexer.exe", MIB);
        a.io_bytes_per_sec = 50e6;
        s.processes = vec![a, proc(11, "idle.exe", r"C:\Other\idle.exe", MIB)];
        let busy = SystemPoint { max_disk_active: 100.0, available: 8 * GIB, ..Default::default() };
        let mut history = vec![busy; 15];
        history[0].max_disk_active = 10.0; // one quiet second does not break "sustained"
        let f = run(&s, &history, None);
        assert_eq!(
            f,
            vec![Finding::DiskSaturated {
                disk: "0 C:".into(),
                active_percent: 100.0,
                top_app: Some("indexer".into())
            }]
        );
    }
}
