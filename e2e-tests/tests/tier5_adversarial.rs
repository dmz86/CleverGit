use std::fs;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use cg_core::{
    AiProviderKind, AiSettings, AppLanguage, HostingProviderKind, MemorySecretStore, RefGroupRule,
    RgbColor, SecretStore, ThemePalette, WorkspaceConfig,
};
use cg_diff::{
    ConflictChoice, ConflictEditHistory, DeepGitEngine, FileDiffDocument, IgnoreWhitespace,
    ThreeWayMergeDocument,
};
use cg_git::{
    ActiveGitOperation, GitEngine, InteractiveRebaseAction, InteractiveRebaseItem,
};
use cg_graph::CommitGraphLayout;
use cg_providers::{AiAssistant, AiError, CiCheckStatus, HostingIntegration, MergeStrategy};
use clevergit_e2e_tests::{MockHttpResponse, MockHttpServer, TestRepo, make_hosting_account};

// =============================================================================
// 0. Regression Tests for Tier 5 Reproduced Backend Bugs (4 tests)
// =============================================================================

#[test]
fn reg_bug1_unstage_all_on_unborn_head() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"hello\n").unwrap();
    let mut engine = GitEngine::new();
    engine.stage_file(repo.path(), "a.txt").unwrap();

    let before = repo.git(&["status", "--porcelain"]).unwrap();
    assert!(before.contains("A  a.txt"), "expected staged file, got: {before}");

    engine.unstage_all(repo.path()).unwrap();
    let after = repo.git(&["status", "--porcelain"]).unwrap();
    assert!(
        after.contains("?? a.txt"),
        "expected a.txt untracked after unstage_all on unborn HEAD, got:\n{after}"
    );
}

#[test]
fn reg_bug2_bitbucket_host_substring_spoofing() {
    let spoofed = "https://bitbucket.org.evil.com";
    let api_url = HostingProviderKind::Bitbucket.default_api_url(spoofed);
    let tok_url = HostingProviderKind::Bitbucket.token_creation_url(spoofed);
    assert!(
        api_url.starts_with(spoofed),
        "default_api_url({spoofed}) misrouted to {api_url}"
    );
    assert!(
        tok_url.starts_with(spoofed),
        "token_creation_url({spoofed}) misrouted to {tok_url}"
    );
}

#[test]
fn reg_bug3_from_three_versions_has_markers_no_double_markers() {
    let base = "top\norig\nbottom\n";
    let left = "top\nours\nbottom\n";
    let right = "top\ntheirs\nbottom\n";
    let center = "top\n<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> side\nbottom\n";
    let doc = ThreeWayMergeDocument::from_three_versions(
        "f.txt",
        "ours",
        "center",
        "theirs",
        "HEAD",
        "side",
        base,
        left,
        center,
        right,
        true,
    );
    let out = doc.render_merged_output();
    assert_eq!(
        out.matches("<<<<<<<").count(),
        1,
        "conflict markers must not be doubled:\n{out}"
    );
}

