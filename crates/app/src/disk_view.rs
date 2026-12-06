//! Disks section (phase 4): drives with their medium, a cancellable parallel
//! scan on a background thread, and the result as a tree, largest files,
//! treemap and cleanup **proposals** (nothing is deleted).

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Color32, Layout, Pos2, RichText, Sense, Stroke, Ui, vec2};
use pcu_core::disk::{CleanupKind, Proposal, Risk, StorageFinding, Volume, proposals, storage_findings};
use pcu_core::scan::{DirStatus, ScanOptions, ScanProgress, ScanResult, scan};
use pcu_core::treemap::{self, Rect as MapRect};
use pcu_core::{Backend, SysError};

use crate::i18n::{
    Lang, cleanup_text, format_bytes, format_count, format_percent, media_label, risk_label, storage_finding_text,
};
use crate::perf_view::finding_card;
use crate::worker::Pending;

const ROW_H: f32 = 20.0;
/// Progress refresh while scanning (the only time this view repaints on its own).
const PROGRESS_REPAINT: Duration = Duration::from_millis(250);
/// Most rectangles drawn per treemap level.
const MAP_ITEMS: usize = 250;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Tree,
    Top,
    Map,
    Cleanup,
}

struct Running {
    volume: Volume,
    progress: Arc<ScanProgress>,
    job: Pending<Result<ScanResult, SysError>>,
    started: Instant,
}

struct Done {
    volume: Volume,
    result: ScanResult,
    proposals: Vec<Proposal>,
}

/// What a treemap rectangle stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MapItem {
    Dir(u32),
    File(u32, usize),
    Other(u32),
}

#[derive(Debug, Clone, Copy)]
struct MapCell {
    item: MapItem,
    rect: egui::Rect,
    depth: u8,
}

/// Rows of the virtualised tree.
#[derive(Debug, Clone, Copy)]
enum Row {
    Dir { node: u32, depth: usize },
    File { node: u32, idx: usize, depth: usize },
    Other { node: u32, depth: usize },
}

#[derive(Default)]
pub struct DiskView {
    volumes: Option<Pending<Result<Vec<Volume>, SysError>>>,
    running: Option<Running>,
    done: Option<Done>,
    /// Last scan outcome that was not a result (error or cancellation).
    scan_error: Option<SysError>,
    findings: Vec<StorageFinding>,
    tab: Option<Tab>,
    on_disk: bool,
    expanded: HashSet<u32>,
    map_root: u32,
    map_cache: Option<(u32, bool, egui::Rect, Vec<MapCell>)>,
}

impl std::fmt::Debug for DiskView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DiskView")
            .field("scanning", &self.running.is_some())
            .field("has_result", &self.done.is_some())
            .finish_non_exhaustive()
    }
}

impl DiskView {
    /// Starts reading the drives the first time the view is shown.
    pub fn activate(&mut self, ctx: &egui::Context, backend: &Backend) {
        if self.volumes.is_none() {
            self.load_volumes(ctx, backend);
        }
    }

    fn load_volumes(&mut self, ctx: &egui::Context, backend: &Backend) {
        let source = backend.volumes.clone();
        self.volumes = Some(Pending::spawn(ctx, "volumes", move || source.volumes()));
    }

    /// Cheap; call every frame (the scan keeps running when the view is hidden).
    pub fn poll(&mut self) {
        let mut changed = false;
        if let Some(v) = &mut self.volumes {
            let was_loading = matches!(v, Pending::Loading(_));
            v.poll();
            changed |= was_loading && !matches!(v, Pending::Loading(_));
        }
        if let Some(r) = &mut self.running {
            r.job.poll();
            let outcome = match std::mem::replace(&mut r.job, Pending::Lost) {
                Pending::Loading(rx) => {
                    r.job = Pending::Loading(rx);
                    None
                }
                Pending::Ready(res) => Some(res),
                Pending::Lost => Some(Err(SysError::Other { code: 0, context: "scan worker" })),
            };
            if let Some(outcome) = outcome {
                let volume = r.volume.clone();
                self.running = None;
                match outcome {
                    Ok(result) => {
                        let proposals = proposals(&result);
                        self.expanded = HashSet::from([0]);
                        self.map_root = 0;
                        self.map_cache = None;
                        self.on_disk = result.stats.allocation_known;
                        self.done = Some(Done { volume, result, proposals });
                        self.scan_error = None;
                    }
                    Err(e) => self.scan_error = Some(e),
                }
                changed = true;
            }
        }
        if changed {
            self.refresh_findings();
        }
    }

