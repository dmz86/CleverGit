use cg_core::I18n;
use cg_git::FileChangeKind;
use cg_providers::AiAssistant;
use eframe::egui::{self, CornerRadius, Sense, Stroke, StrokeKind, Vec2};

use crate::app::CleverGitApp;
use crate::icons::{paint_utility_icon, UtilityIconKind};
use crate::state::{PendingConfirmAction, RepoManagerTab};
use crate::theme::palette::panel_border_color;
use crate::theme::to_color32;
use crate::widgets::{apply_accessible_button, paint_focus_ring};
use crate::worker::{LocalGitOp, MutationPostHint};

impl CleverGitApp {
    pub(crate) fn default_workflow_target_branch(&self) -> String {
        self.snapshot
            .branches_local
            .iter()
            .find(|b| !b.is_current)
            .map(|b| b.name.clone())
            .or_else(|| self.snapshot.branches_remote.first().map(|b| b.name.clone()))
            .unwrap_or_default()
    }

    pub(crate) fn default_irebase_base(&self) -> String {
        if self.snapshot.commits.len() > 5 {
            "HEAD~5".to_string()
        } else {
            self.snapshot
                .commits
                .last()
                .map(|c| c.oid.clone())
                .unwrap_or_else(|| "HEAD~1".to_string())
        }
    }

    pub(crate) fn open_repo_manager_tab(&mut self, ctx: &egui::Context, tab: RepoManagerTab) {
        self.modals.workflows.repo_managers.open = true;
        self.modals.workflows.repo_managers.active_tab = tab;
        if tab == RepoManagerTab::Reflog {
            self.request_load_reflog(ctx, 100);
        }
    }

    pub(crate) fn render_header_more_actions(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let bar_id = ui.make_persistent_id("hdr_more_actions_bar");
        let mut bar_state = egui::menu::BarState::load(ctx, bar_id);
        let (rect, resp) = ui
            .push_id("hdr_more_actions_btn", |ui| {
                ui.allocate_exact_size(Vec2::new(28.0, 28.0), Sense::click())
            })
            .inner;
        let is_open = bar_state.as_ref().is_some_and(|r| r.id == resp.id);
        let bg = if is_open || resp.hovered() {
            to_color32(self.palette.bg_elevated)
        } else {
            to_color32(self.palette.bg_secondary)
        };
        ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(
                1.0,
                if is_open {
                    to_color32(self.palette.accent)
                } else {
                    panel_border_color(&self.palette)
                },
            ),
            StrokeKind::Inside,
        );
        paint_utility_icon(
            ui.painter(),
            rect.center(),
            14.0,
            UtilityIconKind::MoreDots,
            to_color32(self.palette.text_primary),
            bg,
        );
        apply_accessible_button(&resp, tr.hdr_more_git_actions, None, true);
        if resp.has_focus() {
            paint_focus_ring(ui, rect, CornerRadius::same(6), &self.palette);
        }
        let has_sel =
            self.selection.selected_file_path.is_some() || !self.selection.selected_file_paths.is_empty();
        let branch_targets = self.collect_more_actions_branches();
        let mut merge_target: Option<String> = None;
        let mut rebase_target: Option<String> = None;
        let mut open_merge_opts = false;
        let mut open_rebase_opts = false;
        let mut open_irebase = false;
        let mut open_manager_tab: Option<RepoManagerTab> = None;

