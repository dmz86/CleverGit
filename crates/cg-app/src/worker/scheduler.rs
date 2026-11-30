use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cg_core::{HostingAccount, HostingProviderKind};
use cg_diff::{BlameLineEntry, DeepGitOriginStep, FileDiffDocument, SideBySideRow, ThreeWayMergeDocument};
use cg_git::{CommitFileDelta, GitCommandRecord, RepositorySnapshot};
use cg_graph::CommitGraphLayout;
use cg_providers::{
    CiCheckRun, PrChangedFile, PrCommitItem, PullRequestItem, PullRequestState,
    RemoteRepositoryItem, ReviewComment,
};
use eframe::egui;

use crate::state::caches::DiffPairMeta;
use crate::worker::git_jobs::spawn_mutation_actor;
use crate::worker::git_ops::{LocalMutationTask, MutationPostHint};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum JobSlot {
    RepoRefresh,
    FileDiff,
    CommitDetails,
    ConflictDoc,
    DeepGit,
    RemoteOp,
    CloneOp,
    AiOp,
    HostingSync,
    FsDialog,
    IndexEditor,
    Reflog,
    InteractiveRebasePrep,
    RepoDiscover,
    CommitFileDiff,
}

impl JobSlot {
    pub(crate) const COUNT: usize = 15;

    pub(crate) fn index(self) -> usize {
        match self {
            Self::RepoRefresh => 0,
            Self::FileDiff => 1,
            Self::CommitDetails => 2,
            Self::ConflictDoc => 3,
            Self::DeepGit => 4,
            Self::RemoteOp => 5,
            Self::CloneOp => 6,
            Self::AiOp => 7,
            Self::HostingSync => 8,
            Self::FsDialog => 9,
            Self::IndexEditor => 10,
            Self::Reflog => 11,
            Self::InteractiveRebasePrep => 12,
            Self::RepoDiscover => 13,
            Self::CommitFileDiff => 14,
        }
    }

    #[cfg(test)]
    pub(crate) fn is_repo_scoped(self) -> bool {
        matches!(
            self,
            Self::RepoRefresh
                | Self::FileDiff
                | Self::CommitDetails
                | Self::ConflictDoc
                | Self::DeepGit
                | Self::IndexEditor
                | Self::Reflog
                | Self::InteractiveRebasePrep
                | Self::CommitFileDiff
        )
    }

