//! Real Windows backend (ADR-014).
//!
//! Everything compiled without the `apply` feature is **read-only**: it only
//! queries the system. Write paths and the elevated broker live in the
//! `#[cfg(feature = "apply")]` module `apply` (phase 6), and the import-table test in the `app` crate fails
//! if a build without `apply` imports a blacklisted write API (ARCHITECTURE §12).

#![cfg(windows)]

#[cfg(feature = "apply")]
pub mod apply;
mod cleanup;
mod com;
mod diagnostics;
mod dialog;
mod dirscan;
mod inventory;
mod pdh;
mod perf;
mod process;
mod registry;
mod services;
mod startup;
mod state;
mod system;
mod tasks;
mod volumes;

use std::sync::Arc;

use pcu_core::Backend;

pub use diagnostics::WindowsDiagnostics;
pub use dialog::save_file_dialog;
pub use dirscan::{FindLister, HandleLister};
pub use inventory::WindowsInventory;
pub use perf::WindowsPerf;
pub use state::WindowsActionState;
pub use system::WindowsSystem;
pub use volumes::WindowsVolumes;

/// Builds the real, read-only [`Backend`].
pub fn backend() -> Backend {
    Backend {
        name: "windows",
        system: Arc::new(WindowsSystem),
        perf: Arc::new(WindowsPerf),
        diagnostics: Arc::new(WindowsDiagnostics),
        volumes: Arc::new(WindowsVolumes),
        dirs: Arc::new(HandleLister),
        inventory: Arc::new(WindowsInventory),
        actions: Arc::new(WindowsActionState),
    }
}

/// Whether this build contains the write paths.
pub const APPLY_COMPILED: bool = cfg!(feature = "apply");