    fn refresh_findings(&mut self) {
        let vols: &[Volume] = match &self.volumes {
            Some(Pending::Ready(Ok(v))) => v,
            _ => &[],
        };
        let scanned = self.done.as_ref().map(|d| (&d.volume, &d.result));
        self.findings = storage_findings(vols, scanned);
    }

    fn start_scan(&mut self, ctx: &egui::Context, backend: &Backend, volume: &Volume) {
        let progress = Arc::new(ScanProgress::default());
        let cpus = std::thread::available_parallelism().map_or(4, |n| n.get());
        let opts = ScanOptions::for_media(volume.media, cpus);
        let lister = backend.dirs.clone();
        let root = volume.root.clone();
        let p = progress.clone();
        let job = Pending::spawn(ctx, "scan", move || scan(lister.as_ref(), &root, &opts, &p));
        self.scan_error = None;
        self.running = Some(Running { volume: volume.clone(), progress, job, started: Instant::now() });
    }

    pub fn ui(&mut self, ui: &mut Ui, lang: Lang, backend: &Backend) {
        let d = lang.disk();
        ui.heading(d.title);
        ui.add_space(6.0);

        self.volumes_ui(ui, lang, backend);
        self.progress_ui(ui, lang);
        if self.done.is_none() {
            egui::ScrollArea::vertical().id_salt("disk_findings_only").show(ui, |ui| self.findings_ui(ui, lang));
            return;
        }
        self.result_ui(ui, lang);
    }

