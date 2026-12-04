use cg_core::ThemePalette;
use cg_diff::{DiffLineKind, SideBySideRow};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, RichText, Sense,
    Vec2,
};

use crate::app::CleverGitApp;
use crate::state::DiffViewStyle;
use crate::state::PendingConfirmAction;
use crate::state::caches::{UnifiedDiffRow, stable_hash};
use crate::syntax::guides::paint_indent_guides;
use crate::syntax::{SyntaxLanguage, syntax_highlight_line_job_with_matches};
use crate::theme::palette::transparent;
use crate::theme::to_color32;
use crate::widgets::diff_search::{DiffSearchMatch, find_match_byte_ranges};
use crate::widgets::virtual_diff::SbsPatchAction;
use crate::widgets::{apply_accessible_button, paint_focus_ring};
use crate::worker::{LocalGitOp, MutationPostHint};

impl CleverGitApp {
    pub(crate) fn sync_working_diff_search_matches(&mut self) {
        if !self.selection.diff_search.open {
            return;
        }
        let diff_gen = self.caches.diff_generation;
        if self.selection.diff_style == DiffViewStyle::Unified {
            self.caches
                .unified_diff_rows
                .ensure_updated(self.selection.current_diff.as_ref(), diff_gen);
        }
        let key = stable_hash(&(
            diff_gen,
            self.selection.diff_style as u8,
            &self.selection.diff_search.query,
            self.selection.diff_search.case_sensitive,
            self.selection.cached_sbs_rows.len(),
        ));
        if self.selection.diff_search.last_key == key {
            return;
        }

        let query = self.selection.diff_search.query.as_str();
        let cs = self.selection.diff_search.case_sensitive;
        let mut matches = Vec::new();
        if !query.is_empty() {
            if self.selection.diff_style == DiffViewStyle::Unified {
                if let Some(doc) = self.selection.current_diff.as_ref() {
                    for (r_idx, row) in self.caches.unified_diff_rows.rows.iter().enumerate() {
                        if let UnifiedDiffRow::Line { hunk_idx, line_idx } = *row
                            && let Some(line) =
                                doc.hunks.get(hunk_idx).and_then(|h| h.lines.get(line_idx))
                        {
                            for (s, e) in find_match_byte_ranges(&line.text, query, cs) {
                                matches.push(DiffSearchMatch {
                                    row_idx: r_idx,
                                    side: 0,
                                    byte_start: s,
                                    byte_end: e,
                                });
                            }
                        }
                    }
                }
            } else if !self.selection.cached_sbs_rows.is_empty() {
                for (r_idx, row) in self.selection.cached_sbs_rows.iter().enumerate() {
                    if let SideBySideRow::LinePair { left, right, .. } = row {
                        if let Some(lc) = left {
                            for (s, e) in find_match_byte_ranges(&lc.text, query, cs) {
                                matches.push(DiffSearchMatch {
                                    row_idx: r_idx,
                                    side: 0,
                                    byte_start: s,
                                    byte_end: e,
                                });
                            }
                        }
                        if let Some(rc) = right {
                            for (s, e) in find_match_byte_ranges(&rc.text, query, cs) {
                                matches.push(DiffSearchMatch {
                                    row_idx: r_idx,
                                    side: 1,
                                    byte_start: s,
                                    byte_end: e,
                                });
                            }
                        }
                    }
                }
            } else if let Some(doc) = self.selection.current_diff.as_ref() {
                for (r_idx, line) in doc.new_lines_full.iter().enumerate() {
                    for (s, e) in find_match_byte_ranges(line, query, cs) {
                        matches.push(DiffSearchMatch {
                            row_idx: r_idx,
                            side: 0,
                            byte_start: s,
                            byte_end: e,
                        });
                    }
                }
            }
        }
        self.selection.diff_search.set_matches(key, matches);
    }

