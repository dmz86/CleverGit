use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, mpsc::Sender};
use std::time::Duration;

use cg_core::{HostingAccount, I18n};
use cg_git::{CascadeRebaseStatus, CloneAuth, GitEngine};
use cg_providers::{HostingIntegration, PullRequestState};
use eframe::egui;

use crate::app::CleverGitApp;
use crate::state::stack_state::{StackJobOutput, StackModalState};
use crate::worker::FsWatcher;

#[derive(Debug, Clone)]
pub(crate) enum StackJobOp {
    Load {
        repo: PathBuf,
        generation: u64,
    },
    CreateStackedBranch {
        repo: PathBuf,
        name: String,
        parent: String,
        checkout: bool,
    },
    SetParent {
        repo: PathBuf,
        branch: String,
        parent: String,
        pr_number: Option<u64>,
    },
    RemoveFromStack {
        repo: PathBuf,
        branch: String,
    },
    CascadeRebase {
        repo: PathBuf,
        root_branch: String,
        include_root: bool,
    },
    CascadeRebaseContinue {
        repo: PathBuf,
    },
    CascadeRebaseAbort {
        repo: PathBuf,
        rollback: bool,
    },
    PushStack {
        repo: PathBuf,
        root_branch: String,
        remote: Option<String>,
        include_root: bool,
        auth: Option<CloneAuth>,
    },
    PublishAndUpdatePrs {
        repo: PathBuf,
        root_branch: String,
        include_root: bool,
        acct: HostingAccount,
        slug: String,
    },
}

pub(crate) fn spawn_stack_job(
    ctx: &egui::Context,
    tx: Sender<StackJobOutput>,
    fs_suppress: Arc<AtomicU64>,
    op: StackJobOp,
    tr: &'static I18n,
) {
    let ctx = ctx.clone();
    std::thread::Builder::new()
        .name("cg-stack-job".to_string())
        .spawn(move || {
            let mut engine = GitEngine::new();
            let is_mutation = !matches!(op, StackJobOp::Load { .. });
            if is_mutation {
                FsWatcher::suppress_handle_for(&fs_suppress, Duration::from_millis(350));
            }
            let out = execute_stack_job(&mut engine, op, tr);
            if is_mutation {
                FsWatcher::suppress_handle_for(&fs_suppress, Duration::from_millis(350));
            }
            let _ = tx.send(out);
            ctx.request_repaint();
        })
        .ok();
}

fn reload_stack_state(
    engine: &mut GitEngine,
    repo: &Path,
) -> (
    Option<Vec<cg_git::BranchStackEntry>>,
    Option<Vec<cg_git::StackTreeNode>>,
) {
    let entries = engine.load_branch_stacks(repo).ok();
    let trees = engine.compute_stack_trees(repo).ok();
    (entries, trees)
}

fn execute_stack_job(
    engine: &mut GitEngine,
    op: StackJobOp,
    tr: &'static I18n,
) -> StackJobOutput {
    match op {
        StackJobOp::Load { repo, generation } => {
            let entries = engine.load_branch_stacks(&repo).map_err(|e| e.to_string());
            let trees = engine.compute_stack_trees(&repo).map_err(|e| e.to_string());
            let paused_cascade = StackModalState::is_paused_on_disk(&repo);
            StackJobOutput::Loaded {
                repo,
                generation,
                entries,
                trees,
                paused_cascade,
                command_records: std::mem::take(&mut engine.command_log),
            }
        }
        StackJobOp::CreateStackedBranch {
            repo,
            name,
            parent,
            checkout,
        } => {
            let res = engine
                .create_branch(&repo, &name, &parent, checkout)
                .and_then(|_| engine.set_branch_stack_parent(&repo, &name, &parent, None));
            let (entries, trees) = reload_stack_state(engine, &repo);
            let (toast, is_error) = match res {
                Ok(_) => (format!("{}: {name} -> {parent}", tr.stacks_title), false),
                Err(e) => (format!("{}: {e}", tr.stacks_title), true),
            };
            StackJobOutput::Mutated {
                paused_cascade: StackModalState::is_paused_on_disk(&repo),
                repo,
                toast,
                is_error,
                refresh_repo: !is_error,
                entries,
                trees,
                cascade_report: None,
                command_records: std::mem::take(&mut engine.command_log),
            }
        }
        StackJobOp::SetParent {
            repo,
            branch,
            parent,
            pr_number,
        } => {
            let res = engine.set_branch_stack_parent(&repo, &branch, &parent, pr_number);
            let (entries, trees) = reload_stack_state(engine, &repo);
            let (toast, is_error) = match res {
                Ok(_) => (format!("{} {branch} -> {parent}", tr.stacks_set_parent), false),
                Err(e) => (format!("{}: {e}", tr.stacks_set_parent), true),
            };
            StackJobOutput::Mutated {
                paused_cascade: StackModalState::is_paused_on_disk(&repo),
                repo,
                toast,
                is_error,
                refresh_repo: false,
                entries,
                trees,
                cascade_report: None,
                command_records: std::mem::take(&mut engine.command_log),
            }
        }
        StackJobOp::RemoveFromStack { repo, branch } => {
            let res = engine.remove_branch_from_stack(&repo, &branch);
            let (entries, trees) = reload_stack_state(engine, &repo);
            let (toast, is_error) = match res {
                Ok(_) => (format!("{}: {branch}", tr.stacks_remove_from_stack), false),
                Err(e) => (format!("{}: {e}", tr.stacks_remove_from_stack), true),
            };
            StackJobOutput::Mutated {
                paused_cascade: StackModalState::is_paused_on_disk(&repo),
                repo,
                toast,
                is_error,
                refresh_repo: false,
                entries,
                trees,
                cascade_report: None,
                command_records: std::mem::take(&mut engine.command_log),
            }
        }
        StackJobOp::CascadeRebase { .. }
        | StackJobOp::CascadeRebaseContinue { .. }
        | StackJobOp::CascadeRebaseAbort { .. }
        | StackJobOp::PushStack { .. } => execute_stack_cascade_or_push(engine, op, tr),
        StackJobOp::PublishAndUpdatePrs {
            repo,
            root_branch,
            include_root,
            acct,
            slug,
        } => publish_and_update_stacked_prs(engine, repo, root_branch, include_root, acct, slug, tr),
    }
}

