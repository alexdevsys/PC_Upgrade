//! Optimise section (PLAN phase 7): profile selector, memory/storage/games
//! recommendations and the profile plan. Ticked items go to the change queue;
//! nothing is applied from here. Every read runs on a worker thread.

use std::collections::{HashMap, HashSet};

use eframe::egui::{self, Color32, RichText, Ui};
use pcu_core::action::Action;
use pcu_core::advice::{AdviceInput, recommendations};
use pcu_core::batch::Preview;
use pcu_core::disk::{MediaKind, Volume};
use pcu_core::inventory::{ScheduledTask, ServiceInfo, StartupItem, StartupState};
use pcu_core::kb::{MachineFacts, Profile, Risk};
use pcu_core::{Backend, Mode, SysError, SystemInfo};
use pcu_knowledge::plan::{self, Group, PlanItem};

use crate::changes_view::ChangeQueue;
use crate::i18n::{
    Lang, area_label, describe, error_text, group_label, profile_description, profile_label, recommendation_text,
    reversibility_label, risk_label, state_text, target_text,
};
use crate::inventory_view::machine_facts;
use crate::perf_view::finding_card;
use crate::worker::Pending;

/// Everything the plan and the recommendations are built from.
#[derive(Debug, Default)]
struct Snapshot {
    services: Vec<ServiceInfo>,
    tasks: Vec<ScheduledTask>,
    startup: Vec<StartupItem>,
    volumes: Vec<Volume>,
    libraries: Vec<String>,
    /// Lists that could not be read.
    errors: u32,
}

fn load(backend: &Backend) -> Snapshot {
    let mut s = Snapshot::default();
    let inv = &backend.inventory;
    match inv.services() {
        Ok(l) => s.services = l.items,
        Err(_) => s.errors += 1,
    }
    match inv.scheduled_tasks() {
        Ok(l) => s.tasks = l.items,
        Err(_) => s.errors += 1,
    }
    match inv.startup_items() {
        Ok(l) => s.startup = l.items,
        Err(_) => s.errors += 1,
    }
    match backend.volumes.volumes() {
        Ok(v) => {
            s.libraries = backend.volumes.game_libraries(&v);
            s.volumes = v;
        }
        Err(_) => s.errors += 1,
    }
    s
}

#[derive(Debug)]
pub struct OptimizeView {
    profile: Profile,
    data: Option<Pending<Snapshot>>,
    /// Plan for (profile, facts) of the current snapshot.
    plan: Option<(Profile, MachineFacts, Vec<PlanItem>)>,
    previews: Option<Pending<Vec<Preview>>>,
    /// Subject key → ticked. Reset when the plan is rebuilt.
    ticked: HashMap<String, bool>,
    /// Cleanup ids marked "for good".
    permanent: HashSet<String>,
    added: bool,
}

impl Default for OptimizeView {
    fn default() -> Self {
        Self {
            profile: Profile::Balanced,
            data: None,
            plan: None,
            previews: None,
            ticked: HashMap::new(),
            permanent: HashSet::new(),
            added: false,
        }
    }
}

fn risk_color(risk: Risk) -> Color32 {
    match risk {
        Risk::Low => Color32::from_rgb(0x2e, 0x7d, 0x32),
        Risk::Medium => Color32::from_rgb(0xef, 0x6c, 0x00),
        Risk::High => Color32::from_rgb(0xc6, 0x28, 0x28),
    }
}

/// Machine facts plus what the volumes tell (system on a hard disk).
fn facts(system: Option<&SystemInfo>, volumes: &[Volume]) -> MachineFacts {
    let mut f = machine_facts(system);
    f.system_on_hdd = volumes.iter().find(|v| v.system).map(|v| v.media == MediaKind::Hdd);
    f
}

impl OptimizeView {
    /// Reads the inventory and volumes the first time the view is shown.
    pub fn activate(&mut self, ctx: &egui::Context, backend: &Backend) {
        if self.data.is_none() {
            let b = backend.clone();
            self.data = Some(Pending::spawn(ctx, "optimize", move || load(&b)));
            self.plan = None;
            self.previews = None;
        }
    }

