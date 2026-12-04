use cg_core::{I18n, ThemePalette};
use cg_diff::{ConflictChoice, ConflictLineStyle, ConflictPaneLine, ThreeWayPaneProjection};
use eframe::egui::{
    self, CornerRadius, FontFamily, FontId, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2,
};

use super::ribbons::paint_conflict_header_box;
use crate::app::CleverGitApp;
use crate::state::ConflictSolverState;
use crate::state::caches::CgUiCaches;
use crate::syntax::{
    SyntaxLanguage, syntax_highlight_layout_job_for_lang, syntax_highlight_line_job_with_matches,
};
use crate::theme::palette::{conflict_colors, conflict_marker_bg, dock_header_bg, panel_border_color};
use crate::theme::to_color32;
use crate::widgets::diff_search::DiffSearchState;
use crate::widgets::{apply_accessible_button, paint_clipped_text, paint_focus_ring};

impl CleverGitApp {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_conflict_header_row(
        &mut self,
        ui: &mut egui::Ui,
        total_w: f32,
        pane_w: f32,
        gutter_w: f32,
        is_merge_below: bool,
        show_left: bool,
        show_right: bool,
        tr: &'static I18n,
    ) {
        let (hdr_row_rect, hdr_resp) =
            ui.allocate_exact_size(Vec2::new(total_w, 24.0), Sense::hover());
        if !self.conflict.conflict_doc.file_path.is_empty() {
            hdr_resp.on_hover_text(&self.conflict.conflict_doc.file_path);
        }
        let cc = conflict_colors(&self.palette);
        let mut hx = hdr_row_rect.left();
        let center_title = format!(
            "{} — {}",
            tr.cs_merged_result, self.conflict.conflict_doc.center_header
        );

        if is_merge_below {
            let r_l = Rect::from_min_size(Pos2::new(hx, hdr_row_rect.top()), Vec2::new(pane_w, 24.0));
            paint_conflict_header_box(
                &self.palette,
                ui,
                r_l,
                &self.conflict.conflict_doc.ours_header,
                cc.ours_border,
            );
            hx += pane_w + gutter_w;
            let r_r = Rect::from_min_size(
                Pos2::new(hx, hdr_row_rect.top()),
                Vec2::new((hdr_row_rect.right() - hx).max(pane_w), 24.0),
            );
            paint_conflict_header_box(
                &self.palette,
                ui,
                r_r,
                &self.conflict.conflict_doc.theirs_header,
                cc.theirs_border,
            );
            return;
        }
        if show_left {
            let r = Rect::from_min_size(Pos2::new(hx, hdr_row_rect.top()), Vec2::new(pane_w, 24.0));
            paint_conflict_header_box(
                &self.palette,
                ui,
                r,
                &self.conflict.conflict_doc.ours_header,
                cc.ours_border,
            );
            hx += pane_w + gutter_w;
        }
        {
            let r = Rect::from_min_size(Pos2::new(hx, hdr_row_rect.top()), Vec2::new(pane_w, 24.0));
            self.paint_merged_center_header(ui, r, &center_title, tr);
            hx += pane_w + gutter_w;
        }
        if show_right {
            let r = Rect::from_min_size(
                Pos2::new(hx, hdr_row_rect.top()),
                Vec2::new((hdr_row_rect.right() - hx).max(pane_w), 24.0),
            );
            paint_conflict_header_box(
                &self.palette,
                ui,
                r,
                &self.conflict.conflict_doc.theirs_header,
                cc.theirs_border,
            );
        }
    }

