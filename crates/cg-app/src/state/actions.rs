use cg_core::WindowPerspective;
use cg_diff::IgnoreWhitespace;
use cg_git::CloneAuth;
use cg_providers::HostingIntegration;
use eframe::egui;

use crate::app::CleverGitApp;
use crate::state::actions_confirm::{confirm_action_dialog_copy, confirm_action_to_local_op};
use crate::state::{ConfirmDialogState, PendingConfirmAction};
use crate::worker::{LocalGitOp, MutationPostHint, RemoteGitOp};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ActiveKeyboardOwner {
    None,
    BranchesTree,
    Files(bool),
    CommitGraph,
    Journal,
    CommitChangedFiles,
    DeepGitBlame,
}

impl CleverGitApp {
    pub(crate) fn request_confirmation(&mut self, action: PendingConfirmAction) {
        let tr = self.config.i18n();
        let (title, message, confirm_label) = confirm_action_dialog_copy(&action, tr);
        self.modals.confirm_dialog = Some(ConfirmDialogState {
            title,
            message,
            confirm_label,
            action,
        });
    }

    pub(crate) fn execute_confirmed_action(
        &mut self,
        ctx: &egui::Context,
        action: PendingConfirmAction,
    ) {
        if let PendingConfirmAction::ForcePushWithLease { repo, .. } = action {
            self.dispatch_push_for_repo(ctx, repo, true, false);
            return;
        }
        let tr = self.config.i18n();
        let Some((toast, op, label, ok_toast)) = confirm_action_to_local_op(action, tr) else {
            return;
        };
        let rules = self.compiled_ref_rules();
        self.modals.status_toast = toast;
        self.modals.toast_is_error = false;
        self.jobs.dispatch_local_mutation(
            ctx,
            op,
            rules,
            label,
            ok_toast,
            MutationPostHint::None,
        );
    }

    /// Dispatch a non-blocking branch/ref checkout with optional auto-stash.
    pub(crate) fn checkout_target_with_autostash(&mut self, ctx: &egui::Context, target: &str) {
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        let tr = self.config.i18n();
        let cur_br = self.snapshot.head_branch.clone();
        let auto_stash = self.config.auto_stash_on_checkout;
        let rules = self.compiled_ref_rules();
        self.modals.status_toast = format!("{} '{target}'...", tr.sb_checkout);
        self.modals.toast_is_error = false;
        self.jobs.dispatch_local_mutation(
            ctx,
            LocalGitOp::CheckoutWithAutostash {
                repo,
                current_branch: cur_br,
                target: target.to_string(),
                auto_stash,
            },
            rules,
            tr.sb_checkout,
            format!("{} '{target}'", tr.sb_checkout),
            MutationPostHint::None,
        );
    }

    pub(crate) fn dispatch_local_git_action(
        &mut self,
        ctx: &egui::Context,
        op: LocalGitOp,
        action_label: &str,
        ok_toast: String,
        post_hint: MutationPostHint,
    ) {
        let rules = self.compiled_ref_rules();
        self.modals.status_toast = format!("{action_label}...");
        self.modals.toast_is_error = false;
        self.jobs
            .dispatch_local_mutation(ctx, op, rules, action_label, ok_toast, post_hint);
    }

    /// Request asynchronous loading of the real repository file `path` into `conflict_doc`.
    pub(crate) fn request_load_conflict_document_for_file(
        &mut self,
        ctx: &egui::Context,
        path: &str,
    ) {
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        let head_branch = self.snapshot.head_branch.clone();
        let head_oid = self.snapshot.head_oid.clone();
        let is_conflicted = self
            .snapshot
            .files
            .iter()
            .any(|f| f.path == path && f.is_conflicted);
        let local_branches: Vec<(String, String, bool)> = self
            .snapshot
            .branches_local
            .iter()
            .filter(|b| !b.is_current && b.name != head_branch)
            .take(3)
            .map(|b| (b.name.clone(), b.head_oid.clone(), b.is_current))
            .collect();
        self.jobs.dispatch_load_conflict_doc(
            ctx,
            repo,
            path.to_string(),
            head_branch,
            head_oid,
            is_conflicted,
            local_branches,
        );
    }