#[test]
fn reg_bug4_github_fetch_pr_comments_propagates_http_401() {
    let srv = MockHttpServer::start(|_| {
        MockHttpResponse::json(401, r#"{"message":"Bad credentials"}"#)
    })
    .unwrap();
    let acct = make_hosting_account(
        HostingProviderKind::GitHub,
        "GitHub",
        &srv.base_url(),
        "u",
        "bad_tok",
        true,
    );
    let res = HostingIntegration::fetch_pr_comments(&acct, "org/repo", 1);
    assert!(res.is_err(), "HTTP 401 must propagate Err instead of Ok([])");
}

// =============================================================================
// 1. cg-core White-Box Adversarial Tests
// =============================================================================

#[test]
fn t5_core_save_to_deletes_cleared_secrets_and_propagates_keyring_errors() {
    let dir = tempfile::TempDir::new().unwrap();
    let cfg_path = dir.path().join("config.json");
    let store = MemorySecretStore::new();

    let mut cfg = WorkspaceConfig::default();
    cfg.ai.provider = AiProviderKind::OpenAi;
    cfg.ai.api_key = "sk-initial-key".to_string();
    let mut acct = make_hosting_account(
        HostingProviderKind::GitHub,
        "GitHub",
        "https://github.com",
        "alice",
        "ghp-initial-tok",
        true,
    );
    acct.refresh_token = "ghr-initial-ref".to_string();
    cfg.hosting_accounts.push(acct);
    cfg.save_to(&cfg_path, &store).unwrap();
    assert_eq!(store.len(), 3);

    // Clear all secrets and save again: keyring entries must be deleted
    cfg.ai.api_key.clear();
    cfg.hosting_accounts[0].token.clear();
    cfg.hosting_accounts[0].refresh_token.clear();
    cfg.save_to(&cfg_path, &store).unwrap();
    assert_eq!(store.len(), 0, "cleared secrets must be removed from keyring");

    // Re-add secrets and force keyring write failure on save_to: must fail closed
    cfg.hosting_accounts[0].token = "ghp-new".to_string();
    store.set_fail_on_write(true);
    assert!(cfg.save_to(&cfg_path, &store).is_err());
    let on_disk = fs::read_to_string(&cfg_path).unwrap();
    assert!(!on_disk.contains("ghp-new"));
}

#[test]
fn t5_core_load_from_preserves_openai_when_keyring_has_key_and_handles_partial_migration() {
    let dir = tempfile::TempDir::new().unwrap();
    let cfg_path = dir.path().join("config.json");
    let store = MemorySecretStore::new();

    // Case A: schema v2 config with OpenAi + key in keyring must NOT downgrade to GeminiAgy
    store
        .set_secret(cg_core::AI_API_KEY_ACCOUNT, "sk-hydrated")
        .unwrap();
    fs::write(
        &cfg_path,
        r#"{"schema_version":2,"ai":{"provider":"OpenAi","model":"gpt-5.4-mini"}}"#,
    )
    .unwrap();
    let loaded = WorkspaceConfig::load_from(&cfg_path, &store);
    assert_eq!(loaded.ai.provider, AiProviderKind::OpenAi);
    assert_eq!(loaded.ai.api_key, "sk-hydrated");

    // Case B: schema v2 with OpenAi and NO key in keyring auto-upgrades to GeminiAgy
    store.delete_secret(cg_core::AI_API_KEY_ACCOUNT).unwrap();
    let downgraded = WorkspaceConfig::load_from(&cfg_path, &store);
    assert_eq!(downgraded.ai.provider, AiProviderKind::GeminiAgy);

    // Case C: partial keyring failure during legacy migration (1st succeeds, 2nd fails)
    struct FailSecondStore {
        calls: std::sync::Mutex<usize>,
    }
    impl SecretStore for FailSecondStore {
        fn get_secret(&self, _account: &str) -> anyhow::Result<Option<String>> {
            Ok(None)
        }
        fn set_secret(&self, _account: &str, _secret: &str) -> anyhow::Result<()> {
            let mut g = self.calls.lock().unwrap();
            *g += 1;
            if *g >= 2 {
                anyhow::bail!("simulated partial keyring failure");
            }
            Ok(())
        }
        fn delete_secret(&self, _account: &str) -> anyhow::Result<()> {
            Ok(())
        }
    }

    let legacy_path = dir.path().join("legacy.json");
    let legacy_json = r#"{
        "schema_version": 0,
        "ai": {"provider": "OpenAi", "api_key": "sk-leg-1"},
        "hosting_accounts": [
            {"kind":"GitHub","provider_name":"GitHub","host_url":"https://github.com","username":"u","token":"tok-leg-2"}
        ]
    }"#;
    fs::write(&legacy_path, legacy_json).unwrap();
    let partial_store = FailSecondStore {
        calls: std::sync::Mutex::new(0),
    };
    let partial_cfg = WorkspaceConfig::load_from(&legacy_path, &partial_store);
    assert_eq!(partial_cfg.ai.api_key, "sk-leg-1");
    assert_eq!(partial_cfg.hosting_accounts[0].token, "tok-leg-2");
    // Disk file must NOT be rewritten/wiped when any secret migration failed!
    let disk_after = fs::read_to_string(&legacy_path).unwrap();
    assert!(disk_after.contains("tok-leg-2"));
    assert!(disk_after.contains("sk-leg-1"));
}

#[test]
fn t5_core_locale_tags_and_color_math_boundaries() {
    for unsupported in [
        "C", "c", "C.UTF-8", "c.utf8", "POSIX", "posix", "zh_CN", "pt-BR", "ko_KR", "",
    ] {
        assert_eq!(
            AppLanguage::from_locale_tag(unsupported),
            None,
            "expected None for {unsupported:?}"
        );
    }
    assert_eq!(
        AppLanguage::from_locale_tag("JA_JP.UTF-8"),
        Some(AppLanguage::Japanese)
    );
    assert_eq!(
        AppLanguage::from_locale_tag("jp"),
        Some(AppLanguage::Japanese)
    );
    assert_eq!(
        AppLanguage::from_locale_tag("it-CH@latin"),
        Some(AppLanguage::Italian)
    );

    let black = RgbColor(0, 0, 0);
    let white = RgbColor(255, 255, 255);
    assert!((black.contrast_ratio(black) - 1.0).abs() < 0.01);
    assert!((black.contrast_ratio(white) - 21.0).abs() < 0.05);
    assert_eq!(black.lerp(white, -1.0), black);
    assert_eq!(black.lerp(white, 2.0), white);

    let dark = ThemePalette::dark();
    assert_eq!(dark.deepgit_heat_color(-0.5), dark.heatmap_hot);
    assert_eq!(dark.deepgit_heat_color(1.5), dark.heatmap_cold);
}