    fn volumes_ui(&mut self, ui: &mut Ui, lang: Lang, backend: &Backend) {
        let d = lang.disk();
        let s = lang.strings();
        let mut start: Option<Volume> = None;
        let mut retry = false;
        match &self.volumes {
            None | Some(Pending::Loading(_)) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(d.loading_volumes);
                });
            }
            Some(Pending::Ready(Err(e))) => {
                ui.colored_label(ui.visuals().error_fg_color, format!("{}: {e}", d.volumes_error));
                retry = ui.button(s.retry).clicked();
            }
            Some(Pending::Lost) => {
                ui.colored_label(ui.visuals().error_fg_color, d.volumes_error);
                retry = ui.button(s.retry).clicked();
            }
            Some(Pending::Ready(Ok(vols))) => {
                let busy = self.running.is_some();
                egui::Grid::new("volumes").num_columns(5).spacing([16.0, 6.0]).show(ui, |ui| {
                    for v in vols {
                        ui.horizontal(|ui| {
                            ui.strong(&v.root);
                            if !v.label.is_empty() {
                                ui.label(&v.label);
                            }
                            if v.system {
                                ui.label(
                                    RichText::new(d.system_badge).small().color(Color32::from_rgb(0x15, 0x65, 0xc0)),
                                );
                            }
                        });
                        ui.label(media_label(lang, v.media)).on_hover_text(&v.file_system);
                        let used = v.total_bytes.saturating_sub(v.free_bytes);
                        let frac = if v.total_bytes > 0 { used as f32 / v.total_bytes as f32 } else { 0.0 };
                        let bar_color = if frac > 0.9 {
                            Color32::from_rgb(0xc6, 0x28, 0x28)
                        } else {
                            ui.visuals().selection.bg_fill
                        };
                        ui.add(egui::ProgressBar::new(frac).desired_width(220.0).fill(bar_color).text(format!(
                            "{} / {}",
                            format_bytes(lang, used),
                            format_bytes(lang, v.total_bytes)
                        )));
                        ui.label(format!("{} {}", format_bytes(lang, v.free_bytes), d.free));
                        let button = ui.add_enabled(!busy, egui::Button::new(d.scan));
                        if button.clicked() {
                            start = Some(v.clone());
                        }
                        if busy {
                            button.on_disabled_hover_text(d.scan_busy);
                        }
                        ui.end_row();
                    }
                });
            }
        }
        if retry {
            self.load_volumes(ui.ctx(), backend);
        }
        if let Some(v) = start {
            self.start_scan(ui.ctx(), backend, &v);
        }
    }

    fn progress_ui(&mut self, ui: &mut Ui, lang: Lang) {
        let d = lang.disk();
        if let Some(r) = &self.running {
            ui.add_space(6.0);
            let p = r.progress.snapshot();
            let mut cancel = false;
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!(
                    "{} {} — {} {} · {} {} · {} · {:.1} s",
                    d.scanning,
                    r.volume.root,
                    format_count(lang, p.dirs),
                    d.dirs,
                    format_count(lang, p.files),
                    d.files,
                    format_bytes(lang, p.bytes),
                    r.started.elapsed().as_secs_f32(),
                ));
                cancel = ui.button(d.cancel).clicked();
            });
            if cancel {
                r.progress.cancel();
            }
            ui.ctx().request_repaint_after(PROGRESS_REPAINT);
        }
        match &self.scan_error {
            Some(SysError::Cancelled) => {
                ui.weak(d.cancelled);
            }
            Some(e) => {
                ui.colored_label(ui.visuals().error_fg_color, format!("{}: {e}", d.scan_error));
            }
            None => {}
        }
        ui.add_space(6.0);
    }

    fn findings_ui(&self, ui: &mut Ui, lang: Lang) {
        let d = lang.disk();
        ui.strong(d.findings_title);
        ui.add_space(4.0);
        if self.findings.is_empty() {
            ui.weak(d.findings_none);
        }
        for f in &self.findings {
            finding_card(ui, lang.strings(), f.severity(), &storage_finding_text(lang, f));
        }
    }

    fn result_ui(&mut self, ui: &mut Ui, lang: Lang) {
        let d = lang.disk();
        let Some(done) = &self.done else { return };
        let r = &done.result;
        let root = r.root();
        let st = r.stats;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} {}", d.result_of, done.volume.root));
            ui.label(format!(
                "{} ({} {}) · {} {} · {} {} · {:.1} s · {} {}",
                format_bytes(lang, root.total.logical),
                format_bytes(lang, root.total.allocated),
                d.on_disk,
                format_count(lang, root.file_count),
                d.files,
                format_count(lang, root.dir_count),
                d.dirs,
                st.elapsed.as_secs_f32(),
                st.threads,
                d.threads,
            ));
        });
        let mut notes = Vec::new();
        if st.denied > 0 {
            notes.push(format!("{} {}", format_count(lang, st.denied), d.note_denied));
        }
        if st.reparse_skipped > 0 {
            notes.push(format!("{} {}", format_count(lang, st.reparse_skipped), d.note_reparse));
        }
        if st.hardlink_dupes > 0 {
            notes.push(format!("{} {}", format_count(lang, st.hardlink_dupes), d.note_hardlinks));
        }
        for n in notes {
            ui.weak(format!("• {n}"));
        }
        if !st.allocation_known {
            ui.weak(d.note_no_allocation);
        }

        ui.add_space(4.0);
        let tab = self.tab.get_or_insert(Tab::Tree);
        ui.horizontal(|ui| {
            for (t, label) in
                [(Tab::Tree, d.tab_tree), (Tab::Top, d.tab_top), (Tab::Map, d.tab_map), (Tab::Cleanup, d.tab_cleanup)]
            {
                ui.selectable_value(tab, t, label);
            }
            if st.allocation_known {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.selectable_value(&mut self.on_disk, true, d.size_on_disk).on_hover_text(d.size_on_disk_tip);
                    ui.selectable_value(&mut self.on_disk, false, d.size_logical).on_hover_text(d.size_logical_tip);
                    ui.label(d.size_mode);
                });
            }
        });
        ui.separator();
        match *tab {
            Tab::Tree => self.tree_tab(ui, lang),
            Tab::Top => self.top_tab(ui, lang),
            Tab::Map => self.map_tab(ui, lang),
            Tab::Cleanup => {
                egui::ScrollArea::vertical().id_salt("disk_cleanup").show(ui, |ui| {
                    self.findings_ui(ui, lang);
                    ui.add_space(8.0);
                    self.cleanup_tab(ui, lang);
                });
            }
        }
    }

    // ---- Tree ---------------------------------------------------------------

    fn tree_tab(&mut self, ui: &mut Ui, lang: Lang) {
        let d = lang.disk();
        let Some(done) = &self.done else { return };
        let r = &done.result;
        let rows = tree_rows_flat(r, &self.expanded, self.on_disk);
        let on_disk = self.on_disk;
        let mut toggle: Option<u32> = None;
        let size_w = 90.0;
        let share_w = 130.0;
        let files_w = 90.0;
        ui.horizontal(|ui| {
            let name_w = (ui.available_width() - size_w - share_w - files_w - 24.0).max(120.0);
            header(ui, d.col_name, name_w, false);
            header(ui, d.col_size, size_w, true);
            header(ui, d.col_share, share_w, false);
            header(ui, d.col_files, files_w, true);
        });
        egui::ScrollArea::vertical().id_salt("disk_tree").auto_shrink([false, false]).show_rows(
            ui,
            ROW_H,
            rows.len(),
            |ui, range| {
                for row in &rows[range] {
                    ui.horizontal(|ui| {
                        ui.set_height(ROW_H);
                        let name_w = (ui.available_width() - size_w - share_w - files_w - 24.0).max(120.0);
                        let (depth, parent_total, size, files, label, node_for_toggle, status, tag) = match *row {
                            Row::Dir { node, depth } => {
                                let n = &r.nodes[node as usize];
                                let parent =
                                    n.parent.map_or(n.total.get(on_disk), |p| r.nodes[p as usize].total.get(on_disk));
                                let expandable = !n.children.is_empty() || !n.files.is_empty() || n.other_count > 0;
                                (
                                    depth,
                                    parent,
                                    n.total.get(on_disk),
                                    Some(n.file_count),
                                    n.name.to_string(),
                                    expandable.then_some(node),
                                    n.status,
                                    n.tag,
                                )
                            }
                            Row::File { node, idx, depth } => {
                                let n = &r.nodes[node as usize];
                                let f = &n.files[idx];
                                (
                                    depth,
                                    n.total.get(on_disk),
                                    f.size.get(on_disk),
                                    None,
                                    f.name.to_string(),
                                    None,
                                    DirStatus::Ok,
                                    None,
                                )
                            }
                            Row::Other { node, depth } => {
                                let n = &r.nodes[node as usize];
                                let text = format!("({} {})", format_count(lang, n.other_count), d.other_files);
                                (
                                    depth,
                                    n.total.get(on_disk),
                                    n.other_files.get(on_disk),
                                    Some(n.other_count),
                                    text,
                                    None,
                                    DirStatus::Ok,
                                    None,
                                )
                            }
                        };
                        ui.allocate_ui_with_layout(vec2(name_w, ROW_H), Layout::left_to_right(Align::Center), |ui| {
                            ui.set_width(name_w);
                            ui.add_space(depth as f32 * 14.0);
                            if let Some(node) = node_for_toggle {
                                let open = self.expanded.contains(&node);
                                let arrow = if open { "▼" } else { "▶" };
                                if ui.add(egui::Button::new(arrow).frame(false).small()).clicked() {
                                    toggle = Some(node);
                                }
                            } else {
                                ui.add_space(16.0);
                            }
                            let is_dir = matches!(row, Row::Dir { .. });
                            let text = if is_dir { RichText::new(&label).strong() } else { RichText::new(&label) };
                            let resp = ui.add(egui::Label::new(text).truncate());
                            if let Some(node) = node_for_toggle
                                && resp.interact(Sense::click()).double_clicked()
                            {
                                toggle = Some(node);
                            }
                            match status {
                                DirStatus::Ok => {}
                                DirStatus::Denied => {
                                    ui.weak(d.status_denied);
                                }
                                DirStatus::Reparse => {
                                    ui.weak(d.status_reparse);
                                }
                                DirStatus::Error => {
                                    ui.weak(d.status_error);
                                }
                            }
                            if let Some(pcu_core::disk::Tag::Cleanup(kind)) = tag {
                                tag_badge(ui, lang, kind);
                            }
                        });
                        cell(ui, size_w, &format_bytes(lang, size), true);
                        share_bar(ui, share_w, size, parent_total, lang);
                        cell(ui, files_w, &files.map_or_else(String::new, |f| format_count(lang, f)), true);
                    });
                }
            },
        );
        if let Some(node) = toggle
            && !self.expanded.remove(&node)
        {
            self.expanded.insert(node);
        }
    }

    // ---- Largest files ------------------------------------------------------

    fn top_tab(&self, ui: &mut Ui, lang: Lang) {
        let d = lang.disk();
        let Some(done) = &self.done else { return };
        let r = &done.result;
        let mut order: Vec<usize> = (0..r.top_files.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(r.top_files[i].size.get(self.on_disk)));
        let (size_w, disk_w) = (90.0, 90.0);
        ui.horizontal(|ui| {
            header(ui, d.col_size, size_w, true);
            header(ui, d.size_on_disk, disk_w, true);
            header(ui, d.col_name, 260.0, false);
            header(ui, d.col_folder, 200.0, false);
        });
        egui::ScrollArea::vertical().id_salt("disk_top").auto_shrink([false, false]).show_rows(
            ui,
            ROW_H,
            order.len(),
            |ui, range| {
                for &i in &order[range] {
                    let f = &r.top_files[i];
                    ui.horizontal(|ui| {
                        ui.set_height(ROW_H);
                        cell(ui, size_w, &format_bytes(lang, f.size.logical), true);
                        cell(ui, disk_w, &format_bytes(lang, f.size.allocated), true);
                        ui.allocate_ui_with_layout(vec2(260.0, ROW_H), Layout::left_to_right(Align::Center), |ui| {
                            ui.set_width(260.0);
                            ui.add(egui::Label::new(RichText::new(&*f.name).strong()).truncate());
                        });
                        ui.add(egui::Label::new(RichText::new(r.path(f.dir)).weak()).truncate());
                    });
                }
            },
        );
    }

    // ---- Treemap ------------------------------------------------------------

    fn map_tab(&mut self, ui: &mut Ui, lang: Lang) {
        let d = lang.disk();
        let Some(done) = &self.done else { return };
        let r = &done.result;
        let mut go_to: Option<u32> = None;
        ui.horizontal(|ui| {
            let parent = r.nodes[self.map_root as usize].parent;
            if ui.add_enabled(parent.is_some(), egui::Button::new(d.map_up)).clicked() {
                go_to = parent;
            }
            ui.strong(r.path(self.map_root));
            ui.label(format_bytes(lang, r.nodes[self.map_root as usize].total.get(self.on_disk)));
            ui.weak(d.map_hint);
        });
        let (resp, painter) = ui.allocate_painter(ui.available_size(), Sense::click());
        let area = resp.rect.shrink(2.0);
        let stale = match &self.map_cache {
            Some((root, on_disk, rect, _)) => *root != self.map_root || *on_disk != self.on_disk || *rect != area,
            None => true,
        };
        if stale {
            let cells = layout_map(r, self.map_root, self.on_disk, area);
            self.map_cache = Some((self.map_root, self.on_disk, area, cells));
        }
        let Some((_, _, _, cells)) = &self.map_cache else { return };
        let visuals = ui.visuals();
        let dark = visuals.dark_mode;
        let stroke_color = visuals.extreme_bg_color;
        let text_color = visuals.strong_text_color();
        let hover = resp.hover_pos();
        let mut hovered: Option<MapCell> = None;
        for c in cells {
            painter.rect_filled(c.rect, 0.0, cell_color(c.item, c.depth, dark));
            painter.rect_stroke(c.rect, 0.0, Stroke::new(1.0, stroke_color), egui::StrokeKind::Inside);
            if hover.is_some_and(|p| c.rect.contains(p)) {
                // Deeper cells are drawn later: the last match is the innermost one.
                hovered = Some(*c);
            }
        }
        for c in cells.iter().filter(|c| c.depth == 0 && c.rect.width() > 60.0 && c.rect.height() > 18.0) {
            let name = item_name(r, c.item, lang);
            painter.with_clip_rect(c.rect.shrink(2.0)).text(
                c.rect.left_top() + vec2(4.0, 3.0),
                egui::Align2::LEFT_TOP,
                name,
                egui::FontId::proportional(12.0),
                text_color,
            );
        }
        if let Some(c) = hovered {
            painter.rect_stroke(
                c.rect,
                0.0,
                Stroke::new(2.0, ui.visuals().selection.stroke.color),
                egui::StrokeKind::Inside,
            );
            let size = item_size(r, c.item, self.on_disk);
            let total = r.nodes[self.map_root as usize].total.get(self.on_disk).max(1);
            let pct = format_percent(lang, (size as f64 * 100.0 / total as f64) as f32);
            let text = format!("{}\n{} · {pct}", item_label(r, c.item, lang), format_bytes(lang, size));
            resp.clone().on_hover_text_at_pointer(text);
            if resp.clicked() {
                // Open the outermost directory under the pointer (one level down).
                let outer = cells.iter().find(|o| o.depth == 0 && hover.is_some_and(|p| o.rect.contains(p)));
                if let Some(MapCell { item: MapItem::Dir(node), .. }) = outer
                    && !r.nodes[*node as usize].children.is_empty()
                {
                    go_to = Some(*node);
                }
            }
        }
        if let Some(node) = go_to {
            self.map_root = node;
        }
    }

    // ---- Cleanup proposals --------------------------------------------------

    fn cleanup_tab(&self, ui: &mut Ui, lang: Lang) {
        let d = lang.disk();
        let Some(done) = &self.done else { return };
        let r = &done.result;
        let on_disk = self.on_disk;
        ui.label(RichText::new(d.cleanup_note).italics());
        ui.add_space(6.0);
        if done.proposals.is_empty() {
            ui.weak(d.cleanup_none);
            return;
        }
        let total: u64 = done.proposals.iter().map(|p| p.size.get(on_disk)).sum();
        let low: u64 = done.proposals.iter().filter(|p| p.kind.risk() == Risk::Low).map(|p| p.size.get(on_disk)).sum();
        ui.strong(format!(
            "{}: {} ({} {})",
            d.cleanup_total,
            format_bytes(lang, total),
            d.cleanup_total_low,
            format_bytes(lang, low)
        ));
        ui.add_space(6.0);
        for kind in CleanupKind::ALL {
            let items: Vec<&Proposal> = done.proposals.iter().filter(|p| p.kind == kind).collect();
            if items.is_empty() {
                continue;
            }
            let sum: u64 = items.iter().map(|p| p.size.get(on_disk)).sum();
            let (title, explanation) = cleanup_text(lang, kind);
            let risk = kind.risk();
            let header_text = format!("{title} — {}", format_bytes(lang, sum));
            egui::CollapsingHeader::new(RichText::new(header_text).strong()).id_salt(("cleanup", kind as u8)).show(
                ui,
                |ui| {
                    ui.horizontal(|ui| {
                        ui.label(format!("{}:", d.risk));
                        ui.label(RichText::new(risk_label(lang, risk)).color(risk_color(risk)).strong());
                    });
                    ui.label(explanation);
                    for p in items {
                        ui.horizontal(|ui| {
                            cell(ui, 90.0, &format_bytes(lang, p.size.get(on_disk)), true);
                            ui.add(egui::Label::new(r.path(p.node)).truncate());
                        });
                    }
                },
            );
        }
    }
}

