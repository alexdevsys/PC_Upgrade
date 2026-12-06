//! Simulated backend (ARCHITECTURE §2): deterministic, in-memory scenarios used
//! by tests and by the `--demo` mode. Never touches the real system.

#![forbid(unsafe_code)]

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

mod apply;
mod disk;
mod inventory;

pub use apply::{BALANCED, FakeState, HIGH_PERFORMANCE, POWER_SAVER};

pub use inventory::FakeInventory;

pub use disk::{FakeDisks, FakeItem};

use pcu_core::action::{Action, State};
use pcu_core::batch::{Applier, StateReader};
use pcu_core::diagnose::{AntivirusProduct, BrowserExtensions, DiagnosticsSource};
use pcu_core::disk::{DirEntry, DirLister, Volume, VolumeSource};
use pcu_core::inventory::{InventorySource, Listing, ScheduledTask, ServiceInfo, StartupItem};
use pcu_core::journal::RestorePoint;
use pcu_core::perf::{
    DiskActivity, GpuProcess, ImageInfo, MemoryStatus, PerfOptions, PerfProbe, PerfSource, RawProcess, RawSnapshot,
    ServiceProcess, SystemCounters,
};
use pcu_core::{Backend, ChassisKind, SysError, SystemInfo, SystemInfoSource, UiLanguage};

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;
/// 100 ns units per second.
const TICKS: u64 = 10_000_000;

/// A simulated process with steady average rates.
#[derive(Debug, Clone)]
pub struct FakeProcess {
    pub pid: u32,
    pub parent_pid: u32,
    pub name: &'static str,
    pub path: Option<&'static str>,
    pub description: Option<&'static str>,
    pub publisher: Option<&'static str>,
    /// Average share of the whole machine (0..=100).
    pub cpu_percent: f32,
    pub private_ws: u64,
    pub io_per_sec: u64,
    pub gpu_percent: f32,
}