// =============================================================================
// 2. cg-git White-Box Adversarial Tests
// =============================================================================

#[test]
fn t5_git_unborn_reflog_and_uninitialized_submodule_and_non_existent_repo() {
    let empty_repo = TestRepo::init().unwrap();
    let mut engine = GitEngine::new();
    let reflog = engine.load_reflog(empty_repo.path(), 0).unwrap();
    assert!(reflog.is_empty(), "unborn HEAD reflog must be empty Ok([])");

    let missing_dir = empty_repo.path().join("does_not_exist");
    assert!(engine.load_snapshot(&missing_dir, 10).is_err());
    assert!(engine.load_reflog(&missing_dir, 10).is_err());

    // Submodule uninitialized (`-` prefix) after deinit
    let sub_src = TestRepo::init().unwrap();
    sub_src.write_file("lib.rs", b"pub fn x() {}\n").unwrap();
    sub_src.commit_all("sub init").unwrap();

    let parent = TestRepo::init().unwrap();
    parent.write_file("README.md", b"root\n").unwrap();
    parent.commit_all("root").unwrap();
    parent
        .git(&[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            sub_src.path().to_str().unwrap(),
            "deps/sub",
        ])
        .unwrap();
    parent.commit_all("add sub").unwrap();

    engine
        .submodule_deinit(parent.path(), "deps/sub", true)
        .unwrap();
    let snap = engine.load_snapshot(parent.path(), 20).unwrap();
    assert_eq!(snap.submodules.len(), 1);
    assert_eq!(snap.submodules[0].path, "deps/sub");
    assert_eq!(snap.submodules[0].status_prefix, '-');
}

#[test]
fn t5_git_interactive_rebase_edit_pauses_and_fixup_only_and_invalid_plans() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("f.txt", b"0\n").unwrap();
    let base = repo.commit_all("base").unwrap();

    repo.write_file("f.txt", b"1\n").unwrap();
    let c1 = repo.commit_all("c1").unwrap();
    repo.write_file("f.txt", b"2\n").unwrap();
    let c2 = repo.commit_all("c2").unwrap();

    let mut engine = GitEngine::new();
    // Empty plan rejected
    assert!(engine.interactive_rebase(repo.path(), &base, &[]).is_err());

    // Leading Fixup without preceding commit errors cleanly
    assert!(
        engine
            .interactive_rebase(
                repo.path(),
                &base,
                &[InteractiveRebaseItem {
                    oid: c1.clone(),
                    action: InteractiveRebaseAction::Fixup,
                    message: None,
                }],
            )
            .is_err()
    );
    let _ = engine.abort_active_operation(repo.path());

    // Fixup-only block (`Pick c1`, `Fixup c2`) keeps c1's message and needs no editor
    engine
        .interactive_rebase(
            repo.path(),
            &base,
            &[
                InteractiveRebaseItem {
                    oid: c1,
                    action: InteractiveRebaseAction::Pick,
                    message: None,
                },
                InteractiveRebaseItem {
                    oid: c2,
                    action: InteractiveRebaseAction::Fixup,
                    message: None,
                },
            ],
        )
        .unwrap();
    let log = repo
        .git(&["log", "--format=%s", &format!("{base}..HEAD")])
        .unwrap();
    assert_eq!(log.trim(), "c1");
    assert_eq!(fs::read_to_string(repo.path().join("f.txt")).unwrap(), "2\n");

    // Edit action pauses in Rebasing state and resumes via continue_active_operation
    let new_c1 = repo.head_oid().unwrap();
    repo.write_file("g.txt", b"g\n").unwrap();
    let new_c2 = repo.commit_all("c2_edit").unwrap();
    engine
        .interactive_rebase(
            repo.path(),
            &base,
            &[
                InteractiveRebaseItem {
                    oid: new_c1,
                    action: InteractiveRebaseAction::Edit,
                    message: None,
                },
                InteractiveRebaseItem {
                    oid: new_c2,
                    action: InteractiveRebaseAction::Pick,
                    message: None,
                },
            ],
        )
        .unwrap();
    assert_eq!(
        GitEngine::detect_active_operation(repo.path()),
        ActiveGitOperation::Rebasing
    );
    engine.continue_active_operation(repo.path()).unwrap();
    assert_eq!(
        GitEngine::detect_active_operation(repo.path()),
        ActiveGitOperation::None
    );
}

