use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use cg_git::{CloneAuth, GitEngine, RepoQuickStatus};
use eframe::egui;

use super::auto_fetch::{
    AutoFetchManager, AutoFetchOutcome, BulkFetchOutcome, resolve_repo_bulk_fetch_auth,
};
use crate::app::CleverGitApp;
use crate::worker::JobSlot;

#[test]
fn auto_fetch_manager_initial_state_and_silent_error_drain() {
    let mut mgr = AutoFetchManager::new();
    assert!(!mgr.is_fetching() && !mgr.is_bulk_fetching());
    assert!(mgr.last_success_label().is_none() && mgr.last_error().is_none());
    assert!(mgr.drain_completed().is_empty());

    mgr.in_flight = true;
    mgr.tx
        .send(AutoFetchOutcome {
            repo: PathBuf::from("/tmp/repo"),
            result: Err("network unreachable".to_string()),
            command_records: Vec::new(),
            refreshed_account: None,
        })
        .expect("send");
    let drained = mgr.drain_completed();
    assert_eq!(drained.len(), 1);
    assert!(!mgr.is_fetching());
    assert_eq!(mgr.last_error(), Some("network unreachable"));
    assert!(mgr.last_success_label().is_none());

    mgr.tx
        .send(AutoFetchOutcome {
            repo: PathBuf::from("/tmp/repo"),
            result: Ok("fetched".to_string()),
            command_records: Vec::new(),
            refreshed_account: None,
        })
        .expect("send");
    let drained_ok = mgr.drain_completed();
    assert_eq!(drained_ok.len(), 1);
    assert!(mgr.last_error().is_none() && mgr.last_success_label().is_some());
}

#[test]
fn wedged_in_flight_and_bulk_channels_reset_after_90s_timeout() {
    let mut mgr = AutoFetchManager::new();
    let old_tx = mgr.tx.clone();
    mgr.in_flight = true;
    mgr.in_flight_started_at = Some(Instant::now() - Duration::from_secs(95));

    let old_bulk_tx = mgr.bulk_tx.clone();
    mgr.bulk_in_flight = true;
    mgr.bulk_started_at = Some(Instant::now() - Duration::from_secs(95));

    assert!(mgr.drain_completed().is_empty());
    assert!(mgr.drain_bulk_completed().is_empty());
    assert!(!mgr.is_fetching());
    assert!(!mgr.is_bulk_fetching());
    assert!(
        old_tx
            .send(AutoFetchOutcome {
                repo: PathBuf::from("/tmp/repo"),
                result: Ok("late".to_string()),
                command_records: Vec::new(),
                refreshed_account: None,
            })
            .is_err(),
        "wedged sender must be disconnected from reset receiver"
    );
    assert!(
        old_bulk_tx
            .send(BulkFetchOutcome {
                repos_total: 1,
                succeeded: 1,
                failed: Vec::new(),
                statuses: HashMap::new(),
                command_records: Vec::new(),
                scope_label: "All".to_string(),
                refreshed_accounts: Vec::new(),
            })
            .is_err()
    );
}

#[test]
fn poll_auto_fetch_skips_when_disabled_or_no_remotes_without_toast_error() {
    let cfg = cg_core::WorkspaceConfig {
        auto_fetch_enabled: false,
        ..Default::default()
    };
    let mut app = CleverGitApp::new_for_test(cfg);
    let ctx = egui::Context::default();
    app.poll_auto_fetch(&ctx);
    assert!(!app.auto_fetch.is_fetching());
    assert!(!app.modals.toast_is_error);

    app.config.auto_fetch_enabled = true;
    app.poll_auto_fetch(&ctx);
    assert!(!app.auto_fetch.is_fetching());
    assert!(!app.modals.toast_is_error);
}

#[test]
fn spawn_error_resets_in_flight_and_records_last_error() {
    let mut mgr = AutoFetchManager::new();
    mgr.in_flight = true;
    mgr.apply_spawn_result(Err(std::io::Error::other("EAGAIN")));
    assert!(!mgr.is_fetching());
    assert_eq!(mgr.last_error(), Some("EAGAIN"));
}

#[test]
fn bulk_fetch_outcome_merges_statuses_and_formats_toast() {
    let mut app = CleverGitApp::new_for_test(cg_core::WorkspaceConfig::default());
    let repo_a = PathBuf::from("/tmp/bulk-a");
    let repo_b = PathBuf::from("/tmp/bulk-b");
    let mut statuses = HashMap::new();
    statuses.insert(
        repo_a.clone(),
        RepoQuickStatus {
            head_branch: "main".to_string(),
            dirty_count: 3,
            ahead: 1,
            behind: 0,
            is_missing: false,
        },
    );
    statuses.insert(
        repo_b.clone(),
        RepoQuickStatus {
            head_branch: String::new(),
            dirty_count: 0,
            ahead: 0,
            behind: 0,
            is_missing: true,
        },
    );
    app.auto_fetch.bulk_in_flight = true;
    app.auto_fetch
        .bulk_tx
        .send(BulkFetchOutcome {
            repos_total: 2,
            succeeded: 1,
            failed: vec![(repo_b.clone(), "missing".to_string())],
            statuses,
            command_records: Vec::new(),
            scope_label: "Backend".to_string(),
            refreshed_accounts: Vec::new(),
        })
        .expect("send bulk");

    let ctx = egui::Context::default();
    app.poll_auto_fetch(&ctx);
    assert!(!app.auto_fetch.is_bulk_fetching());
    assert!(app.modals.toast_is_error);
    assert!(app.modals.status_toast.contains("Backend"));
    assert!(app.modals.status_toast.contains("(1/2)"));
    assert_eq!(
        app.auto_fetch.repo_statuses.get(&repo_a).map(|s| s.dirty_count),
        Some(3)
    );
    assert_eq!(
        app.auto_fetch.repo_statuses.get(&repo_b).map(|s| s.is_missing),
        Some(true)
    );
}