    fn paint_merged_center_header(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        title: &str,
        tr: &'static I18n,
    ) {
        let dot_col = to_color32(self.palette.accent);
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, dock_header_bg(&self.palette));
        ui.painter().rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, panel_border_color(&self.palette)),
            StrokeKind::Inside,
        );
        ui.painter()
            .circle_filled(Pos2::new(rect.left() + 10.0, rect.center().y), 3.5, dot_col);
        let toggle_w = 78.0;
        let text_clip = Rect::from_min_max(
            Pos2::new(rect.left() + 18.0, rect.top()),
            Pos2::new((rect.right() - toggle_w).max(rect.left() + 28.0), rect.bottom()),
        );
        paint_clipped_text(
            ui,
            text_clip,
            Pos2::new(rect.left() + 18.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            title,
            FontId::new(11.5, FontFamily::Proportional),
            to_color32(self.palette.text_primary),
        );
        let btn_rect = Rect::from_min_size(
            Pos2::new(rect.right() - toggle_w + 4.0, rect.top() + 3.0),
            Vec2::new(toggle_w - 8.0, 18.0),
        );
        let resp = ui.interact(btn_rect, ui.id().with("cs_show_base_btn"), Sense::click());
        let active = self.conflict.conflict_show_base_changes;
        apply_accessible_button(&resp, tr.cs_show_base, Some(active), true);
        ui.painter().rect_filled(
            btn_rect,
            CornerRadius::same(4),
            if active {
                dot_col.gamma_multiply(0.24)
            } else {
                to_color32(self.palette.bg_elevated)
            },
        );
        ui.painter().text(
            btn_rect.center(),
            egui::Align2::CENTER_CENTER,
            tr.cs_show_base,
            FontId::new(10.0, FontFamily::Proportional),
            if active {
                dot_col
            } else {
                to_color32(self.palette.text_muted)
            },
        );
        if resp.has_focus() {
            paint_focus_ring(ui, btn_rect, CornerRadius::same(4), &self.palette);
        }
        if resp.clicked() {
            self.conflict.conflict_show_base_changes = !self.conflict.conflict_show_base_changes;
            self.mark_config_dirty(ui.ctx());
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_conflict_3way_scroll_canvas(
        &mut self,
        ui: &mut egui::Ui,
        is_standalone_window: bool,
        proj: &ThreeWayPaneProjection,
        total_w: f32,
        pane_w: f32,
        gutter_w: f32,
        top_scroll_h: f32,
        is_merge_below: bool,
        show_left: bool,
        show_right: bool,
        tr: &'static I18n,
    ) -> Option<(usize, ConflictChoice)> {
        let line_h = 20.0f32;
        let max_lines = proj
            .left_lines
            .len()
            .max(proj.center_lines.len())
            .max(proj.right_lines.len())
            .max(22);
        let lang = SyntaxLanguage::from_path(&self.conflict.conflict_doc.file_path);
        let max_code_w = (proj.max_code_chars as f32 * 7.6 + 32.0).max(pane_w);
        let max_h_scroll = (max_code_w - (pane_w - 34.0).max(60.0)).max(0.0);
        self.conflict.h_scroll_x = self.conflict.h_scroll_x.clamp(0.0, max_h_scroll);
        let item_gap = ui.spacing().item_spacing.y;
        let h_bar_h = if max_h_scroll > 0.5 { 12.0 + item_gap } else { 0.0 };
        let canvas_h = (top_scroll_h - h_bar_h).max(20.0);

        let mut pending_choice: Option<(usize, ConflictChoice)> = None;
        let mut scroll_area = egui::ScrollArea::vertical()
            .id_salt(("conflict_solver_3way_canvas_scroll", is_standalone_window))
            .min_scrolled_height(canvas_h.min(64.0))
            .max_height(canvas_h)
            .auto_shrink([false, false]);

        if self.conflict.conflict_scroll_to_active {
            self.conflict.conflict_scroll_to_active = false;
            if let Some(span) = proj
                .ribbons
                .iter()
                .find(|s| s.conflict_id == self.conflict.active_conflict_id)
                .or_else(|| proj.ribbons.first())
            {
                let offset = ((span.center_range.0 as f32) * line_h - (canvas_h * 0.4)).max(0.0);
                scroll_area = scroll_area.vertical_scroll_offset(offset);
            }
        } else if self.conflict.search.scroll_to_active
            && let Some((row_idx, side)) = self.conflict.search.active_match().map(|m| (m.row_idx, m.side))
            && (!is_merge_below || side != 1)
        {
            self.conflict.search.scroll_to_active = false;
            let offset = ((row_idx as f32) * line_h - (canvas_h * 0.35)).max(0.0);
            scroll_area = scroll_area.vertical_scroll_offset(offset);
        }

        let ov_w = crate::widgets::diff_overview_bar::DIFF_OVERVIEW_BAR_W;
        let markers = crate::widgets::diff_overview_bar::build_3way_overview_markers(proj);
        let palette_copy = self.palette.clone();
        let palette = &self.palette;
        let caches = &mut self.caches;
        let conflict = &mut self.conflict;

        crate::widgets::diff_overview_bar::with_diff_overview_bar(
            ui,
            ("cs_3way_ov", is_standalone_window),
            scroll_area,
            total_w + ov_w,
            canvas_h,
            line_h,
            max_lines,
            &markers,
            &palette_copy,
            |ui, sa| {
                let out = sa.show_rows(ui, line_h, max_lines, |ui, row_range| {
                    paint_3way_visible_rows(
                        ui,
                        palette,
                        caches,
                        conflict,
                        proj,
                        &row_range,
                        is_standalone_window,
                        total_w,
                        pane_w,
                        gutter_w,
                        line_h,
                        max_code_w,
                        max_h_scroll,
                        is_merge_below,
                        show_left,
                        show_right,
                        lang,
                        tr,
                        &mut pending_choice,
                    );
                });
                crate::widgets::diff_overview_bar::DiffScrollMetrics::from_output(&out)
            },
        );

        if max_h_scroll > 0.5 {
            crate::views::workspace::changes_unified::render_diff_h_scrollbar(
                ui,
                total_w,
                &mut self.conflict.h_scroll_x,
                max_h_scroll,
                &self.palette,
            );
        }
        pending_choice
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_conflict_merge_below_pane(
        &mut self,
        ui: &mut egui::Ui,
        is_standalone_window: bool,
        proj: &ThreeWayPaneProjection,
        total_w: f32,
        pane_w: f32,
        footer_reserve: f32,
        tr: &'static I18n,
    ) {
        ui.add_space(4.0);
        let ov_w = crate::widgets::diff_overview_bar::DIFF_OVERVIEW_BAR_W;
        let mb_w = (total_w - ov_w).max(300.0);
        let (bot_hdr_rect, _) = ui.allocate_exact_size(Vec2::new(mb_w, 24.0), Sense::hover());
        let center_title = format!(
            "{} — {}",
            tr.cs_merged_result, self.conflict.conflict_doc.center_header
        );
        self.paint_merged_center_header(ui, bot_hdr_rect, &center_title, tr);
        ui.add_space(2.0);
        let lang = SyntaxLanguage::from_path(&self.conflict.conflict_doc.file_path);
        let sync_w = pane_w.min(mb_w);
        let sync_code_w = (proj.max_code_chars as f32 * 7.6 + 32.0).max(sync_w);
        let max_code_w = sync_code_w.max(mb_w);
        let max_h_scroll = (sync_code_w - (sync_w - 34.0).max(60.0)).max(0.0);
        self.conflict.h_scroll_x = self.conflict.h_scroll_x.clamp(0.0, max_h_scroll);
        let item_gap = ui.spacing().item_spacing.y;
        let h_bar_h = if max_h_scroll > 0.5 { 12.0 + item_gap } else { 0.0 };
        let bot_avail_h = (ui.available_height() - footer_reserve - h_bar_h - item_gap).max(20.0);
        let total_bot_rows = proj.center_lines.len().max(12);
        let line_h = 20.0f32;
        let mb_markers =
            crate::widgets::diff_overview_bar::build_3way_center_overview_markers(proj);
        let palette_copy = self.palette.clone();
        let palette = &self.palette;
        let caches = &mut self.caches;
        let conflict = &mut self.conflict;

        let mut mb_scroll = egui::ScrollArea::vertical()
            .id_salt(("conflict_solver_merge_below_scroll", is_standalone_window))
            .min_scrolled_height(bot_avail_h.min(64.0))
            .max_height(bot_avail_h)
            .auto_shrink([false, false]);
        if conflict.search.scroll_to_active
            && let Some((row_idx, side)) = conflict.search.active_match().map(|m| (m.row_idx, m.side))
            && side == 1
        {
            conflict.search.scroll_to_active = false;
            let offset = ((row_idx as f32) * line_h - (bot_avail_h * 0.35)).max(0.0);
            mb_scroll = mb_scroll.vertical_scroll_offset(offset);
        }
        crate::widgets::diff_overview_bar::with_diff_overview_bar(
            ui,
            ("cs_mb_ov", is_standalone_window),
            mb_scroll,
            mb_w + ov_w,
            bot_avail_h,
            line_h,
            total_bot_rows,
            &mb_markers,
            &palette_copy,
            |ui, sa| {
                let out = sa.show_rows(ui, line_h, total_bot_rows, |ui, row_range| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let vis_h = (row_range.len().max(1) as f32) * line_h;
                    let row_w = ui.available_width().min(mb_w).max(120.0);
                    let (bot_rect, _) =
                        ui.allocate_exact_size(Vec2::new(row_w, vis_h), Sense::hover());
                    let bot_top = bot_rect.top() - (row_range.start as f32) * line_h;
                    super::ribbons::apply_horizontal_wheel_scroll(
                        ui,
                        bot_rect,
                        &mut conflict.h_scroll_x,
                        max_h_scroll,
                    );
                    let inline_cid = active_inline_editor_cid(conflict, proj);
                    let h_scroll_x = conflict.h_scroll_x;
                    if let Some(cid) = paint_conflict_code_pane(
                        ui,
                        palette,
                        caches,
                        Id::new(("sel_cs_mb_center", is_standalone_window)),
                        bot_rect,
                        bot_top,
                        line_h,
                        &row_range,
                        &proj.center_lines,
                        true,
                        1,
                        &conflict.search,
                        inline_cid,
                        h_scroll_x,
                        lang,
                        tr,
                    ) {
                        activate_conflict_editor(ui.ctx(), conflict, cid, is_standalone_window);
                    }
                    render_center_inline_conflict_editor(
                        ui, palette, conflict, proj, bot_rect, &row_range, bot_top, line_h,
                        max_code_w, lang, is_standalone_window, tr,
                    );
                });
                crate::widgets::diff_overview_bar::DiffScrollMetrics::from_output(&out)
            },
        );

        if max_h_scroll > 0.5 {
            crate::views::workspace::changes_unified::render_diff_h_scrollbar(
                ui,
                mb_w,
                &mut self.conflict.h_scroll_x,
                max_h_scroll,
                &self.palette,
            );
        }
    }
}

fn active_inline_editor_cid(
    conflict: &ConflictSolverState,
    proj: &ThreeWayPaneProjection,
) -> Option<usize> {
    let cid = conflict.editing_conflict_id?;
    let span = proj.ribbons.iter().find(|s| s.conflict_id == cid)?;
    if span.center_range.1 <= span.center_range.0 {
        return None;
    }
    if conflict.conflict_show_base_changes && !span.is_resolved {
        return None;
    }
    Some(cid)
}

fn activate_conflict_editor(
    ctx: &egui::Context,
    conflict: &mut ConflictSolverState,
    cid: usize,
    is_standalone_window: bool,
) {
    conflict.active_conflict_id = cid;
    conflict.editing_conflict_id = Some(cid);
    conflict.sync_custom_buf_from_doc(cid);
    ctx.data_mut(|d| d.insert_temp(Id::new(("cs_focus_edit", is_standalone_window)), cid));
}

#[allow(clippy::too_many_arguments)]
fn render_center_inline_conflict_editor(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    conflict: &mut ConflictSolverState,
    proj: &ThreeWayPaneProjection,
    pane_rect: Rect,
    row_range: &std::ops::Range<usize>,
    canvas_top: f32,
    line_h: f32,
    max_code_w: f32,
    lang: SyntaxLanguage,
    is_standalone_window: bool,
    tr: &'static I18n,
) {
    let Some(cid) = active_inline_editor_cid(conflict, proj) else {
        conflict.inline_editor_widget_id = None;
        return;
    };
    let Some(span) = proj.ribbons.iter().find(|s| s.conflict_id == cid) else {
        conflict.inline_editor_widget_id = None;
        return;
    };
    if span.center_range.1 <= row_range.start || span.center_range.0 >= row_range.end {
        return;
    }

    let lineno_col_w = 28.0f32;
    let code_x0 = pane_rect.left() + lineno_col_w + 6.0 - conflict.h_scroll_x;
    let edit_w = max_code_w.max(pane_rect.width() - lineno_col_w - 8.0);
    let block_top = canvas_top + (span.center_range.0 as f32) * line_h;
    let block_bot = canvas_top + (span.center_range.1 as f32) * line_h;
    let edit_rect = Rect::from_min_max(Pos2::new(code_x0, block_top), Pos2::new(code_x0 + edit_w, block_bot));
    let edit_clip = Rect::from_min_max(
        Pos2::new(pane_rect.left() + lineno_col_w + 4.0, pane_rect.top()),
        Pos2::new(pane_rect.right() - 2.0, pane_rect.bottom()),
    )
    .intersect(ui.clip_rect());
    if edit_clip.width() <= 4.0 || edit_clip.height() <= 4.0 {
        return;
    }

    let code_font = FontId::new(12.0, FontFamily::Monospace);
    let mut layouter = |ui: &egui::Ui, text: &str, _wrap_width: f32| {
        let mut job = syntax_highlight_layout_job_for_lang(
            text,
            lang,
            code_font.clone(),
            palette,
            Some(line_h),
        );
        job.wrap.max_width = f32::INFINITY;
        ui.fonts(|f| f.layout_job(job))
    };

    let focus_id = Id::new(("cs_focus_edit", is_standalone_window));
    let want_focus = ui
        .ctx()
        .data_mut(|d| d.get_temp::<usize>(focus_id))
        .is_some_and(|pending_cid| pending_cid == cid);

    let mut edit_ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("cs_inline_merged_child", is_standalone_window, cid))
            .max_rect(edit_rect),
    );
    edit_ui.set_clip_rect(edit_clip);
    let te_resp = edit_ui.add_sized(
        edit_rect.size(),
        egui::TextEdit::multiline(&mut conflict.custom_edit_buf)
            .id_salt(("cs_inline_merged_edit", is_standalone_window, cid))
            .frame(false)
            .margin(egui::Margin::ZERO)
            .hint_text(tr.cs_empty_res_hint)
            .desired_width(edit_w)
            .layouter(&mut layouter),
    );

    conflict.inline_editor_widget_id = Some(te_resp.id);
    te_resp.widget_info(|| {
        let mut info = egui::WidgetInfo::new(egui::WidgetType::TextEdit);
        info.label = Some(format!("{} #{cid}", tr.cs_merged_editor_a11y));
        info.current_text_value = Some(conflict.custom_edit_buf.clone());
        info
    });
    if want_focus {
        te_resp.request_focus();
        ui.ctx().data_mut(|d| d.remove::<usize>(focus_id));
    }
    if te_resp.changed() {
        conflict.apply_custom_typing(cid, conflict.custom_edit_buf.clone());
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_3way_visible_rows(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    caches: &mut CgUiCaches,
    conflict: &mut ConflictSolverState,
    proj: &ThreeWayPaneProjection,
    row_range: &std::ops::Range<usize>,
    is_standalone_window: bool,
    total_w: f32,
    pane_w: f32,
    gutter_w: f32,
    line_h: f32,
    max_code_w: f32,
    max_h_scroll: f32,
    is_merge_below: bool,
    show_left: bool,
    show_right: bool,
    lang: SyntaxLanguage,
    tr: &'static I18n,
    pending_choice: &mut Option<(usize, ConflictChoice)>,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let vis_h = (row_range.len().max(1) as f32) * line_h;
    let row_w = ui.available_width().min(total_w).max(120.0);
    let (vis_rect, _) = ui.allocate_exact_size(Vec2::new(row_w, vis_h), Sense::hover());
    let canvas_top = vis_rect.top() - (row_range.start as f32) * line_h;
    ui.painter()
        .rect_filled(vis_rect, CornerRadius::ZERO, to_color32(palette.bg_secondary));
    super::ribbons::apply_horizontal_wheel_scroll(
        ui,
        vis_rect,
        &mut conflict.h_scroll_x,
        max_h_scroll,
    );

    let (lp, lc_g, cp, cr_g, rp) = super::ribbons::compute_3way_rects(
        vis_rect,
        pane_w,
        gutter_w,
        vis_h,
        is_merge_below,
        show_left,
        show_right,
    );
    let h_scroll_x = conflict.h_scroll_x;
    if let Some(r) = lp {
        paint_conflict_code_pane(
            ui,
            palette,
            caches,
            Id::new(("sel_cs_ours", is_standalone_window)),
            r,
            canvas_top,
            line_h,
            row_range,
            &proj.left_lines,
            false,
            0,
            &conflict.search,
            None,
            h_scroll_x,
            lang,
            tr,
        );
    }
    if let Some(r) = cp {
        let inline_cid = active_inline_editor_cid(conflict, proj);
        if let Some(cid) = paint_conflict_code_pane(
            ui,
            palette,
            caches,
            Id::new(("sel_cs_center", is_standalone_window)),
            r,
            canvas_top,
            line_h,
            row_range,
            &proj.center_lines,
            true,
            1,
            &conflict.search,
            inline_cid,
            h_scroll_x,
            lang,
            tr,
        ) {
            activate_conflict_editor(ui.ctx(), conflict, cid, is_standalone_window);
        }
        render_center_inline_conflict_editor(
            ui,
            palette,
            conflict,
            proj,
            r,
            row_range,
            canvas_top,
            line_h,
            max_code_w,
            lang,
            is_standalone_window,
            tr,
        );
    }
    if let Some(r) = rp {
        paint_conflict_code_pane(
            ui,
            palette,
            caches,
            Id::new(("sel_cs_theirs", is_standalone_window)),
            r,
            canvas_top,
            line_h,
            row_range,
            &proj.right_lines,
            false,
            2,
            &conflict.search,
            None,
            h_scroll_x,
            lang,
            tr,
        );
    }

    super::ribbons::render_conflict_ribbons_and_buttons(
        ui,
        palette,
        proj,
        row_range,
        canvas_top,
        line_h,
        lc_g,
        cr_g,
        is_merge_below,
        tr,
        pending_choice,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_conflict_code_pane(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    caches: &mut CgUiCaches,
    pane_id: Id,
    pane_rect: Rect,
    canvas_top: f32,
    line_h: f32,
    row_range: &std::ops::Range<usize>,
    lines: &[ConflictPaneLine],
    is_center: bool,
    side: u8,
    search: &DiffSearchState,
    inline_edit_cid: Option<usize>,
    h_scroll_x: f32,
    lang: SyntaxLanguage,
    tr: &'static I18n,
) -> Option<usize> {
    let mut clicked_conflict = None;
    let cc = conflict_colors(palette);
    let muted_col = to_color32(palette.text_muted);
    let border_col = panel_border_color(palette);
    ui.painter()
        .rect_filled(pane_rect, CornerRadius::ZERO, to_color32(palette.bg_code));

    let lineno_col_w = 28.0f32;
    let code_font = FontId::new(12.0, FontFamily::Monospace);

    for idx in row_range.clone() {
        let Some(line) = lines.get(idx) else {
            continue;
        };
        let y_top = canvas_top + (idx as f32) * line_h;
        let row_r = Rect::from_min_size(
            Pos2::new(pane_rect.left() + 1.0, y_top),
            Vec2::new(pane_rect.width() - 2.0, line_h),
        );
        let code_bg_r = Rect::from_min_max(
            Pos2::new(pane_rect.left() + lineno_col_w, y_top),
            Pos2::new(pane_rect.right() - 1.0, y_top + line_h),
        );

        let bg_fill = if line.is_active_line {
            Some(cc.active_line_bg)
        } else {
            match line.style {
                ConflictLineStyle::Clean => None,
                ConflictLineStyle::ConflictMarker => Some(conflict_marker_bg(palette)),
                ConflictLineStyle::ConflictNormal | ConflictLineStyle::ConflictWorkingMod => {
                    Some(cc.unresolved_bg)
                }
                ConflictLineStyle::Resolved => Some(cc.resolved_bg),
            }
        };
        if let Some(fill) = bg_fill {
            ui.painter().rect_filled(code_bg_r, CornerRadius::ZERO, fill);
        }
        super::ribbons::paint_conflict_block_borders(
            ui, lines, idx, line, code_bg_r, y_top, line_h, cc.unresolved_border,
        );

        ui.painter().text(
            Pos2::new(pane_rect.left() + lineno_col_w - 6.0, row_r.center().y),
            egui::Align2::RIGHT_CENTER,
            format!("{}", line.lineno),
            FontId::new(11.5, FontFamily::Monospace),
            muted_col,
        );
        let covered_by_editor =
            is_center && inline_edit_cid.is_some() && line.conflict_id == inline_edit_cid;
        if !covered_by_editor {
            let text_clip = Rect::from_min_max(
                Pos2::new(pane_rect.left() + lineno_col_w + 4.0, y_top),
                Pos2::new(pane_rect.right() - 2.0, y_top + line_h),
            );
            let text_pos = Pos2::new(pane_rect.left() + lineno_col_w + 6.0 - h_scroll_x, row_r.center().y);
            let plain_click = if is_center && line.conflict_id.is_some() && line.text.is_empty() {
                paint_clipped_text(
                    ui, text_clip, text_pos, egui::Align2::LEFT_CENTER,
                    tr.cs_empty_res_click, code_font.clone(), muted_col,
                );
                ui.interact(
                    code_bg_r,
                    pane_id.with(("empty_center_conflict_row", idx)),
                    Sense::click(),
                )
                .clicked()
            } else {
                let search_matches = if search.open {
                    search.matches_for_row(idx, side)
                } else {
                    Vec::new()
                };
                let mut emp_hash = 0u64;
                for &(s, e, active) in &search_matches {
                    emp_hash = emp_hash
                        .wrapping_mul(131)
                        .wrapping_add((s as u64) ^ ((e as u64) << 16) ^ ((active as u64) << 48));
                }
                let fg_ovr = (line.style == ConflictLineStyle::ConflictMarker).then_some(muted_col);
                caches.paint_selectable_syntax_line_cached(
                    ui,
                    pane_id,
                    idx,
                    code_bg_r,
                    text_clip,
                    text_pos,
                    &line.text,
                    line.lineno,
                    lang,
                    code_font.clone(),
                    fg_ovr,
                    emp_hash,
                    palette,
                    tr,
                    || {
                        syntax_highlight_line_job_with_matches(
                            &line.text,
                            lang,
                            code_font.clone(),
                            palette,
                            None,
                            &search_matches,
                        )
                    },
                )
            };
            if is_center && plain_click && let Some(cid) = line.conflict_id {
                clicked_conflict = Some(cid);
            }
        }
    }
    ui.painter()
        .rect_stroke(pane_rect, CornerRadius::ZERO, Stroke::new(1.0, border_col), StrokeKind::Inside);
    clicked_conflict
}
