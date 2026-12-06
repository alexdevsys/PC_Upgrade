//! Profile plans (PLAN phase 7): turns a profile, the machine facts and the
//! current inventory into a list of typed actions, each linked to the
//! knowledge-base entry that explains its impact, risk and how to undo it.
//!
//! A plan only *proposes*: the user ticks what they want, the items go to the
//! change queue, and the usual preview → confirm → apply → journal flow runs.
//! Services, tasks and startup entries appear only when the profile
//! recommends a change and the item is not already in that state. Tweaks and
//! cleanup entries are always listed: the recommended ones start ticked, the
//! rest are offered as optional.

use pcu_core::action::{Action, ServiceStart};
use pcu_core::inventory::{ScheduledTask, ServiceInfo, StartupItem, StartupState};
use pcu_core::kb::{Advice, Entry, MachineFacts, Profile};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    Startup,
    Services,
    Tasks,
    Tweaks,
    Cleanup,
}

impl Group {
    pub const ALL: [Group; 5] = [Group::Startup, Group::Services, Group::Tasks, Group::Tweaks, Group::Cleanup];
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanItem {
    pub group: Group,
    pub action: Action,
    /// Explains the change: impact, risk, how to undo it, sources.
    pub entry: &'static Entry,
    /// What is changed, as the user knows it (service display name, entry name...).
    pub subject: String,
    /// Recommended for this profile on this machine (starts ticked).
    pub recommended: bool,
}

/// The inventory lists a plan is built from (any may be empty if not read).
#[derive(Debug, Clone, Copy, Default)]
pub struct Inventory<'a> {
    pub services: &'a [ServiceInfo],
    pub tasks: &'a [ScheduledTask],
    pub startup: &'a [StartupItem],
}

/// Builds the plan for `profile`. Pure: reads nothing from the system.
pub fn build(profile: Profile, facts: &MachineFacts, inv: &Inventory<'_>) -> Vec<PlanItem> {
    let mut out = Vec::new();
    for item in inv.startup {
        if item.location.display_only() || item.state != StartupState::Enabled {
            continue;
        }
        let Some(e) = crate::startup(item.image.as_deref(), &item.name) else { continue };
        if e.entry.advice(profile, facts) == Advice::Disabled {
            out.push(PlanItem {
                group: Group::Startup,
                action: Action::SetStartupEnabled { location: item.location, name: item.name.clone(), enabled: false },
                entry: &e.entry,
                subject: item.name.clone(),
                recommended: true,
            });
        }
    }
    for s in inv.services {
        // Per-user instances (`Name_1a2b3`) are recreated at each sign-in: only templates are changed.
        if s.per_user && s.template_name() != s.name {
            continue;
        }
        let Some(e) = crate::service(s.template_name()) else { continue };
        let Some(current) = s.start.and_then(ServiceStart::from_kind) else { continue };
        let to = match e.entry.advice(profile, facts) {
            Advice::Manual if matches!(current, ServiceStart::Auto | ServiceStart::AutoDelayed) => ServiceStart::Manual,
            Advice::Disabled if current != ServiceStart::Disabled => ServiceStart::Disabled,
            _ => continue,
        };
        let subject = if s.display_name.is_empty() { s.name.clone() } else { s.display_name.clone() };
        out.push(PlanItem {
            group: Group::Services,
            action: Action::SetServiceStart { service: s.name.clone(), to },
            entry: &e.entry,
            subject,
            recommended: true,
        });
    }
    for t in inv.tasks {
        let Some(e) = crate::task(&t.path) else { continue };
        if t.enabled && e.entry.advice(profile, facts) == Advice::Disabled {
            out.push(PlanItem {
                group: Group::Tasks,
                action: Action::SetTaskEnabled { path: t.path.clone(), enabled: false },
                entry: &e.entry,
                subject: t.path.clone(),
                recommended: true,
            });
        }
    }
    for t in crate::TWEAKS {
        // A tweak whose conditions are not known to hold is not offered at all
        // (e.g. the high-performance plan on a laptop or an unknown chassis).
        if !t.entry.conditions.iter().all(|&c| facts.satisfies(c)) {
            continue;
        }
        let recommended = t.entry.advice(profile, facts) == Advice::Apply;
        for a in t.actions {
            out.push(PlanItem {
                group: Group::Tweaks,
                action: a.action(),
                entry: &t.entry,
                subject: String::new(),
                recommended,
            });
        }
    }
    for c in crate::CLEANUP {
        out.push(PlanItem {
            group: Group::Cleanup,
            action: c.action(false),
            entry: &c.entry,
            subject: String::new(),
            recommended: c.entry.advice(profile, facts) == Advice::Propose,
        });
    }
    // Stable: keeps the knowledge-base order inside each group.
    out.sort_by_key(|i| i.group);
    out
}

#[cfg(test)]
mod tests {
    use pcu_core::inventory::{ServiceState, StartKind, StartupLocation, TaskState};

    use super::*;

    fn svc(name: &str, start: StartKind) -> ServiceInfo {
        ServiceInfo {
            name: name.into(),
            display_name: format!("{name} display"),
            description: String::new(),
            start: Some(start),
            state: ServiceState::Running,
            pid: 0,
            binary_path: String::new(),
            account: String::new(),
            dependencies: Vec::new(),
            dependents: Vec::new(),
            per_user: false,
            config_denied: false,
        }
    }

