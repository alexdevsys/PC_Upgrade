use std::fmt;
use std::sync::Arc;

use crate::SystemInfoSource;
use crate::batch::StateReader;
use crate::diagnose::DiagnosticsSource;
use crate::disk::{DirLister, VolumeSource};
use crate::inventory::InventorySource;
use crate::perf::PerfSource;

/// The set of read-only data sources chosen at start-up (real or simulated).
///
/// One field per domain so each view depends only on what it uses
/// (ARCHITECTURE §3). Write access ([`crate::batch::Applier`]) is never part
/// of this struct: `actions` only reads the state an action would change.
#[derive(Clone)]
pub struct Backend {
    /// Short label for the UI and logs: "windows" or "demo".
    pub name: &'static str,
    pub system: Arc<dyn SystemInfoSource>,
    pub perf: Arc<dyn PerfSource>,
    pub diagnostics: Arc<dyn DiagnosticsSource>,
    pub volumes: Arc<dyn VolumeSource>,
    pub dirs: Arc<dyn DirLister>,
    pub inventory: Arc<dyn InventorySource>,
    pub actions: Arc<dyn StateReader>,
}

impl fmt::Debug for Backend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Backend").field("name", &self.name).finish_non_exhaustive()
    }
}
