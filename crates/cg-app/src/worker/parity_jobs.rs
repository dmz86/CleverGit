use std::path::PathBuf;
use std::sync::mpsc::Sender;

use cg_core::{AiSettings, CiConnectorConfig, FeatureFinishMode, FeatureFlowConfig, JiraConfig};
use cg_diff::FileDiffDocument;
use cg_git::{
    AgentSession, CloneAuth, CommitNode, FileStatusEntry, GitCommandRecord, GitEngine,
    GraphCommitDropAction, LfsRepoStatus,
};
use cg_providers::{ExternalCiBuildStatus, JiraIssue};
use eframe::egui;

use crate::app::CleverGitApp;
use super::parity_jobs_exec::{
    execute_parity_agents_ai_job, execute_parity_integrations_job, execute_parity_patch_job,
};

/// Non-blocking background operations for CleverGit 2.1 SmartGit Parity & Beyond.
#[derive(Debug, Clone)]
pub(crate) enum ParityJobOp {
    SmartPull {
        repo: PathBuf,
        rebase: bool,
        autostash: bool,
        auth: Option<CloneAuth>,
    },
    FeatureFlowStart {
        repo: PathBuf,
        cfg: FeatureFlowConfig,
        trunk: String,
        name: String,
    },
    FeatureFlowIntegrate {
        repo: PathBuf,
        trunk: String,
        auth: Option<CloneAuth>,
    },
    FeatureFlowFinish {
        repo: PathBuf,
        cfg: FeatureFlowConfig,
        trunk: String,
        feature_branch: String,
        mode: FeatureFinishMode,
        auth: Option<CloneAuth>,
    },
    ModifyNonHeadCommitStart {
        repo: PathBuf,
        oid: String,
    },
    SplitCommitStart {
        repo: PathBuf,
        oid: String,
    },
    RewordNonHeadCommit {
        repo: PathBuf,
        oid: String,
        message: String,
    },
    GraphCommitDrop {
        repo: PathBuf,
        source_oid: String,
        target_oid: String,
        action: GraphCommitDropAction,
    },
    CountCommits {
        repo: PathBuf,
        rev_args: Vec<String>,
    },
    LoadQueryLog {
        repo: PathBuf,
        opts: cg_git::CommitQueryOptions,
        append: bool,
        for_filtered: bool,
        generation: u64,
    },
    LoadJournalAux {
        repo: PathBuf,
        aux_branch: Option<String>,
        limit: usize,
    },
    LfsRefreshRemote {
        repo: PathBuf,
    },
    LfsCommand {
        repo: PathBuf,
        kind: LfsActionKind,
        auth: Option<CloneAuth>,
    },
    PushToGerrit {
        repo: PathBuf,
        remote: String,
        target_branch: String,
        topic: Option<String>,
        reviewers: Vec<String>,
        wip: bool,
        auth: Option<CloneAuth>,
    },
    FetchJiraIssues {
        cfg: JiraConfig,
    },
    ResolveJiraIssues {
        cfg: JiraConfig,
        keys: Vec<String>,
        comment: String,
    },
    RefreshExternalCi {
        connectors: Vec<CiConnectorConfig>,
    },
    AgentListSessions {
        repo: PathBuf,
        branch_prefix: String,
    },
    AgentCreateSession {
        repo: PathBuf,
        branch_prefix: String,
        task_name: String,
        base_ref: String,
    },
    AgentRunPrompt {
        repo: PathBuf,
        branch_prefix: String,
        worktree_path: PathBuf,
        program: String,
        prompt: String,
    },
    AgentCleanupSession {
        repo: PathBuf,
        branch_prefix: String,
        worktree_path: PathBuf,
        branch: String,
        delete_branch: bool,
    },
    AiStashSummary {
        settings: AiSettings,
        files: Vec<FileStatusEntry>,
        active_diff: Option<FileDiffDocument>,
    },
    AiCustomPrompt {
        settings: AiSettings,
        title: String,
        rendered_prompt: String,
    },
    ExportCommitPatch {
        repo: PathBuf,
        oid: String,
    },
    ExportDiffPatch {
        repo: PathBuf,
        staged: bool,
        paths: Vec<String>,
    },
    ApplyPatch {
        repo: PathBuf,
        patch: String,
        as_mbox: bool,
        three_way: bool,
        check_only: bool,
    },
}

