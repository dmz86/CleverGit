use std::path::Path;
use std::sync::Arc;

use cg_diff::FileDiffDocument;
use cg_git::{CommitFileDelta, RepositorySnapshot};
use cg_graph::CommitGraphLayout;
use eframe::egui;

use crate::app::CleverGitApp;
use crate::state::caches::DiffPairMeta;
use crate::state::selection::SelectionState;
use crate::worker::{JobOutput, MutationPostHint};

type CommitDetailsResult = Result<
    (
        String,
        Vec<CommitFileDelta>,
        Option<(String, FileDiffDocument, DiffPairMeta)>,
    ),
    String,
>;

impl CleverGitApp {
    pub(crate) fn poll_background_tasks(&mut self, ctx: &egui::Context) {
        self.jobs.lang = self.config.language.resolve();
        if self.config_saver.is_dirty() {
            self.sync_layout_to_config();
        }
        for err in self.config_saver.tick(&self.config, ctx) {
            let tr = self.config.i18n();
            self.report_engine_error(tr.err_config_save, err);
        }
        if let Some(dirty_repo) = self.fs_watcher.as_ref().and_then(|w| w.poll_dirty_repo())
            && self
                .config
                .active_repo_path
                .as_ref()
                .is_some_and(|a| {
                    crate::state::caches_repo_rows::paths_refer_to_same_repo(a, &dirty_repo)
                })
        {
            self.request_refresh_repository(ctx);
        }
        self.poll_parity_jobs(ctx);
        self.poll_stack_jobs(ctx);
        self.poll_ssh_key_jobs(ctx);
        self.poll_monorepo_jobs(ctx);
        self.poll_agy_models();
        self.poll_commit_ergonomics();
        self.poll_auto_fetch(ctx);
        self.poll_file_compare_modal(ctx);
        let mut auto_fetch_clone_repos = false;
        let outputs = self.jobs.poll(ctx);
        for acct in self.jobs.take_salvaged_accounts() {
            self.apply_refreshed_hosting_account(Some(acct));
        }
        for out in outputs {
            match out {
                JobOutput::StartupReposDiscovered { .. }
                | JobOutput::ScanReposDiscovered { .. }
                | JobOutput::SnapshotLoaded { .. }
                | JobOutput::MutationCompleted { .. } => {
                    self.handle_repo_and_snapshot_output(ctx, out);
                }
                JobOutput::WorkingDiffLoaded { .. }
                | JobOutput::IndexEditorLoaded { .. }
                | JobOutput::CommitDetailsLoaded { .. }
                | JobOutput::CommitFileDiffLoaded { .. }
                | JobOutput::ConflictDocLoaded { .. }
                | JobOutput::DeepGitLoaded { .. } => {
                    self.handle_diff_and_deepgit_output(out);
                }
                JobOutput::RemoteGitCompleted { .. }
                | JobOutput::AiCommitMessage { .. }
                | JobOutput::AiTestConnection { .. }
                | JobOutput::AiDiffExplained { .. }
                | JobOutput::AiConflictRegionResolved { .. }
                | JobOutput::AiConflictDocumentResolved { .. }
                | JobOutput::AiCommitExplained { .. } => {
                    self.handle_remote_and_ai_output(ctx, out);
                }
                JobOutput::HostingAccountVerified { .. }
                | JobOutput::HostingOAuthCompleted { .. }
                | JobOutput::HostingPullRequestsSynced { .. }
                | JobOutput::HostingPrDetailsLoaded { .. }
                | JobOutput::HostingPrActionCompleted { .. }
                | JobOutput::HostingPrReviewSubmitted { .. }
                | JobOutput::HostingPrCommentReplied { .. }
                | JobOutput::HostingCliTokenDetected { .. }
                | JobOutput::CloneSshKeysDiscovered { .. }
                | JobOutput::CloneProviderReposLoaded { .. }
                | JobOutput::CloneSshTestCompleted { .. }
                | JobOutput::CloneRepositoriesCompleted { .. } => {
                    if self.handle_hosting_and_clone_output(ctx, out) {
                        auto_fetch_clone_repos = true;
                    }
                }
                JobOutput::FileDialogCompleted { .. } | JobOutput::SlotTimedOut { .. } => {
                    self.handle_dialog_and_timeout_output(ctx, out);
                }
                JobOutput::ReflogLoaded { .. }
                | JobOutput::InteractiveRebaseCommitsLoaded { .. } => {
                    self.handle_workflow_query_output(out);
                }
                #[cfg(test)]
                JobOutput::TestCustomMarker { .. } => {}
            }
        }
        if auto_fetch_clone_repos {
            self.spawn_clone_fetch_repos(ctx);
        }
    }