#[test]
fn t5_git_flow_squash_and_keep_branch_options_and_path_guards() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("base.txt", b"0\n").unwrap();
    repo.commit_all("init").unwrap();

    let mut engine = GitEngine::new();
    let gf = cg_core::GitFlowConfig::default();

    // Path traversal / NUL / backslash / .git case-variants
    for bad in [
        "a\0b",
        "\\etc\\passwd",
        "C:\\Windows\\System32",
        "sub/.GiT/config",
        "a/../../b",
    ] {
        assert!(
            cg_git::resolve_repo_subpath(repo.path(), bad).is_err(),
            "expected err for {bad:?}"
        );
    }

    engine.git_flow_start_feature(repo.path(), &gf, "sq").unwrap();
    repo.write_file("sq1.txt", b"1\n").unwrap();
    repo.commit_all("sq1").unwrap();
    repo.write_file("sq2.txt", b"2\n").unwrap();
    repo.commit_all("sq2").unwrap();

    // Finish with squash=true, delete_branch=false
    engine
        .git_flow_finish_feature_with_options(repo.path(), &gf, "sq", false, true)
        .unwrap();
    let branches = repo.git(&["branch", "--list", "feature/sq"]).unwrap();
    assert!(
        branches.contains("feature/sq"),
        "delete_branch=false must keep branch"
    );
    let dev_subj = repo.git(&["log", "-n1", "--format=%s"]).unwrap();
    assert!(dev_subj.contains("squash"));

    // Release finish with create_tag=false, delete_branch=false
    engine
        .git_flow_start_release(repo.path(), &gf, "2.0.0")
        .unwrap();
    repo.write_file("VER", b"2.0.0\n").unwrap();
    repo.commit_all("bump 2.0.0").unwrap();
    engine
        .git_flow_finish_release_with_options(
            repo.path(),
            &gf,
            "release/2.0.0",
            false,
            None,
            false,
        )
        .unwrap();
    assert!(repo.git(&["tag", "-l", "v2.0.0"]).unwrap().trim().is_empty());
    assert!(
        repo.git(&["branch", "--list", "release/2.0.0"])
            .unwrap()
            .contains("release/2.0.0")
    );
}

#[test]
fn t5_git_write_index_empty_content_and_executable_index_only_update() {
    let repo = TestRepo::init().unwrap();
    repo.write_executable("run.sh", b"#!/bin/sh\necho 1\n")
        .unwrap();
    repo.commit_all("init").unwrap();

    let mut engine = GitEngine::new();
    // Update index-only with empty content on 100755 file
    engine
        .write_index_and_worktree(repo.path(), "run.sh", "", None)
        .unwrap();
    assert_eq!(repo.git(&["show", ":run.sh"]).unwrap(), "");
    assert_eq!(
        fs::read_to_string(repo.path().join("run.sh")).unwrap(),
        "#!/bin/sh\necho 1\n"
    );
    let stage = repo
        .git(&["ls-files", "--stage", "--", "run.sh"])
        .unwrap();
    assert!(stage.starts_with("100755 "), "got: {stage}");

    // Write nested non-existent directory path
    engine
        .write_index_and_worktree(repo.path(), "new/nested/file.txt", "idx\n", Some("wt\n"))
        .unwrap();
    assert_eq!(
        repo.git(&["show", ":new/nested/file.txt"]).unwrap(),
        "idx\n"
    );
    assert_eq!(
        fs::read_to_string(repo.path().join("new/nested/file.txt")).unwrap(),
        "wt\n"
    );
}

// =============================================================================
// 3. cg-diff White-Box Adversarial Tests
// =============================================================================

