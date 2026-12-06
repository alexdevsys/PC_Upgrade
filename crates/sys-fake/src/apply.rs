//! Simulated writes (PLAN phase 6): the demo and the tests apply and revert
//! actions against this in-memory state. The inventory views read the same
//! state, so an applied change shows up there.

use std::collections::HashMap;

use pcu_core::SysError;
use pcu_core::action::{Action, KnownKey, ServiceStart, State};
use pcu_core::inventory::{StartupState, TaskState};
use pcu_core::journal::RestorePoint;

use crate::FakeInventory;

/// Built-in power plans every Windows installation has.
pub const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
pub const HIGH_PERFORMANCE: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
pub const POWER_SAVER: &str = "a1841308-3542-4e0f-9b29-1c0b2b9b26f3";

/// Everything an action can change in the simulated machine.
#[derive(Debug, Clone)]
pub struct FakeState {
    pub inventory: FakeInventory,
    pub registry: HashMap<KnownKey, Option<u32>>,
    pub power_scheme: String,
    /// Set by the first change that needs elevation (a simulated UAC prompt).
    pub elevated: bool,
    pub restore_points: u32,
    /// Cleanup id → (files, bytes) it would remove.
    pub cleanup: HashMap<String, (u64, u64)>,
    /// Lower-case images of simulated running processes (cleanup owners).
    pub running: Vec<String>,
}

/// Simulated sizes of the cleanup entries (ids from `cleanup.toml`).
const CLEANUP_SIZES: &[(&str, u64, u64)] = &[
    ("user-temp", 1_843, 2_310 * MB),
    ("windows-temp", 412, 690 * MB),
    ("user-crash-dumps", 3, 410 * MB),
    ("wer-report-archive", 57, 95 * MB),
    ("wer-report-queue", 4, 12 * MB),
    ("chrome-cache", 9_120, 1_240 * MB),
    ("chrome-code-cache", 2_301, 310 * MB),
    ("edge-cache", 3_412, 520 * MB),
    ("discord-cache", 6_022, 830 * MB),
    ("directx-shader-cache", 820, 1_900 * MB),
    ("nvidia-dx-cache", 310, 2_700 * MB),
];

const MB: u64 = 1024 * 1024;
/// Files the simulated cleanup of the user temp folder cannot remove (in use).
pub const TEMP_IN_USE: (u64, u64) = (2, 3 * MB);

impl FakeState {
    pub fn new(inventory: FakeInventory) -> Self {
        let registry = HashMap::from([
            (KnownKey::GameDvrEnabled, Some(1)),
            (KnownKey::AppCaptureEnabled, Some(1)),
            (KnownKey::VisualFxSetting, Some(0)),
            (KnownKey::PublishUserActivities, None),
            (KnownKey::AllowTelemetry, None),
        ]);
        let cleanup = CLEANUP_SIZES.iter().map(|&(id, f, b)| (id.to_owned(), (f, b))).collect();
        Self {
            inventory,
            registry,
            power_scheme: BALANCED.to_owned(),
            elevated: false,
            restore_points: 0,
            cleanup,
            running: Vec::new(),
        }
    }

    pub fn read(&self, action: &Action) -> Result<State, SysError> {
        match action {
            Action::SetServiceStart { service, .. } => {
                let s = self.inventory.services.items.iter().find(|s| s.name.eq_ignore_ascii_case(service));
                let s = s.ok_or(SysError::NotFound)?;
                let kind = s.start.ok_or(SysError::AccessDenied)?;
                ServiceStart::from_kind(kind).map(State::ServiceStart).ok_or(SysError::Unsupported)
            }
            Action::SetTaskEnabled { path, .. } => {
                let t = self.inventory.tasks.items.iter().find(|t| t.path.eq_ignore_ascii_case(path));
                t.map(|t| State::Enabled(t.enabled)).ok_or(SysError::NotFound)
            }
            Action::SetStartupEnabled { location, name, .. } => {
                let it = self.inventory.startup.items.iter().find(|i| i.location == *location && i.name == *name);
                it.map(|i| State::Enabled(i.state == StartupState::Enabled)).ok_or(SysError::NotFound)
            }
            Action::SetRegistryDword { key, .. } => Ok(State::Dword(self.registry.get(key).copied().flatten())),
            Action::SetPowerScheme { .. } => Ok(State::PowerScheme(self.power_scheme.clone())),
            Action::CleanFolder { id, .. } => {
                if owner_running(id, &self.running) {
                    return Err(SysError::InUse);
                }
                let (files, bytes) = self.cleanup.get(id).copied().ok_or(SysError::NotFound)?;
                Ok(State::Files { files, bytes })
            }
        }
    }

