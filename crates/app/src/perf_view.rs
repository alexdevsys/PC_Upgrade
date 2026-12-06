//! Performance section: live applications/processes, system counters and the
//! diagnosis with report export. The sampler runs only while this view is open.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui::{self, Align, Color32, Layout, RichText, Sense, Stroke, Ui, vec2};
use pcu_core::diagnose::{AntivirusProduct, BrowserExtensions, DiagnosticContext, Finding, Severity, diagnose};
use pcu_core::group::{AppGroup, AppKind, CpuAverager, group_processes};
use pcu_core::perf::{PerfSample, ProcessStat, SystemPoint};
use pcu_core::{Backend, SysError, SystemInfo};

use crate::i18n::{FindingText, Lang, Strings, finding_text, format_bytes, format_percent, format_rate};
use crate::report::{self, ReportInput};
use crate::sampler::{INTERVALS_MS, LiveSampler};
use crate::worker::Pending;

const HISTORY: usize = 120;
const ROW_H: f32 = 20.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Apps,
    Processes,
    System,
    Diagnosis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Col {
    Name,
    Publisher,
    Count,
    Pid,
    Cpu,
    Memory,
    WorkingSet,
    Commit,
    Io,
    Gpu,
    Threads,
    Handles,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sort {
    col: Col,
    desc: bool,
}

struct ColSpec {
    col: Col,
    label: &'static str,
    width: f32,
    right: bool,
    tip: Option<&'static str>,
}

type ExportJob = Pending<Result<Option<PathBuf>, String>>;

pub struct PerfView {
    sampler: Option<LiveSampler>,
    latest: Option<PerfSample>,
    groups: Vec<AppGroup>,
    history: VecDeque<SystemPoint>,
    cpu_avg: CpuAverager,
    findings: Vec<Finding>,
    error: Option<SysError>,
    antivirus: Option<Pending<Result<Vec<AntivirusProduct>, SysError>>>,
    extensions: Option<Pending<Vec<BrowserExtensions>>>,
    tab: Tab,
    gpu: bool,
    interval_ms: u64,
    app_sort: Sort,
    proc_sort: Sort,
    selected: Option<String>,
    filter: String,
    export: Option<ExportJob>,
    export_msg: Option<Result<PathBuf, String>>,
}

impl std::fmt::Debug for PerfView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PerfView")
            .field("running", &self.sampler.is_some())
            .field("tab", &self.tab)
            .finish_non_exhaustive()
    }
}

impl Default for PerfView {
    fn default() -> Self {
        Self {
            sampler: None,
            latest: None,
            groups: Vec::new(),
            history: VecDeque::with_capacity(HISTORY),
            cpu_avg: CpuAverager::new(),
            findings: Vec::new(),
            error: None,
            antivirus: None,
            extensions: None,
            tab: Tab::Apps,
            gpu: false,
            interval_ms: 1000,
            app_sort: Sort { col: Col::Memory, desc: true },
            proc_sort: Sort { col: Col::Cpu, desc: true },
            selected: None,
            filter: String::new(),
            export: None,
            export_msg: None,
        }
    }
}

impl PerfView {
    /// Starts sampling (idempotent). Called every frame while the view is visible.
    pub fn activate(&mut self, ctx: &egui::Context, backend: &Backend) {
        if self.sampler.is_none() {
            // Fresh history: a gap while the view was closed must not look "sustained".
            self.history.clear();
            self.cpu_avg = CpuAverager::new();
            self.error = None;
            self.sampler = Some(LiveSampler::start(ctx, backend.perf.clone(), self.gpu, self.interval_ms));
        }
        if self.antivirus.is_none() {
            let d = backend.diagnostics.clone();
            self.antivirus = Some(Pending::spawn(ctx, "antivirus", move || d.antivirus_products()));
        }
        if self.extensions.is_none() {
            let d = backend.diagnostics.clone();
            self.extensions = Some(Pending::spawn(ctx, "extensions", move || d.browser_extensions()));
        }
    }

    /// Stops sampling (the thread ends at its next wake-up). Data stays visible.
    pub fn deactivate(&mut self) {
        self.sampler = None;
    }

