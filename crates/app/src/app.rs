//! Main window: top bar with the mode badge, side navigation, one view per section.

use eframe::egui::{self, Color32, RichText, ThemePreference};
use pcu_core::{Backend, ChassisKind, Mode, SysError, SystemInfo};

use crate::changes_view::{ChangesView, Executor};
use crate::disk_view::DiskView;
use crate::i18n::{self, Lang, Strings};
use crate::inventory_view::InventoryView;
use crate::perf_view::PerfView;
use crate::worker::Pending;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Summary,
    Performance,
    Disks,
    Startup,
    Services,
    Optimize,
    History,
    Settings,
}

impl Section {
    pub const ALL: [Section; 8] = [
        Section::Summary,
        Section::Performance,
        Section::Disks,
        Section::Startup,
        Section::Services,
        Section::Optimize,
        Section::History,
        Section::Settings,
    ];

    fn label(self, s: &Strings) -> &'static str {
        match self {
            Section::Summary => s.nav_summary,
            Section::Performance => s.nav_performance,
            Section::Disks => s.nav_disks,
            Section::Startup => s.nav_startup,
            Section::Services => s.nav_services,
            Section::Optimize => s.nav_optimize,
            Section::History => s.nav_history,
            Section::Settings => s.nav_settings,
        }
    }

    /// PLAN phase in which a placeholder section gets real content.
    fn planned_phase(self) -> Option<u8> {
        match self {
            Section::Summary
            | Section::Settings
            | Section::Performance
            | Section::Disks
            | Section::Startup
            | Section::Services
            | Section::History => None,
            Section::Optimize => Some(7),
        }
    }
}

pub struct PcUpgradeApp {
    backend: Backend,
    lang: Lang,
    theme: ThemePreference,
    section: Section,
    mode: Mode,
    /// Whether "Apply" can be offered: the demo (in memory) or a build with `apply`.
    can_apply: bool,
    exec: Executor,
    system: Pending<Result<SystemInfo, SysError>>,
    perf: PerfView,
    disks: DiskView,
    inventory: InventoryView,
    changes: ChangesView,
}

impl std::fmt::Debug for PcUpgradeApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PcUpgradeApp")
            .field("backend", &self.backend)
            .field("lang", &self.lang)
            .field("section", &self.section)
            .field("mode", &self.mode)
            .finish_non_exhaustive()
    }
}

impl PcUpgradeApp {
    pub fn new(ctx: &egui::Context, backend: Backend, exec: Executor, lang: Lang) -> Self {
        use_monospace_as_symbol_fallback(ctx);
        let system = load_system(ctx, &backend);
        Self {
            backend,
            lang,
            theme: ThemePreference::System,
            section: Section::Summary,
            mode: Mode::ReadOnly,
            can_apply: exec.applier.is_some(),
            exec,
            system,
            perf: PerfView::default(),
            disks: DiskView::default(),
            inventory: InventoryView::default(),
            changes: ChangesView::default(),
        }
    }

    fn is_demo(&self) -> bool {
        self.backend.name == "demo"
    }

