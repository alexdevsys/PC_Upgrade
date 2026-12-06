//! Live performance data (ARCHITECTURE §3-§4, WINDOWS_APIS §2-§7).
//!
//! Backends return **raw cumulative counters** ([`RawSnapshot`]); the pure
//! [`PerfTracker`] turns two consecutive snapshots into rates ([`PerfSample`]).
//! Keeping the delta maths here makes it testable without Windows.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use crate::SysError;

/// Executable identity, resolved once per process and cached by the backend.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImageInfo {
    /// Full path of the executable. Kept in memory only: reports never include it.
    pub path: String,
    /// `FileDescription` from the version resource, if any.
    pub description: Option<String>,
    /// `CompanyName` from the version resource, if any.
    pub publisher: Option<String>,
}

/// One process as read in a single system call, with cumulative counters.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RawProcess {
    pub pid: u32,
    pub parent_pid: u32,
    /// Creation time (100 ns units). Together with `pid` it identifies a process.
    pub create_time: u64,
    /// Image name, e.g. `chrome.exe`. `System Idle Process` for PID 0.
    pub name: String,
    /// `None` when the path could not be read (protected processes).
    pub image: Option<Arc<ImageInfo>>,
    /// Kernel + user CPU time (100 ns units, cumulative).
    pub cpu_time: u64,
    pub working_set: u64,
    /// Private working set (what Task Manager shows as "Memory").
    pub private_working_set: u64,
    /// Private committed bytes (`PagefileUsage`).
    pub commit: u64,
    /// Read + write + other transfer bytes (cumulative). Includes network and devices.
    pub io_bytes: u64,
    pub threads: u32,
    pub handles: u32,
}

/// System-wide memory figures (bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MemoryStatus {
    pub total: u64,
    pub available: u64,
    pub commit_total: u64,
    pub commit_limit: u64,
    /// Standby lists (cached, reusable), if the counters are available.
    pub standby: Option<u64>,
    pub modified: Option<u64>,
    pub free: Option<u64>,
}

impl MemoryStatus {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.available)
    }

    pub fn load_percent(&self) -> f32 {
        if self.total == 0 { 0.0 } else { (self.used() as f64 / self.total as f64 * 100.0) as f32 }
    }
}

/// Activity of one physical disk, as the PDH counters report it (already a rate).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DiskActivity {
    /// PDH instance name, e.g. `0 C:`.
    pub name: String,
    /// 100 − `% Idle Time`, clamped to 0..=100 (Task Manager's "active time").
    pub active_percent: f32,
    pub queue_length: f32,
    pub bytes_per_sec: f64,
}

/// GPU use of one process (sum over engines of the busiest engine type).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GpuProcess {
    pub pid: u32,
    pub percent: f32,
    pub dedicated_bytes: u64,
}

/// A Windows service running inside a process (to name `svchost.exe` instances).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceProcess {
    pub pid: u32,
    pub name: String,
    pub display_name: String,
}

/// System-wide cumulative counters plus already-computed rates from PDH.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SystemCounters {
    /// Cumulative CPU times (100 ns, all cores). `kernel` includes `idle`.
    pub cpu_idle: u64,
    pub cpu_kernel: u64,
    pub cpu_user: u64,
    pub memory: MemoryStatus,
    /// `\Memory\Pages Input/sec`: pages read from disk to resolve hard faults.
    pub hard_faults_per_sec: Option<f64>,
    pub disks: Vec<DiskActivity>,
    /// Cumulative bytes over hardware interfaces, if available.
    pub net_rx: Option<u64>,
    pub net_tx: Option<u64>,
    /// `None` when GPU sampling is off (only with the view open, WINDOWS_APIS §6).
    pub gpu: Option<Vec<GpuProcess>>,
}

/// Everything read in one sampling tick.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RawSnapshot {
    /// Monotonic time since the probe was opened.
    pub at: Duration,
    pub system: SystemCounters,
    pub processes: Vec<RawProcess>,
    /// Refreshed by the backend every few seconds; shared between snapshots.
    pub services: Arc<Vec<ServiceProcess>>,
}

/// Options of a live probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PerfOptions {
    pub gpu: bool,
}

/// Factory of live probes (ARCHITECTURE §3).
pub trait PerfSource: Send + Sync {
    /// Opens a probe. Cheap; the probe owns its buffers and caches.
    fn open(&self, options: PerfOptions) -> Result<Box<dyn PerfProbe>, SysError>;
}