#[test]
fn t5_diff_context_zero_and_expanded_blocks_and_whitespace_change() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("ctx.txt", b"l1\nl2\nl3\nl4\n").unwrap();
    repo.commit_all("init").unwrap();
    repo.write_file("ctx.txt", b"TOP\nl1\nl2\nMID\nl3\nl4\n")
        .unwrap();

    let mut engine = GitEngine::new();
    let (old_fc, new_fc) = engine.read_file_pair(repo.path(), "ctx.txt", false).unwrap();
    let doc0 = FileDiffDocument::compute_from_contents(
        "ctx.txt",
        &old_fc,
        &new_fc,
        0,
        IgnoreWhitespace::None,
    );
    assert_eq!(doc0.hunks.len(), 2);

    // Stage +TOP (top-of-file addition with context_radius=0)
    let p_top = doc0
        .build_single_line_patch_with_direction(0, 0, false)
        .unwrap();
    engine.apply_patch_to_index(repo.path(), &p_top, false).unwrap();
    assert_eq!(
        repo.git(&["show", ":ctx.txt"]).unwrap(),
        "TOP\nl1\nl2\nl3\nl4\n"
    );

    // Stage +MID (mid-file addition with context_radius=0)
    let p_mid = doc0
        .build_single_line_patch_with_direction(1, 0, false)
        .unwrap();
    engine.apply_patch_to_index(repo.path(), &p_mid, false).unwrap();
    assert_eq!(
        repo.git(&["show", ":ctx.txt"]).unwrap(),
        "TOP\nl1\nl2\nMID\nl3\nl4\n"
    );

    // Side-by-side compact vs expanded_blocks vs non-compact
    let mut big_old = String::new();
    let mut big_new = String::new();
    for i in 1..=30 {
        big_old.push_str(&format!("line {i}\n"));
        if i == 25 {
            big_new.push_str("CHANGED 25\n");
        } else {
            big_new.push_str(&format!("line {i}\n"));
        }
    }
    let doc_big = FileDiffDocument::compute("big.txt", &big_old, &big_new, 2);
    let compact_rows = doc_big.build_side_by_side_rows(&Default::default(), true);
    assert!(matches!(
        compact_rows[0],
        cg_diff::SideBySideRow::HiddenContext { .. }
    ));
    let mut expanded = std::collections::HashSet::new();
    expanded.insert(0usize);
    let expanded_rows = doc_big.build_side_by_side_rows(&expanded, true);
    let full_rows = doc_big.build_side_by_side_rows(&Default::default(), false);
    assert_eq!(expanded_rows.len(), full_rows.len());
    assert_eq!(expanded_rows.len(), 27);

    // IgnoreWhitespace::Change collapses internal spaces/tabs and ignores trailing spaces
    let ws_doc = FileDiffDocument::compute_texts_with_options(
        "ws.rs",
        "let   x = 1;  \n",
        "let x\t=\t1;\n",
        3,
        IgnoreWhitespace::Change,
        false,
        false,
    );
    assert!(ws_doc.hunks.is_empty());
}

#[test]
fn t5_diff_conflict_history_bounds_and_deepgit_blame_truncation_and_invalid_utf8() {
    let mut doc = ThreeWayMergeDocument::parse_conflicted_text(
        "c.txt",
        "<<<<<<< HEAD\na\n=======\nb\n>>>>>>> br\n",
    );
    let mut hist = ConflictEditHistory::new();
    assert_eq!(hist.undo(&mut doc), None);
    assert_eq!(hist.redo(&mut doc), None);

    hist.record_before_mutation(&doc, 1);
    doc.set_conflict_choice(1, ConflictChoice::TakeOurs);
    hist.clear();
    assert!(!hist.can_undo());
    assert!(!hist.can_redo());

    // DeepGit parse_porcelain_blame > MAX_BLAME_LINES sets is_truncated and preserves equal-timestamp heat
    let oid = "0123456789abcdef0123456789abcdef01234567";
    let mut porcelain = format!(
        "{oid} 1 1 1\nauthor Alice\nauthor-time 1700000000\nsummary s\nfilename f.rs\n\tline1\n"
    );
    for i in 2..=DeepGitEngine::MAX_BLAME_LINES + 5 {
        porcelain.push_str(&format!("{oid} {i} {i} 1\n\tline{i}\n"));
    }
    let report = DeepGitEngine::parse_porcelain_blame(&porcelain, "f.rs");
    assert!(report.is_truncated);
    assert_eq!(report.entries.len(), DeepGitEngine::MAX_BLAME_LINES);
    assert_eq!(report.total_lines, DeepGitEngine::MAX_BLAME_LINES + 5);
    assert!(report.entries.iter().all(|e| e.recency_heat == 0.0));

    // Untracked non-UTF-8 file must return Err cleanly (not panic) in DeepGit
    let repo = TestRepo::init().unwrap();
    repo.write_file("init.txt", b"ok\n").unwrap();
    repo.commit_all("init").unwrap();
    repo.write_file("bad_utf8.bin", &[0xFF, 0xFE, 0x00, 0x80])
        .unwrap();
    let mut engine = GitEngine::new();
    assert!(DeepGitEngine::blame_file_report(&mut engine, repo.path(), "bad_utf8.bin").is_err());
    assert!(
        DeepGitEngine::trace_code_origin(&mut engine, repo.path(), "bad_utf8.bin", 1, 5).is_err()
    );

    // trace_code_origin with start_line = 0 or start_line > end_line clamps safely
    let steps =
        DeepGitEngine::trace_code_origin(&mut engine, repo.path(), "init.txt", 0, 0).unwrap();
    assert_eq!(steps.len(), 1);
}

// =============================================================================
// 4. cg-graph White-Box Adversarial Tests
// =============================================================================

