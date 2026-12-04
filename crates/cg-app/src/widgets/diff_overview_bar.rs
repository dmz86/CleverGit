use std::hash::Hash;

use cg_core::ThemePalette;
use cg_diff::{DiffLineKind, FileDiffDocument, SideBySideRow, ThreeWayPaneProjection};
use eframe::egui::{self, CornerRadius, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

use crate::state::caches::UnifiedDiffRow;
use crate::theme::palette::{conflict_colors, panel_border_color};
use crate::theme::to_color32;

pub(crate) const DIFF_OVERVIEW_BAR_W: f32 = 14.0;

#[derive(Clone, Copy)]
pub(crate) struct DiffScrollMetrics {
    pub(crate) id: Id,
    pub(crate) state: egui::scroll_area::State,
    pub(crate) content_size: Vec2,
    pub(crate) inner_rect: Rect,
}

impl DiffScrollMetrics {
    pub(crate) fn from_output<R>(out: &egui::scroll_area::ScrollAreaOutput<R>) -> Self {
        Self {
            id: out.id,
            state: out.state,
            content_size: out.content_size,
            inner_rect: out.inner_rect,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OverviewMarkerKind {
    LeftDeletion,
    RightAddition,
    BothModified,
    Moved,
    UnifiedAddition,
    UnifiedDeletion,
    ThreeWayConflict,
    ThreeWayResolved {
        left_differs: bool,
        right_differs: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OverviewMarker {
    pub(crate) start_row: usize,
    pub(crate) end_row: usize,
    pub(crate) kind: OverviewMarkerKind,
}

fn push_or_coalesce(out: &mut Vec<OverviewMarker>, row: usize, kind: OverviewMarkerKind) {
    if let Some(last) = out.last_mut()
        && last.kind == kind
        && last.end_row == row
    {
        last.end_row = row + 1;
        return;
    }
    out.push(OverviewMarker {
        start_row: row,
        end_row: row + 1,
        kind,
    });
}

/// Build vertical scrollbar overview markers for 2-Way Side-by-Side rows (Compact and Non-Compact).
pub(crate) fn build_sbs_overview_markers(rows: &[SideBySideRow]) -> Vec<OverviewMarker> {
    let mut out = Vec::new();
    for (idx, row) in rows.iter().enumerate() {
        let SideBySideRow::LinePair {
            is_modified_pair,
            left,
            right,
            ..
        } = row
        else {
            continue;
        };
        let l_changed = left.as_ref().is_some_and(|c| c.kind != DiffLineKind::Context);
        let r_changed = right.as_ref().is_some_and(|c| c.kind != DiffLineKind::Context);
        if !l_changed && !r_changed {
            continue;
        }
        let is_moved = left.as_ref().is_some_and(|c| c.moved_group_id.is_some())
            || right.as_ref().is_some_and(|c| c.moved_group_id.is_some());
        let kind = if is_moved {
            OverviewMarkerKind::Moved
        } else if *is_modified_pair || (l_changed && r_changed) {
            OverviewMarkerKind::BothModified
        } else if l_changed {
            OverviewMarkerKind::LeftDeletion
        } else {
            OverviewMarkerKind::RightAddition
        };
        push_or_coalesce(&mut out, idx, kind);
    }
    out
}

/// Build vertical scrollbar overview markers for 3-Way Comparison / Conflict Solver (`Ours | Merged | Theirs`).
pub(crate) fn build_3way_overview_markers(proj: &ThreeWayPaneProjection) -> Vec<OverviewMarker> {
    let mut out = Vec::with_capacity(proj.ribbons.len());
    for span in &proj.ribbons {
        let start_row = span
            .left_range
            .0
            .min(span.center_range.0)
            .min(span.right_range.0);
        let end_row = span
            .left_range
            .1
            .max(span.center_range.1)
            .max(span.right_range.1)
            .max(start_row + 1);
        let kind = if !span.is_resolved {
            OverviewMarkerKind::ThreeWayConflict
        } else {
            let l_end = span.left_range.1.min(proj.left_lines.len());
            let c_end = span.center_range.1.min(proj.center_lines.len());
            let r_end = span.right_range.1.min(proj.right_lines.len());
            let l_slice = &proj.left_lines[span.left_range.0.min(l_end)..l_end];
            let c_slice = &proj.center_lines[span.center_range.0.min(c_end)..c_end];
            let r_slice = &proj.right_lines[span.right_range.0.min(r_end)..r_end];
            let left_differs = l_slice.len() != c_slice.len()
                || l_slice.iter().zip(c_slice).any(|(a, b)| a.text != b.text);
            let right_differs = r_slice.len() != c_slice.len()
                || r_slice.iter().zip(c_slice).any(|(a, b)| a.text != b.text);
            OverviewMarkerKind::ThreeWayResolved {
                left_differs,
                right_differs,
            }
        };
        out.push(OverviewMarker {
            start_row,
            end_row,
            kind,
        });
    }
    out
}

/// Build vertical scrollbar overview markers for the bottom `Merged Result` pane in `LeftRightAboveMerge` layout.
pub(crate) fn build_3way_center_overview_markers(
    proj: &ThreeWayPaneProjection,
) -> Vec<OverviewMarker> {
    proj.ribbons
        .iter()
        .map(|span| {
            let start_row = span.center_range.0;
            let end_row = span.center_range.1.max(start_row + 1);
            let kind = if !span.is_resolved {
                OverviewMarkerKind::ThreeWayConflict
            } else {
                OverviewMarkerKind::ThreeWayResolved {
                    left_differs: false,
                    right_differs: false,
                }
            };
            OverviewMarker {
                start_row,
                end_row,
                kind,
            }
        })
        .collect()
}

/// Build vertical scrollbar overview markers for Unified diff views.
pub(crate) fn build_unified_overview_markers(
    rows: &[UnifiedDiffRow],
    doc: Option<&FileDiffDocument>,
) -> Vec<OverviewMarker> {
    let Some(diff) = doc else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (idx, row) in rows.iter().enumerate() {
        let UnifiedDiffRow::Line { hunk_idx, line_idx } = *row else {
            continue;
        };
        let Some(line) = diff.hunks.get(hunk_idx).and_then(|h| h.lines.get(line_idx)) else {
            continue;
        };
        if line.moved_group_id.is_some() {
            push_or_coalesce(&mut out, idx, OverviewMarkerKind::Moved);
        } else {
            match line.kind {
                DiffLineKind::Addition => {
                    push_or_coalesce(&mut out, idx, OverviewMarkerKind::UnifiedAddition);
                }
                DiffLineKind::Deletion => {
                    push_or_coalesce(&mut out, idx, OverviewMarkerKind::UnifiedDeletion);
                }
                DiffLineKind::Context => {}
            }
        }
    }
    out
}

fn jump_temp_id(id_salt: impl Hash) -> Id {
    Id::new(("cg_diff_overview_jump_y", id_salt))
}

pub(crate) fn apply_pending_overview_jump(
    ctx: &egui::Context,
    id_salt: impl Hash,
    scroll_area: egui::ScrollArea,
) -> egui::ScrollArea {
    let key = jump_temp_id(id_salt);
    if let Some(target_y) = ctx.data_mut(|d| d.remove_temp::<f32>(key)) {
        scroll_area.vertical_scroll_offset(target_y.max(0.0))
    } else {
        scroll_area
    }
}

fn grab_temp_id(id_salt: impl Hash) -> Id {
    Id::new(("cg_diff_overview_grab_y", id_salt))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn with_diff_overview_bar(
    ui: &mut egui::Ui,
    id_salt: impl Hash + Copy,
    scroll_area: egui::ScrollArea,
    total_w: f32,
    scroll_h: f32,
    row_h: f32,
    total_rows: usize,
    markers: &[OverviewMarker],
    palette: &ThemePalette,
    run_scroll: impl FnOnce(&mut egui::Ui, egui::ScrollArea) -> DiffScrollMetrics,
) {
    let outer_w = total_w.max(60.0);
    let content_w = (outer_w - DIFF_OVERVIEW_BAR_W).max(40.0);
    let (outer_rect, _) = ui.allocate_exact_size(Vec2::new(outer_w, scroll_h), Sense::hover());
    let content_rect = Rect::from_min_size(outer_rect.min, Vec2::new(content_w, scroll_h));
    let bar_rect = Rect::from_min_size(
        Pos2::new(outer_rect.min.x + content_w, outer_rect.min.y),
        Vec2::new(DIFF_OVERVIEW_BAR_W, scroll_h),
    );

    let mut metrics = None;
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(content_rect), |ui| {
        ui.set_clip_rect(content_rect);
        // Zero vertical item spacing BEFORE `show_rows` so `ScrollArea::show_rows` computes exact `total_rows * row_h`.
        ui.spacing_mut().item_spacing.y = 0.0;
        let sa = apply_pending_overview_jump(ui.ctx(), id_salt, scroll_area)
            .max_width(content_w)
            .max_height(scroll_h)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
        metrics = Some(run_scroll(ui, sa));
    });

    if let Some(mut m) = metrics {
        paint_optional_h_scrollbar(ui, id_salt, content_rect, &mut m, palette);
        paint_and_interact_overview_bar(
            ui,
            id_salt,
            bar_rect,
            total_rows,
            row_h,
            &mut m,
            markers,
            palette,
        );
    }
}

fn paint_optional_h_scrollbar(
    ui: &mut egui::Ui,
    id_salt: impl Hash + Copy,
    content_rect: Rect,
    metrics: &mut DiffScrollMetrics,
    palette: &ThemePalette,
) {
    let vp_w = metrics.inner_rect.width().max(1.0);
    let content_w = metrics.content_size.x;
    if content_w <= vp_w + 1.0 || content_rect.height() <= 24.0 {
        return;
    }
    let bar_h = 7.0;
    let track_r = Rect::from_min_max(
        Pos2::new(content_rect.left() + 2.0, content_rect.bottom() - bar_h - 1.0),
        Pos2::new(content_rect.right() - 2.0, content_rect.bottom() - 1.0),
    );
    let resp = ui.interact(
        track_r,
        ui.id().with(("cg_diff_overview_hbar", id_salt)),
        Sense::click_and_drag(),
    );
    let max_x = (content_w - vp_w).max(0.0);
    let track_w = track_r.width().max(1.0);
    let handle_w = ((vp_w / content_w) * track_w).clamp(24.0, track_w);
    let travel = (track_w - handle_w).max(0.0);
    let frac = if max_x > 0.0 {
        (metrics.state.offset.x / max_x).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let handle_x = track_r.left() + frac * travel;
    let handle_r = Rect::from_min_size(Pos2::new(handle_x, track_r.top()), Vec2::new(handle_w, bar_h));
    let p = ui.painter_at(track_r);
    p.rect_filled(
        track_r,
        CornerRadius::same(3),
        to_color32(palette.bg_recessed).gamma_multiply(0.85),
    );
    let col = if resp.hovered() || resp.dragged() {
        to_color32(palette.text_primary)
    } else {
        to_color32(palette.text_muted).gamma_multiply(0.75)
    };
    p.rect_filled(handle_r, CornerRadius::same(3), col);
    if (resp.clicked() || resp.dragged())
        && let Some(ptr) = resp.interact_pointer_pos()
    {
        let new_x = (ptr.x - handle_w * 0.5 - track_r.left()).clamp(0.0, travel);
        metrics.state.offset.x = if travel > 0.0 {
            (new_x / travel) * max_x
        } else {
            0.0
        };
        metrics.state.store(ui.ctx(), metrics.id);
        ui.ctx().request_repaint();
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_and_interact_overview_bar(
    ui: &mut egui::Ui,
    id_salt: impl Hash + Copy,
    bar_rect: Rect,
    total_rows: usize,
    row_h: f32,
    metrics: &mut DiffScrollMetrics,
    markers: &[OverviewMarker],
    palette: &ThemePalette,
) {
    if bar_rect.width() <= 2.0 || bar_rect.height() <= 8.0 {
        return;
    }
    let resp = ui.interact(
        bar_rect,
        ui.id().with(("cg_diff_overview_rail", id_salt)),
        Sense::click_and_drag(),
    );
    let painter = ui.painter_at(bar_rect);
    painter.rect_filled(bar_rect, CornerRadius::ZERO, to_color32(palette.bg_recessed));
    painter.line_segment(
        [bar_rect.left_top(), bar_rect.left_bottom()],
        Stroke::new(1.0, panel_border_color(palette)),
    );

    let denom_rows = total_rows.max(1) as f32;
    let inner_top = bar_rect.top() + 1.0;
    let inner_bot = (bar_rect.bottom() - 1.0).max(inner_top + 2.0);
    let track_h = inner_bot - inner_top;

    for m in markers {
        paint_single_overview_marker(
            &painter, bar_rect, inner_top, inner_bot, track_h, denom_rows, m, palette,
        );
    }

    let viewport_h = metrics.inner_rect.height().max(1.0);
    let raw_content_h = if metrics.content_size.y > 0.5 {
        metrics.content_size.y
    } else {
        total_rows as f32 * row_h
    };
    let content_h = raw_content_h.max(viewport_h);
    let max_scroll = (content_h - viewport_h).max(0.0);
    let handle_h = ((viewport_h / content_h) * track_h).clamp(18.0, track_h);
    let travel = (track_h - handle_h).max(0.0);
    let scroll_frac = if max_scroll > 0.0 {
        (metrics.state.offset.y / max_scroll).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let handle_y = inner_top + scroll_frac * travel;
    let handle_r = Rect::from_min_size(
        Pos2::new(bar_rect.left() + 1.5, handle_y),
        Vec2::new((bar_rect.width() - 2.5).max(3.0), handle_h),
    );

    if max_scroll > 0.5 {
        let hovering_handle = resp.hovered()
            && ui
                .input(|i| i.pointer.latest_pos())
                .is_some_and(|p| handle_r.contains(p));
        let (fill_alpha, stroke_col) = if resp.is_pointer_button_down_on() {
            (0.46, to_color32(palette.accent))
        } else if hovering_handle || resp.hovered() {
            (0.36, to_color32(palette.text_primary))
        } else {
            (0.24, to_color32(palette.text_muted).gamma_multiply(0.85))
        };
        painter.rect_filled(
            handle_r,
            CornerRadius::same(4),
            to_color32(palette.text_primary).gamma_multiply(fill_alpha),
        );
        painter.rect_stroke(
            handle_r,
            CornerRadius::same(4),
            Stroke::new(1.0, stroke_col),
            StrokeKind::Inside,
        );
    }

    let grab_key = grab_temp_id(id_salt);
    if let Some(ptr) = resp.interact_pointer_pos() {
        let grab_opt = ui.ctx().data_mut(|d| d.get_temp::<f32>(grab_key));
        let target_y = if let Some(grab) = grab_opt {
            let new_handle_top = (ptr.y - grab - inner_top).clamp(0.0, travel);
            if travel > 0.0 {
                (new_handle_top / travel) * max_scroll
            } else {
                0.0
            }
        } else if max_scroll > 0.5 && handle_r.contains(ptr) {
            let grab = ptr.y - handle_r.min.y;
            ui.ctx().data_mut(|d| d.insert_temp(grab_key, grab));
            metrics.state.offset.y
        } else {
            ui.ctx()
                .data_mut(|d| d.insert_temp(grab_key, handle_h * 0.5));
            let frac = ((ptr.y - inner_top) / track_h.max(1.0)).clamp(0.0, 1.0);
            (frac * content_h - viewport_h * 0.5).clamp(0.0, max_scroll)
        };
        metrics.state.offset.y = target_y.clamp(0.0, max_scroll);
        metrics.state.store(ui.ctx(), metrics.id);
        let key = jump_temp_id(id_salt);
        ui.ctx().data_mut(|d| d.insert_temp(key, metrics.state.offset.y));
        ui.ctx().request_repaint();
    } else {
        ui.ctx().data_mut(|d| d.remove::<f32>(grab_key));
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_single_overview_marker(
    painter: &egui::Painter,
    bar_rect: Rect,
    inner_top: f32,
    inner_bot: f32,
    track_h: f32,
    denom_rows: f32,
    m: &OverviewMarker,
    palette: &ThemePalette,
) {
    let min_tick_h = if m.kind == OverviewMarkerKind::ThreeWayConflict {
        4.0
    } else {
        3.0
    };
    let y0 = inner_top + (m.start_row as f32 / denom_rows) * track_h;
    let raw_y1 = inner_top + (m.end_row as f32 / denom_rows) * track_h;
    let h = (raw_y1 - y0).max(min_tick_h);
    let top = y0.min((inner_bot - h).max(inner_top));
    let bot = (top + h).min(inner_bot);

    let x_left = bar_rect.left() + 1.5;
    let x_right = bar_rect.right() - 1.0;
    let x_mid = (x_left + x_right) * 0.5;

    let del_col = to_color32(palette.diff_del_fg);
    let add_col = to_color32(palette.diff_add_fg);
    let move_col = to_color32(palette.accent_indigo);
    let cc = conflict_colors(palette);

    match m.kind {
        OverviewMarkerKind::LeftDeletion => {
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x_left, top), Pos2::new(x_mid, bot)),
                CornerRadius::ZERO,
                del_col,
            );
        }
        OverviewMarkerKind::RightAddition => {
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x_mid, top), Pos2::new(x_right, bot)),
                CornerRadius::ZERO,
                add_col,
            );
        }
        OverviewMarkerKind::BothModified => {
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x_left, top), Pos2::new(x_mid, bot)),
                CornerRadius::ZERO,
                del_col,
            );
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x_mid, top), Pos2::new(x_right, bot)),
                CornerRadius::ZERO,
                add_col,
            );
        }
        OverviewMarkerKind::Moved => {
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x_left, top), Pos2::new(x_right, bot)),
                CornerRadius::ZERO,
                move_col,
            );
        }
        OverviewMarkerKind::UnifiedAddition => {
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x_left, top), Pos2::new(x_right, bot)),
                CornerRadius::ZERO,
                add_col,
            );
        }
        OverviewMarkerKind::UnifiedDeletion => {
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x_left, top), Pos2::new(x_right, bot)),
                CornerRadius::ZERO,
                del_col,
            );
        }
        OverviewMarkerKind::ThreeWayConflict => {
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x_left, top), Pos2::new(x_right, bot)),
                CornerRadius::same(1),
                cc.unresolved_border,
            );
        }
        OverviewMarkerKind::ThreeWayResolved {
            left_differs,
            right_differs,
        } => {
            let third = (x_right - x_left) / 3.0;
            let x1 = x_left + third;
            let x2 = x_left + third * 2.0;
            if left_differs {
                painter.rect_filled(
                    Rect::from_min_max(Pos2::new(x_left, top), Pos2::new(x1, bot)),
                    CornerRadius::ZERO,
                    cc.ours_border,
                );
            }
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x1, top), Pos2::new(x2, bot)),
                CornerRadius::ZERO,
                to_color32(palette.accent_mint),
            );
            if right_differs {
                painter.rect_filled(
                    Rect::from_min_max(Pos2::new(x2, top), Pos2::new(x_right, bot)),
                    CornerRadius::ZERO,
                    cc.theirs_border,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cg_diff::{ConflictChoice, MergeSegment, ThreeWayMergeDocument};
    use std::collections::HashSet;

    #[test]
    fn test_diff_overview_bar_2way_non_compact_and_3way_markers_and_click_jump() {
        let mut old_lines = Vec::new();
        let mut new_lines = Vec::new();
        for i in 1..=120 {
            if i == 15 {
                old_lines.push("removed_only_line()".to_string());
            } else if i == 60 {
                old_lines.push("before_modify()".to_string());
                new_lines.push("after_modify()".to_string());
            } else if i == 105 {
                old_lines.push(format!("line {i}"));
                new_lines.push(format!("line {i}"));
                new_lines.push("added_only_line()".to_string());
            } else {
                old_lines.push(format!("line {i}"));
                new_lines.push(format!("line {i}"));
            }
        }
        let doc = FileDiffDocument::compute(
            "src/demo.rs",
            &(old_lines.join("\n") + "\n"),
            &(new_lines.join("\n") + "\n"),
            3,
        );
        let non_compact_rows = doc.build_side_by_side_rows(&HashSet::new(), false);
        assert!(non_compact_rows.len() >= 100);
        let sbs_markers = build_sbs_overview_markers(&non_compact_rows);
        assert!(sbs_markers.iter().any(|m| m.kind == OverviewMarkerKind::LeftDeletion));
        assert!(sbs_markers.iter().any(|m| m.kind == OverviewMarkerKind::BothModified));
        assert!(sbs_markers.iter().any(|m| m.kind == OverviewMarkerKind::RightAddition));

        let mut conflict_doc = ThreeWayMergeDocument::parse_conflicted_text(
            "src/merge.rs",
            "fn a() {}\n<<<<<<< HEAD\nlet x = 1;\n=======\nlet x = 2;\n>>>>>>> branch\nfn b() {}\n<<<<<<< HEAD\nlet y = 10;\n=======\nlet y = 20;\n>>>>>>> branch\n",
        );
        if let Some(MergeSegment::Conflict(c)) = conflict_doc.segments.last_mut() {
            c.choice = ConflictChoice::TakeTheirs;
        }
        let proj = conflict_doc.project_panes(1, false);
        let tw_markers = build_3way_overview_markers(&proj);
        assert_eq!(tw_markers.len(), 2);
        assert_eq!(tw_markers[0].kind, OverviewMarkerKind::ThreeWayConflict);
        assert!(matches!(
            tw_markers[1].kind,
            OverviewMarkerKind::ThreeWayResolved {
                left_differs: true,
                right_differs: false
            }
        ));

        let ctx = egui::Context::default();
        let palette = ThemePalette::dark();
        let mut seen_start = 0usize;
        let render_frame = |ctx: &egui::Context, start_out: &mut usize| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let sa = egui::ScrollArea::vertical().id_salt("ov_jump_test_scroll");
                with_diff_overview_bar(
                    ui,
                    "ov_jump_test_id",
                    sa,
                    500.0,
                    160.0,
                    20.0,
                    200,
                    &sbs_markers,
                    &palette,
                    |ui, sa| {
                        let out = sa.show_rows(ui, 20.0, 200, |ui, range| {
                            *start_out = range.start;
                            for r in range {
                                ui.label(format!("row {r}"));
                            }
                        });
                        assert!(
                            (out.content_size.y - 4000.0).abs() < 1.0,
                            "expected exact 4000.0 content height without item_spacing drift, got {}",
                            out.content_size.y
                        );
                        DiffScrollMetrics::from_output(&out)
                    },
                );
            });
        };
        let _ = ctx.run(Default::default(), |c| render_frame(c, &mut seen_start));
        assert_eq!(seen_start, 0);

        let click_pos = Pos2::new(500.0 - 4.0, 130.0);
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 300.0))),
                events: vec![
                    egui::Event::PointerMoved(click_pos),
                    egui::Event::PointerButton {
                        pos: click_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |c| render_frame(c, &mut seen_start),
        );
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 300.0))),
                events: vec![egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |c| render_frame(c, &mut seen_start),
        );
        let _ = ctx.run(Default::default(), |c| render_frame(c, &mut seen_start));
        assert!(seen_start > 50, "expected scroll jump > 50, got {seen_start}");
    }
}
