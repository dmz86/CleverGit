use std::collections::HashSet;
use std::sync::{Arc, mpsc};

use cg_core::I18n;
use cg_diff::{DiffLineKind, FileDiffDocument, IgnoreWhitespace, SideBySideCell, SideBySideRow};
use cg_git::GitEngine;
use eframe::egui::{
    self, Align, Align2, CornerRadius, FontFamily, FontId, Key, Layout, Pos2, Rect, RichText,
    Sense, Stroke, Vec2,
};

use crate::app::CleverGitApp;
use crate::state::caches::DiffPairMeta;
use crate::state::selection::SelectionState;
use crate::syntax::SyntaxLanguage;
use crate::theme::palette::{diff_hidden_ctx_bg, dock_header_bg, panel_border_color};
use crate::theme::to_color32;
use crate::views::workspace::changes_unified::render_diff_h_scrollbar;
use crate::widgets::binary_preview::{BinaryPreviewScope, render_binary_pair_preview_scoped};
use crate::widgets::paint_clipped_text;
use crate::widgets::virtual_diff::{SbsLineRenderOptions, paint_sbs_line_pair_with_options};

pub(crate) type FileCompareLoadResult =
    Result<(FileDiffDocument, Vec<SideBySideRow>, DiffPairMeta), String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FileCompareSource {
    Commit {
        oid: String,
        path: String,
        orig_path: Option<String>,
    },
    WorkingTree {
        path: String,
        staged: bool,
    },
}

pub(crate) struct FileCompareModalState {
    pub(crate) open: bool,
    pub(crate) title_path: String,
    pub(crate) old_label: String,
    pub(crate) new_label: String,
    pub(crate) source: Option<FileCompareSource>,
    pub(crate) loading: bool,
    pub(crate) error: Option<String>,
    pub(crate) doc: Option<FileDiffDocument>,
    pub(crate) meta: Option<DiffPairMeta>,
    pub(crate) sbs_rows: Arc<Vec<SideBySideRow>>,
    pub(crate) compact: bool,
    pub(crate) ignore_ws: bool,
    pub(crate) split_ratio: f32,
    pub(crate) h_scroll_x: f32,
    pub(crate) max_code_width: f32,
    pub(crate) expanded_blocks: HashSet<usize>,
    pub(crate) generation: u64,
    pub(crate) rx: Option<mpsc::Receiver<FileCompareLoadResult>>,
    pub(crate) search: crate::widgets::diff_search::DiffSearchState,
}

impl Default for FileCompareModalState {
    fn default() -> Self {
        Self {
            open: false,
            title_path: String::new(),
            old_label: String::new(),
            new_label: String::new(),
            source: None,
            loading: false,
            error: None,
            doc: None,
            meta: None,
            sbs_rows: Arc::new(Vec::new()),
            compact: false,
            ignore_ws: false,
            split_ratio: 0.50,
            h_scroll_x: 0.0,
            max_code_width: 0.0,
            expanded_blocks: HashSet::new(),
            generation: 0,
            rx: None,
            search: crate::widgets::diff_search::DiffSearchState::default(),
        }
    }
}

impl FileCompareModalState {
    pub(crate) fn rebuild_sbs_rows(&mut self) {
        if let Some(doc) = self.doc.as_ref() {
            let rows = doc.build_side_by_side_rows(&self.expanded_blocks, self.compact);
            self.max_code_width = SelectionState::compute_max_sbs_code_width(&rows);
            self.sbs_rows = Arc::new(rows);
        } else {
            self.sbs_rows = Arc::new(Vec::new());
            self.max_code_width = 0.0;
        }
    }
}

