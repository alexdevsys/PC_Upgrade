//! Background jobs (ARCHITECTURE §4): the UI thread never waits on the system.
//!
//! A job runs on its own thread, sends its result through a channel and asks
//! egui to repaint. The UI polls with `try_recv` once per frame (no blocking).

use std::sync::mpsc::{self, Receiver, TryRecvError};

use eframe::egui;

/// A value that is either still being computed or ready.
#[derive(Debug)]
pub enum Pending<T> {
    Loading(Receiver<T>),
    Ready(T),
    /// The worker died before answering (only possible on a bug).
    Lost,
}

impl<T: Send + 'static> Pending<T> {
    pub fn spawn(ctx: &egui::Context, name: &str, job: impl FnOnce() -> T + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new().name(format!("pcu-{name}")).spawn(move || {
            // The receiver may be gone if the UI moved on: nothing to do then.
            let _ = tx.send(job());
            ctx.request_repaint();
        });
        match spawned {
            Ok(_) => Pending::Loading(rx),
            // Out of threads: there is no sensible way to run the job, report it as lost.
            Err(_) => Pending::Lost,
        }
    }

    /// Moves a finished result into `Ready`. Cheap; call once per frame.
    pub fn poll(&mut self) {
        if let Pending::Loading(rx) = self {
            match rx.try_recv() {
                Ok(value) => *self = Pending::Ready(value),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => *self = Pending::Lost,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn job_result_arrives_without_blocking_the_caller() {
        let ctx = egui::Context::default();
        let mut p = Pending::spawn(&ctx, "test", || {
            std::thread::sleep(Duration::from_millis(20));
            42
        });
        // The first poll must return immediately while the job is still sleeping.
        let t = Instant::now();
        p.poll();
        assert!(t.elapsed() < Duration::from_millis(10));
        let deadline = Instant::now() + Duration::from_secs(5);
        while matches!(p, Pending::Loading(_)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
            p.poll();
        }
        assert!(matches!(p, Pending::Ready(42)));
    }

    #[test]
    fn panicking_job_is_reported_as_lost() {
        let ctx = egui::Context::default();
        let mut p: Pending<u8> = Pending::spawn(&ctx, "test", || panic!("boom"));
        let deadline = Instant::now() + Duration::from_secs(5);
        while matches!(p, Pending::Loading(_)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
            p.poll();
        }
        assert!(matches!(p, Pending::Lost));
    }
}
