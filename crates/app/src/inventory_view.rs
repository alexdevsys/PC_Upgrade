//! Startup and Services sections (PLAN phase 5): read-only inventories joined
//! with the knowledge base. Each list is read once, on a worker thread, the
//! first time its section is shown; the profile selector only changes the
//! recommendations displayed. In dry-run and apply modes the detail panel
//! offers to queue a change (phase 6); nothing is applied from here.

use eframe::egui::{self, Align, Color32, Layout, RichText, Sense, Ui, vec2};
use pcu_core::action::{Action, ServiceStart};
use pcu_core::inventory::{
    Listing, ScheduledTask, ServiceInfo, ServiceState, StartKind, StartupItem, StartupState, TaskState,
};
use pcu_core::kb::{Advice, Entry, MachineFacts, Profile, Risk};
use pcu_core::{Backend, ChassisKind, Mode, SysError, SystemInfo};

use crate::changes_view::ChangeQueue;

use crate::disk_view::{cell, cell_rich, header};
use crate::i18n::{
    Lang, advice_label, condition_label, format_datetime, location_label, profile_label, risk_label,
    service_state_label, start_label, startup_state_label, task_state_label, trigger_label,
};
use crate::worker::Pending;

const ROW_H: f32 = 20.0;

type Load<T> = Option<Pending<Result<Listing<T>, SysError>>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartupTab {
    Entries,
    Tasks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SvcFilter {
    All,
    Running,
    Automatic,
    ThirdParty,
    Known,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Selected {
    Entry(usize),
    Task(usize),
    Service(usize),
}

pub struct InventoryView {
    startup: Load<StartupItem>,
    tasks: Load<ScheduledTask>,
    services: Load<ServiceInfo>,
    profile: Profile,
    tab: StartupTab,
    search: String,
    third_party_only: bool,
    startup_tasks_only: bool,
    svc_filter: SvcFilter,
    selected: Option<Selected>,
}

impl Default for InventoryView {
    fn default() -> Self {
        Self {
            startup: None,
            tasks: None,
            services: None,
            profile: Profile::Balanced,
            tab: StartupTab::Entries,
            search: String::new(),
            third_party_only: false,
            startup_tasks_only: false,
            svc_filter: SvcFilter::All,
            selected: None,
        }
    }
}

impl std::fmt::Debug for InventoryView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InventoryView").field("profile", &self.profile).finish_non_exhaustive()
    }
}

/// What the knowledge base says about one item, already resolved for display.
struct Verdict {
    entry: Option<&'static Entry>,
    advice: Option<Advice>,
}

impl Verdict {
    fn of(entry: Option<&'static Entry>, profile: Profile, facts: &MachineFacts) -> Self {
        Self { entry, advice: entry.map(|e| e.advice(profile, facts)) }
    }
}

fn startup_entry(i: &StartupItem) -> Option<&'static Entry> {
    pcu_knowledge::startup(i.image.as_deref(), &i.name).map(|e| &e.entry)
}

fn task_entry(t: &ScheduledTask) -> Option<&'static Entry> {
    pcu_knowledge::task(&t.path).map(|e| &e.entry)
}

fn service_entry(s: &ServiceInfo) -> Option<&'static Entry> {
    pcu_knowledge::service(s.template_name()).map(|e| &e.entry)
}

/// Facts the recommendations can rely on. Unknown facts never satisfy a condition.
pub fn machine_facts(system: Option<&SystemInfo>) -> MachineFacts {
    let Some(s) = system else { return MachineFacts::default() };
    MachineFacts {
        laptop: match s.chassis {
            ChassisKind::Laptop => Some(true),
            ChassisKind::Desktop => Some(false),
            ChassisKind::Unknown => None,
        },
        win11: (s.os_build > 0).then_some(s.os_build >= 22_000),
        ..MachineFacts::default()
    }
}

impl InventoryView {
    pub fn activate_startup(&mut self, ctx: &egui::Context, backend: &Backend) {
        if self.startup.is_none() {
            let src = backend.inventory.clone();
            self.startup = Some(Pending::spawn(ctx, "startup", move || src.startup_items()));
        }
        if self.tasks.is_none() {
            let src = backend.inventory.clone();
            self.tasks = Some(Pending::spawn(ctx, "tasks", move || src.scheduled_tasks()));
        }
    }