// ---- helpers ----------------------------------------------------------------

/// Flattens the expanded part of the tree, children sorted by size (largest first).
fn tree_rows_flat(r: &ScanResult, expanded: &HashSet<u32>, on_disk: bool) -> Vec<Row> {
    let mut rows = Vec::new();
    // Stack of rows still to emit; leaves are emitted when popped, dirs expand.
    let mut stack = vec![Row::Dir { node: 0, depth: 0 }];
    while let Some(row) = stack.pop() {
        rows.push(row);
        let Row::Dir { node, depth } = row else { continue };
        if !expanded.contains(&node) {
            continue;
        }
        let n = &r.nodes[node as usize];
        let mut items: Vec<(u64, Row)> = n
            .children
            .iter()
            .map(|&c| (r.nodes[c as usize].total.get(on_disk), Row::Dir { node: c, depth: depth + 1 }))
            .collect();
        items.extend(
            n.files.iter().enumerate().map(|(idx, f)| (f.size.get(on_disk), Row::File { node, idx, depth: depth + 1 })),
        );
        if n.other_count > 0 {
            items.push((n.other_files.get(on_disk), Row::Other { node, depth: depth + 1 }));
        }
        items.sort_by_key(|(size, _)| std::cmp::Reverse(*size));
        // Reverse so the largest is popped (emitted) first.
        stack.extend(items.into_iter().rev().map(|(_, row)| row));
    }
    rows
}

