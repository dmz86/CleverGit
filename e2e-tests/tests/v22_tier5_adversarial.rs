use std::fs;

use cg_core::{
    AppLanguage, CommitSpellChecker, HostingProviderKind, MemorySecretStore, SpellCheckConfig,
    SpellCheckLanguageMode, WorkspaceConfig,
};
use cg_git::{
    CommitQueryOptions, GitEngine, GitUndoRecord, GitUndoSnapshot, ResetMode, UndoOpKind,
    resolve_repo_subpath,
};
use cg_providers::{HostingIntegration, InlineReviewDraft, PrReviewEvent};
use clevergit_e2e_tests::{
    MockHttpResponse, MockHttpServer, TestRepo, make_hosting_account,
    run_headless_gui_with_cli_args,
};
use tempfile::TempDir;

// =============================================================================
// 0. Regression Tests for M6 Phase 2 Discovered Bugs (BUG-2 & BUG-3)
// =============================================================================

#[test]
fn v22_t5_reg_bug2_load_commits_with_query_orphan_unborn_head_returns_empty() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("main.txt", b"main\n").unwrap();
    repo.commit_all("initial on main").unwrap();

    // Switch to an orphan unborn branch while `main` still exists in refs/heads
    repo.git(&["checkout", "--orphan", "orphan_wip"]).unwrap();

    let mut engine = GitEngine::new();
    let count = engine
        .count_commits(repo.path(), &["HEAD".to_string()])
        .expect("count_commits on orphan HEAD must succeed with 0");
    assert_eq!(count, 0);

    let commits = engine
        .load_commits_with_query(
            repo.path(),
            &CommitQueryOptions {
                rev_args: vec!["HEAD".to_string()],
                limit: Some(300),
                ..Default::default()
            },
        )
        .expect("load_commits_with_query on orphan HEAD must return Ok([]) instead of failing");
    assert!(commits.is_empty());
}

#[test]
fn v22_t5_reg_bug3_undo_soft_reset_succeeds_with_unrelated_unstaged_edits() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("f.txt", b"v1\n").unwrap();
    repo.write_file("other.txt", b"base\n").unwrap();
    let c1 = repo.commit_all("c1").unwrap();

    repo.write_file("f.txt", b"v2\n").unwrap();
    let c2 = repo.commit_all("c2").unwrap();

    let mut engine = GitEngine::new();
    let snap_c2 = engine.capture_head_state(repo.path()).unwrap();
    assert_eq!(snap_c2.head_oid.as_deref(), Some(c2.as_str()));

    // Unstaged working-tree modification in other.txt must not block soft-reset undo
    repo.write_file("other.txt", b"local dirty edit\n").unwrap();
    engine
        .reset_to_commit(repo.path(), &c1, ResetMode::Soft)
        .unwrap();
    assert_eq!(repo.head_oid().unwrap(), c1);

    let mut rec = GitUndoRecord::new(UndoOpKind::Reset, "Undo soft reset", snap_c2);
    rec.reset_mode = Some(ResetMode::Soft);
    engine
        .restore_undo_record(repo.path(), &rec)
        .expect("undoing ResetMode::Soft must not fail on unrelated unstaged edits");

    assert_eq!(repo.head_oid().unwrap(), c2);
    assert_eq!(
        fs::read_to_string(repo.path().join("other.txt")).unwrap(),
        "local dirty edit\n"
    );
}

// =============================================================================
// 1. Wave 1 White-Box Adversarial Tests (W1.1 - W1.9 & CLI)
// =============================================================================