    pub fn activate_services(&mut self, ctx: &egui::Context, backend: &Backend) {
        if self.services.is_none() {
            let src = backend.inventory.clone();
            self.services = Some(Pending::spawn(ctx, "services", move || src.services()));
        }
    }

    /// Forgets the lists so they are read again (after changes were applied).
    pub fn invalidate(&mut self) {
        self.startup = None;
        self.tasks = None;
        self.services = None;
    }

    pub fn poll(&mut self) {
        if let Some(p) = &mut self.startup {
            p.poll();
        }
        if let Some(p) = &mut self.tasks {
            p.poll();
        }
        if let Some(p) = &mut self.services {
            p.poll();
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, lang: Lang) {
        let t = lang.inv();
        ui.horizontal(|ui| {
            ui.label(t.profile).on_hover_text(t.profile_tip);
            for p in Profile::ALL {
                ui.selectable_value(&mut self.profile, p, profile_label(lang, p)).on_hover_text(t.profile_tip);
            }
            ui.separator();
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text(t.search_hint).desired_width(180.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.weak(t.read_only_note));
        });
    }

    fn matches_search(&self, fields: &[&str]) -> bool {
        let q = self.search.trim().to_lowercase();
        q.is_empty() || fields.iter().any(|f| f.to_lowercase().contains(&q))
    }

    // ---- Startup section ----------------------------------------------------

    pub fn startup_ui(
        &mut self,
        ui: &mut Ui,
        lang: Lang,
        backend: &Backend,
        system: Option<&SystemInfo>,
        mode: Mode,
        queue: &mut ChangeQueue,
    ) {
        let t = lang.inv();
        ui.heading(lang.strings().nav_startup);
        self.toolbar(ui, lang);
        let counts = (count(&self.startup), count(&self.tasks));
        ui.horizontal(|ui| {
            let label = |name: &str, n: Option<usize>| n.map_or(name.to_owned(), |n| format!("{name} ({n})"));
            if ui.selectable_label(self.tab == StartupTab::Entries, label(t.tab_entries, counts.0)).clicked() {
                self.tab = StartupTab::Entries;
                self.selected = None;
            }
            if ui.selectable_label(self.tab == StartupTab::Tasks, label(t.tab_tasks, counts.1)).clicked() {
                self.tab = StartupTab::Tasks;
                self.selected = None;
            }
            if self.tab == StartupTab::Tasks {
                ui.separator();
                ui.checkbox(&mut self.third_party_only, t.only_third_party).on_hover_text(t.only_third_party_tip);
                ui.checkbox(&mut self.startup_tasks_only, t.only_at_startup);
            }
        });
        ui.separator();
        let facts = machine_facts(system);
        match self.tab {
            StartupTab::Entries => self.entries_tab(ui, lang, &facts, mode, queue),
            StartupTab::Tasks => self.tasks_tab(ui, lang, &facts, mode, queue),
        }
        if retry_clicked(ui, lang, &self.startup) || retry_clicked(ui, lang, &self.tasks) {
            self.startup = None;
            self.tasks = None;
            self.activate_startup(ui.ctx(), backend);
        }
    }

    fn entries_tab(&mut self, ui: &mut Ui, lang: Lang, facts: &MachineFacts, mode: Mode, queue: &mut ChangeQueue) {
        let t = lang.inv();
        let Some(list) = ready(ui, lang, &self.startup) else { return };
        let rows: Vec<usize> = (0..list.items.len())
            .filter(|&i| {
                let it = &list.items[i];
                self.matches_search(&[&it.name, &it.command])
            })
            .collect();
        admin_note(ui, lang, list.inaccessible);
        let cols = [
            (t.col_name, 220.0),
            (t.col_state, 90.0),
            (t.col_location, 170.0),
            (t.col_kb, 190.0),
            (t.col_risk, 60.0),
            (t.col_advice, 130.0),
        ];
        let selected = match self.selected {
            Some(Selected::Entry(i)) => Some(i),
            _ => None,
        };
        let detail_h = if selected.is_some() { ui.available_height() * 0.45 } else { 60.0 };
        let clicked = table(ui, "inv_startup", &cols, &rows, selected, ui.available_height() - detail_h, |ui, i| {
            let it = &list.items[i];
            let v = Verdict::of(startup_entry(it), self.profile, facts);
            cell_rich(ui, cols[0].1, RichText::new(&it.name).strong(), false);
            let state = startup_state_label(lang, it.state);
            if it.state == StartupState::Disabled {
                cell_rich(ui, cols[1].1, RichText::new(state).weak(), false);
            } else {
                cell(ui, cols[1].1, state, false);
            }
            cell(ui, cols[2].1, location_label(lang, it.location), false);
            verdict_cells(ui, lang, &v, &cols[3..]);
        });
        if let Some(i) = clicked {
            self.selected = Some(Selected::Entry(i));
        }
        ui.separator();
        egui::ScrollArea::vertical().id_salt("inv_startup_detail").show(ui, |ui| match self.selected {
            Some(Selected::Entry(i)) if i < list.items.len() => {
                let it = &list.items[i];
                ui.heading(&it.name);
                kv(ui, t.d_command, &it.command);
                kv(ui, t.d_location, location_label(lang, it.location));
                if it.location.display_only() {
                    ui.colored_label(ui.visuals().warn_fg_color, t.display_only);
                } else {
                    let enable = it.state == StartupState::Disabled;
                    let c = lang.chg();
                    let action =
                        Action::SetStartupEnabled { location: it.location, name: it.name.clone(), enabled: enable };
                    let label = if enable { c.enable_startup } else { c.disable_startup };
                    queue_controls(ui, lang, mode, queue, &[(label.to_owned(), action)], startup_entry(it));
                }
                kb_detail(ui, lang, startup_entry(it), self.profile, facts);
            }
            _ => {
                ui.weak(t.select_hint);
                startup_tasks_summary(ui, lang, &self.tasks);
            }
        });
    }

    fn tasks_tab(&mut self, ui: &mut Ui, lang: Lang, facts: &MachineFacts, mode: Mode, queue: &mut ChangeQueue) {
        let t = lang.inv();
        let Some(list) = ready(ui, lang, &self.tasks) else { return };
        let rows: Vec<usize> = (0..list.items.len())
            .filter(|&i| {
                let task = &list.items[i];
                (!self.third_party_only || !task.is_microsoft())
                    && (!self.startup_tasks_only || task.runs_at_startup())
                    && self.matches_search(&[&task.path, &task.author, task.actions.first().map_or("", |a| a)])
            })
            .collect();
        admin_note(ui, lang, list.inaccessible);
        let cols = [
            (t.col_name, 300.0),
            (t.col_state, 95.0),
            (t.col_triggers, 150.0),
            (t.col_kb, 150.0),
            (t.col_risk, 60.0),
            (t.col_advice, 120.0),
        ];
        let selected = match self.selected {
            Some(Selected::Task(i)) => Some(i),
            _ => None,
        };
        let detail_h = if selected.is_some() { ui.available_height() * 0.45 } else { 40.0 };
        let clicked = table(ui, "inv_tasks", &cols, &rows, selected, ui.available_height() - detail_h, |ui, i| {
            let task = &list.items[i];
            let v = Verdict::of(task_entry(task), self.profile, facts);
            ui.allocate_ui_with_layout(vec2(cols[0].1, ROW_H), Layout::left_to_right(Align::Center), |ui| {
                ui.set_width(cols[0].1);
                if task.hidden {
                    ui.label(RichText::new(t.hidden_badge).small().italics()).on_hover_text(t.hidden_tip);
                }
                ui.add(egui::Label::new(RichText::new(task.name()).strong()).truncate()).on_hover_text(&task.path);
            });
            let state = task_state_label(lang, task.state);
            if task.state == TaskState::Disabled {
                cell_rich(ui, cols[1].1, RichText::new(state).weak(), false);
            } else {
                cell(ui, cols[1].1, state, false);
            }
            cell(ui, cols[2].1, &triggers_text(lang, task), false);
            verdict_cells(ui, lang, &v, &cols[3..]);
        });
        if let Some(i) = clicked {
            self.selected = Some(Selected::Task(i));
        }
        ui.separator();
        egui::ScrollArea::vertical().id_salt("inv_task_detail").show(ui, |ui| match self.selected {
            Some(Selected::Task(i)) if i < list.items.len() => {
                let task = &list.items[i];
                ui.heading(task.name());
                kv(ui, t.d_location, &task.path);
                if !task.author.is_empty() {
                    kv(ui, t.d_author, &task.author);
                }
                kv(ui, t.d_actions, &if task.actions.is_empty() { t.none.to_owned() } else { task.actions.join("\n") });
                kv(ui, t.col_triggers, &triggers_text(lang, task));
                kv(ui, t.d_user, &task.user);
                kv(ui, t.d_elevated, if task.elevated { t.yes } else { t.no });
                let when = |s: Option<i64>| s.map_or(t.never.to_owned(), format_datetime);
                kv(ui, t.col_last_run, &when(task.last_run));
                kv(ui, t.d_next_run, &when(task.next_run));
                let c = lang.chg();
                let action = Action::SetTaskEnabled { path: task.path.clone(), enabled: !task.enabled };
                let label = if task.enabled { c.disable_task } else { c.enable_task };
                queue_controls(ui, lang, mode, queue, &[(label.to_owned(), action)], task_entry(task));
                kb_detail(ui, lang, task_entry(task), self.profile, facts);
            }
            _ => {
                ui.weak(t.select_hint);
            }
        });
    }

    // ---- Services section ---------------------------------------------------

    pub fn services_ui(
        &mut self,
        ui: &mut Ui,
        lang: Lang,
        backend: &Backend,
        system: Option<&SystemInfo>,
        mode: Mode,
        queue: &mut ChangeQueue,
    ) {
        let t = lang.inv();
        ui.heading(lang.strings().nav_services);
        self.toolbar(ui, lang);
        ui.horizontal(|ui| {
            ui.label(t.svc_filter);
            for (f, label) in [
                (SvcFilter::All, t.svc_all),
                (SvcFilter::Running, t.svc_running),
                (SvcFilter::Automatic, t.svc_automatic),
                (SvcFilter::ThirdParty, t.svc_third_party),
                (SvcFilter::Known, t.svc_known),
            ] {
                ui.selectable_value(&mut self.svc_filter, f, label);
            }
        });
        ui.separator();
        let facts = machine_facts(system);
        self.services_table(ui, lang, &facts, mode, queue);
        if retry_clicked(ui, lang, &self.services) {
            self.services = None;
            self.activate_services(ui.ctx(), backend);
        }
    }

    fn services_table(&mut self, ui: &mut Ui, lang: Lang, facts: &MachineFacts, mode: Mode, queue: &mut ChangeQueue) {
        let t = lang.inv();
        let Some(list) = ready(ui, lang, &self.services) else { return };
        let rows: Vec<usize> = (0..list.items.len())
            .filter(|&i| {
                let s = &list.items[i];
                let keep = match self.svc_filter {
                    SvcFilter::All => true,
                    SvcFilter::Running => s.state == ServiceState::Running,
                    SvcFilter::Automatic => matches!(s.start, Some(StartKind::Auto | StartKind::AutoDelayed)),
                    SvcFilter::ThirdParty => !s.in_windows_folder() && !s.config_denied,
                    SvcFilter::Known => service_entry(s).is_some(),
                };
                keep && self.matches_search(&[&s.name, &s.display_name, &s.description])
            })
            .collect();
        admin_note(ui, lang, list.inaccessible);
        let cols = [
            (t.col_name, 280.0),
            (t.col_state, 95.0),
            (t.col_start, 160.0),
            (t.col_kb, 150.0),
            (t.col_risk, 60.0),
            (t.col_advice, 120.0),
        ];
        let selected = match self.selected {
            Some(Selected::Service(i)) => Some(i),
            _ => None,
        };
        let detail_h = if selected.is_some() { ui.available_height() * 0.45 } else { 40.0 };
        let clicked = table(ui, "inv_services", &cols, &rows, selected, ui.available_height() - detail_h, |ui, i| {
            let s = &list.items[i];
            let v = Verdict::of(service_entry(s), self.profile, facts);
            ui.allocate_ui_with_layout(vec2(cols[0].1, ROW_H), Layout::left_to_right(Align::Center), |ui| {
                ui.set_width(cols[0].1);
                ui.add(egui::Label::new(RichText::new(&s.display_name).strong()).truncate()).on_hover_text(&s.name);
            });
            let state = service_state_label(lang, s.state);
            if s.state == ServiceState::Running {
                cell(ui, cols[1].1, state, false);
            } else {
                cell_rich(ui, cols[1].1, RichText::new(state).weak(), false);
            }
            match s.start {
                Some(k) => cell(ui, cols[2].1, start_label(lang, k), false),
                None => cell_rich(ui, cols[2].1, RichText::new(lang.strings().requires_admin).weak(), false),
            }
            verdict_cells(ui, lang, &v, &cols[3..]);
        });
        if let Some(i) = clicked {
            self.selected = Some(Selected::Service(i));
        }
        ui.separator();
        egui::ScrollArea::vertical().id_salt("inv_service_detail").show(ui, |ui| match self.selected {
            Some(Selected::Service(i)) if i < list.items.len() => {
                let s = &list.items[i];
                ui.heading(&s.display_name);
                kv(ui, t.col_name, &s.name);
                if !s.description.is_empty() {
                    kv(ui, t.d_description, &s.description);
                }
                if s.config_denied {
                    ui.colored_label(ui.visuals().warn_fg_color, t.config_denied);
                } else {
                    kv(ui, t.d_binary, &s.binary_path);
                    kv(ui, t.d_account, &s.account);
                }
                if s.per_user {
                    ui.weak(t.per_user_note);
                }
                let list_or_none = |v: &[String]| if v.is_empty() { t.none.to_owned() } else { v.join(", ") };
                kv(ui, t.d_dependencies, &list_or_none(&s.dependencies));
                kv(ui, t.d_dependents, &list_or_none(&s.dependents));
                if let Some(d) = pcu_knowledge::service(s.template_name()).and_then(|e| e.default_start) {
                    let k = if facts.win11 == Some(true) { d.win11 } else { d.win10 };
                    kv(ui, t.d_default_start, start_label(lang, k));
                }
                match s.start.map(ServiceStart::from_kind) {
                    Some(Some(current)) => {
                        let options: Vec<(String, Action)> = ServiceStart::ALL
                            .iter()
                            .filter(|&&to| to != current)
                            .map(|&to| {
                                let a = Action::SetServiceStart { service: s.name.clone(), to };
                                (start_label(lang, to.kind()).to_owned(), a)
                            })
                            .collect();
                        queue_controls(ui, lang, mode, queue, &options, service_entry(s));
                    }
                    Some(None) => {
                        ui.weak(lang.chg().queue_driver);
                    }
                    None => {}
                }
                kb_detail(ui, lang, service_entry(s), self.profile, facts);
            }
            _ => {
                ui.weak(t.select_hint);
            }
        });
    }
}

// ---- helpers ------------------------------------------------------------------

/// "Prepare a change" buttons of a detail panel. In read-only mode only a hint.
fn queue_controls(
    ui: &mut Ui,
    lang: Lang,
    mode: Mode,
    queue: &mut ChangeQueue,
    options: &[(String, Action)],
    entry: Option<&'static Entry>,
) {
    let c = lang.chg();
    ui.add_space(4.0);
    if mode == Mode::ReadOnly {
        ui.weak(c.queue_read_only);
        return;
    }
    ui.horizontal_wrapped(|ui| {
        let is_service = options.iter().any(|(_, a)| matches!(a, Action::SetServiceStart { .. }));
        ui.strong(if is_service { c.set_start } else { c.queue_title });
        for (label, action) in options {
            if queue.contains(action) {
                ui.add_enabled(false, egui::Button::new(format!("✓ {label}"))).on_disabled_hover_text(c.queued);
            } else if ui.button(label).clicked() {
                queue.add(action.clone(), entry.map(|e| e.risk));
            }
        }
    });
}

fn count<T>(load: &Load<T>) -> Option<usize> {
    match load {
        Some(Pending::Ready(Ok(l))) => Some(l.items.len()),
        _ => None,
    }
}

/// The listing if ready; otherwise draws the loading or error state.
fn ready<'a, T>(ui: &mut Ui, lang: Lang, load: &'a Load<T>) -> Option<&'a Listing<T>> {
    let t = lang.inv();
    match load {
        Some(Pending::Ready(Ok(l))) => Some(l),
        Some(Pending::Ready(Err(e))) => {
            let detail = match e {
                SysError::AccessDenied => lang.strings().requires_admin.to_owned(),
                other => other.to_string(),
            };
            ui.colored_label(ui.visuals().error_fg_color, format!("{}: {detail}", t.error));
            None
        }
        Some(Pending::Lost) => {
            ui.colored_label(ui.visuals().error_fg_color, t.error);
            None
        }
        _ => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(t.loading);
            });
            None
        }
    }
}

