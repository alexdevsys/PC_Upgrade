//! Live sampler thread (ARCHITECTURE §4): runs only while a live view is open,
//! sends complete samples over a channel and asks egui to repaint. The UI keeps
//! only the newest sample ("latest wins"), so a slow frame never piles up data.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use eframe::egui;
use pcu_core::SysError;
use pcu_core::perf::{PerfOptions, PerfSample, PerfSource, PerfTracker};

/// Allowed sampling intervals (ARCHITECTURE §4: 0.5–5 s).
pub const INTERVALS_MS: [u64; 4] = [500, 1000, 2000, 5000];
/// First sample after this delay, so the view fills quickly.
const FIRST_DELTA: Duration = Duration::from_millis(250);

#[derive(Debug)]
struct Shared {
    stop: AtomicBool,
    gpu: AtomicBool,
    interval_ms: AtomicU64,
}

/// Handle to a running sampler. Dropping it stops the thread at its next wake-up.
#[derive(Debug)]
pub struct LiveSampler {
    rx: Receiver<Result<PerfSample, SysError>>,
    shared: Arc<Shared>,
    thread: Option<Thread>,
}

impl LiveSampler {
    pub fn start(ctx: &egui::Context, source: Arc<dyn PerfSource>, gpu: bool, interval_ms: u64) -> Self {
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            gpu: AtomicBool::new(gpu),
            interval_ms: AtomicU64::new(interval_ms),
        });
        let worker_shared = shared.clone();
        let ctx = ctx.clone();
        let spawned = thread::Builder::new().name("pcu-sampler".into()).spawn(move || {
            let s = worker_shared;
            let mut gpu = s.gpu.load(Ordering::Relaxed);
            let mut probe = match source.open(PerfOptions { gpu }) {
                Ok(p) => p,
                Err(e) => {
                    let _ = tx.send(Err(e));
                    ctx.request_repaint();
                    return;
                }
            };
            let mut tracker = PerfTracker::new();
            let mut first = true;
            while !s.stop.load(Ordering::Relaxed) {
                let started = Instant::now();
                let want_gpu = s.gpu.load(Ordering::Relaxed);
                if want_gpu != gpu {
                    probe.set_gpu(want_gpu);
                    gpu = want_gpu;
                }
                match probe.snapshot() {
                    Ok(snap) => {
                        if let Some(sample) = tracker.update(snap) {
                            if tx.send(Ok(sample)).is_err() {
                                return; // UI gone.
                            }
                            ctx.request_repaint();
                        }
                    }
                    Err(e) => {
                        if tx.send(Err(e)).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                }
                let wait = if std::mem::take(&mut first) {
                    FIRST_DELTA
                } else {
                    Duration::from_millis(s.interval_ms.load(Ordering::Relaxed))
                };
                let deadline = started + wait;
                // `park_timeout` may wake early (spuriously or on stop): loop until due.
                while !s.stop.load(Ordering::Relaxed) {
                    let now = Instant::now();
                    if now >= deadline {
                        break;
                    }
                    thread::park_timeout(deadline - now);
                }
            }
        });
        let thread = spawned.ok().map(|h| h.thread().clone());
        Self { rx, shared, thread }
    }

    /// Newest pending result, discarding older ones. `None` if nothing new.
    pub fn latest(&self) -> Option<Result<PerfSample, SysError>> {
        self.rx.try_iter().last()
    }

    pub fn set_gpu(&self, on: bool) {
        self.shared.gpu.store(on, Ordering::Relaxed);
    }

    pub fn set_interval(&self, ms: u64) {
        self.shared.interval_ms.store(ms, Ordering::Relaxed);
        if let Some(t) = &self.thread {
            t.unpark();
        }
    }
}

impl Drop for LiveSampler {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(t) = &self.thread {
            t.unpark();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_arrive_and_the_thread_stops_on_drop() {
        let ctx = egui::Context::default();
        let backend = pcu_sys_fake::backend(pcu_sys_fake::Scenario::gaming_desktop());
        let sampler = LiveSampler::start(&ctx, backend.perf.clone(), false, 500);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut got = None;
        while got.is_none() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
            got = sampler.latest();
        }
        let sample = got.expect("a sample").expect("ok");
        assert!(!sample.processes.is_empty());
        let shared = sampler.shared.clone();
        drop(sampler);
        assert!(shared.stop.load(Ordering::Relaxed));
        // Once stopped, the thread drops its sender: the Arc count falls back to ours.
        let deadline = Instant::now() + Duration::from_secs(5);
        while Arc::strong_count(&shared) > 1 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(Arc::strong_count(&shared), 1, "sampler thread still alive");
    }

    #[test]
    fn open_errors_are_reported() {
        let ctx = egui::Context::default();
        let fake = Arc::new(pcu_sys_fake::FakeSystem::failing(
            pcu_sys_fake::Scenario::low_ram_laptop(),
            SysError::AccessDenied,
        ));
        let sampler = LiveSampler::start(&ctx, fake, false, 500);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut got = None;
        while got.is_none() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
            got = sampler.latest();
        }
        assert_eq!(got, Some(Err(SysError::AccessDenied)));
    }
}
