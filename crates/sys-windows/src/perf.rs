//! `PerfSource` for Windows: one probe = process reader + PDH query + cheap
//! kernel32/iphlpapi getters. Everything is read-only and needs no elevation.

use std::sync::Arc;
use std::time::Instant;

use pcu_core::SysError;
use pcu_core::perf::{MemoryStatus, PerfOptions, PerfProbe, PerfSource, RawSnapshot, ServiceProcess, SystemCounters};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

use crate::pdh::PdhSampler;
use crate::process::ProcessReader;
use crate::services::running_services;

/// Services rarely change: re-read them every this many snapshots, or when a
/// new `svchost.exe` appears.
const SERVICES_EVERY: u32 = 30;

#[derive(Debug, Clone, Copy, Default)]
pub struct WindowsPerf;

impl PerfSource for WindowsPerf {
    fn open(&self, options: PerfOptions) -> Result<Box<dyn PerfProbe>, SysError> {
        Ok(Box::new(WindowsProbe {
            started: Instant::now(),
            processes: ProcessReader::default(),
            pdh: PdhSampler::open(options.gpu),
            gpu: options.gpu,
            services: Arc::new(Vec::new()),
            services_age: SERVICES_EVERY,
            known_svchosts: 0,
        }))
    }
}

#[derive(Debug)]
struct WindowsProbe {
    started: Instant,
    processes: ProcessReader,
    /// `None` if PDH is unavailable: disk/standby/GPU figures are then hidden.
    pdh: Option<PdhSampler>,
    gpu: bool,
    services: Arc<Vec<ServiceProcess>>,
    services_age: u32,
    known_svchosts: usize,
}

impl PerfProbe for WindowsProbe {
    fn snapshot(&mut self) -> Result<RawSnapshot, SysError> {
        let processes = self.processes.read()?;
        let at = self.started.elapsed();

        let svchosts = processes.iter().filter(|p| p.name.eq_ignore_ascii_case("svchost.exe")).count();
        self.services_age += 1;
        if self.services_age >= SERVICES_EVERY || svchosts != self.known_svchosts {
            // A failure keeps the previous list: services only name svchost groups.
            if let Ok(list) = running_services() {
                self.services = Arc::new(list);
            }
            self.services_age = 0;
            self.known_svchosts = svchosts;
        }

        let (cpu_idle, cpu_kernel, cpu_user) = system_times()?;
        let pdh = self.pdh.as_mut().map(PdhSampler::read).unwrap_or_default();
        let mut memory = memory()?;
        memory.standby = pdh.standby;
        memory.modified = pdh.modified;
        memory.free = pdh.free;
        let (net_rx, net_tx) = network_totals().unzip();

        Ok(RawSnapshot {
            at,
            system: SystemCounters {
                cpu_idle,
                cpu_kernel,
                cpu_user,
                memory,
                hard_faults_per_sec: pdh.pages_input_per_sec,
                disks: pdh.disks,
                net_rx,
                net_tx,
                gpu: if self.gpu { Some(pdh.gpu.unwrap_or_default()) } else { None },
            },
            processes,
            services: self.services.clone(),
        })
    }

    fn set_gpu(&mut self, on: bool) {
        self.gpu = on;
        if let Some(p) = self.pdh.as_mut() {
            p.set_gpu(on);
        }
    }
}

fn ft(f: FILETIME) -> u64 {
    (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime)
}

fn system_times() -> Result<(u64, u64, u64), SysError> {
    let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: three valid, writable FILETIMEs.
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }
        .map_err(|e| SysError::Other { code: i64::from(e.code().0), context: "GetSystemTimes" })?;
    Ok((ft(idle), ft(kernel), ft(user)))
}