fn retry_clicked<T>(ui: &mut Ui, lang: Lang, load: &Load<T>) -> bool {
    matches!(load, Some(Pending::Ready(Err(_)) | Pending::Lost)) && ui.button(lang.strings().retry).clicked()
}

fn admin_note(ui: &mut Ui, lang: Lang, inaccessible: u32) {
    if inaccessible > 0 {
        ui.weak(format!("{} ({inaccessible})", lang.strings().requires_admin));
    }
}

/// A virtualised table of `rows` (indices into the caller's list). Returns the clicked index.
fn table(
    ui: &mut Ui,
    id: &str,
    cols: &[(&str, f32)],
    rows: &[usize],
    selected: Option<usize>,
    max_height: f32,
    mut draw: impl FnMut(&mut Ui, usize),
) -> Option<usize> {
    let mut clicked = None;
    ui.horizontal(|ui| {
        for (name, w) in cols {
            header(ui, name, *w, false);
        }
    });
    let select_fill = ui.visuals().selection.bg_fill.gamma_multiply(0.5);
    egui::ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink([false, true])
        .max_height(max_height.max(ROW_H * 3.0))
        .show_rows(ui, ROW_H, rows.len(), |ui, range| {
            for &i in &rows[range] {
                let rect = egui::Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), ROW_H));
                if selected == Some(i) {
                    ui.painter().rect_filled(rect, 2.0, select_fill);
                }
                ui.horizontal(|ui| {
                    ui.set_height(ROW_H);
                    draw(ui, i);
                });
                if ui.interact(rect, ui.scope_id().with((id, i)), Sense::click()).clicked() {
                    clicked = Some(i);
                }
            }
        });
    clicked
}