#[test]
fn t5_graph_edge_continuity_invariant_across_complex_real_repo_and_partial_slice() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"0\n").unwrap();
    repo.commit_all("root").unwrap();

    // Create 3 branches, advance, octopus merge, tags, slash branches
    repo.git(&["checkout", "-b", "feature/alpha"]).unwrap();
    repo.write_file("alpha.txt", b"a1\n").unwrap();
    repo.commit_all("alpha 1").unwrap();

    repo.git(&["checkout", "main"]).unwrap();
    repo.git(&["checkout", "-b", "feature/beta"]).unwrap();
    repo.write_file("beta.txt", b"b1\n").unwrap();
    repo.commit_all("beta 1").unwrap();

    repo.git(&["checkout", "main"]).unwrap();
    repo.write_file("a.txt", b"m1\n").unwrap();
    repo.commit_all("main 1").unwrap();

    repo.git(&[
        "merge",
        "--no-ff",
        "feature/alpha",
        "feature/beta",
        "-m",
        "octopus",
    ])
    .unwrap();
    repo.git(&["tag", "v1.2.3"]).unwrap();

    let mut engine = GitEngine::new();
    let snap = engine.load_snapshot(repo.path(), 50).unwrap();
    let rules = cg_core::CompiledRefGroupRule::parse_and_compile_spec(
        "simple:refs/tags/v.*,named:refs/heads/feature/(?<name>.*)",
    );
    let layout = CommitGraphLayout::build_with_rules(&snap.commits, &rules);
    assert_eq!(layout.rows.len(), snap.commits.len());

    // Global edge-continuity invariant: every outgoing[r].to_lane matches incoming[r+1].from_lane + color_index
    for r in 0..layout.rows.len().saturating_sub(1) {
        let cur = &layout.rows[r];
        let next = &layout.rows[r + 1];
        for out_seg in &cur.outgoing_segments {
            assert!(
                next.incoming_segments
                    .iter()
                    .any(|in_seg| in_seg.from_lane == out_seg.to_lane
                        && in_seg.color_index == out_seg.color_index),
                "broken outgoing segment at row {r} -> {}: {out_seg:?} not found in {:?}",
                r + 1,
                next.incoming_segments
            );
        }
        for in_seg in &next.incoming_segments {
            assert!(
                cur.outgoing_segments
                    .iter()
                    .any(|out_seg| out_seg.to_lane == in_seg.from_lane
                        && out_seg.color_index == in_seg.color_index),
                "orphan incoming segment at row {}: {in_seg:?} has no source in {:?}",
                r + 1,
                cur.outgoing_segments
            );
        }
    }

    let partial = CommitGraphLayout::build(&snap.commits[..2], "");
    assert!(partial.rows.iter().any(|r| r.has_truncated_parents));

    let rule_no_cap = RefGroupRule::parse_spec("ver:refs/tags/v\\d+\\.\\d+\\.\\d+");
    let m = rule_no_cap[0].match_ref("refs/tags/v1.2.3").unwrap();
    assert_eq!(m.short_name, "v1.2.3");
}

// =============================================================================
// 5. cg-providers White-Box Adversarial Tests
// =============================================================================

