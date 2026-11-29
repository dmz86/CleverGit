use cg_core::{I18n, ThemePalette};
use cg_diff::{ConflictChoice, ThreeWayPaneProjection};
use eframe::egui::{self, CornerRadius, FontFamily, FontId, Pos2, Rect, Sense, Vec2};

use crate::theme::palette::{conflict_ribbon_border, conflict_ribbon_fill, conflict_ribbon_hover};
use crate::theme::to_color32;
use crate::widgets::dag_canvas::{RibbonSpan, RibbonStyle, paint_bezier_conflict_ribbon};
use crate::widgets::{apply_accessible_button, paint_focus_ring};

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_conflict_ribbons_and_buttons(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    proj: &ThreeWayPaneProjection,
    row_range: &std::ops::Range<usize>,
    canvas_top: f32,
    line_h: f32,
    lc_gutter_rect: Option<Rect>,
    cr_gutter_rect: Option<Rect>,
    is_merge_below: bool,
    tr: &'static I18n,
    pending_choice: &mut Option<(usize, ConflictChoice)>,
) {
    let text_col = to_color32(palette.text_primary);
    let hover_col = conflict_ribbon_hover(palette);

    for span in &proj.ribbons {
        let min_line = span.left_range.0.min(span.center_range.0).min(span.right_range.0);
        let max_line = span.left_range.1.max(span.center_range.1).max(span.right_range.1);
        if max_line + 2 < row_range.start || min_line > row_range.end + 2 {
            continue;
        }
        let is_unresolved = !span.is_resolved;
        let style = RibbonStyle {
            fill: conflict_ribbon_fill(palette, is_unresolved),
            border: conflict_ribbon_border(palette, is_unresolved),
        };
        let y_ours_top = canvas_top + (span.left_range.0 as f32) * line_h;
        let y_ours_bot = canvas_top + (span.left_range.1 as f32) * line_h;
        let y_center_top = canvas_top + (span.center_range.0 as f32) * line_h;
        let y_center_bot = canvas_top + (span.center_range.1 as f32) * line_h;
        let y_theirs_top = canvas_top + (span.right_range.0 as f32) * line_h;
        let y_theirs_bot = canvas_top + (span.right_range.1 as f32) * line_h;

        if let Some(g_lc) = lc_gutter_rect {
            let (r_top, r_bot) = if is_merge_below {
                (y_theirs_top, y_theirs_bot)
            } else {
                (y_center_top, y_center_bot)
            };
            render_left_ribbon_gutter(
                ui,
                palette,
                g_lc,
                span.conflict_id,
                y_ours_top,
                y_ours_bot,
                r_top,
                r_bot,
                is_merge_below,
                style,
                hover_col,
                text_col,
                tr,
                pending_choice,
            );
        }
        if let Some(g_cr) = cr_gutter_rect {
            render_right_ribbon_gutter(
                ui,
                palette,
                g_cr,
                span.conflict_id,
                y_center_top,
                y_center_bot,
                y_theirs_top,
                y_theirs_bot,
                style,
                hover_col,
                text_col,
                tr,
                pending_choice,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_left_ribbon_gutter(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    g_lc: Rect,
    conflict_id: usize,
    y_ours_top: f32,
    y_ours_bot: f32,
    r_top: f32,
    r_bot: f32,
    is_merge_below: bool,
    style: RibbonStyle,
    hover_col: egui::Color32,
    text_col: egui::Color32,
    tr: &'static I18n,
    pending_choice: &mut Option<(usize, ConflictChoice)>,
) {
    let gp = ui.painter_at(g_lc);
    paint_bezier_conflict_ribbon(
        &gp,
        RibbonSpan {
            x0: g_lc.left(),
            y0_top: y_ours_top,
            y0_bot: y_ours_bot,
            x1: g_lc.right(),
            y1_top: r_top,
            y1_bot: r_bot,
        },
        style,
    );
    let btn_rect = Rect::from_center_size(
        Pos2::new(g_lc.left() + 13.0, (y_ours_top + y_ours_bot) * 0.5),
        Vec2::new(20.0, 16.0),
    );
    let btn_resp = ui.interact(btn_rect, ui.id().with(("ribbon_take_left_btn", conflict_id)), Sense::click());
    apply_accessible_button(&btn_resp, &format!("{} (#{conflict_id})", tr.cs_take_left), None, true);
    if btn_resp.hovered() {
        gp.rect_filled(btn_rect, CornerRadius::same(2), hover_col);
    }
    gp.text(btn_rect.center(), egui::Align2::CENTER_CENTER, ">>", FontId::new(11.0, FontFamily::Monospace), text_col);
    if btn_resp.has_focus() {
        paint_focus_ring(ui, btn_rect, CornerRadius::same(2), palette);
    }
    if btn_resp.on_hover_text(tr.cs_take_left).clicked() {
        *pending_choice = Some((conflict_id, ConflictChoice::TakeOurs));
    }

    if is_merge_below {
        let btn_r_rect = Rect::from_center_size(
            Pos2::new(g_lc.right() - 13.0, (r_top + r_bot) * 0.5),
            Vec2::new(20.0, 16.0),
        );
        let btn_r_resp = ui.interact(btn_r_rect, ui.id().with(("ribbon_take_right_mb_btn", conflict_id)), Sense::click());
        apply_accessible_button(&btn_r_resp, &format!("{} (#{conflict_id})", tr.cs_take_right), None, true);
        if btn_r_resp.hovered() {
            gp.rect_filled(btn_r_rect, CornerRadius::same(2), hover_col);
        }
        gp.text(btn_r_rect.center(), egui::Align2::CENTER_CENTER, "<<", FontId::new(11.0, FontFamily::Monospace), text_col);
        if btn_r_resp.has_focus() {
            paint_focus_ring(ui, btn_r_rect, CornerRadius::same(2), palette);
        }
        if btn_r_resp.on_hover_text(tr.cs_take_right).clicked() {
            *pending_choice = Some((conflict_id, ConflictChoice::TakeTheirs));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_right_ribbon_gutter(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    g_cr: Rect,
    conflict_id: usize,
    y_center_top: f32,
    y_center_bot: f32,
    y_theirs_top: f32,
    y_theirs_bot: f32,
    style: RibbonStyle,
    hover_col: egui::Color32,
    text_col: egui::Color32,
    tr: &'static I18n,
    pending_choice: &mut Option<(usize, ConflictChoice)>,
) {
    let gp = ui.painter_at(g_cr);
    paint_bezier_conflict_ribbon(
        &gp,
        RibbonSpan {
            x0: g_cr.left(),
            y0_top: y_center_top,
            y0_bot: y_center_bot,
            x1: g_cr.right(),
            y1_top: y_theirs_top,
            y1_bot: y_theirs_bot,
        },
        style,
    );
    let btn_rect = Rect::from_center_size(
        Pos2::new(g_cr.right() - 13.0, (y_theirs_top + y_theirs_bot) * 0.5),
        Vec2::new(20.0, 16.0),
    );
    let btn_resp = ui.interact(btn_rect, ui.id().with(("ribbon_take_right_btn", conflict_id)), Sense::click());
    apply_accessible_button(&btn_resp, &format!("{} (#{conflict_id})", tr.cs_take_right), None, true);
    if btn_resp.hovered() {
        gp.rect_filled(btn_rect, CornerRadius::same(2), hover_col);
    }
    gp.text(btn_rect.center(), egui::Align2::CENTER_CENTER, "<<", FontId::new(11.0, FontFamily::Monospace), text_col);
    if btn_resp.has_focus() {
        paint_focus_ring(ui, btn_rect, CornerRadius::same(2), palette);
    }
    if btn_resp.on_hover_text(tr.cs_take_right).clicked() {
        *pending_choice = Some((conflict_id, ConflictChoice::TakeTheirs));
    }
}