fn risk_color(risk: Risk) -> Color32 {
    match risk {
        Risk::Low => Color32::from_rgb(0x2e, 0x7d, 0x32),
        Risk::Medium => Color32::from_rgb(0xef, 0x6c, 0x00),
        Risk::High => Color32::from_rgb(0xc6, 0x28, 0x28),
    }
}

fn advice_text(lang: Lang, advice: Advice) -> RichText {
    let text = RichText::new(advice_label(lang, advice));
    match advice {
        Advice::Keep => text.weak(),
        Advice::Review => text.color(Color32::from_rgb(0x15, 0x65, 0xc0)),
        _ => text.color(Color32::from_rgb(0xef, 0x6c, 0x00)).strong(),
    }
}

/// Entry title, risk and advice columns (or "Unknown").
fn verdict_cells(ui: &mut Ui, lang: Lang, v: &Verdict, cols: &[(&str, f32)]) {
    match (v.entry, v.advice) {
        (Some(e), Some(a)) => {
            cell(ui, cols[0].1, lang.kb(&e.title), false);
            cell_rich(ui, cols[1].1, RichText::new(risk_label(lang, e.risk)).color(risk_color(e.risk)), false);
            cell_rich(ui, cols[2].1, advice_text(lang, a), false);
        }
        _ => {
            cell_rich(ui, cols[0].1, RichText::new(lang.inv().unknown).italics().weak(), false);
            cell(ui, cols[1].1, "", false);
            cell(ui, cols[2].1, "", false);
        }
    }
}

