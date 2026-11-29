use std::path::Path;
use std::sync::Arc;

use cg_diff::{ConflictChoice, FileDiffDocument};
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
            && self.config.active_repo_path.as_ref() == Some(&dirty_repo)
        {
            self.request_refresh_repository(ctx);
        }
        self.poll_parity_jobs(ctx);
        self.poll_agy_models();
        self.poll_file_compare_modal();
        let mut auto_fetch_clone_repos = false;
        let outputs = self.jobs.poll(ctx);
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
                        if self.config.active_repo_path.as_ref() == Some(&repo) {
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
            } => {
                self.append_command_records(command_records);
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
                                    if self.config.active_repo_path.as_ref() == Some(&repo)
                                        || has_opened_repo
                                    {
                                        self.apply_loaded_snapshot(ctx, snap, layout);
                                    }
                                }
                                Err(err) => self.report_engine_error(tr.err_repo_load, err),
                            }
                        }
                    }
                    Err(err) => self.report_engine_error(&action_label, err),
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
                self.selection.commit_amend = false;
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
        self.select_or_insert_repo_async(new_repo);
        self.layout_state.selected_directory = None;
        self.selection.reset_for_repo_switch();
        self.conflict.reset_for_repo_switch();
        self.hosting_ui.reset_for_repo_switch();
        self.modals.workflows.reset_for_repo_switch();
        self.caches.bump_snapshot();
        self.caches.bump_diff();
        self.caches.bump_commit_diff();
        self.caches.bump_deepgit();
        self.jobs.advance_repo_generation();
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

    fn handle_remote_and_ai_output(&mut self, ctx: &egui::Context, out: JobOutput) {
        match out {
            JobOutput::RemoteGitCompleted {
                toast,
                is_error,
                command_records,
            } => {
                let was_push = !is_error
                    && command_records
                        .iter()
                        .any(|r| r.command_line.contains("git push"));
                self.append_command_records(command_records);
                self.modals.status_toast = toast;
                self.modals.toast_is_error = is_error;
                if was_push && self.config.jira.is_configured() {
                    let recent_msgs: Vec<String> = self
                        .snapshot
                        .commits
                        .iter()
                        .take(10)
                        .filter(|c| c.is_unpushed || c.is_head)
                        .map(|c| c.subject.clone())
                        .collect();
                    let keys = cg_providers::extract_jira_issue_keys(
                        &recent_msgs,
                        &self.config.jira.project_key,
                    );
                    if !keys.is_empty() {
                        self.parity.jira_resolve_candidates = keys;
                        self.parity.jira_resolve_modal_open = true;
                    }
                }
                self.request_refresh_repository(ctx);
            }
            JobOutput::AiCommitMessage {
                result,
                provider_label,
                model,
            } => {
                if self.jobs.is_ai_commit_stale() {
                    return;
                }
                match result {
                    Ok(message) => {
                        self.selection.ai_compose_error = None;
                        self.selection.commit_message = message;
                        let tr = self.config.i18n();
                        self.report_engine_ok(format!(
                            "{}: {provider_label} ({model})",
                            tr.commit_ai_compose
                        ));
                    }
                    Err(err) => {
                        self.selection.ai_compose_error = Some(err.clone());
                        let tr = self.config.i18n();
                        self.report_engine_error(
                            &format!("{} ({provider_label})", tr.commit_ai_compose),
                            err,
                        );
                    }
                }
            }
            JobOutput::AiTestConnection {
                result,
                provider_label,
                model,
            } => match result {
                Ok(reply) => {
                    let msg = format!("{provider_label} ({model}) OK: {reply}");
                    self.selection.ai_test_feedback = Some((true, msg.clone()));
                    self.report_engine_ok(msg);
                }
                Err(err) => {
                    let msg = format!("{provider_label} ({model}): {err}");
                    self.selection.ai_test_feedback = Some((false, msg.clone()));
                    let tr = self.config.i18n();
                    self.report_engine_error(
                        &format!("{} ({provider_label})", tr.ai_test_conn_btn),
                        err,
                    );
                }
            },
            JobOutput::AiDiffExplained { .. } | JobOutput::AiCommitExplained { .. } => {
                self.handle_ai_detail_output(out)
            }
            JobOutput::AiConflictRegionResolved { .. }
            | JobOutput::AiConflictDocumentResolved { .. } => self.handle_ai_conflict_output(out),
            _ => {}
        }
    }

    fn handle_ai_detail_output(&mut self, out: JobOutput) {
        let tr = self.config.i18n();
        match out {
            JobOutput::AiDiffExplained {
                file_path,
                result,
                provider_label,
                model,
            } => {
                let is_hosting =
                    self.config.active_perspective == cg_core::WindowPerspective::Hosting;
                if !is_hosting
                    && self
                        .selection
                        .selected_file_path
                        .as_deref()
                        .is_some_and(|sel| sel != file_path.as_str())
                {
                    return;
                }
                match result {
                    Ok(explanation) => {
                        if is_hosting {
                            self.hosting_ui.pr_ai_error = None;
                            self.hosting_ui.pr_ai_explanation = Some(explanation);
                        } else {
                            self.selection.ai_diff_error = None;
                            self.selection.ai_diff_explanation =
                                Some((file_path.clone(), explanation));
                        }
                        self.report_engine_ok(format!(
                            "{}: {file_path} ({provider_label} / {model})",
                            tr.dg_ai_explain
                        ));
                    }
                    Err(err) => {
                        if is_hosting {
                            self.hosting_ui.pr_ai_error = Some(err.clone());
                        } else {
                            self.selection.ai_diff_error = Some(err.clone());
                        }
                        self.report_engine_error(
                            &format!("{} ({provider_label})", tr.dg_ai_explain),
                            err,
                        );
                    }
                }
            }
            JobOutput::AiCommitExplained { oid, result } => match result {
                Ok(explanation) => {
                    let short_oid: String = oid.chars().take(8).collect();
                    self.parity.custom_ai_result_title =
                        format!("{} — {short_oid}", tr.dg_ai_explain);
                    self.parity.custom_ai_result_body = explanation;
                    self.parity.custom_ai_result_raw_mode = false;
                    self.parity.custom_ai_result_allow_commit_use = false;
                    self.parity.custom_ai_result_open = true;
                    self.report_engine_ok(format!("{}: {short_oid}", tr.dg_ai_explain));
                }
                Err(err) => self.report_engine_error(tr.dg_ai_explain, err),
            },
            _ => {}
        }
    }

    fn handle_ai_conflict_output(&mut self, out: JobOutput) {
        let tr = self.config.i18n();
        match out {
            JobOutput::AiConflictRegionResolved {
                conflict_id,
                result,
                provider_label,
                model,
            } => {
                if self
                    .jobs
                    .is_ai_conflict_stale(&self.conflict.conflict_doc.file_path)
                {
                    return;
                }
                match result {
                    Ok(resolved_text) => {
                        if self
                            .conflict
                            .conflict_doc
                            .conflict_region(conflict_id)
                            .is_none()
                        {
                            return;
                        }
                        self.conflict.ai_error = None;
                        if self.conflict.conflict_ai_popover_open {
                            self.conflict.ai_pending_suggestion =
                                Some((conflict_id, resolved_text));
                            self.conflict.active_conflict_id = conflict_id;
                        } else {
                            self.conflict.apply_choice_with_history(
                                conflict_id,
                                ConflictChoice::Custom(resolved_text),
                            );
                        }
                        self.report_engine_ok(format!(
                            "{} #{conflict_id} ({provider_label} / {model})",
                            tr.cs_ai_resolve
                        ));
                    }
                    Err(err) => {
                        self.conflict.ai_error = Some(err.clone());
                        self.conflict.conflict_ai_popover_open = true;
                        self.report_engine_error(
                            &format!("{} ({provider_label})", tr.cs_ai_resolve),
                            err,
                        );
                    }
                }
            }
            JobOutput::AiConflictDocumentResolved {
                result,
                provider_label,
                model,
            } => match result {
                Ok((doc, count)) => {
                    if (!self.conflict.conflict_doc.file_path.is_empty()
                        && self.conflict.conflict_doc.file_path != doc.file_path)
                        || self.jobs.is_ai_conflict_stale(&doc.file_path)
                    {
                        return;
                    }
                    self.conflict.ai_error = None;
                    let file_path = doc.file_path.clone();
                    self.conflict.history.record_before_mutation(
                        &self.conflict.conflict_doc,
                        self.conflict.active_conflict_id,
                    );
                    self.conflict.conflict_doc = doc;
                    if let Some(cid) = self.conflict.editing_conflict_id {
                        self.conflict.sync_custom_buf_from_doc(cid);
                    }
                    self.conflict.save_guard_error = None;
                    self.report_engine_ok(format!(
                        "{} ({count}): {file_path} ({provider_label} / {model})",
                        tr.cs_ai_resolve_all
                    ));
                }
                Err(err) => {
                    if self
                        .jobs
                        .is_ai_conflict_stale(&self.conflict.conflict_doc.file_path)
                    {
                        return;
                    }
                    self.conflict.ai_error = Some(err.clone());
                    self.conflict.conflict_ai_popover_open = true;
                    self.report_engine_error(
                        &format!("{} ({provider_label})", tr.cs_ai_resolve_all),
                        err,
                    );
                }
            },
            _ => {}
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
                    if !self.selection.commit_graph_focused {
                        self.selection.files_focus_staged = Some(false);
                    }
                } else if !staged && !entry.is_unstaged() && entry.is_staged() {
                    staged = true;
                    if !self.selection.commit_graph_focused {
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
        self.hydrate_active_perspective(ctx);
    }
}
