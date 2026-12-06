//! Real Windows backend (ADR-014).
//!
//! Everything compiled without the `apply` feature is **read-only**: it only
//! queries the system. Write paths will live in `#[cfg(feature = "apply")]`
//! modules from phase 6 on, and the import-table test in the `app` crate fails
//! if a build without `apply` imports a blacklisted write API (ARCHITECTURE §12).

#![cfg(windows)]

mod diagnostics;
mod dialog;
mod pdh;
mod perf;
mod process;
mod registry;
mod services;
mod system;

use std::sync::Arc;

use pcu_core::Backend;

pub use diagnostics::WindowsDiagnostics;
pub use dialog::save_file_dialog;
pub use perf::WindowsPerf;
pub use system::WindowsSystem;

/// Builds the real, read-only [`Backend`].
pub fn backend() -> Backend {
    Backend {
        name: "windows",
        system: Arc::new(WindowsSystem),
        perf: Arc::new(WindowsPerf),
        diagnostics: Arc::new(WindowsDiagnostics),
    }
}

/// Whether this build contains the write paths.
pub const APPLY_COMPILED: bool = cfg!(feature = "apply");