impl CleverGitApp {
    pub(crate) fn open_file_compare_modal(
        &mut self,
        ctx: &egui::Context,
        source: FileCompareSource,
    ) {
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        let tr = self.config.i18n();
        let (title_path, old_label, new_label) = match &source {
            FileCompareSource::Commit {
                oid,
                path,
                orig_path,
            } => {
                let short: String = oid.chars().take(8).collect();
                let old_lbl = match orig_path {
                    Some(op) if op != path => format!("{short}^ ({op})"),
                    _ => format!("{short}^"),
                };
                (path.clone(), old_lbl, short)
            }
            FileCompareSource::WorkingTree { path, staged } => {
                let new_lbl = if *staged {
                    tr.col_file_name_staged.to_string()
                } else {
                    tr.col_file_name.to_string()
                };
                (path.clone(), "HEAD".to_string(), new_lbl)
            }
        };

        let fc = &mut self.modals.file_compare;
        fc.open = true;
        fc.title_path = title_path;
        fc.old_label = old_label;
        fc.new_label = new_label;
        fc.source = Some(source.clone());
        fc.loading = true;
        fc.error = None;
        fc.doc = None;
        fc.meta = None;
        fc.sbs_rows = Arc::new(Vec::new());
        fc.expanded_blocks.clear();
        fc.h_scroll_x = 0.0;
        fc.max_code_width = 0.0;
        fc.ignore_ws = self.selection.diff_ignore_ws;
        fc.generation = fc.generation.wrapping_add(1);
        let compact = fc.compact;
        let ignore_ws = fc.ignore_ws;
        self.caches
            .binary_textures
            .evict_scope(BinaryPreviewScope::FileCompare);

        self.spawn_file_compare_load(ctx, repo, source, compact, ignore_ws);
    }

    fn spawn_file_compare_load(
        &mut self,
        ctx: &egui::Context,
        repo: std::path::PathBuf,
        source: FileCompareSource,
        compact: bool,
        ignore_ws_flag: bool,
    ) {
        let tr = self.config.i18n();
        let ignore_ws = if ignore_ws_flag {
            IgnoreWhitespace::All
        } else {
            IgnoreWhitespace::None
        };
        let (tx, rx) = mpsc::channel();
        self.modals.file_compare.rx = Some(rx);
        self.modals.file_compare.loading = true;
        self.modals.file_compare.error = None;
        let ctx_clone = ctx.clone();

        std::thread::spawn(move || {
            let mut engine = GitEngine::new();
            let (path, pair_res) = match &source {
                FileCompareSource::Commit {
                    oid,
                    path,
                    orig_path,
                } => (
                    path.clone(),
                    engine.read_commit_file_pair_with_orig(&repo, oid, path, orig_path.as_deref()),
                ),
                FileCompareSource::WorkingTree { path, staged } => {
                    (path.clone(), engine.read_file_pair(&repo, path, *staged))
                }
            };
            let out: FileCompareLoadResult = match pair_res {
                Ok((old_fc, new_fc)) => {
                    let meta = DiffPairMeta::from_contents_for_path(&path, &old_fc, &new_fc);
                    let doc = if meta.any_binary() {
                        FileDiffDocument {
                            file_path: path.clone(),
                            eol_label: tr.bin_fmt_generic.to_string(),
                            ignore_ws,
                            ..Default::default()
                        }
                    } else {
                        FileDiffDocument::compute_from_contents(&path, &old_fc, &new_fc, 3, ignore_ws)
                    };
                    let sbs = if meta.any_binary() {
                        Vec::new()
                    } else {
                        doc.build_side_by_side_rows(&HashSet::new(), compact)
                    };
                    Ok((doc, sbs, meta))
                }
                Err(e) => Err(e.to_string()),
            };
            let _ = tx.send(out);
            ctx_clone.request_repaint();
        });
    }