    pub fn poll(&mut self) {
        if let Some(p) = self.antivirus.as_mut() {
            p.poll();
        }
        if let Some(p) = self.extensions.as_mut() {
            p.poll();
        }
        if let Some(p) = self.export.as_mut() {
            p.poll();
            match std::mem::replace(p, Pending::Lost) {
                Pending::Ready(r) => {
                    self.export = None;
                    self.export_msg = match r {
                        Ok(Some(path)) => Some(Ok(path)),
                        Ok(None) => None,
                        Err(e) => Some(Err(e)),
                    };
                }
                Pending::Lost => {
                    self.export = None;
                    self.export_msg = Some(Err(String::new()));
                }
                loading => *p = loading,
            }
        }
        let Some(result) = self.sampler.as_ref().and_then(LiveSampler::latest) else { return };
        match result {
            Ok(sample) => {
                self.error = None;
                if self.history.len() == HISTORY {
                    self.history.pop_front();
                }
                self.history.push_back(sample.point());
                self.groups = group_processes(&sample);
                self.cpu_avg.update(&self.groups);
                let history: Vec<SystemPoint> = self.history.iter().copied().collect();
                let av = self.antivirus_list();
                let ext: &[BrowserExtensions] = match &self.extensions {
                    Some(Pending::Ready(e)) => e,
                    _ => &[],
                };
                self.findings = diagnose(&DiagnosticContext {
                    sample: &sample,
                    groups: &self.groups,
                    history: &history,
                    cpu: &self.cpu_avg,
                    antivirus: av,
                    extensions: ext,
                    known: pcu_knowledge::known_process,
                });
                self.latest = Some(sample);
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn antivirus_list(&self) -> Option<&[AntivirusProduct]> {
        match &self.antivirus {
            Some(Pending::Ready(Ok(list))) => Some(list),
            _ => None,
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, lang: Lang, demo: bool, system: Option<&SystemInfo>) {
        let s = lang.strings();
        ui.heading(s.nav_performance);
        ui.add_space(4.0);
        self.toolbar(ui, s);
        ui.separator();
        if let Some(e) = &self.error {
            let detail = match e {
                SysError::AccessDenied => s.requires_admin.to_owned(),
                other => other.to_string(),
            };
            ui.colored_label(ui.visuals().error_fg_color, format!("{}: {detail}", s.perf_error));
        }
        if self.latest.is_none() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(s.perf_waiting);
            });
            return;
        }
        match self.tab {
            Tab::Apps => self.apps_tab(ui, lang),
            Tab::Processes => self.processes_tab(ui, lang),
            Tab::System => {
                egui::ScrollArea::vertical().show(ui, |ui| self.system_tab(ui, lang));
            }
            Tab::Diagnosis => {
                egui::ScrollArea::vertical().show(ui, |ui| self.diagnosis_tab(ui, lang, demo, system));
            }
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, s: &Strings) {
        ui.horizontal(|ui| {
            for (tab, label) in [
                (Tab::Apps, s.tab_apps),
                (Tab::Processes, s.tab_processes),
                (Tab::System, s.tab_system),
                (Tab::Diagnosis, s.tab_diagnosis),
            ] {
                let label = if tab == Tab::Diagnosis && !self.findings.is_empty() {
                    format!("{label} ({})", self.findings.len())
                } else {
                    label.to_owned()
                };
                ui.selectable_value(&mut self.tab, tab, label);
            }
            ui.separator();
            ui.label(s.perf_interval);
            let before = self.interval_ms;
            egui::ComboBox::from_id_salt("interval").selected_text(interval_label(self.interval_ms)).show_ui(
                ui,
                |ui| {
                    for ms in INTERVALS_MS {
                        ui.selectable_value(&mut self.interval_ms, ms, interval_label(ms));
                    }
                },
            );
            if before != self.interval_ms
                && let Some(sm) = &self.sampler
            {
                sm.set_interval(self.interval_ms);
            }
            if ui.checkbox(&mut self.gpu, s.perf_gpu).on_hover_text(s.perf_gpu_tooltip).changed()
                && let Some(sm) = &self.sampler
            {
                sm.set_gpu(self.gpu);
            }
        });
    }

    fn apps_tab(&mut self, ui: &mut Ui, lang: Lang) {
        let s = lang.strings();
        let gpu = self.latest.as_ref().is_some_and(|x| x.gpu_enabled);
        let mut cols = vec![
            ColSpec { col: Col::Name, label: s.col_name, width: 230.0, right: false, tip: None },
            ColSpec { col: Col::Publisher, label: s.col_publisher, width: 160.0, right: false, tip: None },
            ColSpec { col: Col::Count, label: s.col_processes, width: 70.0, right: true, tip: None },
            ColSpec { col: Col::Cpu, label: s.col_cpu, width: 64.0, right: true, tip: None },
            ColSpec {
                col: Col::Memory,
                label: s.col_memory,
                width: 92.0,
                right: true,
                tip: Some(s.col_memory_tooltip),
            },
            ColSpec { col: Col::Io, label: s.col_io, width: 92.0, right: true, tip: Some(s.col_io_tooltip) },
        ];
        if gpu {
            cols.push(ColSpec { col: Col::Gpu, label: s.col_gpu, width: 60.0, right: true, tip: None });
        }
        let mut order: Vec<&AppGroup> = self.groups.iter().collect();
        let sort = self.app_sort;
        order.sort_by(|a, b| {
            let o = match sort.col {
                Col::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                Col::Publisher => a.publisher.cmp(&b.publisher),
                Col::Count => a.pids.len().cmp(&b.pids.len()),
                Col::Cpu => a.cpu_percent.total_cmp(&b.cpu_percent),
                Col::Io => a.io_bytes_per_sec.total_cmp(&b.io_bytes_per_sec),
                Col::Gpu => a.gpu_percent.unwrap_or(0.0).total_cmp(&b.gpu_percent.unwrap_or(0.0)),
                _ => a.private_working_set.cmp(&b.private_working_set),
            };
            if sort.desc { o.reverse() } else { o }
        });

        let total_h = ui.available_height();
        egui::ScrollArea::horizontal().id_salt("apps_h").show(ui, |ui| {
            ui.vertical(|ui| {
                header(ui, &cols, &mut self.app_sort);
                let mut clicked = None;
                let spacing = ui.spacing().item_spacing.x;
                let row_width = cols.iter().map(|c| c.width + spacing).sum::<f32>();
                egui::ScrollArea::vertical()
                    .id_salt("apps")
                    .max_height(total_h * 0.55)
                    .auto_shrink([false, true])
                    .show_rows(ui, ROW_H, order.len(), |ui, range| {
                        for g in &order[range] {
                            ui.horizontal(|ui| {
                                let selected = self.selected.as_deref() == Some(g.key.as_str());
                                // Whole-row selection: paint the background first, cells on top.
                                let row = egui::Rect::from_min_size(ui.cursor().min, vec2(row_width, ROW_H));
                                let hovered = ui.rect_contains_pointer(row);
                                if selected || hovered {
                                    let fill = if selected {
                                        ui.visuals().selection.bg_fill
                                    } else {
                                        ui.visuals().widgets.hovered.weak_bg_fill
                                    };
                                    ui.painter().rect_filled(row, 2.0, fill);
                                }
                                let name = match g.kind() {
                                    AppKind::App => RichText::new(&g.name),
                                    // Services and Windows parts are secondary: dimmer text, ⊞ for Windows.
                                    AppKind::Service => RichText::new(&g.name).weak(),
                                    AppKind::Windows => RichText::new(format!("⊞ {}", g.name)).weak(),
                                };
                                let kind_tip = match g.kind() {
                                    AppKind::App => g.image_name.clone(),
                                    AppKind::Service => format!("{} · {}", s.kind_service, g.services.join(", ")),
                                    AppKind::Windows => format!("{} · {}", s.kind_windows, g.image_name),
                                };
                                ui.allocate_ui_with_layout(
                                    vec2(cols[0].width, ROW_H),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        ui.set_width(cols[0].width);
                                        ui.add(egui::Label::new(name).truncate().selectable(false));
                                    },
                                );
                                for c in &cols[1..] {
                                    let text = match c.col {
                                        Col::Publisher => g.publisher.clone().unwrap_or_default(),
                                        Col::Count => g.pids.len().to_string(),
                                        Col::Cpu => format_percent(lang, g.cpu_percent),
                                        Col::Memory => format_bytes(lang, g.private_working_set),
                                        Col::Io => format_rate(lang, g.io_bytes_per_sec),
                                        Col::Gpu => g.gpu_percent.map(|v| format_percent(lang, v)).unwrap_or_default(),
                                        _ => String::new(),
                                    };
                                    cell(ui, c, text);
                                }
                                let r = ui
                                    .interact(row, ui.scope_id().with(("app_row", &g.key)), Sense::click())
                                    .on_hover_text(kind_tip);
                                if r.clicked() {
                                    clicked = Some(g.key.clone());
                                }
                            });
                        }
                    });
                if let Some(k) = clicked {
                    self.selected = if self.selected.as_ref() == Some(&k) { None } else { Some(k) };
                }
                ui.separator();
                let group = self.selected.as_ref().and_then(|k| self.groups.iter().find(|g| &g.key == k));
                match (group, &self.latest) {
                    (Some(g), Some(sample)) => {
                        ui.strong(format!("{} {}", s.group_processes_of, g.name));
                        let procs: Vec<&ProcessStat> =
                            sample.processes.iter().filter(|p| g.pids.contains(&p.pid)).collect();
                        process_table(ui, lang, "group_procs", procs, &mut self.proc_sort, sample.gpu_enabled);
                    }
                    _ => {
                        ui.weak(s.select_group_hint);
                    }
                }
            });
        });
    }

    fn processes_tab(&mut self, ui: &mut Ui, lang: Lang) {
        let s = lang.strings();
        ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text(s.filter_hint).desired_width(240.0));
        let Some(sample) = &self.latest else { return };
        let needle = self.filter.to_lowercase();
        let procs: Vec<&ProcessStat> = sample
            .processes
            .iter()
            .filter(|p| p.pid != 0)
            .filter(|p| needle.is_empty() || p.name.to_lowercase().contains(&needle))
            .collect();
        egui::ScrollArea::horizontal().id_salt("procs_h").show(ui, |ui| {
            ui.vertical(|ui| process_table(ui, lang, "all_procs", procs, &mut self.proc_sort, sample.gpu_enabled));
        });
    }