    pub fn write(&mut self, action: &Action, state: &State) -> Result<(), SysError> {
        if !action.accepts(state) {
            return Err(SysError::Invalid("state"));
        }
        if action.needs_elevation() {
            self.elevated = true;
        }
        match (action, state) {
            (Action::SetServiceStart { service, .. }, State::ServiceStart(to)) => {
                let s = self.inventory.services.items.iter_mut().find(|s| s.name.eq_ignore_ascii_case(service));
                s.ok_or(SysError::NotFound)?.start = Some(to.kind());
            }
            (Action::SetTaskEnabled { path, .. }, State::Enabled(on)) => {
                let t = self.inventory.tasks.items.iter_mut().find(|t| t.path.eq_ignore_ascii_case(path));
                let t = t.ok_or(SysError::NotFound)?;
                t.enabled = *on;
                t.state = if *on { TaskState::Ready } else { TaskState::Disabled };
            }
            (Action::SetStartupEnabled { location, name, .. }, State::Enabled(on)) => {
                let it = self.inventory.startup.items.iter_mut().find(|i| i.location == *location && i.name == *name);
                it.ok_or(SysError::NotFound)?.state = if *on { StartupState::Enabled } else { StartupState::Disabled };
            }
            (Action::SetRegistryDword { key, .. }, State::Dword(v)) => {
                self.registry.insert(*key, *v);
            }
            (Action::CleanFolder { id, .. }, State::Files { .. }) => {
                if owner_running(id, &self.running) {
                    return Err(SysError::InUse);
                }
                let left = if id == "user-temp" { TEMP_IN_USE } else { (0, 0) };
                *self.cleanup.get_mut(id).ok_or(SysError::NotFound)? = left;
            }
            (Action::SetPowerScheme { .. }, State::PowerScheme(g)) => {
                if ![BALANCED, HIGH_PERFORMANCE, POWER_SAVER].contains(&g.as_str()) {
                    return Err(SysError::NotFound);
                }
                self.power_scheme.clone_from(g);
            }
            _ => return Err(SysError::Invalid("state")),
        }
        Ok(())
    }

    /// Simulated running process that owns a cleanup location.
    pub fn set_running(&mut self, images: &[&str]) {
        self.running = images.iter().map(|s| s.to_lowercase()).collect();
    }

    pub fn restore_point(&mut self) -> RestorePoint {
        self.elevated = true;
        self.restore_points += 1;
        RestorePoint::Created
    }
}

/// Owners of the simulated cleanup locations (mirrors `cleanup.toml`).
fn owner_running(id: &str, running: &[String]) -> bool {
    let owner = match id {
        "chrome-cache" | "chrome-code-cache" => "chrome.exe",
        "edge-cache" => "msedge.exe",
        "firefox-cache" => "firefox.exe",
        "discord-cache" => "discord.exe",
        _ => return false,
    };
    running.iter().any(|r| r == owner)
}

#[cfg(test)]
mod tests {
    use pcu_core::batch::{Applier, BatchRequest, Preview, RevertItem, StateReader, StepOutcome, revert, run_batch};
    use pcu_core::inventory::{InventorySource, StartupLocation};
    use pcu_core::journal::Journal;

    use super::*;
    use crate::{FakeSystem, Scenario};