#[test]
fn t5_providers_github_ci_fallback_issues_branches_and_bbdc_invalid_slug() {
    let srv = MockHttpServer::start(|req| match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/repos/org/app/pulls/5") => {
            MockHttpResponse::json(200, r#"{"number":5,"head":{"sha":"deadbeef"}}"#)
        }
        // check-runs returns 404 (like Gitea/older GHES) -> must fall back to /commits/deadbeef/status!
        ("GET", "/repos/org/app/commits/deadbeef/check-runs") => {
            MockHttpResponse::json(404, r#"{"message":"Not Found"}"#)
        }
        ("GET", "/repos/org/app/commits/deadbeef/status") => MockHttpResponse::json(
            200,
            r#"{"statuses":[{"context":"ci/legacy","state":"pending","target_url":"https://ci"}]}"#,
        ),
        ("GET", "/repos/org/app/issues") => MockHttpResponse::json(
            200,
            r#"[{"number":1,"title":"Bug","state":"open","user":{"login":"u"}},{"number":2,"title":"Actually PR","pull_request":{}}]"#,
        ),
        ("POST", "/repos/org/app/issues") => MockHttpResponse::json(
            201,
            r#"{"number":3,"title":"Created","state":"open","user":{"login":"u"},"body":"desc"}"#,
        ),
        ("PATCH", "/repos/org/app/issues/3") => MockHttpResponse::json(200, r#"{"state":"closed"}"#),
        ("POST", "/repos/org/app/git/refs") => MockHttpResponse::json(201, "{}"),
        ("POST", "/user/repos") => MockHttpResponse::json(
            201,
            r#"{"name":"new-repo","full_name":"u/new-repo","owner":{"login":"u"},"private":true}"#,
        ),
        _ => MockHttpResponse::json(404, "{}"),
    })
    .unwrap();

    let gh_acct = make_hosting_account(
        HostingProviderKind::GitHub,
        "GitHub",
        &srv.base_url(),
        "u",
        "tok",
        true,
    );
    let checks = HostingIntegration::fetch_ci_checks(&gh_acct, "org/app", 5).unwrap();
    assert_eq!(checks.len(), 1);
    assert_eq!(checks[0].name, "ci/legacy");
    assert_eq!(checks[0].status, CiCheckStatus::Running);

    let issues = HostingIntegration::list_issues(&gh_acct, "org/app").unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].number, 1);

    let created = HostingIntegration::create_issue(&gh_acct, "org/app", "Created", "desc").unwrap();
    assert_eq!(created.number, 3);
    HostingIntegration::close_issue(&gh_acct, "org/app", 3).unwrap();
    HostingIntegration::create_remote_branch(&gh_acct, "org/app", "release/1", "deadbeef").unwrap();
    let repo_item =
        HostingIntegration::create_remote_repository(&gh_acct, "new-repo", "d", true).unwrap();
    assert_eq!(repo_item.full_name, "u/new-repo");

    // Bitbucket DC rejects slug without '/' before sending HTTP
    let bbdc_acct = make_hosting_account(
        HostingProviderKind::Bitbucket,
        "Bitbucket DC",
        &srv.base_url(),
        "u",
        "tok",
        true,
    );
    assert!(HostingIntegration::fetch_pull_requests(&bbdc_acct, "noslash").is_err());
    assert!(
        HostingIntegration::merge_pull_request_with_strategy(
            &bbdc_acct,
            "noslash",
            1,
            MergeStrategy::Rebase
        )
        .is_err()
    );

    // Strict host matching ignores disabled `use_for_git_https` and whitespace tokens
    let mut acct_disabled = gh_acct.clone();
    acct_disabled.host_url = "https://github.com".into();
    acct_disabled.use_for_git_https = false;
    let mut acct_blank_tok = gh_acct;
    acct_blank_tok.host_url = "https://github.com".into();
    acct_blank_tok.token = "   ".into();
    assert!(
        HostingIntegration::find_matching_account(
            "https://github.com/org/repo.git",
            &[acct_disabled, acct_blank_tok]
        )
        .is_none()
    );
}

