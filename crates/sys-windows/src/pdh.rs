//! System counters through PDH with **English** counter names
//! (`PdhAddEnglishCounterW`), so they work in any system language
//! (WINDOWS_APIS §3, §5, §6). No administrator rights needed.

use std::collections::HashMap;

use pcu_core::perf::{DiskActivity, GpuProcess};
use windows::Win32::System::Performance::{
    PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT, PDH_FMT_COUNTERVALUE, PDH_FMT_COUNTERVALUE_ITEM_W,
    PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData,
    PdhGetFormattedCounterArrayW, PdhGetFormattedCounterValue, PdhOpenQueryW, PdhRemoveCounter,
};
use windows::core::{HSTRING, PCWSTR};

/// Values above 100 % are legitimate for some counters (e.g. idle time rounding).
const PDH_FMT_NOCAP100: u32 = 0x8000;
const FMT: PDH_FMT = PDH_FMT(PDH_FMT_DOUBLE.0 | PDH_FMT_NOCAP100);

/// What one tick of PDH produced. Every field is optional: a missing counter
/// (disabled performance counters, old builds) only hides that figure.
#[derive(Debug, Default)]
pub(crate) struct PdhReading {
    pub standby: Option<u64>,
    pub modified: Option<u64>,
    pub free: Option<u64>,
    pub pages_input_per_sec: Option<f64>,
    pub disks: Vec<DiskActivity>,
    pub gpu: Option<Vec<GpuProcess>>,
}

#[derive(Debug, Default)]
struct Counters {
    standby: Vec<PDH_HCOUNTER>,
    modified: Option<PDH_HCOUNTER>,
    free: Option<PDH_HCOUNTER>,
    pages_input: Option<PDH_HCOUNTER>,
    disk_idle: Option<PDH_HCOUNTER>,
    disk_queue: Option<PDH_HCOUNTER>,
    disk_bytes: Option<PDH_HCOUNTER>,
    gpu_engine: Option<PDH_HCOUNTER>,
    gpu_memory: Option<PDH_HCOUNTER>,
}

/// One PDH query owned by the sampler thread.
#[derive(Debug)]
pub(crate) struct PdhSampler {
    query: PDH_HQUERY,
    c: Counters,
}

// SAFETY: PDH handles are process-wide and not tied to the creating thread; the
// sampler is moved to its thread once and used only there (`&mut self`).
unsafe impl Send for PdhSampler {}