    pub(crate) fn preferred_conflict_target_file(&self) -> Option<String> {
        self.snapshot
            .files
            .iter()
            .find(|f| f.is_conflicted)
            .map(|f| f.path.clone())
            .or_else(|| self.selection.selected_file_path.clone())
            .or_else(|| self.snapshot.files.first().map(|f| f.path.clone()))
    }

    pub(crate) fn hydrate_active_perspective(&mut self, ctx: &egui::Context) {
        match self.config.active_perspective {
            cg_core::WindowPerspective::DeepGit if self.selection.blame_entries.is_empty() => {
                self.request_refresh_deepgit(ctx);
            }
            cg_core::WindowPerspective::ConflictSolver
                if self.conflict.conflict_doc.file_path.is_empty()
                    && !self.jobs.is_conflict_doc_busy() =>
            {
                if let Some(target) = self.preferred_conflict_target_file() {
                    self.selection.selected_file_path = Some(target.clone());
                    self.request_load_conflict_document_for_file(ctx, &target);
                }
            }
            cg_core::WindowPerspective::Hosting => {
                if let Some(repo) = self.config.active_repo_path.as_ref()
                    && !self.modals.stacks.busy
                    && (self.modals.stacks.loaded_repo.as_ref() != Some(repo)
                        || (self.modals.stacks.loaded_snapshot_gen != 0
                            && self.modals.stacks.loaded_snapshot_gen
                                != self.caches.snapshot_generation))
                    && crate::worker::fs_watcher::resolve_git_dir_for_watch(repo)
                        .join("clevergit-stacks.json")
                        .is_file()
                {
                    self.refresh_stacks_modal(ctx);
                }
            }
            _ => {}
        }
    }

    /// Open the standalone 3-Way Conflict Solver window (`[<file>] - Conflict Solver`).
    pub(crate) fn open_conflict_solver_window(
        &mut self,
        ctx: &egui::Context,
        target_file: Option<&str>,
    ) {
        let resolved_target = target_file
            .map(String::from)
            .or_else(|| self.preferred_conflict_target_file());

        self.conflict.show_conflict_solver_window = true;
        if let Some(path) = resolved_target {
            self.selection.selected_file_path = Some(path.clone());
            self.request_load_conflict_document_for_file(ctx, &path);
        }
    }

    pub(crate) fn request_select_working_tree_file(
        &mut self,
        ctx: &egui::Context,
        path: &str,
        staged: bool,
    ) {
        let file_changed = self.selection.selected_file_path.as_deref() != Some(path);
        if file_changed {
            self.selection.expanded_diff_blocks.clear();
            self.selection.diff_h_scroll_x = 0.0;
            crate::widgets::diff_text_selection::clear_diff_selection(ctx);
        }
        self.selection.selected_file_path = Some(path.to_string());
        self.selection.selected_file_staged = staged;
        if !self.selection.selected_file_paths.contains(path) {
            self.selection.selected_file_paths.clear();
            self.selection.selected_file_paths.insert(path.to_string());
            self.selection.selected_file_anchor = Some((staged, path.to_string()));
        }
        let Some(repo_path) = self.config.active_repo_path.clone() else {
            return;
        };
        let ignore_ws = if self.selection.diff_ignore_ws {
            IgnoreWhitespace::All
        } else {
            IgnoreWhitespace::None
        };
        self.jobs.dispatch_working_tree_diff(
            ctx,
            repo_path,
            path.to_string(),
            staged,
            self.selection.diff_compact,
            self.selection.expanded_diff_blocks.clone(),
            ignore_ws,
        );
        if self.modals.show_index_editor_modal {
            self.request_load_into_index_editor(ctx, path);
        }
        if (self.conflict.show_conflict_solver_window
            || self.config.active_perspective == cg_core::WindowPerspective::ConflictSolver)
            && (file_changed
                || self.conflict.conflict_doc.file_path != path
                || self.conflict.conflict_doc.segments.is_empty())
        {
            self.request_load_conflict_document_for_file(ctx, path);
        }
    }