    pub(crate) fn is_replaceable(self) -> bool {
        matches!(
            self,
            Self::RepoRefresh
                | Self::FileDiff
                | Self::CommitDetails
                | Self::ConflictDoc
                | Self::DeepGit
                | Self::IndexEditor
                | Self::Reflog
                | Self::InteractiveRebasePrep
                | Self::RepoDiscover
                | Self::CommitFileDiff
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JobScope {
    RepoScoped(u64),
    Global,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CancellationToken(Arc<AtomicBool>);

impl CancellationToken {
    pub(crate) fn new() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }

    pub(crate) fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    pub(crate) fn as_atomic(&self) -> &AtomicBool {
        &self.0
    }
}

#[derive(Debug, Clone)]
pub(crate) struct JobTimeouts {
    pub(crate) local_git: Duration,
    pub(crate) remote_network: Duration,
    pub(crate) ai: Duration,
    pub(crate) hosting: Duration,
    pub(crate) dialog: Duration,
}

impl Default for JobTimeouts {
    fn default() -> Self {
        Self {
            local_git: Duration::from_secs(30),
            remote_network: Duration::from_secs(60),
            ai: Duration::from_secs(30),
            hosting: Duration::from_secs(60),
            dialog: Duration::from_secs(300),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ActiveSlotState {
    pub(crate) job_id: u64,
    pub(crate) label: String,
    pub(crate) started_at: Instant,
    pub(crate) timeout: Duration,
    pub(crate) cancel: CancellationToken,
}

#[derive(Debug, Clone)]
pub(crate) enum DialogTarget {
    RepoFolder { init_if_needed: bool },
    ScanFolder,
    CloneDestFolder,
    CloneSshKeyFile,
    WorktreeFolder,
    SparseCheckoutFolder,
    SavePatchFile,
    LoadPatchFile,
}

pub(crate) enum JobOutput {
    #[cfg_attr(not(feature = "demo"), allow(dead_code))]
    StartupReposDiscovered {
        repos: Vec<PathBuf>,
        error: Option<String>,
    },
    ScanReposDiscovered {
        parent: PathBuf,
        repos: Vec<PathBuf>,
    },
    SnapshotLoaded {
        repo: PathBuf,
        result: Result<(RepositorySnapshot, CommitGraphLayout), String>,
        command_records: Vec<GitCommandRecord>,
    },
    MutationCompleted {
        repo: PathBuf,
        action_label: String,
        ok_toast: String,
        op_result: Result<(), String>,
        snapshot_result: Option<Result<(RepositorySnapshot, CommitGraphLayout), String>>,
        command_records: Vec<GitCommandRecord>,
        post_hint: MutationPostHint,
        opened_repo: Option<PathBuf>,
        undo_record: Option<Box<cg_git::GitUndoRecord>>,
        is_undo_restore: bool,
        clear_undo_stack: bool,
    },
    WorkingDiffLoaded {
        path: String,
        staged: bool,
        diff: Result<(FileDiffDocument, Vec<SideBySideRow>, DiffPairMeta), String>,
        command_records: Vec<GitCommandRecord>,
    },
    IndexEditorLoaded {
        path: String,
        staged_buf: String,
        worktree_buf: String,
        command_records: Vec<GitCommandRecord>,
    },
    CommitDetailsLoaded {
        oid: String,
        #[allow(clippy::type_complexity)]
        result: Result<
            (
                String,
                Vec<CommitFileDelta>,
                Option<(String, FileDiffDocument, DiffPairMeta)>,
            ),
            String,
        >,
        command_records: Vec<GitCommandRecord>,
    },
    CommitFileDiffLoaded {
        oid: String,
        path: String,
        result: Result<(FileDiffDocument, DiffPairMeta), String>,
        command_records: Vec<GitCommandRecord>,
    },
    ConflictDocLoaded {
        doc: ThreeWayMergeDocument,
        command_records: Vec<GitCommandRecord>,
    },
    DeepGitLoaded {
        path: String,
        start_line: usize,
        end_line: usize,
        blame_res: Result<Vec<BlameLineEntry>, String>,
        origin_res: Result<Vec<DeepGitOriginStep>, String>,
        command_records: Vec<GitCommandRecord>,
    },
    RemoteGitCompleted {
        repo: PathBuf,
        mutates_history: bool,
        toast: String,
        is_error: bool,
        command_records: Vec<GitCommandRecord>,
        refreshed_account: Option<HostingAccount>,
    },
    AiCommitMessage {
        result: Result<String, String>,
        provider_label: String,
        model: String,
    },
    AiTestConnection {
        result: Result<String, String>,
        provider_label: String,
        model: String,
    },
    AiDiffExplained {
        file_path: String,
        for_hosting_pr: bool,
        result: Result<String, String>,
        provider_label: String,
        model: String,
    },
    AiConflictRegionResolved {
        conflict_id: usize,
        result: Result<String, String>,
        provider_label: String,
        model: String,
    },
    AiConflictDocumentResolved {
        result: Result<(ThreeWayMergeDocument, usize), String>,
        provider_label: String,
        model: String,
    },
    AiCommitExplained {
        oid: String,
        result: Result<String, String>,
    },
    HostingAccountVerified {
        account_idx: Option<usize>,
        verified: bool,
        username: String,
        status_message: String,
        refreshed_account: Option<HostingAccount>,
    },
    HostingOAuthCompleted {
        target_account_idx: Option<usize>,
        kind: HostingProviderKind,
        host_url: String,
        token: String,
        refresh_token: String,
        expires_at: Option<i64>,
        username: String,
        verified: bool,
        status_message: String,
    },
    HostingPullRequestsSynced {
        prs: Option<Vec<PullRequestItem>>,
        toast: String,
        is_error: bool,
        refreshed_account: Option<HostingAccount>,
    },
    HostingPrDetailsLoaded {
        pr_number: u64,
        commits: Result<Vec<PrCommitItem>, String>,
        files: Result<Vec<PrChangedFile>, String>,
        comments: Result<Vec<ReviewComment>, String>,
        ci_checks: Result<Vec<CiCheckRun>, String>,
        refreshed_account: Option<HostingAccount>,
    },
    HostingPrActionCompleted {
        pr_number: Option<u64>,
        created_pr: Option<PullRequestItem>,
        new_state: Option<PullRequestState>,
        toast: String,
        is_error: bool,
        trigger_resync: bool,
        trigger_reload_details: bool,
        refreshed_account: Option<HostingAccount>,
    },
    HostingPrReviewSubmitted {
        pr_number: u64,
        ok: bool,
        toast: String,
        refreshed_account: Option<HostingAccount>,
    },
    HostingPrCommentReplied {
        pr_number: u64,
        reply: Result<ReviewComment, String>,
        toast: String,
        refreshed_account: Option<HostingAccount>,
    },
    HostingCliTokenDetected {
        kind: HostingProviderKind,
        result: Option<(String, String)>,
    },
    CloneSshKeysDiscovered {
        keys: Vec<PathBuf>,
    },
    CloneProviderReposLoaded {
        repos: Vec<RemoteRepositoryItem>,
        status_message: String,
        is_error: bool,
        refreshed_account: Option<HostingAccount>,
    },
    CloneSshTestCompleted {
        ok: bool,
        status_message: String,
    },
    CloneRepositoriesCompleted {
        cloned_paths: Vec<PathBuf>,
        errors: Vec<String>,
        toast: String,
    },
    FileDialogCompleted {
        target: DialogTarget,
        path: Option<PathBuf>,
    },
    ReflogLoaded {
        repo: PathBuf,
        result: Result<Vec<cg_git::ReflogEntry>, String>,
        command_records: Vec<GitCommandRecord>,
    },
    InteractiveRebaseCommitsLoaded {
        repo: PathBuf,
        base_ref: String,
        result: Result<Vec<cg_git::CommitNode>, String>,
        command_records: Vec<GitCommandRecord>,
    },
    SlotTimedOut {
        slot: JobSlot,
        label: String,
        elapsed: Duration,
    },
    #[cfg(test)]
    TestCustomMarker {
        value: String,
    },
}

impl JobOutput {
    pub(crate) fn take_salvaged_oauth_account(&mut self) -> Option<HostingAccount> {
        match self {
            Self::RemoteGitCompleted {
                refreshed_account, ..
            }
            | Self::HostingAccountVerified {
                refreshed_account, ..
            }
            | Self::HostingPullRequestsSynced {
                refreshed_account, ..
            }
            | Self::HostingPrDetailsLoaded {
                refreshed_account, ..
            }
            | Self::HostingPrActionCompleted {
                refreshed_account, ..
            }
            | Self::HostingPrReviewSubmitted {
                refreshed_account, ..
            }
            | Self::HostingPrCommentReplied {
                refreshed_account, ..
            }
            | Self::CloneProviderReposLoaded {
                refreshed_account, ..
            } => refreshed_account.take(),
            _ => None,
        }
    }
}

pub(crate) struct JobEnvelope {
    pub(crate) job_id: u64,
    pub(crate) slot: JobSlot,
    pub(crate) scope: JobScope,
    pub(crate) cancel: CancellationToken,
    pub(crate) output: JobOutput,
}

/// Multi-slot non-blocking `JobScheduler` with monotonic `job_id`, `repo_generation`,
/// cooperative `CancellationToken`, configurable timeouts, latest-wins stale-result discarding,
/// and a serialized local Git mutation actor.
pub(crate) struct JobScheduler {
    pub(crate) next_job_id: AtomicU64,
    pub(crate) repo_generation: u64,
    pub(crate) last_mutation_completed_id: u64,
    pub(crate) log_max_commits: usize,
    pub(crate) lang: cg_core::AppLanguage,
    pub(crate) slots: [Option<ActiveSlotState>; JobSlot::COUNT],
    pub(crate) active_slot_is_repo_scoped: [bool; JobSlot::COUNT],
    pub(crate) ai_commit_expected_gen: Option<u64>,
    pub(crate) ai_commit_expected_draft: Option<String>,
    pub(crate) ai_conflict_expected_target: Option<(u64, String)>,
    salvaged_accounts: Vec<HostingAccount>,
    pub(crate) tx: mpsc::Sender<JobEnvelope>,
    rx: mpsc::Receiver<JobEnvelope>,
    pub(crate) mutation_tx: Option<mpsc::Sender<LocalMutationTask>>,
    mutation_worker: Option<JoinHandle<()>>,
    pub(crate) fs_suppress_handle: Arc<AtomicU64>,
    pub(crate) timeouts: JobTimeouts,
}

impl JobScheduler {
    pub(crate) fn new(fs_suppress_handle: Arc<AtomicU64>) -> Self {
        Self::with_timeouts(fs_suppress_handle, JobTimeouts::default())
    }

    pub(crate) fn with_timeouts(
        fs_suppress_handle: Arc<AtomicU64>,
        timeouts: JobTimeouts,
    ) -> Self {
        let (tx, rx) = mpsc::channel::<JobEnvelope>();
        let (mut_tx, mut_rx) = mpsc::channel::<LocalMutationTask>();
        let mutation_worker =
            spawn_mutation_actor(tx.clone(), mut_rx, Arc::clone(&fs_suppress_handle));

        Self {
            next_job_id: AtomicU64::new(1),
            repo_generation: 1,
            last_mutation_completed_id: 0,
            log_max_commits: 300,
            lang: cg_core::AppLanguage::English,
            slots: std::array::from_fn(|_| None),
            active_slot_is_repo_scoped: [false; JobSlot::COUNT],
            ai_commit_expected_gen: None,
            ai_commit_expected_draft: None,
            ai_conflict_expected_target: None,
            salvaged_accounts: Vec::new(),
            tx,
            rx,
            mutation_tx: Some(mut_tx),
            mutation_worker,
            fs_suppress_handle,
            timeouts,
        }
    }

    pub(crate) fn take_salvaged_accounts(&mut self) -> Vec<HostingAccount> {
        std::mem::take(&mut self.salvaged_accounts)
    }

    #[cfg(test)]
    pub(crate) fn repo_generation(&self) -> u64 {
        self.repo_generation
    }

    pub(crate) fn is_ai_commit_stale(&self) -> bool {
        self.ai_commit_expected_gen
            .is_some_and(|g| g != self.repo_generation)
    }

    pub(crate) fn is_ai_conflict_stale(&self, current_file: &str) -> bool {
        self.ai_conflict_expected_target
            .as_ref()
            .is_some_and(|(g, expected_path)| {
                *g != self.repo_generation
                    || (!current_file.is_empty() && expected_path != current_file)
            })
    }

    pub(crate) fn advance_repo_generation(&mut self) -> u64 {
        self.repo_generation = self.repo_generation.wrapping_add(1);
        self.log_max_commits = 300;
        self.ai_commit_expected_draft = None;
        for slot in [
            JobSlot::RepoRefresh,
            JobSlot::FileDiff,
            JobSlot::CommitDetails,
            JobSlot::CommitFileDiff,
            JobSlot::ConflictDoc,
            JobSlot::DeepGit,
            JobSlot::RemoteOp,
            JobSlot::IndexEditor,
            JobSlot::Reflog,
            JobSlot::InteractiveRebasePrep,
        ] {
            if let Some(active) = self.slots[slot.index()].take() {
                active.cancel.cancel();
            }
            self.active_slot_is_repo_scoped[slot.index()] = false;
        }
        for slot in [JobSlot::AiOp, JobSlot::HostingSync] {
            if self.active_slot_is_repo_scoped[slot.index()] {
                if let Some(active) = self.slots[slot.index()].take() {
                    active.cancel.cancel();
                }
                self.active_slot_is_repo_scoped[slot.index()] = false;
            }
        }
        self.repo_generation
    }

    pub(crate) fn is_slot_busy(&self, slot: JobSlot) -> bool {
        self.slots[slot.index()].is_some()
    }

    pub(crate) fn is_ai_busy(&self) -> bool {
        self.is_slot_busy(JobSlot::AiOp)
    }

    pub(crate) fn is_hosting_busy(&self) -> bool {
        self.is_slot_busy(JobSlot::HostingSync)
    }

    pub(crate) fn is_clone_busy(&self) -> bool {
        self.is_slot_busy(JobSlot::CloneOp)
    }

    pub(crate) fn is_remote_busy(&self) -> bool {
        self.is_slot_busy(JobSlot::RemoteOp)
    }

    pub(crate) fn is_conflict_doc_busy(&self) -> bool {
        self.is_slot_busy(JobSlot::ConflictDoc)
    }

    pub(crate) fn is_dialog_open(&self) -> bool {
        self.is_slot_busy(JobSlot::FsDialog)
    }

    pub(crate) fn active_summary(&self) -> Option<String> {
        let mut labels = Vec::new();
        for active in self.slots.iter().flatten() {
            labels.push(active.label.as_str());
        }
        if labels.is_empty() {
            None
        } else {
            Some(labels.join(" • "))
        }
    }

    pub(crate) fn cancel_slot(&mut self, slot: JobSlot) {
        if let Some(active) = self.slots[slot.index()].take() {
            active.cancel.cancel();
        }
        self.active_slot_is_repo_scoped[slot.index()] = false;
    }

    pub(crate) fn alloc_slot(
        &mut self,
        slot: JobSlot,
        label: impl Into<String>,
        timeout: Duration,
    ) -> (u64, CancellationToken) {
        if let Some(prev) = self.slots[slot.index()].take() {
            prev.cancel.cancel();
        }
        self.active_slot_is_repo_scoped[slot.index()] = false;
        let job_id = self.next_job_id.fetch_add(1, Ordering::Relaxed);
        let cancel = CancellationToken::new();
        self.slots[slot.index()] = Some(ActiveSlotState {
            job_id,
            label: label.into(),
            started_at: Instant::now(),
            timeout,
            cancel: cancel.clone(),
        });
        (job_id, cancel)
    }

    pub(crate) fn dispatch_file_dialog(
        &mut self,
        ctx: &egui::Context,
        target: DialogTarget,
        future: impl Future<Output = Option<rfd::FileHandle>> + Send + 'static,
    ) -> Option<u64> {
        if self.is_slot_busy(JobSlot::FsDialog) {
            return None;
        }
        let tr = cg_core::I18n::for_lang(self.lang);
        let (job_id, cancel) = self.alloc_slot(
            JobSlot::FsDialog,
            tr.job_waiting_file_dialog,
            self.timeouts.dialog,
        );
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let handle = pollster::block_on(future);
            let path = handle.map(|h| h.path().to_path_buf());
            let _ = tx.send(JobEnvelope {
                job_id,
                slot: JobSlot::FsDialog,
                scope: JobScope::Global,
                cancel,
                output: JobOutput::FileDialogCompleted { target, path },
            });
            ctx.request_repaint();
        });
        Some(job_id)
    }

    /// Drain completed results, enforce timeouts, and discard stale/cancelled outputs.
    pub(crate) fn poll(&mut self, ctx: &egui::Context) -> Vec<JobOutput> {
        let mut ready = Vec::new();

        for idx in 0..JobSlot::COUNT {
            if let Some(active) = &self.slots[idx]
                && active.started_at.elapsed() > active.timeout
            {
                let timed_out = self.slots[idx].take().expect("checked");
                self.active_slot_is_repo_scoped[idx] = false;
                timed_out.cancel.cancel();
                ready.push(JobOutput::SlotTimedOut {
                    slot: slot_from_index(idx),
                    label: timed_out.label,
                    elapsed: timed_out.started_at.elapsed(),
                });
            }
        }

        while let Ok(mut env) = self.rx.try_recv() {
            let s_idx = env.slot.index();
            let matches_active = self.slots[s_idx]
                .as_ref()
                .is_some_and(|a| a.job_id == env.job_id);
            if matches_active {
                self.slots[s_idx] = None;
                self.active_slot_is_repo_scoped[s_idx] = false;
            }

            let stale_gen = matches!(
                env.scope,
                JobScope::RepoScoped(gen_id) if gen_id != self.repo_generation
            );
            let stale_replaceable = env.slot.is_replaceable()
                && !matches_active
                && !matches!(env.output, JobOutput::MutationCompleted { .. });
            if stale_gen || env.cancel.is_cancelled() || stale_replaceable {
                if let Some(acct) = env.output.take_salvaged_oauth_account() {
                    self.salvaged_accounts.push(acct);
                }
                continue;
            }

            if matches!(env.output, JobOutput::MutationCompleted { .. }) {
                self.last_mutation_completed_id =
                    self.last_mutation_completed_id.max(env.job_id);
            } else if matches!(env.output, JobOutput::SnapshotLoaded { .. })
                && env.job_id < self.last_mutation_completed_id
            {
                continue;
            }

            ready.push(env.output);
        }

        if self.slots.iter().any(|s| s.is_some()) {
            ctx.request_repaint_after(Duration::from_millis(100));
        }

        ready
    }
}

impl Drop for JobScheduler {
    fn drop(&mut self) {
        for slot in &mut self.slots {
            if let Some(active) = slot.take() {
                active.cancel.cancel();
            }
        }
        self.mutation_tx.take();
        if let Some(handle) = self.mutation_worker.take() {
            let _ = handle.join();
        }
    }
}

fn slot_from_index(idx: usize) -> JobSlot {
    match idx {
        0 => JobSlot::RepoRefresh,
        1 => JobSlot::FileDiff,
        2 => JobSlot::CommitDetails,
        3 => JobSlot::ConflictDoc,
        4 => JobSlot::DeepGit,
        5 => JobSlot::RemoteOp,
        6 => JobSlot::CloneOp,
        7 => JobSlot::AiOp,
        8 => JobSlot::HostingSync,
        9 => JobSlot::FsDialog,
        10 => JobSlot::IndexEditor,
        11 => JobSlot::Reflog,
        12 => JobSlot::InteractiveRebasePrep,
        13 => JobSlot::RepoDiscover,
        _ => JobSlot::CommitFileDiff,
    }
}