fn execute_stack_cascade_or_push(
    engine: &mut GitEngine,
    op: StackJobOp,
    tr: &'static I18n,
) -> StackJobOutput {
    match op {
        StackJobOp::CascadeRebase {
            repo,
            root_branch,
            include_root,
        } => {
            let res = engine.cascade_rebase_stack(&repo, &root_branch, include_root);
            build_cascade_output(engine, repo, res, tr)
        }
        StackJobOp::CascadeRebaseContinue { repo } => {
            let res = engine.cascade_rebase_continue(&repo);
            build_cascade_output(engine, repo, res, tr)
        }
        StackJobOp::CascadeRebaseAbort { repo, rollback } => {
            let res = engine.cascade_rebase_abort(&repo, rollback);
            let (entries, trees) = reload_stack_state(engine, &repo);
            let (toast, is_error) = match res {
                Ok(()) => (tr.banner_abort.to_string(), false),
                Err(e) => (format!("{}: {e}", tr.job_stack_rebase_failed), true),
            };
            StackJobOutput::Mutated {
                paused_cascade: StackModalState::is_paused_on_disk(&repo),
                repo,
                toast,
                is_error,
                refresh_repo: true,
                entries,
                trees,
                cascade_report: None,
                command_records: std::mem::take(&mut engine.command_log),
            }
        }
        StackJobOp::PushStack {
            repo,
            root_branch,
            remote,
            include_root,
            auth,
        } => {
            let res = engine.push_stack_force_with_lease(
                &repo,
                &root_branch,
                remote.as_deref(),
                include_root,
                auth.as_ref(),
            );
            let (entries, trees) = reload_stack_state(engine, &repo);
            let (toast, is_error) = match res {
                Ok(report) => (
                    format!("{} ({})", tr.job_stack_pushed, report.pushed_branches.len()),
                    false,
                ),
                Err(e) => (format!("{}: {e}", tr.job_push_failed), true),
            };
            StackJobOutput::Mutated {
                paused_cascade: StackModalState::is_paused_on_disk(&repo),
                repo,
                toast,
                is_error,
                refresh_repo: !is_error,
                entries,
                trees,
                cascade_report: None,
                command_records: std::mem::take(&mut engine.command_log),
            }
        }
        _ => unreachable!(),
    }
}