/// A stateful reader used by exactly one sampler thread.
pub trait PerfProbe: Send {
    /// One tick: a single process-list system call plus the system counters.
    fn snapshot(&mut self) -> Result<RawSnapshot, SysError>;
    /// Turns GPU counters on or off (they are the most expensive ones).
    fn set_gpu(&mut self, on: bool);
}

/// One process with rates over the last interval.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProcessStat {
    pub pid: u32,
    pub parent_pid: u32,
    pub name: String,
    pub image: Option<Arc<ImageInfo>>,
    /// Share of the whole machine (0..=100, all cores), like Task Manager.
    pub cpu_percent: f32,
    pub working_set: u64,
    pub private_working_set: u64,
    pub commit: u64,
    pub io_bytes_per_sec: f64,
    pub threads: u32,
    pub handles: u32,
    pub gpu_percent: Option<f32>,
    pub gpu_dedicated: Option<u64>,
}

/// One computed sample, sent to the UI.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PerfSample {
    pub interval: Duration,
    pub cpu_percent: f32,
    pub memory: MemoryStatus,
    pub hard_faults_per_sec: Option<f64>,
    pub disks: Vec<DiskActivity>,
    pub net_rx_per_sec: Option<f64>,
    pub net_tx_per_sec: Option<f64>,
    pub gpu_enabled: bool,
    pub processes: Vec<ProcessStat>,
    pub services: Arc<Vec<ServiceProcess>>,
}

impl PerfSample {
    /// Compact system-level point for history graphs and sustained-condition detectors.
    pub fn point(&self) -> SystemPoint {
        SystemPoint {
            cpu_percent: self.cpu_percent,
            memory_load: self.memory.load_percent(),
            available: self.memory.available,
            hard_faults_per_sec: self.hard_faults_per_sec.unwrap_or(0.0) as f32,
            max_disk_active: self.disks.iter().map(|d| d.active_percent).fold(0.0, f32::max),
        }
    }
}

/// Small per-tick summary kept in a ring buffer (a full sample is much larger).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SystemPoint {
    pub cpu_percent: f32,
    pub memory_load: f32,
    pub available: u64,
    pub hard_faults_per_sec: f32,
    pub max_disk_active: f32,
}

#[derive(Debug, Clone, Copy)]
struct PrevProcess {
    create_time: u64,
    cpu_time: u64,
    io_bytes: u64,
}

/// Turns consecutive [`RawSnapshot`]s into [`PerfSample`]s.
#[derive(Debug, Default)]
pub struct PerfTracker {
    prev: Option<(Duration, SystemCounters)>,
    prev_procs: HashMap<u32, PrevProcess>,
}

impl PerfTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds a snapshot. Returns `None` for the first one (no interval to compute rates).
    pub fn update(&mut self, snap: RawSnapshot) -> Option<PerfSample> {
        let RawSnapshot { at, system, processes, services } = snap;
        let result = self.prev.as_ref().map(|(prev_at, prev_sys)| {
            let interval = at.saturating_sub(*prev_at);
            let secs = interval.as_secs_f64();
            let total = (system.cpu_kernel.saturating_sub(prev_sys.cpu_kernel))
                + (system.cpu_user.saturating_sub(prev_sys.cpu_user));
            let idle = system.cpu_idle.saturating_sub(prev_sys.cpu_idle);
            let cpu_percent = percent(total.saturating_sub(idle), total);
            let rate = |now: Option<u64>, before: Option<u64>| match (now, before) {
                (Some(n), Some(b)) if secs > 0.0 => Some(n.saturating_sub(b) as f64 / secs),
                _ => None,
            };
            let gpu: HashMap<u32, GpuProcess> = system.gpu.iter().flatten().map(|g| (g.pid, *g)).collect();
            let gpu_enabled = system.gpu.is_some();

            let procs = processes
                .iter()
                .map(|p| {
                    let (cpu_delta, io_delta) = match self.prev_procs.get(&p.pid) {
                        Some(prev) if prev.create_time == p.create_time => {
                            (p.cpu_time.saturating_sub(prev.cpu_time), p.io_bytes.saturating_sub(prev.io_bytes))
                        }
                        // New process (or PID reused): no meaningful delta yet.
                        _ => (0, 0),
                    };
                    let g = gpu.get(&p.pid);
                    ProcessStat {
                        pid: p.pid,
                        parent_pid: p.parent_pid,
                        name: p.name.clone(),
                        image: p.image.clone(),
                        // The idle process "uses" the idle time: report it as 0 like Task Manager's apps view.
                        cpu_percent: if p.pid == 0 { 0.0 } else { percent(cpu_delta, total) },
                        working_set: p.working_set,
                        private_working_set: p.private_working_set,
                        commit: p.commit,
                        io_bytes_per_sec: if secs > 0.0 { io_delta as f64 / secs } else { 0.0 },
                        threads: p.threads,
                        handles: p.handles,
                        gpu_percent: gpu_enabled.then(|| g.map_or(0.0, |g| g.percent)),
                        gpu_dedicated: gpu_enabled.then(|| g.map_or(0, |g| g.dedicated_bytes)),
                    }
                })
                .collect();

            PerfSample {
                interval,
                cpu_percent,
                memory: system.memory,
                hard_faults_per_sec: system.hard_faults_per_sec,
                disks: system.disks.clone(),
                net_rx_per_sec: rate(system.net_rx, prev_sys.net_rx),
                net_tx_per_sec: rate(system.net_tx, prev_sys.net_tx),
                gpu_enabled,
                processes: procs,
                services: services.clone(),
            }
        });

        self.prev_procs.clear();
        self.prev_procs.extend(
            processes.iter().map(|p| {
                (p.pid, PrevProcess { create_time: p.create_time, cpu_time: p.cpu_time, io_bytes: p.io_bytes })
            }),
        );
        self.prev = Some((at, system));
        result
    }
}