/// Steady system-level state of a scenario.
#[derive(Debug, Clone)]
pub struct FakeLoad {
    pub available: u64,
    pub hard_faults_per_sec: f64,
    pub disks: Vec<(&'static str, f32)>,
    pub net_rx_per_sec: u64,
    pub net_tx_per_sec: u64,
    /// CPU used by things outside the process list (kernel, DPCs...).
    pub base_cpu_percent: f32,
}

/// A named machine description.
#[derive(Debug, Clone)]
pub struct Scenario {
    pub system: SystemInfo,
    pub language: UiLanguage,
    pub processes: Vec<FakeProcess>,
    pub services: Vec<ServiceProcess>,
    pub load: FakeLoad,
    pub antivirus: Vec<AntivirusProduct>,
    pub extensions: Vec<BrowserExtensions>,
    pub disks: FakeDisks,
    pub inventory: FakeInventory,
}

#[allow(clippy::too_many_arguments)]
fn fp(
    pid: u32,
    parent_pid: u32,
    name: &'static str,
    path: Option<&'static str>,
    publisher: Option<&'static str>,
    cpu_percent: f32,
    private_mib: u64,
    io_kib_per_sec: u64,
) -> FakeProcess {
    FakeProcess {
        pid,
        parent_pid,
        name,
        path,
        description: None,
        publisher,
        cpu_percent,
        private_ws: private_mib * MIB,
        io_per_sec: io_kib_per_sec * 1024,
        gpu_percent: 0.0,
    }
}

fn svc(pid: u32, name: &str, display: &str) -> ServiceProcess {
    ServiceProcess { pid, name: name.into(), display_name: display.into() }
}

fn av(name: &str, enabled: bool) -> AntivirusProduct {
    AntivirusProduct { name: name.into(), enabled, up_to_date: true }
}

/// Processes every Windows machine has.
fn windows_base() -> Vec<FakeProcess> {
    const SVCHOST: Option<&str> = Some(r"C:\Windows\System32\svchost.exe");
    const MS: Option<&str> = Some("Microsoft Corporation");
    vec![
        fp(0, 0, "System Idle Process", None, None, 0.0, 0, 0),
        fp(4, 0, "System", None, None, 0.8, 0, 300),
        fp(120, 4, "Registry", None, None, 0.0, 40, 0),
        fp(600, 4, "services.exe", None, None, 0.1, 6, 0),
        fp(700, 600, "svchost.exe", SVCHOST, MS, 0.2, 30, 10),
        fp(710, 600, "svchost.exe", SVCHOST, MS, 0.1, 20, 0),
        fp(720, 600, "svchost.exe", SVCHOST, MS, 0.3, 25, 40),
        fp(900, 800, "dwm.exe", Some(r"C:\Windows\System32\dwm.exe"), MS, 1.5, 120, 0),
        fp(1000, 990, "explorer.exe", Some(r"C:\Windows\explorer.exe"), MS, 0.4, 90, 5),
    ]
}

fn windows_services() -> Vec<ServiceProcess> {
    vec![
        svc(700, "Dhcp", "DHCP Client"),
        svc(700, "EventLog", "Windows Event Log"),
        svc(710, "AudioSrv", "Windows Audio"),
        svc(720, "WSearch", "Windows Search"),
    ]
}

impl Scenario {
    /// Mid-range gaming desktop on Windows 11: a heavy browser, overlays and two antivirus.
    pub fn gaming_desktop() -> Self {
        const CHROME: Option<&str> = Some(r"C:\Program Files\Google\Chrome\Application\chrome.exe");
        const GOOGLE: Option<&str> = Some("Google LLC");
        const VALVE: Option<&str> = Some("Valve Corporation");
        let mut processes = windows_base();
        processes.push(fp(2000, 1000, "chrome.exe", CHROME, GOOGLE, 2.0, 320, 60));
        processes.extend((0..23).map(|i| fp(2001 + i, 2000, "chrome.exe", CHROME, GOOGLE, 0.3, 140, 4)));
        processes.extend([
            fp(3000, 1000, "steam.exe", Some(r"C:\Program Files (x86)\Steam\steam.exe"), VALVE, 0.3, 60, 2),
            fp(
                3001,
                3000,
                "steamwebhelper.exe",
                Some(r"C:\Program Files (x86)\Steam\bin\cef\cef.win7x64\steamwebhelper.exe"),
                VALVE,
                0.5,
                180,
                1,
            ),
            fp(
                3002,
                3000,
                "gameoverlayui.exe",
                Some(r"C:\Program Files (x86)\Steam\gameoverlayui.exe"),
                VALVE,
                0.2,
                30,
                0,
            ),
            fp(
                3100,
                1000,
                "Discord.exe",
                Some(r"C:\Users\Demo\AppData\Local\Discord\app-1.0.9200\Discord.exe"),
                Some("Discord Inc."),
                0.8,
                280,
                3,
            ),
            fp(
                3200,
                1000,
                "RTSS.exe",
                Some(r"C:\Program Files (x86)\RivaTuner Statistics Server\RTSS.exe"),
                None,
                0.1,
                12,
                0,
            ),
            fp(
                4000,
                600,
                "MsMpEng.exe",
                Some(r"C:\ProgramData\Microsoft\Windows Defender\Platform\MsMpEng.exe"),
                Some("Microsoft Corporation"),
                1.2,
                210,
                120,
            ),
            fp(
                4100,
                600,
                "demoav.exe",
                Some(r"C:\Program Files\Demo AV\demoav.exe"),
                Some("Demo AV Ltd."),
                2.5,
                260,
                300,
            ),
        ]);
        let mut game =
            fp(5000, 3000, "game.exe", Some(r"D:\Games\Demo Game\game.exe"), Some("Demo Studio"), 18.0, 3500, 900);
        game.description = Some("Demo Game");
        game.gpu_percent = 85.0;
        processes.push(game);
        if let Some(chrome) = processes.iter_mut().find(|p| p.pid == 2000) {
            chrome.description = Some("Google Chrome");
            chrome.gpu_percent = 3.0;
        }
        Self {
            system: SystemInfo {
                os_name: "Windows 11".into(),
                os_edition: "Pro".into(),
                os_display_version: "24H2".into(),
                os_build: 26100,
                os_revision: 2605,
                cpu_name: "Demo CPU 8-Core @ 3.8 GHz".into(),
                logical_cpus: 16,
                total_ram_bytes: 32 * GIB,
                chassis: ChassisKind::Desktop,
            },
            language: UiLanguage::Spanish,
            processes,
            services: windows_services(),
            load: FakeLoad {
                available: 14 * GIB,
                hard_faults_per_sec: 5.0,
                disks: vec![("0 C:", 6.0), ("1 D:", 22.0)],
                net_rx_per_sec: 1_200_000,
                net_tx_per_sec: 90_000,
                base_cpu_percent: 2.0,
            },
            antivirus: vec![av("Windows Defender", true), av("Demo AV", true)],
            extensions: vec![BrowserExtensions { browser_image: "chrome.exe", count: 18 }],
            disks: FakeDisks::gaming_desktop(),
            inventory: FakeInventory::build(true),
        }
    }

