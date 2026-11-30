use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

use eframe::egui;

use super::scheduler::{
    CancellationToken, JobEnvelope, JobOutput, JobScheduler, JobScope, JobSlot,
};

impl JobScheduler {
    pub(crate) fn dispatch_test_job<F>(
        &mut self,
        ctx: &egui::Context,
        slot: JobSlot,
        scope_repo: bool,
        label: impl Into<String>,
        timeout: Duration,
        work: F,
    ) -> u64
    where
        F: FnOnce(CancellationToken) -> Option<String> + Send + 'static,
    {
        let scope = if scope_repo {
            JobScope::RepoScoped(self.repo_generation)
        } else {
            JobScope::Global
        };
        let (job_id, cancel) = self.alloc_slot(slot, label, timeout);
        self.active_slot_is_repo_scoped[slot.index()] = scope_repo;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let cancel_worker = cancel.clone();
        std::thread::spawn(move || {
            if let Some(value) = work(cancel_worker) {
                let _ = tx.send(JobEnvelope {
                    job_id,
                    slot,
                    scope,
                    cancel,
                    output: JobOutput::TestCustomMarker { value },
                });
                ctx.request_repaint();
            }
        });
        job_id
    }

    pub(crate) fn push_test_output(&mut self, slot: JobSlot, output: JobOutput) {
        let (job_id, cancel) = self.alloc_slot(slot, "test", Duration::from_secs(5));
        let _ = self.tx.send(JobEnvelope {
            job_id,
            slot,
            scope: JobScope::Global,
            cancel,
            output,
        });
    }
}

