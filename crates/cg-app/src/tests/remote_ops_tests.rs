use std::path::{Path, PathBuf};

use cg_core::WorkspaceConfig;
use cg_git::GitEngine;

use crate::app::CleverGitApp;
use crate::state::PendingConfirmAction;

fn init_bare_and_local_repo() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let bare = dir.path().join("remote.git");
    let local = dir.path().join("local");
    std::fs::create_dir_all(&bare).expect("create bare dir");
    std::fs::create_dir_all(&local).expect("create local dir");

    let mut engine = GitEngine::new();
    engine
        .run_git(&bare, &["init", "--bare", "-b", "main"])
        .expect("init bare");
    engine
        .run_git(&local, &["init", "-b", "main"])
        .expect("init local");
    engine
        .run_git(&local, &["config", "user.name", "Tester"])
        .expect("config name");
    engine
        .run_git(&local, &["config", "user.email", "tester@example.com"])
        .expect("config email");
    engine
        .run_git(
            &local,
            &["remote", "add", "origin", bare.to_string_lossy().as_ref()],
        )
        .expect("add origin");

    std::fs::write(local.join("README.md"), "initial\n").expect("write readme");
    engine.run_git(&local, &["add", "README.md"]).expect("add");
    engine
        .commit(&local, "initial commit", false, false, false)
        .expect("commit");
    engine
        .run_git(&local, &["push", "-u", "origin", "main"])
        .expect("initial push");

    (dir, bare, local)
}

fn clone_peer_repo(parent: &Path, bare: &Path, name: &str) -> PathBuf {
    let peer = parent.join(name);
    let mut engine = GitEngine::new();
    engine
        .run_git(
            parent,
            &[
                "clone",
                bare.to_string_lossy().as_ref(),
                peer.to_string_lossy().as_ref(),
            ],
        )
        .expect("clone peer");
    engine
        .run_git(&peer, &["config", "user.name", "Peer"])
        .expect("peer name");
    engine
        .run_git(&peer, &["config", "user.email", "peer@example.com"])
        .expect("peer email");
    peer
}

fn wait_for_remote_op(app: &mut CleverGitApp, ctx: &egui::Context) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while app.jobs.is_remote_busy() {
        app.poll_background_tasks(ctx);
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for remote job"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    app.poll_background_tasks(ctx);
}

#[test]
fn test_push_tags_forwards_follow_tags_only_when_selected() {
    let (_dir, bare, local) = init_bare_and_local_repo();
    let cfg = WorkspaceConfig {
        active_repo_path: Some(local.clone()),
        ..WorkspaceConfig::default()
    };
    let mut app = CleverGitApp::new_for_test(cfg);
    let ctx = egui::Context::default();

    app.engine
        .create_tag(&local, "v1.0.0", "HEAD", Some("Release 1.0.0"))
        .expect("create annotated tag");

    app.trigger_push_with_options(&ctx, false, false);
    wait_for_remote_op(&mut app, &ctx);
    assert!(!app.modals.toast_is_error, "{}", app.modals.status_toast);

    let bare_tags_before = app
        .engine
        .run_git(&bare, &["tag", "-l"])
        .expect("list bare tags before");
    assert!(bare_tags_before.trim().is_empty());
    assert!(
        !app.engine
            .command_log
            .iter()
            .any(|r| r.command_line.contains("--follow-tags"))
    );

    app.trigger_push_with_options(&ctx, false, true);
    wait_for_remote_op(&mut app, &ctx);
    assert!(!app.modals.toast_is_error, "{}", app.modals.status_toast);
    assert!(app.modals.status_toast.contains("--follow-tags"));

    let bare_tags_after = app
        .engine
        .run_git(&bare, &["tag", "-l"])
        .expect("list bare tags after");
    assert!(bare_tags_after.lines().any(|l| l.trim() == "v1.0.0"));
    assert!(
        app.engine
            .command_log
            .iter()
            .any(|r| r.command_line.contains("--follow-tags"))
    );
}

