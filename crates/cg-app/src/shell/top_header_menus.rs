use cg_core::{I18n, ShortcutAction, WindowPerspective};
use eframe::egui;

use crate::app::CleverGitApp;
use crate::shell::activity_rail::localized_perspective_label;
use crate::shell::shortcuts::{format_action_shortcut, format_primary_shortcut};
use crate::state::{PendingConfirmAction, RepoManagerTab};

impl CleverGitApp {
    pub(crate) fn render_compact_menu_items(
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
            if ui.button(tr.mono_menu_item).clicked() {
                ui.close_menu();
                self.open_monorepo_scale_modal(ctx);
            }
            if let Some(repo) = self.config.active_repo_path.clone() {
                ui.separator();
                if ui.button(tr.os_open_terminal).clicked() {
                    ui.close_menu();
                    self.trigger_os_quick_action(
                        &repo,
                        None,
                        crate::shell::os_actions::OsQuickAction::OpenInTerminal,
                    );
                }
                if ui.button(tr.os_reveal_file_manager).clicked() {
                    ui.close_menu();
                    self.trigger_os_quick_action(
                        &repo,
                        None,
                        crate::shell::os_actions::OsQuickAction::RevealInFileManager,
                    );
                }
                if ui.button(tr.os_open_default_editor).clicked() {
                    ui.close_menu();
                    self.trigger_os_quick_action(
                        &repo,
                        None,
                        crate::shell::os_actions::OsQuickAction::OpenInDefaultEditor,
                    );
                }
            }
        });
        ui.menu_button(tr.menu_edit, |ui| {
            let can_undo = self
                .undo_stack
                .can_undo(self.config.active_repo_path.as_ref());
            let undo_shortcut = format_action_shortcut(&self.config, ShortcutAction::UndoGit);
            let undo_lbl = self
                .undo_stack
                .peek(self.config.active_repo_path.as_ref())
                .map(|r| {
                    format!(
                        "{}: {} ({undo_shortcut})",
                        tr.hdr_undo_git_action,
                        crate::state::undo_stack::undo_op_label(r.kind, tr),
                    )
                })
                .unwrap_or_else(|| format!("{} ({undo_shortcut})", tr.hdr_undo_git_action));
            if ui.add_enabled(can_undo, egui::Button::new(undo_lbl)).clicked() {
                ui.close_menu();
                self.trigger_git_undo(ctx);
            }
            ui.separator();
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
            changed |= ui
                .checkbox(&mut self.config.file_filter.recursive, tr.hdr_subdirs)
                .changed();
            changed |= ui
                .checkbox(
                    &mut self.config.file_filter.show_unchanged,
                    tr.hdr_show_unchanged,
                )
                .changed();
            changed |= ui
                .checkbox(
                    &mut self.config.file_filter.split_staged_table,
                    tr.hdr_split_files_table,
                )
                .changed();
            if changed {
                self.mark_config_dirty(ctx);
            }
            ui.separator();
            if ui.button(tr.view_zoom_in).clicked() {
                ui.close_menu();
                self.set_ui_zoom(ctx, self.config.ui_zoom + 0.1);
            }
            if ui.button(tr.view_zoom_out).clicked() {
                ui.close_menu();
                self.set_ui_zoom(ctx, self.config.ui_zoom - 0.1);
            }
            if ui.button(tr.view_zoom_reset).clicked() {
                ui.close_menu();
                self.set_ui_zoom(ctx, cg_core::DEFAULT_UI_ZOOM);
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
            if ui.button(tr.sb_fetch_all_repos).clicked() {
                ui.close_menu();
                self.trigger_bulk_fetch_repos(ctx, None);
            }
            ui.separator();
            if ui.button(tr.ssh_mgr_menu_item).clicked() {
                ui.close_menu();
                self.open_ssh_keys_modal(ctx);
            }
            if ui.button(format!("{}...", tr.lfs_title)).clicked() {
                ui.close_menu();
                self.parity.lfs_modal_open = true;
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.dispatch_parity_job(
                        ctx,
                        tr.lfs_title,
                        crate::worker::parity_jobs::ParityJobOp::LfsRefreshRemote { repo },
                    );
                }
            }
            if ui.button(format!("{}...", tr.gerrit_title)).clicked() {
                ui.close_menu();
                self.parity.gerrit_modal_open = true;
            }
        });
        ui.menu_button(tr.menu_local, |ui| {
            self.render_compact_menu_local_items(ui, ctx, tr);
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
            ui.label(tr.help_about_version);
        });
    }

    fn render_compact_menu_local_items(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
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
        if ui.button(format!("{}...", tr.ff_title)).clicked() {
            ui.close_menu();
            self.parity.feature_flow_open = true;
        }
        if ui.button(format!("{}...", tr.agents_title)).clicked() {
            ui.close_menu();
            self.parity.agents_modal_open = true;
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
        if ui.button(tr.patch_menu_item).clicked() {
            ui.close_menu();
            self.open_patch_dialog(ctx, crate::modals::patch_dialog::PatchDialogTab::Export);
        }
        if ui.button(tr.stacks_menu_item).clicked() {
            ui.close_menu();
            self.open_stacks_modal(ctx);
        }
        ui.separator();
        if ui.button(tr.hdr_undo_last_commit).clicked() {
            ui.close_menu();
            if let Some(repo) = self.config.active_repo_path.clone() {
                self.request_confirmation(PendingConfirmAction::UndoLastCommit { repo });
            }
        }
    }
}