#[test]
fn v22_t5_w1_1_spellcheck_utf8_offsets_elisions_and_japanese_dic_boundaries() {
    let it_checker = CommitSpellChecker::from_config_for_language(
        &SpellCheckConfig::default(),
        AppLanguage::Italian,
    );
    let it_text = "Perché l’aggiornamento dell'erore è `codice_ok` e 日本語_tpyo";
    let issues = it_checker.check_text(it_text);
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].word, "erore");
    assert_eq!(&it_text[issues[0].start..issues[0].end], "erore");

    // Unclosed backtick must not panic on UTF-8 boundaries
    let unclosed = it_checker.check_text("Aggiorna `unclosed utf8 èàù erore");
    assert!(unclosed.is_empty());

    // Japanese auto-disables when custom_dic_path is absent or missing, and activates with valid BOM .dic
    let mut ja_cfg = SpellCheckConfig::default();
    let ja_auto = CommitSpellChecker::from_config_for_language(&ja_cfg, AppLanguage::Japanese);
    assert!(!ja_auto.is_active());
    assert!(ja_auto.is_auto_disabled_for_language());

    let dir = TempDir::new().unwrap();
    let dic = dir.path().join("ja.dic");
    fs::write(&dic, "\u{FEFF}1\nromajicustom/AB\n").unwrap();
    ja_cfg.language_mode = SpellCheckLanguageMode::Specific(AppLanguage::Japanese);
    ja_cfg.custom_dic_path = dic.to_string_lossy().to_string();
    let ja_custom = CommitSpellChecker::from_config_for_language(&ja_cfg, AppLanguage::English);
    assert!(ja_custom.is_active());
    assert!(!ja_custom.is_auto_disabled_for_language());
    let ja_issues = ja_custom.check_text("romajicustom tpyo");
    assert_eq!(ja_issues.len(), 1);
    assert_eq!(ja_issues[0].word, "tpyo");
}

#[test]
fn v22_t5_w1_2_undo_adversarial_unborn_stage_and_ref_path_injection_guards() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("sub dir/new file.txt", b"hello\n").unwrap();
    let mut engine = GitEngine::new();
    engine
        .stage_file(repo.path(), "sub dir/new file.txt")
        .unwrap();

    let snap = engine.capture_head_state(repo.path()).unwrap();
    let mut stage_rec = GitUndoRecord::new(UndoOpKind::Stage, "Stage", snap.clone());
    stage_rec.affected_paths = vec!["sub dir/new file.txt".to_string()];
    engine.restore_undo_record(repo.path(), &stage_rec).unwrap();
    let status = repo.git(&["status", "--porcelain", "-uall"]).unwrap();
    assert!(
        status.contains("?? \"sub dir/new file.txt\"") || status.contains("?? sub dir/new file.txt"),
        "expected untracked file after undo stage on unborn HEAD, got: {status}"
    );

    // Malicious flag / path traversal payloads in GitUndoRecord must be rejected
    let mut bad_branch = GitUndoRecord::new(UndoOpKind::BranchDelete, "bad", snap.clone());
    bad_branch.target_branch = Some("--exec=id".to_string());
    bad_branch.target_oid = Some("deadbeef".to_string());
    assert!(engine.restore_undo_record(repo.path(), &bad_branch).is_err());

    let mut bad_path = GitUndoRecord::new(UndoOpKind::Stage, "bad", snap.clone());
    bad_path.affected_paths = vec!["../../etc/passwd".to_string()];
    assert!(engine.restore_undo_record(repo.path(), &bad_path).is_err());

    let mut bad_oid = GitUndoRecord::new(
        UndoOpKind::Commit,
        "bad",
        GitUndoSnapshot {
            head_oid: Some("--upload-pack=evil".to_string()),
            head_branch: Some("main".to_string()),
            is_detached: false,
        },
    );
    bad_oid.description = "bad oid".to_string();
    assert!(engine.restore_undo_record(repo.path(), &bad_oid).is_err());
}