    /// Older laptop with little RAM on Windows 10: real paging and a disk at 100 %.
    pub fn low_ram_laptop() -> Self {
        let mut processes = windows_base();
        processes.extend([
            fp(
                2000,
                1000,
                "msedge.exe",
                Some(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"),
                Some("Microsoft Corporation"),
                3.0,
                600,
                50,
            ),
            fp(
                2100,
                1000,
                "OneDrive.exe",
                Some(r"C:\Users\Demo\AppData\Local\Microsoft\OneDrive\OneDrive.exe"),
                Some("Microsoft Corporation"),
                1.0,
                90,
                2500,
            ),
        ]);
        let mut services = windows_services();
        services.push(svc(730, "SysMain", "SysMain"));
        processes.push(fp(
            730,
            600,
            "svchost.exe",
            Some(r"C:\Windows\System32\svchost.exe"),
            Some("Microsoft Corporation"),
            12.0,
            60,
            6000,
        ));
        Self {
            system: SystemInfo {
                os_name: "Windows 10".into(),
                os_edition: "Home".into(),
                os_display_version: "22H2".into(),
                os_build: 19045,
                os_revision: 5011,
                cpu_name: "Demo CPU 2-Core @ 2.1 GHz".into(),
                logical_cpus: 4,
                total_ram_bytes: 4 * GIB,
                chassis: ChassisKind::Laptop,
            },
            language: UiLanguage::English,
            processes,
            services,
            load: FakeLoad {
                available: 250 * MIB,
                hard_faults_per_sec: 450.0,
                disks: vec![("0 C:", 100.0)],
                net_rx_per_sec: 40_000,
                net_tx_per_sec: 8_000,
                base_cpu_percent: 6.0,
            },
            antivirus: vec![av("Windows Defender", true)],
            extensions: vec![BrowserExtensions { browser_image: "msedge.exe", count: 3 }],
            disks: FakeDisks::low_ram_laptop(),
            inventory: FakeInventory::build(false),
        }
    }
}

/// In-memory implementation of every source, plus simulated writes.
#[derive(Debug)]
pub struct FakeSystem {
    scenario: Arc<Scenario>,
    fail_with: Option<SysError>,
    fs: disk::FakeFs,
    /// What actions change (inventory, known registry values, power plan).
    state: Mutex<FakeState>,
}

impl FakeSystem {
    pub fn new(scenario: Scenario) -> Self {
        Self::build(scenario, None)
    }

    /// Makes every fallible call return `err`, to test error paths in the UI.
    pub fn failing(scenario: Scenario, err: SysError) -> Self {
        Self::build(scenario, Some(err))
    }

    fn build(scenario: Scenario, fail_with: Option<SysError>) -> Self {
        let fs = disk::FakeFs::new(&scenario.disks);
        let mut initial = FakeState::new(scenario.inventory.clone());
        initial.running = scenario.processes.iter().map(|p| p.name.to_lowercase()).collect();
        let state = Mutex::new(initial);
        Self { scenario: Arc::new(scenario), fail_with, fs, state }
    }