#[test]
fn test_job_scheduler_repo_generation_cancels_stale_and_drops_output() {
    let suppress = Arc::new(AtomicU64::new(0));
    let mut sched = JobScheduler::new(suppress);
    let ctx = egui::Context::default();
    let initial_gen = sched.repo_generation();

    sched.dispatch_test_job(
        &ctx,
        JobSlot::FileDiff,
        true,
        "diff-stale",
        Duration::from_secs(5),
        |_cancel| {
            std::thread::sleep(Duration::from_millis(25));
            Some("stale-result".to_string())
        },
    );
    assert!(sched.is_slot_busy(JobSlot::FileDiff));

    let next_gen = sched.advance_repo_generation();
    assert_eq!(next_gen, initial_gen + 1);
    assert_eq!(sched.repo_generation(), next_gen);
    assert!(!sched.is_slot_busy(JobSlot::FileDiff));

    std::thread::sleep(Duration::from_millis(50));
    let outputs = sched.poll(&ctx);
    assert!(
        outputs.is_empty(),
        "stale repo-scoped output must be dropped after generation change"
    );

    sched.dispatch_test_job(
        &ctx,
        JobSlot::FileDiff,
        true,
        "diff-fresh",
        Duration::from_secs(5),
        |_cancel| Some("fresh-result".to_string()),
    );
    let mut got_fresh = false;
    for _ in 0..40 {
        for out in sched.poll(&ctx) {
            if let JobOutput::TestCustomMarker { value } = out
                && value == "fresh-result"
            {
                got_fresh = true;
            }
        }
        if got_fresh {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(got_fresh, "fresh-generation job output should be delivered");
}

#[test]
fn test_job_scheduler_slot_timeout_emits_slot_timed_out() {
    let suppress = Arc::new(AtomicU64::new(0));
    let mut sched = JobScheduler::new(suppress);
    let ctx = egui::Context::default();

    sched.dispatch_test_job(
        &ctx,
        JobSlot::AiOp,
        false,
        "ai-slow",
        Duration::from_millis(5),
        |cancel| {
            std::thread::sleep(Duration::from_millis(40));
            if cancel.is_cancelled() {
                None
            } else {
                Some("late-ai".to_string())
            }
        },
    );
    assert!(sched.is_slot_busy(JobSlot::AiOp));

    std::thread::sleep(Duration::from_millis(20));
    let outputs = sched.poll(&ctx);
    assert!(!sched.is_slot_busy(JobSlot::AiOp));
    assert!(
        outputs.iter().any(|out| matches!(
            out,
            JobOutput::SlotTimedOut {
                slot: JobSlot::AiOp,
                label,
                ..
            } if label == "ai-slow"
        )),
        "expected JobOutput::SlotTimedOut for JobSlot::AiOp"
    );
}

#[test]
fn test_job_slot_scope_and_cancel_slot() {
    assert!(JobSlot::RepoRefresh.is_repo_scoped());
    assert!(JobSlot::FileDiff.is_repo_scoped());
    assert!(JobSlot::CommitDetails.is_repo_scoped());
    assert!(JobSlot::ConflictDoc.is_repo_scoped());
    assert!(JobSlot::DeepGit.is_repo_scoped());
    assert!(JobSlot::IndexEditor.is_repo_scoped());
    assert!(JobSlot::IndexEditor.is_replaceable());
    assert!(!JobSlot::RemoteOp.is_repo_scoped());
    assert!(!JobSlot::CloneOp.is_repo_scoped());
    assert!(!JobSlot::AiOp.is_repo_scoped());
    assert!(!JobSlot::HostingSync.is_repo_scoped());
    assert!(!JobSlot::FsDialog.is_repo_scoped());

    let suppress = Arc::new(AtomicU64::new(0));
    let mut sched = JobScheduler::new(suppress);
    let ctx = egui::Context::default();
    sched.dispatch_test_job(
        &ctx,
        JobSlot::HostingSync,
        false,
        "hosting-cancel",
        Duration::from_secs(5),
        |_cancel| {
            std::thread::sleep(Duration::from_millis(25));
            Some("should-be-cancelled".to_string())
        },
    );
    assert!(sched.is_hosting_busy());
    sched.cancel_slot(JobSlot::HostingSync);
    assert!(!sched.is_hosting_busy());

    std::thread::sleep(Duration::from_millis(45));
    let outputs = sched.poll(&ctx);
    assert!(outputs.is_empty());
}

#[test]
fn test_job_slot_m4_reflog_and_irebase_scope_and_reset() {
    assert_eq!(JobSlot::COUNT, 15);
    assert!(JobSlot::Reflog.is_repo_scoped());
    assert!(JobSlot::Reflog.is_replaceable());
    assert!(JobSlot::InteractiveRebasePrep.is_repo_scoped());
    assert!(JobSlot::InteractiveRebasePrep.is_replaceable());
    assert!(JobSlot::CommitFileDiff.is_repo_scoped());
    assert!(JobSlot::CommitFileDiff.is_replaceable());
    assert!(!JobSlot::RepoDiscover.is_repo_scoped());
    assert!(JobSlot::RepoDiscover.is_replaceable());

    let suppress = Arc::new(AtomicU64::new(0));
    let mut sched = JobScheduler::new(suppress);
    sched.log_max_commits = 2000;
    let ctx = egui::Context::default();
    sched.dispatch_test_job(
        &ctx,
        JobSlot::Reflog,
        true,
        "reflog-cancel",
        Duration::from_secs(5),
        |_cancel| Some("stale".to_string()),
    );
    assert!(sched.is_slot_busy(JobSlot::Reflog));
    sched.advance_repo_generation();
    assert!(!sched.is_slot_busy(JobSlot::Reflog));
    assert_eq!(sched.log_max_commits, 300);
}

#[test]
fn test_open_dropped_repo_validates_git_repo_and_rejects_non_repo() {
    let mut engine = cg_git::GitEngine::new();
    let plain_dir = tempfile::TempDir::new().expect("tempdir");
    let (_, err_res, opened_none) = crate::worker::git_ops::execute_local_git_op(
        &mut engine,
        &crate::worker::LocalGitOp::OpenDroppedRepo {
            path: plain_dir.path().to_path_buf(),
        },
        &cg_core::I18N_EN,
    );
    assert!(err_res.is_err());
    assert!(opened_none.is_none());
    assert!(!plain_dir.path().join(".git").exists());

    let git_dir = tempfile::TempDir::new().expect("git tempdir");
    engine
        .run_git(git_dir.path(), &["init", "-b", "main"])
        .expect("init");
    let nested = git_dir.path().join("sub");
    std::fs::create_dir_all(&nested).expect("mkdir");
    let (_, ok_res, opened_some) = crate::worker::git_ops::execute_local_git_op(
        &mut engine,
        &crate::worker::LocalGitOp::OpenDroppedRepo { path: nested },
        &cg_core::I18N_EN,
    );
    assert!(ok_res.is_ok(), "{ok_res:?}");
    assert_eq!(
        opened_some.map(|p| p.canonicalize().unwrap()),
        Some(git_dir.path().canonicalize().unwrap())
    );
}

#[test]
fn test_open_dropped_repo_handles_git_dir_and_rejects_bare_repo() {
    let mut engine = cg_git::GitEngine::new();
    let git_dir = tempfile::TempDir::new().expect("git tempdir");
    engine
        .run_git(git_dir.path(), &["init", "-b", "main"])
        .expect("init");
    let canonical_root = git_dir.path().canonicalize().unwrap();

    // 1. Dropping .git opens the worktree root
    let (_, dot_git_res, dot_git_opened) = crate::worker::git_ops::execute_local_git_op(
        &mut engine,
        &crate::worker::LocalGitOp::OpenDroppedRepo {
            path: git_dir.path().join(".git"),
        },
        &cg_core::I18N_EN,
    );
    assert!(dot_git_res.is_ok(), "{dot_git_res:?}");
    assert_eq!(
        dot_git_opened.map(|p| p.canonicalize().unwrap()),
        Some(canonical_root.clone())
    );

    // 2. Dropping .git/objects also opens the worktree root
    let objects_dir = git_dir.path().join(".git").join("objects");
    assert!(objects_dir.is_dir());
    let (_, objects_res, objects_opened) = crate::worker::git_ops::execute_local_git_op(
        &mut engine,
        &crate::worker::LocalGitOp::OpenDroppedRepo { path: objects_dir },
        &cg_core::I18N_EN,
    );
    assert!(objects_res.is_ok(), "{objects_res:?}");
    assert_eq!(
        objects_opened.map(|p| p.canonicalize().unwrap()),
        Some(canonical_root)
    );

    // 3. Dropping a bare repo is rejected cleanly
    let bare_dir = tempfile::TempDir::new().expect("bare tempdir");
    engine
        .run_git(bare_dir.path(), &["init", "--bare", "-b", "main"])
        .expect("init bare");
    let (_, bare_res, bare_opened) = crate::worker::git_ops::execute_local_git_op(
        &mut engine,
        &crate::worker::LocalGitOp::OpenDroppedRepo {
            path: bare_dir.path().to_path_buf(),
        },
        &cg_core::I18N_EN,
    );
    assert!(bare_res.is_err());
    assert!(bare_opened.is_none());

    // 4. Dropping a fake empty .git directory inside a plain folder is rejected cleanly
    let fake_dir = tempfile::TempDir::new().expect("fake tempdir");
    let fake_dot_git = fake_dir.path().join(".git");
    std::fs::create_dir_all(&fake_dot_git).expect("mkdir fake .git");
    let (_, fake_res, fake_opened) = crate::worker::git_ops::execute_local_git_op(
        &mut engine,
        &crate::worker::LocalGitOp::OpenDroppedRepo { path: fake_dot_git },
        &cg_core::I18N_EN,
    );
    assert!(fake_res.is_err());
    assert!(fake_opened.is_none());
}

#[test]
fn test_job_scheduler_salvages_rotated_oauth_account_on_stale_generation() {
    let suppress = Arc::new(AtomicU64::new(0));
    let mut sched = JobScheduler::new(suppress);
    let ctx = egui::Context::default();
    let stale_gen = sched.repo_generation();
    let (job_id, cancel) = sched.alloc_slot(JobSlot::RemoteOp, "push", Duration::from_secs(5));
    sched.advance_repo_generation();

    let mut rotated = cg_core::HostingAccount {
        username: "octocat".to_string(),
        token: "rotated_access_token_xyz".to_string(),
        ..Default::default()
    };
    rotated.ensure_account_id();

    let _ = sched.tx.send(JobEnvelope {
        job_id,
        slot: JobSlot::RemoteOp,
        scope: JobScope::RepoScoped(stale_gen),
        cancel,
        output: JobOutput::RemoteGitCompleted {
            repo: std::path::PathBuf::from("/tmp/repo-a"),
            mutates_history: false,
            toast: "ok".to_string(),
            is_error: false,
            command_records: Vec::new(),
            refreshed_account: Some(rotated.clone()),
        },
    });

    let outputs = sched.poll(&ctx);
    assert!(outputs.is_empty(), "stale envelope must not reach UI dispatch");
    let salvaged = sched.take_salvaged_accounts();
    assert_eq!(salvaged.len(), 1);
    assert_eq!(salvaged[0].token, "rotated_access_token_xyz");
    assert!(sched.take_salvaged_accounts().is_empty());
}

#[test]
fn test_job_scheduler_discards_snapshot_older_than_completed_mutation() {
    let suppress = Arc::new(AtomicU64::new(0));
    let mut sched = JobScheduler::new(suppress);
    let ctx = egui::Context::default();
    let cur_gen = sched.repo_generation();

    let (refresh_id, refresh_cancel) =
        sched.alloc_slot(JobSlot::RepoRefresh, "refresh-old", Duration::from_secs(5));
    let (mut_id, mut_cancel) =
        sched.alloc_slot(JobSlot::RepoRefresh, "commit-mut", Duration::from_secs(5));
    assert!(refresh_id < mut_id);

    // Mutation completes first; older pre-mutation refresh arrives slightly later.
    let _ = sched.tx.send(JobEnvelope {
        job_id: mut_id,
        slot: JobSlot::RepoRefresh,
        scope: JobScope::RepoScoped(cur_gen),
        cancel: mut_cancel,
        output: JobOutput::MutationCompleted {
            repo: std::path::PathBuf::from("/tmp/repo"),
            action_label: "Commit".to_string(),
            ok_toast: "Committed".to_string(),
            op_result: Ok(()),
            snapshot_result: None,
            command_records: Vec::new(),
            post_hint: crate::worker::MutationPostHint::None,
            opened_repo: None,
            undo_record: None,
            is_undo_restore: false,
            clear_undo_stack: false,
        },
    });
    let _ = sched.tx.send(JobEnvelope {
        job_id: refresh_id,
        slot: JobSlot::RepoRefresh,
        scope: JobScope::Global,
        cancel: CancellationToken::new(),
        output: JobOutput::SnapshotLoaded {
            repo: std::path::PathBuf::from("/tmp/repo"),
            result: Err("stale-pre-mutation-snapshot".to_string()),
            command_records: Vec::new(),
        },
    });
    let _ = refresh_cancel;

    let outputs = sched.poll(&ctx);
    assert_eq!(outputs.len(), 1);
    assert!(matches!(outputs[0], JobOutput::MutationCompleted { .. }));
}