#[derive(Debug, Clone)]
pub(crate) enum LfsActionKind {
    InstallSystemPackage,
    Install,
    Track(String),
    Untrack(String),
    Lock(String),
    Unlock(String, bool),
    Pull,
    Fetch,
}

pub(crate) enum ParityJobOutput {
    GitMutationDone {
        repo: Option<PathBuf>,
        toast: String,
        is_error: bool,
        refresh_repo: bool,
        split_started_oid: Option<String>,
        modify_started_oid: Option<String>,
        command_records: Vec<GitCommandRecord>,
    },
    CommitCountLoaded {
        repo: PathBuf,
        total: usize,
    },
    QueryLogLoaded {
        repo: PathBuf,
        opts_limit: Option<usize>,
        append: bool,
        for_filtered: bool,
        generation: u64,
        result: Result<Vec<CommitNode>, String>,
    },
    JournalAuxLoaded {
        repo: PathBuf,
        commits: Result<Vec<CommitNode>, String>,
    },
    LfsStatusLoaded {
        repo: PathBuf,
        status: LfsRepoStatus,
        toast: Option<(String, bool)>,
        command_records: Vec<GitCommandRecord>,
        refresh_repo: bool,
    },
    JiraIssuesLoaded {
        result: Result<Vec<JiraIssue>, String>,
    },
    ExternalCiLoaded {
        builds: Vec<ExternalCiBuildStatus>,
        errors: Vec<String>,
    },
    AgentSessionsLoaded {
        repo: PathBuf,
        sessions: Result<Vec<AgentSession>, String>,
        output_append: Option<String>,
        toast: Option<(String, bool)>,
        refresh_repo: bool,
    },
    AiStashSummaryLoaded {
        result: Result<String, String>,
    },
    AiCustomPromptLoaded {
        title: String,
        result: Result<String, String>,
    },
    PatchExported {
        repo: PathBuf,
        result: Result<String, String>,
    },
    PatchApplied {
        repo: PathBuf,
        check_only: bool,
        result: Result<(), String>,
        command_records: Vec<GitCommandRecord>,
    },
}

pub(crate) fn spawn_parity_job(
    ctx: &egui::Context,
    tx: Sender<ParityJobOutput>,
    op: ParityJobOp,
) {
    let ctx_clone = ctx.clone();
    std::thread::spawn(move || {
        let out = execute_parity_job(op);
        let _ = tx.send(out);
        ctx_clone.request_repaint();
    });
}

pub(super) fn git_mutation_result(
    repo: Option<PathBuf>,
    ok: Result<String, anyhow::Error>,
    err_prefix: &str,
    refresh_on_err: bool,
    split_oid: Option<String>,
    modify_oid: Option<String>,
    command_records: Vec<GitCommandRecord>,
) -> ParityJobOutput {
    match ok {
        Ok(toast) => ParityJobOutput::GitMutationDone {
            repo,
            toast,
            is_error: false,
            refresh_repo: true,
            split_started_oid: split_oid,
            modify_started_oid: modify_oid,
            command_records,
        },
        Err(e) => ParityJobOutput::GitMutationDone {
            repo,
            toast: format!("{err_prefix}: {e}"),
            is_error: true,
            refresh_repo: refresh_on_err,
            split_started_oid: None,
            modify_started_oid: None,
            command_records,
        },
    }
}