    pub(crate) fn render_changes_ai_explain_banner(
        &mut self,
        ui: &mut egui::Ui,
        tr: &'static cg_core::I18n,
    ) -> f32 {
        let mut h = 0.0f32;
        if let Some(err) = self.selection.ai_diff_error.clone() {
            let rose = to_color32(self.palette.accent_rose);
            let mut dismiss = false;
            let resp = egui::Frame::NONE
                .fill(rose.gamma_multiply(0.15))
                .stroke(egui::Stroke::new(1.0, rose))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let first_line = err.lines().next().unwrap_or(&err);
                        ui.add(
                            egui::Label::new(
                                RichText::new(first_line).strong().size(11.0).color(rose),
                            )
                            .truncate(),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button(tr.status_dismiss).clicked() {
                                dismiss = true;
                            }
                        });
                    });
                    if err.contains('\n') {
                        egui::ScrollArea::vertical()
                            .id_salt("ai_diff_err_scroll")
                            .max_height(64.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.label(RichText::new(&err).monospace().size(10.5).color(rose));
                            });
                    }
                });
            if dismiss {
                self.selection.ai_diff_error = None;
            }
            h += resp.response.rect.height() + 2.0;
        }
        if let Some((path, expl)) = self.selection.ai_diff_explanation.clone()
            && self.selection.selected_file_path.as_deref() == Some(path.as_str())
        {
            let indigo = to_color32(self.palette.accent_indigo);
            let mut dismiss = false;
            let mut popout = false;
            let resp = egui::Frame::NONE
                .fill(indigo.gamma_multiply(0.12))
                .stroke(egui::Stroke::new(1.0, indigo))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{} — {path}", tr.ai_diff_explain_title))
                                .strong()
                                .size(11.5)
                                .color(indigo),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button(tr.status_dismiss).clicked() {
                                dismiss = true;
                            }
                            if ui.small_button("Popup").clicked() {
                                popout = true;
                            }
                        });
                    });
                    egui::ScrollArea::vertical()
                        .id_salt("ai_diff_expl_scroll")
                        .max_height(104.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            crate::widgets::markdown::render_markdown(
                                ui,
                                &expl,
                                11.5,
                                &self.palette,
                            );
                        });
                });
            if popout {
                self.parity.custom_ai_result_title =
                    format!("{} — {path}", tr.ai_diff_explain_title);
                self.parity.custom_ai_result_body = expl;
                self.parity.custom_ai_result_raw_mode = false;
                self.parity.custom_ai_result_allow_commit_use = false;
                self.parity.custom_ai_result_open = true;
            }
            if dismiss {
                self.selection.ai_diff_explanation = None;
            }
            h += resp.response.rect.height() + 2.0;
        }
        h
    }

    pub(crate) fn render_interactive_diff_pane(&mut self, ui: &mut egui::Ui, max_height: f32) {
        let tr = self.config.i18n();
        if self.selection.current_diff.is_none() {
            ui.label(
                RichText::new(tr.changes_select_file_unified)
                    .color(to_color32(self.palette.text_muted)),
            );
            return;
        }
        let ctx = ui.ctx().clone();
        let diff_gen = self.caches.diff_generation;
        self.caches
            .unified_diff_rows
            .ensure_updated(self.selection.current_diff.as_ref(), diff_gen);
        let row_count = self.caches.unified_diff_rows.rows.len();
        let max_line_w = self.caches.unified_diff_rows.max_line_w;
        let dark = self.config.dark_mode;
        let editor_bg = to_color32(self.palette.bg_code);
        let font = FontId::new(12.0, FontFamily::Monospace);
        let lang = self
            .selection
            .current_diff
            .as_ref()
            .map(|d| SyntaxLanguage::from_path(&d.file_path))
            .unwrap_or(SyntaxLanguage::Auto);
        let mut pending_patch: Option<(String, bool, bool)> = None;

        let avail_w = ui.available_width().max(160.0);
        let markers = crate::widgets::diff_overview_bar::build_unified_overview_markers(
            &self.caches.unified_diff_rows.rows,
            self.selection.current_diff.as_ref(),
        );
        let palette_copy = self.palette.clone();
        let mut scroll_area = egui::ScrollArea::both()
            .id_salt("interactive_unified_diff_scroll")
            .max_height(max_height)
            .auto_shrink([false, false]);
        if self.selection.diff_search.scroll_to_active {
            self.selection.diff_search.scroll_to_active = false;
            if let Some(m) = self.selection.diff_search.active_match() {
                let target_y = ((m.row_idx as f32) * 20.0 - max_height * 0.35).max(0.0);
                scroll_area = scroll_area.vertical_scroll_offset(target_y);
            }
        }

        crate::widgets::diff_overview_bar::with_diff_overview_bar(
            ui,
            "wt_unified_ov",
            scroll_area,
            avail_w,
            max_height,
            20.0,
            row_count,
            &markers,
            &palette_copy,
            |ui, sa| {
                let out = sa.show_rows(ui, 20.0, row_count, |ui, row_range| {
                    ui.set_min_width(max_line_w);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for r_idx in row_range {
                        match self.caches.unified_diff_rows.rows[r_idx] {
                            UnifiedDiffRow::HunkHeader { hunk_idx } => {
                                ui.push_id(("unified_hunk_hdr", hunk_idx), |ui| {
                                    self.paint_unified_hunk_header(
                                        ui,
                                        hunk_idx,
                                        &mut pending_patch,
                                    );
                                });
                            }
                            UnifiedDiffRow::Line { hunk_idx, line_idx } => {
                                self.paint_unified_diff_line(
                                    ui,
                                    r_idx,
                                    hunk_idx,
                                    line_idx,
                                    dark,
                                    editor_bg,
                                    &font,
                                    lang,
                                    &mut pending_patch,
                                );
                            }
                        }
                    }
                });
                crate::widgets::diff_overview_bar::DiffScrollMetrics::from_output(&out)
            },
        );
        let uni_pane_id = egui::Id::new("wt_unified_sel");
        let rows_ref = &self.caches.unified_diff_rows.rows;
        let diff_ref = self.selection.current_diff.as_ref();
        crate::widgets::diff_text_selection::finalize_pane_selection_shortcuts(
            &ctx,
            uni_pane_id,
            row_count,
            |idx| match *rows_ref.get(idx)? {
                UnifiedDiffRow::Line { hunk_idx, line_idx } => diff_ref?
                    .hunks
                    .get(hunk_idx)?
                    .lines
                    .get(line_idx)
                    .map(|l| l.text.as_str()),
                UnifiedDiffRow::HunkHeader { hunk_idx } => {
                    diff_ref?.hunks.get(hunk_idx).map(|h| h.header.as_str())
                }
            },
        );

        self.apply_unified_patch_action(&ctx, pending_patch);
    }

    pub(super) fn apply_sbs_patch_action(
        &mut self,
        ctx: &egui::Context,
        action: Option<SbsPatchAction>,
        tr: &'static cg_core::I18n,
    ) {
        let Some(act) = action else {
            return;
        };
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        let (patch_opt, reverse_index, discard_wt, lbl) = match act {
            SbsPatchAction::Hunk {
                hunk_index,
                reverse,
                discard_wt,
            } => (
                self.selection
                    .current_diff
                    .as_ref()
                    .and_then(|d| d.build_hunk_patch_with_direction(hunk_index, reverse || discard_wt)),
                reverse,
                discard_wt,
                if reverse {
                    tr.changes_unstage_hunk_btn
                } else {
                    tr.changes_stage_hunk_btn
                },
            ),
            SbsPatchAction::SingleLine {
                hunk_index,
                line_idx_in_hunk,
                reverse,
                discard_wt,
            } => (
                self.selection.current_diff.as_ref().and_then(|d| {
                    d.build_smart_line_patch_with_direction(
                        hunk_index,
                        line_idx_in_hunk,
                        reverse || discard_wt,
                    )
                }),
                reverse,
                discard_wt,
                if reverse {
                    tr.changes_unstage_line
                } else {
                    tr.changes_stage_line
                },
            ),
        };
        let Some(patch) = patch_opt else {
            return;
        };
        if discard_wt {
            let path = self.selection.selected_file_path.clone().unwrap_or_default();
            self.request_confirmation(PendingConfirmAction::DiscardPatch { repo, path, patch });
        } else {
            self.dispatch_local_git_action(
                ctx,
                LocalGitOp::ApplyPatchToIndex {
                    repo,
                    patch,
                    reverse: reverse_index,
                },
                lbl,
                lbl.to_string(),
                MutationPostHint::None,
            );
        }
    }

    pub(crate) fn apply_unified_patch_action(
        &mut self,
        ctx: &egui::Context,
        pending_patch: Option<(String, bool, bool)>,
    ) {
        let tr = self.config.i18n();
        if let Some((patch, reverse_index, discard_wt)) = pending_patch
            && let Some(repo) = self.config.active_repo_path.clone()
        {
            if discard_wt {
                let path = self.selection.selected_file_path.clone().unwrap_or_default();
                self.request_confirmation(PendingConfirmAction::DiscardPatch { repo, path, patch });
            } else {
                let lbl = if reverse_index {
                    tr.changes_unstage_hunk_btn
                } else {
                    tr.changes_stage_hunk_btn
                };
                self.dispatch_local_git_action(
                    ctx,
                    LocalGitOp::ApplyPatchToIndex {
                        repo,
                        patch,
                        reverse: reverse_index,
                    },
                    lbl,
                    lbl.to_string(),
                    MutationPostHint::None,
                );
            }
        }
    }

    pub(crate) fn paint_unified_hunk_header(
        &self,
        ui: &mut egui::Ui,
        hunk_idx: usize,
        pending_patch: &mut Option<(String, bool, bool)>,
    ) {
        let tr = self.config.i18n();
        let Some(diff_doc) = self.selection.current_diff.as_ref() else {
            return;
        };
        let Some(hunk) = diff_doc.hunks.get(hunk_idx) else {
            return;
        };
        let staged = self.selection.selected_file_staged;
        let patch_opt = diff_doc.build_hunk_patch_with_direction(hunk_idx, staged);
        let discard_opt = diff_doc.build_hunk_patch_with_direction(hunk_idx, true);
        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_secondary))
            .inner_margin(egui::Margin::symmetric(8, 2))
            .show(ui, |ui| {
                ui.set_min_height(20.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(&hunk.header)
                            .monospace()
                            .strong()
                            .color(to_color32(self.palette.accent)),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !staged {
                            let disc_btn = ui.small_button(tr.changes_discard_hunk_btn);
                            apply_accessible_button(&disc_btn, tr.changes_discard_hunk_btn, None, discard_opt.is_some());
                            if disc_btn.has_focus() {
                                paint_focus_ring(ui, disc_btn.rect, CornerRadius::same(4), &self.palette);
                            }
                            if disc_btn.clicked() && let Some(p) = discard_opt {
                                *pending_patch = Some((p, false, true));
                            }
                            let stage_btn = ui.small_button(tr.changes_stage_hunk_btn);
                            apply_accessible_button(&stage_btn, tr.changes_stage_hunk, None, patch_opt.is_some());
                            if stage_btn.has_focus() {
                                paint_focus_ring(ui, stage_btn.rect, CornerRadius::same(4), &self.palette);
                            }
                            if stage_btn.clicked() && let Some(p) = patch_opt {
                                *pending_patch = Some((p, false, false));
                            }
                        } else {
                            let unstage_btn = ui.small_button(tr.changes_unstage_hunk_btn);
                            apply_accessible_button(&unstage_btn, tr.changes_unstage_hunk_btn, None, patch_opt.is_some());
                            if unstage_btn.has_focus() {
                                paint_focus_ring(ui, unstage_btn.rect, CornerRadius::same(4), &self.palette);
                            }
                            if unstage_btn.clicked() && let Some(p) = patch_opt {
                                *pending_patch = Some((p, true, false));
                            }
                        }
                    });
                });
            });
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_unified_diff_line(
        &mut self,
        ui: &mut egui::Ui,
        r_idx: usize,
        hunk_idx: usize,
        line_idx: usize,
        dark: bool,
        editor_bg: Color32,
        font: &FontId,
        lang: SyntaxLanguage,
        pending_patch: &mut Option<(String, bool, bool)>,
    ) {
        let tr = self.config.i18n();
        let Some(diff_doc) = self.selection.current_diff.as_ref() else {
            return;
        };
        let Some(line) = diff_doc.hunks.get(hunk_idx).and_then(|h| h.lines.get(line_idx)) else {
            return;
        };
        let staged = self.selection.selected_file_staged;
        let patch_opt = if line.kind != DiffLineKind::Context {
            diff_doc.build_smart_line_patch_with_direction(hunk_idx, line_idx, staged)
        } else {
            None
        };
        let discard_line_opt = if line.kind != DiffLineKind::Context && !staged {
            diff_doc.build_smart_line_patch_with_direction(hunk_idx, line_idx, true)
        } else {
            None
        };
        let (old_lineno, new_lineno, kind, text) =
            (line.old_lineno, line.new_lineno, line.kind, line.text.clone());
        let (bg, pfx_col, prefix) = match kind {
            DiffLineKind::Context => (editor_bg, to_color32(self.palette.text_muted), ' '),
            DiffLineKind::Addition => (
                to_color32(self.palette.diff_add_bg),
                to_color32(self.palette.diff_add_fg),
                '+',
            ),
            DiffLineKind::Deletion => (
                to_color32(self.palette.diff_del_bg),
                to_color32(self.palette.diff_del_fg),
                '-',
            ),
        };
        let search_matches = if self.selection.diff_search.open {
            self.selection.diff_search.matches_for_row(r_idx, 0)
        } else {
            Vec::new()
        };
        let emphasis_hash = stable_hash(&search_matches);
        let job_arc = self.caches.syntax_jobs.get_or_build_for_lang(
            &text,
            new_lineno.or(old_lineno).unwrap_or(r_idx),
            lang,
            dark,
            font,
            emphasis_hash,
            || {
                syntax_highlight_line_job_with_matches(
                    &text,
                    lang,
                    font.clone(),
                    &self.palette,
                    None,
                    &search_matches,
                )
            },
        );
        egui::Frame::NONE.fill(bg).show(ui, |ui| {
            ui.set_min_height(20.0);
            ui.horizontal(|ui| {
                self.paint_unified_line_gutter(
                    ui,
                    old_lineno,
                    new_lineno,
                    kind,
                    staged,
                    patch_opt,
                    discard_line_opt,
                    prefix,
                    pfx_col,
                    tr,
                    pending_patch,
                );
                let galley = ui.fonts(|f| f.layout_job((*job_arc).clone()));
                let code_w = galley.size().x.max(ui.available_width().max(24.0));
                let (code_rect, _) = ui.allocate_exact_size(Vec2::new(code_w, 20.0), Sense::hover());
                let galley_pos = Pos2::new(
                    code_rect.left(),
                    code_rect.center().y - galley.size().y * 0.5,
                );
                let pane_id = egui::Id::new("wt_unified_sel");
                let (cell_resp, _) =
                    crate::widgets::diff_text_selection::interact_and_paint_cell_selection(
                        ui,
                        &self.palette,
                        pane_id,
                        r_idx,
                        code_rect,
                        galley_pos,
                        &galley,
                        &text,
                    );
                let safe_clip = code_rect.intersect(ui.clip_rect());
                let code_painter = ui.painter_at(safe_clip);
                paint_indent_guides(
                    &code_painter,
                    code_rect.left(),
                    code_rect.top(),
                    code_rect.bottom(),
                    &text,
                    font.size * 0.60,
                    &self.palette,
                );
                code_painter.galley(galley_pos, galley, to_color32(self.palette.text_primary));
                cell_resp.context_menu(|ui| {
                    crate::widgets::diff_text_selection::render_pane_copy_menu_items(
                        ui, pane_id, &text, tr,
                    );
                });
            });
        });
        let _ = transparent();
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_unified_line_gutter(
        &self,
        ui: &mut egui::Ui,
        old_lineno: Option<usize>,
        new_lineno: Option<usize>,
        kind: DiffLineKind,
        staged: bool,
        patch_opt: Option<String>,
        discard_line_opt: Option<String>,
        prefix: char,
        pfx_col: Color32,
        tr: &'static cg_core::I18n,
        pending_patch: &mut Option<(String, bool, bool)>,
    ) {
        let old_s = old_lineno
            .map(|n| format!("{n:>4}"))
            .unwrap_or_else(|| "    ".to_string());
        let new_s = new_lineno
            .map(|n| format!("{n:>4}"))
            .unwrap_or_else(|| "    ".to_string());
        ui.add(
            egui::Label::new(
                RichText::new(format!("{old_s} {new_s}"))
                    .monospace()
                    .size(11.5)
                    .color(to_color32(self.palette.text_muted)),
            )
            .selectable(false),
        );
        if kind != DiffLineKind::Context {
            let btn_lbl = if staged { "-L" } else { "+L" };
            let acc_lbl = if staged {
                tr.changes_unstage_line
            } else {
                tr.changes_stage_line
            };
            let line_btn = ui.small_button(btn_lbl);
            apply_accessible_button(&line_btn, acc_lbl, None, patch_opt.is_some());
            if line_btn.has_focus() {
                paint_focus_ring(ui, line_btn.rect, CornerRadius::same(3), &self.palette);
            }
            if line_btn.on_hover_text(acc_lbl).clicked() && let Some(p) = patch_opt {
                *pending_patch = Some((p, staged, false));
            }
            if !staged {
                let disc_btn = ui.small_button("xL");
                apply_accessible_button(
                    &disc_btn,
                    tr.changes_discard_line,
                    None,
                    discard_line_opt.is_some(),
                );
                if disc_btn.has_focus() {
                    paint_focus_ring(ui, disc_btn.rect, CornerRadius::same(3), &self.palette);
                }
                if disc_btn.on_hover_text(tr.changes_discard_line).clicked()
                    && let Some(p) = discard_line_opt
                {
                    *pending_patch = Some((p, false, true));
                }
            }
        } else {
            ui.add_space(if staged { 24.0 } else { 46.0 });
        }
        ui.add(
            egui::Label::new(
                RichText::new(prefix.to_string())
                    .monospace()
                    .strong()
                    .size(12.0)
                    .color(pfx_col),
            )
            .selectable(false),
        );
    }
}