#[test]
fn v22_t5_w1_4_cli_launch_adversarial_psn_worktree_and_bare_repo_xvfb() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("root.txt", b"ok\n").unwrap();
    repo.commit_all("init").unwrap();
    repo.git(&["branch", "wt-branch"]).unwrap();

    let wt_parent = TempDir::new().unwrap();
    let wt_dir = wt_parent.path().join("linked_wt");
    repo.git(&[
        "worktree",
        "add",
        wt_dir.to_str().unwrap(),
        "wt-branch",
    ])
    .unwrap();
    let canon_wt = wt_dir.canonicalize().unwrap();

    // 1. -psn_* + --smoke-test + linked worktree resolves worktree root and keeps title
    let cap_wt = run_headless_gui_with_cli_args(
        &["-psn_0_12345", "--smoke-test", canon_wt.to_str().unwrap()],
        None,
        1024,
        640,
        None,
    )
    .unwrap();
    assert!(!cap_wt.stderr.contains("panicked"));
    assert!(
        cap_wt
            .x11_window_info
            .contains("CleverGit 2.2 — Obsidian Studio")
    );
    let cfg_wt: serde_json::Value = serde_json::from_str(&cap_wt.config_json_after.unwrap()).unwrap();
    assert_eq!(
        cfg_wt["active_repo_path"].as_str(),
        Some(canon_wt.to_string_lossy().as_ref())
    );

    // 2. Bare repo argument must not crash and must not be selected as active_repo_path
    let bare = TestRepo::init_bare().unwrap();
    let cap_bare =
        run_headless_gui_with_cli_args(&[bare.path().to_str().unwrap()], None, 1024, 640, None)
            .unwrap();
    assert!(!cap_bare.stderr.contains("panicked"));
    let cfg_bare: serde_json::Value =
        serde_json::from_str(&cap_bare.config_json_after.unwrap()).unwrap();
    assert!(cfg_bare["active_repo_path"].is_null());
}

#[test]
fn v22_t5_w1_5_os_actions_confinement_blocks_dotgit_symlinks_and_escapes() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("src/app.rs", b"fn main() {}\n").unwrap();
    repo.commit_all("init").unwrap();

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            repo.path().join(".git/hooks"),
            repo.path().join("hooks_alias"),
        )
        .unwrap();
        assert!(resolve_repo_subpath(repo.path(), "hooks_alias/pre-commit").is_err());

        std::os::unix::fs::symlink("/etc/passwd", repo.path().join("etc_escape")).unwrap();
        assert!(resolve_repo_subpath(repo.path(), "etc_escape").is_err());

        std::os::unix::fs::symlink("/tmp/nonexistent_target_xyz", repo.path().join("dangling"))
            .unwrap();
        assert!(resolve_repo_subpath(repo.path(), "dangling").is_err());
    }

    assert!(resolve_repo_subpath(repo.path(), "C:\\Windows\\System32").is_err());
    assert!(resolve_repo_subpath(repo.path(), ".git/config").is_err());
    assert!(resolve_repo_subpath(repo.path(), "src/app.rs").is_ok());
}

#[test]
fn v22_t5_w1_6_w1_9_config_adversarial_extremes_corrupt_kb_and_ai_sync() {
    let dir = TempDir::new().unwrap();
    let cfg_path = dir.path().join("adv_config.json");
    let store = MemorySecretStore::new();

    fs::write(
        &cfg_path,
        r#"{
            "schema_version": 2,
            "language": "Italian",
            "ui_zoom": -999.0,
            "auto_fetch_interval_mins": 0,
            "keybindings": { "bindings": { "UnknownAction": {"primary":true,"shift":false,"alt":false,"key":"X"}, "UndoGit": "not-a-chord" } },
            "ai": { "provider": "GeminiAgy", "commit_language": "en" }
        }"#,
    )
    .unwrap();

    let cfg = WorkspaceConfig::load_from(&cfg_path, &store);
    assert!((cfg.effective_ui_zoom() - cg_core::MIN_UI_ZOOM).abs() < 0.001);
    assert_eq!(
        cfg.effective_auto_fetch_interval_mins(),
        cg_core::MIN_AUTO_FETCH_INTERVAL_MINS
    );
    assert_eq!(
        cfg.keybindings.get(cg_core::ShortcutAction::UndoGit),
        cg_core::ShortcutAction::UndoGit.default_chord()
    );
    assert!(cfg.ai.follow_gui_language);
    assert_eq!(
        cfg.ai.effective_commit_language(cfg.language.resolve()),
        "ita"
    );
}

// =============================================================================
// 2. Wave 2 White-Box Adversarial Tests (W2.1 - W2.6)
// =============================================================================