    /// The system changed (a batch was applied or reverted): read everything again.
    pub fn invalidate(&mut self) {
        self.data = None;
        self.plan = None;
        self.previews = None;
    }

    pub fn poll(&mut self) {
        if let Some(d) = &mut self.data {
            d.poll();
        }
        if let Some(p) = &mut self.previews {
            p.poll();
        }
    }

    fn rebuild(&mut self, ctx: &egui::Context, backend: &Backend, facts: MachineFacts) {
        let Some(Pending::Ready(snap)) = &self.data else { return };
        if self.plan.as_ref().is_some_and(|(p, f, _)| *p == self.profile && *f == facts) {
            return;
        }
        let inv = plan::Inventory { services: &snap.services, tasks: &snap.tasks, startup: &snap.startup };
        let items = plan::build(self.profile, &facts, &inv);
        self.ticked = items.iter().map(|i| (i.action.subject_key(), i.recommended)).collect();
        let reader = backend.actions.clone();
        let actions: Vec<Action> = items.iter().map(|i| i.action.clone()).collect();
        self.previews = Some(Pending::spawn(ctx, "optimize-preview", move || {
            actions.iter().map(|a| Preview::read(reader.as_ref(), a)).collect()
        }));
        self.plan = Some((self.profile, facts, items));
    }