fn kv(ui: &mut Ui, key: &str, value: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.strong(format!("{key}:"));
        ui.add(egui::Label::new(value).selectable(true));
    });
}

/// Knowledge-base block of the detail panel.
fn kb_detail(ui: &mut Ui, lang: Lang, entry: Option<&'static Entry>, profile: Profile, facts: &MachineFacts) {
    let t = lang.inv();
    ui.add_space(6.0);
    let Some(e) = entry else {
        ui.label(RichText::new(t.unknown).strong().italics());
        ui.label(t.unknown_detail);
        return;
    };
    ui.horizontal(|ui| {
        ui.strong(lang.kb(&e.title));
        ui.label(RichText::new(risk_label(lang, e.risk)).color(risk_color(e.risk)));
    });
    kv(ui, t.d_what, lang.kb(&e.what));
    kv(ui, t.d_impact, lang.kb(&e.impact));
    if let Some(n) = &e.note {
        kv(ui, t.d_note, lang.kb(n));
    }
    ui.horizontal_wrapped(|ui| {
        ui.strong(format!("{}:", t.d_by_profile));
        for p in Profile::ALL {
            let a = e.advice(p, facts);
            let label = format!("{} → ", profile_label(lang, p));
            if p == profile {
                ui.label(RichText::new(label).strong());
            } else {
                ui.label(label);
            }
            ui.label(advice_text(lang, a));
            ui.add_space(8.0);
        }
    });
    let wanted = e.recommend.get(profile);
    if wanted != Advice::Keep && e.advice(profile, facts) == Advice::Keep {
        let unmet: Vec<&str> =
            e.conditions.iter().filter(|c| !facts.satisfies(**c)).map(|c| condition_label(lang, *c)).collect();
        ui.weak(format!("{} {} ({}).", t.conditions_unmet, unmet.join(", "), advice_label(lang, wanted)));
    }
    kv(ui, t.d_revert, lang.kb(&e.revert));
    kv(ui, t.d_sources, &e.sources.join("\n"));
    kv(ui, t.d_reviewed, e.reviewed);
}

