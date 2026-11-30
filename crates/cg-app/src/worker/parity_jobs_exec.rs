use std::sync::atomic::AtomicBool;

use cg_git::GitEngine;
use cg_providers::AiAssistant;
use eframe::egui;

use crate::app::CleverGitApp;
use super::parity_jobs::{LfsActionKind, ParityJobOp, ParityJobOutput, git_mutation_result};

pub(super) fn execute_parity_integrations_job(
    engine: &mut GitEngine,
    op: ParityJobOp,
) -> ParityJobOutput {
    match op {
        ParityJobOp::LfsRefreshRemote { repo } => {
            let status = engine.load_lfs_status_remote(&repo);
            let command_records = std::mem::take(&mut engine.command_log);
            ParityJobOutput::LfsStatusLoaded {
                repo,
                status,
                toast: None,
                command_records,
                refresh_repo: false,
            }
        }
        ParityJobOp::LfsCommand { repo, kind, auth } => {
            let res = match kind {
                LfsActionKind::InstallSystemPackage => engine.install_system_git_lfs_and_init(&repo),
                LfsActionKind::Install => engine.lfs_install(&repo),
                LfsActionKind::Track(p) => engine.lfs_track(&repo, &p),
                LfsActionKind::Untrack(p) => engine.lfs_untrack(&repo, &p),
                LfsActionKind::Lock(p) => engine.lfs_lock(&repo, &p),
                LfsActionKind::Unlock(p, force) => engine.lfs_unlock(&repo, &p, force),
                LfsActionKind::Pull => engine.lfs_pull_with_auth(&repo, auth.as_ref()),
                LfsActionKind::Fetch => engine.lfs_fetch_with_auth(&repo, auth.as_ref()),
            };
            let toast_pair = match res {
                Ok(out) => {
                    let msg = if out.trim().is_empty() {
                        "Git LFS command completed".to_string()
                    } else {
                        out.lines().next().unwrap_or("LFS OK").to_string()
                    };
                    (msg, false)
                }
                Err(err) => (format!("Git LFS failed: {err}"), true),
            };
            let is_err = toast_pair.1;
            let status = engine.load_lfs_status_remote(&repo);
            let command_records = std::mem::take(&mut engine.command_log);
            ParityJobOutput::LfsStatusLoaded {
                repo,
                status,
                toast: Some(toast_pair),
                command_records,
                refresh_repo: !is_err,
            }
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
            git_mutation_result(Some(repo), res, "Push to Gerrit failed", false, None, None, records)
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
                repo: None,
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

pub(super) fn execute_parity_agents_ai_job(
    engine: &mut GitEngine,
    op: ParityJobOp,
) -> ParityJobOutput {
    match op {
        ParityJobOp::AgentListSessions {
            repo,
            branch_prefix,
        } => {
            let sessions = engine
                .list_agent_sessions(&repo, &branch_prefix)
                .map_err(|e| e.to_string());
            ParityJobOutput::AgentSessionsLoaded {
                repo,
                sessions,
                output_append: None,
                toast: None,
                refresh_repo: false,
            }
        }
        ParityJobOp::AgentCreateSession {
            repo,
            branch_prefix,
            task_name,
            base_ref,
        } => match engine.create_agent_worktree(&repo, &branch_prefix, &task_name, &base_ref) {
            Ok(sess) => {
                let sessions = engine
                    .list_agent_sessions(&repo, &branch_prefix)
                    .map_err(|e| e.to_string());
                ParityJobOutput::AgentSessionsLoaded {
                    repo,
                    sessions,
                    output_append: Some(format!(
                        "Created worktree '{}' on branch '{}'\n",
                        sess.worktree_path.display(),
                        sess.branch
                    )),
                    toast: Some((format!("Created agent worktree '{}'", sess.branch), false)),
                    refresh_repo: true,
                }
            }
            Err(e) => {
                let sessions = engine
                    .list_agent_sessions(&repo, &branch_prefix)
                    .map_err(|err| err.to_string());
                ParityJobOutput::AgentSessionsLoaded {
                    repo,
                    sessions,
                    output_append: Some(format!("Error: {e}\n")),
                    toast: Some((format!("Agent worktree failed: {e}"), true)),
                    refresh_repo: false,
                }
            }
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
                    repo,
                    sessions: list,
                    output_append: Some(format!("$ {program}\n{out}\n\n")),
                    toast: Some((format!("Agent '{program}' finished"), false)),
                    refresh_repo: true,
                },
                Err(e) => ParityJobOutput::AgentSessionsLoaded {
                    repo,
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
                    repo,
                    sessions: list,
                    output_append: Some(format!("{msg}\n")),
                    toast: Some((msg, false)),
                    refresh_repo: true,
                },
                Err(e) => ParityJobOutput::AgentSessionsLoaded {
                    repo,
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

pub(super) fn execute_parity_patch_job(engine: &mut GitEngine, op: ParityJobOp) -> ParityJobOutput {
    match op {
        ParityJobOp::ExportCommitPatch { repo, oid } => {
            let result = engine
                .export_commit_patch(&repo, &oid)
                .map_err(|e| e.to_string());
            ParityJobOutput::PatchExported { repo, result }
        }
        ParityJobOp::ExportDiffPatch {
            repo,
            staged,
            paths,
        } => {
            let result = engine
                .export_diff_patch(&repo, staged, &paths)
                .map_err(|e| e.to_string());
            ParityJobOutput::PatchExported { repo, result }
        }
        ParityJobOp::ApplyPatch {
            repo,
            patch,
            as_mbox,
            three_way,
            check_only,
        } => {
            let result = if as_mbox {
                engine.apply_mbox_patch_text(&repo, &patch)
            } else {
                engine.apply_patch_text(&repo, &patch, three_way, check_only)
            }
            .map_err(|e| e.to_string());
            let command_records = std::mem::take(&mut engine.command_log);
            ParityJobOutput::PatchApplied {
                repo,
                check_only,
                result,
                command_records,
            }
        }
        _ => unreachable!(),
    }
}

impl CleverGitApp {
    pub(super) fn handle_parity_integrations_ai_output(
        &mut self,
        ctx: &egui::Context,
        out: ParityJobOutput,
    ) {
        match out {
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
                repo,
                sessions,
                output_append,
                toast,
                refresh_repo,
            } => {
                self.parity.agent_running = false;
                let same_repo = self.is_active_parity_repo(&repo);
                if same_repo {
                    if let Ok(list) = sessions {
                        self.parity.agent_sessions = list;
                    }
                    if let Some(log) = output_append {
                        self.parity.agent_output_log.push_str(&log);
                    }
                }
                if let Some((msg, is_err)) = toast {
                    self.modals.status_toast = msg;
                    self.modals.toast_is_error = is_err;
                }
                if refresh_repo && same_repo {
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
            _ => {}
        }
    }

    pub(super) fn handle_parity_patch_output(
        &mut self,
        ctx: &egui::Context,
        out: ParityJobOutput,
    ) {
        let tr = self.config.i18n();
        match out {
            ParityJobOutput::PatchExported { repo, result } => {
                self.modals.patch_dialog.busy = false;
                if !self.is_active_parity_repo(&repo) {
                    return;
                }
                match result {
                    Ok(patch) => {
                        self.modals.patch_dialog.export_preview = patch;
                        self.modals.patch_dialog.status = None;
                    }
                    Err(e) => {
                        let msg = format!("{}: {e}", tr.job_patch_failed);
                        self.modals.patch_dialog.status = Some((true, msg));
                        self.report_engine_error(tr.job_patch_failed, e);
                    }
                }
            }
            ParityJobOutput::PatchApplied {
                repo,
                check_only,
                result,
                command_records,
            } => {
                self.modals.patch_dialog.busy = false;
                let was_mbox = command_records
                    .iter()
                    .any(|r| r.command_line.contains("git am"));
                self.append_command_records(command_records);
                if !check_only && was_mbox && result.is_ok() {
                    self.undo_stack.clear_repo(&repo);
                }
                let same_repo = self.is_active_parity_repo(&repo);
                match result {
                    Ok(()) => {
                        if same_repo {
                            self.modals.patch_dialog.status =
                                Some((false, tr.job_patch_applied.to_string()));
                        }
                        self.report_engine_ok(tr.job_patch_applied);
                        if !check_only && same_repo {
                            self.request_refresh_repository(ctx);
                        }
                    }
                    Err(e) => {
                        if same_repo {
                            let msg = format!("{}: {e}", tr.job_patch_failed);
                            self.modals.patch_dialog.status = Some((true, msg));
                        }
                        self.report_engine_error(tr.job_patch_failed, e);
                    }
                }
            }
            _ => {}
        }
    }
}