    /// Returns `true` when items were added to the queue (the app shows Changes).
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        lang: Lang,
        backend: &Backend,
        system: Option<&SystemInfo>,
        mode: Mode,
        queue: &mut ChangeQueue,
    ) -> bool {
        let o = lang.opt();
        let ctx = ui.ctx().clone();
        ui.heading(o.title);
        ui.label(o.intro);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(o.profile);
            for p in Profile::ALL {
                ui.selectable_value(&mut self.profile, p, profile_label(lang, p));
            }
            if ui.button(o.refresh).clicked() {
                self.invalidate();
                self.activate(&ctx, backend);
            }
        });
        ui.weak(profile_description(lang, self.profile));
        ui.add_space(8.0);

        let snap = match &self.data {
            Some(Pending::Ready(s)) => s,
            Some(Pending::Lost) => {
                ui.colored_label(ui.visuals().error_fg_color, o.load_errors);
                return false;
            }
            _ => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(o.loading);
                });
                return false;
            }
        };
        if snap.errors > 0 {
            ui.colored_label(ui.visuals().warn_fg_color, o.load_errors);
        }
        let f = facts(system, &snap.volumes);
        let enabled_startup =
            snap.startup.iter().filter(|i| i.state == StartupState::Enabled && !i.location.display_only()).count();
        let recs = recommendations(&AdviceInput {
            total_ram: system.map(|s| s.total_ram_bytes),
            profile: self.profile,
            enabled_startup: Some(enabled_startup),
            volumes: &snap.volumes,
            game_libraries: &snap.libraries,
        });

        egui::CollapsingHeader::new(RichText::new(o.recommendations).strong()).default_open(true).show(ui, |ui| {
            let s = lang.strings();
            let mut area = None;
            for r in &recs {
                if area != Some(r.area()) {
                    area = Some(r.area());
                    ui.label(RichText::new(area_label(lang, r.area())).strong());
                }
                finding_card(ui, s, r.severity(), &recommendation_text(lang, r));
            }
        });
        ui.add_space(8.0);

        self.rebuild(&ctx, backend, f);
        self.plan_ui(ui, lang, mode, queue)
    }

    fn plan_ui(&mut self, ui: &mut Ui, lang: Lang, mode: Mode, queue: &mut ChangeQueue) -> bool {
        let o = lang.opt();
        let c = lang.chg();
        let Some((_, _, items)) = &self.plan else { return false };
        ui.strong(o.plan);
        ui.weak(o.plan_hint);
        let previews = match &self.previews {
            Some(Pending::Ready(p)) => Some(p),
            _ => None,
        };
        let mut hidden = 0usize;
        for group in Group::ALL {
            let rows: Vec<(usize, &PlanItem)> = items.iter().enumerate().filter(|(_, i)| i.group == group).collect();
            ui.add_space(6.0);
            ui.label(RichText::new(group_label(lang, group)).strong());
            let mut shown = 0usize;
            egui::Grid::new(("plan", group as u8)).num_columns(7).striped(true).spacing([14.0, 4.0]).show(ui, |ui| {
                if !rows.is_empty() {
                    for h in [o.col_change, o.col_now, o.col_after, o.col_risk, o.col_undo, "", ""] {
                        ui.strong(h);
                    }
                    ui.end_row();
                }
                for (i, item) in rows {
                    let preview = previews.and_then(|v| v.get(i));
                    if preview.is_some_and(Preview::no_change) {
                        hidden += 1;
                        continue;
                    }
                    shown += 1;
                    let key = item.action.subject_key();
                    let blocked = preview.is_some_and(|p| p.current.is_err());
                    let ticked = self.ticked.entry(key).or_insert(item.recommended);
                    if blocked {
                        *ticked = false;
                    }
                    let mut label = describe(lang, &item.action);
                    if !item.subject.is_empty() && !label.contains(&item.subject) {
                        label = format!("{label} — {}", item.subject);
                    }
                    if !item.recommended {
                        label = format!("{label} ({})", o.optional);
                    }
                    let entry = item.entry;
                    let tip = if lang == Lang::Es {
                        format!("{}\n\n{}\n\n{}", entry.what.es, entry.impact.es, entry.revert.es)
                    } else {
                        format!("{}\n\n{}\n\n{}", entry.what.en, entry.impact.en, entry.revert.en)
                    };
                    ui.add_enabled(!blocked, egui::Checkbox::new(ticked, label)).on_hover_text(tip);
                    match preview.map(|p| &p.current) {
                        None => {
                            ui.label(o.measuring);
                        }
                        Some(Ok(s)) => {
                            ui.label(state_text(lang, s));
                        }
                        Some(Err(e)) => {
                            let mut text = error_text(lang, e);
                            if *e == SysError::InUse
                                && let Action::CleanFolder { id, .. } = &item.action
                                && let Some(ce) = pcu_knowledge::cleanup(id)
                            {
                                text = format!("{} {}", o.in_use_by, ce.spec.owner_processes.join(", "));
                            }
                            ui.colored_label(ui.visuals().warn_fg_color, text);
                        }
                    }
                    let action = final_action(&self.permanent, item);
                    ui.label(RichText::new(format!("→ {}", target_text(lang, &action))).strong());
                    let risk = entry.risk.max(action.risk());
                    ui.label(RichText::new(risk_label(lang, risk)).color(risk_color(risk)));
                    ui.label(reversibility_label(lang, action.reversibility()));
                    if action.needs_elevation() {
                        ui.label(RichText::new(format!("🛡 {}", c.needs_admin)).small())
                            .on_hover_text(c.needs_admin_tip);
                    } else {
                        ui.label("");
                    }
                    match &item.action {
                        Action::CleanFolder { id, admin: false, .. }
                            if pcu_knowledge::cleanup(id).is_some_and(|e| e.spec.permanent_allowed) =>
                        {
                            let mut on = self.permanent.contains(id);
                            if ui.checkbox(&mut on, o.permanent).on_hover_text(o.permanent_tip).changed() {
                                if on {
                                    self.permanent.insert(id.clone());
                                } else {
                                    self.permanent.remove(id);
                                }
                            }
                        }
                        _ => {
                            ui.label("");
                        }
                    }
                    ui.end_row();
                }
            });
            if shown == 0 {
                ui.weak(o.nothing_to_do);
            }
        }
        if hidden > 0 {
            ui.weak(format!("{hidden} {}", o.already_done));
        }
        ui.add_space(8.0);
        if mode == Mode::ReadOnly {
            ui.colored_label(ui.visuals().warn_fg_color, o.read_only_hint);
        }
        let selected: Vec<(Action, Risk)> = items
            .iter()
            .enumerate()
            .filter(|(i, item)| {
                let preview = previews.and_then(|v| v.get(*i));
                let visible = preview.is_some_and(|p| !p.no_change() && p.current.is_ok());
                visible && self.ticked.get(&item.action.subject_key()).copied().unwrap_or(false)
            })
            .map(|(_, item)| (final_action(&self.permanent, item), item.entry.risk))
            .collect();
        let mut added = false;
        ui.horizontal(|ui| {
            let can = mode != Mode::ReadOnly && previews.is_some() && !selected.is_empty();
            let text = format!("{} ({})", o.add_selected, selected.len());
            if ui.add_enabled(can, egui::Button::new(RichText::new(text).strong())).clicked() {
                for (action, risk) in &selected {
                    queue.add(action.clone(), Some(*risk));
                }
                added = true;
            }
            if ui.button(o.select_recommended).clicked() {
                for item in items {
                    self.ticked.insert(item.action.subject_key(), item.recommended);
                }
            }
            if ui.button(o.select_none).clicked() {
                self.ticked.values_mut().for_each(|t| *t = false);
            }
        });
        if added {
            self.added = true;
        }
        if self.added {
            ui.weak(o.added);
        }
        added
    }
}