fn build_cascade_output(
    engine: &mut GitEngine,
    repo: PathBuf,
    res: anyhow::Result<cg_git::CascadeRebaseReport>,
    tr: &'static I18n,
) -> StackJobOutput {
    let (entries, trees) = reload_stack_state(engine, &repo);
    let paused_on_disk = StackModalState::is_paused_on_disk(&repo);
    match res {
        Ok(report) => {
            let (toast, is_error, paused_cascade) = match report.status {
                CascadeRebaseStatus::Completed => (
                    format!(
                        "{} ({})",
                        tr.job_stack_rebased,
                        report.rebased_branches.len()
                    ),
                    false,
                    paused_on_disk,
                ),
                CascadeRebaseStatus::NothingToRebase => {
                    (tr.job_stack_rebased.to_string(), false, paused_on_disk)
                }
                CascadeRebaseStatus::PausedOnConflict => {
                    let branch = report.conflicted_branch.as_deref().unwrap_or("");
                    let detail = report.conflict_message.as_deref().unwrap_or("");
                    (
                        format!("{}: {branch} {detail}", tr.job_stack_rebase_failed),
                        true,
                        true,
                    )
                }
            };
            StackJobOutput::Mutated {
                repo,
                toast,
                is_error,
                refresh_repo: true,
                entries,
                trees,
                cascade_report: Some(report),
                paused_cascade,
                command_records: std::mem::take(&mut engine.command_log),
            }
        }
        Err(e) => StackJobOutput::Mutated {
            paused_cascade: paused_on_disk,
            repo,
            toast: format!("{}: {e}", tr.job_stack_rebase_failed),
            is_error: true,
            refresh_repo: true,
            entries,
            trees,
            cascade_report: None,
            command_records: std::mem::take(&mut engine.command_log),
        },
    }
}

fn maybe_refresh_acct(acct: &mut HostingAccount) -> Option<HostingAccount> {
    match HostingIntegration::check_or_refresh_token(acct) {
        Ok(true) => Some(acct.clone()),
        _ => None,
    }
}

fn publish_and_update_stacked_prs(
    engine: &mut GitEngine,
    repo: PathBuf,
    root_branch: String,
    include_root: bool,
    mut acct: HostingAccount,
    slug: String,
    tr: &'static I18n,
) -> StackJobOutput {
    let refreshed_account = maybe_refresh_acct(&mut acct);
    let entries = match engine.load_branch_stacks(&repo) {
        Ok(e) => e,
        Err(e) => {
            return StackJobOutput::PrsPublished {
                repo,
                toast: format!("{}: {e}", tr.stacks_publish_prs),
                is_error: true,
                entries: None,
                trees: None,
                prs: None,
                refreshed_account,
                command_records: std::mem::take(&mut engine.command_log),
            };
        }
    };
    let ordered = cg_git::collect_stack_cascade_order(&entries, &root_branch, include_root);
    if ordered.is_empty() {
        let trees = engine.compute_stack_trees(&repo).ok();
        return StackJobOutput::PrsPublished {
            repo,
            toast: tr.stacks_empty_hint.to_string(),
            is_error: false,
            entries: Some(entries),
            trees,
            prs: None,
            refreshed_account,
            command_records: std::mem::take(&mut engine.command_log),
        };
    }

    let result = publish_ordered_prs(engine, &repo, &acct, &slug, &ordered);
    let (latest_entries, trees) = reload_stack_state(engine, &repo);
    match result {
        Ok((created, updated, prs)) => StackJobOutput::PrsPublished {
            repo,
            toast: format!("{} (+{} / ~{})", tr.job_stack_prs_updated, created, updated),
            is_error: false,
            entries: latest_entries,
            trees,
            prs: Some(prs),
            refreshed_account,
            command_records: std::mem::take(&mut engine.command_log),
        },
        Err(e) => StackJobOutput::PrsPublished {
            repo,
            toast: format!("{}: {e}", tr.stacks_publish_prs),
            is_error: true,
            entries: latest_entries,
            trees,
            prs: None,
            refreshed_account,
            command_records: std::mem::take(&mut engine.command_log),
        },
    }
}

fn publish_ordered_prs(
    engine: &mut GitEngine,
    repo: &Path,
    acct: &HostingAccount,
    slug: &str,
    ordered: &[cg_git::BranchStackEntry],
) -> anyhow::Result<(usize, usize, Vec<cg_providers::PullRequestItem>)> {
    let existing_prs = HostingIntegration::fetch_pull_requests(acct, slug)?;
    let mut created_count = 0usize;
    let mut updated_count = 0usize;

    for entry in ordered {
        let matched = existing_prs.iter().find(|pr| {
            matches!(pr.state, PullRequestState::Open | PullRequestState::Draft)
                && (entry.pr_number == Some(pr.number) || pr.source_branch == entry.branch)
        });
        if let Some(pr) = matched {
            if entry.pr_number != Some(pr.number) {
                engine.set_branch_stack_pr(repo, &entry.branch, Some(pr.number))?;
            }
            if pr.target_branch != entry.parent {
                HostingIntegration::update_pull_request(
                    acct,
                    slug,
                    pr.number,
                    None,
                    None,
                    Some(&entry.parent),
                )?;
                updated_count += 1;
            }
        } else {
            let ref_arg = format!("refs/heads/{}", entry.branch);
            let title = engine
                .run_git(repo, &["log", "-1", "--format=%s", &ref_arg])
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| entry.branch.clone());
            let created_pr = HostingIntegration::create_pull_request(
                acct,
                slug,
                &title,
                &entry.branch,
                &entry.parent,
                "",
            )?;
            engine.set_branch_stack_pr(repo, &entry.branch, Some(created_pr.number))?;
            created_count += 1;
        }
    }

    let refreshed_prs = HostingIntegration::fetch_pull_requests(acct, slug).unwrap_or(existing_prs);
    Ok((created_count, updated_count, refreshed_prs))
}