    pub(crate) fn request_recompute_active_diffs(&mut self, ctx: &egui::Context) {
        if let Some(path) = self.selection.selected_file_path.clone() {
            let staged = self.selection.selected_file_staged;
            self.request_select_working_tree_file(ctx, &path, staged);
        }
        if let (Some(oid), Some(path)) = (
            self.selection.selected_commit_oid.clone(),
            self.selection.selected_commit_file_path.clone(),
        ) {
            self.request_select_commit_file(ctx, &oid, &path);
        }
    }

    pub(crate) fn request_load_into_index_editor(&mut self, ctx: &egui::Context, path: &str) {
        let Some(repo_path) = self.config.active_repo_path.clone() else {
            return;
        };
        self.selection.index_editor_path = Some(path.to_string());
        self.jobs
            .dispatch_load_index_editor(ctx, repo_path, path.to_string());
    }

    pub(crate) fn request_select_commit(&mut self, ctx: &egui::Context, oid: &str) {
        if oid.is_empty() || oid == "HEAD" || oid.chars().all(|c| c == '0') {
            self.modals.status_toast = self.config.i18n().dg_uncommitted_head_err.to_string();
            self.modals.toast_is_error = false;
            return;
        }
        self.selection.selected_commit_oid = Some(oid.to_string());
        self.selection.selected_commit_body.clear();
        self.selection.selected_commit_files.clear();
        self.selection.selected_commit_file_path = None;
        self.selection.selected_commit_file_diff = None;
        self.selection.selected_commit_file_meta = None;
        self.selection.commit_details_loading = true;
        self.caches.bump_commit_diff();

        let Some(repo_path) = self.config.active_repo_path.clone() else {
            self.selection.commit_details_loading = false;
            return;
        };
        let ignore_ws = if self.selection.diff_ignore_ws {
            IgnoreWhitespace::All
        } else {
            IgnoreWhitespace::None
        };
        self.jobs
            .dispatch_load_commit_details(ctx, repo_path, oid.to_string(), ignore_ws);
    }

    pub(crate) fn reveal_commit_in_log(&mut self, ctx: &egui::Context, oid: &str) {
        if oid.is_empty() || oid == "HEAD" || oid.chars().all(|c| c == '0') {
            self.modals.status_toast = self.config.i18n().dg_uncommitted_head_err.to_string();
            self.modals.toast_is_error = false;
            return;
        }
        if !self.selection.log_search_query.trim().is_empty() {
            let snap_gen = self.caches.snapshot_generation;
            self.caches.log_filter.ensure_updated(
                &self.snapshot.commits,
                &self.selection.log_search_query,
                snap_gen,
            );
            let visible = self
                .caches
                .log_filter
                .commit_oid_to_index
                .get(oid)
                .is_some_and(|raw_idx| {
                    self.caches
                        .log_filter
                        .filtered_commit_indices
                        .contains(raw_idx)
                });
            if !visible {
                self.selection.log_search_query.clear();
            }
        }
        self.selection.log_scroll_to_selected = true;
        self.selection.selected_commit_from_deepgit = true;
        if !self.snapshot.commits.iter().any(|c| c.oid == oid) {
            self.selection.log_max_commits = (self.snapshot.commits.len() + 500).max(2000);
            if let Some(repo_path) = self.config.active_repo_path.clone()
                && repo_path.is_dir()
            {
                let rules = self.compiled_ref_rules();
                self.jobs.dispatch_load_snapshot(
                    ctx,
                    repo_path,
                    rules,
                    self.selection.log_max_commits,
                );
            }
        }
        self.config.active_perspective = cg_core::WindowPerspective::LogGraph;
        self.mark_config_dirty(ctx);
    }