    fn system_tab(&self, ui: &mut Ui, lang: Lang) {
        let s = lang.strings();
        let Some(x) = &self.latest else { return };
        let m = &x.memory;
        let opt_bytes = |v: Option<u64>| v.map_or_else(|| s.not_available.to_owned(), |b| format_bytes(lang, b));

        ui.strong(s.sys_cpu);
        ui.label(format_percent(lang, x.cpu_percent));
        sparkline(ui, self.history.iter().map(|p| p.cpu_percent), 100.0, Color32::from_rgb(0x1e, 0x88, 0xe5));
        ui.add_space(8.0);

        ui.strong(s.sys_memory);
        sparkline(ui, self.history.iter().map(|p| p.memory_load), 100.0, Color32::from_rgb(0x8e, 0x24, 0xaa));
        egui::Grid::new("mem").num_columns(2).spacing([24.0, 4.0]).striped(true).show(ui, |ui| {
            let rows = [
                (
                    s.sys_in_use,
                    format!(
                        "{} / {} ({})",
                        format_bytes(lang, m.used()),
                        format_bytes(lang, m.total),
                        format_percent(lang, m.load_percent())
                    ),
                ),
                (s.sys_available, format_bytes(lang, m.available)),
                (
                    s.sys_commit,
                    format!("{} / {}", format_bytes(lang, m.commit_total), format_bytes(lang, m.commit_limit)),
                ),
                (s.sys_standby, opt_bytes(m.standby)),
                (s.sys_modified, opt_bytes(m.modified)),
                (s.sys_free, opt_bytes(m.free)),
            ];
            for (k, v) in rows {
                ui.label(k);
                ui.label(v);
                ui.end_row();
            }
            ui.label(s.sys_hard_faults).on_hover_text(s.sys_hard_faults_tooltip);
            ui.label(x.hard_faults_per_sec.map_or_else(|| s.not_available.to_owned(), |v| format!("{v:.0}/s")));
            ui.end_row();
        });
        ui.add_space(8.0);

        ui.strong(s.sys_disks);
        if x.disks.is_empty() {
            ui.weak(s.not_available);
        } else {
            egui::Grid::new("disks").num_columns(4).spacing([24.0, 4.0]).striped(true).show(ui, |ui| {
                for h in [s.sys_disk, s.sys_disk_active, s.sys_disk_queue, s.sys_disk_throughput] {
                    ui.strong(h);
                }
                ui.end_row();
                for d in &x.disks {
                    ui.label(&d.name);
                    let color =
                        if d.active_percent >= 90.0 { ui.visuals().error_fg_color } else { ui.visuals().text_color() };
                    ui.colored_label(color, format_percent(lang, d.active_percent));
                    ui.label(format!("{:.2}", d.queue_length).replace('.', &lang.decimal_separator().to_string()));
                    ui.label(format_rate(lang, d.bytes_per_sec));
                    ui.end_row();
                }
            });
        }
        ui.add_space(8.0);

        ui.strong(s.sys_network);
        match (x.net_rx_per_sec, x.net_tx_per_sec) {
            (Some(rx), Some(tx)) => {
                ui.label(format!(
                    "{} {} · {} {}",
                    s.sys_net_rx,
                    format_rate(lang, rx),
                    s.sys_net_tx,
                    format_rate(lang, tx)
                ));
            }
            _ => {
                ui.weak(s.not_available);
            }
        }
        ui.weak(s.sys_net_note);

        if x.gpu_enabled {
            ui.add_space(8.0);
            ui.strong(s.col_gpu);
            let top =
                x.processes.iter().filter_map(|p| p.gpu_percent.map(|g| (g, p))).max_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((g, p)) = top {
                ui.label(format!("{}: {} ({})", s.sys_gpu_top, p.name, format_percent(lang, g)));
            }
        }
    }

