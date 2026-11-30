use crate::app::CleverGitApp;
use crate::modals::{DetachedDialogSpec, dialog_frame_colors, show_detached_dialog};
use crate::state::PendingConfirmAction;
use crate::theme::palette::{on_accent, to_color32};
use crate::worker::{LocalGitOp, MutationPostHint};
use cg_core::WindowPerspective;
use egui::{self, Align, Layout, RichText};

impl CleverGitApp {
    pub(crate) fn render_confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(dlg) = self.modals.confirm_dialog.clone() else {
            return;
        };
        let mut open = true;
        let mut confirmed = false;
        let mut cancelled = false;
        let fg = to_color32(self.palette.text_primary);
        let danger_bg = to_color32(self.palette.diff_del_fg);
        let on_danger = on_accent(&self.palette);
        let tr = self.config.i18n();
        let colors = (
            to_color32(self.palette.bg_secondary),
            crate::theme::palette::panel_border_color(&self.palette),
        );

        show_detached_dialog(
            ctx,
            colors,
            DetachedDialogSpec {
                id: "cg_confirm_dialog",
                title: &dlg.title,
                default_size: [460.0, 185.0],
                min_size: [380.0, 150.0],
                embedded_max_size: None,
                resizable: true,
                show_close_x: true,
            },
            &mut open,
            |_vp_ctx, ui| {
                ui.set_min_width(340.0);
                ui.label(RichText::new(&dlg.message).color(fg));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new(tr.clone_btn_cancel).color(fg))
                        .clicked()
                    {
                        cancelled = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(&dlg.confirm_label)
                                        .strong()
                                        .color(on_danger),
                                )
                                .fill(danger_bg),
                            )
                            .clicked()
                        {
                            confirmed = true;
                        }
                    });
                });
            },
        );

        if confirmed {
            self.modals.confirm_dialog = None;
            self.execute_confirmed_action(ctx, dlg.action);
        } else if cancelled || !open {
            self.modals.confirm_dialog = None;
        }
    }

    pub(crate) fn render_command_console_modal(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let mut open = self.modals.show_command_console_modal;
        let log_len = self.engine.command_log.len();
        let muted_col = to_color32(self.palette.text_muted);
        let accent_col = to_color32(self.palette.accent);
        let colors = dialog_frame_colors(&self.palette);
        show_detached_dialog(
            ctx,
            colors,
            DetachedDialogSpec {
                id: "cg_command_console_modal",
                title: tr.cmd_console_title,
                default_size: [720.0, 380.0],
                min_size: [460.0, 220.0],
                embedded_max_size: None,
                resizable: true,
                show_close_x: true,
            },
            &mut open,
            |_vp_ctx, ui| {
                let err_col = to_color32(self.palette.diff_del_fg);
                let ok_col = to_color32(self.palette.diff_add_fg);
                egui::ScrollArea::vertical()
                    .id_salt("git_command_console_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for idx in 0..log_len {
                            let rec = &self.engine.command_log[log_len - 1 - idx];
                            let exit_col = if rec.exit_code == 0 { ok_col } else { err_col };
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("[{}]", rec.timestamp))
                                        .monospace()
                                        .size(11.0)
                                        .color(muted_col),
                                );
                                ui.label(
                                    RichText::new(format!("exit {}", rec.exit_code))
                                        .monospace()
                                        .size(11.0)
                                        .color(exit_col),
                                );
                                ui.label(
                                    RichText::new(&rec.command_line)
                                        .monospace()
                                        .size(12.0)
                                        .color(accent_col),
                                );
                                ui.label(
                                    RichText::new(format!("({} ms)", rec.duration_ms))
                                        .monospace()
                                        .size(11.0)
                                        .color(muted_col),
                                );
                            });
                            if !rec.stderr_preview.trim().is_empty() {
                                ui.label(
                                    RichText::new(rec.stderr_preview.trim())
                                        .monospace()
                                        .size(11.0)
                                        .color(err_col),
                                );
                            } else if rec.exit_code != 0 && !rec.stdout_preview.trim().is_empty() {
                                ui.label(
                                    RichText::new(rec.stdout_preview.trim())
                                        .monospace()
                                        .size(11.0)
                                        .color(muted_col),
                                );
                            }
                        }
                    });
            },
        );
        self.modals.show_command_console_modal = open;
    }

    fn build_command_palette_actions(&self) -> Vec<(String, &'static str)> {
        let tr = self.config.i18n();
        let clone_label = format!(
            "{} ({})",
            tr.clone_window_title,
            crate::shell::shortcuts::format_primary_shortcut("Shift+O")
        );
        vec![
            (clone_label, "clone"),
            (format!("{} (Alt+1)", tr.persp_working_tree), "wt"),
            (format!("{} (Alt+2)", tr.persp_log_window), "log"),
            (format!("{} (Alt+3)", tr.persp_standard_window), "std"),
            (format!("{} (Alt+4)", tr.persp_conflict_solver), "conflict"),
            (format!("{} (Alt+5)", tr.persp_deepgit_blame), "deepgit"),
            (format!("{} (Alt+6)", tr.persp_pull_requests), "pr"),
            (format!("{}...", tr.dlg_merge_title), "merge_opts"),
            (format!("{}...", tr.dlg_rebase_title), "rebase_opts"),
            (format!("{}...", tr.dlg_irebase_title), "irebase"),
            (format!("{}...", tr.gf_title), "git_flow"),
            (format!("{}...", tr.ff_title), "feature_flow"),
            (tr.std_smart_pull.to_string(), "smart_pull"),
            (format!("{}...", tr.lfs_title), "lfs_manager"),
            (format!("{}...", tr.gerrit_title), "gerrit_push"),
            (format!("{}...", tr.agents_title), "coding_agents"),
            (tr.mgr_tab_remotes.to_string(), "mgr_remotes"),
            (tr.mgr_tab_worktrees.to_string(), "mgr_worktrees"),
            (tr.mgr_tab_submodules.to_string(), "mgr_submodules"),
            (tr.mgr_tab_reflog.to_string(), "mgr_reflog"),
            (tr.patch_menu_item.to_string(), "patch_workflow"),
            (tr.stacks_menu_item.to_string(), "stacks_modal"),
            (tr.stacks_create_child.to_string(), "stack_create_child"),
            (tr.ssh_mgr_menu_item.to_string(), "ssh_key_manager"),
            (tr.mono_menu_item.to_string(), "monorepo_scale"),
            (tr.commit_ai_compose.to_string(), "ai_compose"),
            (tr.hdr_stage_all.to_string(), "stage_all"),
            (
                format!(
                    "{} ({})",
                    tr.hdr_undo_git_action,
                    crate::shell::shortcuts::format_action_shortcut(
                        &self.config,
                        cg_core::ShortcutAction::UndoGit,
                    )
                ),
                "undo_git_action",
            ),
            (tr.hdr_undo_last_commit.to_string(), "undo_commit"),
        ]
    }

    pub(crate) fn render_command_palette_modal(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let actions = self.build_command_palette_actions();
        let palette_chord = self
            .config
            .keybindings
            .get(cg_core::ShortcutAction::CommandPalette);
        let req_focus = ctx.data_mut(|d| {
            let v = d
                .get_temp::<bool>(egui::Id::new("cg_cmd_palette_req_focus"))
                .unwrap_or(false);
            d.insert_temp(egui::Id::new("cg_cmd_palette_req_focus"), false);
            v
        });
        let mut picked_id: Option<&'static str> = None;
        let mut open = self.modals.show_command_palette;
        let mut close_now = false;
        let colors = dialog_frame_colors(&self.palette);

        show_detached_dialog(
            ctx,
            colors,
            DetachedDialogSpec {
                id: "cg_command_palette_modal",
                title: tr.cmd_palette_title,
                default_size: [520.0, 380.0],
                min_size: [400.0, 260.0],
                embedded_max_size: None,
                resizable: true,
                show_close_x: true,
            },
            &mut open,
            |vp_ctx, ui| {
                let detached = vp_ctx.viewport_id() != ctx.viewport_id();
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("cg_cmd_palette_detached"), detached));
                if detached
                    && vp_ctx.input(|i| crate::shell::shortcuts::chord_pressed(i, palette_chord))
                {
                    close_now = true;
                    return;
                }
                let (down_pressed, up_pressed, enter_pressed) = vp_ctx.input_mut(|i| {
                    (
                        i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                        i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                        i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                    )
                });
                let moved_by_key = down_pressed || up_pressed;

                let te_resp = ui.add(
                    egui::TextEdit::singleline(&mut self.modals.command_palette_query)
                        .hint_text(tr.cmd_palette_input_hint)
                        .desired_width(f32::INFINITY),
                );
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("cg_cmd_palette_te_id"), te_resp.id));
                let was_open_id = egui::Id::new("cg_cmd_palette_was_open");
                let was_open = vp_ctx
                    .data(|d| d.get_temp::<bool>(was_open_id))
                    .unwrap_or(false);
                if !was_open || req_focus {
                    if req_focus {
                        vp_ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    }
                    te_resp.request_focus();
                    vp_ctx.data_mut(|d| d.insert_temp(was_open_id, true));
                }
                if te_resp.changed() {
                    self.modals.command_palette_selected_idx = 0;
                }
                ui.add_space(6.0);
                let q = self.modals.command_palette_query.to_lowercase();
                let matching: Vec<(&str, &'static str)> = actions
                    .iter()
                    .filter(|(label, _)| q.is_empty() || label.to_lowercase().contains(&q))
                    .map(|(label, id)| (label.as_str(), *id))
                    .collect();

                if !matching.is_empty() {
                    if down_pressed {
                        self.modals.command_palette_selected_idx =
                            (self.modals.command_palette_selected_idx + 1).min(matching.len() - 1);
                    } else if up_pressed {
                        self.modals.command_palette_selected_idx =
                            self.modals.command_palette_selected_idx.saturating_sub(1);
                    } else {
                        self.modals.command_palette_selected_idx =
                            self.modals.command_palette_selected_idx.min(matching.len() - 1);
                    }
                    if enter_pressed {
                        picked_id = Some(matching[self.modals.command_palette_selected_idx].1);
                    }
                } else {
                    self.modals.command_palette_selected_idx = 0;
                }

                let sel_idx = self.modals.command_palette_selected_idx;
                let list_h = (ui.available_height() - 36.0).max(160.0);
                egui::ScrollArea::vertical()
                    .id_salt("command_palette_scroll")
                    .max_height(list_h)
                    .auto_shrink([false, true])
                    .show_rows(ui, 22.0, matching.len(), |ui, row_range| {
                        for idx in row_range {
                            let (label, id) = matching[idx];
                            let is_sel = idx == sel_idx;
                            let row_resp = ui.selectable_label(is_sel, label);
                            if moved_by_key && is_sel {
                                row_resp.scroll_to_me(Some(Align::Center));
                            }
                            if row_resp.clicked() {
                                picked_id = Some(id);
                            }
                        }
                    });
                ui.separator();
                if ui.button(tr.btn_close).clicked() {
                    close_now = true;
                }
            },
        );
        if let Some(id) = picked_id {
            self.execute_command_palette_action(ctx, id);
            self.modals.command_palette_query.clear();
            self.modals.show_command_palette = false;
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("cg_cmd_palette_was_open"), false));
        } else if close_now || !open {
            self.modals.command_palette_query.clear();
            self.modals.show_command_palette = false;
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("cg_cmd_palette_was_open"), false));
        }
    }

    fn execute_command_palette_action(&mut self, ctx: &egui::Context, id: &str) {
        match id {
            "clone" => self.open_clone_wizard(ctx),
            "wt" => {
                self.config.active_perspective = WindowPerspective::WorkingTree;
                self.mark_config_dirty(ctx);
            }
            "log" => {
                self.config.active_perspective = WindowPerspective::LogGraph;
                self.mark_config_dirty(ctx);
            }
            "std" => {
                self.config.active_perspective = WindowPerspective::Standard;
                self.mark_config_dirty(ctx);
            }
            "conflict" => {
                let target = self.selection.selected_file_path.clone();
                self.open_conflict_solver_window(ctx, target.as_deref());
            }
            "deepgit" => {
                self.config.active_perspective = WindowPerspective::DeepGit;
                self.hydrate_active_perspective(ctx);
                self.mark_config_dirty(ctx);
            }
            "pr" => {
                self.config.active_perspective = WindowPerspective::Hosting;
                self.mark_config_dirty(ctx);
            }
            "merge_opts" => {
                let target = self.default_workflow_target_branch();
                self.modals.workflows.merge.open_for(&target);
            }
            "rebase_opts" => {
                let target = self.default_workflow_target_branch();
                self.modals.workflows.rebase.open_for(&target);
            }
            "irebase" => {
                let base = self.default_irebase_base();
                self.request_open_interactive_rebase(ctx, &base);
            }
            "git_flow" => {
                self.modals.workflows.git_flow.open = true;
            }
            "feature_flow" => {
                self.parity.feature_flow_open = true;
            }
            "smart_pull" => {
                let tr = self.config.i18n();
                if let Some(repo) = self.config.active_repo_path.clone() {
                    let auth = self.resolve_remote_clone_auth();
                    let rebase = self.config.pull_rebase_by_default;
                    let autostash = self.config.auto_stash_on_pull;
                    self.dispatch_parity_job(
                        ctx,
                        tr.std_smart_pull,
                        crate::worker::parity_jobs::ParityJobOp::SmartPull {
                            repo,
                            rebase,
                            autostash,
                            auth,
                        },
                    );
                }
            }
            "lfs_manager" => {
                let tr = self.config.i18n();
                self.parity.lfs_modal_open = true;
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.dispatch_parity_job(
                        ctx,
                        tr.lfs_title,
                        crate::worker::parity_jobs::ParityJobOp::LfsRefreshRemote { repo },
                    );
                }
            }
            "gerrit_push" => {
                if let Some(g) = &self.snapshot.gerrit_remote {
                    self.parity.gerrit_remote = g.remote_name.clone();
                    self.parity.gerrit_target_branch = g.default_branch.clone();
                }
                self.parity.gerrit_modal_open = true;
            }
            "coding_agents" => {
                let tr = self.config.i18n();
                self.parity.agents_modal_open = true;
                if let Some(repo) = self.config.active_repo_path.clone() {
                    let prefix = self.config.coding_agent.branch_prefix.clone();
                    self.dispatch_parity_job(
                        ctx,
                        tr.agents_title,
                        crate::worker::parity_jobs::ParityJobOp::AgentListSessions {
                            repo,
                            branch_prefix: prefix,
                        },
                    );
                }
            }
            _ => self.execute_command_palette_secondary_action(ctx, id),
        }
    }

    fn execute_command_palette_secondary_action(&mut self, ctx: &egui::Context, id: &str) {
        match id {
            "mgr_remotes" => self.open_repo_manager_tab(ctx, crate::state::RepoManagerTab::Remotes),
            "mgr_worktrees" => {
                self.open_repo_manager_tab(ctx, crate::state::RepoManagerTab::Worktrees);
            }
            "mgr_submodules" => {
                self.open_repo_manager_tab(ctx, crate::state::RepoManagerTab::Submodules);
            }
            "mgr_reflog" => self.open_repo_manager_tab(ctx, crate::state::RepoManagerTab::Reflog),
            "patch_workflow" => {
                self.open_patch_dialog(ctx, crate::modals::patch_dialog::PatchDialogTab::Export);
            }
            "stacks_modal" => {
                self.open_stacks_modal(ctx);
            }
            "stack_create_child" => {
                if !self.snapshot.is_detached_head && !self.snapshot.head_branch.is_empty() {
                    self.modals.stacks.new_child_parent = self.snapshot.head_branch.clone();
                    self.modals.stacks.select_branch(Some(self.snapshot.head_branch.clone()));
                }
                self.open_stacks_modal(ctx);
            }
            "ssh_key_manager" => {
                self.open_ssh_keys_modal(ctx);
            }
            "monorepo_scale" => {
                self.open_monorepo_scale_modal(ctx);
            }
            "ai_compose" => self.spawn_ai_compose(ctx),
            "stage_all" => {
                let tr = self.config.i18n();
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.dispatch_local_git_action(
                        ctx,
                        LocalGitOp::StageAll { repo },
                        tr.hdr_stage_all,
                        tr.hdr_stage_all.to_string(),
                        MutationPostHint::None,
                    );
                }
            }
            "undo_git_action" => self.trigger_git_undo(ctx),
            "undo_commit" => {
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.request_confirmation(PendingConfirmAction::UndoLastCommit { repo });
                }
            }
            _ => {}
        }
    }
}