    fn top_bar(&self, ui: &mut egui::Ui) {
        let s = self.lang.strings();
        ui.horizontal(|ui| {
            ui.heading("PC_Upgrade");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (text, color) = match self.mode {
                    Mode::ReadOnly => (s.mode_read_only, Color32::from_rgb(0x2e, 0x7d, 0x32)),
                    Mode::DryRun => (s.mode_dry_run, Color32::from_rgb(0x15, 0x65, 0xc0)),
                    Mode::Apply => (s.mode_apply, Color32::from_rgb(0xc6, 0x28, 0x28)),
                };
                let tip = if self.can_apply { s.mode_tooltip_apply } else { s.mode_tooltip_no_apply };
                badge(ui, text, color).on_hover_text(tip);
                if self.changes.elevated() {
                    let c = self.lang.chg();
                    let tip = if self.is_demo() { c.elevated_tip_demo } else { c.elevated_tip };
                    badge(ui, &format!("🛡 {}", c.elevated), Color32::from_rgb(0xb2, 0x6a, 0x00)).on_hover_text(tip);
                }
                if self.is_demo() {
                    badge(ui, s.demo_badge, Color32::from_rgb(0x8e, 0x24, 0xaa)).on_hover_text(s.demo_tooltip);
                }
            });
        });
    }

    fn navigation(&mut self, ui: &mut egui::Ui) {
        let s = self.lang.strings();
        ui.add_space(4.0);
        for section in Section::ALL {
            let selected = self.section == section;
            let pending = self.changes.queue.len();
            let label = if section == Section::History && pending > 0 {
                format!("{} ({pending})", section.label(s))
            } else {
                section.label(s).to_owned()
            };
            let button = egui::Button::selectable(selected, label).min_size(egui::vec2(ui.available_width(), 28.0));
            if ui.add(button).clicked() {
                self.section = section;
            }
        }
    }

    fn content(&mut self, ui: &mut egui::Ui) {
        let s = self.lang.strings();
        match self.section {
            Section::Summary => self.summary(ui),
            Section::Performance => {
                let system = match &self.system {
                    Pending::Ready(Ok(info)) => Some(info),
                    _ => None,
                };
                let demo = self.backend.name == "demo";
                self.perf.ui(ui, self.lang, demo, system);
            }
            Section::Disks => self.disks.ui(ui, self.lang, &self.backend),
            Section::Startup => {
                let system = match &self.system {
                    Pending::Ready(Ok(info)) => Some(info),
                    _ => None,
                };
                self.inventory.startup_ui(ui, self.lang, &self.backend, system, self.mode, &mut self.changes.queue);
            }
            Section::Services => {
                let system = match &self.system {
                    Pending::Ready(Ok(info)) => Some(info),
                    _ => None,
                };
                self.inventory.services_ui(ui, self.lang, &self.backend, system, self.mode, &mut self.changes.queue);
            }
            Section::History => {
                let modes = Mode::available(self.can_apply);
                self.changes.ui(ui, self.lang, &mut self.mode, modes, &self.backend, &self.exec);
            }
            Section::Settings => self.settings(ui),
            other => {
                ui.heading(other.label(s));
                ui.add_space(8.0);
                if let Some(phase) = other.planned_phase() {
                    ui.weak(i18n::coming_in_phase(self.lang, phase));
                }
            }
        }
    }

    fn summary(&mut self, ui: &mut egui::Ui) {
        let s = self.lang.strings();
        ui.heading(s.summary_title);
        ui.add_space(8.0);
        let mut retry = false;
        match &self.system {
            Pending::Loading(_) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(s.loading);
                });
            }
            Pending::Ready(Ok(info)) => system_grid(ui, self.lang, info),
            Pending::Ready(Err(err)) => {
                let detail = match err {
                    SysError::AccessDenied => s.requires_admin.to_owned(),
                    other => other.to_string(),
                };
                ui.colored_label(ui.visuals().error_fg_color, format!("{}: {detail}", s.error_loading));
                retry = ui.button(s.retry).clicked();
            }
            Pending::Lost => {
                ui.colored_label(ui.visuals().error_fg_color, s.error_loading);
                retry = ui.button(s.retry).clicked();
            }
        }
        if retry {
            self.system = load_system(ui.ctx(), &self.backend);
        }
    }

    fn settings(&mut self, ui: &mut egui::Ui) {
        let s = self.lang.strings();
        ui.heading(s.nav_settings);
        ui.add_space(8.0);
        egui::Grid::new("settings").num_columns(2).spacing([24.0, 12.0]).show(ui, |ui| {
            ui.label(s.settings_language);
            ui.horizontal(|ui| {
                for lang in Lang::ALL {
                    ui.selectable_value(&mut self.lang, lang, lang.native_name());
                }
            });
            ui.end_row();

            ui.label(s.settings_theme);
            ui.horizontal(|ui| {
                let before = self.theme;
                ui.selectable_value(&mut self.theme, ThemePreference::System, s.theme_system);
                ui.selectable_value(&mut self.theme, ThemePreference::Light, s.theme_light);
                ui.selectable_value(&mut self.theme, ThemePreference::Dark, s.theme_dark);
                if self.theme != before {
                    ui.ctx().set_theme(self.theme);
                }
            });
            ui.end_row();
        });
        ui.add_space(16.0);
        ui.strong(s.settings_about);
        ui.label(s.about_text);
        ui.weak(format!("v{}", env!("CARGO_PKG_VERSION")));
    }
}