#[test]
fn v22_t5_w2_1_w2_2_history_query_adversarial_flag_injection_control_chars_and_limits() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("code.rs", b"const X: &str = \"--exec=pwn\";\n")
        .unwrap();
    repo.commit_all("needle commit").unwrap();
    repo.write_file("other.txt", b"plain\n").unwrap();
    repo.commit_all("plain commit").unwrap();

    let mut engine = GitEngine::new();

    // Leading-dash pickaxe literal must be treated as literal needle, not git flag
    let hits = engine
        .load_commits_with_query(
            repo.path(),
            &CommitQueryOptions {
                pickaxe_literal: Some("--exec=pwn".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].subject, "needle commit");

    // Unsupported revision flags, control characters, and escaping file_path must fail closed
    for bad_rev in ["--exec=id", "--upload-pack=evil", "HEAD\n--all"] {
        assert!(
            engine
                .load_commits_with_query(
                    repo.path(),
                    &CommitQueryOptions {
                        rev_args: vec![bad_rev.to_string()],
                        ..Default::default()
                    }
                )
                .is_err(),
            "rev_arg {bad_rev:?} must be rejected"
        );
    }
    assert!(
        engine
            .load_commits_with_query(
                repo.path(),
                &CommitQueryOptions {
                    author: Some("alice\0bob".to_string()),
                    ..Default::default()
                }
            )
            .is_err()
    );
    assert!(
        engine
            .load_commits_with_query(
                repo.path(),
                &CommitQueryOptions {
                    file_path: Some("../../etc/passwd".to_string()),
                    ..Default::default()
                }
            )
            .is_err()
    );

    // limit: Some(0) and skip beyond total return empty cleanly
    assert!(
        engine
            .load_commits_with_query(
                repo.path(),
                &CommitQueryOptions {
                    limit: Some(0),
                    ..Default::default()
                }
            )
            .unwrap()
            .is_empty()
    );
    assert!(
        engine
            .load_commits_with_query(
                repo.path(),
                &CommitQueryOptions {
                    limit: Some(50),
                    skip: 999,
                    ..Default::default()
                }
            )
            .unwrap()
            .is_empty()
    );
}

#[test]
fn v22_t5_w2_3_patch_workflow_adversarial_guards_and_am_session_cleanup() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"base\n").unwrap();
    let base_oid = repo.commit_all("base").unwrap();

    let mut engine = GitEngine::new();
    assert!(engine.export_commit_patch(repo.path(), "--stdout").is_err());
    assert!(
        engine
            .export_diff_patch(repo.path(), false, &["../../etc/passwd".to_string()])
            .is_err()
    );
    assert!(engine.apply_patch_text(repo.path(), "", false, false).is_err());
    assert!(engine.apply_mbox_patch_text(repo.path(), "   \n").is_err());

    // Malformed mbox passed to git am must abort cleanly without leaving .git/rebase-apply
    assert!(
        engine
            .apply_mbox_patch_text(repo.path(), "From nobody\nSubject: bad\n\nnot a diff\n")
            .is_err()
    );
    assert!(!repo.path().join(".git/rebase-apply").exists());

    // Active rebase-merge blocks apply_mbox_patch_text safely
    fs::create_dir_all(repo.path().join(".git/rebase-merge")).unwrap();
    let valid_mbox = engine.export_commit_patch(repo.path(), &base_oid).unwrap();
    assert!(engine.apply_mbox_patch_text(repo.path(), &valid_mbox).is_err());
    fs::remove_dir_all(repo.path().join(".git/rebase-merge")).unwrap();
}

