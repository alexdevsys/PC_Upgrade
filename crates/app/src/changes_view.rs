//! Changes section (PLAN phase 6): mode selector, pending changes with their
//! preview (current → after), confirmation, batch result and the journal
//! history with revert. Reads and writes run on worker threads; the UI never
//! waits on the system.

use std::sync::Arc;

use eframe::egui::{self, Color32, RichText, Ui};
use pcu_core::action::Action;
use pcu_core::batch::{Applier, BatchOutcome, BatchRequest, Preview, RevertItem, RevertOutcome, StepOutcome};
use pcu_core::journal::{BatchRecord, History, Journal};
use pcu_core::kb::Risk;
use pcu_core::{Backend, Mode, SysError};

use crate::i18n::{
    Lang, describe, error_text, format_datetime, mode_label, restore_point_text, revert_text, risk_label, state_text,
    step_text, target_text,
};
use crate::worker::Pending;

/// Where confirmed changes go: the applier (absent in builds without `apply`
/// on the real system) and the journal.
#[derive(Clone)]
pub struct Executor {
    pub applier: Option<Arc<dyn Applier>>,
    pub journal: Journal,
}

impl std::fmt::Debug for Executor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Executor").field("can_apply", &self.applier.is_some()).finish_non_exhaustive()
    }
}

/// One pending change and the risk shown for it (the action's own risk,
/// raised to the knowledge base's risk for its subject).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub action: Action,
    pub risk: Risk,
}

/// Pending changes, filled from the inventory views.
#[derive(Debug, Default)]
pub struct ChangeQueue {
    items: Vec<Planned>,
    /// Bumped on every change so previews are read again.
    generation: u64,
}

impl ChangeQueue {
    /// Adds a change; a pending change to the same subject is replaced.
    pub fn add(&mut self, action: Action, kb_risk: Option<Risk>) {
        let risk = kb_risk.map_or(action.risk(), |r| r.max(action.risk()));
        let key = action.subject_key();
        self.items.retain(|p| p.action.subject_key() != key);
        self.items.push(Planned { action, risk });
        self.generation += 1;
    }

    pub fn contains(&self, action: &Action) -> bool {
        self.items.iter().any(|p| p.action == *action)
    }

    fn remove(&mut self, i: usize) {
        if i < self.items.len() {
            self.items.remove(i);
            self.generation += 1;
        }
    }

    fn clear(&mut self) {
        self.items.clear();
        self.generation += 1;
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }
}

type Reverts = Vec<(RevertItem, RevertOutcome)>;

#[derive(Debug)]
pub struct ChangesView {
    pub queue: ChangeQueue,
    previews: Option<(u64, Pending<Vec<Preview>>)>,
    restore_point: bool,
    /// Confirmation dialog open; the flag is the high-risk acknowledgement.
    confirm: Option<bool>,
    running: Option<Pending<Result<BatchOutcome, SysError>>>,
    /// The changes of the batch being applied, in order.
    last_planned: Vec<Planned>,
    last: Option<(Vec<Planned>, Result<BatchOutcome, SysError>)>,
    history: Option<Pending<Result<History, SysError>>>,
    reverting: Option<Pending<Reverts>>,
    last_revert: Option<Reverts>,
    elevated: bool,
    /// Set when the system (or the demo state) changed: inventories must be read again.
    pub system_changed: bool,
}