fn percent(part: u64, total: u64) -> f32 {
    if total == 0 { 0.0 } else { ((part as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(pid: u32, create: u64, cpu: u64, io: u64) -> RawProcess {
        RawProcess {
            pid,
            create_time: create,
            name: format!("p{pid}.exe"),
            cpu_time: cpu,
            io_bytes: io,
            ..Default::default()
        }
    }

    fn snap(secs: u64, idle: u64, kernel: u64, user: u64, procs: Vec<RawProcess>) -> RawSnapshot {
        RawSnapshot {
            at: Duration::from_secs(secs),
            system: SystemCounters { cpu_idle: idle, cpu_kernel: kernel, cpu_user: user, ..Default::default() },
            processes: procs,
            services: Arc::default(),
        }
    }

    #[test]
    fn first_snapshot_only_primes() {
        let mut t = PerfTracker::new();
        assert!(t.update(snap(0, 0, 0, 0, vec![proc(1, 1, 0, 0)])).is_none());
    }

    #[test]
    fn cpu_and_io_rates_come_from_deltas() {
        let mut t = PerfTracker::new();
        t.update(snap(0, 0, 0, 0, vec![proc(10, 5, 0, 0)]));
        // 1000 units of CPU time elapsed in total, 750 idle -> 25 % busy; process used 200 -> 20 %.
        let s = t.update(snap(2, 750, 800, 200, vec![proc(10, 5, 200, 4096)])).unwrap();
        assert!((s.cpu_percent - 25.0).abs() < 0.01);
        assert!((s.processes[0].cpu_percent - 20.0).abs() < 0.01);
        assert!((s.processes[0].io_bytes_per_sec - 2048.0).abs() < 0.01);
        assert_eq!(s.interval, Duration::from_secs(2));
    }

    #[test]
    fn reused_pid_is_not_mistaken_for_the_old_process() {
        let mut t = PerfTracker::new();
        t.update(snap(0, 0, 0, 0, vec![proc(10, 5, 0, 0)]));
        let s = t.update(snap(1, 0, 100, 0, vec![proc(10, 99, 1_000_000, 0)])).unwrap();
        assert_eq!(s.processes[0].cpu_percent, 0.0);
    }

    #[test]
    fn network_rate_needs_two_readings() {
        let mut t = PerfTracker::new();
        let mut a = snap(0, 0, 0, 0, vec![]);
        a.system.net_rx = Some(1000);
        t.update(a);
        let mut b = snap(1, 0, 0, 0, vec![]);
        b.system.net_rx = Some(3000);
        let s = t.update(b).unwrap();
        assert_eq!(s.net_rx_per_sec, Some(2000.0));
        assert_eq!(s.net_tx_per_sec, None);
    }

    #[test]
    fn gpu_columns_only_exist_when_enabled() {
        let mut t = PerfTracker::new();
        t.update(snap(0, 0, 0, 0, vec![proc(1, 1, 0, 0)]));
        let s = t.update(snap(1, 0, 0, 0, vec![proc(1, 1, 0, 0)])).unwrap();
        assert!(!s.gpu_enabled);
        assert_eq!(s.processes[0].gpu_percent, None);
    }

    #[test]
    fn memory_load_is_used_over_total() {
        let m = MemoryStatus { total: 100, available: 25, ..Default::default() };
        assert_eq!(m.used(), 75);
        assert!((m.load_percent() - 75.0).abs() < 0.01);
    }
}
