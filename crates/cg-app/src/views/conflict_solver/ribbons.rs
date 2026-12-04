use cg_core::{I18n, ThemePalette};
use cg_diff::{ConflictChoice, ConflictLineStyle, ConflictPaneLine, ThreeWayPaneProjection};
use eframe::egui::{
    self, CornerRadius, FontFamily, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2,
};

use crate::theme::palette::{
    conflict_ribbon_border, conflict_ribbon_fill, conflict_ribbon_hover, dock_header_bg,
    panel_border_color,
};
use crate::theme::to_color32;
use crate::widgets::dag_canvas::{RibbonSpan, RibbonStyle, paint_bezier_conflict_ribbon};
use crate::widgets::{apply_accessible_button, paint_clipped_text, paint_focus_ring};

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

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_conflict_block_borders(
    ui: &egui::Ui,
    lines: &[ConflictPaneLine],
    idx: usize,
    line: &ConflictPaneLine,
    code_bg_r: Rect,
    y_top: f32,
    line_h: f32,
    border_col: egui::Color32,
) {
    if !matches!(
        line.style,
        ConflictLineStyle::ConflictNormal
            | ConflictLineStyle::ConflictWorkingMod
            | ConflictLineStyle::ConflictMarker
    ) {
        return;
    }
    let prev_same = idx > 0
        && lines
            .get(idx - 1)
            .map(|p| p.conflict_id == line.conflict_id)
            .unwrap_or(false);
    let next_same = lines
        .get(idx + 1)
        .map(|n| n.conflict_id == line.conflict_id)
        .unwrap_or(false);
    if !prev_same {
        ui.painter().line_segment(
            [Pos2::new(code_bg_r.left(), y_top), Pos2::new(code_bg_r.right(), y_top)],
            Stroke::new(1.0, border_col),
        );
    }
    if !next_same {
        ui.painter().line_segment(
            [
                Pos2::new(code_bg_r.left(), y_top + line_h),
                Pos2::new(code_bg_r.right(), y_top + line_h),
            ],
            Stroke::new(1.0, border_col),
        );
    }
}

pub(crate) type ConflictPaneRects = (
    Option<Rect>,
    Option<Rect>,
    Option<Rect>,
    Option<Rect>,
    Option<Rect>,
);

pub(crate) fn compute_3way_rects(
    vis_rect: Rect,
    pane_w: f32,
    gutter_w: f32,
    vis_h: f32,
    is_merge_below: bool,
    show_left: bool,
    show_right: bool,
) -> ConflictPaneRects {
    let mut x = vis_rect.left();
    let lp = if show_left {
        let r = Rect::from_min_size(Pos2::new(x, vis_rect.top()), Vec2::new(pane_w, vis_h));
        x += pane_w;
        Some(r)
    } else {
        None
    };
    let lc_g = if show_left {
        let r = Rect::from_min_size(Pos2::new(x, vis_rect.top()), Vec2::new(gutter_w, vis_h));
        x += gutter_w;
        Some(r)
    } else {
        None
    };
    let cp = if is_merge_below {
        None
    } else {
        let r = Rect::from_min_size(Pos2::new(x, vis_rect.top()), Vec2::new(pane_w, vis_h));
        x += pane_w;
        Some(r)
    };
    let cr_g = if !is_merge_below && show_right {
        let r = Rect::from_min_size(Pos2::new(x, vis_rect.top()), Vec2::new(gutter_w, vis_h));
        x += gutter_w;
        Some(r)
    } else {
        None
    };
    let rp = if show_right {
        let w = (vis_rect.right() - x).max(pane_w);
        Some(Rect::from_min_size(Pos2::new(x, vis_rect.top()), Vec2::new(w, vis_h)))
    } else {
        None
    };
    (lp, lc_g, cp, cr_g, rp)
}

pub(crate) fn apply_horizontal_wheel_scroll(
    ui: &egui::Ui,
    rect: Rect,
    h_scroll_x: &mut f32,
    max_h_scroll: f32,
) {
    if max_h_scroll <= 0.5 {
        return;
    }
    let delta_x = ui.input(|i| {
        if i.pointer.hover_pos().is_some_and(|p| rect.contains(p)) {
            let dx = i.smooth_scroll_delta.x;
            let shift_dy = if i.modifiers.shift { i.smooth_scroll_delta.y } else { 0.0 };
            dx + shift_dy
        } else {
            0.0
        }
    });
    if delta_x.abs() > 0.01 {
        *h_scroll_x = (*h_scroll_x - delta_x).clamp(0.0, max_h_scroll);
    }
}

pub(crate) fn paint_conflict_header_box(
    palette: &ThemePalette,
    ui: &mut egui::Ui,
    rect: Rect,
    title: &str,
    dot_col: egui::Color32,
) {
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, dock_header_bg(palette));
    ui.painter().rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(1.0, panel_border_color(palette)),
        StrokeKind::Inside,
    );
    ui.painter()
        .circle_filled(Pos2::new(rect.left() + 10.0, rect.center().y), 3.5, dot_col);
    paint_clipped_text(
        ui,
        rect.shrink2(Vec2::new(18.0, 2.0)),
        Pos2::new(rect.left() + 18.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        FontId::new(11.5, FontFamily::Proportional),
        to_color32(palette.text_primary),
    );
}