#[test]
fn v22_t5_w2_5_hosting_inline_review_adversarial_redaction_and_local_id_guards() {
    let secret = "glpat_super_secret_token_999";
    let gl_srv = MockHttpServer::start(move |req| {
        if req.method == "GET" && req.path.ends_with("/merge_requests/10") {
            MockHttpResponse::json(
                200,
                r#"{"iid":10,"diff_refs":{"base_sha":"b1","start_sha":"s1","head_sha":"h1"}}"#,
            )
        } else {
            MockHttpResponse::json(422, format!(r#"{{"error":"bad token {secret}"}}"#))
        }
    })
    .unwrap();

    let gl_acct = make_hosting_account(
        HostingProviderKind::GitLab,
        "GitLab",
        &gl_srv.base_url(),
        "alice",
        secret,
        true,
    );

    // Local validation rejects traversal/invalid IDs before issuing HTTP requests
    for bad_disc in ["", ".", "..", "disc/1", "disc?a=1", "disc 1"] {
        assert!(
            HostingIntegration::reply_to_pr_comment(&gl_acct, "org/repo", 10, bad_disc, "hi")
                .is_err()
        );
    }
    assert!(gl_srv.requests().is_empty());

    // HTTP 422 echoing secret must propagate Err and redact the secret
    let err = HostingIntegration::submit_pr_review(
        &gl_acct,
        "org/repo",
        10,
        PrReviewEvent::Comment,
        "",
        &[InlineReviewDraft {
            file_path: "src/lib.rs".to_string(),
            line: 5,
            side: "LEFT".to_string(),
            body: "nit".to_string(),
        }],
    )
    .unwrap_err()
    .to_string();
    assert!(!err.contains(secret), "secret leaked in error: {err}");
    assert!(err.contains("[REDACTED]"));

    // GitHub local comment ID guard rejects 0 / non-numeric IDs before HTTP
    let gh_srv = MockHttpServer::start(|_| MockHttpResponse::json(500, "{}")).unwrap();
    let gh_acct = make_hosting_account(
        HostingProviderKind::GitHub,
        "GitHub",
        &gh_srv.base_url(),
        "alice",
        "ghp_secret",
        true,
    );
    for bad_id in ["0", "-1", "abc", "12/replies"] {
        assert!(
            HostingIntegration::reply_to_pr_comment(&gh_acct, "org/repo", 1, bad_id, "ok")
                .is_err()
        );
    }
    assert!(gh_srv.requests().is_empty());
}

#[test]
fn v22_t5_w2_6_repo_groups_adversarial_merge_rename_delete_and_symlink_assignment() {
    let tmp = TempDir::new().unwrap();
    let real_a = tmp.path().join("real_a");
    let real_b = tmp.path().join("real_b");
    fs::create_dir_all(&real_a).unwrap();
    fs::create_dir_all(&real_b).unwrap();

    let mut cfg = WorkspaceConfig::default();
    let canon_a = cfg.select_or_insert_repository_in_memory(&real_a);
    let canon_b = cfg.select_or_insert_repository_in_memory(&real_b);

    assert!(cfg.ensure_repo_group("   ").is_none());
    assert_eq!(cfg.ensure_repo_group(" Alpha ").as_deref(), Some("Alpha"));
    assert_eq!(cfg.ensure_repo_group("Beta").as_deref(), Some("Beta"));

    #[cfg(unix)]
    {
        let link_a = tmp.path().join("link_a");
        std::os::unix::fs::symlink(&real_a, &link_a).unwrap();
        assert!(cfg.set_repo_group(&link_a, Some(" Alpha ")));
    }
    #[cfg(not(unix))]
    assert!(cfg.set_repo_group(&canon_a, Some(" Alpha ")));

    assert!(cfg.set_repo_group(&canon_b, Some("Beta")));

    // Renaming Alpha -> Beta merges both repos into Beta without duplicating RepoGroupMeta
    assert!(cfg.rename_repo_group("Alpha", "Beta"));
    assert_eq!(
        cfg.repo_groups.iter().filter(|g| g.name == "Beta").count(),
        1
    );
    assert!(
        cfg.repositories
            .iter()
            .all(|r| r.group.as_deref() == Some("Beta"))
    );

    // Deleting Beta unassigns repos without removing them from workspace
    assert!(cfg.delete_repo_group("Beta"));
    assert_eq!(cfg.repositories.len(), 2);
    assert!(cfg.repositories.iter().all(|r| r.group.is_none()));
    let _ = canon_a;
}
