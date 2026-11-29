use cg_core::{I18n, WindowPerspective};
use cg_git::FileChangeKind;
use eframe::egui::{
    self, Align, Align2, CornerRadius, FontFamily, FontId, Key, Layout, Order, Rect, RichText,
    Sense, Stroke, StrokeKind, Vec2,
};

use crate::app::CleverGitApp;
use crate::state::{PendingConfirmAction, WorkspaceTile};
use crate::theme::fonts::{measure_text_width, truncate_text_to_width};
use crate::theme::palette::{dock_header_bg, on_dark_badge, panel_border_color};
use crate::theme::to_color32;
use crate::widgets::file_table::{
    FileDragPayload, FileTableAction, render_three_col_file_table_multi,
};
use crate::widgets::splitter::{
    interact_and_paint_splitter, measure_button_width, render_tile_header_grip,
    tile_header_chrome_w,
};
use crate::widgets::{apply_accessible_button, paint_focus_ring};
use crate::worker::{LocalGitOp, MutationPostHint};

impl CleverGitApp {
    pub(crate) fn render_smartgit_files_dock(&mut self, ui: &mut egui::Ui, height: f32) {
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
                    let header_h = self.render_files_dock_header(ui, &ctx, w, header_bg, tr);
                    let snap_gen = self.caches.snapshot_generation;
                    self.caches.file_filter.ensure_updated(
                        &self.snapshot.files,
                        self.layout_state.selected_directory.as_deref(),
                        &self.config.file_filter,
                        snap_gen,
                        self.selection.wt_file_sort,
                        self.selection.staged_file_sort,
                    );

                    self.handle_files_keyboard_nav(&ctx);
                    let has_batch = self.selection.selected_file_paths.len() > 1;
                    let batch_h = if has_batch { 24.0 } else { 0.0 };
                    let body_h = (height - header_h - batch_h - 4.0).max(56.0);

                    if self.config.file_filter.split_staged_table {
                        self.render_split_files_tables(ui, &ctx, body_h);
                    } else {
                        self.render_three_col_file_table_slot(
                            ui,
                            "unified_files_table",
                            2,
                            false,
                            body_h,
                        );
                    }
                    if has_batch {
                        self.render_files_batch_strip(ui, &ctx, tr);
                    }
                    self.render_files_parity_footer(ui, &ctx, tr);
                });
            });
    }

    fn render_split_files_tables(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, body_h: f32) {
        self.layout_state.files_split_ratio =
            self.layout_state.files_split_ratio.clamp(0.20, 0.80);
        let split_bar_h = 5.0;
        let usable_h = (body_h - split_bar_h).max(50.0);
        let top_h = (usable_h * self.layout_state.files_split_ratio).max(28.0);
        let bot_h = (usable_h - top_h).max(28.0);
        let avail_w = ui.available_width();

        let wt_resp = ui.allocate_ui_with_layout(
            Vec2::new(avail_w, top_h),
            Layout::top_down(Align::Min),
            |ui| {
                self.render_three_col_file_table_slot(ui, "wt_upper_table", 0, false, top_h);
            },
        );
        let wt_rect = wt_resp.response.rect;

        let (s_rect, _) =
            ui.allocate_exact_size(Vec2::new(avail_w, split_bar_h), Sense::hover());
        let dy = interact_and_paint_splitter(
            ui,
            s_rect,
            "files_wt_staged_splitter",
            false,
            &self.palette,
        );
        if dy.abs() > 0.0 {
            self.layout_state.files_split_ratio =
                (self.layout_state.files_split_ratio + dy / usable_h).clamp(0.20, 0.80);
            self.mark_config_dirty(ctx);
        }

        let staged_resp = ui.allocate_ui_with_layout(
            Vec2::new(avail_w, bot_h),
            Layout::top_down(Align::Min),
            |ui| {
                self.render_three_col_file_table_slot(ui, "staged_lower_table", 1, true, bot_h);
            },
        );
        let staged_rect = staged_resp.response.rect;

        self.handle_internal_file_drag_drop(ui, ctx, wt_rect, staged_rect);
    }

    fn handle_internal_file_drag_drop(
        &mut self,
        ui: &egui::Ui,
        ctx: &egui::Context,
        wt_rect: Rect,
        staged_rect: Rect,
    ) {
        let Some(payload) = egui::DragAndDrop::payload::<FileDragPayload>(ctx) else {
            return;
        };
        let tr = self.config.i18n();
        let pointer_pos = ctx.pointer_interact_pos();
        let n = payload.paths.len();
        if let Some(pos) = pointer_pos {
            let badge_txt = if payload.from_staged {
                format!("{} ({n})", tr.tb_unstage)
            } else {
                format!("{} ({n})", tr.tb_stage)
            };
            let badge_col = if payload.from_staged {
                to_color32(self.palette.accent_amber)
            } else {
                to_color32(self.palette.accent_mint)
            };
            let p = ctx.layer_painter(egui::LayerId::new(Order::Tooltip, ui.id().with("file_dnd_badge")));
            let r = Rect::from_min_size(pos + Vec2::new(12.0, 12.0), Vec2::new(124.0, 22.0));
            p.rect_filled(r, CornerRadius::same(4), badge_col);
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                badge_txt,
                FontId::new(11.0, FontFamily::Proportional),
                on_dark_badge(&self.palette),
            );
        }

        let target_rect = if payload.from_staged { wt_rect } else { staged_rect };
        let target_col = if payload.from_staged {
            to_color32(self.palette.accent_amber)
        } else {
            to_color32(self.palette.accent_mint)
        };
        let hovered = pointer_pos.is_some_and(|p| target_rect.contains(p));
        let alpha = if hovered { 0.16 } else { 0.06 };
        ui.painter()
            .rect_filled(target_rect, CornerRadius::same(4), target_col.gamma_multiply(alpha));
        ui.painter().rect_stroke(
            target_rect,
            CornerRadius::same(4),
            Stroke::new(if hovered { 2.0 } else { 1.0 }, target_col),
            StrokeKind::Inside,
        );
        if hovered {
            let pill_txt = if payload.from_staged {
                format!("{} ({n})", tr.files_drop_to_unstage)
            } else {
                format!("{} ({n})", tr.files_drop_to_stage)
            };
            let pill_r = Rect::from_center_size(target_rect.center(), Vec2::new(150.0, 24.0));
            ui.painter().rect_filled(pill_r, CornerRadius::same(6), target_col);
            ui.painter().text(
                pill_r.center(),
                Align2::CENTER_CENTER,
                pill_txt,
                FontId::new(11.5, FontFamily::Proportional),
                on_dark_badge(&self.palette),
            );
        }

        if hovered
            && ctx.input(|i| i.pointer.any_released())
            && let Some(taken) = egui::DragAndDrop::take_payload::<FileDragPayload>(ctx)
            && let Some(repo) = self.config.active_repo_path.clone()
        {
            let paths = taken.paths.clone();
            let count = taken.paths.len();
            if taken.from_staged {
                self.dispatch_local_git_action(
                    ctx,
                    LocalGitOp::UnstageFiles { repo, paths },
                    tr.tb_unstage,
                    format!("{} ({count})", tr.tb_unstage),
                    MutationPostHint::None,
                );
            } else {
                self.dispatch_local_git_action(
                    ctx,
                    LocalGitOp::StageFiles { repo, paths },
                    tr.tb_stage,
                    format!("{} ({count})", tr.tb_stage),
                    MutationPostHint::None,
                );
            }
        }
    }

    fn render_files_batch_strip(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, tr: &'static I18n) {
        let count = self.selection.selected_file_paths.len();
        let staged_ctx = if self.config.file_filter.split_staged_table {
            self.selection.files_focus_staged.unwrap_or(self.selection.selected_file_staged)
        } else {
            false
        };
        let paths: Vec<String> = self.selection.selected_file_paths.iter().cloned().collect();
        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_secondary))
            .inner_margin(egui::Margin::symmetric(8, 2))
            .show(ui, |ui| {
                ui.set_min_height(22.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{count} {}", tr.files_selected_count))
                            .strong()
                            .size(11.0)
                            .color(to_color32(self.palette.accent)),
                    );
                    if !staged_ctx {
                        let st_btn = ui.small_button(tr.files_stage_selected);
                        apply_accessible_button(&st_btn, tr.files_stage_selected, None, true);
                        if st_btn.has_focus() {
                            paint_focus_ring(ui, st_btn.rect, CornerRadius::same(4), &self.palette);
                        }
                        if st_btn.clicked()
                            && let Some(repo) = self.config.active_repo_path.clone()
                        {
                            self.dispatch_local_git_action(
                                ctx,
                                LocalGitOp::StageFiles {
                                    repo,
                                    paths: paths.clone(),
                                },
                                tr.files_stage_selected,
                                format!("{} ({count})", tr.tb_stage),
                                MutationPostHint::None,
                            );
                        }
                    } else {
                        let un_btn = ui.small_button(tr.files_unstage_selected);
                        apply_accessible_button(&un_btn, tr.files_unstage_selected, None, true);
                        if un_btn.has_focus() {
                            paint_focus_ring(ui, un_btn.rect, CornerRadius::same(4), &self.palette);
                        }
                        if un_btn.clicked()
                            && let Some(repo) = self.config.active_repo_path.clone()
                        {
                            self.dispatch_local_git_action(
                                ctx,
                                LocalGitOp::UnstageFiles {
                                    repo,
                                    paths: paths.clone(),
                                },
                                tr.files_unstage_selected,
                                format!("{} ({count})", tr.tb_unstage),
                                MutationPostHint::None,
                            );
                        }
                    }
                    let discard_items = self.collect_discard_items_for_selected();
                    if !discard_items.is_empty() {
                        let disc_btn = ui.small_button(tr.files_discard_selected);
                        apply_accessible_button(&disc_btn, tr.files_discard_selected, None, true);
                        if disc_btn.has_focus() {
                            paint_focus_ring(ui, disc_btn.rect, CornerRadius::same(4), &self.palette);
                        }
                        if disc_btn.clicked()
                            && let Some(repo) = self.config.active_repo_path.clone()
                        {
                            self.request_confirmation(PendingConfirmAction::DiscardFiles {
                                repo,
                                items: discard_items,
                            });
                        }
                    }
                });
            });
    }

    fn collect_discard_items_for_selected(&self) -> Vec<(String, bool)> {
        self.selection
            .selected_file_paths
            .iter()
            .filter_map(|p| {
                self.snapshot
                    .files
                    .iter()
                    .find(|f| &f.path == p && !f.is_unchanged())
                    .map(|f| (p.clone(), f.worktree_status == FileChangeKind::Untracked))
            })
            .collect()
    }

    fn handle_files_keyboard_nav(&mut self, ctx: &egui::Context) {
        let Some(focus_staged) = self.selection.files_focus_staged else {
            return;
        };
        if ctx.wants_keyboard_input() {
            return;
        }
        let is_split = self.config.file_filter.split_staged_table;
        let active_staged = if is_split { focus_staged } else { false };
        let indices: Vec<usize> = if is_split {
            if focus_staged {
                self.caches.file_filter.staged_indices.clone()
            } else {
                self.caches.file_filter.wt_indices.clone()
            }
        } else {
            self.caches.file_filter.combined_indices.clone()
        };
        if indices.is_empty() {
            return;
        }

        let (up, down, shift, space, enter, select_all) = ctx.input(|i| {
            let primary = i.modifiers.ctrl || i.modifiers.command;
            (
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.modifiers.shift,
                i.key_pressed(Key::Space),
                i.key_pressed(Key::Enter),
                primary && i.key_pressed(Key::A),
            )
        });

        if select_all {
            self.selection.selected_file_staged = active_staged;
            self.selection.selected_file_paths.clear();
            for &fi in &indices {
                self.selection
                    .selected_file_paths
                    .insert(self.snapshot.files[fi].path.clone());
            }
            if let Some(first_fi) = indices.first() {
                let first_path = self.snapshot.files[*first_fi].path.clone();
                self.selection.selected_file_anchor = Some((active_staged, first_path.clone()));
                self.request_select_working_tree_file(ctx, &first_path, active_staged);
            }
            return;
        }

        if up || down {
            let cur_pos = self
                .selection
                .selected_file_path
                .as_deref()
                .and_then(|p| indices.iter().position(|&fi| self.snapshot.files[fi].path == p))
                .unwrap_or(0);
            let next_pos = if down {
                (cur_pos + 1).min(indices.len() - 1)
            } else {
                cur_pos.saturating_sub(1)
            };
            let next_path = self.snapshot.files[indices[next_pos]].path.clone();
            self.apply_file_select_click(ctx, active_staged, &indices, &next_path, next_pos, false, shift);
            return;
        }

        if space {
            if self.selection.selected_file_paths.len() > 1 {
                let paths: Vec<String> = self.selection.selected_file_paths.iter().cloned().collect();
                let act = if active_staged {
                    FileTableAction::UnstageSelected(paths)
                } else {
                    FileTableAction::StageSelected(paths)
                };
                self.handle_file_table_action(ctx, active_staged, act);
            } else if let Some(path) = self.selection.selected_file_path.clone() {
                let act = if active_staged {
                    FileTableAction::Unstage(path)
                } else {
                    FileTableAction::Stage(path)
                };
                self.handle_file_table_action(ctx, active_staged, act);
            }
        } else if enter && let Some(path) = self.selection.selected_file_path.clone() {
            let is_conflicted = self
                .snapshot
                .files
                .iter()
                .any(|f| f.path == path && f.is_conflicted);
            if is_conflicted {
                self.open_conflict_solver_window(ctx, Some(&path));
            } else {
                self.request_select_working_tree_file(ctx, &path, active_staged);
            }
        }
    }

    fn render_files_dock_header(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        dock_w: f32,
        header_bg: egui::Color32,
        tr: &'static I18n,
    ) -> f32 {
        let chrome_w = tile_header_chrome_w(ui);
        let title_font = FontId::new(12.0, FontFamily::Proportional);
        let title_w = (measure_text_width(ui, title_font, tr.panel_files_short) + 8.0).clamp(38.0, 76.0);
        let toggles_w = measure_button_width(ui, tr.files_split_btn, None)
            + measure_button_width(ui, "?", None)
            + measure_button_width(ui, "U", None)
            + measure_button_width(ui, "S", None)
            + measure_button_width(ui, "M", None)
            + 16.0;
        let filter_sub_w = measure_button_width(ui, tr.files_subdirs_btn, None)
            + measure_button_width(ui, ".*", None)
            + 96.0
            + 10.0;
        let dir_reserve = if self.layout_state.selected_directory.is_some() { 72.0 } else { 0.0 };
        let two_row = dock_w < chrome_w + title_w + toggles_w + filter_sub_w + dir_reserve + 12.0;
        let title_max = title_w.min((dock_w - chrome_w - toggles_w).max(24.0));
        let row1_right_w = if two_row { toggles_w } else { toggles_w + filter_sub_w };
        let clear_btn_w = measure_button_width(ui, "x", None) + 8.0;
        let dir_max_w = dock_w - chrome_w - title_max - row1_right_w - clear_btn_w - 8.0;

        let mut filter_changed = false;
        let regex_valid = self.caches.file_filter.is_valid_regex();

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
                        WorkspaceTile::Files,
                        tr.panel_files_short,
                        title_max,
                    );
                    if let Some(dir) = self.layout_state.selected_directory.clone() {
                        if dir_max_w >= 36.0 {
                            let dir_font = FontId::new(11.0, FontFamily::Proportional);
                            let clipped = truncate_text_to_width(ui, &format!("[{dir}]"), &dir_font, dir_max_w);
                            if !clipped.is_empty() {
                                ui.label(
                                    RichText::new(clipped)
                                        .size(11.0)
                                        .color(to_color32(self.palette.accent)),
                                )
                                .on_hover_text(&dir);
                            }
                        }
                        let clr_btn = ui.small_button("x");
                        apply_accessible_button(&clr_btn, tr.files_clear_dir_filter, None, true);
                        if clr_btn.has_focus() {
                            paint_focus_ring(ui, clr_btn.rect, CornerRadius::same(3), &self.palette);
                        }
                        if clr_btn.on_hover_text(format!("{} ({dir})", tr.files_clear_dir_filter)).clicked() {
                            self.layout_state.selected_directory = None;
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        filter_changed |= self.render_files_status_toggles(ui, tr);
                        if !two_row {
                            filter_changed |= self.render_files_filter_sub_controls(ui, regex_valid, tr, 96.0);
                        }
                    });
                });

                if two_row {
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        filter_changed |= self.render_files_filter_sub_controls(ui, regex_valid, tr, 96.0);
                    });
                }
            });

        if filter_changed {
            self.mark_config_dirty(ctx);
        }
        frame_resp.response.rect.height()
    }

    fn render_files_status_toggles(&mut self, ui: &mut egui::Ui, tr: &'static I18n) -> bool {
        let mut changed = false;
        let palette = &self.palette;
        let toggles: [(&str, &str, &mut bool); 5] = [
            (tr.files_split_btn, tr.files_split_tip, &mut self.config.file_filter.split_staged_table),
            ("?", tr.files_show_untracked, &mut self.config.file_filter.show_untracked),
            ("U", tr.files_show_unchanged, &mut self.config.file_filter.show_unchanged),
            ("S", tr.files_show_staged, &mut self.config.file_filter.show_staged),
            ("M", tr.files_show_modified, &mut self.config.file_filter.show_modified),
        ];
        for (short_lbl, acc_lbl, flag) in toggles {
            let resp = ui.selectable_label(*flag, short_lbl);
            apply_accessible_button(&resp, acc_lbl, Some(*flag), true);
            if resp.has_focus() {
                paint_focus_ring(ui, resp.rect, CornerRadius::same(4), palette);
            }
            if resp.on_hover_text(acc_lbl).clicked() {
                *flag = !*flag;
                changed = true;
            }
        }
        changed
    }

    fn render_files_filter_sub_controls(
        &mut self,
        ui: &mut egui::Ui,
        regex_valid: bool,
        tr: &'static I18n,
        min_input_w: f32,
    ) -> bool {
        let mut changed = false;
        let sub_resp = ui.selectable_label(self.config.file_filter.recursive, tr.files_subdirs_btn);
        apply_accessible_button(
            &sub_resp,
            tr.files_recursive_tip,
            Some(self.config.file_filter.recursive),
            true,
        );
        if sub_resp.has_focus() {
            paint_focus_ring(ui, sub_resp.rect, CornerRadius::same(4), &self.palette);
        }
        if sub_resp
            .on_hover_text(tr.files_recursive_tip)
            .clicked()
        {
            self.config.file_filter.recursive = !self.config.file_filter.recursive;
            changed = true;
        }

        let rx_resp = ui.selectable_label(self.config.file_filter.use_regex, ".*");
        apply_accessible_button(
            &rx_resp,
            tr.files_regex_tip,
            Some(self.config.file_filter.use_regex),
            true,
        );
        if rx_resp.has_focus() {
            paint_focus_ring(ui, rx_resp.rect, CornerRadius::same(4), &self.palette);
        }
        if rx_resp
            .on_hover_text(tr.files_regex_tip)
            .clicked()
        {
            self.config.file_filter.use_regex = !self.config.file_filter.use_regex;
            changed = true;
        }

        let filter_w = (ui.available_width() - 8.0).clamp(min_input_w, 150.0);
        let mut te = egui::TextEdit::singleline(&mut self.config.file_filter.search_query)
            .hint_text(tr.hint_file_filter)
            .desired_width(filter_w);
        if !regex_valid {
            te = te.text_color(to_color32(self.palette.diff_del_fg));
        }
        let te_resp = ui.add(te);
        if !regex_valid {
            te_resp.clone().on_hover_text(tr.files_invalid_regex);
        }
        if te_resp.changed() {
            changed = true;
        }
        changed
    }

    fn render_three_col_file_table_slot(
        &mut self,
        ui: &mut egui::Ui,
        id_salt: &str,
        index_source: u8,
        is_staged_table: bool,
        max_height: f32,
    ) {
        let tr = self.config.i18n();
        let ctx = ui.ctx().clone();
        let indices: Vec<usize> = match index_source {
            0 => self.caches.file_filter.wt_indices.clone(),
            1 => self.caches.file_filter.staged_indices.clone(),
            _ => self.caches.file_filter.combined_indices.clone(),
        };
        let (sel_staged, focus_staged) = if self.config.file_filter.split_staged_table {
            (self.selection.selected_file_staged, self.selection.files_focus_staged)
        } else {
            (false, Some(false))
        };
        let sort = if is_staged_table { self.selection.staged_file_sort } else { self.selection.wt_file_sort };
        let action = render_three_col_file_table_multi(
            ui, id_salt, &indices, &self.snapshot.files, is_staged_table, max_height,
            &self.selection.selected_file_paths, sel_staged, focus_staged, sort, tr, &self.palette,
        );
        if let Some(act) = action {
            match act {
                FileTableAction::SortColumn(col) => {
                    if is_staged_table { self.selection.staged_file_sort.toggle(col); } else { self.selection.wt_file_sort.toggle(col); }
                }
                FileTableAction::SelectClick { path, row_idx, ctrl_or_cmd, shift } => {
                    self.apply_file_select_click(&ctx, is_staged_table, &indices, &path, row_idx, ctrl_or_cmd, shift);
                }
                other => self.handle_file_table_action(&ctx, is_staged_table, other),
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_file_select_click(
        &mut self,
        ctx: &egui::Context,
        is_staged_table: bool,
        indices: &[usize],
        path: &str,
        row_idx: usize,
        ctrl_or_cmd: bool,
        shift: bool,
    ) {
        self.selection.files_focus_staged = Some(is_staged_table);
        self.selection.commit_graph_focused = false;
        if shift
            && let Some((anchor_staged, ref anchor_path)) = self.selection.selected_file_anchor
            && anchor_staged == is_staged_table
            && let Some(anchor_idx) = indices
                .iter()
                .position(|&fi| self.snapshot.files[fi].path == *anchor_path)
        {
            let lo = anchor_idx.min(row_idx);
            let hi = anchor_idx.max(row_idx).min(indices.len().saturating_sub(1));
            self.selection.selected_file_paths.clear();
            for &fi in &indices[lo..=hi] {
                self.selection
                    .selected_file_paths
                    .insert(self.snapshot.files[fi].path.clone());
            }
            self.request_select_working_tree_file(ctx, path, is_staged_table);
            return;
        }

        if ctrl_or_cmd {
            if self.selection.selected_file_staged != is_staged_table {
                self.selection.selected_file_paths.clear();
            }
            if !self.selection.selected_file_paths.remove(path) {
                self.selection.selected_file_paths.insert(path.to_string());
                self.selection.selected_file_anchor = Some((is_staged_table, path.to_string()));
                self.request_select_working_tree_file(ctx, path, is_staged_table);
            } else if let Some(remaining) = self.selection.selected_file_paths.iter().next().cloned()
            {
                self.request_select_working_tree_file(ctx, &remaining, is_staged_table);
            } else {
                self.selection.clear_selected_diff();
                self.caches.bump_diff();
            }
            return;
        }

        self.selection.selected_file_paths.clear();
        self.selection.selected_file_paths.insert(path.to_string());
        self.selection.selected_file_anchor = Some((is_staged_table, path.to_string()));
        self.request_select_working_tree_file(ctx, path, is_staged_table);
    }

    fn handle_file_table_action(
        &mut self,
        ctx: &egui::Context,
        is_staged_table: bool,
        act: FileTableAction,
    ) {
        match act {
            FileTableAction::Select(path) => {
                self.selection.files_focus_staged = Some(is_staged_table);
                self.selection.commit_graph_focused = false;
                self.selection.selected_file_paths.clear();
                self.selection.selected_file_paths.insert(path.clone());
                self.selection.selected_file_anchor = Some((is_staged_table, path.clone()));
                self.request_select_working_tree_file(ctx, &path, is_staged_table);
            }
            FileTableAction::SelectClick { .. } | FileTableAction::SortColumn(_) => {}
            FileTableAction::Stage(path) => {
                if let Some(repo) = self.config.active_repo_path.clone() {
                    let tr = self.config.i18n();
                    self.dispatch_local_git_action(
                        ctx,
                        LocalGitOp::StageFile { repo, path: path.clone() },
                        &format!("{} '{path}'", tr.tb_stage),
                        format!("{} '{path}'", tr.tb_stage),
                        MutationPostHint::None,
                    );
                }
            }
            FileTableAction::StageSelected(paths) => {
                if let Some(repo) = self.config.active_repo_path.clone() {
                    let tr = self.config.i18n();
                    let n = paths.len();
                    self.dispatch_local_git_action(
                        ctx,
                        LocalGitOp::StageFiles { repo, paths },
                        tr.files_stage_selected,
                        format!("{} ({n})", tr.tb_stage),
                        MutationPostHint::None,
                    );
                }
            }
            FileTableAction::Unstage(path) => {
                if let Some(repo) = self.config.active_repo_path.clone() {
                    let tr = self.config.i18n();
                    self.dispatch_local_git_action(
                        ctx,
                        LocalGitOp::UnstageFile { repo, path: path.clone() },
                        &format!("{} '{path}'", tr.tb_unstage),
                        format!("{} '{path}'", tr.tb_unstage),
                        MutationPostHint::None,
                    );
                }
            }
            FileTableAction::UnstageSelected(paths) => {
                if let Some(repo) = self.config.active_repo_path.clone() {
                    let tr = self.config.i18n();
                    let n = paths.len();
                    self.dispatch_local_git_action(
                        ctx,
                        LocalGitOp::UnstageFiles { repo, paths },
                        tr.files_unstage_selected,
                        format!("{} ({n})", tr.tb_unstage),
                        MutationPostHint::None,
                    );
                }
            }
            FileTableAction::OpenConflictSolver(path) => {
                self.open_conflict_solver_window(ctx, Some(&path));
            }
            FileTableAction::OpenIndexEditor(path) => {
                self.request_load_into_index_editor(ctx, &path);
                self.modals.show_index_editor_modal = true;
            }
            FileTableAction::Discard { path, untracked } => {
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.request_confirmation(PendingConfirmAction::DiscardFile {
                        repo,
                        path,
                        untracked,
                    });
                }
            }
            FileTableAction::DiscardSelected(items) => {
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.request_confirmation(PendingConfirmAction::DiscardFiles { repo, items });
                }
            }
            FileTableAction::OpenBlame(path) => {
                self.selection.deepgit_file_path = path;
                self.request_refresh_deepgit(ctx);
                self.config.active_perspective = WindowPerspective::DeepGit;
                self.mark_config_dirty(ctx);
            }
            FileTableAction::OpenCompare { path, staged } => {
                self.open_file_compare_modal(
                    ctx,
                    crate::modals::file_compare::FileCompareSource::WorkingTree { path, staged },
                );
            }
        }
    }
}
