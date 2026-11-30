use cg_core::I18n;
use cg_diff::{DiffLineKind, SideBySideCell, SideBySideRow};
use eframe::egui::{self, Align, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2};

use super::changes_unified::render_diff_h_scrollbar;
use crate::app::CleverGitApp;
use crate::state::{DiffViewStyle, PendingConfirmAction, WorkspaceTile};
use crate::syntax::SyntaxLanguage;
use crate::theme::fonts::measure_text_width;
use crate::theme::palette::{diff_hidden_ctx_bg, dock_header_bg, panel_border_color};
use crate::theme::to_color32;
use crate::widgets::binary_preview::{BinaryPreviewScope, render_binary_pair_preview_scoped};
use crate::widgets::diff_search::render_diff_search_bar;
use crate::widgets::splitter::{
    measure_button_width, render_tile_header_grip, tile_header_chrome_w,
};
use crate::widgets::virtual_diff::{
    SbsLineRenderOptions, SbsPatchAction, paint_sbs_line_pair_with_options,
};
use crate::widgets::{apply_accessible_button, paint_clipped_text, paint_focus_ring};
use crate::worker::{LocalGitOp, MutationPostHint};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChangesHeaderMode {
    Full,
    CompactWithStats,
    CompactNoStats,
    CollapsedOptionsOnly,
}

fn compute_changes_header_layout(
    ui: &egui::Ui,
    avail_w: f32,
    stats_str: &str,
    tr: &'static I18n,
) -> (ChangesHeaderMode, f32) {
    let chrome_w = tile_header_chrome_w(ui);
    let title_font = FontId::new(12.0, FontFamily::Proportional);
    let min_title_w =
        (measure_text_width(ui, title_font, tr.panel_changes_short) + 18.0).clamp(52.0, 74.0);
    let right_budget = (avail_w - chrome_w - min_title_w).max(0.0);

    let spacing = 4.0;
    let mode_pair_w = measure_button_width(ui, tr.changes_unified, None)
        + measure_button_width(ui, tr.changes_side_by_side, None)
        + spacing;
    let opts_w = measure_button_width(ui, tr.changes_options, None);
    let full_opts_w = measure_button_width(ui, tr.changes_compact, None)
        + measure_button_width(ui, tr.changes_ignore_ws, None)
        + measure_button_width(ui, tr.changes_3way_btn, None)
        + measure_button_width(ui, tr.pr_ai_explain_diff, None)
        + 3.0 * spacing;
    let stats_w =
        measure_text_width(ui, FontId::new(11.0, FontFamily::Monospace), stats_str) + spacing + 4.0;

    let full_w = stats_w + mode_pair_w + spacing + full_opts_w;
    let compact_stats_w = stats_w + mode_pair_w + spacing + opts_w;
    let compact_nostats_w = mode_pair_w + spacing + opts_w;

    let (mode, chosen_right_w) = if full_w <= right_budget {
        (ChangesHeaderMode::Full, full_w)
    } else if compact_stats_w <= right_budget {
        (ChangesHeaderMode::CompactWithStats, compact_stats_w)
    } else if compact_nostats_w <= right_budget {
        (ChangesHeaderMode::CompactNoStats, compact_nostats_w)
    } else {
        (ChangesHeaderMode::CollapsedOptionsOnly, opts_w)
    };

    let title_max_w = (avail_w - chrome_w - chosen_right_w).max(24.0);
    (mode, title_max_w)
}