    #[test]
    fn demo_changes_show_in_the_inventory_and_revert() {
        let fake = FakeSystem::new(Scenario::gaming_desktop());
        let item = fake
            .startup_items()
            .unwrap()
            .items
            .into_iter()
            .find(|i| i.state == StartupState::Enabled && !i.location.display_only())
            .expect("an enabled entry");
        let svc = fake.services().unwrap().items.into_iter().find(|s| s.start.is_some()).expect("a service");
        let actions = vec![
            Action::SetStartupEnabled { location: item.location, name: item.name.clone(), enabled: false },
            Action::SetServiceStart { service: svc.name.clone(), to: ServiceStart::Disabled },
            Action::SetRegistryDword { key: KnownKey::GameDvrEnabled, value: 0 },
            Action::SetPowerScheme { scheme: HIGH_PERFORMANCE.into() },
        ];
        assert!(!fake.elevated());
        assert!(!Preview::read(&fake, &actions[0]).no_change());
        let journal = Journal::in_memory();
        let req = BatchRequest { description: "demo".into(), actions: actions.clone(), restore_point: true };
        let out = run_batch(&fake, &journal, &req, |_| {}).unwrap();
        assert_eq!(out.applied(), 4, "{out:?}");
        assert!(fake.elevated());
        assert_eq!(fake.state().restore_points, 1);
        let now = fake.startup_items().unwrap().items.into_iter().find(|i| i.name == item.name).unwrap();
        assert_eq!(now.state, StartupState::Disabled);
        assert_eq!(fake.read_state(&actions[3]).unwrap(), State::PowerScheme(HIGH_PERFORMANCE.into()));

        let batch = &journal.load().unwrap().batches[0];
        let items: Vec<RevertItem> = batch.revertible_steps().map(|s| RevertItem::from_step(&batch.id, s)).collect();
        revert(&fake, &journal, &items);
        for a in &actions {
            assert_eq!(
                fake.read_state(a).unwrap(),
                FakeState::new(Scenario::gaming_desktop().inventory).read(a).unwrap()
            );
        }
    }

    #[test]
    fn simulated_cleanup_reports_what_is_left_and_respects_running_owners() {
        let fake = FakeSystem::new(Scenario::gaming_desktop());
        let temp = Action::CleanFolder { id: "user-temp".into(), admin: false, permanent: false };
        let chrome = Action::CleanFolder { id: "chrome-cache".into(), admin: false, permanent: false };
        assert_eq!(fake.read_state(&chrome), Err(SysError::InUse), "chrome runs in this scenario");
        let journal = Journal::in_memory();
        let req = BatchRequest { description: "clean".into(), actions: vec![temp.clone()], restore_point: false };
        let out = run_batch(&fake, &journal, &req, |_| {}).unwrap();
        let left = State::Files { files: TEMP_IN_USE.0, bytes: TEMP_IN_USE.1 };
        assert!(matches!(&out.steps[0], StepOutcome::Applied { after: Some(a), .. } if *a == left), "{out:?}");
        let ghost = Action::CleanFolder { id: "no-such-entry".into(), admin: false, permanent: false };
        assert_eq!(fake.read_state(&ghost), Err(SysError::NotFound));
        fake.state().set_running(&[]);
        assert!(fake.read_state(&chrome).is_ok());
    }

    #[test]
    fn game_libraries_are_found_on_the_simulated_volumes() {
        use pcu_core::disk::VolumeSource;
        let fake = FakeSystem::new(Scenario::gaming_desktop());
        let libs = fake.game_libraries(&fake.volumes().unwrap());
        assert!(libs.iter().any(|l| l.ends_with(r"SteamLibrary\steamapps\common")), "{libs:?}");
    }

    #[test]
    fn missing_subjects_and_unknown_power_plans_fail() {
        let fake = FakeSystem::new(Scenario::low_ram_laptop());
        let ghost = Action::SetStartupEnabled {
            location: StartupLocation::UserRun { once: false },
            name: "ghost".into(),
            enabled: false,
        };
        assert_eq!(fake.read_state(&ghost), Err(SysError::NotFound));
        let plan = Action::SetPowerScheme { scheme: "00000000-0000-0000-0000-000000000000".into() };
        assert_eq!(fake.write_state(&plan, &plan.target()), Err(SysError::NotFound));
    }
}
