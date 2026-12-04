pub(crate) mod changes_dock;
pub(crate) mod changes_unified;
pub(crate) mod commit_dock;
pub(crate) mod commit_ergonomics;
pub(crate) mod files_actions;
pub(crate) mod files_dock;
pub(crate) mod journal_dock;
pub(crate) mod parity_extras;

use eframe::egui::{self, Align, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, Sense, Vec2};

use crate::app::CleverGitApp;
use crate::state::{TileDropZone, TileRow, WorkspaceLayoutState, WorkspaceTile};
use crate::theme::fonts::measure_text_width;
use crate::theme::palette::on_dark_badge;
use crate::theme::to_color32;
use crate::widgets::splitter::{apply_tile_drop, interact_and_paint_splitter, render_tile_drop_overlay};

struct TileGridGeometry {
    tile_placements: Vec<(usize, usize, WorkspaceTile, Rect)>,
    v_splitters: Vec<(usize, usize, Rect, f32)>,
    h_splitters: Vec<(usize, Rect)>,
    usable_h: f32,
}

impl CleverGitApp {
    pub(crate) fn render_working_tree_perspective(&mut self, ui: &mut egui::Ui) {
        self.render_resizable_movable_tile_grid(ui, false);
    }

    pub(crate) fn render_standard_perspective(&mut self, ui: &mut egui::Ui) {
        self.render_standard_window_perspective(ui);
    }

    pub(crate) fn render_resizable_movable_tile_grid_public(
        &mut self,
        ui: &mut egui::Ui,
        is_standard_mode: bool,
    ) {
        self.render_resizable_movable_tile_grid(ui, is_standard_mode);
    }

    fn render_resizable_movable_tile_grid(&mut self, ui: &mut egui::Ui, is_standard_mode: bool) {
        let mut layout_changed = false;
        if self.layout_state.reset_tiles_requested {
            self.layout_state.reset_tiles_requested = false;
            self.layout_state.left_sidebar_width = 255.0;
            self.layout_state.left_sidebar_split_ratio = 0.48;
            if is_standard_mode {
                self.layout_state.std_tile_rows = WorkspaceLayoutState::default_std_tile_rows();
            } else {
                self.layout_state.wt_tile_rows = WorkspaceLayoutState::default_wt_tile_rows();
            }
            layout_changed = true;
        }

        if let Some((src, dst, zone)) = self.layout_state.pending_tile_action.take() {
            let target_rows = if is_standard_mode {
                &mut self.layout_state.std_tile_rows
            } else {
                &mut self.layout_state.wt_tile_rows
            };
            apply_tile_drop(target_rows, src, dst, zone);
            layout_changed = true;
        }

        let workspace_rect = ui.available_rect_before_wrap();
        ui.allocate_rect(workspace_rect, Sense::hover());
        let mut rows = if is_standard_mode {
            self.layout_state.std_tile_rows.clone()
        } else {
            self.layout_state.wt_tile_rows.clone()
        };

        let geom = compute_tile_grid_geometry(workspace_rect, &mut rows, 6.0);
        self.render_tile_grid_panes(ui, &geom.tile_placements);
        layout_changed |= self.interact_tile_grid_splitters(ui, &mut rows, &geom, is_standard_mode);
        layout_changed |= self.handle_tile_drag_and_drop(ui, &mut rows, &geom.tile_placements);

        if is_standard_mode {
            self.layout_state.std_tile_rows = rows;
        } else {
            self.layout_state.wt_tile_rows = rows;
        }
        if layout_changed {
            self.mark_config_dirty(ui.ctx());
        }
    }