        bar_state.bar_menu(&resp, |ui| {
            ui.set_min_width(240.0);
            if ui.add_enabled(has_sel, egui::Button::new(tr.tb_stage)).clicked() {
                self.dispatch_stage_selected(ctx);
                ui.close_menu();
            }
            if ui.add_enabled(has_sel, egui::Button::new(tr.tb_index_editor)).clicked()
                && let Some(p) = self.selection.selected_file_path.clone()
            {
                self.request_load_into_index_editor(ctx, &p);
                self.modals.show_index_editor_modal = true;
                ui.close_menu();
            }
            if ui.add_enabled(has_sel, egui::Button::new(tr.tb_unstage)).clicked() {
                self.dispatch_unstage_selected(ctx);
                ui.close_menu();
            }
            if ui.add_enabled(has_sel, egui::Button::new(tr.tb_discard)).clicked() {
                self.confirm_discard_selected();
                ui.close_menu();
            }
            ui.separator();
            render_more_actions_branch_ops(
                ui,
                tr,
                &branch_targets,
                &mut merge_target,
                &mut rebase_target,
                &mut open_merge_opts,
                &mut open_rebase_opts,
                &mut open_irebase,
            );
            if ui.button(format!("{}...", tr.gf_title)).clicked() {
                self.modals.workflows.git_flow.open = true;
                ui.close_menu();
            }
            self.render_more_actions_parity_items(ui, ctx, tr);
            ui.separator();
            ui.menu_button(tr.mgr_title, |ui| {
                for (lbl, tab) in [
                    (tr.mgr_tab_remotes, RepoManagerTab::Remotes),
                    (tr.mgr_tab_worktrees, RepoManagerTab::Worktrees),
                    (tr.mgr_tab_submodules, RepoManagerTab::Submodules),
                    (tr.mgr_tab_reflog, RepoManagerTab::Reflog),
                ] {
                    if ui.button(lbl).clicked() {
                        open_manager_tab = Some(tab);
                        ui.close_menu();
                    }
                }
            });
        });
        bar_state.store(ctx, bar_id);