fn execute_parity_job(op: ParityJobOp) -> ParityJobOutput {
    let mut engine = GitEngine::new();
    match op {
        ParityJobOp::SmartPull { .. }
        | ParityJobOp::FeatureFlowStart { .. }
        | ParityJobOp::FeatureFlowIntegrate { .. }
        | ParityJobOp::FeatureFlowFinish { .. }
        | ParityJobOp::ModifyNonHeadCommitStart { .. }
        | ParityJobOp::SplitCommitStart { .. }
        | ParityJobOp::RewordNonHeadCommit { .. }
        | ParityJobOp::GraphCommitDrop { .. }
        | ParityJobOp::CountCommits { .. }
        | ParityJobOp::LoadQueryLog { .. }
        | ParityJobOp::LoadJournalAux { .. } => execute_parity_git_job(&mut engine, op),
        ParityJobOp::LfsRefreshRemote { .. }
        | ParityJobOp::LfsCommand { .. }
        | ParityJobOp::PushToGerrit { .. }
        | ParityJobOp::FetchJiraIssues { .. }
        | ParityJobOp::ResolveJiraIssues { .. }
        | ParityJobOp::RefreshExternalCi { .. } => execute_parity_integrations_job(&mut engine, op),
        ParityJobOp::AgentListSessions { .. }
        | ParityJobOp::AgentCreateSession { .. }
        | ParityJobOp::AgentRunPrompt { .. }
        | ParityJobOp::AgentCleanupSession { .. }
        | ParityJobOp::AiStashSummary { .. }
        | ParityJobOp::AiCustomPrompt { .. } => execute_parity_agents_ai_job(&mut engine, op),
        ParityJobOp::ExportCommitPatch { .. }
        | ParityJobOp::ExportDiffPatch { .. }
        | ParityJobOp::ApplyPatch { .. } => execute_parity_patch_job(&mut engine, op),
    }
}

fn execute_parity_git_job(engine: &mut GitEngine, op: ParityJobOp) -> ParityJobOutput {
    match op {
        ParityJobOp::SmartPull {
            repo,
            rebase,
            autostash,
            auth,
        } => {
            let res = engine
                .smart_pull_with_auth(&repo, rebase, autostash, auth.as_ref())
                .map(|r| r.format_summary());
            let records = std::mem::take(&mut engine.command_log);
            git_mutation_result(Some(repo), res, "Smart Pull failed", true, None, None, records)
        }
        ParityJobOp::FeatureFlowStart {
            repo,
            cfg,
            trunk,
            name,
        } => {
            let res = engine
                .feature_flow_start(&repo, &cfg, &trunk, &name)
                .map(|br| format!("Started feature branch '{br}' from '{trunk}'"));
            let records = std::mem::take(&mut engine.command_log);
            git_mutation_result(Some(repo), res, "Feature Flow Start failed", false, None, None, records)
        }
        ParityJobOp::FeatureFlowIntegrate { repo, trunk, auth } => {
            let res = engine
                .feature_flow_integrate(&repo, &trunk, auth.as_ref())
                .map(|_| format!("Integrated latest '{trunk}' into current feature branch"));
            let records = std::mem::take(&mut engine.command_log);
            git_mutation_result(
                Some(repo),
                res,
                "Feature Flow Integrate paused/failed",
                true,
                None,
                None,
                records,
            )
        }
        ParityJobOp::FeatureFlowFinish {
            repo,
            cfg,
            trunk,
            feature_branch,
            mode,
            auth,
        } => {
            let res = engine.feature_flow_finish(
                &repo,
                &cfg,
                &trunk,
                &feature_branch,
                mode,
                auth.as_ref(),
            );
            let records = std::mem::take(&mut engine.command_log);
            git_mutation_result(Some(repo), res, "Feature Flow Finish failed", true, None, None, records)
        }
        ParityJobOp::ModifyNonHeadCommitStart { repo, oid } => {
            let short = oid[..oid.len().min(7)].to_string();
            let res = engine.modify_non_head_commit_start(&repo, &oid).map(|_| {
                format!("Stopped at commit {short} for modification. Edit/amend files, then Continue Rebase.")
            });
            let records = std::mem::take(&mut engine.command_log);
            git_mutation_result(Some(repo), res, "Modify commit failed", true, None, Some(oid), records)
        }
        ParityJobOp::SplitCommitStart { repo, oid } => {
            let res = engine.split_commit_start(&repo, &oid);
            let records = std::mem::take(&mut engine.command_log);
            git_mutation_result(Some(repo), res, "Split commit failed", true, Some(oid), None, records)
        }
        ParityJobOp::RewordNonHeadCommit { repo, oid, message } => {
            let short = oid[..oid.len().min(7)].to_string();
            let res = engine
                .reword_non_head_commit(&repo, &oid, &message)
                .map(|_| format!("Reworded commit {short}"));
            let records = std::mem::take(&mut engine.command_log);
            git_mutation_result(Some(repo), res, "Reword commit failed", true, None, None, records)
        }
        ParityJobOp::GraphCommitDrop {
            repo,
            source_oid,
            target_oid,
            action,
        } => {
            let res = engine
                .apply_graph_commit_drop(&repo, &source_oid, &target_oid, action)
                .map(|_| format!("Commit history updated ({action:?})"));
            let records = std::mem::take(&mut engine.command_log);
            git_mutation_result(Some(repo), res, "Commit drag-and-drop failed", true, None, None, records)
        }
        ParityJobOp::CountCommits { repo, rev_args } => {
            let total = engine.count_commits(&repo, &rev_args).unwrap_or(0);
            ParityJobOutput::CommitCountLoaded { repo, total }
        }
        ParityJobOp::LoadQueryLog {
            repo,
            opts,
            append,
            for_filtered,
            generation,
        } => {
            let opts_limit = opts.limit;
            let result = engine
                .load_commits_with_query(&repo, &opts)
                .map_err(|e| e.to_string());
            ParityJobOutput::QueryLogLoaded {
                repo,
                opts_limit,
                append,
                for_filtered,
                generation,
                result,
            }
        }
        ParityJobOp::LoadJournalAux {
            repo,
            aux_branch,
            limit,
        } => {
            let res = engine
                .load_journal_commits_with_aux(&repo, aux_branch.as_deref(), limit)
                .map_err(|e| e.to_string());
            ParityJobOutput::JournalAuxLoaded { repo, commits: res }
        }
        _ => unreachable!(),
    }
}

