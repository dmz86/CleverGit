use cg_core::I18n;
use cg_diff::{ConflictChoice, ConflictSolverLayout};
use eframe::egui::{self, CornerRadius, FontFamily, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};

use crate::app::CleverGitApp;
use crate::icons::{ConflictIconKind, paint_conflict_icon};
use crate::shell::shortcuts::format_primary_shortcut;
use crate::theme::fonts::measure_text_width;
use crate::theme::palette::{conflict_colors, on_dark_badge, panel_border_color};
use crate::theme::to_color32;
use crate::widgets::{apply_accessible_button, paint_clipped_text, paint_focus_ring};

impl CleverGitApp {
    pub(crate) fn conflict_toolbar_btn(
        &self,
        ui: &mut egui::Ui,
        label: &str,
        min_w: f32,
        selected: bool,
        draw_icon: impl FnOnce(&egui::Painter, Rect),
    ) -> egui::Response {
        let font = FontId::new(10.5, FontFamily::Proportional);
        let visual_w = (measure_text_width(ui, font.clone(), label) + 14.0).max(min_w);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(visual_w, 40.0), Sense::click());
        let cc = conflict_colors(&self.palette);

        if selected {
            ui.painter().rect_filled(rect, CornerRadius::same(4), cc.sel_bg);
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(4),
                Stroke::new(1.0, to_color32(self.palette.accent)),
                StrokeKind::Inside,
            );
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(4), to_color32(self.palette.hover_bg));
        }

        let icon_rect = Rect::from_center_size(Pos2::new(rect.center().x, rect.top() + 13.0), Vec2::new(20.0, 16.0));
        draw_icon(ui.painter(), icon_rect);
        paint_clipped_text(
            ui,
            rect.shrink2(Vec2::new(2.0, 0.0)),
            Pos2::new(rect.center().x, rect.bottom() - 8.0),
            egui::Align2::CENTER_CENTER,
            label,
            font,
            to_color32(self.palette.text_primary),
        );
        apply_accessible_button(&resp, label, Some(selected), true);
        if resp.has_focus() {
            paint_focus_ring(ui, rect, CornerRadius::same(4), &self.palette);
        }
        resp
    }

    pub(crate) fn render_conflict_menu_bar(&mut self, ui: &mut egui::Ui, tr: &'static I18n) {
        let bg_bar = to_color32(self.palette.bg_secondary);
        egui::Frame::NONE
            .fill(bg_bar)
            .inner_margin(egui::Margin::symmetric(8, 3))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    ui.menu_button(tr.menu_repository, |ui| {
                        let save_lbl = format!("{} ({})", tr.cs_save, format_primary_shortcut("S"));
                        if ui.button(save_lbl).clicked() {
                            let ctx = ui.ctx().clone();
                            self.save_resolved_conflict_to_repo(&ctx);
                            ui.close_menu();
                        }
                        if ui.button(tr.cs_reload).clicked() {
                            let ctx = ui.ctx().clone();
                            let cur = self.conflict.conflict_doc.file_path.clone();
                            if !cur.is_empty() {
                                self.request_load_conflict_document_for_file(&ctx, &cur);
                            }
                            ui.close_menu();
                        }
                        if ui.button(tr.cs_external_merge).clicked() {
                            self.launch_external_merge_for_conflict();
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button(tr.cs_close).clicked() {
                            self.conflict.show_conflict_solver_window = false;
                            ui.close_menu();
                        }
                    });
                    self.render_conflict_edit_and_view_menus(ui, tr);
                });
            });
    }

    fn render_conflict_edit_and_view_menus(&mut self, ui: &mut egui::Ui, tr: &'static I18n) {
        ui.menu_button(tr.menu_edit, |ui| {
            let can_undo = self.conflict.history.can_undo();
            let can_redo = self.conflict.history.can_redo();
            let undo_lbl = format!("{} ({})", tr.cs_undo, format_primary_shortcut("Z"));
            let redo_lbl = format!("{} ({})", tr.cs_redo, format_primary_shortcut("Shift+Z"));
            if ui.add_enabled(can_undo, egui::Button::new(undo_lbl)).clicked() {
                self.conflict.undo_edit();
                ui.close_menu();
            }
            if ui.add_enabled(can_redo, egui::Button::new(redo_lbl)).clicked() {
                self.conflict.redo_edit();
                ui.close_menu();
            }
            if ui
                .button(format!(
                    "{} ({})",
                    tr.diff_search_hint.trim_end_matches("..."),
                    format_primary_shortcut("F")
                ))
                .clicked()
            {
                self.conflict.search.open_and_focus();
                ui.close_menu();
            }
            ui.separator();
            let ai_busy = self.jobs.is_ai_busy();
            if ui
                .add_enabled(
                    !ai_busy,
                    egui::Button::new(format!("{} (#{})", tr.cs_ai_resolve, self.conflict.active_conflict_id)),
                )
                .clicked()
            {
                let ctx = ui.ctx().clone();
                let cid = self.conflict.active_conflict_id;
                self.conflict.conflict_ai_popover_open = true;
                ui.close_menu();
                self.spawn_ai_resolve_conflict(&ctx, cid);
            }
            if ui.add_enabled(!ai_busy, egui::Button::new(tr.cs_ai_resolve_all)).clicked() {
                let ctx = ui.ctx().clone();
                ui.close_menu();
                self.spawn_ai_resolve_all_conflicts(&ctx);
            }
            ui.separator();
            let cid = self.conflict.active_conflict_id;
            if ui.button(tr.cs_accept_ours).clicked() {
                self.conflict.apply_choice_with_history(cid, ConflictChoice::TakeOurs);
            }
            if ui.button(tr.cs_accept_theirs).clicked() {
                self.conflict.apply_choice_with_history(cid, ConflictChoice::TakeTheirs);
            }
            if ui.button(tr.cs_accept_both).clicked() {
                self.conflict.apply_choice_with_history(cid, ConflictChoice::TakeBothOursFirst);
            }
            if ui.button(tr.cs_reset_unresolved).clicked() {
                self.conflict.apply_choice_with_history(cid, ConflictChoice::Unresolved);
            }
        });
        ui.menu_button(tr.menu_view, |ui| {
            for &layout in ConflictSolverLayout::all() {
                if ui
                    .selectable_label(self.conflict.conflict_layout == layout, localized_cs_layout_label(layout, tr))
                    .clicked()
                {
                    self.conflict.conflict_layout = layout;
                    self.mark_config_dirty(ui.ctx());
                }
            }
        });
        ui.menu_button(tr.cs_go_to, |ui| {
            if ui.button(tr.cs_prev_conflict).clicked() && self.conflict.active_conflict_id > 1 {
                self.conflict.active_conflict_id -= 1;
                self.conflict.conflict_scroll_to_active = true;
            }
            if ui.button(tr.cs_next_conflict).clicked() {
                let total = self.conflict.conflict_doc.total_conflicts().max(1);
                if self.conflict.active_conflict_id < total {
                    self.conflict.active_conflict_id += 1;
                    self.conflict.conflict_scroll_to_active = true;
                }
            }
        });
    }

    pub(crate) fn render_conflict_main_toolbar(&mut self, ui: &mut egui::Ui, tr: &'static I18n) {
        let bg_bar = to_color32(self.palette.bg_secondary);
        let border_col = panel_border_color(&self.palette);
        egui::Frame::NONE
            .fill(bg_bar)
            .stroke(Stroke::new(1.0, border_col))
            .inner_margin(egui::Margin::symmetric(6, 3))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 3.0);
                    self.render_conflict_file_and_nav_group(ui, tr);
                    ui.separator();
                    self.render_conflict_accept_buttons(ui, tr);
                    ui.separator();
                    self.render_conflict_ai_and_layout_group(ui, tr);
                });
            });
    }

    fn render_conflict_file_and_nav_group(&mut self, ui: &mut egui::Ui, tr: &'static I18n) {
        let total = self.conflict.conflict_doc.total_conflicts();
        let active = self.conflict.active_conflict_id.min(total.max(1));
        ui.label(
            RichText::new(tr.cs_conflict_word.to_uppercase())
                .strong()
                .size(10.5)
                .color(to_color32(self.palette.accent_amber)),
        );
        ui.label(
            RichText::new(format!("{} {active} {} {total}", tr.cs_conflict_word, tr.cs_of_word))
                .size(11.5)
                .color(to_color32(self.palette.text_primary)),
        );
        if self
            .conflict_toolbar_btn(ui, tr.cs_prev_conflict, 54.0, false, |p, r| {
                paint_conflict_icon(p, r.center(), 14.0, ConflictIconKind::PrevChange, to_color32(self.palette.accent_rose));
            })
            .clicked()
            && self.conflict.active_conflict_id > 1
        {
            self.conflict.active_conflict_id -= 1;
            self.conflict.conflict_scroll_to_active = true;
        }
        if self
            .conflict_toolbar_btn(ui, tr.cs_next_conflict, 54.0, false, |p, r| {
                paint_conflict_icon(p, r.center(), 14.0, ConflictIconKind::NextChange, to_color32(self.palette.accent_rose));
            })
            .clicked()
            && self.conflict.active_conflict_id < total.max(1)
        {
            self.conflict.active_conflict_id += 1;
            self.conflict.conflict_scroll_to_active = true;
        }
        let can_undo = self.conflict.history.can_undo();
        let undo_resp = ui.add_enabled(can_undo, egui::Button::new(tr.cs_undo).small());
        apply_accessible_button(&undo_resp, tr.cs_undo, None, can_undo);
        if can_undo && undo_resp.has_focus() {
            paint_focus_ring(ui, undo_resp.rect, CornerRadius::same(4), &self.palette);
        }
        if undo_resp
            .on_hover_text(format!("{} ({})", tr.cs_undo, format_primary_shortcut("Z")))
            .clicked()
        {
            self.conflict.undo_edit();
        }
        let can_redo = self.conflict.history.can_redo();
        let redo_resp = ui.add_enabled(can_redo, egui::Button::new(tr.cs_redo).small());
        apply_accessible_button(&redo_resp, tr.cs_redo, None, can_redo);
        if can_redo && redo_resp.has_focus() {
            paint_focus_ring(ui, redo_resp.rect, CornerRadius::same(4), &self.palette);
        }
        if redo_resp
            .on_hover_text(format!("{} ({})", tr.cs_redo, format_primary_shortcut("Shift+Z")))
            .clicked()
        {
            self.conflict.redo_edit();
        }
    }

    fn render_conflict_accept_buttons(&mut self, ui: &mut egui::Ui, tr: &'static I18n) {
        let cc = conflict_colors(&self.palette);
        let cid = self.conflict.active_conflict_id;
        if self
            .conflict_toolbar_btn(ui, tr.cs_accept_ours, 62.0, false, |p, r| {
                paint_conflict_icon(p, r.center(), 14.0, ConflictIconKind::TakeLeft, cc.ours_border);
            })
            .clicked()
        {
            self.conflict.apply_choice_with_history(cid, ConflictChoice::TakeOurs);
        }
        if self
            .conflict_toolbar_btn(ui, tr.cs_accept_theirs, 64.0, false, |p, r| {
                paint_conflict_icon(p, r.center(), 14.0, ConflictIconKind::TakeRight, cc.theirs_border);
            })
            .clicked()
        {
            self.conflict.apply_choice_with_history(cid, ConflictChoice::TakeTheirs);
        }
        if self
            .conflict_toolbar_btn(ui, tr.cs_accept_both, 62.0, false, |p, r| {
                paint_conflict_icon(p, r.center(), 14.0, ConflictIconKind::TakeLeftRight, to_color32(self.palette.accent));
            })
            .clicked()
        {
            self.conflict.apply_choice_with_history(cid, ConflictChoice::TakeBothOursFirst);
        }
        if self
            .conflict_toolbar_btn(ui, tr.cs_take_right_left, 68.0, false, |p, r| {
                paint_conflict_icon(p, r.center(), 14.0, ConflictIconKind::TakeRightLeft, to_color32(self.palette.accent_amber));
            })
            .clicked()
        {
            self.conflict.apply_choice_with_history(cid, ConflictChoice::TakeBothTheirsFirst);
        }
    }

    fn render_conflict_ai_and_layout_group(&mut self, ui: &mut egui::Ui, tr: &'static I18n) {
        let ai_busy = self.jobs.is_ai_busy();
        let indigo = to_color32(self.palette.accent_indigo);
        let mint = to_color32(self.palette.accent_mint);
        let amber = to_color32(self.palette.accent_amber);
        let unresolved = self.conflict.conflict_doc.unresolved_conflicts();

        let busy_lbl = format!("{}...", tr.cs_ai_resolve);
        let ai_btn = ui.add_enabled(
            !ai_busy,
            egui::Button::new(
                RichText::new(if ai_busy { busy_lbl.as_str() } else { tr.cs_ai_resolve })
                    .strong()
                    .color(on_dark_badge(&self.palette)),
            )
            .fill(indigo)
            .corner_radius(CornerRadius::same(5)),
        );
        apply_accessible_button(&ai_btn, tr.cs_ai_resolve, None, !ai_busy);
        if !ai_busy && ai_btn.has_focus() {
            paint_focus_ring(ui, ai_btn.rect, CornerRadius::same(5), &self.palette);
        }
        if ai_btn.clicked() {
            let ctx = ui.ctx().clone();
            let cid = self.conflict.active_conflict_id;
            self.conflict.conflict_ai_popover_open = true;
            self.conflict.ai_pending_suggestion = None;
            self.conflict.ai_error = None;
            self.spawn_ai_resolve_conflict(&ctx, cid);
        }

        let ai_all_btn = ui.add_enabled(!ai_busy, egui::Button::new(tr.cs_ai_resolve_all).small());
        apply_accessible_button(&ai_all_btn, tr.cs_ai_resolve_all, None, !ai_busy);
        if !ai_busy && ai_all_btn.has_focus() {
            paint_focus_ring(ui, ai_all_btn.rect, CornerRadius::same(4), &self.palette);
        }
        if ai_all_btn.clicked() {
            let ctx = ui.ctx().clone();
            self.spawn_ai_resolve_all_conflicts(&ctx);
        }

        let save_fill = if unresolved > 0 { amber } else { mint };
        let save_tip = if unresolved > 0 {
            format!(
                "{} ({unresolved} {}; {})",
                tr.cs_save_and_stage,
                tr.cs_unresolved_short,
                format_primary_shortcut("S")
            )
        } else {
            format!("{} ({})", tr.cs_save_and_stage, format_primary_shortcut("S"))
        };
        let save_btn = ui.add(
            egui::Button::new(
                RichText::new(tr.cs_save_and_stage)
                    .strong()
                    .color(on_dark_badge(&self.palette)),
            )
            .fill(save_fill)
            .corner_radius(CornerRadius::same(5)),
        );
        apply_accessible_button(&save_btn, tr.cs_save_and_stage, None, true);
        if save_btn.has_focus() {
            paint_focus_ring(ui, save_btn.rect, CornerRadius::same(5), &self.palette);
        }
        if save_btn.on_hover_text(save_tip).clicked() {
            let ctx = ui.ctx().clone();
            self.save_resolved_conflict_to_repo(&ctx);
        }

        let cur_layout_lbl = localized_cs_layout_label(self.conflict.conflict_layout, tr);
        ui.menu_button(format!("{}: {cur_layout_lbl}", tr.cs_layout_label), |ui| {
            for &layout in ConflictSolverLayout::all() {
                if ui
                    .selectable_label(self.conflict.conflict_layout == layout, localized_cs_layout_label(layout, tr))
                    .clicked()
                {
                    self.conflict.conflict_layout = layout;
                    self.mark_config_dirty(ui.ctx());
                    ui.close_menu();
                }
            }
        });
    }

    pub(crate) fn render_conflict_ai_bar(
        &mut self,
        ui: &mut egui::Ui,
        is_standalone_window: bool,
        tr: &'static I18n,
    ) {
        let bg_bar = to_color32(self.palette.bg_secondary);
        let border_col = panel_border_color(&self.palette);
        egui::Frame::NONE
            .fill(bg_bar)
            .stroke(Stroke::new(1.0, border_col))
            .inner_margin(egui::Margin::symmetric(8, 3))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 3.0);
                    ui.label(RichText::new(tr.cs_file_label).strong().size(11.5));
                    self.render_conflict_file_picker(ui, is_standalone_window, tr);
                    ui.separator();
                    ui.label(
                        RichText::new(format!("{} [{}]:", self.config.ai.provider.label(), self.config.ai.model))
                            .strong()
                            .size(11.0)
                            .color(to_color32(self.palette.accent_indigo)),
                    );
                    if self.jobs.is_ai_busy() {
                        ui.spinner();
                    }
                    let hint_w = (ui.available_width() - 190.0).clamp(80.0, 220.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.conflict.conflict_ai_hint)
                            .hint_text(tr.cs_hint_ai_instruction)
                            .desired_width(hint_w),
                    );
                    if ui
                        .selectable_label(self.conflict.conflict_ai_popover_open, tr.cs_ai_suggestion)
                        .clicked()
                    {
                        self.conflict.conflict_ai_popover_open = !self.conflict.conflict_ai_popover_open;
                    }
                    ui.menu_button(tr.cs_ai_prompt, |ui| {
                        ui.set_min_width(340.0);
                        ui.label(RichText::new(tr.prefs_page_ai_conflict_prompt).strong().size(11.5));
                        if ui
                            .add(
                                egui::TextEdit::multiline(&mut self.config.ai.conflict_prompt)
                                    .desired_rows(3)
                                    .desired_width(330.0)
                                    .font(FontId::monospace(11.0)),
                            )
                            .changed()
                        {
                            self.mark_config_dirty(ui.ctx());
                        }
                        if ui.small_button(tr.cs_reset_default_prompt).clicked() {
                            self.config.ai.conflict_prompt = cg_core::default_conflict_prompt();
                            self.save_config_async();
                        }
                    });
                });
            });
    }

    fn render_conflict_file_picker(
        &mut self,
        ui: &mut egui::Ui,
        is_standalone_window: bool,
        tr: &'static I18n,
    ) {
        let current_file = self.conflict.conflict_doc.file_path.clone();
        let short_current_file = current_file.rsplit(['/', '\\']).next().unwrap_or(&current_file);
        let snap_gen = self.caches.snapshot_generation;
        let mut selected_target: Option<String> = None;

        egui::ComboBox::from_id_salt(("conflict_solver_file_picker", is_standalone_window))
            .selected_text(if current_file.is_empty() { tr.cs_select_file } else { short_current_file })
            .width(165.0)
            .height(220.0)
            .show_ui(ui, |ui| {
                self.caches
                    .conflict_file_picker
                    .ensure_updated(&self.snapshot.files, snap_gen, tr);
                let candidates = &self.caches.conflict_file_picker.candidates;
                egui::ScrollArea::vertical()
                    .id_salt(("conflict_solver_file_picker_scroll", is_standalone_window))
                    .max_height(200.0)
                    .auto_shrink([false, false])
                    .show_rows(ui, 20.0, candidates.len(), |ui, row_range| {
                        for idx in row_range {
                            let (path_val, display_lbl) = &candidates[idx];
                            if ui.selectable_label(&current_file == path_val, display_lbl).clicked() {
                                selected_target = Some(path_val.clone());
                            }
                        }
                    });
            })
            .response
            .on_hover_text(&current_file);

        if let Some(new_path) = selected_target {
            let ctx = ui.ctx().clone();
            self.request_select_working_tree_file(&ctx, &new_path, false);
            self.request_load_conflict_document_for_file(&ctx, &new_path);
        }
        if ui.small_button(tr.cs_reload).on_hover_text(&current_file).clicked() && !current_file.is_empty() {
            let ctx = ui.ctx().clone();
            self.request_load_conflict_document_for_file(&ctx, &current_file);
        }
    }
}

pub(crate) fn localized_cs_layout_label(layout: ConflictSolverLayout, tr: &'static I18n) -> &'static str {
    match layout {
        ConflictSolverLayout::LeftAndMerge => tr.cs_layout_left_merge,
        ConflictSolverLayout::ThreeColumnsAll => tr.cs_layout_all,
        ConflictSolverLayout::MergeAndRight => tr.cs_layout_merge_right,
        ConflictSolverLayout::LeftRightAboveMerge => tr.cs_layout_merge_below,
    }
}
