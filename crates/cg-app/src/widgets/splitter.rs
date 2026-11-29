use cg_core::{ThemePalette, WindowPerspective};
use eframe::egui::{
    self, Align2, CornerRadius, FontFamily, FontId, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, Vec2,
};

use crate::state::{TileDropZone, TileRow, WorkspaceLayoutState, WorkspaceTile};
use crate::theme::fonts::{measure_text_width, truncate_text_to_width};
use crate::theme::palette::{on_dark_badge, overlay_pill_bg, panel_border_color};
use crate::theme::to_color32;
use crate::widgets::{apply_accessible_button, paint_clipped_text, paint_focus_ring};

/// Measure the full interactive width of an egui button/selectable_label with padding.
pub(crate) fn measure_button_width(ui: &egui::Ui, text: &str, font: Option<FontId>) -> f32 {
    let font_id = font.unwrap_or_else(|| {
        ui.style()
            .text_styles
            .get(&egui::TextStyle::Button)
            .cloned()
            .unwrap_or_else(|| FontId::new(14.0, FontFamily::Proportional))
    });
    measure_text_width(ui, font_id, text) + 2.0 * ui.spacing().button_padding.x + 2.0
}

/// Measure fixed non-title chrome width consumed by a tile header (`Frame` margins + grip + `::` + gaps).
pub(crate) fn tile_header_chrome_w(ui: &egui::Ui) -> f32 {
    let menu_btn_w = measure_button_width(ui, "::", None);
    let gap = ui.spacing().item_spacing.x;
    16.0 + 14.0 + gap + menu_btn_w + gap + 4.0
}

/// Paint an interactive horizontal or vertical splitter bar and return its drag delta.
pub(crate) fn interact_and_paint_splitter(
    ui: &mut egui::Ui,
    rect: Rect,
    id_source: impl std::hash::Hash,
    is_vertical_bar: bool,
    palette: &ThemePalette,
) -> f32 {
    let resp = ui.interact(rect, ui.id().with(id_source), Sense::drag());
    let active = resp.hovered() || resp.dragged();
    if active {
        ui.ctx().set_cursor_icon(if is_vertical_bar {
            egui::CursorIcon::ResizeHorizontal
        } else {
            egui::CursorIcon::ResizeVertical
        });
    }

    let bg_col = if active {
        to_color32(palette.accent).gamma_multiply(0.24)
    } else {
        to_color32(palette.bg_secondary)
    };
    ui.painter().rect_filled(rect, CornerRadius::ZERO, bg_col);

    let grip_col = if active {
        to_color32(palette.accent)
    } else {
        to_color32(palette.text_muted).gamma_multiply(0.65)
    };
    let border_col = panel_border_color(palette);
    let c = rect.center();

    if is_vertical_bar {
        ui.painter().line_segment(
            [Pos2::new(c.x, rect.top()), Pos2::new(c.x, rect.bottom())],
            Stroke::new(1.0, border_col),
        );
        let pill = Rect::from_center_size(c, Vec2::new(3.0, 26.0_f32.min(rect.height() * 0.5)));
        ui.painter().rect_filled(pill, CornerRadius::same(2), grip_col);
        if resp.dragged() { resp.drag_delta().x } else { 0.0 }
    } else {
        ui.painter().line_segment(
            [Pos2::new(rect.left(), c.y), Pos2::new(rect.right(), c.y)],
            Stroke::new(1.0, border_col),
        );
        let pill = Rect::from_center_size(c, Vec2::new(28.0_f32.min(rect.width() * 0.5), 3.0));
        ui.painter().rect_filled(pill, CornerRadius::same(2), grip_col);
        if resp.dragged() { resp.drag_delta().y } else { 0.0 }
    }
}