    fn handle_repo_and_snapshot_output(&mut self, ctx: &egui::Context, out: JobOutput) {
        let tr = self.config.i18n();
        match out {
            JobOutput::StartupReposDiscovered { repos, error } => {
                if let Some(err) = error {
                    self.report_engine_error(tr.err_startup_repo, err);
                }
                if !repos.is_empty() {
                    for r in &repos {
                        self.select_or_insert_repo_async(r);
                    }
                    if let Some(active) = self.config.active_repo_path.clone() {
                        self.switch_active_repo(ctx, active);
                    }
                }
            }
            JobOutput::ScanReposDiscovered { parent, repos } => {
                if repos.is_empty() {
                    self.report_engine_ok(format!("{}: {}", tr.scan_no_repos_found, parent.display()));
                } else {
                    for repo_dir in &repos {
                        self.select_or_insert_repo_async(repo_dir);
                    }
                    self.report_engine_ok(format!("{}: {}", tr.scan_repos_found, repos.len()));
                    if let Some(active) = self.config.active_repo_path.clone() {
                        self.switch_active_repo(ctx, active);
                    }
                }
            }
            JobOutput::SnapshotLoaded {
                repo,
                result,
                command_records,
            } => {
                self.append_command_records(command_records);
                match result {
                    Ok((snap, layout)) => {
                        if self.config.active_repo_path.as_ref().is_some_and(|a| {
                            crate::state::caches_repo_rows::paths_refer_to_same_repo(a, &repo)
                        }) {
                            self.apply_loaded_snapshot(ctx, snap, layout);
                        }
                    }
                    Err(err) => self.report_engine_error(tr.err_repo_load, err),
                }
            }
            JobOutput::MutationCompleted {
                repo,
                action_label,
                ok_toast,
                op_result,
                snapshot_result,
                command_records,
                post_hint,
                opened_repo,
                undo_record,
                is_undo_restore,
                clear_undo_stack,
            } => {
                self.append_command_records(command_records);
                self.handle_mutation_undo_outcome(
                    &repo,
                    is_undo_restore,
                    op_result.is_ok(),
                    undo_record.map(|b| *b),
                    clear_undo_stack,
                );
                match op_result {
                    Ok(()) => {
                        self.report_engine_ok(ok_toast);
                        self.apply_mutation_post_hint(post_hint);
                        let has_opened_repo = opened_repo.is_some();
                        if let Some(new_repo) = opened_repo {
                            self.on_opened_repo_completed(&new_repo);
                        }
                        if let Some(snap_res) = snapshot_result {
                            match snap_res {
                                Ok((snap, layout)) => {
                                    let is_active =
                                        self.config.active_repo_path.as_ref().is_some_and(|a| {
                                            crate::state::caches_repo_rows::paths_refer_to_same_repo(
                                                a, &repo,
                                            )
                                        });
                                    if is_active || has_opened_repo {
                                        self.apply_loaded_snapshot(ctx, snap, layout);
                                    }
                                }
                                Err(err) => self.report_engine_error(tr.err_repo_load, err),
                            }
                        }
                    }
                    Err(err) => {
                        let lbl = if is_undo_restore {
                            tr.hdr_undo_git_action
                        } else {
                            action_label.as_str()
                        };
                        self.report_engine_error(lbl, err);
                    }
                }
            }
            _ => {}
        }
    }