impl PdhSampler {
    /// Opens the query. `None` if PDH itself is unavailable.
    pub(crate) fn open(gpu: bool) -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        // SAFETY: `query` is a valid out pointer; no data source = live data.
        if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) } != 0 {
            return None;
        }
        let mut s = Self { query, c: Counters::default() };
        s.c.standby = [
            r"\Memory\Standby Cache Normal Priority Bytes",
            r"\Memory\Standby Cache Reserve Bytes",
            r"\Memory\Standby Cache Core Bytes",
        ]
        .iter()
        .filter_map(|p| s.add(p))
        .collect();
        s.c.modified = s.add(r"\Memory\Modified Page List Bytes");
        s.c.free = s.add(r"\Memory\Free & Zero Page List Bytes");
        s.c.pages_input = s.add(r"\Memory\Pages Input/sec");
        s.c.disk_idle = s.add(r"\PhysicalDisk(*)\% Idle Time");
        s.c.disk_queue = s.add(r"\PhysicalDisk(*)\Avg. Disk Queue Length");
        s.c.disk_bytes = s.add(r"\PhysicalDisk(*)\Disk Bytes/sec");
        s.set_gpu(gpu);
        // Rate counters need a first collection to have a baseline.
        // SAFETY: valid query handle.
        unsafe { PdhCollectQueryData(s.query) };
        Some(s)
    }

    fn add(&self, path: &str) -> Option<PDH_HCOUNTER> {
        let mut counter = PDH_HCOUNTER::default();
        let wide = HSTRING::from(path);
        // SAFETY: valid query handle, NUL-terminated path, valid out pointer.
        let rc = unsafe { PdhAddEnglishCounterW(self.query, &wide, 0, &mut counter) };
        (rc == 0).then_some(counter)
    }

    /// GPU counters are added only while wanted: wildcard expansion over every
    /// GPU engine instance is the most expensive part of the query.
    pub(crate) fn set_gpu(&mut self, on: bool) {
        if on && self.c.gpu_engine.is_none() {
            self.c.gpu_engine = self.add(r"\GPU Engine(*)\Utilization Percentage");
            self.c.gpu_memory = self.add(r"\GPU Process Memory(*)\Dedicated Usage");
        } else if !on {
            for c in [self.c.gpu_engine.take(), self.c.gpu_memory.take()].into_iter().flatten() {
                // SAFETY: `c` was added to this query and is removed once.
                unsafe { PdhRemoveCounter(c) };
            }
        }
    }

    pub(crate) fn read(&mut self) -> PdhReading {
        // SAFETY: valid query handle.
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return PdhReading::default();
        }
        let standby: Vec<f64> = self.c.standby.iter().filter_map(|&c| single(c)).collect();
        PdhReading {
            standby: (!standby.is_empty()).then(|| standby.iter().sum::<f64>() as u64),
            modified: self.c.modified.and_then(single).map(|v| v as u64),
            free: self.c.free.and_then(single).map(|v| v as u64),
            pages_input_per_sec: self.c.pages_input.and_then(single),
            disks: self.disks(),
            gpu: self.gpu(),
        }
    }

    fn disks(&self) -> Vec<DiskActivity> {
        let Some(idle) = self.c.disk_idle.and_then(array) else { return Vec::new() };
        let queue: HashMap<String, f64> = self.c.disk_queue.and_then(array).unwrap_or_default().into_iter().collect();
        let bytes: HashMap<String, f64> = self.c.disk_bytes.and_then(array).unwrap_or_default().into_iter().collect();
        let mut out: Vec<DiskActivity> = idle
            .into_iter()
            .filter(|(name, _)| name != "_Total")
            .map(|(name, idle)| DiskActivity {
                active_percent: (100.0 - idle).clamp(0.0, 100.0) as f32,
                queue_length: queue.get(&name).copied().unwrap_or(0.0) as f32,
                bytes_per_sec: bytes.get(&name).copied().unwrap_or(0.0),
                name,
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    fn gpu(&self) -> Option<Vec<GpuProcess>> {
        let engine = self.c.gpu_engine?;
        // Per process: sum each engine type, then take the busiest type (Task Manager's rule).
        let mut by_type: HashMap<(u32, String), f64> = HashMap::new();
        for (name, value) in array(engine).unwrap_or_default() {
            if let Some(pid) = pid_of(&name) {
                let ty = name.rsplit("engtype_").next().unwrap_or("").to_owned();
                *by_type.entry((pid, ty)).or_default() += value;
            }
        }
        let mut per_pid: HashMap<u32, GpuProcess> = HashMap::new();
        for ((pid, _), v) in by_type {
            let e = per_pid.entry(pid).or_insert(GpuProcess { pid, ..Default::default() });
            e.percent = e.percent.max(v.min(100.0) as f32);
        }
        if let Some(mem) = self.c.gpu_memory.and_then(array) {
            for (name, v) in mem {
                if let Some(pid) = pid_of(&name) {
                    per_pid.entry(pid).or_insert(GpuProcess { pid, ..Default::default() }).dedicated_bytes += v as u64;
                }
            }
        }
        Some(per_pid.into_values().collect())
    }
}

impl Drop for PdhSampler {
    fn drop(&mut self) {
        // SAFETY: the query is closed exactly once; this also frees its counters.
        unsafe { PdhCloseQuery(self.query) };
    }
}

/// `pid_1234_luid_..._engtype_3D` → 1234.
fn pid_of(instance: &str) -> Option<u32> {
    instance.strip_prefix("pid_")?.split('_').next()?.parse().ok()
}

fn valid(status: u32) -> bool {
    status == PDH_CSTATUS_VALID_DATA || status == PDH_CSTATUS_NEW_DATA
}

fn single(counter: PDH_HCOUNTER) -> Option<f64> {
    let mut value = PDH_FMT_COUNTERVALUE::default();
    // SAFETY: valid counter handle and out pointer.
    let rc = unsafe { PdhGetFormattedCounterValue(counter, FMT, None, &mut value) };
    // SAFETY: PDH_FMT_DOUBLE was requested, so the union holds a double.
    (rc == 0 && valid(value.CStatus)).then_some(unsafe { value.Anonymous.doubleValue })
}

/// Reads a wildcard counter as `(instance name, value)` pairs. Instances with
/// the same name (e.g. several GPU engines) are summed.
fn array(counter: PDH_HCOUNTER) -> Option<Vec<(String, f64)>> {
    let mut bytes = 0u32;
    let mut count = 0u32;
    // SAFETY: size query: no buffer, valid out pointers.
    let rc = unsafe { PdhGetFormattedCounterArrayW(counter, FMT, &mut bytes, &mut count, None) };
    if rc != PDH_MORE_DATA || bytes == 0 {
        return (rc == 0).then(Vec::new);
    }
    let item = size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
    // u64 storage keeps the items aligned; names are stored after them in the same buffer.
    let mut buf = vec![0u64; (bytes as usize).div_ceil(8)];
    // SAFETY: `buf` is writable for at least `bytes` bytes.
    let rc =
        unsafe { PdhGetFormattedCounterArrayW(counter, FMT, &mut bytes, &mut count, Some(buf.as_mut_ptr().cast())) };
    if rc != 0 || (count as usize) * item > buf.len() * 8 {
        return None;
    }
    // SAFETY: PDH wrote `count` items at the start of `buf` (size checked above).
    let items =
        unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(), count as usize) };
    let mut out: Vec<(String, f64)> = Vec::with_capacity(items.len());
    let mut index: HashMap<String, usize> = HashMap::new();
    for it in items {
        if !valid(it.FmtValue.CStatus) || it.szName.is_null() {
            continue;
        }
        // SAFETY: PDH points `szName` at a NUL-terminated string inside `buf`.
        let name = unsafe { it.szName.to_string() }.unwrap_or_default();
        // SAFETY: PDH_FMT_DOUBLE was requested.
        let v = unsafe { it.FmtValue.Anonymous.doubleValue };
        match index.get(&name) {
            Some(&i) => out[i].1 += v,
            None => {
                index.insert(name.clone(), out.len());
                out.push((name, v));
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_instance_names_give_the_pid() {
        assert_eq!(pid_of("pid_1234_luid_0x00000000_0x0000D1A0_phys_0_eng_0_engtype_3D"), Some(1234));
        assert_eq!(pid_of("_Total"), None);
    }

    /// Live, read-only: PDH counters exist and produce sane values.
    #[test]
    fn live_counters_are_sane() {
        let mut s = PdhSampler::open(true).expect("PDH available");
        std::thread::sleep(std::time::Duration::from_millis(300));
        let r = s.read();
        assert!(r.standby.is_some() && r.free.is_some(), "{r:?}");
        assert!(!r.disks.is_empty(), "at least one physical disk");
        assert!(r.disks.iter().all(|d| (0.0..=100.0).contains(&d.active_percent)));
        assert!(r.gpu.is_some());
        s.set_gpu(false);
        assert!(s.read().gpu.is_none());
    }
}