    fn diagnosis_tab(&mut self, ui: &mut Ui, lang: Lang, demo: bool, system: Option<&SystemInfo>) {
        let s = lang.strings();
        if self.history.len() < pcu_core::diagnose::thresholds::MIN_HISTORY {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(s.diag_collecting);
            });
            ui.add_space(4.0);
        }
        if self.findings.is_empty() {
            ui.label(s.diag_none);
        }
        for f in &self.findings {
            finding_card(ui, s, f.severity(), &finding_text(lang, f));
        }

        ui.add_space(8.0);
        ui.strong(s.diag_antivirus);
        match &self.antivirus {
            Some(Pending::Ready(Ok(list))) => {
                if list.is_empty() {
                    ui.weak(s.report_none);
                }
                for p in list {
                    let mut state = if p.enabled { s.av_enabled } else { s.av_disabled }.to_owned();
                    if p.enabled && !p.up_to_date {
                        state = format!("{state}, {}", s.av_outdated);
                    }
                    ui.label(format!("• {} — {state}", p.name));
                }
            }
            Some(Pending::Ready(Err(_)) | Pending::Lost) => {
                ui.weak(s.diag_antivirus_unavailable);
            }
            _ => {
                ui.weak(s.diag_antivirus_loading);
            }
        }

        ui.add_space(12.0);
        ui.separator();
        ui.strong(s.export_title);
        ui.weak(s.export_privacy);
        let busy = self.export.is_some();
        let mut wanted = None;
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!busy, |ui| {
                if ui.button(s.export_markdown).clicked() {
                    wanted = Some("md");
                }
                if ui.button(s.export_json).clicked() {
                    wanted = Some("json");
                }
            });
            if busy {
                ui.spinner();
            }
        });
        if let Some(ext) = wanted {
            self.start_export(ui.ctx(), lang, demo, system, ext);
        }
        match &self.export_msg {
            Some(Ok(path)) => {
                ui.label(format!("{} {}", s.export_saved, path.display()));
            }
            Some(Err(e)) => {
                let msg = if e.is_empty() { s.export_failed.to_owned() } else { format!("{}: {e}", s.export_failed) };
                ui.colored_label(ui.visuals().error_fg_color, msg);
            }
            None => {}
        }
    }

    fn start_export(
        &mut self,
        ctx: &egui::Context,
        lang: Lang,
        demo: bool,
        system: Option<&SystemInfo>,
        ext: &'static str,
    ) {
        let s = lang.strings();
        let Some(sample) = &self.latest else {
            self.export_msg = Some(Err(s.export_no_data.to_owned()));
            return;
        };
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let input = ReportInput {
            lang,
            demo,
            system,
            sample,
            groups: &self.groups,
            findings: &self.findings,
            antivirus: self.antivirus_list(),
            now_unix: now,
        };
        let (content, filter) = if ext == "md" {
            (report::markdown(&input), s.export_filter_md)
        } else {
            (report::json(&input), s.export_filter_json)
        };
        let name = report::default_file_name(now, ext);
        let title = s.export_dialog_title;
        self.export_msg = None;
        // The dialog blocks, so it runs on a worker; the file is the user's own choice.
        self.export = Some(Pending::spawn(ctx, "export", move || {
            let Some(path) = pcu_sys_windows::save_file_dialog(title, &name, filter, ext) else { return Ok(None) };
            std::fs::write(&path, content).map(|()| Some(path)).map_err(|e| e.to_string())
        }));
    }
}