    fn apply_mutation_post_hint(&mut self, post_hint: MutationPostHint) {
        match post_hint {
            MutationPostHint::None => {}
            MutationPostHint::ClearCommitMessage => {
                self.selection.commit_message.clear();
                if let Some(ref repo) = self.config.active_repo_path {
                    self.selection.save_commit_draft(repo);
                }
                self.selection.commit_amend = false;
                self.selection.commit_allow_empty = false;
                self.selection.commit_no_verify = false;
            }
            MutationPostHint::CloseBranchModal => {
                self.modals.new_branch_name.clear();
                self.modals.branch_modal_start_point = "HEAD".to_string();
                self.modals.show_branch_modal = false;
            }
            MutationPostHint::CloseTagModal => {
                self.modals.new_tag_name.clear();
                self.modals.new_tag_message.clear();
                self.modals.tag_modal_target = "HEAD".to_string();
                self.modals.show_tag_modal = false;
            }
            MutationPostHint::CloseRewordModal => {
                self.modals.show_reword_head_modal = false;
            }
            MutationPostHint::CloseStashModal => {
                self.modals.show_stash_modal = false;
            }
            MutationPostHint::CloseGitFlowModal => {
                self.modals.gitflow_feature_name.clear();
                self.modals.show_gitflow_modal = false;
                self.modals.workflows.git_flow.reset();
            }
            MutationPostHint::CloseMergeModal => {
                self.modals.workflows.merge.reset();
            }
            MutationPostHint::CloseRebaseModal => {
                self.modals.workflows.rebase.reset();
            }
            MutationPostHint::CloseInteractiveRebaseModal => {
                self.modals.workflows.interactive_rebase.reset();
            }
        }
    }

    fn on_opened_repo_completed(&mut self, new_repo: &Path) {
        if let Some(prev) = self.config.active_repo_path.clone() {
            self.selection.save_commit_draft(&prev);
        }
        self.select_or_insert_repo_async(new_repo);
        self.layout_state.selected_directory = None;
        self.selection.reset_for_repo_switch();
        self.selection.restore_commit_draft(new_repo);
        self.conflict.reset_for_repo_switch();
        self.hosting_ui.reset_for_repo_switch();
        self.modals.reset_for_repo_switch();
        self.parity.reset_for_repo_switch();
        self.undo_stack.clear();
        self.caches.bump_snapshot();
        self.caches.bump_diff();
        self.caches.bump_commit_diff();
        self.caches.bump_deepgit();
        self.jobs.advance_repo_generation();
        self.auto_fetch.reset_timer();
        self.watch_active_repo(new_repo);
    }