impl CleverGitApp {
    pub(crate) fn dispatch_parity_job(
        &mut self,
        ctx: &egui::Context,
        label: impl Into<String>,
        op: ParityJobOp,
    ) {
        self.parity.busy_label = Some(label.into());
        spawn_parity_job(ctx, self.parity.job_tx.clone(), op);
    }

    pub(crate) fn is_active_parity_repo(&self, repo: &std::path::Path) -> bool {
        self.config
            .active_repo_path
            .as_ref()
            .is_some_and(|a| crate::state::caches_repo_rows::paths_refer_to_same_repo(a, repo))
    }

    pub(crate) fn poll_parity_jobs(&mut self, ctx: &egui::Context) {
        let mut results = Vec::new();
        while let Ok(item) = self.parity.job_rx.try_recv() {
            results.push(item);
        }
        for out in results {
            if !matches!(
                out,
                ParityJobOutput::CommitCountLoaded { .. }
                    | ParityJobOutput::JournalAuxLoaded { .. }
            ) {
                self.parity.busy_label = None;
            }
            match out {
                ParityJobOutput::GitMutationDone {
                    repo,
                    toast,
                    is_error,
                    refresh_repo,
                    split_started_oid,
                    modify_started_oid,
                    command_records,
                } => {
                    self.append_command_records(command_records);
                    if !is_error
                        && let Some(ref r) = repo
                    {
                        self.undo_stack.clear_repo(r);
                    }
                    let same_repo = repo
                        .as_ref()
                        .is_none_or(|r| self.is_active_parity_repo(r));
                    if same_repo {
                        if split_started_oid.is_some() {
                            self.parity.active_split_commit_oid = split_started_oid;
                            self.parity.active_modify_commit_oid = None;
                        }
                        if modify_started_oid.is_some() {
                            self.parity.active_modify_commit_oid = modify_started_oid;
                            self.parity.active_split_commit_oid = None;
                        }
                    }
                    if is_error {
                        self.modals.status_toast = toast;
                        self.modals.toast_is_error = true;
                    } else {
                        self.report_engine_ok(toast);
                    }
                    if refresh_repo && same_repo {
                        self.request_refresh_repository(ctx);
                    }
                }
                ParityJobOutput::CommitCountLoaded { .. }
                | ParityJobOutput::QueryLogLoaded { .. } => {
                    self.handle_parity_history_output(out);
                }
                ParityJobOutput::JournalAuxLoaded { repo, commits } => {
                    if self.is_active_parity_repo(&repo) {
                        match commits {
                            Ok(list) => self.parity.journal_aux_commits = Some(list),
                            Err(e) => self.report_engine_error("Journal Compare", e),
                        }
                    }
                }
                ParityJobOutput::LfsStatusLoaded {
                    repo,
                    status,
                    toast,
                    command_records,
                    refresh_repo,
                } => {
                    self.append_command_records(command_records);
                    let same_repo = self.is_active_parity_repo(&repo);
                    if same_repo {
                        self.parity.lfs_remote_status = Some(status);
                    }
                    if let Some((msg, is_err)) = toast {
                        self.modals.status_toast = msg;
                        self.modals.toast_is_error = is_err;
                    }
                    if refresh_repo && same_repo {
                        self.request_refresh_repository(ctx);
                    }
                }
                ParityJobOutput::PatchExported { .. }
                | ParityJobOutput::PatchApplied { .. } => {
                    self.handle_parity_patch_output(ctx, out);
                }
                other => {
                    self.handle_parity_integrations_ai_output(ctx, other);
                }
            }
        }
    }