impl eframe::App for PcUpgradeApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.system.poll();
        // The sampler only runs while the Performance view is visible (ARCHITECTURE §4).
        if self.section == Section::Performance {
            self.perf.activate(ui.ctx(), &self.backend);
        } else {
            self.perf.deactivate();
        }
        self.perf.poll();
        if self.section == Section::Disks {
            self.disks.activate(ui.ctx(), &self.backend);
        }
        self.disks.poll();
        match self.section {
            Section::Startup => self.inventory.activate_startup(ui.ctx(), &self.backend),
            Section::Services => self.inventory.activate_services(ui.ctx(), &self.backend),
            _ => {}
        }
        self.changes.poll(&self.exec);
        if std::mem::take(&mut self.changes.system_changed) {
            self.inventory.invalidate();
        }
        self.inventory.poll();

        egui::Panel::top("top_bar").show(ui, |ui| {
            ui.add_space(4.0);
            self.top_bar(ui);
            ui.add_space(4.0);
        });
        egui::Panel::left("navigation").resizable(false).exact_size(170.0).show(ui, |ui| self.navigation(ui));
        egui::CentralPanel::default().show(ui, |ui| {
            // These views manage their own (virtualised) scroll areas.
            if matches!(self.section, Section::Performance | Section::Disks | Section::Startup | Section::Services) {
                self.content(ui);
            } else {
                egui::ScrollArea::vertical().show(ui, |ui| self.content(ui));
            }
        });
    }
}

/// The bundled proportional font (Ubuntu Light) lacks symbols such as ▲ ▼ ⊞;
/// the bundled monospace one (Hack) has them. No extra font is embedded.
fn use_monospace_as_symbol_fallback(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mono = fonts.families.get(&egui::FontFamily::Monospace).and_then(|f| f.first()).cloned();
    if let (Some(mono), Some(prop)) = (mono, fonts.families.get_mut(&egui::FontFamily::Proportional))
        && !prop.contains(&mono)
    {
        prop.push(mono);
    }
    ctx.set_fonts(fonts);
}

fn load_system(ctx: &egui::Context, backend: &Backend) -> Pending<Result<SystemInfo, SysError>> {
    let source = backend.system.clone();
    Pending::spawn(ctx, "sysinfo", move || source.system_info())
}

fn badge(ui: &mut egui::Ui, text: &str, color: Color32) -> egui::Response {
    egui::Frame::new()
        .fill(color)
        .corner_radius(6.0)
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| ui.label(RichText::new(text).color(Color32::WHITE).strong()))
        .response
}

fn system_grid(ui: &mut egui::Ui, lang: Lang, info: &SystemInfo) {
    let s = lang.strings();
    let chassis = match info.chassis {
        ChassisKind::Laptop => s.chassis_laptop,
        ChassisKind::Desktop => s.chassis_desktop,
        ChassisKind::Unknown => s.chassis_unknown,
    };
    let os = [info.os_name.as_str(), info.os_edition.as_str(), info.os_display_version.as_str()]
        .iter()
        .filter(|p| !p.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" ");
    let rows = [
        (s.field_os, os),
        (s.field_build, format!("{}.{}", info.os_build, info.os_revision)),
        (s.field_cpu, info.cpu_name.clone()),
        (s.field_threads, info.logical_cpus.to_string()),
        (s.field_ram, i18n::format_bytes(lang, info.total_ram_bytes)),
        (s.field_chassis, chassis.to_owned()),
    ];
    egui::Grid::new("system_info").num_columns(2).spacing([24.0, 8.0]).striped(true).show(ui, |ui| {
        for (label, value) in rows {
            ui.strong(label);
            ui.label(value);
            ui.end_row();
        }
    });
}
