//! [`InventorySource`] over the three read-only inventories (PLAN phase 5).

use pcu_core::SysError;
use pcu_core::inventory::{InventorySource, Listing, ScheduledTask, ServiceInfo, StartupItem};

#[derive(Debug, Clone, Copy, Default)]
pub struct WindowsInventory;

impl InventorySource for WindowsInventory {
    fn startup_items(&self) -> Result<Listing<StartupItem>, SysError> {
        crate::startup::startup_items()
    }

    fn scheduled_tasks(&self) -> Result<Listing<ScheduledTask>, SysError> {
        crate::tasks::scheduled_tasks()
    }

    fn services(&self) -> Result<Listing<ServiceInfo>, SysError> {
        crate::services::all_services()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Manual measurement (read-only): `cargo test --release -p pcu-sys-windows
    /// measure_inventory -- --ignored --nocapture`.
    #[test]
    #[ignore = "manual measurement"]
    fn measure_inventory() {
        let inv = WindowsInventory;
        for _ in 0..2 {
            let t = std::time::Instant::now();
            let s = inv.startup_items().expect("startup");
            let t1 = t.elapsed();
            let tasks = inv.scheduled_tasks().expect("tasks");
            let t2 = t.elapsed() - t1;
            let svc = inv.services().expect("services");
            let t3 = t.elapsed() - t1 - t2;
            eprintln!(
                "startup {} ({} denied) {t1:?} | tasks {} ({} denied, {} hidden) {t2:?} | services {} ({} denied) {t3:?}",
                s.items.len(),
                s.inaccessible,
                tasks.items.len(),
                tasks.inaccessible,
                tasks.items.iter().filter(|t| t.hidden).count(),
                svc.items.len(),
                svc.inaccessible,
            );
            for i in &s.items {
                eprintln!("  {:?} {:?} {:?} {:?}", i.location, i.state, i.name, i.image);
            }
        }
    }
}