fn interval_label(ms: u64) -> String {
    if ms.is_multiple_of(1000) { format!("{} s", ms / 1000) } else { format!("{:.1} s", ms as f64 / 1000.0) }
}

fn header(ui: &mut Ui, cols: &[ColSpec], sort: &mut Sort) {
    ui.horizontal(|ui| {
        for c in cols {
            let arrow = if sort.col == c.col { if sort.desc { " ▼" } else { " ▲" } } else { "" };
            let layout =
                if c.right { Layout::right_to_left(Align::Center) } else { Layout::left_to_right(Align::Center) };
            let r = ui
                .allocate_ui_with_layout(vec2(c.width, ROW_H), layout, |ui| {
                    ui.set_width(c.width);
                    ui.add(
                        egui::Label::new(RichText::new(format!("{}{arrow}", c.label)).strong())
                            .sense(Sense::click())
                            .truncate(),
                    )
                })
                .inner;
            let r = match c.tip {
                Some(t) => r.on_hover_text(t),
                None => r,
            };
            if r.clicked() {
                if sort.col == c.col {
                    sort.desc = !sort.desc;
                } else {
                    *sort = Sort { col: c.col, desc: !matches!(c.col, Col::Name | Col::Publisher | Col::Pid) };
                }
            }
        }
    });
}

