pub(crate) mod panes;
pub(crate) mod ribbons;
pub(crate) mod toolbar;

use cg_core::I18n;
use cg_diff::{ConflictSolverLayout, ConflictStageValidationError};
use eframe::egui::{self, Align, CornerRadius, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2};

use crate::app::CleverGitApp;
use crate::theme::palette::{on_dark_badge, panel_border_color};
use crate::theme::to_color32;
use crate::widgets::{apply_accessible_button, paint_focus_ring};
use crate::worker::{LocalGitOp, MutationPostHint};

impl CleverGitApp {
    pub(crate) fn render_conflict_solver_perspective(&mut self, ui: &mut egui::Ui) {
        self.render_conflict_solver_contents(ui, false);
    }

    pub(crate) fn render_conflict_solver_viewport(&mut self, ctx: &egui::Context) {
        if !self.conflict.show_conflict_solver_window {
            return;
        }
        let tr = self.config.i18n();
        let title = format!("[{}] - {}", self.conflict.conflict_doc.file_path, tr.cs_window_title);
        let viewport_id = egui::ViewportId::from_hash_of("clevergit_3way_conflict_solver_window");
        let builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_app_id("clevergit")
            .with_icon(crate::icons::shared_app_icon())
            .with_inner_size([1180.0, 650.0])
            .with_min_inner_size([680.0, 400.0]);

        ctx.show_viewport_immediate(viewport_id, builder, |ctx, _class| {
            if ctx.input(|i| i.viewport().close_requested()) {
                self.conflict.show_conflict_solver_window = false;
            }
            self.handle_conflict_viewport_shortcuts(ctx);
            let panel_bg = to_color32(self.palette.bg_primary);
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(panel_bg).inner_margin(egui::Margin::symmetric(6, 4)))
                .show(ctx, |ui| {
                    self.render_conflict_solver_contents(ui, true);
                });
        });
    }

    fn handle_conflict_viewport_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::COMMAND, egui::Key::S)
                || i.consume_key(egui::Modifiers::CTRL, egui::Key::S)
        }) {
            self.save_resolved_conflict_to_repo(ctx);
            return;
        }
        if ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)
                || i.consume_key(egui::Modifiers::CTRL, egui::Key::F)
        }) {
            self.conflict.search.open_and_focus();
            return;
        }
        if ctx.wants_keyboard_input() {
            return;
        }
        let cmd_shift = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
        let ctrl_shift = egui::Modifiers::CTRL | egui::Modifiers::SHIFT;
        if ctx.input_mut(|i| {
            i.consume_key(cmd_shift, egui::Key::Z)
                || i.consume_key(ctrl_shift, egui::Key::Z)
                || i.consume_key(egui::Modifiers::COMMAND, egui::Key::Y)
                || i.consume_key(egui::Modifiers::CTRL, egui::Key::Y)
        }) {
            self.conflict.redo_edit();
        } else if ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z)
                || i.consume_key(egui::Modifiers::CTRL, egui::Key::Z)
        }) {
            self.conflict.undo_edit();
        } else if self.conflict.search.open
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.conflict.search.close();
        } else if !ctx.memory(|m| m.any_popup_open())
            && !crate::widgets::diff_text_selection::has_any_diff_selection(ctx)
            && !self.conflict.history.can_undo()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.conflict.show_conflict_solver_window = false;
        }
    }

    pub(crate) fn render_conflict_solver_contents(
        &mut self,
        ui: &mut egui::Ui,
        is_standalone_window: bool,
    ) {
        let tr = self.config.i18n();
        if is_standalone_window {
            ui.spacing_mut().item_spacing.y = 2.0;
            self.render_conflict_menu_bar(ui, tr);
        }
        self.render_conflict_main_toolbar(ui, tr);
        if self.conflict.search.open {
            let _ = crate::widgets::diff_search::render_diff_search_bar(
                ui,
                &mut self.conflict.search,
                &self.palette,
                tr,
            );
        }
        self.render_conflict_ai_bar(ui, is_standalone_window, tr);
        if self.conflict.save_guard_error.is_some() {
            ui.add_space(3.0);
            self.render_conflict_save_guard_banner(ui);
        }
        self.render_conflict_post_resolve_banner(ui, is_standalone_window, tr);
        ui.add_space(2.0);

        let proj = self
            .conflict
            .conflict_doc
            .project_panes(self.conflict.active_conflict_id, self.conflict.conflict_show_base_changes);
        let is_merge_below =
            self.conflict.conflict_layout == ConflictSolverLayout::LeftRightAboveMerge;
        let show_left = matches!(
            self.conflict.conflict_layout,
            ConflictSolverLayout::ThreeColumnsAll
                | ConflictSolverLayout::LeftAndMerge
                | ConflictSolverLayout::LeftRightAboveMerge
        );
        let show_right = matches!(
            self.conflict.conflict_layout,
            ConflictSolverLayout::ThreeColumnsAll
                | ConflictSolverLayout::MergeAndRight
                | ConflictSolverLayout::LeftRightAboveMerge
        );
        self.conflict.sync_search_matches(&proj, show_left, show_right);

        let total_w = ui.available_width().max(300.0);
        let ov_w = crate::widgets::diff_overview_bar::DIFF_OVERVIEW_BAR_W;
        let canvas_w = (total_w - ov_w).max(300.0);
        let gutter_w = 56.0f32;
        let num_gutters = if !is_merge_below && show_left && show_right { 2.0 } else { 1.0 };
        let num_panes = if !is_merge_below && show_left && show_right { 3.0 } else { 2.0 };
        let pane_w = ((canvas_w - gutter_w * num_gutters) / num_panes).max(120.0);

        self.render_conflict_header_row(ui, canvas_w, pane_w, gutter_w, is_merge_below, show_left, show_right, tr);
        ui.add_space(2.0);

        let has_ai_card_body =
            self.conflict.ai_pending_suggestion.is_some() || self.conflict.ai_error.is_some();
        let footer_reserve = if !self.conflict.conflict_ai_popover_open {
            34.0
        } else if !has_ai_card_body {
            92.0
        } else if is_standalone_window {
            136.0
        } else {
            150.0
        };
        let avail_h = (ui.available_height() - footer_reserve).max(48.0);
        let top_scroll_h = if is_merge_below {
            ((avail_h - 32.0) * 0.48).max(20.0)
        } else {
            avail_h
        };
        let pending_choice = self.render_conflict_3way_scroll_canvas(
            ui,
            is_standalone_window,
            &proj,
            canvas_w,
            pane_w,
            gutter_w,
            top_scroll_h,
            is_merge_below,
            show_left,
            show_right,
            tr,
        );

        if is_merge_below {
            self.render_conflict_merge_below_pane(
                ui,
                is_standalone_window,
                &proj,
                total_w,
                pane_w,
                footer_reserve,
                tr,
            );
        }
        let cs_ctx = ui.ctx().clone();
        crate::widgets::diff_text_selection::finalize_3way_selection_shortcuts(
            &cs_ctx,
            is_standalone_window,
            &proj,
            is_merge_below,
        );
        if let Some((cid, choice)) = pending_choice {
            self.conflict.apply_choice_with_history(cid, choice);
        }

        if self.conflict.conflict_ai_popover_open {
            ui.add_space(4.0);
            self.render_conflict_ai_suggestion_card(ui, is_standalone_window, tr);
        }
        ui.add_space(4.0);
        self.render_conflict_progress_footer(ui, total_w, tr);
    }

    fn render_conflict_save_guard_banner(&mut self, ui: &mut egui::Ui) {
        let tr = self.config.i18n();
        let Some(err_msg) = self.conflict.save_guard_error.clone() else {
            return;
        };
        let rose = to_color32(self.palette.accent_rose);
        let mut dismiss = false;
        egui::Frame::NONE
            .fill(rose.gamma_multiply(0.16))
            .stroke(Stroke::new(1.0, rose))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(egui::Margin::symmetric(10, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(err_msg).strong().size(11.5).color(rose));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let btn = ui.small_button("x");
                        apply_accessible_button(&btn, tr.status_dismiss, None, true);
                        if btn.has_focus() {
                            paint_focus_ring(ui, btn.rect, CornerRadius::same(3), &self.palette);
                        }
                        if btn.clicked() {
                            dismiss = true;
                        }
                    });
                });
            });
        if dismiss {
            self.conflict.save_guard_error = None;
        }
    }

    fn render_conflict_post_resolve_banner(
        &mut self,
        ui: &mut egui::Ui,
        is_standalone_window: bool,
        tr: &'static I18n,
    ) {
        let cur_path = self.conflict.conflict_doc.file_path.clone();
        if cur_path.trim().is_empty() || self.conflict.conflict_doc.unresolved_conflicts() > 0 {
            return;
        }
        let next_conflicted = self
            .snapshot
            .files
            .iter()
            .find(|f| f.is_conflicted && f.path != cur_path)
            .map(|f| f.path.clone());
        let has_active_op = matches!(
            self.snapshot.active_operation,
            Some(op) if op != cg_git::ActiveGitOperation::None
        );
        let saved_flag = ui
            .ctx()
            .data(|d| d.get_temp::<String>(egui::Id::new("cg_cs_saved_file")))
            .as_deref()
            == Some(cur_path.as_str());
        let cur_still_conflicted = self
            .snapshot
            .files
            .iter()
            .find(|f| f.path == cur_path)
            .is_some_and(|f| f.is_conflicted);
        let is_saved = saved_flag || !cur_still_conflicted;
        if !is_saved && next_conflicted.is_none() && !has_active_op {
            return;
        }

        let mint = to_color32(self.palette.accent_mint);
        let ctx = ui.ctx().clone();
        ui.add_space(3.0);
        egui::Frame::NONE
            .fill(mint.gamma_multiply(0.14))
            .stroke(Stroke::new(1.0, mint))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(egui::Margin::symmetric(10, 4))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!("{} — '{cur_path}'", tr.cs_conflicts_resolved))
                            .strong()
                            .size(11.5)
                            .color(mint),
                    );
                    if !is_saved
                        && ui
                            .add(
                                egui::Button::new(
                                    RichText::new(tr.cs_save_and_stage)
                                        .strong()
                                        .color(on_dark_badge(&self.palette)),
                                )
                                .fill(mint)
                                .small(),
                            )
                            .clicked()
                    {
                        self.save_resolved_conflict_to_repo(&ctx);
                    }
                    if let Some(next_path) = next_conflicted {
                        let next_lbl = format!("{} ({next_path})", tr.cs_next_conflict);
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(&next_lbl)
                                        .strong()
                                        .color(on_dark_badge(&self.palette)),
                                )
                                .fill(mint)
                                .small(),
                            )
                            .clicked()
                        {
                            self.request_select_working_tree_file(&ctx, &next_path, false);
                            self.request_load_conflict_document_for_file(&ctx, &next_path);
                        }
                    } else if has_active_op
                        && ui
                            .add_enabled(
                                is_saved,
                                egui::Button::new(
                                    RichText::new(tr.banner_continue_op)
                                        .strong()
                                        .color(on_dark_badge(&self.palette)),
                                )
                                .fill(mint)
                                .small(),
                            )
                            .clicked()
                        && let Some(repo) = self.config.active_repo_path.clone()
                    {
                        self.dispatch_local_git_action(
                            &ctx,
                            LocalGitOp::ContinueActiveOperation { repo },
                            tr.banner_continue_op,
                            tr.banner_continue_op.to_string(),
                            MutationPostHint::None,
                        );
                        if is_standalone_window {
                            self.conflict.show_conflict_solver_window = false;
                        }
                    }
                });
            });
    }

    fn render_conflict_ai_suggestion_card(
        &mut self,
        ui: &mut egui::Ui,
        is_standalone_window: bool,
        tr: &'static I18n,
    ) {
        let indigo = to_color32(self.palette.accent_indigo);
        let rose = to_color32(self.palette.accent_rose);
        let pending = self.conflict.ai_pending_suggestion.clone();
        let ai_err = self.conflict.ai_error.clone();
        let ai_busy = self.jobs.is_ai_busy();
        let preview_max_h = if is_standalone_window { 36.0 } else { 64.0 };
        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_elevated))
            .stroke(Stroke::new(1.2, if ai_err.is_some() { rose } else { indigo }))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(10, if is_standalone_window { 4 } else { 6 }))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr.cs_ai_suggestion).strong().size(12.0).color(indigo));
                    let cid_shown = pending.as_ref().map(|(c, _)| *c).unwrap_or(self.conflict.active_conflict_id);
                    ui.label(
                        RichText::new(format!("{} #{cid_shown}", tr.cs_conflict_word))
                            .size(11.5)
                            .color(to_color32(self.palette.text_muted)),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let dismiss_btn = ui.small_button(tr.cs_dismiss_suggestion);
                        apply_accessible_button(&dismiss_btn, tr.cs_dismiss_suggestion, None, true);
                        if dismiss_btn.has_focus() {
                            paint_focus_ring(ui, dismiss_btn.rect, CornerRadius::same(4), &self.palette);
                        }
                        if dismiss_btn.clicked() {
                            self.conflict.ai_pending_suggestion = None;
                            self.conflict.ai_error = None;
                            self.conflict.conflict_ai_popover_open = false;
                        }
                        if pending.is_some() {
                            let apply_btn = ui.add(
                                egui::Button::new(
                                    RichText::new(tr.cs_apply_suggestion)
                                        .strong()
                                        .color(on_dark_badge(&self.palette)),
                                )
                                .fill(indigo)
                                .small(),
                            );
                            apply_accessible_button(&apply_btn, tr.cs_apply_suggestion, None, true);
                            if apply_btn.has_focus() {
                                paint_focus_ring(ui, apply_btn.rect, CornerRadius::same(4), &self.palette);
                            }
                            if apply_btn.clicked() {
                                self.conflict.apply_pending_ai_suggestion();
                            }
                        } else {
                            let busy_lbl = format!("{}...", tr.cs_ai_resolve);
                            let gen_btn = ui.add_enabled(
                                !ai_busy,
                                egui::Button::new(
                                    RichText::new(if ai_busy { busy_lbl.as_str() } else { tr.cs_ai_resolve })
                                        .strong()
                                        .color(on_dark_badge(&self.palette)),
                                )
                                .fill(indigo)
                                .small(),
                            );
                            apply_accessible_button(&gen_btn, tr.cs_ai_resolve, None, !ai_busy);
                            if !ai_busy && gen_btn.has_focus() {
                                paint_focus_ring(ui, gen_btn.rect, CornerRadius::same(4), &self.palette);
                            }
                            if gen_btn.clicked() {
                                let ctx = ui.ctx().clone();
                                let cid = self.conflict.active_conflict_id;
                                self.conflict.ai_error = None;
                                self.spawn_ai_resolve_conflict(&ctx, cid);
                            }
                        }
                    });
                });
                if let Some(ref err_msg) = ai_err {
                    ui.add_space(3.0);
                    egui::Frame::NONE
                        .fill(rose.gamma_multiply(0.14))
                        .stroke(Stroke::new(1.0, rose))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.label(RichText::new(err_msg).size(11.0).color(rose));
                        });
                }
                if let Some((_, ref preview_text)) = pending {
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .id_salt("cs_ai_preview_scroll")
                        .max_height(preview_max_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(preview_text)
                                    .monospace()
                                    .size(11.5)
                                    .color(to_color32(self.palette.text_primary)),
                            );
                        });
                }
            });
    }

    fn render_conflict_progress_footer(&self, ui: &mut egui::Ui, total_w: f32, tr: &'static I18n) {
        let total = self.conflict.conflict_doc.total_conflicts();
        let unresolved = self.conflict.conflict_doc.unresolved_conflicts();
        let resolved = total.saturating_sub(unresolved);
        let frac = if total == 0 { 1.0 } else { resolved as f32 / total as f32 };

        ui.set_max_width(total_w);
        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_secondary))
            .stroke(Stroke::new(1.0, panel_border_color(&self.palette)))
            .inner_margin(egui::Margin::symmetric(10, 4))
            .show(ui, |ui| {
                ui.set_max_width((total_w - 22.0).max(200.0));
                ui.horizontal(|ui| {
                    let (bar_r, _) = ui.allocate_exact_size(Vec2::new(140.0, 8.0), Sense::hover());
                    ui.painter().rect_filled(bar_r, CornerRadius::same(4), to_color32(self.palette.bg_recessed));
                    let fill_w = (bar_r.width() * frac).max(if resolved > 0 { 6.0 } else { 0.0 });
                    if fill_w > 0.0 {
                        let fill_r = Rect::from_min_size(bar_r.min, Vec2::new(fill_w, bar_r.height()));
                        ui.painter().rect_filled(fill_r, CornerRadius::same(4), to_color32(self.palette.accent_mint));
                    }
                    ui.label(
                        RichText::new(format!("{resolved} / {total} {}", tr.cs_conflicts_resolved))
                            .size(11.5)
                            .color(to_color32(self.palette.text_primary)),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{unresolved} {}", tr.cs_remaining))
                                .size(11.0)
                                .color(to_color32(self.palette.text_muted)),
                        );
                    });
                });
            });
        let _ = Pos2::ZERO;
    }

    pub(crate) fn save_resolved_conflict_to_repo(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        if self.conflict.conflict_doc.file_path.trim().is_empty() {
            self.conflict.save_guard_error =
                Some(format!("{}: {}", tr.cs_save_blocked_title, tr.cs_select_file));
            return;
        }
        if let Err(err) = self.conflict.conflict_doc.validate_for_stage() {
            let msg = match err {
                ConflictStageValidationError::UnresolvedRegions {
                    count,
                    first_conflict_id,
                } => {
                    self.conflict.active_conflict_id = first_conflict_id;
                    self.conflict.conflict_scroll_to_active = true;
                    format!(
                        "{}: {count} {} (#{first_conflict_id})",
                        tr.cs_save_blocked_title, tr.cs_save_blocked_regions
                    )
                }
                ConflictStageValidationError::RemainingMarkers { line_no, marker } => {
                    format!(
                        "{}: {} '{marker}' ({line_no})",
                        tr.cs_save_blocked_title, tr.cs_save_blocked_marker
                    )
                }
            };
            self.conflict.save_guard_error = Some(msg.clone());
            self.report_engine_error(tr.cs_save_blocked_title, msg);
            return;
        }
        self.conflict.save_guard_error = None;
        let merged = self.conflict.conflict_doc.render_merged_output();
        if let Some(repo) = self.config.active_repo_path.clone() {
            let path = self.conflict.conflict_doc.file_path.clone();
            let label = format!("{} '{path}'", tr.cs_save_and_stage);
            let ok = format!("{} '{path}'", tr.cs_save_ok_prefix);
            ctx.data_mut(|d| {
                d.insert_temp(egui::Id::new("cg_cs_saved_file"), path.clone());
            });
            self.dispatch_local_git_action(
                ctx,
                LocalGitOp::WriteIndexAndWorktree {
                    repo,
                    path,
                    index_content: merged.clone(),
                    worktree_content: Some(merged),
                },
                &label,
                ok,
                MutationPostHint::None,
            );
        }
    }
}
