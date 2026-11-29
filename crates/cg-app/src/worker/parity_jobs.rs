use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;

use cg_core::{AiSettings, CiConnectorConfig, FeatureFinishMode, FeatureFlowConfig, JiraConfig};
use cg_diff::FileDiffDocument;
use cg_git::{
    AgentSession, CloneAuth, CommitNode, FileStatusEntry, GitCommandRecord, GitEngine,
    GraphCommitDropAction, LfsRepoStatus,
};
use cg_providers::{AiAssistant, ExternalCiBuildStatus, JiraIssue};
use eframe::egui;

use crate::app::CleverGitApp;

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
    LoadFilteredLog {
        repo: PathBuf,
        branches: Vec<String>,
        author: Option<String>,
        file_path: Option<String>,
        limit: usize,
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
}

#[derive(Debug, Clone)]
pub(crate) enum LfsActionKind {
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
        toast: String,
        is_error: bool,
        refresh_repo: bool,
        split_started_oid: Option<String>,
        modify_started_oid: Option<String>,
        command_records: Vec<GitCommandRecord>,
    },
    FilteredLogLoaded {
        commits: Result<Vec<CommitNode>, String>,
    },
    JournalAuxLoaded {
        commits: Result<Vec<CommitNode>, String>,
    },
    LfsStatusLoaded {
        status: LfsRepoStatus,
    },
    JiraIssuesLoaded {
        result: Result<Vec<JiraIssue>, String>,
    },
    ExternalCiLoaded {
        builds: Vec<ExternalCiBuildStatus>,
        errors: Vec<String>,
    },
    AgentSessionsLoaded {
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

fn git_mutation_result(
    ok: Result<String, anyhow::Error>,
    err_prefix: &str,
    refresh_on_err: bool,
    split_oid: Option<String>,
    modify_oid: Option<String>,
    command_records: Vec<GitCommandRecord>,
) -> ParityJobOutput {
    match ok {
        Ok(toast) => ParityJobOutput::GitMutationDone {
            toast,
            is_error: false,
            refresh_repo: true,
            split_started_oid: split_oid,
            modify_started_oid: modify_oid,
            command_records,
        },
        Err(e) => ParityJobOutput::GitMutationDone {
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
        | ParityJobOp::LoadFilteredLog { .. }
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
            git_mutation_result(res, "Smart Pull failed", true, None, None, records)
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
            git_mutation_result(res, "Feature Flow Start failed", false, None, None, records)
        }
        ParityJobOp::FeatureFlowIntegrate { repo, trunk, auth } => {
            let res = engine
                .feature_flow_integrate(&repo, &trunk, auth.as_ref())
                .map(|_| format!("Integrated latest '{trunk}' into current feature branch"));
            let records = std::mem::take(&mut engine.command_log);
            git_mutation_result(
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
            git_mutation_result(res, "Feature Flow Finish failed", true, None, None, records)
        }
        ParityJobOp::ModifyNonHeadCommitStart { repo, oid } => {
            let short = oid[..oid.len().min(7)].to_string();
            let res = engine.modify_non_head_commit_start(&repo, &oid).map(|_| {
                format!("Stopped at commit {short} for modification. Edit/amend files, then Continue Rebase.")
            });
            let records = std::mem::take(&mut engine.command_log);
            git_mutation_result(res, "Modify commit failed", true, None, Some(oid), records)
        }
        ParityJobOp::SplitCommitStart { repo, oid } => {
            let res = engine.split_commit_start(&repo, &oid);
            let records = std::mem::take(&mut engine.command_log);
            git_mutation_result(res, "Split commit failed", true, Some(oid), None, records)
        }
        ParityJobOp::RewordNonHeadCommit { repo, oid, message } => {
            let short = oid[..oid.len().min(7)].to_string();
            let res = engine
                .reword_non_head_commit(&repo, &oid, &message)
                .map(|_| format!("Reworded commit {short}"));
            let records = std::mem::take(&mut engine.command_log);
            git_mutation_result(res, "Reword commit failed", true, None, None, records)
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
            git_mutation_result(res, "Commit drag-and-drop failed", true, None, None, records)
        }
        ParityJobOp::LoadFilteredLog {
            repo,
            branches,
            author,
            file_path,
            limit,
        } => {
            let res = engine
                .load_filtered_commits(
                    &repo,
                    &branches,
                    author.as_deref(),
                    file_path.as_deref(),
                    limit,
                )
                .map_err(|e| e.to_string());
            ParityJobOutput::FilteredLogLoaded { commits: res }
        }
        ParityJobOp::LoadJournalAux {
            repo,
            aux_branch,
            limit,
        } => {
            let res = engine
                .load_journal_commits_with_aux(&repo, aux_branch.as_deref(), limit)
                .map_err(|e| e.to_string());
            ParityJobOutput::JournalAuxLoaded { commits: res }
        }
        _ => unreachable!(),
    }
}

fn execute_parity_integrations_job(engine: &mut GitEngine, op: ParityJobOp) -> ParityJobOutput {
    match op {
        ParityJobOp::LfsRefreshRemote { repo } => {
            let status = engine.load_lfs_status_remote(&repo);
            ParityJobOutput::LfsStatusLoaded { status }
        }
        ParityJobOp::LfsCommand { repo, kind } => {
            let res = match kind {
                LfsActionKind::Install => engine.lfs_install(&repo),
                LfsActionKind::Track(p) => engine.lfs_track(&repo, &p),
                LfsActionKind::Untrack(p) => engine.lfs_untrack(&repo, &p),
                LfsActionKind::Lock(p) => engine.lfs_lock(&repo, &p),
                LfsActionKind::Unlock(p, force) => engine.lfs_unlock(&repo, &p, force),
                LfsActionKind::Pull => engine.lfs_pull(&repo),
                LfsActionKind::Fetch => engine.lfs_fetch(&repo),
            }
            .map(|out| {
                if out.trim().is_empty() {
                    "Git LFS command completed".to_string()
                } else {
                    out.lines().next().unwrap_or("LFS OK").to_string()
                }
            });
            let records = std::mem::take(&mut engine.command_log);
            git_mutation_result(res, "Git LFS failed", false, None, None, records)
        }
        ParityJobOp::PushToGerrit {
            repo,
            remote,
            target_branch,
            topic,
            reviewers,
            wip,
            auth,
        } => {
            let res = engine
                .push_to_gerrit_with_auth(
                    &repo,
                    &remote,
                    &target_branch,
                    topic.as_deref(),
                    &reviewers,
                    wip,
                    auth.as_ref(),
                )
                .map(|out| {
                    format!(
                        "Pushed to Gerrit ({remote} -> refs/for/{target_branch}) {}",
                        out.lines().next().unwrap_or("")
                    )
                });
            let records = std::mem::take(&mut engine.command_log);
            git_mutation_result(res, "Push to Gerrit failed", false, None, None, records)
        }
        ParityJobOp::FetchJiraIssues { cfg } => ParityJobOutput::JiraIssuesLoaded {
            result: cg_providers::fetch_open_jira_issues(&cfg).map_err(|e| e.to_string()),
        },
        ParityJobOp::ResolveJiraIssues { cfg, keys, comment } => {
            let mut ok_keys = Vec::new();
            let mut errs = Vec::new();
            for k in &keys {
                match cg_providers::resolve_jira_issue(&cfg, k, Some(&comment)) {
                    Ok(()) => ok_keys.push(k.clone()),
                    Err(e) => errs.push(format!("{k}: {e}")),
                }
            }
            let (toast, is_error) = if errs.is_empty() {
                (format!("Resolved Jira issue(s): {}", ok_keys.join(", ")), false)
            } else {
                (format!("Jira resolve errors: {}", errs.join("; ")), true)
            };
            ParityJobOutput::GitMutationDone {
                toast,
                is_error,
                refresh_repo: false,
                split_started_oid: None,
                modify_started_oid: None,
                command_records: Vec::new(),
            }
        }
        ParityJobOp::RefreshExternalCi { connectors } => {
            let (builds, errors) = cg_providers::fetch_all_external_ci_statuses(&connectors);
            ParityJobOutput::ExternalCiLoaded { builds, errors }
        }
        _ => unreachable!(),
    }
}

fn execute_parity_agents_ai_job(engine: &mut GitEngine, op: ParityJobOp) -> ParityJobOutput {
    match op {
        ParityJobOp::AgentListSessions {
            repo,
            branch_prefix,
        } => ParityJobOutput::AgentSessionsLoaded {
            sessions: engine
                .list_agent_sessions(&repo, &branch_prefix)
                .map_err(|e| e.to_string()),
            output_append: None,
            toast: None,
            refresh_repo: false,
        },
        ParityJobOp::AgentCreateSession {
            repo,
            branch_prefix,
            task_name,
            base_ref,
        } => match engine.create_agent_worktree(&repo, &branch_prefix, &task_name, &base_ref) {
            Ok(sess) => ParityJobOutput::AgentSessionsLoaded {
                sessions: engine
                    .list_agent_sessions(&repo, &branch_prefix)
                    .map_err(|e| e.to_string()),
                output_append: Some(format!(
                    "Created worktree '{}' on branch '{}'\n",
                    sess.worktree_path.display(),
                    sess.branch
                )),
                toast: Some((format!("Created agent worktree '{}'", sess.branch), false)),
                refresh_repo: true,
            },
            Err(e) => ParityJobOutput::AgentSessionsLoaded {
                sessions: engine
                    .list_agent_sessions(&repo, &branch_prefix)
                    .map_err(|err| err.to_string()),
                output_append: Some(format!("Error: {e}\n")),
                toast: Some((format!("Agent worktree failed: {e}"), true)),
                refresh_repo: false,
            },
        },
        ParityJobOp::AgentRunPrompt {
            repo,
            branch_prefix,
            worktree_path,
            program,
            prompt,
        } => {
            let run_res =
                GitEngine::run_coding_agent_in_worktree(&worktree_path, &program, &prompt);
            let list = engine
                .list_agent_sessions(&repo, &branch_prefix)
                .map_err(|e| e.to_string());
            match run_res {
                Ok(out) => ParityJobOutput::AgentSessionsLoaded {
                    sessions: list,
                    output_append: Some(format!("$ {program}\n{out}\n\n")),
                    toast: Some((format!("Agent '{program}' finished"), false)),
                    refresh_repo: true,
                },
                Err(e) => ParityJobOutput::AgentSessionsLoaded {
                    sessions: list,
                    output_append: Some(format!("Agent error: {e}\n")),
                    toast: Some((format!("Agent failed: {e}"), true)),
                    refresh_repo: true,
                },
            }
        }
        ParityJobOp::AgentCleanupSession {
            repo,
            branch_prefix,
            worktree_path,
            branch,
            delete_branch,
        } => {
            let res = engine.cleanup_agent_worktree(&repo, &worktree_path, &branch, delete_branch);
            let list = engine
                .list_agent_sessions(&repo, &branch_prefix)
                .map_err(|e| e.to_string());
            match res {
                Ok(msg) => ParityJobOutput::AgentSessionsLoaded {
                    sessions: list,
                    output_append: Some(format!("{msg}\n")),
                    toast: Some((msg, false)),
                    refresh_repo: true,
                },
                Err(e) => ParityJobOutput::AgentSessionsLoaded {
                    sessions: list,
                    output_append: Some(format!("Cleanup failed: {e}\n")),
                    toast: Some((format!("Cleanup failed: {e}"), true)),
                    refresh_repo: false,
                },
            }
        }
        ParityJobOp::AiStashSummary {
            settings,
            files,
            active_diff,
        } => {
            let cancel = AtomicBool::new(false);
            let res = AiAssistant::generate_stash_summary_with_cancel(
                &settings,
                &files,
                active_diff.as_ref(),
                &cancel,
            )
            .map_err(|e| e.to_string());
            ParityJobOutput::AiStashSummaryLoaded { result: res }
        }
        ParityJobOp::AiCustomPrompt {
            settings,
            title,
            rendered_prompt,
        } => {
            let cancel = AtomicBool::new(false);
            let res = AiAssistant::run_custom_ai_prompt_with_cancel(
                &settings,
                &rendered_prompt,
                &cancel,
            )
            .map_err(|e| e.to_string());
            ParityJobOutput::AiCustomPromptLoaded { title, result: res }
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

    pub(crate) fn poll_parity_jobs(&mut self, ctx: &egui::Context) {
        let mut results = Vec::new();
        while let Ok(item) = self.parity.job_rx.try_recv() {
            results.push(item);
        }
        for out in results {
            self.parity.busy_label = None;
            match out {
                ParityJobOutput::GitMutationDone {
                    toast,
                    is_error,
                    refresh_repo,
                    split_started_oid,
                    modify_started_oid,
                    command_records,
                } => {
                    self.append_command_records(command_records);
                    if split_started_oid.is_some() {
                        self.parity.active_split_commit_oid = split_started_oid;
                        self.parity.active_modify_commit_oid = None;
                    }
                    if modify_started_oid.is_some() {
                        self.parity.active_modify_commit_oid = modify_started_oid;
                        self.parity.active_split_commit_oid = None;
                    }
                    if is_error {
                        self.modals.status_toast = toast;
                        self.modals.toast_is_error = true;
                    } else {
                        self.report_engine_ok(toast);
                    }
                    if refresh_repo {
                        self.request_refresh_repository(ctx);
                    }
                }
                ParityJobOutput::FilteredLogLoaded { commits } => match commits {
                    Ok(list) => {
                        self.parity.log_filtered_commits = Some(list);
                        self.caches.bump_snapshot();
                    }
                    Err(e) => self.report_engine_error("Log Filter", e),
                },
                ParityJobOutput::JournalAuxLoaded { commits } => match commits {
                    Ok(list) => self.parity.journal_aux_commits = Some(list),
                    Err(e) => self.report_engine_error("Journal Compare", e),
                },
                ParityJobOutput::LfsStatusLoaded { status } => {
                    self.parity.lfs_remote_status = Some(status);
                }
                ParityJobOutput::JiraIssuesLoaded { result } => {
                    self.parity.jira_loading = false;
                    match result {
                        Ok(list) => {
                            self.parity.jira_issues = list;
                            self.parity.jira_error = None;
                        }
                        Err(e) => {
                            self.parity.jira_error = Some(e);
                        }
                    }
                }
                ParityJobOutput::ExternalCiLoaded { builds, errors } => {
                    self.parity.external_ci_loading = false;
                    self.parity.external_ci_builds = builds;
                    self.parity.external_ci_errors = errors;
                }
                ParityJobOutput::AgentSessionsLoaded {
                    sessions,
                    output_append,
                    toast,
                    refresh_repo,
                } => {
                    self.parity.agent_running = false;
                    if let Ok(list) = sessions {
                        self.parity.agent_sessions = list;
                    }
                    if let Some(log) = output_append {
                        self.parity.agent_output_log.push_str(&log);
                    }
                    if let Some((msg, is_err)) = toast {
                        self.modals.status_toast = msg;
                        self.modals.toast_is_error = is_err;
                    }
                    if refresh_repo {
                        self.request_refresh_repository(ctx);
                    }
                }
                ParityJobOutput::AiStashSummaryLoaded { result } => {
                    self.parity.stash_ai_loading = false;
                    match result {
                        Ok(summary) => {
                            self.modals.new_stash_message = summary;
                            self.report_engine_ok("AI stash summary generated");
                        }
                        Err(e) => self.report_engine_error("AI Stash Summary", e),
                    }
                }
                ParityJobOutput::AiCustomPromptLoaded { title, result } => {
                    self.parity.custom_ai_result_title = title;
                    self.parity.custom_ai_result_raw_mode = false;
                    self.parity.custom_ai_result_allow_commit_use = true;
                    match result {
                        Ok(text) => {
                            self.parity.custom_ai_result_body = text;
                            self.parity.custom_ai_result_open = true;
                        }
                        Err(e) => {
                            self.parity.custom_ai_result_body = format!("Error: {e}");
                            self.parity.custom_ai_result_open = true;
                        }
                    }
                }
            }
        }
    }
}