pub(crate) fn render_diff_h_scrollbar(
    ui: &mut egui::Ui,
    total_w: f32,
    h_scroll_x: &mut f32,
    max_h_scroll: f32,
    palette: &ThemePalette,
) {
    let (track_r, resp) = ui.allocate_exact_size(Vec2::new(total_w, 12.0), Sense::click_and_drag());
    ui.painter()
        .rect_filled(track_r, CornerRadius::same(3), to_color32(palette.bg_recessed));
    let view_frac = (total_w / (total_w + max_h_scroll)).clamp(0.12, 1.0);
    let thumb_w = (track_r.width() * view_frac).max(28.0);
    let travel = (track_r.width() - thumb_w).max(1.0);
    let frac = (*h_scroll_x / max_h_scroll).clamp(0.0, 1.0);
    let thumb_x = track_r.left() + frac * travel;
    let thumb_r = Rect::from_min_size(Pos2::new(thumb_x, track_r.top() + 2.0), Vec2::new(thumb_w, 8.0));
    let thumb_col = if resp.hovered() || resp.dragged() {
        to_color32(palette.accent)
    } else {
        to_color32(palette.text_muted).gamma_multiply(0.55)
    };
    ui.painter().rect_filled(thumb_r, CornerRadius::same(4), thumb_col);
    if resp.dragged() {
        let dx = resp.drag_delta().x;
        *h_scroll_x = (*h_scroll_x + (dx / travel) * max_h_scroll).clamp(0.0, max_h_scroll);
    } else if resp.clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let target_frac = ((pos.x - track_r.left() - thumb_w * 0.5) / travel).clamp(0.0, 1.0);
        *h_scroll_x = target_frac * max_h_scroll;
    }
}