    /// The mutable simulated state (for tests and assertions).
    pub fn state(&self) -> MutexGuard<'_, FakeState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn check(&self) -> Result<(), SysError> {
        self.fail_with.clone().map_or(Ok(()), Err)
    }
}

impl InventorySource for FakeSystem {
    fn startup_items(&self) -> Result<Listing<StartupItem>, SysError> {
        self.check()?;
        Ok(self.state().inventory.startup.clone())
    }

    fn scheduled_tasks(&self) -> Result<Listing<ScheduledTask>, SysError> {
        self.check()?;
        Ok(self.state().inventory.tasks.clone())
    }

    fn services(&self) -> Result<Listing<ServiceInfo>, SysError> {
        self.check()?;
        Ok(self.state().inventory.services.clone())
    }
}

impl StateReader for FakeSystem {
    fn read_state(&self, action: &Action) -> Result<State, SysError> {
        self.check()?;
        self.state().read(action)
    }
}

impl Applier for FakeSystem {
    fn write_state(&self, action: &Action, state: &State) -> Result<(), SysError> {
        self.check()?;
        self.state().write(action, state)
    }

    fn create_restore_point(&self, _description: &str) -> Result<RestorePoint, SysError> {
        self.check()?;
        Ok(self.state().restore_point())
    }

    fn elevated(&self) -> bool {
        self.state().elevated
    }
}

impl VolumeSource for FakeSystem {
    fn volumes(&self) -> Result<Vec<Volume>, SysError> {
        self.check()?;
        Ok(self.scenario.disks.volumes.clone())
    }

    fn game_libraries(&self, volumes: &[Volume]) -> Vec<String> {
        volumes
            .iter()
            .filter(|v| pcu_core::disk::holds_local_data(v))
            .flat_map(|v| pcu_core::disk::GAME_LIBRARY_CANDIDATES.iter().map(move |c| format!("{}{c}", v.root)))
            .filter(|path| self.fs.list(path, &mut |_| {}).is_ok())
            .collect()
    }
}

impl DirLister for FakeSystem {
    fn list(&self, path: &str, visit: &mut dyn FnMut(&DirEntry<'_>)) -> Result<(), SysError> {
        self.check()?;
        self.fs.list(path, visit)
    }

    fn reports_allocation(&self) -> bool {
        true
    }
}

impl SystemInfoSource for FakeSystem {
    fn system_info(&self) -> Result<SystemInfo, SysError> {
        self.check()?;
        Ok(self.scenario.system.clone())
    }

    fn ui_language(&self) -> UiLanguage {
        self.scenario.language
    }
}

impl PerfSource for FakeSystem {
    fn open(&self, options: PerfOptions) -> Result<Box<dyn PerfProbe>, SysError> {
        self.check()?;
        let images = self
            .scenario
            .processes
            .iter()
            .map(|p| {
                p.path.map(|path| {
                    Arc::new(ImageInfo {
                        path: path.into(),
                        description: p.description.map(Into::into),
                        publisher: p.publisher.map(Into::into),
                    })
                })
            })
            .collect();
        Ok(Box::new(FakeProbe {
            scenario: self.scenario.clone(),
            services: Arc::new(self.scenario.services.clone()),
            cpu_acc: vec![0; self.scenario.processes.len()],
            io_acc: vec![0; self.scenario.processes.len()],
            images,
            tick: 0,
            gpu: options.gpu,
        }))
    }
}

impl DiagnosticsSource for FakeSystem {
    fn antivirus_products(&self) -> Result<Vec<AntivirusProduct>, SysError> {
        self.check()?;
        Ok(self.scenario.antivirus.clone())
    }