    fn task(path: &str, enabled: bool) -> ScheduledTask {
        ScheduledTask {
            path: path.into(),
            enabled,
            state: if enabled { TaskState::Ready } else { TaskState::Disabled },
            hidden: false,
            author: String::new(),
            actions: Vec::new(),
            triggers: Vec::new(),
            elevated: false,
            user: String::new(),
            last_run: None,
            next_run: None,
        }
    }

    fn run(name: &str, image: &str, state: StartupState) -> StartupItem {
        StartupItem {
            location: StartupLocation::UserRun { once: false },
            name: name.into(),
            command: format!("\"C:\\x\\{image}\""),
            image: Some(image.into()),
            state,
        }
    }

    fn desktop() -> MachineFacts {
        MachineFacts { laptop: Some(false), win11: Some(true), ..MachineFacts::default() }
    }

    fn sample() -> (Vec<ServiceInfo>, Vec<ScheduledTask>, Vec<StartupItem>) {
        (
            vec![
                svc("MapsBroker", StartKind::AutoDelayed),
                svc("TrkWks", StartKind::Auto),
                svc("DiagTrack", StartKind::Disabled),
                svc("UnknownSvc", StartKind::Auto),
            ],
            vec![
                task(r"\Microsoft\Windows\Customer Experience Improvement Program\Consolidator", true),
                task(r"\Microsoft\Windows\Customer Experience Improvement Program\UsbCeip", false),
                task(r"\Vendor\Unknown", true),
            ],
            vec![
                run("Spotify", "Spotify.exe", StartupState::Enabled),
                run("Teams", "ms-teams.exe", StartupState::Disabled),
            ],
        )
    }

    fn actions(plan: &[PlanItem], group: Group) -> Vec<&Action> {
        plan.iter().filter(|i| i.group == group).map(|i| &i.action).collect()
    }

    #[test]
    fn conservative_recommends_no_system_change() {
        let (s, t, st) = sample();
        let inv = Inventory { services: &s, tasks: &t, startup: &st };
        let plan = build(Profile::Conservative, &desktop(), &inv);
        assert!(plan.iter().all(|i| matches!(i.group, Group::Tweaks | Group::Cleanup)));
        assert!(plan.iter().filter(|i| i.recommended).all(|i| i.group == Group::Cleanup));
    }

    #[test]
    fn gaming_plan_only_changes_what_is_not_already_there() {
        let (s, t, st) = sample();
        let inv = Inventory { services: &s, tasks: &t, startup: &st };
        let plan = build(Profile::Gaming, &desktop(), &inv);
        assert_eq!(
            actions(&plan, Group::Services),
            [
                &Action::SetServiceStart { service: "MapsBroker".into(), to: ServiceStart::Manual },
                &Action::SetServiceStart { service: "TrkWks".into(), to: ServiceStart::Manual },
            ],
            "DiagTrack is already disabled; unknown services are never touched"
        );
        assert_eq!(
            actions(&plan, Group::Tasks),
            [&Action::SetTaskEnabled {
                path: r"\Microsoft\Windows\Customer Experience Improvement Program\Consolidator".into(),
                enabled: false
            }]
        );
        assert_eq!(actions(&plan, Group::Startup).len(), 1, "Teams is already disabled");
        let dvr = plan.iter().find(|i| i.entry.id == "game-dvr-off").expect("tweak");
        assert!(dvr.recommended);
        assert!(plan.iter().any(|i| i.entry.id == "high-performance-power-plan" && i.recommended));
        assert!(plan.iter().filter(|i| i.group != Group::Tweaks && i.group != Group::Cleanup).all(|i| i.recommended));
        let groups: Vec<Group> = plan.iter().map(|i| i.group).collect();
        assert!(groups.is_sorted());
    }

    #[test]
    fn conditional_tweaks_need_known_facts() {
        let plan = build(Profile::Gaming, &MachineFacts::default(), &Inventory::default());
        assert!(!plan.iter().any(|i| i.entry.id == "high-performance-power-plan"));
        let laptop = MachineFacts { laptop: Some(true), ..MachineFacts::default() };
        assert!(
            !build(Profile::Gaming, &laptop, &Inventory::default())
                .iter()
                .any(|i| matches!(i.action, Action::SetPowerScheme { .. }))
        );
    }

    #[test]
    fn per_user_instances_are_skipped() {
        let mut inst = svc("MapsBroker_1a2b3", StartKind::Auto);
        inst.per_user = true;
        let s = [inst];
        let plan = build(Profile::Gaming, &desktop(), &Inventory { services: &s, ..Inventory::default() });
        assert!(actions(&plan, Group::Services).is_empty());
    }

    #[test]
    fn every_plan_action_is_valid() {
        let (s, t, st) = sample();
        let inv = Inventory { services: &s, tasks: &t, startup: &st };
        for p in Profile::ALL {
            for i in build(p, &desktop(), &inv) {
                assert!(i.action.validate().is_ok(), "{:?}", i.action);
            }
        }
    }
}