#[test]
fn t5_providers_ai_assistant_templates_cancel_retries_and_agy_errors() {
    let call_idx = AtomicUsize::new(0);
    let srv = MockHttpServer::start(move |_req| {
        let idx = call_idx.fetch_add(1, Ordering::Relaxed);
        if idx == 0 {
            MockHttpResponse::json(429, r#"{"error":"rate limit"}"#)
        } else if idx == 1 {
            MockHttpResponse::json(
                200,
                r#"{"choices":[{"message":{"content":[{"type":"text","text":"feat: multipart"},{"type":"ignored","text":"x"}]}}]}"#,
            )
        } else {
            MockHttpResponse::json(200, r#"{"response":"resolved_line"}"#)
        }
    })
    .unwrap();

    let oai = AiSettings {
        provider: AiProviderKind::OpenAi,
        api_key: "sk-test".into(),
        openai_endpoint: srv.base_url(),
        commit_prompt: "Analyze:\n{diff}".into(),
        max_retries: 1,
        ..Default::default()
    };
    let diff = FileDiffDocument::compute("src/lib.rs", "old\n", "new\n", 1);
    let msg = AiAssistant::compose_commit_message(&oai, &[], Some(&diff)).unwrap();
    assert_eq!(msg, "feat: multipart");
    assert!(srv.requests()[1].body.contains("+new"));

    // Non-retryable 400 returns HttpStatus immediately with 1 attempt
    let err400 =
        MockHttpServer::start(|_| MockHttpResponse::json(400, r#"{"error":"bad"}"#)).unwrap();
    let cfg400 = AiSettings {
        provider: AiProviderKind::Ollama,
        ollama_endpoint: err400.base_url(),
        max_retries: 2,
        ..Default::default()
    };
    assert!(matches!(
        AiAssistant::test_connection(&cfg400),
        Err(AiError::HttpStatus { status: 400, .. })
    ));
    assert_eq!(err400.requests().len(), 1);

    // ParseResponse on missing fields + resolve_all_conflicts partial vs cancel
    let bad_parse =
        MockHttpServer::start(|_| MockHttpResponse::json(200, r#"{"done":true}"#)).unwrap();
    let cfg_parse = AiSettings {
        provider: AiProviderKind::Ollama,
        ollama_endpoint: bad_parse.base_url(),
        ..Default::default()
    };
    assert!(matches!(
        AiAssistant::test_connection(&cfg_parse),
        Err(AiError::ParseResponse { .. })
    ));

    let mut conflict_doc = ThreeWayMergeDocument::parse_conflicted_text(
        "m.rs",
        "<<<<<<< HEAD\na1\n=======\nb1\n>>>>>>> br\nsep\n<<<<<<< HEAD\na2\n=======\nb2\n>>>>>>> br\n",
    );
    conflict_doc.set_conflict_choice(1, ConflictChoice::TakeOurs);
    let ollama_ok = AiSettings {
        provider: AiProviderKind::Ollama,
        ollama_endpoint: srv.base_url(),
        ..Default::default()
    };
    let (resolved_doc, count) = AiAssistant::resolve_all_conflicts_in_document(
        &ollama_ok,
        &conflict_doc,
        Some("keep both"),
    )
    .unwrap();
    assert_eq!(count, 1, "must resolve only unresolved region #2");
    assert_eq!(
        resolved_doc.conflict_region(1).unwrap().choice,
        ConflictChoice::TakeOurs
    );
    assert_eq!(
        resolved_doc.conflict_region(2).unwrap().choice,
        ConflictChoice::Custom("resolved_line".to_string())
    );

    let pre_cancelled = AtomicBool::new(true);
    assert!(matches!(
        AiAssistant::resolve_all_conflicts_in_document_with_cancel(
            &ollama_ok,
            &conflict_doc,
            None,
            &pre_cancelled
        ),
        Err(AiError::Cancelled)
    ));

    // agy CLI error paths: missing binary, non-zero exit, timeout, empty output
    let missing_agy = AiSettings {
        provider: AiProviderKind::GeminiAgy,
        agy_binary: "/nonexistent/clevergit_missing_agy_bin".into(),
        ..Default::default()
    };
    assert!(matches!(
        AiAssistant::test_connection(&missing_agy),
        Err(AiError::CliSpawn { .. })
    ));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::TempDir::new().unwrap();
        let fail_sh = tmp.path().join("fail.sh");
        fs::write(&fail_sh, "#!/bin/sh\necho 'boom' >&2\nexit 2\n").unwrap();
        fs::set_permissions(&fail_sh, fs::Permissions::from_mode(0o755)).unwrap();
        let fail_agy = AiSettings {
            provider: AiProviderKind::GeminiAgy,
            agy_binary: fail_sh.to_string_lossy().to_string(),
            ..Default::default()
        };
        assert!(matches!(
            AiAssistant::test_connection(&fail_agy),
            Err(AiError::CliExit { .. })
        ));

        let empty_sh = tmp.path().join("empty.sh");
        fs::write(&empty_sh, "#!/bin/sh\nprintf '```rust\\n```\\n'\n").unwrap();
        fs::set_permissions(&empty_sh, fs::Permissions::from_mode(0o755)).unwrap();
        let empty_agy = AiSettings {
            provider: AiProviderKind::GeminiAgy,
            agy_binary: empty_sh.to_string_lossy().to_string(),
            ..Default::default()
        };
        assert!(matches!(
            AiAssistant::test_connection(&empty_agy),
            Err(AiError::EmptyResponse { .. })
        ));

        let slow_sh = tmp.path().join("slow.sh");
        fs::write(&slow_sh, "#!/bin/sh\nsleep 5\n").unwrap();
        fs::set_permissions(&slow_sh, fs::Permissions::from_mode(0o755)).unwrap();
        let slow_agy = AiSettings {
            provider: AiProviderKind::GeminiAgy,
            agy_binary: slow_sh.to_string_lossy().to_string(),
            timeout_agy_secs: 1,
            ..Default::default()
        };
        let t_start = Instant::now();
        assert!(matches!(
            AiAssistant::test_connection(&slow_agy),
            Err(AiError::Timeout { .. })
        ));
        assert!(t_start.elapsed() < Duration::from_secs(4));
    }
}

#[test]
fn t5_providers_oauth_refresh_edge_cases() {
    let mut empty_acct = make_hosting_account(
        HostingProviderKind::GitHub,
        "GitHub",
        "https://github.com",
        "u",
        "",
        true,
    );
    assert!(HostingIntegration::refresh_oauth_token(&mut empty_acct, "", "").is_err());

    let mut self_acct = make_hosting_account(
        HostingProviderKind::SelfHostedGit,
        "Custom",
        "https://git.corp.local",
        "u",
        "tok",
        true,
    );
    assert!(HostingIntegration::refresh_oauth_token(&mut self_acct, "", "").is_err());

    let mut no_exp = make_hosting_account(
        HostingProviderKind::GitLab,
        "GitLab",
        "https://gitlab.com",
        "u",
        "tok",
        true,
    );
    no_exp.refresh_token = "ref".into();
    no_exp.expires_at = None;
    assert!(!HostingIntegration::check_or_refresh_token(&mut no_exp).unwrap());
}