    fn handle_diff_and_deepgit_output(&mut self, out: JobOutput) {
        let tr = self.config.i18n();
        match out {
            JobOutput::WorkingDiffLoaded {
                path,
                staged,
                diff,
                command_records,
            } => {
                self.append_command_records(command_records);
                if self.selection.selected_file_path.as_deref() == Some(path.as_str())
                    && self.selection.selected_file_staged == staged
                {
                    match diff {
                        Ok((doc, sbs, meta)) => {
                            self.selection.current_diff = Some(doc);
                            self.selection.max_sbs_code_width =
                                SelectionState::compute_max_sbs_code_width(&sbs);
                            self.selection.cached_sbs_rows = Arc::new(sbs);
                            self.selection.current_diff_meta = Some(meta);
                            self.caches.bump_diff();
                        }
                        Err(err) => {
                            self.selection.current_diff = None;
                            self.selection.current_diff_meta = None;
                            self.selection.max_sbs_code_width = 0.0;
                            self.selection.cached_sbs_rows = Arc::new(Vec::new());
                            self.caches.bump_diff();
                            self.report_engine_error(tr.err_load_diff, err);
                        }
                    }
                }
            }
            JobOutput::IndexEditorLoaded {
                path,
                staged_buf,
                worktree_buf,
                command_records,
            } => {
                self.append_command_records(command_records);
                if self.selection.index_editor_path.as_deref() == Some(path.as_str()) {
                    self.selection.index_editor_staged_buf = staged_buf;
                    self.selection.index_editor_worktree_buf = worktree_buf;
                }
            }
            JobOutput::CommitDetailsLoaded {
                oid,
                result,
                command_records,
            } => {
                self.append_command_records(command_records);
                self.apply_commit_details_loaded(&oid, result);
            }
            JobOutput::CommitFileDiffLoaded {
                oid,
                path,
                result,
                command_records,
            } => {
                self.append_command_records(command_records);
                if self.selection.selected_commit_oid.as_deref() == Some(oid.as_str())
                    && self.selection.selected_commit_file_path.as_deref() == Some(path.as_str())
                {
                    match result {
                        Ok((doc, meta)) => {
                            self.selection.selected_commit_file_diff = Some(doc);
                            self.selection.selected_commit_file_meta = Some(meta);
                            self.caches.bump_commit_diff();
                        }
                        Err(err) => {
                            self.selection.selected_commit_file_diff = None;
                            self.selection.selected_commit_file_meta = None;
                            self.caches.bump_commit_diff();
                            self.report_engine_error(tr.err_load_commit_diff, err);
                        }
                    }
                }
            }
            JobOutput::ConflictDocLoaded {
                doc,
                command_records,
            } => {
                self.append_command_records(command_records);
                self.conflict.on_doc_loaded(doc);
            }
            JobOutput::DeepGitLoaded {
                path,
                start_line,
                end_line,
                blame_res,
                origin_res,
                command_records,
            } => {
                self.append_command_records(command_records);
                if self.selection.deepgit_file_path == path {
                    match blame_res {
                        Ok(blame) => {
                            self.selection.deepgit_start_line = start_line;
                            self.selection.deepgit_end_line = end_line;
                            self.selection.blame_entries = blame;
                        }
                        Err(err) => {
                            self.selection.blame_entries.clear();
                            self.report_engine_error(tr.err_deepgit_blame, err);
                        }
                    }
                    match origin_res {
                        Ok(steps) => self.selection.origin_steps = steps,
                        Err(err) => {
                            self.selection.origin_steps.clear();
                            self.report_engine_error(tr.err_deepgit_origin, err);
                        }
                    }
                    self.caches.bump_deepgit();
                }
            }
            _ => {}
        }
    }

    fn apply_commit_details_loaded(&mut self, oid: &str, result: CommitDetailsResult) {
        if self.selection.selected_commit_oid.as_deref() != Some(oid) {
            return;
        }
        self.selection.commit_details_loading = false;
        match result {
            Ok((body, files, first_diff)) => {
                self.selection.selected_commit_body = body;
                self.selection.selected_commit_files = files;
                if let Some((fpath, fdoc, fmeta)) = first_diff {
                    self.selection.selected_commit_file_path = Some(fpath);
                    self.selection.selected_commit_file_diff = Some(fdoc);
                    self.selection.selected_commit_file_meta = Some(fmeta);
                } else {
                    self.selection.selected_commit_file_path = None;
                    self.selection.selected_commit_file_diff = None;
                    self.selection.selected_commit_file_meta = None;
                }
                self.caches.bump_commit_diff();
            }
            Err(err) => {
                let tr = self.config.i18n();
                self.selection.selected_commit_body.clear();
                self.selection.selected_commit_files.clear();
                self.selection.selected_commit_file_path = None;
                self.selection.selected_commit_file_diff = None;
                self.selection.selected_commit_file_meta = None;
                self.caches.bump_commit_diff();
                self.report_engine_error(tr.err_inspect_commit, err);
            }
        }
    }