impl CleverGitApp {
    pub(crate) fn render_smartgit_changes_dock(&mut self, ui: &mut egui::Ui, height: f32) {
        let tr = self.config.i18n();
        let border_col = panel_border_color(&self.palette);
        let header_bg = dock_header_bg(&self.palette);
        let ctx = ui.ctx().clone();

        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_primary))
            .stroke(Stroke::new(1.0, border_col))
            .show(ui, |ui| {
                let w = ui.available_width();
                ui.set_min_width(w);
                ui.set_max_width(w);
                ui.set_min_height(height);
                ui.set_max_height(height);

                ui.vertical(|ui| {
                    let header_h = self.render_changes_dock_header(ui, &ctx, w, header_bg, tr);
                    let mut body_h = (height - header_h - 2.0).max(60.0);
                    let ai_h = self.render_changes_ai_explain_banner(ui, tr);
                    body_h = (body_h - ai_h).max(40.0);
                    if self.render_changes_binary_or_truncated(ui, &mut body_h, tr) {
                        return;
                    }
                    if self.selection.diff_search.open {
                        let bar_r = render_diff_search_bar(
                            ui,
                            &mut self.selection.diff_search,
                            &self.palette,
                            tr,
                        );
                        let _ = bar_r;
                        body_h = (body_h - 32.0).max(40.0);
                        self.sync_working_diff_search_matches();
                    }
                    if self
                        .selection
                        .current_diff
                        .as_ref()
                        .is_some_and(|d| d.hunks.is_empty() && self.selection.diff_ignore_ws)
                    {
                        self.render_ignore_ws_empty_banner(ui, tr);
                        body_h = (body_h - 24.0).max(40.0);
                    }
                    if self.selection.current_diff.is_some() {
                        let parity_h = self.render_changes_parity_strip(ui, &ctx, tr);
                        body_h = (body_h - parity_h).max(40.0);
                    }
                    if self.config.diff.diff_word_wrap && self.selection.current_diff.is_some() {
                        self.render_wrapped_diff_pane(ui, body_h);
                    } else if self.selection.diff_style == DiffViewStyle::Unified {
                        self.render_interactive_diff_pane(ui, body_h);
                    } else {
                        self.render_changes_dock_sbs_view(ui, &ctx, body_h, tr);
                    }
                });
            });
    }

    fn render_ignore_ws_empty_banner(&self, ui: &mut egui::Ui, tr: &'static I18n) {
        egui::Frame::NONE
            .fill(to_color32(self.palette.accent).gamma_multiply(0.14))
            .inner_margin(egui::Margin::symmetric(8, 3))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new(tr.diff_ignore_ws_empty)
                        .size(11.0)
                        .color(to_color32(self.palette.accent)),
                );
            });
    }

    fn render_changes_options_menu(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
        include_style_toggles: bool,
    ) {
        ui.menu_button(tr.changes_options, |ui| {
            if include_style_toggles {
                if ui
                    .selectable_label(
                        self.selection.diff_style == DiffViewStyle::Unified,
                        tr.changes_unified,
                    )
                    .clicked()
                {
                    self.selection.diff_style = DiffViewStyle::Unified;
                    self.mark_config_dirty(ctx);
                }
                if ui
                    .selectable_label(
                        self.selection.diff_style == DiffViewStyle::SideBySide,
                        tr.changes_side_by_side,
                    )
                    .clicked()
                {
                    self.selection.diff_style = DiffViewStyle::SideBySide;
                    self.mark_config_dirty(ctx);
                }
                ui.separator();
            }
            if ui
                .selectable_label(self.selection.diff_compact, tr.changes_compact)
                .clicked()
            {
                self.selection.diff_compact = !self.selection.diff_compact;
                self.selection.rebuild_sbs_cache();
                self.mark_config_dirty(ctx);
            }
            if ui
                .selectable_label(self.selection.diff_ignore_ws, tr.changes_ignore_ws)
                .clicked()
            {
                self.selection.diff_ignore_ws = !self.selection.diff_ignore_ws;
                self.request_recompute_active_diffs(ctx);
                self.mark_config_dirty(ctx);
            }
            let has_diff = self.selection.current_diff.is_some();
            if ui
                .add_enabled(
                    has_diff && !self.jobs.is_ai_busy(),
                    egui::Button::new(tr.pr_ai_explain_diff),
                )
                .clicked()
                && let Some(diff) = self.selection.current_diff.clone()
            {
                ui.close_menu();
                self.spawn_ai_explain_diff(ctx, diff);
            }
            if ui.button(tr.changes_3way_menu).clicked() {
                ui.close_menu();
                let sel = self.selection.selected_file_path.clone();
                self.open_conflict_solver_window(ctx, sel.as_deref());
            }
        });
    }

    fn render_changes_dock_header(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        avail_w: f32,
        header_bg: egui::Color32,
        tr: &'static I18n,
    ) -> f32 {
        let (file_name, eol_str, stats_str) = if let Some(diff) = &self.selection.current_diff {
            let short = diff.file_path.rsplit('/').next().unwrap_or(&diff.file_path).to_string();
            let stats = format!("-{}~{}+{}", diff.deletions, diff.modified_blocks, diff.additions);
            (short, diff.eol_label.clone(), stats)
        } else {
            ("-".to_string(), "Unix".to_string(), "0".to_string())
        };
        let cmp_mode = if self.selection.selected_file_staged {
            tr.changes_head_vs_index
        } else {
            tr.changes_index_vs_wt
        };

        let (mode, title_max_w) = compute_changes_header_layout(ui, avail_w, &stats_str, tr);
        let short_title = format!("{} — {file_name}", tr.panel_changes_short);

        let frame_resp = egui::Frame::NONE
            .fill(header_bg)
            .inner_margin(egui::Margin::symmetric(8, 3))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    render_tile_header_grip(
                        ui,
                        &mut self.layout_state,
                        &self.palette,
                        self.config.active_perspective,
                        WorkspaceTile::Changes,
                        &short_title,
                        title_max_w,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        self.render_changes_header_controls(
                            ui, ctx, tr, mode, &file_name, cmp_mode, &eol_str, &stats_str,
                        );
                    });
                });
            });
        frame_resp.response.rect.height()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_changes_header_controls(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
        mode: ChangesHeaderMode,
        file_name: &str,
        cmp_mode: &str,
        eol_str: &str,
        stats_str: &str,
    ) {
        match mode {
            ChangesHeaderMode::Full => {
                let three_way = ui.small_button(tr.changes_3way_btn);
                apply_accessible_button(&three_way, tr.changes_3way_menu, None, true);
                if three_way.has_focus() {
                    paint_focus_ring(ui, three_way.rect, CornerRadius::same(4), &self.palette);
                }
                if three_way.on_hover_text(tr.changes_3way_tip).clicked() {
                    let sel = self.selection.selected_file_path.clone();
                    self.open_conflict_solver_window(ctx, sel.as_deref());
                }

                let ai_ready = self.selection.current_diff.is_some() && !self.jobs.is_ai_busy();
                let ai_btn = ui.add_enabled(ai_ready, egui::Button::new(tr.pr_ai_explain_diff).small());
                if ai_btn.clicked()
                    && let Some(diff) = self.selection.current_diff.clone()
                {
                    self.spawn_ai_explain_diff(ctx, diff);
                }

                let ws_btn = ui.selectable_label(self.selection.diff_ignore_ws, tr.changes_ignore_ws);
                apply_accessible_button(
                    &ws_btn,
                    tr.changes_ignore_ws,
                    Some(self.selection.diff_ignore_ws),
                    true,
                );
                if ws_btn.has_focus() {
                    paint_focus_ring(ui, ws_btn.rect, CornerRadius::same(4), &self.palette);
                }
                if ws_btn.clicked() {
                    self.selection.diff_ignore_ws = !self.selection.diff_ignore_ws;
                    self.request_recompute_active_diffs(ctx);
                    self.mark_config_dirty(ctx);
                }

                let cmp_btn = ui.selectable_label(self.selection.diff_compact, tr.changes_compact);
                apply_accessible_button(
                    &cmp_btn,
                    tr.changes_compact,
                    Some(self.selection.diff_compact),
                    true,
                );
                if cmp_btn.has_focus() {
                    paint_focus_ring(ui, cmp_btn.rect, CornerRadius::same(4), &self.palette);
                }
                if cmp_btn.on_hover_text(tr.pref_diff_compact).clicked() {
                    self.selection.diff_compact = !self.selection.diff_compact;
                    self.selection.rebuild_sbs_cache();
                    self.mark_config_dirty(ctx);
                }
            }
            ChangesHeaderMode::CompactWithStats | ChangesHeaderMode::CompactNoStats => {
                self.render_changes_options_menu(ui, ctx, tr, false);
            }
            ChangesHeaderMode::CollapsedOptionsOnly => {
                self.render_changes_options_menu(ui, ctx, tr, true);
            }
        }

        if mode != ChangesHeaderMode::CollapsedOptionsOnly {
            let sbs_active = self.selection.diff_style == DiffViewStyle::SideBySide;
            let sbs_btn = ui.selectable_label(sbs_active, tr.changes_side_by_side);
            apply_accessible_button(&sbs_btn, tr.changes_side_by_side, Some(sbs_active), true);
            if sbs_btn.has_focus() {
                paint_focus_ring(ui, sbs_btn.rect, CornerRadius::same(4), &self.palette);
            }
            if sbs_btn.clicked() {
                self.selection.diff_style = DiffViewStyle::SideBySide;
                self.mark_config_dirty(ctx);
            }

            let uni_active = self.selection.diff_style == DiffViewStyle::Unified;
            let uni_btn = ui.selectable_label(uni_active, tr.changes_unified);
            apply_accessible_button(&uni_btn, tr.changes_unified, Some(uni_active), true);
            if uni_btn.has_focus() {
                paint_focus_ring(ui, uni_btn.rect, CornerRadius::same(4), &self.palette);
            }
            if uni_btn.clicked() {
                self.selection.diff_style = DiffViewStyle::Unified;
                self.mark_config_dirty(ctx);
            }
        }
        if matches!(
            mode,
            ChangesHeaderMode::Full | ChangesHeaderMode::CompactWithStats
        ) {
            ui.label(
                RichText::new(stats_str)
                    .monospace()
                    .size(11.0)
                    .color(to_color32(self.palette.text_muted)),
            )
            .on_hover_text(format!("{file_name} — {cmp_mode} (EOL: {eol_str})"));
        }
    }

    fn render_changes_binary_or_truncated(
        &mut self,
        ui: &mut egui::Ui,
        body_h: &mut f32,
        tr: &'static I18n,
    ) -> bool {
        let Some(meta) = self.selection.current_diff_meta.clone() else {
            return false;
        };
        if crate::widgets::binary_preview::render_svg_preview_or_fallthrough(
            ui,
            &meta,
            &mut self.caches.binary_textures,
            self.caches.diff_generation,
            BinaryPreviewScope::WorkingTree,
            "wt_svg_text_toggle",
            &self.palette,
            tr,
        ) {
            return true;
        }
        if meta.any_binary() {
            if let Some(preview) = meta.binary_preview {
                render_binary_pair_preview_scoped(
                    ui,
                    &preview,
                    &mut self.caches.binary_textures,
                    self.caches.diff_generation,
                    BinaryPreviewScope::WorkingTree,
                    &self.palette,
                    tr,
                );
                return true;
            }
            ui.centered_and_justified(|ui| {
                egui::Frame::NONE
                    .fill(to_color32(self.palette.bg_secondary))
                    .inner_margin(egui::Margin::same(14))
                    .corner_radius(CornerRadius::same(4))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new(tr.diff_binary_title).strong().size(13.0));
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!(
                                    "{}: {} B -> {} B",
                                    tr.diff_binary_sizes, meta.old_byte_len, meta.new_byte_len
                                ))
                                .monospace()
                                .size(11.5)
                                .color(to_color32(self.palette.text_muted)),
                            );
                            ui.add_space(2.0);
                            ui.label(
                                RichText::new(tr.diff_no_preview_available)
                                    .size(11.5)
                                    .color(to_color32(self.palette.text_muted)),
                            );
                        });
                    });
            });
            return true;
        }
        if meta.any_truncated() {
            egui::Frame::NONE
                .fill(to_color32(self.palette.wt_index_modified).gamma_multiply(0.18))
                .inner_margin(egui::Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(tr.diff_truncated_notice)
                            .size(11.0)
                            .color(to_color32(self.palette.wt_index_modified)),
                    );
                });
            *body_h = (*body_h - 22.0).max(40.0);
        }
        false
    }

    fn render_changes_dock_sbs_view(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        body_h: f32,
        tr: &'static I18n,
    ) {
        let Some(file_path) = self
            .selection
            .current_diff
            .as_ref()
            .map(|d| d.file_path.clone())
        else {
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new(tr.changes_select_file_sbs)
                        .color(to_color32(self.palette.text_muted)),
                );
            });
            return;
        };

        let lang = SyntaxLanguage::from_path(&file_path);
        let sbs_rows = std::sync::Arc::clone(&self.selection.cached_sbs_rows);
        let mut toggle_block: Option<usize> = None;
        let mut pending_action: Option<SbsPatchAction> = None;
        let prev_ratio = self.layout_state.diff_sbs_split_ratio;
        let avail_w = ui.available_width().max(240.0);
        let side_pane_w = ((avail_w - 38.0) * 0.5 - 54.0).max(80.0);
        let max_h_scroll = (self.selection.max_sbs_code_width - side_pane_w).max(0.0);
        self.selection.diff_h_scroll_x = self.selection.diff_h_scroll_x.clamp(0.0, max_h_scroll);
        let h_bar_h = if max_h_scroll > 0.5 { 14.0 } else { 0.0 };
        let scroll_h = (body_h - h_bar_h).max(40.0);

        let canvas_rect = ui.available_rect_before_wrap();
        let hover_delta = ui.input(|i| {
            if i.pointer.hover_pos().is_some_and(|p| canvas_rect.contains(p)) {
                let dx = i.smooth_scroll_delta.x;
                let shift_dy = if i.modifiers.shift { i.smooth_scroll_delta.y } else { 0.0 };
                dx + shift_dy
            } else {
                0.0
            }
        });
        if max_h_scroll > 0.5 && hover_delta.abs() > 0.01 {
            self.selection.diff_h_scroll_x =
                (self.selection.diff_h_scroll_x - hover_delta).clamp(0.0, max_h_scroll);
        }

        let mut scroll_area = egui::ScrollArea::vertical()
            .id_salt("sbs_changes_scroll")
            .max_height(scroll_h)
            .auto_shrink([false, false]);
        if self.selection.diff_search.scroll_to_active {
            self.selection.diff_search.scroll_to_active = false;
            if let Some(m) = self.selection.diff_search.active_match() {
                let target_y = ((m.row_idx as f32) * 19.0 - scroll_h * 0.35).max(0.0);
                scroll_area = scroll_area.vertical_scroll_offset(target_y);
            }
        }

        if sbs_rows.is_empty() {
            self.render_sbs_fallback_preview(ui, scroll_area, lang, &mut pending_action);
        } else {
            self.render_sbs_diff_rows(
                ui,
                scroll_area,
                &sbs_rows,
                lang,
                tr,
                &mut toggle_block,
                &mut pending_action,
            );
        }

        if max_h_scroll > 0.5 {
            render_diff_h_scrollbar(
                ui,
                avail_w,
                &mut self.selection.diff_h_scroll_x,
                max_h_scroll,
                &self.palette,
            );
        }
        if (self.layout_state.diff_sbs_split_ratio - prev_ratio).abs() > 0.001 {
            self.mark_config_dirty(ctx);
        }
        if let Some(id) = toggle_block {
            self.selection.expanded_diff_blocks.insert(id);
            self.selection.rebuild_sbs_cache();
        }
        self.apply_sbs_patch_action(ctx, pending_action, tr);
    }

    fn render_sbs_fallback_preview(
        &mut self,
        ui: &mut egui::Ui,
        scroll_area: egui::ScrollArea,
        lang: SyntaxLanguage,
        pending_action: &mut Option<SbsPatchAction>,
    ) {
        let preview_len = self
            .selection
            .current_diff
            .as_ref()
            .map(|d| d.new_lines_full.len())
            .unwrap_or(0);
        scroll_area.show_rows(ui, 19.0, preview_len, |ui, row_range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for idx in row_range {
                let line = self
                    .selection
                    .current_diff
                    .as_ref()
                    .and_then(|d| d.new_lines_full.get(idx))
                    .cloned()
                    .unwrap_or_default();
                let cell = SideBySideCell {
                    lineno: idx + 1,
                    text: line.clone(),
                    kind: DiffLineKind::Context,
                    line_idx_in_hunk: 0,
                    segments: vec![(line, false)],
                    moved_group_id: None,
                };
                let left_matches = if self.selection.diff_search.open {
                    self.selection.diff_search.matches_for_row(idx, 0)
                } else {
                    Vec::new()
                };
                let opts = SbsLineRenderOptions {
                    selected_file_staged: self.selection.selected_file_staged,
                    hunk_index: 0,
                    is_first_in_group: false,
                    is_modified_pair: false,
                    h_scroll_x: self.selection.diff_h_scroll_x,
                    lang,
                    left_search_matches: &left_matches,
                    right_search_matches: &left_matches,
                    enable_line_actions: false,
                };
                paint_sbs_line_pair_with_options(
                    ui,
                    &self.palette,
                    &mut self.caches.syntax_jobs,
                    &mut self.layout_state.diff_sbs_split_ratio,
                    &opts,
                    Some(&cell),
                    Some(&cell),
                    pending_action,
                );
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn render_sbs_diff_rows(
        &mut self,
        ui: &mut egui::Ui,
        scroll_area: egui::ScrollArea,
        sbs_rows: &[SideBySideRow],
        lang: SyntaxLanguage,
        tr: &'static I18n,
        toggle_block: &mut Option<usize>,
        pending_action: &mut Option<SbsPatchAction>,
    ) {
        scroll_area.show_rows(ui, 19.0, sbs_rows.len(), |ui, row_range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for r_idx in row_range {
                match &sbs_rows[r_idx] {
                    SideBySideRow::HiddenContext { block_id, count, .. } => {
                        let (rect, resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 19.0),
                            Sense::click(),
                        );
                        ui.painter().rect_filled(
                            rect,
                            CornerRadius::ZERO,
                            diff_hidden_ctx_bg(&self.palette),
                        );
                        let mid_x = rect.left() + rect.width() * self.layout_state.diff_sbs_split_ratio;
                        let label = format!("... {count} {} ...", tr.changes_lines_hidden_prefix);
                        paint_clipped_text(
                            ui,
                            Rect::from_min_max(rect.min, Pos2::new(mid_x - 20.0, rect.bottom())),
                            Pos2::new(rect.left() + 42.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            &label,
                            FontId::new(11.5, FontFamily::Monospace),
                            to_color32(self.palette.text_muted),
                        );
                        paint_clipped_text(
                            ui,
                            Rect::from_min_max(Pos2::new(mid_x + 20.0, rect.top()), rect.max),
                            Pos2::new(mid_x + 42.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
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
                        let left_m = if self.selection.diff_search.open {
                            self.selection.diff_search.matches_for_row(r_idx, 0)
                        } else {
                            Vec::new()
                        };
                        let right_m = if self.selection.diff_search.open {
                            self.selection.diff_search.matches_for_row(r_idx, 1)
                        } else {
                            Vec::new()
                        };
                        let opts = SbsLineRenderOptions {
                            selected_file_staged: self.selection.selected_file_staged,
                            hunk_index: *hunk_index,
                            is_first_in_group: *is_first_in_group,
                            is_modified_pair: *is_modified_pair,
                            h_scroll_x: self.selection.diff_h_scroll_x,
                            lang,
                            left_search_matches: &left_m,
                            right_search_matches: &right_m,
                            enable_line_actions: true,
                        };
                        paint_sbs_line_pair_with_options(
                            ui,
                            &self.palette,
                            &mut self.caches.syntax_jobs,
                            &mut self.layout_state.diff_sbs_split_ratio,
                            &opts,
                            left.as_ref(),
                            right.as_ref(),
                            pending_action,
                        );
                    }
                }
            }
        });
    }

    fn apply_sbs_patch_action(
        &mut self,
        ctx: &egui::Context,
        action: Option<SbsPatchAction>,
        tr: &'static I18n,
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
                    d.build_single_line_patch_with_direction(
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
}