        self.apply_more_actions_result(
            ctx,
            merge_target,
            rebase_target,
            open_merge_opts,
            open_rebase_opts,
            open_irebase,
            open_manager_tab,
        );
        resp.on_hover_text(tr.hdr_more_git_actions);
    }

    fn render_more_actions_parity_items(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        if ui.button(format!("{}...", tr.ff_title)).clicked() {
            self.parity.feature_flow_open = true;
            ui.close_menu();
        }
        if ui.button(tr.std_smart_pull).clicked()
            && let Some(repo) = self.config.active_repo_path.clone()
        {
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
            ui.close_menu();
        }
        if ui.button(format!("{}...", tr.lfs_title)).clicked() {
            self.parity.lfs_modal_open = true;
            if let Some(repo) = self.config.active_repo_path.clone() {
                self.dispatch_parity_job(
                    ctx,
                    tr.lfs_title,
                    crate::worker::parity_jobs::ParityJobOp::LfsRefreshRemote { repo },
                );
            }
            ui.close_menu();
        }
        if ui.button(format!("{}...", tr.gerrit_title)).clicked() {
            if let Some(g) = &self.snapshot.gerrit_remote {
                self.parity.gerrit_remote = g.remote_name.clone();
                self.parity.gerrit_target_branch = g.default_branch.clone();
            }
            self.parity.gerrit_modal_open = true;
            ui.close_menu();
        }
        if ui.button(format!("{}...", tr.agents_title)).clicked() {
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
            ui.close_menu();
        }
        if ui.button(tr.patch_menu_item).clicked() {
            self.open_patch_dialog(ctx, crate::modals::patch_dialog::PatchDialogTab::Export);
            ui.close_menu();
        }
        if ui.button(tr.stacks_menu_item).clicked() {
            self.open_stacks_modal(ctx);
            ui.close_menu();
        }
        if ui.button(tr.ssh_mgr_menu_item).clicked() {
            self.open_ssh_keys_modal(ctx);
            ui.close_menu();
        }
        if ui.button(tr.mono_menu_item).clicked() {
            self.open_monorepo_scale_modal(ctx);
            ui.close_menu();
        }
    }

    fn collect_more_actions_branches(&self) -> Vec<String> {
        let mut branch_targets: Vec<String> = self
            .snapshot
            .branches_local
            .iter()
            .filter(|b| !b.is_current)
            .map(|b| b.name.clone())
            .collect();
        for rb in self.snapshot.branches_remote.iter().take(12) {
            if !branch_targets.contains(&rb.name) {
                branch_targets.push(rb.name.clone());
            }
        }
        branch_targets
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_more_actions_result(
        &mut self,
        ctx: &egui::Context,
        merge_target: Option<String>,
        rebase_target: Option<String>,
        open_merge_opts: bool,
        open_rebase_opts: bool,
        open_irebase: bool,
        open_manager_tab: Option<RepoManagerTab>,
    ) {
        let tr = self.config.i18n();
        if let Some(branch) = merge_target
            && let Some(repo) = self.config.active_repo_path.clone()
        {
            self.dispatch_local_git_action(
                ctx,
                LocalGitOp::MergeBranch {
                    repo,
                    branch: branch.clone(),
                    no_ff: false,
                    squash: false,
                },
                tr.tb_merge,
                format!("{} '{branch}'", tr.tb_merge),
                MutationPostHint::None,
            );
        }
        if let Some(onto) = rebase_target
            && let Some(repo) = self.config.active_repo_path.clone()
        {
            self.dispatch_local_git_action(
                ctx,
                LocalGitOp::RebaseOnto {
                    repo,
                    onto: onto.clone(),
                },
                tr.tb_rebase,
                format!("{} '{onto}'", tr.tb_rebase),
                MutationPostHint::None,
            );
        }
        if open_merge_opts {
            let target = self.default_workflow_target_branch();
            self.modals.workflows.merge.open_for(&target);
        }
        if open_rebase_opts {
            let target = self.default_workflow_target_branch();
            self.modals.workflows.rebase.open_for(&target);
        }
        if open_irebase {
            let base = self.default_irebase_base();
            self.request_open_interactive_rebase(ctx, &base);
        }
        if let Some(tab) = open_manager_tab {
            self.open_repo_manager_tab(ctx, tab);
        }
    }

    pub(crate) fn dispatch_stage_all(&mut self, ctx: &egui::Context) {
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

    pub(crate) fn dispatch_unstage_all(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        if let Some(repo) = self.config.active_repo_path.clone() {
            self.dispatch_local_git_action(
                ctx,
                LocalGitOp::UnstageAll { repo },
                tr.hdr_unstage_all,
                tr.hdr_unstage_all.to_string(),
                MutationPostHint::None,
            );
        }
    }

    pub(crate) fn dispatch_stage_selected(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        if self.selection.selected_file_paths.len() > 1 {
            let paths: Vec<String> = self.selection.selected_file_paths.iter().cloned().collect();
            let count = paths.len();
            self.dispatch_local_git_action(
                ctx,
                LocalGitOp::StageFiles { repo, paths },
                tr.tb_stage,
                format!("{} ({count})", tr.tb_stage),
                MutationPostHint::None,
            );
        } else if let Some(path) = self.selection.selected_file_path.clone() {
            self.dispatch_local_git_action(
                ctx,
                LocalGitOp::StageFile {
                    repo,
                    path: path.clone(),
                },
                &format!("{} '{path}'", tr.tb_stage),
                format!("{} '{path}'", tr.tb_stage),
                MutationPostHint::None,
            );
        }
    }

    pub(crate) fn dispatch_unstage_selected(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        if self.selection.selected_file_paths.len() > 1 {
            let paths: Vec<String> = self.selection.selected_file_paths.iter().cloned().collect();
            let count = paths.len();
            self.dispatch_local_git_action(
                ctx,
                LocalGitOp::UnstageFiles { repo, paths },
                tr.tb_unstage,
                format!("{} ({count})", tr.tb_unstage),
                MutationPostHint::None,
            );
        } else if let Some(path) = self.selection.selected_file_path.clone() {
            self.dispatch_local_git_action(
                ctx,
                LocalGitOp::UnstageFile {
                    repo,
                    path: path.clone(),
                },
                &format!("{} '{path}'", tr.tb_unstage),
                format!("{} '{path}'", tr.tb_unstage),
                MutationPostHint::None,
            );
        }
    }

    pub(crate) fn confirm_discard_selected(&mut self) {
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        if self.selection.selected_file_paths.len() > 1 {
            let items: Vec<(String, bool)> = self
                .selection
                .selected_file_paths
                .iter()
                .map(|p| {
                    let untracked = self
                        .snapshot
                        .files
                        .iter()
                        .find(|f| &f.path == p)
                        .is_some_and(|f| f.worktree_status == FileChangeKind::Untracked);
                    (p.clone(), untracked)
                })
                .collect();
            self.request_confirmation(PendingConfirmAction::DiscardFiles { repo, items });
        } else if let Some(path) = self.selection.selected_file_path.clone() {
            let untracked = self
                .snapshot
                .files
                .iter()
                .find(|f| f.path == path)
                .is_some_and(|f| f.worktree_status == FileChangeKind::Untracked);
            self.request_confirmation(PendingConfirmAction::DiscardFile {
                repo,
                path,
                untracked,
            });
        }
    }

    pub(crate) fn dispatch_quick_stash(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        if let Some(repo) = self.config.active_repo_path.clone() {
            let msg = AiAssistant::suggest_stash_name(&self.snapshot.files);
            let ok = format!("{}: '{msg}'", tr.tb_save_stash);
            self.dispatch_local_git_action(
                ctx,
                LocalGitOp::StashSave {
                    repo,
                    message: msg,
                    include_untracked: true,
                },
                tr.tb_save_stash,
                ok,
                MutationPostHint::None,
            );
        }
    }

    pub(crate) fn dispatch_pop_latest_stash(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        if let (Some(repo), Some(st)) = (
            self.config.active_repo_path.clone(),
            self.snapshot.stashes.first().cloned(),
        ) {
            let ok = format!("{} {}", tr.hdr_stash_pop, st.selector);
            self.dispatch_local_git_action(
                ctx,
                LocalGitOp::StashApply {
                    repo,
                    selector: st.selector.clone(),
                    pop: true,
                },
                &format!("{} {}", tr.hdr_stash_pop, st.selector),
                ok,
                MutationPostHint::None,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_more_actions_branch_ops(
    ui: &mut egui::Ui,
    tr: &'static I18n,
    branch_targets: &[String],
    merge_target: &mut Option<String>,
    rebase_target: &mut Option<String>,
    open_merge_opts: &mut bool,
    open_rebase_opts: &mut bool,
    open_irebase: &mut bool,
) {
    if ui.button(format!("{}...", tr.dlg_merge_title)).clicked() {
        *open_merge_opts = true;
        ui.close_menu();
    }
    ui.menu_button(tr.tb_merge, |ui| {
        if branch_targets.is_empty() {
            ui.add_enabled(false, egui::Button::new(tr.hdr_no_other_branches));
        } else {
            for br in branch_targets {
                if ui.button(br).clicked() {
                    *merge_target = Some(br.clone());
                    ui.close_menu();
                }
            }
        }
    });
    if ui.button(format!("{}...", tr.dlg_rebase_title)).clicked() {
        *open_rebase_opts = true;
        ui.close_menu();
    }
    ui.menu_button(tr.tb_rebase, |ui| {
        if branch_targets.is_empty() {
            ui.add_enabled(false, egui::Button::new(tr.hdr_no_other_branches));
        } else {
            for br in branch_targets {
                if ui.button(br).clicked() {
                    *rebase_target = Some(br.clone());
                    ui.close_menu();
                }
            }
        }
    });
    if ui.button(format!("{}...", tr.dlg_irebase_title)).clicked() {
        *open_irebase = true;
        ui.close_menu();
    }
}