fn cell(ui: &mut Ui, c: &ColSpec, text: String) {
    let layout = if c.right { Layout::right_to_left(Align::Center) } else { Layout::left_to_right(Align::Center) };
    ui.allocate_ui_with_layout(vec2(c.width, ROW_H), layout, |ui| {
        ui.set_width(c.width);
        ui.add(egui::Label::new(text).truncate());
    });
}

fn process_table(ui: &mut Ui, lang: Lang, id: &str, mut procs: Vec<&ProcessStat>, sort: &mut Sort, gpu: bool) {
    let s = lang.strings();
    let mut cols = vec![
        ColSpec { col: Col::Name, label: s.col_name, width: 200.0, right: false, tip: None },
        ColSpec { col: Col::Pid, label: s.col_pid, width: 60.0, right: true, tip: None },
        ColSpec { col: Col::Cpu, label: s.col_cpu, width: 64.0, right: true, tip: None },
        ColSpec { col: Col::Memory, label: s.col_memory, width: 92.0, right: true, tip: Some(s.col_memory_tooltip) },
        ColSpec { col: Col::WorkingSet, label: s.col_working_set, width: 120.0, right: true, tip: None },
        ColSpec { col: Col::Commit, label: s.col_commit, width: 92.0, right: true, tip: None },
        ColSpec { col: Col::Io, label: s.col_io, width: 92.0, right: true, tip: Some(s.col_io_tooltip) },
        ColSpec { col: Col::Threads, label: s.col_threads, width: 56.0, right: true, tip: None },
        ColSpec { col: Col::Handles, label: s.col_handles, width: 100.0, right: true, tip: None },
    ];
    if gpu {
        cols.push(ColSpec { col: Col::Gpu, label: s.col_gpu, width: 60.0, right: true, tip: None });
    }
    let srt = *sort;
    procs.sort_by(|a, b| {
        let o = match srt.col {
            Col::Name | Col::Publisher => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            Col::Pid | Col::Count => a.pid.cmp(&b.pid),
            Col::Cpu => a.cpu_percent.total_cmp(&b.cpu_percent),
            Col::Memory => a.private_working_set.cmp(&b.private_working_set),
            Col::WorkingSet => a.working_set.cmp(&b.working_set),
            Col::Commit => a.commit.cmp(&b.commit),
            Col::Io => a.io_bytes_per_sec.total_cmp(&b.io_bytes_per_sec),
            Col::Threads => a.threads.cmp(&b.threads),
            Col::Handles => a.handles.cmp(&b.handles),
            Col::Gpu => a.gpu_percent.unwrap_or(0.0).total_cmp(&b.gpu_percent.unwrap_or(0.0)),
        };
        if srt.desc { o.reverse() } else { o }
    });
    header(ui, &cols, sort);
    egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, true]).show_rows(
        ui,
        ROW_H,
        procs.len(),
        |ui, range| {
            for p in &procs[range] {
                ui.horizontal(|ui| {
                    for c in &cols {
                        let text = match c.col {
                            Col::Name => p.name.clone(),
                            Col::Pid => p.pid.to_string(),
                            Col::Cpu => format_percent(lang, p.cpu_percent),
                            Col::Memory => format_bytes(lang, p.private_working_set),
                            Col::WorkingSet => format_bytes(lang, p.working_set),
                            Col::Commit => format_bytes(lang, p.commit),
                            Col::Io => format_rate(lang, p.io_bytes_per_sec),
                            Col::Threads => p.threads.to_string(),
                            Col::Handles => p.handles.to_string(),
                            Col::Gpu => p.gpu_percent.map(|v| format_percent(lang, v)).unwrap_or_default(),
                            Col::Publisher | Col::Count => String::new(),
                        };
                        cell(ui, c, text);
                    }
                });
            }
        },
    );
}