/// The plan action, with the user's "for good" choice applied to cleanups.
fn final_action(permanent: &HashSet<String>, item: &PlanItem) -> Action {
    match &item.action {
        Action::CleanFolder { id, .. } => {
            pcu_knowledge::cleanup(id).map_or_else(|| item.action.clone(), |e| e.action(permanent.contains(id)))
        }
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use pcu_sys_fake::Scenario;

    use super::*;

    #[test]
    fn demo_snapshot_builds_a_gaming_plan_with_previews() {
        let backend = pcu_sys_fake::backend(Scenario::gaming_desktop());
        let snap = load(&backend);
        assert_eq!(snap.errors, 0);
        assert!(!snap.libraries.is_empty());
        let f = MachineFacts { laptop: Some(false), win11: Some(true), ..MachineFacts::default() };
        let inv = plan::Inventory { services: &snap.services, tasks: &snap.tasks, startup: &snap.startup };
        let items = plan::build(Profile::Gaming, &f, &inv);
        assert!(items.iter().any(|i| i.group == Group::Startup));
        assert!(items.iter().any(|i| i.group == Group::Cleanup && i.recommended));
        // Previews read in a worker, as the view does.
        let ctx = egui::Context::default();
        let reader = backend.actions.clone();
        let actions: Vec<Action> = items.iter().map(|i| i.action.clone()).collect();
        let mut p = Pending::spawn(&ctx, "t", move || {
            actions.iter().map(|a| Preview::read(reader.as_ref(), a)).collect::<Vec<_>>()
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while matches!(p, Pending::Loading(_)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
            p.poll();
        }
        let Pending::Ready(previews) = p else { panic!("previews") };
        assert_eq!(previews.len(), items.len());
        // Chrome runs in this scenario: its cache cannot be proposed.
        let chrome = items.iter().position(|i| i.entry.id == "chrome-cache").unwrap();
        assert_eq!(previews[chrome].current, Err(SysError::InUse));
    }

    #[test]
    fn permanent_choice_only_applies_where_allowed() {
        let mut v = OptimizeView::default();
        let item = |id: &str| PlanItem {
            group: Group::Cleanup,
            action: pcu_knowledge::cleanup(id).unwrap().action(false),
            entry: &pcu_knowledge::cleanup(id).unwrap().entry,
            subject: String::new(),
            recommended: true,
        };
        v.permanent.insert("user-temp".into());
        v.permanent.insert("discord-cache".into());
        assert!(matches!(final_action(&v.permanent, &item("user-temp")), Action::CleanFolder { permanent: false, .. }));
        assert!(matches!(
            final_action(&v.permanent, &item("discord-cache")),
            Action::CleanFolder { permanent: true, .. }
        ));
        assert!(matches!(
            final_action(&v.permanent, &item("windows-temp")),
            Action::CleanFolder { permanent: true, .. }
        ));
    }
}