pub(crate) fn header(ui: &mut Ui, text: &str, width: f32, right: bool) {
    cell_rich(ui, width, RichText::new(text).strong(), right);
}

pub(crate) fn cell(ui: &mut Ui, width: f32, text: &str, right: bool) {
    cell_rich(ui, width, RichText::new(text), right);
}

pub(crate) fn cell_rich(ui: &mut Ui, width: f32, text: RichText, right: bool) {
    let layout = if right { Layout::right_to_left(Align::Center) } else { Layout::left_to_right(Align::Center) };
    ui.allocate_ui_with_layout(vec2(width, ROW_H), layout, |ui| {
        ui.set_width(width);
        ui.add(egui::Label::new(text).truncate());
    });
}

fn share_bar(ui: &mut Ui, width: f32, size: u64, total: u64, lang: Lang) {
    let frac = if total > 0 { (size as f64 / total as f64).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(width, ROW_H - 4.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 2.0, ui.visuals().faint_bg_color);
    let mut fill = rect;
    fill.set_width(rect.width() * frac);
    painter.rect_filled(fill, 2.0, ui.visuals().selection.bg_fill);
    painter.text(
        rect.right_center() - vec2(4.0, 0.0),
        egui::Align2::RIGHT_CENTER,
        format_percent(lang, frac * 100.0),
        egui::FontId::proportional(11.0),
        ui.visuals().text_color(),
    );
}

fn risk_color(risk: Risk) -> Color32 {
    match risk {
        Risk::Low => Color32::from_rgb(0x2e, 0x7d, 0x32),
        Risk::Medium => Color32::from_rgb(0xef, 0x6c, 0x00),
        Risk::High => Color32::from_rgb(0xc6, 0x28, 0x28),
    }
}

fn tag_badge(ui: &mut Ui, lang: Lang, kind: CleanupKind) {
    let (title, explanation) = cleanup_text(lang, kind);
    ui.label(RichText::new(title).small().color(risk_color(kind.risk()))).on_hover_text(explanation);
}

fn item_size(r: &ScanResult, item: MapItem, on_disk: bool) -> u64 {
    match item {
        MapItem::Dir(n) => r.nodes[n as usize].total.get(on_disk),
        MapItem::File(n, i) => r.nodes[n as usize].files[i].size.get(on_disk),
        MapItem::Other(n) => r.nodes[n as usize].other_files.get(on_disk),
    }
}

fn item_name(r: &ScanResult, item: MapItem, lang: Lang) -> String {
    match item {
        MapItem::Dir(n) => r.nodes[n as usize].name.to_string(),
        MapItem::File(n, i) => r.nodes[n as usize].files[i].name.to_string(),
        MapItem::Other(n) => {
            format!("{} {}", format_count(lang, r.nodes[n as usize].other_count), lang.disk().other_files)
        }
    }
}

fn item_label(r: &ScanResult, item: MapItem, lang: Lang) -> String {
    match item {
        MapItem::Dir(n) => r.path(n),
        MapItem::File(n, i) => {
            let mut p = r.path(n);
            if !p.ends_with('\\') {
                p.push('\\');
            }
            p.push_str(&r.nodes[n as usize].files[i].name);
            p
        }
        MapItem::Other(n) => format!("{} — {}", r.path(n), item_name(r, item, lang)),
    }
}

/// The children of `node` (dirs, kept files, "other files"), largest first, capped.
fn map_items(r: &ScanResult, node: u32, on_disk: bool) -> Vec<(MapItem, u64)> {
    let n = &r.nodes[node as usize];
    let mut items: Vec<(MapItem, u64)> =
        n.children.iter().map(|&c| (MapItem::Dir(c), r.nodes[c as usize].total.get(on_disk))).collect();
    items.extend(n.files.iter().enumerate().map(|(i, f)| (MapItem::File(node, i), f.size.get(on_disk))));
    if n.other_count > 0 {
        items.push((MapItem::Other(node), n.other_files.get(on_disk)));
    }
    items.retain(|(_, s)| *s > 0);
    items.sort_by_key(|(_, s)| std::cmp::Reverse(*s));
    items.truncate(MAP_ITEMS);
    items
}

fn to_egui(r: MapRect) -> egui::Rect {
    egui::Rect::from_min_size(Pos2::new(r.x, r.y), vec2(r.w, r.h))
}

/// Two levels: the children of `root`, and inside each large folder its own children.
fn layout_map(r: &ScanResult, root: u32, on_disk: bool, area: egui::Rect) -> Vec<MapCell> {
    let mut cells = Vec::new();
    let items = map_items(r, root, on_disk);
    let sizes: Vec<u64> = items.iter().map(|(_, s)| *s).collect();
    let area = MapRect { x: area.min.x, y: area.min.y, w: area.width(), h: area.height() };
    for ((item, _), rect) in items.iter().zip(treemap::squarify(&sizes, area)) {
        cells.push(MapCell { item: *item, rect: to_egui(rect), depth: 0 });
        if let MapItem::Dir(node) = item
            && rect.w > 40.0
            && rect.h > 40.0
        {
            // Leave room for the folder name.
            let inner = MapRect { x: rect.x + 3.0, y: rect.y + 18.0, w: rect.w - 6.0, h: rect.h - 21.0 };
            let sub = map_items(r, *node, on_disk);
            let sub_sizes: Vec<u64> = sub.iter().map(|(_, s)| *s).collect();
            for ((sub_item, _), sub_rect) in sub.iter().zip(treemap::squarify(&sub_sizes, inner)) {
                if sub_rect.w >= 2.0 && sub_rect.h >= 2.0 {
                    cells.push(MapCell { item: *sub_item, rect: to_egui(sub_rect), depth: 1 });
                }
            }
        }
    }
    cells
}

fn cell_color(item: MapItem, depth: u8, dark: bool) -> Color32 {
    let base = match item {
        MapItem::Dir(n) => {
            // Stable hue per folder.
            const PALETTE: [(u8, u8, u8); 8] = [
                (0x42, 0x85, 0xf4),
                (0x34, 0xa8, 0x53),
                (0xfb, 0x8c, 0x00),
                (0x8e, 0x24, 0xaa),
                (0x00, 0x97, 0xa7),
                (0xe5, 0x39, 0x35),
                (0x7c, 0xb3, 0x42),
                (0x5c, 0x6b, 0xc0),
            ];
            let (r, g, b) = PALETTE[(n as usize) % PALETTE.len()];
            Color32::from_rgb(r, g, b)
        }
        MapItem::File(..) => Color32::from_rgb(0x90, 0xa4, 0xae),
        MapItem::Other(_) => Color32::from_rgb(0x78, 0x90, 0x9c),
    };
    let factor = match (depth, dark) {
        (0, true) => 0.55,
        (0, false) => 0.85,
        (_, true) => 0.8,
        (_, false) => 1.0,
    };
    let scale = |c: u8| (f32::from(c) * factor).min(255.0) as u8;
    let c = Color32::from_rgb(scale(base.r()), scale(base.g()), scale(base.b()));
    if depth == 0 { c } else { c.gamma_multiply(0.9) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn demo_backend() -> Backend {
        pcu_sys_fake::backend(pcu_sys_fake::Scenario::gaming_desktop())
    }

    fn wait(view: &mut DiskView, until: impl Fn(&DiskView) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !until(view) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
            view.poll();
        }
    }

    #[test]
    fn volumes_load_and_a_scan_completes_in_the_background() {
        let ctx = egui::Context::default();
        let backend = demo_backend();
        let mut view = DiskView::default();
        view.activate(&ctx, &backend);
        wait(&mut view, |v| matches!(v.volumes, Some(Pending::Ready(_))));
        let Some(Pending::Ready(Ok(vols))) = &view.volumes else { panic!("volumes not loaded") };
        let c = vols[0].clone();
        // Volume-level findings exist before any scan (D: is nearly full).
        assert!(view.findings.iter().any(|f| matches!(f, StorageFinding::LowFreeSpace { .. })));
        view.start_scan(&ctx, &backend, &c);
        wait(&mut view, |v| v.running.is_none());
        let done = view.done.as_ref().expect("scan result");
        assert!(done.result.root().file_count > 1000);
        assert!(!done.proposals.is_empty());
        let rows = tree_rows_flat(&done.result, &view.expanded, true);
        // Root expanded: root row plus its direct children.
        assert!(rows.len() > 3);
        assert!(matches!(rows[0], Row::Dir { node: 0, depth: 0 }));
        let cells = layout_map(&done.result, 0, true, egui::Rect::from_min_size(Pos2::ZERO, vec2(800.0, 500.0)));
        assert!(cells.iter().any(|c| c.depth == 1));
    }

    #[test]
    fn cancelling_reports_cancelled() {
        let ctx = egui::Context::default();
        let backend = demo_backend();
        let mut view = DiskView::default();
        let vol = backend.volumes.volumes().unwrap().remove(0);
        view.start_scan(&ctx, &backend, &vol);
        if let Some(r) = &view.running {
            r.progress.cancel();
        }
        wait(&mut view, |v| v.running.is_none());
        // The scan may already have finished before the cancel landed.
        assert!(view.scan_error == Some(SysError::Cancelled) || view.done.is_some());
    }

    #[test]
    fn tree_rows_follow_expansion_and_size_order() {
        let backend = demo_backend();
        let opts = ScanOptions { threads: 2, files_per_dir: 4, top_files: 10 };
        let r = scan(backend.dirs.as_ref(), r"D:\", &opts, &ScanProgress::default()).unwrap();
        let collapsed = tree_rows_flat(&r, &HashSet::new(), false);
        assert_eq!(collapsed.len(), 1);
        let expanded = tree_rows_flat(&r, &HashSet::from([0]), false);
        let sizes: Vec<u64> = expanded[1..]
            .iter()
            .map(|row| match *row {
                Row::Dir { node, .. } => r.nodes[node as usize].total.logical,
                Row::File { node, idx, .. } => r.nodes[node as usize].files[idx].size.logical,
                Row::Other { node, .. } => r.nodes[node as usize].other_files.logical,
            })
            .collect();
        assert!(sizes.windows(2).all(|w| w[0] >= w[1]), "{sizes:?}");
    }
}