impl Default for ChangesView {
    fn default() -> Self {
        Self {
            queue: ChangeQueue::default(),
            previews: None,
            restore_point: true,
            confirm: None,
            running: None,
            last_planned: Vec::new(),
            last: None,
            history: None,
            reverting: None,
            last_revert: None,
            elevated: false,
            system_changed: false,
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

impl ChangesView {
    /// An elevated session is active (top-bar badge). Updated after each batch.
    pub fn elevated(&self) -> bool {
        self.elevated
    }

    pub fn busy(&self) -> bool {
        self.running.is_some() || self.reverting.is_some()
    }

    pub fn poll(&mut self, exec: &Executor) {
        if let Some((_, p)) = &mut self.previews {
            p.poll();
        }
        if let Some(h) = &mut self.history {
            h.poll();
        }
        if let Some(r) = &mut self.running {
            r.poll();
            if let Pending::Ready(_) | Pending::Lost = r {
                let result = match self.running.take() {
                    Some(Pending::Ready(res)) => res,
                    _ => Err(SysError::Other { code: 0, context: "worker lost" }),
                };
                let planned = std::mem::take(&mut self.last_planned);
                if let Ok(out) = &result {
                    // Done changes leave the queue; failed or skipped ones stay for a retry.
                    let done: Vec<&Action> = planned
                        .iter()
                        .zip(&out.steps)
                        .filter(|(_, s)| matches!(s, StepOutcome::Applied { .. } | StepOutcome::Unchanged))
                        .map(|(p, _)| &p.action)
                        .collect();
                    self.queue.items.retain(|p| !done.contains(&&p.action));
                    self.queue.generation += 1;
                }
                self.last = Some((planned, result));
                self.after_change(exec);
            }
        }
        if let Some(r) = &mut self.reverting {
            r.poll();
            match self.reverting.take() {
                Some(Pending::Ready(v)) => {
                    self.last_revert = Some(v);
                    self.after_change(exec);
                }
                Some(Pending::Lost) => self.after_change(exec),
                other => self.reverting = other,
            }
        }
    }

    fn after_change(&mut self, exec: &Executor) {
        self.history = None;
        self.previews = None;
        self.system_changed = true;
        self.elevated = exec.applier.as_ref().is_some_and(|a| a.elevated());
    }

    fn load_history(&mut self, ctx: &egui::Context, exec: &Executor) {
        if self.history.is_none() {
            let journal = exec.journal.clone();
            self.history = Some(Pending::spawn(ctx, "journal", move || journal.load()));
        }
    }

    fn load_previews(&mut self, ctx: &egui::Context, backend: &Backend) {
        let fresh = self.previews.as_ref().is_some_and(|(g, _)| *g == self.queue.generation);
        if fresh || self.queue.items.is_empty() {
            return;
        }
        let reader = backend.actions.clone();
        let actions: Vec<Action> = self.queue.items.iter().map(|p| p.action.clone()).collect();
        let job = Pending::spawn(ctx, "preview", move || {
            actions.iter().map(|a| Preview::read(reader.as_ref(), a)).collect::<Vec<_>>()
        });
        self.previews = Some((self.queue.generation, job));
    }

    pub fn ui(&mut self, ui: &mut Ui, lang: Lang, mode: &mut Mode, modes: &[Mode], backend: &Backend, exec: &Executor) {
        let c = lang.chg();
        let ctx = ui.ctx().clone();
        self.load_history(&ctx, exec);
        if *mode != Mode::ReadOnly {
            self.load_previews(&ctx, backend);
        }
        ui.heading(c.title);
        ui.horizontal(|ui| {
            ui.label(c.mode);
            for m in modes {
                ui.add_enabled_ui(!self.busy(), |ui| ui.selectable_value(mode, *m, mode_label(lang, *m)));
            }
        });
        ui.weak(match mode {
            Mode::ReadOnly => c.hint_read_only,
            Mode::DryRun => c.hint_dry_run,
            Mode::Apply => c.hint_apply,
        });
        if !modes.contains(&Mode::Apply) {
            ui.weak(c.apply_not_compiled);
        }
        if backend.name == "demo" {
            ui.weak(c.demo_note);
        }
        ui.add_space(8.0);
        if *mode != Mode::ReadOnly {
            self.pending_ui(ui, lang, *mode, exec);
            ui.add_space(8.0);
        }
        self.result_ui(ui, lang, exec);
        ui.add_space(8.0);
        self.history_ui(ui, lang, exec);
        self.confirm_ui(&ctx, lang, exec);
    }

    fn pending_ui(&mut self, ui: &mut Ui, lang: Lang, mode: Mode, exec: &Executor) {
        let c = lang.chg();
        ui.strong(format!("{} ({})", c.pending, self.queue.len()));
        if self.queue.items.is_empty() {
            ui.weak(c.pending_empty);
            return;
        }
        let previews = match &self.previews {
            Some((g, Pending::Ready(p))) if *g == self.queue.generation => Some(p),
            _ => None,
        };
        let previews_ready = previews.is_some();
        let mut remove = None;
        egui::Grid::new("pending_changes").num_columns(6).striped(true).spacing([16.0, 6.0]).show(ui, |ui| {
            for h in [c.col_change, c.col_now, c.col_after, c.col_risk, "", ""] {
                ui.strong(h);
            }
            ui.end_row();
            for (i, p) in self.queue.items.iter().enumerate() {
                ui.label(describe(lang, &p.action));
                let preview = previews.and_then(|v| v.get(i));
                match preview.map(|pr| &pr.current) {
                    None => {
                        ui.spinner();
                    }
                    Some(Ok(s)) => {
                        ui.label(state_text(lang, s));
                    }
                    Some(Err(e)) => {
                        ui.colored_label(ui.visuals().error_fg_color, error_text(lang, e));
                    }
                }
                let after = target_text(lang, &p.action);
                if preview.is_some_and(Preview::no_change) {
                    ui.weak(format!("{after} ({})", c.no_change));
                } else {
                    ui.label(RichText::new(format!("→ {after}")).strong());
                }
                ui.label(RichText::new(risk_label(lang, p.risk)).color(risk_color(p.risk)));
                if p.action.needs_elevation() {
                    ui.label(RichText::new(format!("🛡 {}", c.needs_admin)).small()).on_hover_text(c.needs_admin_tip);
                } else {
                    ui.label("");
                }
                if ui.add_enabled(!self.busy(), egui::Button::new(c.remove).small()).clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
        if let Some(i) = remove {
            self.queue.remove(i);
        }
        if self.queue.items.iter().all(|p| p.action.revertible()) {
            ui.weak(c.reversible);
        } else {
            ui.label(RichText::new(c.cleanup_not_revertible).color(ui.visuals().warn_fg_color));
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if mode == Mode::Apply && exec.applier.is_some() {
                ui.checkbox(&mut self.restore_point, c.restore_point).on_hover_text(c.restore_point_tip);
            }
        });
        ui.horizontal(|ui| {
            if mode == Mode::Apply && exec.applier.is_some() {
                let can = !self.busy() && previews_ready;
                if ui.add_enabled(can, egui::Button::new(RichText::new(c.apply).strong())).clicked() {
                    self.confirm = Some(false);
                }
            }
            if ui.add_enabled(!self.busy(), egui::Button::new(c.refresh)).clicked() {
                self.previews = None;
            }
            if ui.add_enabled(!self.busy(), egui::Button::new(c.clear)).clicked() {
                self.queue.clear();
            }
            if self.running.is_some() {
                ui.spinner();
                ui.label(c.running);
            }
        });
    }

    fn confirm_ui(&mut self, ctx: &egui::Context, lang: Lang, exec: &Executor) {
        let c = lang.chg();
        let Some(mut high_ack) = self.confirm else { return };
        let high = self.queue.items.iter().any(|p| p.risk == Risk::High);
        let admin = self.restore_point || self.queue.items.iter().any(|p| p.action.needs_elevation());
        let mut close = false;
        let mut go = false;
        let modal = egui::Modal::new(egui::Id::unique("confirm_changes")).show(ctx, |ui| {
            ui.set_max_width(560.0);
            ui.heading(c.confirm_title);
            ui.label(c.confirm_body);
            ui.add_space(6.0);
            for p in &self.queue.items {
                ui.label(format!("• {} → {}", describe(lang, &p.action), target_text(lang, &p.action)));
            }
            ui.add_space(6.0);
            if admin {
                ui.label(RichText::new(c.confirm_admin).color(ui.visuals().warn_fg_color));
            }
            if !self.restore_point {
                ui.label(RichText::new(c.confirm_no_restore).color(ui.visuals().warn_fg_color));
            }
            if self.queue.items.iter().any(|p| !p.action.revertible()) {
                ui.label(RichText::new(c.cleanup_not_revertible).color(ui.visuals().warn_fg_color));
            }
            if high {
                ui.checkbox(&mut high_ack, RichText::new(c.high_risk_ack).color(risk_color(Risk::High)));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(!high || high_ack, egui::Button::new(RichText::new(c.confirm_go).strong())).clicked()
                {
                    go = true;
                }
                if ui.button(c.cancel).clicked() {
                    close = true;
                }
            });
        });
        if modal.should_close() {
            close = true;
        }
        self.confirm = if close || go { None } else { Some(high_ack) };
        if go {
            self.start_batch(ctx, exec);
        }
    }

    fn start_batch(&mut self, ctx: &egui::Context, exec: &Executor) {
        let Some(applier) = exec.applier.clone() else { return };
        let journal = exec.journal.clone();
        let n = self.queue.items.len();
        let req = BatchRequest {
            description: format!("PC_Upgrade: {n} change(s)"),
            actions: self.queue.items.iter().map(|p| p.action.clone()).collect(),
            restore_point: self.restore_point,
        };
        self.last = None;
        self.last_revert = None;
        self.last_planned = self.queue.items.clone();
        self.running = Some(Pending::spawn(ctx, "apply", move || {
            pcu_core::batch::run_batch(applier.as_ref(), &journal, &req, |_| {})
        }));
    }

    fn start_revert(&mut self, ctx: &egui::Context, exec: &Executor, items: Vec<RevertItem>) {
        let Some(applier) = exec.applier.clone() else { return };
        if items.is_empty() || self.busy() {
            return;
        }
        let journal = exec.journal.clone();
        self.last_revert = None;
        self.reverting = Some(Pending::spawn(ctx, "revert", move || {
            let out = pcu_core::batch::revert(applier.as_ref(), &journal, &items);
            items.into_iter().zip(out).collect()
        }));
    }

    fn result_ui(&mut self, ui: &mut Ui, lang: Lang, exec: &Executor) {
        let c = lang.chg();
        let Some((planned, result)) = &self.last else { return };
        ui.strong(c.result_title);
        let mut revert = None;
        match result {
            Err(e) => {
                ui.colored_label(ui.visuals().error_fg_color, format!("{}: {}", c.journal_error, error_text(lang, e)));
            }
            Ok(out) => {
                if let Some(rp) = &out.restore_point {
                    ui.label(format!(
                        "{}: {}",
                        c.rp,
                        restore_point_text(lang, &rp.clone().map_err(|e| error_text(lang, &e)))
                    ));
                }
                for (p, step) in planned.iter().zip(&out.steps) {
                    let text = format!(
                        "• {} → {}: {}",
                        describe(lang, &p.action),
                        target_text(lang, &p.action),
                        step_text(lang, step)
                    );
                    if matches!(step, StepOutcome::Failed(_)) {
                        ui.colored_label(ui.visuals().error_fg_color, text);
                    } else {
                        ui.label(text);
                    }
                }
                if out.aborted {
                    ui.colored_label(ui.visuals().warn_fg_color, c.result_aborted);
                }
                let items: Vec<RevertItem> = planned
                    .iter()
                    .zip(&out.steps)
                    .enumerate()
                    .filter_map(|(seq, (p, s))| match s {
                        StepOutcome::Applied { prior, .. } if p.action.revertible() => Some(RevertItem {
                            batch: out.batch_id.clone(),
                            seq: u32::try_from(seq).unwrap_or(u32::MAX),
                            action: p.action.clone(),
                            prior: prior.clone(),
                        }),
                        _ => None,
                    })
                    .collect();
                if out.aborted
                    && !items.is_empty()
                    && ui.add_enabled(!self.busy(), egui::Button::new(c.revert_applied)).clicked()
                {
                    revert = Some(items);
                }
            }
        }
        if let Some(items) = revert {
            self.start_revert(ui.ctx(), exec, items);
        }
    }

    fn history_ui(&mut self, ui: &mut Ui, lang: Lang, exec: &Executor) {
        let c = lang.chg();
        ui.strong(c.history);
        if let Some(reverts) = &self.last_revert {
            for (item, r) in reverts {
                ui.label(format!("• {}: {}", describe(lang, &item.action), revert_text(lang, r)));
            }
        }
        if self.reverting.is_some() {
            ui.spinner();
        }
        let history = match &self.history {
            Some(Pending::Ready(Ok(h))) => h,
            Some(Pending::Ready(Err(e))) => {
                ui.colored_label(ui.visuals().error_fg_color, error_text(lang, e));
                return;
            }
            Some(Pending::Lost) => return,
            _ => {
                ui.spinner();
                return;
            }
        };
        if history.batches.is_empty() {
            ui.weak(c.history_empty);
        }
        if history.skipped_lines > 0 {
            ui.weak(format!("{} {}", history.skipped_lines, c.history_skipped));
        }
        let can_revert = exec.applier.is_some() && !self.busy();
        let mut revert = None;
        for batch in &history.batches {
            if let Some(items) = batch_ui(ui, lang, batch, can_revert) {
                revert = Some(items);
            }
        }
        if let Some(items) = revert {
            self.start_revert(ui.ctx(), exec, items);
        }
    }
}

/// One journaled batch. Returns the steps to revert if a button was clicked.
fn batch_ui(ui: &mut Ui, lang: Lang, batch: &BatchRecord, can_revert: bool) -> Option<Vec<RevertItem>> {
    let c = lang.chg();
    let mut out = None;
    let mut title = format!("{} · {}", format_datetime(batch.started), batch.description);
    if batch.interrupted() {
        title.push_str(" ⚠");
    } else if batch.aborted == Some(true) {
        title.push_str(&format!(" ({})", c.batch_aborted));
    }
    egui::CollapsingHeader::new(title).id_salt(("batch", &batch.id)).default_open(batch.interrupted()).show(ui, |ui| {
        if batch.interrupted() {
            ui.colored_label(ui.visuals().warn_fg_color, c.interrupted);
        }
        if let Some(rp) = &batch.restore_point {
            ui.label(format!("{}: {}", c.rp, restore_point_text(lang, rp)));
        }
        for step in &batch.steps {
            ui.horizontal(|ui| {
                let status = match (&step.applied, &step.reverted) {
                    (_, Some(Ok(()))) => c.reverted.to_owned(),
                    (Some(Ok(())), _) => c.step_applied.to_owned(),
                    (Some(Err(e)), _) => format!("{}: {e}", c.failed),
                    (None, _) => "⚠".to_owned(),
                };
                ui.label(format!(
                    "{}: {} → {} · {status}",
                    describe(lang, &step.action),
                    state_text(lang, &step.prior),
                    target_text(lang, &step.action),
                ));
                if step.revertible() && ui.add_enabled(can_revert, egui::Button::new(c.revert_one).small()).clicked() {
                    out = Some(vec![RevertItem::from_step(&batch.id, step)]);
                }
            });
        }
        let items: Vec<RevertItem> = batch.revertible_steps().map(|s| RevertItem::from_step(&batch.id, s)).collect();
        if items.len() > 1 && ui.add_enabled(can_revert, egui::Button::new(c.revert_batch)).clicked() {
            out = Some(items);
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use pcu_core::action::ServiceStart;

    use super::*;

    fn svc(to: ServiceStart) -> Action {
        Action::SetServiceStart { service: "SysMain".into(), to }
    }

    #[test]
    fn queue_replaces_changes_to_the_same_subject_and_raises_risk() {
        let mut q = ChangeQueue::default();
        q.add(svc(ServiceStart::Manual), None);
        q.add(svc(ServiceStart::Disabled), Some(Risk::High));
        assert_eq!(q.len(), 1);
        assert!(q.contains(&svc(ServiceStart::Disabled)));
        assert!(!q.contains(&svc(ServiceStart::Manual)));
        assert_eq!(q.items[0].risk, Risk::High);
        q.add(svc(ServiceStart::Manual), Some(Risk::Low));
        assert_eq!(q.items[0].risk, Risk::Low);
    }
}