    pub(crate) fn request_select_commit_file(&mut self, ctx: &egui::Context, oid: &str, path: &str) {
        self.selection.selected_commit_file_path = Some(path.to_string());
        let Some(repo_path) = self.config.active_repo_path.clone() else {
            return;
        };
        let ignore_ws = if self.selection.diff_ignore_ws {
            IgnoreWhitespace::All
        } else {
            IgnoreWhitespace::None
        };
        self.jobs.dispatch_load_commit_file_diff(
            ctx,
            repo_path,
            oid.to_string(),
            path.to_string(),
            ignore_ws,
        );
    }

    pub(crate) fn request_refresh_deepgit(&mut self, ctx: &egui::Context) {
        let Some(repo_path) = self.config.active_repo_path.clone() else {
            return;
        };
        if self.selection.deepgit_file_path.trim().is_empty()
            || !self
                .snapshot
                .files
                .iter()
                .any(|f| f.path == self.selection.deepgit_file_path)
        {
            if let Some(fallback) = self
                .selection
                .selected_file_path
                .clone()
                .or_else(|| self.snapshot.files.first().map(|f| f.path.clone()))
            {
                self.selection.deepgit_file_path = fallback;
            } else {
                self.selection.blame_entries.clear();
                self.selection.origin_steps.clear();
                self.caches.bump_deepgit();
                return;
            }
        }
        self.jobs.dispatch_deepgit(
            ctx,
            repo_path,
            self.selection.deepgit_file_path.clone(),
            self.selection.deepgit_start_line,
            self.selection.deepgit_end_line,
        );
    }

    pub(crate) fn resolve_remote_hosting_account_for(
        &self,
        preferred_remote: Option<&str>,
    ) -> Option<cg_core::HostingAccount> {
        let remote = preferred_remote
            .and_then(|name| self.snapshot.remotes.iter().find(|r| r.name == name))
            .or_else(|| self.snapshot.remotes.iter().find(|r| r.name == "origin"))
            .or_else(|| self.snapshot.remotes.first())?;
        let (_, acct) = HostingIntegration::find_matching_account(
            &remote.fetch_url,
            &self.config.hosting_accounts,
        )?;
        if acct.use_for_git_https && !acct.token.trim().is_empty() {
            Some(acct.clone())
        } else {
            None
        }
    }

    pub(crate) fn resolve_remote_clone_auth(&self) -> Option<CloneAuth> {
        self.resolve_remote_hosting_account_for(None)
            .map(|acct| CloneAuth::StoredToken {
                kind: acct.effective_kind(),
                username: acct.username,
                token: acct.token,
            })
    }

    pub(crate) fn trigger_pull(&mut self, ctx: &egui::Context) {
        let rebase = self.config.pull_rebase_by_default;
        self.trigger_pull_with_options(ctx, rebase);
    }

    pub(crate) fn trigger_pull_with_options(&mut self, ctx: &egui::Context, rebase: bool) {
        if self.jobs.is_remote_busy() {
            return;
        }
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        let tr = self.config.i18n();
        let autostash = self.config.auto_stash_on_pull;
        let acct = self.resolve_remote_hosting_account_for(None);
        let (toast, label) = if rebase {
            (format!("{} (--rebase)...", tr.hdr_pull_rebase), tr.hdr_pull_rebase)
        } else {
            (format!("{}...", tr.tb_pull), tr.tb_pull)
        };
        self.modals.status_toast = toast;
        self.modals.toast_is_error = false;
        self.jobs.dispatch_remote_op(
            ctx,
            RemoteGitOp::Pull {
                repo,
                rebase,
                autostash,
                acct,
            },
            label,
        );
    }

