use cg_core::ThemePalette;
use cg_git::CommitNode;
use cg_graph::GraphRow;
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Shape, Stroke, epaint::CubicBezierShape};

use crate::theme::to_color32;

#[derive(Debug, Clone, Copy)]
pub(crate) struct RibbonSpan {
    pub(crate) x0: f32,
    pub(crate) y0_top: f32,
    pub(crate) y0_bot: f32,
    pub(crate) x1: f32,
    pub(crate) y1_top: f32,
    pub(crate) y1_bot: f32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct RibbonStyle {
    pub(crate) fill: Color32,
    pub(crate) border: Color32,
}

pub(crate) fn paint_dag_row_with_palette(
    palette: &ThemePalette,
    ui: &mut egui::Ui,
    rect: Rect,
    row: &GraphRow,
    commit: &CommitNode,
    lane_width: f32,
) {
    let painter = ui.painter_at(rect);
    let x_for_lane = |lane: usize| rect.left() + 14.0 + (lane as f32) * lane_width;
    let top_y = rect.top();
    let mid_y = rect.center().y;
    let bot_y = rect.bottom();

    for seg in &row.incoming_segments {
        let x1 = x_for_lane(seg.from_lane);
        let x2 = x_for_lane(seg.to_lane);
        let c = to_color32(palette.lane_color(seg.color_index));
        if seg.from_lane == seg.to_lane {
            painter.line_segment(
                [Pos2::new(x1, top_y), Pos2::new(x1, mid_y)],
                Stroke::new(2.0, c),
            );
        } else {
            let ctrl1 = Pos2::new(x1, top_y + (mid_y - top_y) * 0.45);
            let ctrl2 = Pos2::new(x2, top_y + (mid_y - top_y) * 0.55);
            let bezier = CubicBezierShape::from_points_stroke(
                [Pos2::new(x1, top_y), ctrl1, ctrl2, Pos2::new(x2, mid_y)],
                false,
                crate::theme::palette::transparent(),
                Stroke::new(2.0, c),
            );
            painter.add(bezier);
        }
    }

    for seg in &row.outgoing_segments {
        let x1 = x_for_lane(seg.from_lane);
        let x2 = x_for_lane(seg.to_lane);
        let c = to_color32(palette.lane_color(seg.color_index));
        if seg.from_lane == seg.to_lane {
            painter.line_segment(
                [Pos2::new(x1, mid_y), Pos2::new(x2, bot_y)],
                Stroke::new(2.0, c),
            );
        } else {
            let ctrl1 = Pos2::new(x1, mid_y + (bot_y - mid_y) * 0.55);
            let ctrl2 = Pos2::new(x2, mid_y + (bot_y - mid_y) * 0.45);
            let bezier = CubicBezierShape::from_points_stroke(
                [Pos2::new(x1, mid_y), ctrl1, ctrl2, Pos2::new(x2, bot_y)],
                false,
                crate::theme::palette::transparent(),
                Stroke::new(2.0, c),
            );
            painter.add(bezier);
        }
    }

    let node_x = x_for_lane(row.node_lane);
    let node_color = to_color32(palette.lane_color(row.node_color_index));
    let radius = if commit.is_head { 5.2 } else { 4.2 };
    if row.has_truncated_parents {
        let faded = node_color.gamma_multiply(0.55);
        let stub_start = (mid_y + radius + 1.5).min(bot_y);
        let dash_1_end = (stub_start + 3.0).min(bot_y - 0.5);
        if dash_1_end > stub_start {
            painter.line_segment(
                [Pos2::new(node_x, stub_start), Pos2::new(node_x, dash_1_end)],
                Stroke::new(1.8, faded),
            );
        }
        let dash_2_start = dash_1_end + 2.0;
        let dash_2_end = (dash_2_start + 3.0).min(bot_y - 0.5);
        if dash_2_end > dash_2_start {
            painter.line_segment(
                [Pos2::new(node_x, dash_2_start), Pos2::new(node_x, dash_2_end)],
                Stroke::new(1.8, faded),
            );
        }
    }
    painter.circle_filled(Pos2::new(node_x, mid_y), radius, node_color);
    if row.is_unpushed || commit.is_unpushed {
        // Distinct pushable/unpushed indicator ring (SmartGit Visual History parity)
        painter.circle_stroke(
            Pos2::new(node_x, mid_y),
            radius + 1.8,
            Stroke::new(1.5, to_color32(palette.accent_amber)),
        );
    }
    if commit.is_head {
        painter.circle_stroke(
            Pos2::new(node_x, mid_y),
            radius + 2.4,
            Stroke::new(1.6, to_color32(palette.wt_index_unmodified)),
        );
    }
}

/// Paint a smooth filled S-curve Bezier ribbon connecting a line span `[y0_top, y0_bot]` on the left
/// to `[y1_top, y1_bot]` on the right across `[x0, x1]`.
pub(crate) fn paint_bezier_conflict_ribbon(
    painter: &Painter,
    span: RibbonSpan,
    style: RibbonStyle,
) {
    let steps = 24usize;
    let eval_cubic = |t: f32, p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2| -> Pos2 {
        let u = 1.0 - t;
        let tt = t * t;
        let uu = u * u;
        let uuu = uu * u;
        let ttt = tt * t;
        Pos2::new(
            uuu * p0.x + 3.0 * uu * t * p1.x + 3.0 * u * tt * p2.x + ttt * p3.x,
            uuu * p0.y + 3.0 * uu * t * p1.y + 3.0 * u * tt * p2.y + ttt * p3.y,
        )
    };

    let mid_x = (span.x0 + span.x1) * 0.5;
    let top_p0 = Pos2::new(span.x0, span.y0_top);
    let top_p1 = Pos2::new(mid_x, span.y0_top);
    let top_p2 = Pos2::new(mid_x, span.y1_top);
    let top_p3 = Pos2::new(span.x1, span.y1_top);

    let bot_p0 = Pos2::new(span.x0, span.y0_bot);
    let bot_p1 = Pos2::new(mid_x, span.y0_bot);
    let bot_p2 = Pos2::new(mid_x, span.y1_bot);
    let bot_p3 = Pos2::new(span.x1, span.y1_bot);

    for i in 0..steps {
        let t0 = i as f32 / steps as f32;
        let t1 = (i + 1) as f32 / steps as f32;
        let tl = eval_cubic(t0, top_p0, top_p1, top_p2, top_p3);
        let tr = eval_cubic(t1, top_p0, top_p1, top_p2, top_p3);
        let br = eval_cubic(t1, bot_p0, bot_p1, bot_p2, bot_p3);
        let bl = eval_cubic(t0, bot_p0, bot_p1, bot_p2, bot_p3);
        painter.add(Shape::convex_polygon(
            vec![tl, tr, br, bl],
            style.fill,
            Stroke::NONE,
        ));
    }

    painter.add(CubicBezierShape::from_points_stroke(
        [top_p0, top_p1, top_p2, top_p3],
        false,
        crate::theme::palette::transparent(),
        Stroke::new(1.0, style.border),
    ));
    painter.add(CubicBezierShape::from_points_stroke(
        [bot_p0, bot_p1, bot_p2, bot_p3],
        false,
        crate::theme::palette::transparent(),
        Stroke::new(1.0, style.border),
    ));
}