    fn browser_extensions(&self) -> Vec<BrowserExtensions> {
        self.scenario.extensions.clone()
    }
}

/// Simulated time: each snapshot is exactly one second after the previous one,
/// so rates are deterministic whatever the real sampling interval is.
#[derive(Debug)]
struct FakeProbe {
    scenario: Arc<Scenario>,
    services: Arc<Vec<ServiceProcess>>,
    images: Vec<Option<Arc<ImageInfo>>>,
    /// Cumulative counters per process (same order as `scenario.processes`).
    cpu_acc: Vec<u64>,
    io_acc: Vec<u64>,
    tick: u64,
    gpu: bool,
}

/// Small deterministic wobble (±25 %) so the demo graphs move.
fn wobble(tick: u64, seed: u32) -> f64 {
    let x = tick.wrapping_mul(2_654_435_761).wrapping_add(u64::from(seed).wrapping_mul(40_503)) % 1000;
    0.75 + x as f64 / 2000.0
}

impl PerfProbe for FakeProbe {
    fn snapshot(&mut self) -> Result<RawSnapshot, SysError> {
        let t = self.tick;
        self.tick += 1;
        let s = &self.scenario;
        let cpus = u64::from(s.system.logical_cpus.max(1));
        let elapsed_total = t * TICKS * cpus;

        let mut busy_total = 0u64;
        let processes: Vec<RawProcess> = s
            .processes
            .iter()
            .zip(&self.images)
            .zip(self.cpu_acc.iter_mut().zip(self.io_acc.iter_mut()))
            .map(|((p, image), (cpu_acc, io_acc))| {
                // Cumulative counters grow by (share × capacity) per simulated second, with wobble.
                if t > 0 {
                    let per_tick = f64::from(p.cpu_percent) / 100.0 * (TICKS * cpus) as f64;
                    *cpu_acc += (per_tick * wobble(t - 1, p.pid)) as u64;
                    *io_acc += (p.io_per_sec as f64 * wobble(t - 1, p.pid + 7)) as u64;
                }
                let cpu_time = *cpu_acc;
                busy_total += cpu_time;
                let private_working_set = (p.private_ws as f64 * (0.95 + wobble(t, p.pid) / 10.0)) as u64;
                RawProcess {
                    pid: p.pid,
                    parent_pid: p.parent_pid,
                    create_time: u64::from(p.pid) * 1000,
                    name: p.name.into(),
                    image: image.clone(),
                    cpu_time,
                    working_set: private_working_set + private_working_set / 3,
                    private_working_set,
                    commit: private_working_set + private_working_set / 5,
                    io_bytes: *io_acc,
                    threads: 4 + p.pid % 40,
                    handles: 100 + p.pid % 900,
                }
            })
            .collect();
        let base = (f64::from(s.load.base_cpu_percent) / 100.0 * elapsed_total as f64) as u64;
        let busy = (busy_total + base).min(elapsed_total);

        let total = s.system.total_ram_bytes;
        let available = ((s.load.available as f64) * (0.97 + wobble(t, 1) / 20.0)).min(total as f64) as u64;
        let system = SystemCounters {
            cpu_idle: elapsed_total - busy,
            // Kernel time includes idle time, as GetSystemTimes reports it.
            cpu_kernel: elapsed_total - busy + busy / 4,
            cpu_user: busy - busy / 4,
            memory: MemoryStatus {
                total,
                available,
                commit_total: total - available + GIB,
                commit_limit: total + 4 * GIB,
                standby: Some(available * 2 / 3),
                modified: Some(64 * MIB),
                free: Some(available / 3),
            },
            hard_faults_per_sec: Some(s.load.hard_faults_per_sec * wobble(t, 2)),
            disks: s
                .load
                .disks
                .iter()
                .enumerate()
                .map(|(i, (name, active))| DiskActivity {
                    name: (*name).into(),
                    active_percent: (f64::from(*active) * wobble(t, 10 + i as u32)).min(100.0) as f32,
                    queue_length: active / 50.0,
                    bytes_per_sec: f64::from(*active) * 1.5e6,
                })
                .collect(),
            net_rx: Some(s.load.net_rx_per_sec * t),
            net_tx: Some(s.load.net_tx_per_sec * t),
            gpu: self.gpu.then(|| {
                s.processes
                    .iter()
                    .filter(|p| p.gpu_percent > 0.0)
                    .map(|p| GpuProcess {
                        pid: p.pid,
                        percent: (f64::from(p.gpu_percent) * wobble(t, p.pid + 3)).min(100.0) as f32,
                        dedicated_bytes: p.private_ws / 2,
                    })
                    .collect()
            }),
        };
        Ok(RawSnapshot { at: Duration::from_secs(t), system, processes, services: self.services.clone() })
    }

