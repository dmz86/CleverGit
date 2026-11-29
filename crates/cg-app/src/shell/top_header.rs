use cg_core::{I18n, WindowPerspective};
use eframe::egui::{self, Align, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};

use crate::app::CleverGitApp;
use crate::icons::{UtilityIconKind, paint_arrow_down, paint_arrow_up, paint_brand_monogram, paint_repo_icon, paint_utility_icon};
use crate::shell::activity_rail::localized_perspective_label;
use crate::shell::shortcuts::format_primary_shortcut;
use crate::state::{PendingConfirmAction, RepoManagerTab};
use crate::theme::fonts::{measure_text_width, truncate_text_to_width};
use crate::theme::palette::panel_border_color;
use crate::theme::to_color32;
use crate::widgets::split_button::split_button;
use crate::widgets::{apply_accessible_button, paint_focus_ring};
use cg_providers::AiAssistant;

impl CleverGitApp {
    /// 44px Obsidian Studio Unified Top Header: monogram, menu, repo pill, branch pill, Command Palette, 4 split-buttons + overflow.
    pub(crate) fn render_top_bar(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let border_col = panel_border_color(&self.palette);
        let header_bg = to_color32(self.palette.bg_header);

        egui::TopBottomPanel::top("cg_top_header")
            .exact_height(44.0)
            .frame(
                egui::Frame::NONE
                    .fill(header_bg)
                    .stroke(Stroke::new(1.0, border_col))
                    .inner_margin(egui::Margin::symmetric(6, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    self.render_header_brand_and_menu(ui, ctx, tr);
                    self.render_repo_switcher_pill(ui, ctx, tr);
                    self.render_branch_switcher_pill(ui, ctx, tr);

                    let right_w = self.estimate_right_header_group_width(ui, tr);
                    let search_w = (ui.available_width() - right_w - 10.0).max(72.0);
                    self.render_command_palette_trigger(ui, tr, search_w);

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        self.render_header_more_actions(ui, ctx, tr);
                        self.render_header_remote_split_buttons(ui, ctx, tr);
                    });
                });
            });
    }

    fn render_header_brand_and_menu(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let (logo_rect, _) = ui.allocate_exact_size(Vec2::new(34.0, 28.0), Sense::hover());
        paint_brand_monogram(ui.painter(), logo_rect.center(), 26.0, &self.palette);

        let menu_id = ui.make_persistent_id("cg_compact_main_menu");
        let (menu_rect, menu_resp) = ui.allocate_exact_size(Vec2::new(28.0, 28.0), Sense::click());
        let menu_bg = if menu_resp.hovered() {
            to_color32(self.palette.bg_elevated)
        } else {
            to_color32(self.palette.bg_secondary)
        };
        ui.painter().rect_filled(menu_rect, CornerRadius::same(6), menu_bg);
        ui.painter().rect_stroke(
            menu_rect,
            CornerRadius::same(6),
            Stroke::new(1.0, panel_border_color(&self.palette)),
            StrokeKind::Inside,
        );
        paint_utility_icon(
            ui.painter(),
            menu_rect.center(),
            14.0,
            UtilityIconKind::Menu,
            to_color32(self.palette.text_primary),
            menu_bg,
        );
        apply_accessible_button(&menu_resp, tr.hdr_app_menu_a11y, None, true);
        if menu_resp.has_focus() {
            paint_focus_ring(ui, menu_rect, CornerRadius::same(6), &self.palette);
        }
        if menu_resp.clicked() {
            ui.memory_mut(|m| m.toggle_popup(menu_id));
        }
        egui::popup_below_widget(
            ui,
            menu_id,
            &menu_resp,
            egui::PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                ui.set_min_width(190.0);
                self.render_compact_menu_items(ui, ctx, tr);
            },
        );
        menu_resp.on_hover_text(tr.hdr_app_menu);
    }

    fn render_compact_menu_items(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        ui.menu_button(tr.menu_repository, |ui| {
            if ui
                .button(format!(
                    "{} ({})",
                    tr.clone_window_title,
                    format_primary_shortcut("Shift+O")
                ))
                .clicked()
            {
                ui.close_menu();
                self.open_clone_wizard(ctx);
            }
            if ui.button(tr.hdr_open_init_repo).clicked() {
                ui.close_menu();
                self.spawn_pick_repo_folder(ctx, true);
            }
            if ui.button(tr.menu_scan_folder).clicked() {
                ui.close_menu();
                self.spawn_pick_scan_folder(ctx);
            }
            ui.separator();
            if ui.button(tr.hdr_refresh_f5).clicked() {
                ui.close_menu();
                self.request_refresh_repository(ctx);
            }
            if ui.button(tr.hdr_git_gc).clicked() {
                ui.close_menu();
                self.trigger_gc(ctx);
            }
        });
        ui.menu_button(tr.menu_edit, |ui| {
            if ui.button(format!("{}...", tr.prefs_title)).clicked() {
                ui.close_menu();
                self.modals.show_settings_modal = true;
            }
            if ui
                .button(format!(
                    "{} ({})",
                    tr.hdr_cmd_palette_item,
                    format_primary_shortcut("P")
                ))
                .clicked()
            {
                ui.close_menu();
                self.modals.show_command_palette = true;
                self.modals.command_palette_selected_idx = 0;
            }
        });
        ui.menu_button(tr.menu_view, |ui| {
            let mut changed = false;
            changed |= ui.checkbox(&mut self.config.file_filter.recursive, tr.hdr_subdirs).changed();
            changed |= ui.checkbox(&mut self.config.file_filter.show_unchanged, tr.hdr_show_unchanged).changed();
            changed |= ui.checkbox(&mut self.config.file_filter.split_staged_table, tr.hdr_split_files_table).changed();
            if changed {
                self.mark_config_dirty(ctx);
            }
            ui.separator();
            if ui.button(tr.hdr_reset_tile_layout).clicked() {
                ui.close_menu();
                self.layout_state.reset_tiles_requested = true;
                self.mark_config_dirty(ctx);
            }
        });
        self.render_compact_menu_git_and_window(ui, ctx, tr);
    }

    fn render_compact_menu_git_and_window(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        ui.menu_button(tr.menu_remote, |ui| {
            if ui.button(tr.hdr_pull).clicked() {
                ui.close_menu();
                self.trigger_pull(ctx);
            }
            if ui.button(tr.hdr_sync).clicked() {
                ui.close_menu();
                self.trigger_sync(ctx);
            }
            if ui.button(tr.hdr_push).clicked() {
                ui.close_menu();
                self.trigger_push(ctx);
            }
            if ui.button(tr.hdr_fetch_all).clicked() {
                ui.close_menu();
                self.trigger_fetch_all(ctx);
            }
        });
        ui.menu_button(tr.menu_local, |ui| {
            if ui.button(tr.hdr_stage_all).clicked() {
                ui.close_menu();
                self.dispatch_stage_all(ctx);
            }
            if ui.button(tr.hdr_unstage_all).clicked() {
                ui.close_menu();
                self.dispatch_unstage_all(ctx);
            }
            if ui.button(format!("{}...", tr.tb_index_editor)).clicked() {
                ui.close_menu();
                if let Some(p) = self.selection.selected_file_path.clone() {
                    self.request_load_into_index_editor(ctx, &p);
                }
                self.modals.show_index_editor_modal = true;
            }
            ui.separator();
            let default_br = self.default_workflow_target_branch();
            if ui.button(format!("{}...", tr.dlg_merge_title)).clicked() {
                ui.close_menu();
                self.modals.workflows.merge.open_for(&default_br);
            }
            if ui.button(format!("{}...", tr.dlg_rebase_title)).clicked() {
                ui.close_menu();
                self.modals.workflows.rebase.open_for(&default_br);
            }
            if ui.button(format!("{}...", tr.dlg_irebase_title)).clicked() {
                ui.close_menu();
                let base = self.default_irebase_base();
                self.request_open_interactive_rebase(ctx, &base);
            }
            if ui.button(format!("{}...", tr.gf_title)).clicked() {
                ui.close_menu();
                self.modals.workflows.git_flow.open = true;
            }
            ui.separator();
            ui.menu_button(tr.mgr_title, |ui| {
                for (lbl, tab) in [
                    (tr.mgr_tab_remotes, RepoManagerTab::Remotes),
                    (tr.mgr_tab_worktrees, RepoManagerTab::Worktrees),
                    (tr.mgr_tab_submodules, RepoManagerTab::Submodules),
                    (tr.mgr_tab_reflog, RepoManagerTab::Reflog),
                ] {
                    if ui.button(lbl).clicked() {
                        ui.close_menu();
                        self.open_repo_manager_tab(ctx, tab);
                    }
                }
            });
            ui.separator();
            if ui.button(tr.hdr_undo_last_commit).clicked() {
                ui.close_menu();
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.request_confirmation(PendingConfirmAction::UndoLastCommit { repo });
                }
            }
        });
        ui.menu_button(tr.menu_window, |ui| {
            for persp in [
                WindowPerspective::WorkingTree,
                WindowPerspective::LogGraph,
                WindowPerspective::Standard,
                WindowPerspective::ConflictSolver,
                WindowPerspective::DeepGit,
                WindowPerspective::Hosting,
            ] {
                let lbl = localized_perspective_label(persp, tr);
                if ui
                    .radio(
                        self.config.active_perspective == persp,
                        format!("{} ({})", lbl, persp.shortcut_hint()),
                    )
                    .clicked()
                {
                    self.config.active_perspective = persp;
                    self.hydrate_active_perspective(ctx);
                    self.save_config_async();
                    ui.close_menu();
                }
            }
        });
        ui.menu_button(tr.menu_help, |ui| {
            ui.label("CleverGit 2.0");
        });
    }

    fn render_repo_switcher_pill(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let active_name = self
            .config
            .active_repo_path
            .as_ref()
            .and_then(|p| {
                self.config
                    .repositories
                    .iter()
                    .find(|r| &r.path == p)
                    .map(|r| r.name.clone())
                    .or_else(|| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            })
            .unwrap_or_else(|| tr.hdr_no_repo.to_string());

        let font = FontId::new(12.0, FontFamily::Proportional);
        let disp = truncate_text_to_width(ui, &active_name, &font, 115.0);
        let pill_w = (22.0 + measure_text_width(ui, font.clone(), &disp) + 18.0).clamp(80.0, 158.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(pill_w, 28.0), Sense::click());
        let bg = if resp.hovered() {
            to_color32(self.palette.bg_elevated)
        } else {
            to_color32(self.palette.bg_secondary)
        };
        ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0, panel_border_color(&self.palette)),
            StrokeKind::Inside,
        );
        paint_repo_icon(
            ui.painter(),
            Pos2::new(rect.left() + 12.0, rect.center().y),
            to_color32(self.palette.accent),
        );
        ui.painter().text(
            Pos2::new(rect.left() + 22.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            disp,
            font,
            to_color32(self.palette.text_primary),
        );
        crate::icons::paint_chevron(
            ui.painter(),
            Pos2::new(rect.right() - 10.0, rect.center().y),
            true,
            to_color32(self.palette.text_muted),
        );
        apply_accessible_button(&resp, &format!("{}: {active_name}", tr.dock_repositories), None, true);
        if resp.has_focus() {
            paint_focus_ring(ui, rect, CornerRadius::same(6), &self.palette);
        }

        let popup_id = ui.make_persistent_id("hdr_repo_switcher_popup");
        if resp.clicked() {
            ui.memory_mut(|m| m.toggle_popup(popup_id));
        }
        let repos = self.config.repositories.clone();
        let active_path = self.config.active_repo_path.clone();
        let mut switch_target = None;
        egui::popup_below_widget(ui, popup_id, &resp, egui::PopupCloseBehavior::CloseOnClick, |ui| {
            ui.set_min_width(220.0);
            ui.label(RichText::new(tr.dock_repositories).strong().size(11.5));
            ui.separator();
            for entry in &repos {
                let is_sel = active_path.as_ref() == Some(&entry.path);
                if ui.selectable_label(is_sel, &entry.name).clicked() {
                    switch_target = Some(entry.path.clone());
                }
            }
            ui.separator();
            if ui.button(format!("{}...", tr.clone_window_title)).clicked() {
                self.open_clone_wizard(ctx);
            }
            if ui.button(tr.hdr_open_init_repo).clicked() {
                self.spawn_pick_repo_folder(ctx, true);
            }
            if ui.button(tr.menu_scan_folder).clicked() {
                self.spawn_pick_scan_folder(ctx);
            }
        });
        if let Some(p) = switch_target {
            self.switch_active_repo(ctx, p);
        }
    }

    fn render_branch_switcher_pill(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let font = FontId::new(12.0, FontFamily::Proportional);
        let small_font = FontId::new(11.0, FontFamily::Monospace);
        let br_raw = if self.snapshot.is_detached_head {
            tr.status_detached.to_string()
        } else if self.snapshot.head_branch.is_empty() {
            "HEAD".to_string()
        } else {
            self.snapshot.head_branch.clone()
        };
        let has_sync = !self.snapshot.is_detached_head && (self.snapshot.ahead > 0 || self.snapshot.behind > 0);
        let ahead_txt = format!("{}", self.snapshot.ahead);
        let behind_txt = format!("{}", self.snapshot.behind);
        let sync_w = if has_sync {
            14.0 + measure_text_width(ui, small_font.clone(), &ahead_txt)
                + 14.0
                + measure_text_width(ui, small_font.clone(), &behind_txt)
                + 6.0
        } else {
            0.0
        };
        let disp = truncate_text_to_width(ui, &br_raw, &font, 118.0);
        let pill_w = (22.0 + measure_text_width(ui, font.clone(), &disp) + sync_w + 18.0).clamp(88.0, 200.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(pill_w, 28.0), Sense::click());
        let bg = if resp.hovered() {
            to_color32(self.palette.bg_elevated)
        } else {
            to_color32(self.palette.bg_secondary)
        };
        let br_col = if self.snapshot.is_detached_head {
            to_color32(self.palette.accent_amber)
        } else {
            to_color32(self.palette.accent_mint)
        };
        ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0, panel_border_color(&self.palette)),
            StrokeKind::Inside,
        );
        paint_utility_icon(
            ui.painter(),
            Pos2::new(rect.left() + 12.0, rect.center().y),
            13.0,
            UtilityIconKind::Branch,
            br_col,
            bg,
        );
        let text_w = measure_text_width(ui, font.clone(), &disp);
        ui.painter().text(
            Pos2::new(rect.left() + 22.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            disp,
            font,
            if self.snapshot.is_detached_head {
                br_col
            } else {
                to_color32(self.palette.text_primary)
            },
        );
        if has_sync {
            let mut x = rect.left() + 22.0 + text_w + 6.0;
            let cy = rect.center().y;
            let ahead_col = to_color32(self.palette.ahead_color);
            paint_arrow_up(ui.painter(), Pos2::new(x + 4.0, cy), 9.0, ahead_col);
            x += 10.0;
            ui.painter().text(
                Pos2::new(x, cy),
                egui::Align2::LEFT_CENTER,
                &ahead_txt,
                small_font.clone(),
                ahead_col,
            );
            x += measure_text_width(ui, small_font.clone(), &ahead_txt) + 5.0;
            let behind_col = to_color32(self.palette.behind_color);
            paint_arrow_down(ui.painter(), Pos2::new(x + 4.0, cy), 9.0, behind_col);
            x += 10.0;
            ui.painter().text(
                Pos2::new(x, cy),
                egui::Align2::LEFT_CENTER,
                &behind_txt,
                small_font,
                behind_col,
            );
        }
        crate::icons::paint_chevron(
            ui.painter(),
            Pos2::new(rect.right() - 10.0, rect.center().y),
            true,
            to_color32(self.palette.text_muted),
        );
        let branch_a11y = format!(
            "{}: {}, {} {}, {} {}",
            tr.tree_local_branches, br_raw, self.snapshot.ahead, tr.hdr_ahead_word, self.snapshot.behind, tr.hdr_behind_word
        );
        apply_accessible_button(&resp, &branch_a11y, None, true);
        if resp.has_focus() {
            paint_focus_ring(ui, rect, CornerRadius::same(6), &self.palette);
        }

        let popup_id = ui.make_persistent_id("hdr_branch_switcher_popup");
        if resp.clicked() {
            ui.memory_mut(|m| m.toggle_popup(popup_id));
        }
        let branches = self.snapshot.branches_local.clone();
        let mut checkout_name = None;
        egui::popup_below_widget(ui, popup_id, &resp, egui::PopupCloseBehavior::CloseOnClick, |ui| {
            ui.set_min_width(210.0);
            ui.label(RichText::new(tr.tree_local_branches).strong().size(11.5));
            ui.separator();
            for br in branches.iter().take(24) {
                if ui.selectable_label(br.is_current, &br.name).clicked() && !br.is_current {
                    checkout_name = Some(br.name.clone());
                }
            }
            ui.separator();
            if ui.button(tr.hdr_create_new_branch).clicked() {
                self.modals.show_branch_modal = true;
            }
        });
        if let Some(target) = checkout_name {
            self.checkout_target_with_autostash(ctx, &target);
        }
    }

    fn render_command_palette_trigger(
        &mut self,
        ui: &mut egui::Ui,
        tr: &'static I18n,
        width: f32,
    ) {
        let w = width.clamp(72.0, 320.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
        let bg = if resp.hovered() {
            to_color32(self.palette.bg_elevated)
        } else {
            to_color32(self.palette.bg_recessed)
        };
        ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0, panel_border_color(&self.palette)),
            StrokeKind::Inside,
        );
        paint_utility_icon(
            ui.painter(),
            Pos2::new(rect.left() + 13.0, rect.center().y),
            13.0,
            UtilityIconKind::Search,
            to_color32(self.palette.text_muted),
            bg,
        );

        let shortcut_lbl = format_primary_shortcut("P");
        let cap_font = FontId::new(10.0, FontFamily::Monospace);
        let keycap_w = if w >= 115.0 {
            (measure_text_width(ui, cap_font.clone(), &shortcut_lbl) + 12.0).max(26.0)
        } else {
            0.0
        };
        if keycap_w > 0.0 {
            let cap_rect = Rect::from_min_size(
                Pos2::new(rect.right() - keycap_w - 6.0, rect.center().y - 9.0),
                Vec2::new(keycap_w, 18.0),
            );
            ui.painter().rect_filled(
                cap_rect,
                CornerRadius::same(4),
                to_color32(self.palette.bg_secondary),
            );
            ui.painter().rect_stroke(
                cap_rect,
                CornerRadius::same(4),
                Stroke::new(1.0, panel_border_color(&self.palette)),
                StrokeKind::Inside,
            );
            ui.painter().text(
                cap_rect.center(),
                egui::Align2::CENTER_CENTER,
                &shortcut_lbl,
                cap_font,
                to_color32(self.palette.text_muted),
            );
        }

        let text_max = (w - 30.0 - keycap_w - 8.0).max(0.0);
        if text_max > 24.0 {
            let font = FontId::new(11.5, FontFamily::Proportional);
            let txt = truncate_text_to_width(ui, tr.cmd_palette_placeholder, &font, text_max);
            ui.painter().text(
                Pos2::new(rect.left() + 24.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                txt,
                font,
                to_color32(self.palette.text_muted),
            );
        }

        let palette_a11y = format!("{} ({shortcut_lbl})", tr.cmd_palette_placeholder);
        apply_accessible_button(&resp, &palette_a11y, None, true);
        if resp.has_focus() {
            paint_focus_ring(ui, rect, CornerRadius::same(6), &self.palette);
        }

        if resp.clicked() {
            self.modals.show_command_palette = !self.modals.show_command_palette;
            if self.modals.show_command_palette {
                self.modals.command_palette_selected_idx = 0;
            }
        }
    }

    fn estimate_right_header_group_width(&self, ui: &egui::Ui, tr: &'static I18n) -> f32 {
        let font = FontId::new(11.5, FontFamily::Proportional);
        let mut total = 34.0;
        for lbl in [tr.hdr_pull, tr.hdr_sync, tr.hdr_push, tr.hdr_stash] {
            let w = (22.0 + measure_text_width(ui, font.clone(), lbl) + 10.0).max(52.0) + 16.0;
            total += w + 5.0;
        }
        total
    }

    fn render_header_remote_split_buttons(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let remote_idle = !self.jobs.is_remote_busy();
        let has_stash = !self.snapshot.stashes.is_empty();

        // Rendered right-to-left: Stash -> Push -> Sync -> Pull
        let mut stash_action = None;
        if split_button(ui, "hdr_stash_split", "stash", tr.hdr_stash, true, &self.palette, |ui| {
            ui.set_min_width(190.0);
            if ui.button(format!("{}...", tr.tb_save_stash)).clicked() {
                stash_action = Some(1);
                ui.close_menu();
            }
            if ui.button(tr.hdr_quick_stash_all).clicked() {
                stash_action = Some(2);
                ui.close_menu();
            }
            if ui.add_enabled(has_stash, egui::Button::new(tr.hdr_stash_pop)).clicked() {
                stash_action = Some(3);
                ui.close_menu();
            }
            if ui.button(tr.hdr_stash_list).clicked() {
                stash_action = Some(4);
                ui.close_menu();
            }
        }) {
            stash_action = Some(1);
        }

        let mut push_action = None;
        if split_button(ui, "hdr_push_split", "push", tr.hdr_push, remote_idle, &self.palette, |ui| {
            ui.set_min_width(180.0);
            if ui.button(tr.hdr_push).clicked() {
                push_action = Some(1);
                ui.close_menu();
            }
            if ui.button(tr.hdr_push_tags).clicked() {
                push_action = Some(2);
                ui.close_menu();
            }
            if ui.button(tr.hdr_push_force_lease).clicked() {
                push_action = Some(3);
                ui.close_menu();
            }
        }) {
            push_action = Some(1);
        }

        let mut sync_action = None;
        if split_button(ui, "hdr_sync_split", "sync", tr.hdr_sync, remote_idle, &self.palette, |ui| {
            ui.set_min_width(180.0);
            if ui.button(tr.hdr_sync).clicked() {
                sync_action = Some(1);
                ui.close_menu();
            }
            if ui.button(tr.hdr_fetch_all).clicked() {
                sync_action = Some(2);
                ui.close_menu();
            }
        }) {
            sync_action = Some(1);
        }

        let mut pull_action = None;
        if split_button(ui, "hdr_pull_split", "pull", tr.hdr_pull, remote_idle, &self.palette, |ui| {
            ui.set_min_width(180.0);
            if ui.button(tr.hdr_pull).clicked() {
                pull_action = Some(1);
                ui.close_menu();
            }
            if ui.button(tr.hdr_pull_rebase).clicked() {
                pull_action = Some(2);
                ui.close_menu();
            }
            if ui.button(tr.hdr_fetch_all).clicked() {
                pull_action = Some(3);
                ui.close_menu();
            }
        }) {
            pull_action = Some(1);
        }

        match pull_action {
            Some(1) => self.trigger_pull(ctx),
            Some(2) => self.trigger_pull_with_options(ctx, true),
            Some(3) => self.trigger_fetch_all(ctx),
            _ => {}
        }
        match sync_action {
            Some(1) => self.trigger_sync(ctx),
            Some(2) => self.trigger_fetch_all(ctx),
            _ => {}
        }
        match push_action {
            Some(1) => self.trigger_push_with_options(ctx, false, false),
            Some(2) => self.trigger_push_with_options(ctx, false, true),
            Some(3) => self.confirm_force_push_with_lease(),
            _ => {}
        }
        match stash_action {
            Some(1) => {
                self.modals.new_stash_message = AiAssistant::suggest_stash_name(&self.snapshot.files);
                self.modals.show_stash_modal = true;
            }
            Some(2) => self.dispatch_quick_stash(ctx),
            Some(3) => self.dispatch_pop_latest_stash(ctx),
            Some(4) => {
                self.layout_state.left_bottom_tab = crate::state::LeftBottomTab::Branches;
                self.layout_state.collapsed_branch_sections.remove("sec_stashes");
                if !crate::app::left_sidebar_visible_for_perspective(self.config.active_perspective) {
                    self.config.active_perspective = WindowPerspective::Standard;
                    self.mark_config_dirty(ctx);
                }
            }
            _ => {}
        }
    }
}