    fn render_tile_grid_panes(
        &mut self,
        ui: &mut egui::Ui,
        placements: &[(usize, usize, WorkspaceTile, Rect)],
    ) {
        let ctx = ui.ctx().clone();
        for &(_r_idx, _c_idx, tile_kind, tile_rect) in placements {
            if CleverGitApp::pointer_pressed_in_rect(&ctx, tile_rect) {
                match tile_kind {
                    WorkspaceTile::Files => {
                        let st = self
                            .selection
                            .files_focus_staged
                            .unwrap_or(self.selection.selected_file_staged);
                        self.focus_files_table(&ctx, st);
                    }
                    WorkspaceTile::Changes | WorkspaceTile::Commit => {
                        self.clear_all_tile_list_focus();
                    }
                    WorkspaceTile::Journal => {
                        self.focus_journal(&ctx);
                    }
                    WorkspaceTile::CommitGraph => {
                        self.focus_commit_graph(&ctx);
                    }
                }
            }
            let mut tile_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(tile_rect)
                    .layout(Layout::top_down(Align::Min)),
            );
            tile_ui.set_clip_rect(tile_rect);

            match tile_kind {
                WorkspaceTile::Files => self.render_smartgit_files_dock(&mut tile_ui, tile_rect.height()),
                WorkspaceTile::Commit => self.render_smartgit_commit_dock(&mut tile_ui, tile_rect.height()),
                WorkspaceTile::Changes => self.render_smartgit_changes_dock(&mut tile_ui, tile_rect.height()),
                WorkspaceTile::Journal => self.render_smartgit_journal_dock(&mut tile_ui, tile_rect.height()),
                WorkspaceTile::CommitGraph => self.render_commit_graph_table(&mut tile_ui, tile_rect.height()),
            }
        }
    }

    fn interact_tile_grid_splitters(
        &self,
        ui: &mut egui::Ui,
        rows: &mut [TileRow],
        geom: &TileGridGeometry,
        is_standard_mode: bool,
    ) -> bool {
        let mut changed = false;
        for &(r_idx, c_idx, v_rect, usable_w) in &geom.v_splitters {
            let dx = interact_and_paint_splitter(
                ui,
                v_rect,
                ("tile_v_splitter", is_standard_mode, r_idx, c_idx),
                true,
                &self.palette,
            );
            if dx.abs() > 0.0 && usable_w > 20.0 {
                let delta_w = dx / usable_w;
                let w_left = rows[r_idx].tiles[c_idx].1;
                let w_right = rows[r_idx].tiles[c_idx + 1].1;
                let sum = w_left + w_right;
                let new_left = (w_left + delta_w).clamp(0.12, (sum - 0.12).max(0.12));
                rows[r_idx].tiles[c_idx].1 = new_left;
                rows[r_idx].tiles[c_idx + 1].1 = (sum - new_left).max(0.12);
                changed = true;
            }
        }

        for &(r_idx, h_rect) in &geom.h_splitters {
            let dy = interact_and_paint_splitter(
                ui,
                h_rect,
                ("tile_h_splitter", is_standard_mode, r_idx),
                false,
                &self.palette,
            );
            if dy.abs() > 0.0 && geom.usable_h > 20.0 {
                let delta_h = dy / geom.usable_h;
                let h_top = rows[r_idx].height_weight;
                let h_bot = rows[r_idx + 1].height_weight;
                let sum = h_top + h_bot;
                let new_top = (h_top + delta_h).clamp(0.12, (sum - 0.12).max(0.12));
                rows[r_idx].height_weight = new_top;
                rows[r_idx + 1].height_weight = (sum - new_top).max(0.12);
                changed = true;
            }
        }
        changed
    }

    fn handle_tile_drag_and_drop(
        &mut self,
        ui: &egui::Ui,
        rows: &mut Vec<TileRow>,
        placements: &[(usize, usize, WorkspaceTile, Rect)],
    ) -> bool {
        let Some(src_tile) = self.layout_state.dragging_tile else {
            return false;
        };
        let pointer_pos = ui.ctx().pointer_interact_pos();
        let hovered_drop = pointer_pos.and_then(|pos| find_hovered_tile_drop(src_tile, pos, placements));

        if let Some((dst_tile, zone, preview_rect)) = hovered_drop {
            render_tile_drop_overlay(ui, src_tile, dst_tile, zone, preview_rect, &self.palette);
        }

        let tr = crate::app::active_i18n(ui.ctx());
        if let Some(pos) = pointer_pos {
            let overlay_painter = ui.ctx().layer_painter(egui::LayerId::new(
                egui::Order::Tooltip,
                egui::Id::new("tile_drag_cursor_badge"),
            ));
            let tile_lbl = crate::widgets::splitter::localized_tile_label(src_tile, tr);
            let badge_txt = format!("{} {tile_lbl}", tr.ws_moving_tile);
            let font = FontId::new(11.5, FontFamily::Proportional);
            let badge_w = (measure_text_width(ui, font.clone(), &badge_txt) + 18.0).max(110.0);
            let badge_rect = Rect::from_min_size(Pos2::new(pos.x + 12.0, pos.y + 12.0), Vec2::new(badge_w, 22.0));
            overlay_painter.rect_filled(badge_rect, CornerRadius::same(4), to_color32(self.palette.accent));
            overlay_painter.text(
                badge_rect.center(),
                egui::Align2::CENTER_CENTER,
                badge_txt,
                font,
                on_dark_badge(&self.palette),
            );
        }

        let mut changed = false;
        if !ui.ctx().input(|i| i.pointer.any_down()) {
            if let Some((dst_tile, zone, _)) = hovered_drop {
                apply_tile_drop(rows, src_tile, dst_tile, zone);
                self.modals.status_toast =
                    crate::widgets::splitter::localized_drop_zone_desc(zone, src_tile, dst_tile, tr);
                changed = true;
            }
            self.layout_state.dragging_tile = None;
        }
        changed
    }
}