    pub(crate) fn trigger_push(&mut self, ctx: &egui::Context) {
        self.trigger_push_with_options(ctx, false, false);
    }

    pub(crate) fn trigger_push_with_options(
        &mut self,
        ctx: &egui::Context,
        force_with_lease: bool,
        push_tags: bool,
    ) {
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        self.dispatch_push_for_repo(ctx, repo, force_with_lease, push_tags);
    }

    pub(crate) fn confirm_force_push_with_lease(&mut self) {
        if self.jobs.is_remote_busy() {
            return;
        }
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        let branch_name = if self.snapshot.head_branch.is_empty() {
            "HEAD".to_string()
        } else {
            self.snapshot.head_branch.clone()
        };
        self.request_confirmation(PendingConfirmAction::ForcePushWithLease {
            repo,
            branch_name,
        });
    }

    fn dispatch_push_for_repo(
        &mut self,
        ctx: &egui::Context,
        repo: std::path::PathBuf,
        force_with_lease: bool,
        push_tags: bool,
    ) {
        if self.jobs.is_remote_busy() {
            return;
        }
        let tr = self.config.i18n();
        let acct = self.resolve_remote_hosting_account_for(None);
        let (toast, label) = if force_with_lease {
            (
                format!("{} (--force-with-lease)...", tr.hdr_push_force_lease),
                tr.hdr_push_force_lease,
            )
        } else if push_tags {
            (
                format!("{} (--follow-tags)...", tr.hdr_push_tags),
                tr.hdr_push_tags,
            )
        } else {
            (format!("{}...", tr.tb_push), tr.tb_push)
        };
        self.modals.status_toast = toast;
        self.modals.toast_is_error = false;
        self.jobs.dispatch_remote_op(
            ctx,
            RemoteGitOp::Push {
                repo,
                force_with_lease,
                push_tags,
                acct,
            },
            label,
        );
    }

    pub(crate) fn trigger_sync(&mut self, ctx: &egui::Context) {
        if self.jobs.is_remote_busy() {
            return;
        }
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        let tr = self.config.i18n();
        let rebase = self.config.pull_rebase_by_default;
        let autostash = self.config.auto_stash_on_pull;
        let acct = self.resolve_remote_hosting_account_for(None);
        self.modals.status_toast = format!("{}...", tr.tb_sync);
        self.modals.toast_is_error = false;
        self.jobs.dispatch_remote_op(
            ctx,
            RemoteGitOp::Sync {
                repo,
                rebase,
                autostash,
                acct,
            },
            tr.tb_sync,
        );
    }

    pub(crate) fn trigger_fetch_all(&mut self, ctx: &egui::Context) {
        if self.jobs.is_remote_busy() {
            return;
        }
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        let tr = self.config.i18n();
        let acct = self.resolve_remote_hosting_account_for(None);
        self.modals.status_toast = format!("{}...", tr.hdr_fetch_all);
        self.modals.toast_is_error = false;
        self.jobs
            .dispatch_remote_op(ctx, RemoteGitOp::FetchAll { repo, acct }, tr.hdr_fetch_all);
    }

    pub(crate) fn trigger_gc(&mut self, ctx: &egui::Context) {
        if self.jobs.is_remote_busy() {
            return;
        }
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        let tr = self.config.i18n();
        self.modals.status_toast = format!("{}...", tr.hdr_git_gc);
        self.modals.toast_is_error = false;
        self.jobs
            .dispatch_remote_op(ctx, RemoteGitOp::Gc { repo }, tr.hdr_git_gc);
    }

    pub(crate) fn clear_all_tile_list_focus(&mut self) {
        self.layout_state.branch_tree_focused = false;
        self.selection.files_focus_staged = None;
        self.selection.commit_graph_focused = false;
        self.selection.journal_focused = false;
        self.selection.commit_files_focused = false;
        self.selection.deepgit_blame_focused = false;
    }