    pub(crate) fn handle_parity_history_output(&mut self, out: ParityJobOutput) {
        match out {
            ParityJobOutput::CommitCountLoaded { repo, total } => {
                if !self.is_active_parity_repo(&repo) {
                    return;
                }
                self.parity.log_query.repo_total_commits = Some(total);
                if self.snapshot.commits.len() >= total {
                    self.parity.log_query.all_commits_loaded = true;
                }
            }
            ParityJobOutput::QueryLogLoaded {
                repo,
                opts_limit,
                append,
                for_filtered,
                generation,
                result,
            } => {
                if !self.is_active_parity_repo(&repo) {
                    return;
                }
                if for_filtered && generation != self.parity.log_query.filtered_generation {
                    return;
                }
                self.parity.log_query.loading_more = false;
                match result {
                    Ok(batch) => {
                        self.parity.log_query.query_error = None;
                        let batch_len = batch.len();
                        let rules = self
                            .caches
                            .ref_group_spec
                            .get_or_compile(&self.config.ref_group_spec)
                            .to_vec();
                        if for_filtered {
                            if append {
                                let list = self
                                    .parity
                                    .log_filtered_commits
                                    .get_or_insert_with(Vec::new);
                                let mut seen: std::collections::HashSet<String> =
                                    list.iter().map(|c| c.oid.clone()).collect();
                                for c in batch {
                                    if seen.insert(c.oid.clone()) {
                                        list.push(c);
                                    }
                                }
                            } else {
                                self.parity.log_filtered_commits = Some(batch);
                            }
                            self.parity.log_query.filtered_has_more =
                                opts_limit.is_some_and(|lim| batch_len >= lim);
                            self.parity.log_query.filtered_layout =
                                self.parity.log_filtered_commits.as_ref().map(|c| {
                                    cg_graph::CommitGraphLayout::build_with_rules(c, &rules)
                                });
                            self.parity.log_query.filtered_generation =
                                self.parity.log_query.filtered_generation.wrapping_add(1);
                        } else {
                            if append {
                                let mut seen: std::collections::HashSet<String> = self
                                    .snapshot
                                    .commits
                                    .iter()
                                    .map(|c| c.oid.clone())
                                    .collect();
                                for c in batch {
                                    if seen.insert(c.oid.clone()) {
                                        self.snapshot.commits.push(c);
                                    }
                                }
                            } else {
                                self.snapshot.commits = batch;
                            }
                            self.graph_layout = cg_graph::CommitGraphLayout::build_with_rules(
                                &self.snapshot.commits,
                                &rules,
                            );
                            self.selection.log_max_commits =
                                self.snapshot.commits.len().max(300);
                            self.parity.log_query.all_commits_loaded = opts_limit.is_none()
                                || batch_len == 0
                                || opts_limit.is_some_and(|lim| batch_len < lim)
                                || self
                                    .parity
                                    .log_query
                                    .repo_total_commits
                                    .is_some_and(|tot| self.snapshot.commits.len() >= tot);
                        }
                        self.caches.bump_snapshot();
                    }
                    Err(e) => {
                        self.parity.log_query.query_error = Some(e.clone());
                        let title = self.config.i18n().log_apply_filters;
                        self.report_engine_error(title, e);
                    }
                }
            }
            _ => {}
        }
    }
}