fn memory() -> Result<MemoryStatus, SysError> {
    let mut status =
        MEMORYSTATUSEX { dwLength: u32::try_from(size_of::<MEMORYSTATUSEX>()).unwrap_or(0), ..Default::default() };
    // SAFETY: `dwLength` is set as the API requires.
    unsafe { GlobalMemoryStatusEx(&mut status) }
        .map_err(|e| SysError::Other { code: i64::from(e.code().0), context: "GlobalMemoryStatusEx" })?;
    let mut perf = PERFORMANCE_INFORMATION::default();
    let cb = u32::try_from(size_of::<PERFORMANCE_INFORMATION>()).unwrap_or(0);
    // SAFETY: `perf` is writable for `cb` bytes.
    let (commit_total, commit_limit) = match unsafe { GetPerformanceInfo(&mut perf, cb) } {
        Ok(()) => ((perf.CommitTotal * perf.PageSize) as u64, (perf.CommitLimit * perf.PageSize) as u64),
        Err(_) => (0, 0),
    };
    Ok(MemoryStatus {
        total: status.ullTotalPhys,
        available: status.ullAvailPhys,
        commit_total,
        commit_limit,
        standby: None,
        modified: None,
        free: None,
    })
}

/// Cumulative received/sent bytes over physical interfaces that are up.
/// Filter interfaces (LWF duplicates of a real adapter) are skipped.
fn network_totals() -> Option<(u64, u64)> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: valid out pointer; the table is freed below with FreeMibTable.
    if unsafe { GetIfTable2(&mut table) }.is_err() || table.is_null() {
        return None;
    }
    // SAFETY: GetIfTable2 returned a table with `NumEntries` rows laid out inline.
    let rows = unsafe {
        let n = (*table).NumEntries as usize;
        std::slice::from_raw_parts(
            (&raw const (*table).Table).cast::<windows::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2>(),
            n,
        )
    };
    let (mut rx, mut tx) = (0u64, 0u64);
    for r in rows {
        let flags = r.InterfaceAndOperStatusFlags._bitfield;
        let hardware = flags & 0b01 != 0;
        let filter = flags & 0b10 != 0;
        if hardware && !filter && r.OperStatus == IfOperStatusUp {
            rx += r.InOctets;
            tx += r.OutOctets;
        }
    }
    // SAFETY: `table` came from GetIfTable2 and is freed once; `rows` is not used after.
    unsafe { FreeMibTable(table.cast()) };
    Some((rx, tx))
}

#[cfg(test)]
mod tests {
    use pcu_core::perf::PerfTracker;

    use super::*;

    /// Cost of one tick on this machine (read-only). Run with
    /// `cargo test -p pcu-sys-windows --release -- --ignored --nocapture snapshot_cost`.
    #[test]
    #[ignore = "measurement, not a check"]
    fn snapshot_cost() {
        for gpu in [false, true] {
            let mut probe = WindowsPerf.open(PerfOptions { gpu }).unwrap();
            let t = Instant::now();
            let first = probe.snapshot().unwrap();
            let cold = t.elapsed();
            let n = 20;
            let t = Instant::now();
            for _ in 0..n {
                probe.snapshot().unwrap();
            }
            let warm = t.elapsed() / n;
            println!("gpu={gpu}: {} processes, first {cold:?}, then {warm:?} per snapshot", first.processes.len());
        }
    }

    /// Live, read-only: two snapshots give a plausible sample.
    #[test]
    fn live_sample_is_plausible() {
        let mut probe = WindowsPerf.open(PerfOptions { gpu: false }).expect("probe");
        let mut tracker = PerfTracker::new();
        assert!(tracker.update(probe.snapshot().unwrap()).is_none());
        std::thread::sleep(std::time::Duration::from_millis(500));
        let s = tracker.update(probe.snapshot().unwrap()).expect("second sample");
        assert!((0.0..=100.0).contains(&s.cpu_percent));
        assert!(s.memory.total > 0 && s.memory.available <= s.memory.total);
        assert!(s.memory.commit_limit >= s.memory.commit_total);
        assert!(!s.services.is_empty());
        let sum: f32 = s.processes.iter().map(|p| p.cpu_percent).sum();
        assert!(sum <= 100.5, "sum of process CPU {sum}");
        assert!(s.net_rx_per_sec.is_some());
    }
}