/// Minimal line graph drawn with the painter (no chart crate, ARCHITECTURE §10).
fn sparkline(ui: &mut Ui, values: impl Iterator<Item = f32>, max: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width().min(480.0), 56.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, ui.visuals().extreme_bg_color);
    let values: Vec<f32> = values.collect();
    if values.len() < 2 {
        return;
    }
    let step = rect.width() / (HISTORY - 1) as f32;
    let x0 = rect.right() - step * (values.len() - 1) as f32;
    let points: Vec<egui::Pos2> = values
        .iter()
        .enumerate()
        .map(|(i, v)| egui::pos2(x0 + step * i as f32, rect.bottom() - (v / max).clamp(0.0, 1.0) * rect.height()))
        .collect();
    painter.line(points, Stroke::new(1.5, color));
}

/// One finding as a framed card coloured by severity (also used by the Disks view).
pub fn finding_card(ui: &mut Ui, s: &Strings, severity: Severity, text: &FindingText) {
    let (label, color) = match severity {
        Severity::Info => (s.sev_info, Color32::from_rgb(0x15, 0x65, 0xc0)),
        Severity::Warning => (s.sev_warning, Color32::from_rgb(0xef, 0x6c, 0x00)),
        Severity::Problem => (s.sev_problem, Color32::from_rgb(0xc6, 0x28, 0x28)),
    };
    egui::Frame::group(ui.style()).stroke(Stroke::new(1.0, color)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).color(color).strong());
            ui.strong(&text.title);
        });
        ui.label(&text.detail);
        ui.label(RichText::new(format!("{}: {}", s.diag_recommendation, text.advice)).italics());
    });
    ui.add_space(4.0);
}