/// Render a draggable 6-dot tile grip + measured title + layout move menu inside a tile header bar.
pub(crate) fn render_tile_header_grip(
    ui: &mut egui::Ui,
    layout: &mut WorkspaceLayoutState,
    palette: &ThemePalette,
    perspective: WindowPerspective,
    tile: WorkspaceTile,
    display_title: &str,
    max_title_w: f32,
) {
    let grip_w = 14.0;
    let font = FontId::new(12.0, FontFamily::Proportional);
    let measured_w = measure_text_width(ui, font.clone(), display_title) + 8.0;
    let text_w = measured_w.min(max_title_w.max(24.0)).max(24.0);
    let clipped_title = truncate_text_to_width(ui, display_title, &font, (text_w - 8.0).max(12.0));
    let (grip_rect, grip_resp) =
        ui.allocate_exact_size(Vec2::new(grip_w + text_w, 18.0), Sense::click_and_drag());

    let is_being_dragged = layout.dragging_tile == Some(tile);
    if grip_resp.hovered() || is_being_dragged {
        ui.ctx().set_cursor_icon(if is_being_dragged {
            egui::CursorIcon::Grabbing
        } else {
            egui::CursorIcon::Grab
        });
        ui.painter().rect_filled(
            grip_rect,
            CornerRadius::same(3),
            to_color32(palette.accent).gamma_multiply(0.18),
        );
    }

    let dot_col = if grip_resp.hovered() || is_being_dragged {
        to_color32(palette.accent)
    } else {
        to_color32(palette.text_muted)
    };
    let gx0 = grip_rect.left() + 4.0;
    let gy0 = grip_rect.center().y - 4.0;
    for row in 0..3 {
        for col in 0..2 {
            ui.painter().circle_filled(
                Pos2::new(gx0 + (col as f32) * 4.0, gy0 + (row as f32) * 4.0),
                1.2,
                dot_col,
            );
        }
    }

    let title_clip = Rect::from_min_max(
        Pos2::new(grip_rect.left() + grip_w, grip_rect.top()),
        grip_rect.max,
    );
    paint_clipped_text(
        ui,
        title_clip,
        Pos2::new(grip_rect.left() + grip_w, grip_rect.center().y),
        Align2::LEFT_CENTER,
        &clipped_title,
        font,
        to_color32(palette.text_primary),
    );

    let tr = crate::app::active_i18n(ui.ctx());
    if grip_resp.drag_started() || grip_resp.dragged() {
        layout.dragging_tile = Some(tile);
    }

    apply_accessible_button(
        &grip_resp,
        display_title,
        Some(is_being_dragged),
        true,
    );
    if grip_resp.has_focus() {
        paint_focus_ring(ui, grip_rect, CornerRadius::same(3), palette);
    }

    let hover_tip = if clipped_title != display_title {
        format!("{display_title}\n{}", tr.tile_drag_tooltip)
    } else {
        tr.tile_drag_tooltip.to_string()
    };
    grip_resp.clone().on_hover_text(hover_tip);

    let all_tiles = if perspective == WindowPerspective::Standard {
        &[
            WorkspaceTile::Files,
            WorkspaceTile::Changes,
            WorkspaceTile::CommitGraph,
            WorkspaceTile::Commit,
        ][..]
    } else {
        &[
            WorkspaceTile::Files,
            WorkspaceTile::Commit,
            WorkspaceTile::Changes,
            WorkspaceTile::Journal,
        ][..]
    };

    grip_resp.context_menu(|ui| render_tile_move_menu(ui, layout, tile, all_tiles, tr));
    let menu_resp = ui
        .menu_button("::", |ui| render_tile_move_menu(ui, layout, tile, all_tiles, tr))
        .response;
    apply_accessible_button(
        &menu_resp,
        display_title,
        None,
        true,
    );
    if menu_resp.has_focus() {
        paint_focus_ring(ui, menu_resp.rect, CornerRadius::same(3), palette);
    }
    menu_resp.on_hover_text(tr.tile_menu_tip);
}

pub(crate) fn localized_tile_label(tile: WorkspaceTile, tr: &'static cg_core::I18n) -> &'static str {
    match tile {
        WorkspaceTile::Files => tr.dock_files,
        WorkspaceTile::Commit => tr.dock_commit,
        WorkspaceTile::Changes => tr.dock_changes,
        WorkspaceTile::Journal => tr.dock_journal,
        WorkspaceTile::CommitGraph => tr.dock_commit_graph,
    }
}

pub(crate) fn localized_drop_zone_desc(
    zone: TileDropZone,
    src_tile: WorkspaceTile,
    dst_tile: WorkspaceTile,
    tr: &'static cg_core::I18n,
) -> String {
    let s = localized_tile_label(src_tile, tr);
    let d = localized_tile_label(dst_tile, tr);
    match zone {
        TileDropZone::Swap => format!("{s}: {} '{d}'", tr.tile_swap_with),
        TileDropZone::DockLeft => format!("{s}: {} '{d}'", tr.tile_dock_left),
        TileDropZone::DockRight => format!("{s}: {} '{d}'", tr.tile_dock_right),
        TileDropZone::InsertRowAbove => format!("{s}: {} '{d}'", tr.tile_row_above),
        TileDropZone::InsertRowBelow => format!("{s}: {} '{d}'", tr.tile_row_below),
    }
}

fn render_tile_move_menu(
    ui: &mut egui::Ui,
    layout: &mut WorkspaceLayoutState,
    tile: WorkspaceTile,
    all_tiles: &[WorkspaceTile],
    tr: &'static cg_core::I18n,
) {
    ui.label(
        RichText::new(localized_tile_label(tile, tr))
            .strong()
            .size(11.5),
    );
    ui.separator();
    for &other in all_tiles {
        if other == tile {
            continue;
        }
        let other_lbl = localized_tile_label(other, tr);
        let choices = [
            (format!("{} '{other_lbl}'", tr.tile_swap_with), TileDropZone::Swap),
            (format!("{} '{other_lbl}'", tr.tile_dock_left), TileDropZone::DockLeft),
            (format!("{} '{other_lbl}'", tr.tile_dock_right), TileDropZone::DockRight),
            (format!("{} '{other_lbl}'", tr.tile_row_above), TileDropZone::InsertRowAbove),
            (format!("{} '{other_lbl}'", tr.tile_row_below), TileDropZone::InsertRowBelow),
        ];
        for (lbl, zone) in choices {
            if ui.button(lbl).clicked() {
                layout.pending_tile_action = Some((tile, other, zone));
                ui.close_menu();
            }
        }
        ui.separator();
    }
    if ui.button(tr.hdr_reset_tile_layout).clicked() {
        layout.reset_tiles_requested = true;
        ui.close_menu();
    }
}

/// Paint the docking drop preview overlay with real measured pill width (zero character-multiplier heuristics).
pub(crate) fn render_tile_drop_overlay(
    ui: &egui::Ui,
    src_tile: WorkspaceTile,
    dst_tile: WorkspaceTile,
    zone: TileDropZone,
    preview_rect: Rect,
    palette: &ThemePalette,
) {
    let tr = crate::app::active_i18n(ui.ctx());
    let overlay_painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("tile_dock_overlay"),
    ));
    let accent = to_color32(palette.accent);
    overlay_painter.rect_filled(
        preview_rect,
        CornerRadius::same(4),
        accent.gamma_multiply(0.28),
    );
    overlay_painter.rect_stroke(
        preview_rect,
        CornerRadius::same(4),
        Stroke::new(2.0, accent),
        StrokeKind::Inside,
    );
    let desc = localized_drop_zone_desc(zone, src_tile, dst_tile, tr);
    let font = FontId::new(12.0, FontFamily::Proportional);
    let pill_w = (measure_text_width(ui, font.clone(), &desc) + 24.0).max(140.0);
    let pill_rect = Rect::from_center_size(preview_rect.center(), Vec2::new(pill_w, 26.0));
    overlay_painter.rect_filled(pill_rect, CornerRadius::same(4), overlay_pill_bg(palette));
    overlay_painter.rect_stroke(
        pill_rect,
        CornerRadius::same(4),
        Stroke::new(1.2, accent),
        StrokeKind::Inside,
    );
    overlay_painter.text(
        pill_rect.center(),
        Align2::CENTER_CENTER,
        desc,
        font,
        on_dark_badge(palette),
    );
}