    pub(crate) fn apply_loaded_snapshot(
        &mut self,
        ctx: &egui::Context,
        snap: RepositorySnapshot,
        layout: CommitGraphLayout,
    ) {
        self.graph_layout = layout;
        self.snapshot = snap;
        self.caches.bump_snapshot();
        crate::state::snapshot_cache::save_cached_snapshot_async(self.snapshot.clone());

        self.selection
            .selected_file_paths
            .retain(|p| self.snapshot.files.iter().any(|f| &f.path == p));
        if let Some((_, ref anchor_path)) = self.selection.selected_file_anchor
            && !self.snapshot.files.iter().any(|f| &f.path == anchor_path)
        {
            self.selection.selected_file_anchor = None;
        }

        let sel_exists = self
            .selection
            .selected_file_path
            .as_ref()
            .is_some_and(|p| self.snapshot.files.iter().any(|f| &f.path == p));
        if !sel_exists {
            self.selection.selected_file_path = None;
            self.selection.files_focus_staged = None;
            self.selection.current_diff = None;
            self.selection.current_diff_meta = None;
            self.selection.max_sbs_code_width = 0.0;
            self.selection.cached_sbs_rows = Arc::new(Vec::new());
            self.caches.bump_diff();
        }

        if self.selection.selected_file_path.is_none() {
            if let Some(first_changed) = self
                .snapshot
                .files
                .iter()
                .find(|f| f.is_conflicted)
                .or_else(|| {
                    self.snapshot
                        .files
                        .iter()
                        .find(|f| f.is_unstaged() || f.is_staged())
                })
                .or_else(|| self.snapshot.files.first())
            {
                let path = first_changed.path.clone();
                let staged = first_changed.is_staged() && !first_changed.is_unstaged();
                self.request_select_working_tree_file(ctx, &path, staged);
            }
        } else if let Some(path) = self.selection.selected_file_path.clone() {
            let mut staged = self.selection.selected_file_staged;
            if let Some(entry) = self.snapshot.files.iter().find(|f| f.path == path) {
                if staged && !entry.is_staged() && entry.is_unstaged() {
                    staged = false;
                    if self.selection.files_focus_staged.is_some() {
                        self.selection.files_focus_staged = Some(false);
                    }
                } else if !staged && !entry.is_unstaged() && entry.is_staged() {
                    staged = true;
                    if self.selection.files_focus_staged.is_some() {
                        self.selection.files_focus_staged = Some(true);
                    }
                }
            }
            self.request_select_working_tree_file(ctx, &path, staged);
        }

        let dg_exists = self
            .snapshot
            .files
            .iter()
            .any(|f| f.path == self.selection.deepgit_file_path);
        if !dg_exists
            && let Some(fallback) = self
                .selection
                .selected_file_path
                .clone()
                .or_else(|| self.snapshot.files.first().map(|f| f.path.clone()))
        {
            self.selection.deepgit_file_path = fallback;
            self.selection.blame_entries.clear();
            self.selection.origin_steps.clear();
            self.caches.bump_deepgit();
        }

        let commit_exists = self
            .selection
            .selected_commit_oid
            .as_ref()
            .is_some_and(|oid| self.snapshot.commits.iter().any(|c| &c.oid == oid));
        if !commit_exists && !self.selection.selected_commit_from_deepgit {
            self.selection.selected_commit_oid = None;
            self.selection.selected_commit_body.clear();
            self.selection.selected_commit_files.clear();
            self.selection.selected_commit_file_path = None;
            self.selection.selected_commit_file_diff = None;
            self.selection.selected_commit_file_meta = None;
            self.selection.commit_details_loading = false;
            self.caches.bump_commit_diff();
        } else if commit_exists && self.selection.selected_commit_from_deepgit {
            self.selection.log_scroll_to_selected = true;
        }
        if self.selection.selected_commit_oid.is_none()
            && let Some(head_commit) = self.snapshot.commits.first()
        {
            let oid = head_commit.oid.clone();
            self.request_select_commit(ctx, &oid);
        }

        if !self.conflict.conflict_doc.file_path.is_empty()
            && !self
                .snapshot
                .files
                .iter()
                .any(|f| f.path == self.conflict.conflict_doc.file_path)
        {
            self.conflict.reset_for_repo_switch();
        }
        self.parity.log_query.all_commits_loaded = false;
        if let Some(repo) = self.config.active_repo_path.clone().filter(|p| p.is_dir()) {
            crate::worker::parity_jobs::spawn_parity_job(
                ctx,
                self.parity.job_tx.clone(),
                crate::worker::parity_jobs::ParityJobOp::CountCommits {
                    repo,
                    rev_args: Vec::new(),
                },
            );
        }
        self.hydrate_active_perspective(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn undo_restore_error_toast_has_single_failed_suffix() {
        let ctx = egui::Context::default();
        for lang in [
            cg_core::LanguagePreference::English,
            cg_core::LanguagePreference::Italian,
        ] {
            let cfg = cg_core::WorkspaceConfig {
                language: lang,
                ..Default::default()
            };
            let mut app = CleverGitApp::new_for_test(cfg);
            let tr = app.config.i18n();
            app.handle_repo_and_snapshot_output(
                &ctx,
                JobOutput::MutationCompleted {
                    repo: PathBuf::from("/tmp/repo"),
                    action_label: "Unused".to_string(),
                    ok_toast: String::new(),
                    op_result: Err("dirty".to_string()),
                    snapshot_result: None,
                    command_records: Vec::new(),
                    post_hint: MutationPostHint::None,
                    opened_repo: None,
                    undo_record: None,
                    is_undo_restore: true,
                    clear_undo_stack: false,
                },
            );
            assert!(app.modals.toast_is_error);
            assert!(
                app.modals.status_toast.starts_with(tr.hdr_undo_git_action),
                "unexpected toast: {}",
                app.modals.status_toast
            );
            assert_eq!(
                app.modals
                    .status_toast
                    .matches(tr.status_failed_suffix)
                    .count(),
                1,
                "expected single failed suffix in {:?}",
                app.modals.status_toast
            );
        }
    }

    #[test]
    fn on_opened_repo_completed_resets_parity_filter_and_pagination_state() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let new_repo = tmp.path().to_path_buf();
        let ctx = egui::Context::default();
        let mut app = CleverGitApp::new_for_test(cg_core::WorkspaceConfig::default());

        let dummy_commit = cg_git::CommitNode {
            oid: "1111111111111111111111111111111111111111".to_string(),
            short_oid: "1111111".to_string(),
            parents: Vec::new(),
            author_name: "Dev".to_string(),
            author_email: "dev@example.com".to_string(),
            timestamp: 1_700_000_000,
            date_relative: "now".to_string(),
            subject: "stale commit".to_string(),
            body: String::new(),
            refs: Vec::new(),
            is_head: false,
            is_unpushed: false,
            is_signed: false,
        };
        app.parity.log_filtered_commits = Some(vec![dummy_commit.clone()]);
        app.parity.log_query.filtered_layout =
            Some(cg_graph::CommitGraphLayout::build_with_rules(&[dummy_commit], &[]));
        app.parity.log_query.repo_total_commits = Some(850);
        app.parity.log_query.all_commits_loaded = true;
        app.parity.log_query.query_error = Some("err".to_string());
        app.hosting_ui
            .pr_inline_drafts
            .push(cg_providers::InlineReviewDraft {
                file_path: "src/lib.rs".to_string(),
                line: 10,
                side: "RIGHT".to_string(),
                body: "stale draft".to_string(),
            });

        app.handle_repo_and_snapshot_output(
            &ctx,
            JobOutput::MutationCompleted {
                repo: new_repo.clone(),
                action_label: "Init".to_string(),
                ok_toast: "Initialized".to_string(),
                op_result: Ok(()),
                snapshot_result: None,
                command_records: Vec::new(),
                post_hint: MutationPostHint::None,
                opened_repo: Some(new_repo),
                undo_record: None,
                is_undo_restore: false,
                clear_undo_stack: false,
            },
        );

        assert!(app.parity.log_filtered_commits.is_none());
        assert!(app.parity.log_query.filtered_layout.is_none());
        assert!(app.parity.log_query.repo_total_commits.is_none());
        assert!(!app.parity.log_query.all_commits_loaded);
        assert!(app.parity.log_query.query_error.is_none());
        assert!(app.hosting_ui.pr_inline_drafts.is_empty());
    }
}