#[test]
fn test_force_push_with_lease_confirm_dialog_and_execution() {
    let (dir, bare, local) = init_bare_and_local_repo();
    let peer = clone_peer_repo(dir.path(), &bare, "peer");

    let mut helper = GitEngine::new();
    std::fs::write(peer.join("peer.txt"), "peer\n").expect("write peer");
    helper.run_git(&peer, &["add", "peer.txt"]).expect("add peer");
    helper
        .commit(&peer, "peer commit", false, false, false)
        .expect("peer commit");
    helper
        .run_git(&peer, &["push", "origin", "main"])
        .expect("peer push");

    helper
        .run_git(&local, &["fetch", "origin"])
        .expect("fetch origin");
    std::fs::write(local.join("local.txt"), "local\n").expect("write local");
    helper
        .run_git(&local, &["add", "local.txt"])
        .expect("add local");
    helper
        .commit(&local, "divergent local commit", false, false, false)
        .expect("local commit");
    let c2_local = helper
        .run_git(&local, &["rev-parse", "HEAD"])
        .expect("local head")
        .trim()
        .to_string();

    let cfg = WorkspaceConfig {
        active_repo_path: Some(local.clone()),
        ..WorkspaceConfig::default()
    };
    let mut app = CleverGitApp::new_for_test(cfg);
    app.snapshot.head_branch = "main".to_string();
    let ctx = egui::Context::default();

    app.trigger_push_with_options(&ctx, false, false);
    wait_for_remote_op(&mut app, &ctx);
    assert!(app.modals.toast_is_error, "plain non-ff push must fail");

    app.confirm_force_push_with_lease();
    let dlg = app
        .modals
        .confirm_dialog
        .take()
        .expect("confirm dialog populated for force push with lease");
    assert!(matches!(
        dlg.action,
        PendingConfirmAction::ForcePushWithLease { .. }
    ));

    app.execute_confirmed_action(&ctx, dlg.action);
    wait_for_remote_op(&mut app, &ctx);
    assert!(!app.modals.toast_is_error, "{}", app.modals.status_toast);
    assert!(app.modals.status_toast.contains("--force-with-lease"));

    let bare_head = helper
        .run_git(&bare, &["rev-parse", "refs/heads/main"])
        .expect("bare head");
    assert_eq!(bare_head.trim(), c2_local);
    assert!(
        app.engine
            .command_log
            .iter()
            .any(|r| r.command_line.contains("--force-with-lease"))
    );
}

#[test]
fn test_pull_rebase_one_shot_does_not_mutate_config() {
    let (dir, bare, local) = init_bare_and_local_repo();
    let peer = clone_peer_repo(dir.path(), &bare, "peer");

    let mut helper = GitEngine::new();
    std::fs::write(peer.join("peer.txt"), "peer\n").expect("write peer");
    helper.run_git(&peer, &["add", "peer.txt"]).expect("add peer");
    helper
        .commit(&peer, "peer commit", false, false, false)
        .expect("peer commit");
    helper
        .run_git(&peer, &["push", "origin", "main"])
        .expect("peer push");

    std::fs::write(local.join("local.txt"), "local\n").expect("write local");
    helper
        .run_git(&local, &["add", "local.txt"])
        .expect("add local");
    helper
        .commit(&local, "local commit", false, false, false)
        .expect("local commit");

    let cfg = WorkspaceConfig {
        active_repo_path: Some(local.clone()),
        pull_rebase_by_default: false,
        ..WorkspaceConfig::default()
    };
    let mut app = CleverGitApp::new_for_test(cfg);
    let ctx = egui::Context::default();

    app.trigger_pull_with_options(&ctx, true);
    wait_for_remote_op(&mut app, &ctx);
    assert!(!app.modals.toast_is_error, "{}", app.modals.status_toast);
    assert!(app.modals.status_toast.contains("--rebase"));
    assert!(
        !app.config.pull_rebase_by_default,
        "one-shot pull --rebase must not mutate persistent config"
    );

    let merges = helper
        .run_git(&local, &["rev-list", "--merges", "HEAD"])
        .expect("rev-list merges");
    assert!(merges.trim().is_empty(), "expected linear rebased history");
    assert!(local.join("peer.txt").exists());
    assert!(local.join("local.txt").exists());
    assert!(
        app.engine
            .command_log
            .iter()
            .any(|r| r.command_line.contains("--rebase"))
    );
}