/// Mutate `rows` to move or swap `src_tile` onto `dst_tile` according to `zone`.
pub(crate) fn apply_tile_drop(
    rows: &mut Vec<TileRow>,
    src_tile: WorkspaceTile,
    dst_tile: WorkspaceTile,
    zone: TileDropZone,
) {
    if src_tile == dst_tile {
        return;
    }

    if zone == TileDropZone::Swap {
        let mut src_pos = None;
        let mut dst_pos = None;
        for (r_idx, row) in rows.iter().enumerate() {
            for (c_idx, (t, _)) in row.tiles.iter().enumerate() {
                if *t == src_tile {
                    src_pos = Some((r_idx, c_idx));
                }
                if *t == dst_tile {
                    dst_pos = Some((r_idx, c_idx));
                }
            }
        }
        if let (Some((sr, sc)), Some((dr, dc))) = (src_pos, dst_pos) {
            rows[sr].tiles[sc].0 = dst_tile;
            rows[dr].tiles[dc].0 = src_tile;
        }
        return;
    }

    for row in rows.iter_mut() {
        if let Some(pos) = row.tiles.iter().position(|(t, _)| *t == src_tile) {
            row.tiles.remove(pos);
            let sum: f32 = row.tiles.iter().map(|(_, w)| *w).sum();
            if sum > 0.001 {
                for (_, w) in &mut row.tiles {
                    *w /= sum;
                }
            }
            break;
        }
    }
    rows.retain(|r| !r.tiles.is_empty());

    let dst_loc = rows.iter().enumerate().find_map(|(r_idx, row)| {
        row.tiles
            .iter()
            .position(|(t, _)| *t == dst_tile)
            .map(|c_idx| (r_idx, c_idx))
    });
    let Some((dr, dc)) = dst_loc else {
        rows.push(TileRow {
            height_weight: 0.30,
            tiles: vec![(src_tile, 1.0)],
        });
        return;
    };

    match zone {
        TileDropZone::DockLeft => {
            let half = (rows[dr].tiles[dc].1 * 0.5).max(0.15);
            rows[dr].tiles[dc].1 = half;
            rows[dr].tiles.insert(dc, (src_tile, half));
        }
        TileDropZone::DockRight => {
            let half = (rows[dr].tiles[dc].1 * 0.5).max(0.15);
            rows[dr].tiles[dc].1 = half;
            rows[dr].tiles.insert(dc + 1, (src_tile, half));
        }
        TileDropZone::InsertRowAbove => {
            rows.insert(
                dr,
                TileRow {
                    height_weight: 0.32,
                    tiles: vec![(src_tile, 1.0)],
                },
            );
        }
        TileDropZone::InsertRowBelow => {
            rows.insert(
                dr + 1,
                TileRow {
                    height_weight: 0.32,
                    tiles: vec![(src_tile, 1.0)],
                },
            );
        }
        TileDropZone::Swap => {}
    }

    let r_sum: f32 = rows.iter().map(|r| r.height_weight).sum();
    if r_sum > 0.001 {
        for r in rows.iter_mut() {
            r.height_weight /= r_sum;
        }
    }
}
