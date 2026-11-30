use std::path::PathBuf;

use cg_core::{CompiledRefGroupRule, GitFlowConfig, HostingAccount};
use cg_git::{GitEngine, ResetMode};
use eframe::egui;

use super::scheduler::JobScope;

#[derive(Debug, Clone)]
pub(crate) enum LocalGitOp {
    StageFile {
        repo: PathBuf,
        path: String,
    },
    StageAll {
        repo: PathBuf,
    },
    UnstageFile {
        repo: PathBuf,
        path: String,
    },
    UnstageAll {
        repo: PathBuf,
    },
    Commit {
        repo: PathBuf,
        message: String,
        amend: bool,
        signoff: bool,
        allow_empty: bool,
        gpg_sign: bool,
        no_verify: bool,
    },
    ApplyPatchToIndex {
        repo: PathBuf,
        patch: String,
        reverse: bool,
    },
    CheckoutWithAutostash {
        repo: PathBuf,
        current_branch: String,
        target: String,
        auto_stash: bool,
    },
    StashSave {
        repo: PathBuf,
        message: String,
        include_untracked: bool,
    },
    StashApply {
        repo: PathBuf,
        selector: String,
        pop: bool,
    },
    StashBranch {
        repo: PathBuf,
        branch_name: String,
        selector: String,
    },
    StashDrop {
        repo: PathBuf,
        selector: String,
    },
    MergeBranch {
        repo: PathBuf,
        branch: String,
        no_ff: bool,
        squash: bool,
    },
    RebaseOnto {
        repo: PathBuf,
        onto: String,
    },
    CherryPick {
        repo: PathBuf,
        oid: String,
        no_commit: bool,
    },
    RevertCommit {
        repo: PathBuf,
        oid: String,
    },
    ResetToCommit {
        repo: PathBuf,
        oid: String,
        mode: ResetMode,
    },
    CreateBranch {
        repo: PathBuf,
        name: String,
        start_point: String,
        checkout: bool,
    },
    DeleteBranch {
        repo: PathBuf,
        name: String,
        force: bool,
    },
    CreateTag {
        repo: PathBuf,
        name: String,
        target: String,
        message: Option<String>,
    },
    DeleteTag {
        repo: PathBuf,
        name: String,
    },
    DiscardFile {
        repo: PathBuf,
        path: String,
        untracked: bool,
    },
    DiscardPatch {
        repo: PathBuf,
        patch: String,
    },
    JournalRewordHead {
        repo: PathBuf,
        message: String,
    },
    JournalSquashTopCommits {
        repo: PathBuf,
        count: usize,
        message: String,
    },
    UndoLastCommit {
        repo: PathBuf,
    },
    WriteIndexAndWorktree {
        repo: PathBuf,
        path: String,
        index_content: String,
        worktree_content: Option<String>,
    },
    GitFlowStartFeature {
        repo: PathBuf,
        cfg: GitFlowConfig,
        name: String,
    },
    InitAndOpenRepo {
        folder: PathBuf,
        init_if_needed: bool,
    },
    StageFiles {
        repo: PathBuf,
        paths: Vec<String>,
    },
    UnstageFiles {
        repo: PathBuf,
        paths: Vec<String>,
    },
    DiscardFiles {
        repo: PathBuf,
        items: Vec<(String, bool)>,
    },
    MergeWithOptions {
        repo: PathBuf,
        branch: String,
        options: cg_git::MergeOptions,
    },
    RebaseWithOptions {
        repo: PathBuf,
        upstream: String,
        options: cg_git::RebaseOptions,
    },
    InteractiveRebase {
        repo: PathBuf,
        base: String,
        items: Vec<cg_git::InteractiveRebaseItem>,
    },
    ContinueActiveOperation {
        repo: PathBuf,
    },
    SkipActiveOperation {
        repo: PathBuf,
    },
    AbortActiveOperation {
        repo: PathBuf,
    },
    BisectMark {
        repo: PathBuf,
        good: bool,
    },
    GitFlowInit {
        repo: PathBuf,
        cfg: GitFlowConfig,
    },
    GitFlowFinishFeature {
        repo: PathBuf,
        cfg: GitFlowConfig,
        name: String,
        delete_branch: bool,
        squash: bool,
    },
    GitFlowStartRelease {
        repo: PathBuf,
        cfg: GitFlowConfig,
        version: String,
    },
    GitFlowFinishRelease {
        repo: PathBuf,
        cfg: GitFlowConfig,
        version: String,
        create_tag: bool,
        tag_message: Option<String>,
        delete_branch: bool,
    },
    GitFlowStartHotfix {
        repo: PathBuf,
        cfg: GitFlowConfig,
        version: String,
    },
    GitFlowFinishHotfix {
        repo: PathBuf,
        cfg: GitFlowConfig,
        version: String,
        create_tag: bool,
        tag_message: Option<String>,
        delete_branch: bool,
    },
    GitFlowStartSupport {
        repo: PathBuf,
        cfg: GitFlowConfig,
        name: String,
        base: Option<String>,
    },
    AddRemote {
        repo: PathBuf,
        name: String,
        url: String,
    },
    SetRemoteUrls {
        repo: PathBuf,
        name: String,
        fetch_url: String,
        push_url: Option<String>,
    },
    RenameRemote {
        repo: PathBuf,
        old_name: String,
        new_name: String,
    },
    RemoveRemote {
        repo: PathBuf,
        name: String,
    },
    AddWorktree {
        repo: PathBuf,
        path: PathBuf,
        branch: String,
        create_branch: bool,
    },
    RemoveWorktree {
        repo: PathBuf,
        path: PathBuf,
        force: bool,
    },
    PruneWorktree {
        repo: PathBuf,
    },
    SubmoduleInit {
        repo: PathBuf,
        path: Option<String>,
    },
    SubmoduleSync {
        repo: PathBuf,
        recursive: bool,
    },
    SubmoduleDeinit {
        repo: PathBuf,
        path: String,
        force: bool,
    },
    ResetRefWithMode {
        repo: PathBuf,
        target: String,
        mode: ResetMode,
    },
    OpenDroppedRepo {
        path: PathBuf,
    },
    RestoreUndo {
        repo: PathBuf,
        record: cg_git::GitUndoRecord,
    },
}

