use cg_core::WindowPerspective;
use eframe::egui;

use crate::app::CleverGitApp;
use crate::shell::os_actions::OsQuickAction;
use crate::state::PendingConfirmAction;
use crate::widgets::file_table::FileTableAction;
use crate::worker::{LocalGitOp, MutationPostHint};

impl CleverGitApp {
    pub(crate) fn handle_file_table_action(
        &mut self,
        ctx: &egui::Context,
        is_staged_table: bool,
        act: FileTableAction,
    ) {
        match act {
            FileTableAction::Select(path) => {
                let eff_staged = self.effective_staged_for_path(&path, is_staged_table);
                self.selection.files_focus_staged = Some(is_staged_table);
                self.selection.commit_graph_focused = false;
                self.selection.selected_file_paths.clear();
                self.selection.selected_file_paths.insert(path.clone());
                self.selection.selected_file_anchor = Some((is_staged_table, path.clone()));
                self.request_select_working_tree_file(ctx, &path, eff_staged);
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
            FileTableAction::OpenInTerminal(path) => {
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.trigger_os_quick_action(&repo, Some(&path), OsQuickAction::OpenInTerminal);
                }
            }
            FileTableAction::RevealInFileManager(path) => {
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.trigger_os_quick_action(
                        &repo,
                        Some(&path),
                        OsQuickAction::RevealInFileManager,
                    );
                }
            }
            FileTableAction::OpenInDefaultEditor(path) => {
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.trigger_os_quick_action(
                        &repo,
                        Some(&path),
                        OsQuickAction::OpenInDefaultEditor,
                    );
                }
            }
        }
    }
}