#[test]
fn bulk_fetch_resolves_auth_per_repo_origin_host_without_cross_host_leak() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let make_repo = |name: &str, origin_url: &str| -> PathBuf {
        let p = tmp.path().join(name);
        std::fs::create_dir_all(&p).expect("mkdir");
        let st_init = std::process::Command::new("git")
            .current_dir(&p)
            .args(["init", "-q"])
            .status()
            .expect("git init");
        assert!(st_init.success());
        let st_rem = std::process::Command::new("git")
            .current_dir(&p)
            .args(["remote", "add", "origin", origin_url])
            .status()
            .expect("git remote add");
        assert!(st_rem.success());
        p
    };

    let repo_gh = make_repo("repo-gh", "https://github.com/org/a.git");
    let repo_gl = make_repo("repo-gl", "https://gitlab.com/org/b.git");
    let repo_other = make_repo("repo-other", "https://git.thirdparty.example/org/c.git");
    let repo_ssh = make_repo("repo-ssh", "git@github.com:org/d.git");

    let accounts = vec![
        cg_core::HostingAccount {
            kind: cg_core::HostingProviderKind::GitHub,
            host_url: "https://github.com".to_string(),
            username: "octo".to_string(),
            token: "gh-secret".to_string(),
            use_for_git_https: true,
            ..Default::default()
        },
        cg_core::HostingAccount {
            kind: cg_core::HostingProviderKind::GitLab,
            host_url: "https://gitlab.com".to_string(),
            username: "tanuki".to_string(),
            token: "gl-secret".to_string(),
            use_for_git_https: true,
            ..Default::default()
        },
    ];

    let engine = GitEngine::new();
    match resolve_repo_bulk_fetch_auth(&engine, &repo_gh, &accounts) {
        Some(CloneAuth::StoredToken { kind, token, .. }) => {
            assert_eq!(kind, cg_core::HostingProviderKind::GitHub);
            assert_eq!(token, "gh-secret");
        }
        other => panic!("expected GitHub StoredToken, got {other:?}"),
    }
    match resolve_repo_bulk_fetch_auth(&engine, &repo_gl, &accounts) {
        Some(CloneAuth::StoredToken { kind, token, .. }) => {
            assert_eq!(kind, cg_core::HostingProviderKind::GitLab);
            assert_eq!(token, "gl-secret");
        }
        other => panic!("expected GitLab StoredToken, got {other:?}"),
    }
    assert!(
        resolve_repo_bulk_fetch_auth(&engine, &repo_other, &accounts).is_none(),
        "third-party host must not receive GitHub/GitLab credentials"
    );
    assert!(
        resolve_repo_bulk_fetch_auth(&engine, &repo_ssh, &accounts).is_none(),
        "SSH remote must not receive HTTPS StoredToken"
    );
}

#[cfg(unix)]
#[test]
fn bulk_fetch_refreshes_canonical_active_repo_through_symlink() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let real_repo = tmp.path().join("real-repo");
    std::fs::create_dir_all(&real_repo).expect("mkdir");
    let st_init = std::process::Command::new("git")
        .current_dir(&real_repo)
        .args(["init", "-q"])
        .status()
        .expect("git init");
    assert!(st_init.success());

    let symlink_repo = tmp.path().join("link-repo");
    std::os::unix::fs::symlink(&real_repo, &symlink_repo).expect("symlink");
    let canonical_repo = real_repo.canonicalize().expect("canonicalize");

    let cfg = cg_core::WorkspaceConfig {
        active_repo_path: Some(symlink_repo),
        auto_fetch_enabled: false,
        ..Default::default()
    };
    let mut app = CleverGitApp::new_for_test(cfg);
    let mut statuses = HashMap::new();
    statuses.insert(
        canonical_repo,
        RepoQuickStatus {
            head_branch: "main".to_string(),
            dirty_count: 1,
            ahead: 0,
            behind: 0,
            is_missing: false,
        },
    );
    app.auto_fetch.bulk_in_flight = true;
    app.auto_fetch
        .bulk_tx
        .send(BulkFetchOutcome {
            repos_total: 1,
            succeeded: 1,
            failed: Vec::new(),
            statuses,
            command_records: Vec::new(),
            scope_label: "Work".to_string(),
            refreshed_accounts: Vec::new(),
        })
        .expect("send bulk");

    let ctx = egui::Context::default();
    app.poll_auto_fetch(&ctx);
    assert!(
        app.jobs.is_slot_busy(JobSlot::RepoRefresh),
        "bulk fetch keyed by canonical repo path must refresh symlinked active_repo_path"
    );
}