impl LocalGitOp {
    pub(crate) fn invalidates_undo_history(&self) -> bool {
        match self {
            Self::CherryPick { .. }
            | Self::RevertCommit { .. }
            | Self::RebaseOnto { .. }
            | Self::RebaseWithOptions { .. }
            | Self::InteractiveRebase { .. }
            | Self::JournalSquashTopCommits { .. }
            | Self::UndoLastCommit { .. }
            | Self::ContinueActiveOperation { .. }
            | Self::SkipActiveOperation { .. }
            | Self::AbortActiveOperation { .. }
            | Self::BisectMark { .. }
            | Self::StashBranch { .. }
            | Self::GitFlowInit { .. }
            | Self::GitFlowStartFeature { .. }
            | Self::GitFlowFinishFeature { .. }
            | Self::GitFlowStartRelease { .. }
            | Self::GitFlowFinishRelease { .. }
            | Self::GitFlowStartHotfix { .. }
            | Self::GitFlowFinishHotfix { .. }
            | Self::GitFlowStartSupport { .. } => true,
            Self::CreateBranch { checkout, .. } => *checkout,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MutationPostHint {
    None,
    ClearCommitMessage,
    CloseBranchModal,
    CloseTagModal,
    CloseRewordModal,
    CloseStashModal,
    CloseGitFlowModal,
    CloseMergeModal,
    CloseRebaseModal,
    CloseInteractiveRebaseModal,
}

#[derive(Debug, Clone)]
pub(crate) enum RemoteGitOp {
    Pull {
        repo: PathBuf,
        rebase: bool,
        autostash: bool,
        acct: Option<HostingAccount>,
    },
    Push {
        repo: PathBuf,
        force_with_lease: bool,
        push_tags: bool,
        acct: Option<HostingAccount>,
    },
    Sync {
        repo: PathBuf,
        rebase: bool,
        autostash: bool,
        acct: Option<HostingAccount>,
    },
    FetchAll {
        repo: PathBuf,
        acct: Option<HostingAccount>,
    },
    Gc {
        repo: PathBuf,
    },
    PruneRemote {
        repo: PathBuf,
        name: String,
        acct: Option<HostingAccount>,
    },
    SubmoduleUpdate {
        repo: PathBuf,
        recursive: bool,
        init: bool,
        acct: Option<HostingAccount>,
    },
}

impl RemoteGitOp {
    pub(crate) fn repo(&self) -> &std::path::Path {
        match self {
            Self::Pull { repo, .. }
            | Self::Push { repo, .. }
            | Self::Sync { repo, .. }
            | Self::FetchAll { repo, .. }
            | Self::Gc { repo }
            | Self::PruneRemote { repo, .. }
            | Self::SubmoduleUpdate { repo, .. } => repo.as_path(),
        }
    }

    pub(crate) fn mutates_local_history(&self) -> bool {
        matches!(self, Self::Pull { .. } | Self::Sync { .. })
    }
}

pub(crate) struct LocalMutationTask {
    pub(crate) job_id: u64,
    pub(crate) scope: JobScope,
    pub(crate) lang: cg_core::AppLanguage,
    pub(crate) op: LocalGitOp,
    pub(crate) ref_rules: Vec<CompiledRefGroupRule>,
    pub(crate) max_commits: usize,
    pub(crate) post_hint: MutationPostHint,
    pub(crate) ok_toast: String,
    pub(crate) action_label: String,
    pub(crate) ctx: egui::Context,
}

pub(crate) fn execute_local_git_op(
    engine: &mut GitEngine,
    op: &LocalGitOp,
    tr: &'static cg_core::I18n,
) -> (PathBuf, Result<(), String>, Option<PathBuf>) {
    if let Some(res) = execute_index_and_commit_op(engine, op) {
        return res;
    }
    if let Some(res) = execute_branch_stash_merge_op(engine, op) {
        return res;
    }
    execute_history_and_repo_op(engine, op, tr)
}

fn execute_index_and_commit_op(
    engine: &mut GitEngine,
    op: &LocalGitOp,
) -> Option<(PathBuf, Result<(), String>, Option<PathBuf>)> {
    let out = match op {
        LocalGitOp::StageFile { repo, path } => (
            repo.clone(),
            engine.stage_file(repo, path).map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::StageAll { repo } => (
            repo.clone(),
            engine.stage_all(repo).map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::UnstageFile { repo, path } => (
            repo.clone(),
            engine.unstage_file(repo, path).map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::UnstageAll { repo } => (
            repo.clone(),
            engine.unstage_all(repo).map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::Commit {
            repo,
            message,
            amend,
            signoff,
            allow_empty,
            gpg_sign,
            no_verify,
        } => (
            repo.clone(),
            engine
                .commit_with_full_options(
                    repo,
                    message,
                    cg_git::CommitOptions {
                        amend: *amend,
                        signoff: *signoff,
                        allow_empty: *allow_empty,
                        gpg_sign: *gpg_sign,
                        no_verify: *no_verify,
                    },
                )
                .map(|_| ())
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::ApplyPatchToIndex {
            repo,
            patch,
            reverse,
        } => (
            repo.clone(),
            engine
                .apply_patch_to_index(repo, patch, *reverse)
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::DiscardFile {
            repo,
            path,
            untracked,
        } => (
            repo.clone(),
            engine
                .discard_file(repo, path, *untracked)
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::DiscardPatch { repo, patch } => (
            repo.clone(),
            engine
                .discard_patch_in_worktree(repo, patch)
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::WriteIndexAndWorktree {
            repo,
            path,
            index_content,
            worktree_content,
        } => (
            repo.clone(),
            engine
                .write_index_and_worktree(
                    repo,
                    path,
                    index_content,
                    worktree_content.as_deref(),
                )
                .map_err(|e| e.to_string()),
            None,
        ),
        _ => return None,
    };
    Some(out)
}

fn execute_branch_stash_merge_op(
    engine: &mut GitEngine,
    op: &LocalGitOp,
) -> Option<(PathBuf, Result<(), String>, Option<PathBuf>)> {
    let out = match op {
        LocalGitOp::CheckoutWithAutostash {
            repo,
            current_branch,
            target,
            auto_stash,
        } => (
            repo.clone(),
            engine
                .checkout_with_autostash(repo, current_branch, target, *auto_stash)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::StashSave {
            repo,
            message,
            include_untracked,
        } => (
            repo.clone(),
            engine
                .stash_save(repo, message, *include_untracked)
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::StashApply {
            repo,
            selector,
            pop,
        } => (
            repo.clone(),
            engine
                .stash_apply(repo, selector, *pop)
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::StashBranch {
            repo,
            branch_name,
            selector,
        } => (
            repo.clone(),
            engine
                .stash_branch(repo, branch_name, selector)
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::StashDrop { repo, selector } => (
            repo.clone(),
            engine.stash_drop(repo, selector).map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::MergeBranch {
            repo,
            branch,
            no_ff,
            squash,
        } => (
            repo.clone(),
            engine
                .merge_branch(repo, branch, *no_ff, *squash)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::RebaseOnto { repo, onto } => (
            repo.clone(),
            engine
                .rebase_onto(repo, onto)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::CreateBranch {
            repo,
            name,
            start_point,
            checkout,
        } => (
            repo.clone(),
            engine
                .create_branch(repo, name, start_point, *checkout)
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::DeleteBranch { repo, name, force } => (
            repo.clone(),
            engine
                .delete_branch(repo, name, *force)
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::GitFlowStartFeature { repo, cfg, name } => (
            repo.clone(),
            engine
                .git_flow_start_feature(repo, cfg, name)
                .map_err(|e| e.to_string()),
            None,
        ),
        _ => return None,
    };
    Some(out)
}

fn execute_history_and_repo_op(
    engine: &mut GitEngine,
    op: &LocalGitOp,
    tr: &'static cg_core::I18n,
) -> (PathBuf, Result<(), String>, Option<PathBuf>) {
    match op {
        LocalGitOp::CherryPick {
            repo,
            oid,
            no_commit,
        } => (
            repo.clone(),
            engine
                .cherry_pick(repo, oid, *no_commit)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::RevertCommit { repo, oid } => (
            repo.clone(),
            engine
                .revert_commit(repo, oid)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::ResetToCommit { repo, oid, mode } => (
            repo.clone(),
            engine
                .reset_to_commit(repo, oid, *mode)
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::CreateTag {
            repo,
            name,
            target,
            message,
        } => (
            repo.clone(),
            engine
                .create_tag(repo, name, target, message.as_deref())
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::DeleteTag { repo, name } => (
            repo.clone(),
            engine.delete_tag(repo, name).map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::JournalRewordHead { repo, message } => (
            repo.clone(),
            engine
                .journal_reword_head(repo, message)
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::JournalSquashTopCommits {
            repo,
            count,
            message,
        } => (
            repo.clone(),
            engine
                .journal_squash_top_commits(repo, *count, message)
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::UndoLastCommit { repo } => (
            repo.clone(),
            engine.undo_last_commit(repo).map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::InitAndOpenRepo {
            folder,
            init_if_needed,
        } => {
            if *init_if_needed
                && !folder.join(".git").exists()
                && let Err(e) = engine.run_git(folder, &["init", "-b", "main"])
            {
                return (folder.clone(), Err(e.to_string()), None);
            }
            (folder.clone(), Ok(()), Some(folder.clone()))
        }
        LocalGitOp::RestoreUndo { repo, record } => (
            repo.clone(),
            engine
                .restore_undo_record(repo, record)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            None,
        ),
        other => crate::worker::git_ops_workflows::execute_workflow_local_op(engine, other, tr),
    }
}