fn compute_tile_grid_geometry(
    workspace_rect: Rect,
    rows: &mut [TileRow],
    splitter_size: f32,
) -> TileGridGeometry {
    let num_rows = rows.len().max(1);
    let row_weight_sum: f32 = rows.iter().map(|r| r.height_weight.max(0.08)).sum();
    for r in rows.iter_mut() {
        r.height_weight = r.height_weight.max(0.08) / row_weight_sum.max(0.001);
    }
    let total_h_splitters = splitter_size * (num_rows.saturating_sub(1) as f32);
    let usable_h = (workspace_rect.height() - total_h_splitters).max(160.0);

    let mut tile_placements = Vec::new();
    let mut v_splitters = Vec::new();
    let mut h_splitters = Vec::new();
    let mut y_cursor = workspace_rect.top();

    for (r_idx, row) in rows.iter_mut().enumerate() {
        let row_h = if r_idx + 1 == num_rows {
            (workspace_rect.bottom() - y_cursor).max(60.0)
        } else {
            (usable_h * row.height_weight).max(60.0)
        };
        let num_cols = row.tiles.len().max(1);
        let col_weight_sum: f32 = row.tiles.iter().map(|(_, w)| w.max(0.10)).sum();
        for (_, w) in &mut row.tiles {
            *w = w.max(0.10) / col_weight_sum.max(0.001);
        }
        let usable_w = (workspace_rect.width() - splitter_size * (num_cols.saturating_sub(1) as f32)).max(160.0);
        let mut x_cursor = workspace_rect.left();

        for (c_idx, &(tile_kind, weight)) in row.tiles.iter().enumerate() {
            let tile_w = if c_idx + 1 == num_cols {
                (workspace_rect.right() - x_cursor).max(80.0)
            } else {
                (usable_w * weight).max(80.0)
            };
            let tile_rect = Rect::from_min_size(Pos2::new(x_cursor, y_cursor), Vec2::new(tile_w, row_h));
            tile_placements.push((r_idx, c_idx, tile_kind, tile_rect));
            x_cursor += tile_w;
            if c_idx + 1 < num_cols {
                let v_rect = Rect::from_min_size(Pos2::new(x_cursor, y_cursor), Vec2::new(splitter_size, row_h));
                v_splitters.push((r_idx, c_idx, v_rect, usable_w));
                x_cursor += splitter_size;
            }
        }
        y_cursor += row_h;
        if r_idx + 1 < num_rows {
            let h_rect = Rect::from_min_size(Pos2::new(workspace_rect.left(), y_cursor), Vec2::new(workspace_rect.width(), splitter_size));
            h_splitters.push((r_idx, h_rect));
            y_cursor += splitter_size;
        }
    }

    TileGridGeometry {
        tile_placements,
        v_splitters,
        h_splitters,
        usable_h,
    }
}

fn find_hovered_tile_drop(
    src_tile: WorkspaceTile,
    pos: Pos2,
    placements: &[(usize, usize, WorkspaceTile, Rect)],
) -> Option<(WorkspaceTile, TileDropZone, Rect)> {
    for &(_r, _c, dst_tile, rect) in placements {
        if dst_tile == src_tile || !rect.contains(pos) {
            continue;
        }
        let rx = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let ry = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let (zone, preview) = if ry < 0.22 {
            (
                TileDropZone::InsertRowAbove,
                Rect::from_min_size(rect.min, Vec2::new(rect.width(), rect.height() * 0.28)),
            )
        } else if ry > 0.78 {
            (
                TileDropZone::InsertRowBelow,
                Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - rect.height() * 0.28), rect.max),
            )
        } else if rx < 0.25 {
            (
                TileDropZone::DockLeft,
                Rect::from_min_size(rect.min, Vec2::new(rect.width() * 0.45, rect.height())),
            )
        } else if rx > 0.75 {
            (
                TileDropZone::DockRight,
                Rect::from_min_max(Pos2::new(rect.right() - rect.width() * 0.45, rect.top()), rect.max),
            )
        } else {
            (TileDropZone::Swap, rect.shrink(4.0))
        };
        return Some((dst_tile, zone, preview));
    }
    None
}