    fn surrender_non_text_egui_focus(ctx: &egui::Context) {
        if !ctx.wants_keyboard_input() {
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
    }

    pub(crate) fn pointer_pressed_in_rect(ctx: &egui::Context, rect: egui::Rect) -> bool {
        if ctx.memory(|m| m.any_popup_open()) {
            return false;
        }
        ctx.input(|i| {
            let pressed = i.pointer.button_pressed(egui::PointerButton::Primary)
                || i.pointer.button_pressed(egui::PointerButton::Secondary);
            pressed && i.pointer.interact_pos().is_some_and(|p| rect.contains(p))
        })
    }

    pub(crate) fn focus_branch_tree(&mut self, ctx: &egui::Context, row_idx: Option<usize>) {
        self.clear_all_tile_list_focus();
        self.layout_state.branch_tree_focused = true;
        if let Some(idx) = row_idx {
            self.layout_state.branch_tree_cursor = Some(idx);
        }
        Self::surrender_non_text_egui_focus(ctx);
    }

    pub(crate) fn focus_files_table(&mut self, ctx: &egui::Context, is_staged: bool) {
        self.clear_all_tile_list_focus();
        self.selection.files_focus_staged = Some(is_staged);
        Self::surrender_non_text_egui_focus(ctx);
    }

    pub(crate) fn focus_commit_graph(&mut self, ctx: &egui::Context) {
        self.clear_all_tile_list_focus();
        self.selection.commit_graph_focused = true;
        Self::surrender_non_text_egui_focus(ctx);
    }

    pub(crate) fn focus_journal(&mut self, ctx: &egui::Context) {
        self.clear_all_tile_list_focus();
        self.selection.journal_focused = true;
        Self::surrender_non_text_egui_focus(ctx);
    }

    pub(crate) fn focus_commit_changed_files(&mut self, ctx: &egui::Context) {
        self.clear_all_tile_list_focus();
        self.selection.commit_files_focused = true;
        Self::surrender_non_text_egui_focus(ctx);
    }

    pub(crate) fn focus_deepgit_blame(&mut self, ctx: &egui::Context) {
        self.clear_all_tile_list_focus();
        self.selection.deepgit_blame_focused = true;
        Self::surrender_non_text_egui_focus(ctx);
    }

    pub(crate) fn active_keyboard_owner(&self) -> ActiveKeyboardOwner {
        match self.config.active_perspective {
            WindowPerspective::WorkingTree | WindowPerspective::Standard => {
                if self.layout_state.branch_tree_focused {
                    ActiveKeyboardOwner::BranchesTree
                } else if let Some(st) = self.selection.files_focus_staged {
                    ActiveKeyboardOwner::Files(st)
                } else if self.selection.journal_focused {
                    ActiveKeyboardOwner::Journal
                } else if self.selection.commit_graph_focused {
                    ActiveKeyboardOwner::CommitGraph
                } else {
                    ActiveKeyboardOwner::None
                }
            }
            WindowPerspective::LogGraph => {
                if self.layout_state.branch_tree_focused {
                    ActiveKeyboardOwner::BranchesTree
                } else if self.selection.commit_files_focused {
                    ActiveKeyboardOwner::CommitChangedFiles
                } else if self.selection.commit_graph_focused {
                    ActiveKeyboardOwner::CommitGraph
                } else {
                    ActiveKeyboardOwner::None
                }
            }
            WindowPerspective::DeepGit => {
                if self.layout_state.branch_tree_focused {
                    ActiveKeyboardOwner::BranchesTree
                } else if self.selection.deepgit_blame_focused {
                    ActiveKeyboardOwner::DeepGitBlame
                } else {
                    ActiveKeyboardOwner::None
                }
            }
            _ => {
                if self.layout_state.branch_tree_focused {
                    ActiveKeyboardOwner::BranchesTree
                } else {
                    ActiveKeyboardOwner::None
                }
            }
        }
    }
}