    fn set_gpu(&mut self, on: bool) {
        self.gpu = on;
    }
}

/// Builds a complete [`Backend`] from a scenario.
pub fn backend(scenario: Scenario) -> Backend {
    backend_with_applier(scenario).0
}

/// A [`Backend`] plus the [`Applier`] that writes to the same simulated state
/// (the demo applies changes in memory, never to the real system).
pub fn backend_with_applier(scenario: Scenario) -> (Backend, Arc<FakeSystem>) {
    let fake = Arc::new(FakeSystem::new(scenario));
    let backend = Backend {
        name: "demo",
        system: fake.clone(),
        perf: fake.clone(),
        diagnostics: fake.clone(),
        volumes: fake.clone(),
        dirs: fake.clone(),
        inventory: fake.clone(),
        actions: fake.clone(),
    };
    (backend, fake)
}

#[cfg(test)]
mod tests {
    use pcu_core::diagnose::{DiagnosticContext, diagnose};
    use pcu_core::group::{CpuAverager, group_processes};
    use pcu_core::perf::{PerfTracker, SystemPoint};

    use super::*;

    #[test]
    fn scenarios_are_plausible() {
        for s in [Scenario::gaming_desktop(), Scenario::low_ram_laptop()] {
            let info = FakeSystem::new(s).system_info().unwrap();
            assert!(info.logical_cpus > 0);
            assert!(info.total_ram_bytes >= GIB);
            assert!(info.os_build >= 10240, "Windows 10 or later");
        }
    }

    #[test]
    fn failing_backend_reports_the_configured_error() {
        let f = FakeSystem::failing(Scenario::gaming_desktop(), SysError::AccessDenied);
        assert_eq!(f.system_info(), Err(SysError::AccessDenied));
        assert!(f.open(PerfOptions::default()).is_err());
    }

    #[test]
    fn backend_is_named_demo() {
        assert_eq!(backend(Scenario::low_ram_laptop()).name, "demo");
    }

    /// Runs `n` ticks through the real tracker and detectors.
    fn findings(scenario: Scenario, n: usize) -> Vec<&'static str> {
        let fake = FakeSystem::new(scenario);
        let mut probe = fake.open(PerfOptions { gpu: true }).unwrap();
        let mut tracker = PerfTracker::new();
        let mut cpu = CpuAverager::new();
        let mut history: Vec<SystemPoint> = Vec::new();
        let mut last = Vec::new();
        let av = fake.antivirus_products().unwrap();
        let ext = fake.browser_extensions();
        for _ in 0..n {
            let Some(sample) = tracker.update(probe.snapshot().unwrap()) else { continue };
            let total: f32 = sample.processes.iter().map(|p| p.cpu_percent).sum();
            assert!(sample.cpu_percent >= total - 0.5, "machine CPU {} < sum of processes {total}", sample.cpu_percent);
            history.push(sample.point());
            let groups = group_processes(&sample);
            cpu.update(&groups);
            last = diagnose(&DiagnosticContext {
                sample: &sample,
                groups: &groups,
                history: &history,
                cpu: &cpu,
                antivirus: Some(&av),
                extensions: &ext,
                known: pcu_knowledge::known_process,
            })
            .iter()
            .map(|f| f.id())
            .collect();
        }
        last
    }

    #[test]
    fn gaming_desktop_shows_its_designed_problems() {
        let f = findings(Scenario::gaming_desktop(), 20);
        for id in ["multiple_antivirus", "overlays_running", "browser_heavy"] {
            assert!(f.contains(&id), "{id} missing in {f:?}");
        }
        assert!(!f.contains(&"low_memory") && !f.contains(&"disk_saturated"), "{f:?}");
    }

    #[test]
    fn low_ram_laptop_shows_paging_disk_and_heavy_service() {
        let f = findings(Scenario::low_ram_laptop(), 20);
        for id in ["low_memory", "disk_saturated", "heavy_service"] {
            assert!(f.contains(&id), "{id} missing in {f:?}");
        }
        assert!(!f.contains(&"multiple_antivirus"));
    }
}