fn triggers_text(lang: Lang, task: &ScheduledTask) -> String {
    let mut kinds: Vec<&str> = task.triggers.iter().map(|k| trigger_label(lang, *k)).collect();
    kinds.dedup();
    if kinds.is_empty() { lang.inv().none.to_owned() } else { kinds.join(", ") }
}

/// Enabled tasks that start at boot or sign-in, listed under the startup entries.
fn startup_tasks_summary(ui: &mut Ui, lang: Lang, tasks: &Load<ScheduledTask>) {
    let Some(Pending::Ready(Ok(list))) = tasks else { return };
    let names: Vec<&str> =
        list.items.iter().filter(|t| t.enabled && t.runs_at_startup()).map(ScheduledTask::name).collect();
    if names.is_empty() {
        return;
    }
    ui.add_space(6.0);
    ui.label(lang.inv().startup_tasks_note);
    ui.weak(names.join(" · "));
}

#[cfg(test)]
mod tests {
    use pcu_core::inventory::InventorySource;
    use pcu_sys_fake::{FakeSystem, Scenario};

    use super::*;

    /// The demo data mixes known and unknown items, so both paths of the view are exercised.
    #[test]
    fn demo_inventory_has_known_and_unknown_items() {
        let fake = FakeSystem::new(Scenario::gaming_desktop());
        let startup = fake.startup_items().unwrap().items;
        let tasks = fake.scheduled_tasks().unwrap().items;
        let services = fake.services().unwrap().items;
        for (known, total) in [
            (startup.iter().filter(|i| startup_entry(i).is_some()).count(), startup.len()),
            (tasks.iter().filter(|t| task_entry(t).is_some()).count(), tasks.len()),
            (services.iter().filter(|s| service_entry(s).is_some()).count(), services.len()),
        ] {
            assert!(known > 0 && known < total, "{known} of {total} known");
        }
        // The per-user instance resolves to its template's entry.
        let cdp = services.iter().find(|s| s.per_user).expect("per-user service");
        assert_eq!(service_entry(cdp).map(|e| e.id), Some("svc-cdpusersvc"));
    }

    #[test]
    fn unknown_facts_keep_conditional_advice_conservative() {
        let spooler = pcu_knowledge::service("Spooler").expect("spooler entry");
        let facts = machine_facts(None);
        assert_eq!(spooler.entry.advice(Profile::Gaming, &facts), Advice::Keep);
    }
}