impl CleverGitApp {
    pub(crate) fn poll_stack_jobs(&mut self, ctx: &egui::Context) {
        while let Ok(out) = self.modals.stacks.job_rx.try_recv() {
            match out {
                StackJobOutput::Loaded {
                    repo,
                    generation,
                    entries,
                    trees,
                    paused_cascade,
                    command_records,
                } => {
                    self.append_command_records(command_records);
                    let is_active = self.config.active_repo_path.as_ref().is_some_and(|a| {
                        crate::state::caches_repo_rows::paths_refer_to_same_repo(a, &repo)
                    });
                    if !is_active || generation != self.modals.stacks.generation {
                        continue;
                    }
                    self.modals.stacks.busy = false;
                    self.modals.stacks.loaded_repo = Some(repo);
                    self.modals.stacks.loaded_snapshot_gen = self.caches.snapshot_generation;
                    self.modals.stacks.paused_cascade = paused_cascade;
                    match (entries, trees) {
                        (Ok(e), Ok(t)) => {
                            self.modals.stacks.entries = e;
                            self.modals.stacks.trees = t;
                            self.modals.stacks.sync_edit_parent_from_selected();
                        }
                        (Err(err), _) | (_, Err(err)) => {
                            self.modals.stacks.status = Some((true, err));
                        }
                    }
                }
                StackJobOutput::Mutated {
                    repo,
                    toast,
                    is_error,
                    refresh_repo,
                    entries,
                    trees,
                    cascade_report,
                    paused_cascade,
                    command_records,
                } => {
                    self.append_command_records(command_records);
                    if refresh_repo {
                        self.undo_stack.clear_repo(&repo);
                    }
                    let is_active = self.config.active_repo_path.as_ref().is_some_and(|a| {
                        crate::state::caches_repo_rows::paths_refer_to_same_repo(a, &repo)
                    });
                    if !is_active {
                        continue;
                    }
                    self.modals.stacks.busy = false;
                    self.modals.stacks.loaded_snapshot_gen = self.caches.snapshot_generation;
                    if let Some(e) = entries {
                        self.modals.stacks.entries = e;
                        self.modals.stacks.sync_edit_parent_from_selected();
                    }
                    if let Some(t) = trees {
                        self.modals.stacks.trees = t;
                    }
                    self.modals.stacks.paused_cascade = paused_cascade;
                    if let Some(rep) = cascade_report {
                        self.modals.stacks.last_cascade_report = Some(rep);
                    }
                    self.modals.stacks.status = Some((is_error, toast.clone()));
                    self.modals.status_toast = toast;
                    self.modals.toast_is_error = is_error;
                    if refresh_repo {
                        self.request_refresh_repository(ctx);
                    }
                }
                StackJobOutput::PrsPublished {
                    repo,
                    toast,
                    is_error,
                    entries,
                    trees,
                    prs,
                    refreshed_account,
                    command_records,
                } => {
                    self.append_command_records(command_records);
                    self.apply_refreshed_hosting_account(refreshed_account);
                    let is_active = self.config.active_repo_path.as_ref().is_some_and(|a| {
                        crate::state::caches_repo_rows::paths_refer_to_same_repo(a, &repo)
                    });
                    if !is_active {
                        continue;
                    }
                    self.modals.stacks.busy = false;
                    if let Some(e) = entries {
                        self.modals.stacks.entries = e;
                    }
                    if let Some(t) = trees {
                        self.modals.stacks.trees = t;
                    }
                    if let Some(pr_list) = prs {
                        self.auto_fetch.repo_pr_counts.insert(repo, pr_list.len());
                        self.auto_fetch.repo_statuses_gen =
                            self.auto_fetch.repo_statuses_gen.wrapping_add(1);
                        self.hosting_ui.pull_requests = pr_list;
                    }
                    self.modals.stacks.status = Some((is_error, toast.clone()));
                    self.modals.status_toast = toast;
                    self.modals.toast_is_error = is_error;
                }
            }
        }
    }
}