    pub(crate) fn poll_file_compare_modal(&mut self, ctx: &egui::Context) {
        let recv = self
            .modals
            .file_compare
            .rx
            .as_ref()
            .and_then(|rx| match rx.try_recv() {
                Ok(v) => Some(Ok(v)),
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(30));
                    None
                }
                Err(mpsc::TryRecvError::Disconnected) => Some(Err(())),
            });
        let Some(outcome) = recv else {
            return;
        };
        let fc = &mut self.modals.file_compare;
        fc.rx = None;
        fc.loading = false;
        if let Ok(res) = outcome {
            match res {
                Ok((doc, sbs, meta)) => {
                    fc.max_code_width = SelectionState::compute_max_sbs_code_width(&sbs);
                    fc.doc = Some(doc);
                    fc.sbs_rows = Arc::new(sbs);
                    fc.meta = Some(meta);
                    fc.error = None;
                    fc.generation = fc.generation.wrapping_add(1);
                    self.caches
                        .binary_textures
                        .evict_scope(BinaryPreviewScope::FileCompare);
                }
                Err(err) => {
                    fc.error = Some(err);
                }
            }
        }
    }

    pub(crate) fn render_file_compare_modal(&mut self, ctx: &egui::Context) {
        let open_seq_id = egui::Id::new(("cg_vp_open_seq", "cg_file_compare_os_window"));
        if !self.modals.file_compare.open {
            ctx.data_mut(|d| d.remove::<u64>(open_seq_id));
            return;
        }
        let frame_seq = ctx
            .data(|d| d.get_temp::<u64>(egui::Id::new("cg_modals_frame_seq")))
            .unwrap_or(0);
        let tr = self.config.i18n();
        let title = format!(
            "{} — {} ({} -> {}) - CleverGit",
            tr.changes_side_by_side,
            self.modals.file_compare.title_path,
            self.modals.file_compare.old_label,
            self.modals.file_compare.new_label
        );
        let viewport_id = egui::ViewportId::from_hash_of("clevergit_file_compare_os_window");
        let builder = egui::ViewportBuilder::default()
            .with_title(title.clone())
            .with_app_id("clevergit")
            .with_icon(crate::icons::shared_app_icon())
            .with_inner_size([1120.0, 680.0])
            .with_min_inner_size([680.0, 400.0]);

        ctx.show_viewport_immediate(viewport_id, builder, |vp_ctx, class| {
            if vp_ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::COMMAND, Key::F)
                    || i.consume_key(egui::Modifiers::CTRL, Key::F)
            }) {
                self.modals.file_compare.search.open_and_focus();
            }
            let close_req = vp_ctx.input(|i| i.viewport().close_requested());
            if !vp_ctx.wants_keyboard_input()
                && self.modals.file_compare.search.open
                && vp_ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
            {
                self.modals.file_compare.search.close();
            } else {
                let esc_close = !vp_ctx.memory(|m| m.any_popup_open())
                    && !vp_ctx.wants_keyboard_input()
                    && !crate::widgets::diff_text_selection::has_any_diff_selection(vp_ctx)
                    && vp_ctx.input(|i| i.key_pressed(Key::Escape));
                if close_req || esc_close {
                    self.modals.file_compare.open = false;
                    vp_ctx.data_mut(|d| d.remove::<u64>(open_seq_id));
                    return;
                }
            }
            if close_req {
                self.modals.file_compare.open = false;
                vp_ctx.data_mut(|d| d.remove::<u64>(open_seq_id));
                return;
            }
            let prev_seq = vp_ctx.data(|d| d.get_temp::<u64>(open_seq_id));
            let was_open = if frame_seq > 0 {
                prev_seq == Some(frame_seq.wrapping_sub(1))
            } else {
                prev_seq.is_some()
            };
            vp_ctx.data_mut(|d| d.insert_temp(open_seq_id, frame_seq));
            if !was_open {
                vp_ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            if class == egui::ViewportClass::Embedded {
                let mut is_open = self.modals.file_compare.open;
                egui::Window::new(title.clone())
                    .id(egui::Id::new("cg_file_compare_embedded"))
                    .collapsible(false)
                    .resizable(true)
                    .default_size(Vec2::new(980.0, 600.0))
                    .open(&mut is_open)
                    .show(vp_ctx, |ui| {
                        self.render_file_compare_toolbar(ui, vp_ctx, tr);
                        ui.add_space(4.0);
                        self.render_file_compare_column_headers(ui);
                        self.render_file_compare_body(ui, tr);
                    });
                self.modals.file_compare.open = is_open;
                return;
            }

            let border_col = panel_border_color(&self.palette);
            egui::TopBottomPanel::top("cg_file_compare_top_bar")
                .frame(
                    egui::Frame::NONE
                        .fill(to_color32(self.palette.bg_secondary))
                        .stroke(Stroke::new(1.0, border_col))
                        .inner_margin(egui::Margin::symmetric(10, 6)),
                )
                .show(vp_ctx, |ui| {
                    self.render_file_compare_toolbar(ui, vp_ctx, tr);
                });

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::NONE
                        .fill(to_color32(self.palette.bg_primary))
                        .inner_margin(egui::Margin::symmetric(6, 4)),
                )
                .show(vp_ctx, |ui| {
                    self.render_file_compare_column_headers(ui);
                    self.render_file_compare_body(ui, tr);
                });
        });
    }

    fn render_file_compare_toolbar(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let mut reload_ws = false;
        let mut toggle_compact = false;
        let mut close_now = false;

        let (adds, dels) = self.modals.file_compare.doc.as_ref().map_or((0, 0), |d| (d.additions, d.deletions));
        ui.horizontal(|ui| {
            ui.label(RichText::new(&self.modals.file_compare.title_path).monospace().strong().size(12.0));
            ui.label(RichText::new(format!("+{adds}")).monospace().size(11.5).color(to_color32(self.palette.diff_add_fg)));
            ui.label(RichText::new(format!("-{dels}")).monospace().size(11.5).color(to_color32(self.palette.diff_del_fg)));

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(tr.btn_close).clicked() {
                    close_now = true;
                }
                if ui.selectable_label(self.modals.file_compare.ignore_ws, tr.changes_ignore_ws).clicked() {
                    self.modals.file_compare.ignore_ws = !self.modals.file_compare.ignore_ws;
                    reload_ws = true;
                }
                if ui.selectable_label(self.modals.file_compare.compact, tr.changes_compact).clicked() {
                    self.modals.file_compare.compact = !self.modals.file_compare.compact;
                    toggle_compact = true;
                }
            });
        });

        if close_now {
            self.modals.file_compare.open = false;
        } else if reload_ws
            && let (Some(repo), Some(src)) = (
                self.config.active_repo_path.clone(),
                self.modals.file_compare.source.clone(),
            )
        {
            let compact = self.modals.file_compare.compact;
            let ignore_ws = self.modals.file_compare.ignore_ws;
            self.spawn_file_compare_load(ctx, repo, src, compact, ignore_ws);
        } else if toggle_compact {
            self.modals.file_compare.rebuild_sbs_rows();
        }
    }

    fn render_file_compare_column_headers(&self, ui: &mut egui::Ui) {
        let total_w = ui.available_width().max(200.0);
        let content_w = (total_w - crate::widgets::diff_overview_bar::DIFF_OVERVIEW_BAR_W).max(160.0);
        let gutter_w = 38.0;
        let usable_w = (content_w - gutter_w).max(160.0);
        let ratio = self.modals.file_compare.split_ratio.clamp(0.20, 0.80);
        let left_w = (usable_w * ratio).max(80.0);
        let right_w = (usable_w - left_w).max(80.0);

        let (rect, _) = ui.allocate_exact_size(Vec2::new(total_w, 22.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, dock_header_bg(&self.palette));
        ui.painter().rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, panel_border_color(&self.palette)),
            egui::StrokeKind::Inside,
        );

        let left_r = Rect::from_min_size(rect.min, Vec2::new(left_w, rect.height()));
        let right_r = Rect::from_min_size(
            Pos2::new(rect.min.x + left_w + gutter_w, rect.min.y),
            Vec2::new(right_w, rect.height()),
        );
        let font = FontId::new(11.5, FontFamily::Monospace);
        paint_clipped_text(
            ui,
            left_r.shrink2(Vec2::new(8.0, 0.0)),
            Pos2::new(left_r.left() + 8.0, left_r.center().y),
            Align2::LEFT_CENTER,
            &self.modals.file_compare.old_label,
            font.clone(),
            to_color32(self.palette.diff_del_fg),
        );
        paint_clipped_text(
            ui,
            right_r.shrink2(Vec2::new(8.0, 0.0)),
            Pos2::new(right_r.left() + 8.0, right_r.center().y),
            Align2::LEFT_CENTER,
            &self.modals.file_compare.new_label,
            font,
            to_color32(self.palette.diff_add_fg),
        );
    }

    fn render_file_compare_early_state(&mut self, ui: &mut egui::Ui, tr: &'static I18n) -> bool {
        if self.modals.file_compare.loading {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(30));
            ui.centered_and_justified(|ui| {
                ui.label(tr.job_loading_diff);
            });
            return true;
        }
        if let Some(err) = self.modals.file_compare.error.clone() {
            ui.label(RichText::new(err).color(to_color32(self.palette.accent_rose)));
            return true;
        }
        if let Some(meta) = self.modals.file_compare.meta.clone() {
            if meta.any_binary() {
                if let Some(preview) = meta.binary_preview {
                    render_binary_pair_preview_scoped(
                        ui,
                        &preview,
                        &mut self.caches.binary_textures,
                        self.modals.file_compare.generation,
                        BinaryPreviewScope::FileCompare,
                        &self.palette,
                        tr,
                    );
                } else {
                    ui.label(format!(
                        "{} ({} B -> {} B)",
                        tr.diff_binary_title, meta.old_byte_len, meta.new_byte_len
                    ));
                }
                return true;
            }
            if crate::widgets::binary_preview::render_svg_preview_or_fallthrough(
                ui,
                &meta,
                &mut self.caches.binary_textures,
                self.modals.file_compare.generation,
                BinaryPreviewScope::FileCompare,
                "compare_svg_text_toggle",
                &self.palette,
                tr,
            ) {
                return true;
            }
        }
        false
    }

    fn render_file_compare_body(&mut self, ui: &mut egui::Ui, tr: &'static I18n) {
        if self.render_file_compare_early_state(ui, tr) {
            return;
        }
        let Some(doc_hunks_empty) = self.modals.file_compare.doc.as_ref().map(|d| d.hunks.is_empty()) else {
            return;
        };

        if self.modals.file_compare.search.open {
            let _ = crate::widgets::diff_search::render_diff_search_bar(
                ui,
                &mut self.modals.file_compare.search,
                &self.palette,
                tr,
            );
        }
        crate::widgets::diff_search::sync_sbs_search_matches(
            &mut self.modals.file_compare.search,
            self.modals.file_compare.generation,
            &self.modals.file_compare.sbs_rows,
            self.modals.file_compare.doc.as_ref().map(|d| d.new_lines_full.as_slice()),
        );

        let body_h = (ui.available_height() - 16.0).max(120.0);
        let lang = SyntaxLanguage::from_path(&self.modals.file_compare.title_path);
        let mut toggle_block: Option<usize> = None;

        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_code))
            .stroke(Stroke::new(1.0, panel_border_color(&self.palette)))
            .show(ui, |ui| {
                let frame_w = ui.available_width().max(200.0);
                let mut scroll_area = egui::ScrollArea::vertical()
                    .id_salt("cg_file_compare_sbs_scroll")
                    .max_height(body_h)
                    .auto_shrink([false, false]);
                if self.modals.file_compare.search.scroll_to_active {
                    self.modals.file_compare.search.scroll_to_active = false;
                    if let Some(m) = self.modals.file_compare.search.active_match() {
                        let y = ((m.row_idx as f32) * 19.0 - body_h * 0.35).max(0.0);
                        scroll_area = scroll_area.vertical_scroll_offset(y);
                    }
                }
                if doc_hunks_empty {
                    let raw_lines = self
                        .modals
                        .file_compare
                        .doc
                        .as_ref()
                        .map(|d| d.new_lines_full.clone())
                        .unwrap_or_default();
                    self.render_file_compare_unchanged_rows(
                        ui,
                        scroll_area,
                        frame_w,
                        body_h,
                        &raw_lines,
                        lang,
                    );
                } else {
                    let sbs_rows = Arc::clone(&self.modals.file_compare.sbs_rows);
                    self.render_file_compare_sbs_rows(
                        ui,
                        scroll_area,
                        frame_w,
                        body_h,
                        &sbs_rows,
                        lang,
                        tr,
                        &mut toggle_block,
                    );
                }
            });
        let fc_ctx = ui.ctx().clone();
        crate::widgets::diff_text_selection::finalize_sbs_selection_shortcuts(
            &fc_ctx,
            egui::Id::new("fc_sbs_sel"),
            &self.modals.file_compare.sbs_rows,
            self.modals
                .file_compare
                .doc
                .as_ref()
                .map(|d| d.new_lines_full.as_slice()),
        );

        if let Some(bid) = toggle_block {
            if !self.modals.file_compare.expanded_blocks.remove(&bid) {
                self.modals.file_compare.expanded_blocks.insert(bid);
            }
            self.modals.file_compare.rebuild_sbs_rows();
        }

        let total_w = ui.available_width().max(200.0);
        let half_pane_w = ((total_w - 38.0) * 0.5 - 40.0).max(80.0);
        let max_h_scroll = (self.modals.file_compare.max_code_width - half_pane_w).max(0.0);
        if max_h_scroll > 1.0 {
            render_diff_h_scrollbar(
                ui,
                total_w,
                &mut self.modals.file_compare.h_scroll_x,
                max_h_scroll,
                &self.palette,
            );
        } else {
            self.modals.file_compare.h_scroll_x = 0.0;
        }
    }

    fn render_file_compare_unchanged_rows(
        &mut self,
        ui: &mut egui::Ui,
        scroll_area: egui::ScrollArea,
        frame_w: f32,
        body_h: f32,
        raw_lines: &[String],
        lang: SyntaxLanguage,
    ) {
        let mut dummy_act = None;
        let palette_copy = self.palette.clone();
        crate::widgets::diff_overview_bar::with_diff_overview_bar(
            ui,
            "fc_sbs_unchanged_ov",
            scroll_area,
            frame_w,
            body_h,
            19.0,
            raw_lines.len(),
            &[],
            &palette_copy,
            |ui, sa| {
                let out = sa.show_rows(ui, 19.0, raw_lines.len(), |ui, row_range| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for idx in row_range {
                        let cell = SideBySideCell {
                            lineno: idx + 1,
                            text: raw_lines[idx].clone(),
                            kind: DiffLineKind::Context,
                            segments: vec![(raw_lines[idx].clone(), false)],
                            line_idx_in_hunk: 0,
                            moved_group_id: None,
                        };
                        let opts = SbsLineRenderOptions {
                            row_index: idx,
                            selection_scope_id: egui::Id::new("fc_sbs_sel"),
                            selected_file_staged: false,
                            hunk_index: 0,
                            is_first_in_group: false,
                            is_modified_pair: false,
                            h_scroll_x: self.modals.file_compare.h_scroll_x,
                            lang,
                            left_search_matches: &[],
                            right_search_matches: &[],
                            enable_line_actions: false,
                        };
                        paint_sbs_line_pair_with_options(
                            ui,
                            &self.palette,
                            &mut self.caches.syntax_jobs,
                            &mut self.modals.file_compare.split_ratio,
                            &opts,
                            Some(&cell),
                            Some(&cell),
                            &mut dummy_act,
                        );
                    }
                });
                crate::widgets::diff_overview_bar::DiffScrollMetrics::from_output(&out)
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn render_file_compare_sbs_rows(
        &mut self,
        ui: &mut egui::Ui,
        scroll_area: egui::ScrollArea,
        frame_w: f32,
        body_h: f32,
        sbs_rows: &[SideBySideRow],
        lang: SyntaxLanguage,
        tr: &'static I18n,
        toggle_block: &mut Option<usize>,
    ) {
        let mut dummy_act = None;
        let markers = crate::widgets::diff_overview_bar::build_sbs_overview_markers(sbs_rows);
        let palette_copy = self.palette.clone();
        crate::widgets::diff_overview_bar::with_diff_overview_bar(
            ui,
            "fc_sbs_diff_ov",
            scroll_area,
            frame_w,
            body_h,
            19.0,
            sbs_rows.len(),
            &markers,
            &palette_copy,
            |ui, sa| {
                let out = sa.show_rows(ui, 19.0, sbs_rows.len(), |ui, row_range| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for r_idx in row_range {
                        match &sbs_rows[r_idx] {
                            SideBySideRow::HiddenContext {
                                block_id, count, ..
                            } => {
                                let (rect, resp) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), 19.0),
                                    Sense::click(),
                                );
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::ZERO,
                                    diff_hidden_ctx_bg(&self.palette),
                                );
                                let label =
                                    format!("... {count} {} ...", tr.changes_lines_hidden_prefix);
                                paint_clipped_text(
                                    ui,
                                    rect.shrink2(Vec2::new(12.0, 0.0)),
                                    Pos2::new(rect.left() + 42.0, rect.center().y),
                                    Align2::LEFT_CENTER,
                                    &label,
                                    FontId::new(11.5, FontFamily::Monospace),
                                    to_color32(self.palette.text_muted),
                                );
                                if resp.on_hover_text(tr.changes_expand_hidden_tip).clicked() {
                                    *toggle_block = Some(*block_id);
                                }
                            }
                            SideBySideRow::LinePair {
                                hunk_index,
                                is_first_in_group,
                                is_modified_pair,
                                left,
                                right,
                                ..
                            } => {
                                let left_m = if self.modals.file_compare.search.open {
                                    self.modals.file_compare.search.matches_for_row(r_idx, 0)
                                } else {
                                    Vec::new()
                                };
                                let right_m = if self.modals.file_compare.search.open {
                                    self.modals.file_compare.search.matches_for_row(r_idx, 1)
                                } else {
                                    Vec::new()
                                };
                                let opts = SbsLineRenderOptions {
                                    row_index: r_idx,
                                    selection_scope_id: egui::Id::new("fc_sbs_sel"),
                                    selected_file_staged: false,
                                    hunk_index: *hunk_index,
                                    is_first_in_group: *is_first_in_group,
                                    is_modified_pair: *is_modified_pair,
                                    h_scroll_x: self.modals.file_compare.h_scroll_x,
                                    lang,
                                    left_search_matches: &left_m,
                                    right_search_matches: &right_m,
                                    enable_line_actions: false,
                                };
                                paint_sbs_line_pair_with_options(
                                    ui,
                                    &self.palette,
                                    &mut self.caches.syntax_jobs,
                                    &mut self.modals.file_compare.split_ratio,
                                    &opts,
                                    left.as_ref(),
                                    right.as_ref(),
                                    &mut dummy_act,
                                );
                            }
                        }
                    }
                });
                crate::widgets::diff_overview_bar::DiffScrollMetrics::from_output(&out)
            },
        );
    }
}
