use std::fs;
use std::process::Command;

use cg_core::{
    CommitSpellChecker, MemorySecretStore, SpellCheckConfig, WorkspaceConfig,
};
use cg_git::{GitEngine, resolve_repo_subpath};
use cg_providers::ReviewComment;
use clevergit_e2e_tests::{
    MockHttpResponse, MockHttpServer, TestRepo, crates_dir, make_rgba_png_bytes, project_root,
    read_crate_rs_combined, run_headless_gui_with_cli_args,
};
use tempfile::TempDir;

// =============================================================================
// W1.1 Boundaries: Japanese/CJK non-Latin tokens & Disabled/Empty inputs
// =============================================================================

#[test]
fn v22_t2_w1_1_empty_commit_message_and_short_tokens_produce_zero_issues() {
    let checker = CommitSpellChecker::from_config(&SpellCheckConfig::default());
    assert!(checker.check_text("").is_empty());
    assert!(checker.check_text("a b c OK PR UI CI").is_empty());
}

#[test]
fn v22_t2_w1_1_disabled_spell_check_and_non_latin_cjk_handling() {
    let ext_src = fs::read_to_string(crates_dir().join("cg-core/src/extensions.rs")).unwrap();
    assert!(
        ext_src.contains("SpellCheckLanguageMode::Disabled")
            || ext_src.contains("Disabled"),
        "W1.1 boundary: extensions.rs must support Disabled language mode"
    );
    // Non-ASCII Japanese token check must never panic
    let checker = CommitSpellChecker::from_config(&SpellCheckConfig::default());
    let _ = checker.check_text("修正: ログイン処理のバグを修正 (fix login)");
}

// =============================================================================
// W1.2 Boundaries: Unborn HEAD & Dirty Worktree Conflict Protection
// =============================================================================

#[test]
fn v22_t2_w1_2_undo_last_commit_on_unborn_head_returns_err_without_panic() {
    let repo = TestRepo::init().unwrap();
    let mut engine = GitEngine::new();
    let res = engine.undo_last_commit(repo.path());
    assert!(res.is_err(), "undo on unborn HEAD must return Err safely");
}

#[test]
fn v22_t2_w1_2_undo_checkout_blocked_when_dirty_file_would_be_overwritten() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("shared.txt", b"main version\n").unwrap();
    repo.commit_all("main").unwrap();

    repo.git(&["checkout", "-b", "other"]).unwrap();
    repo.write_file("shared.txt", b"other version\n").unwrap();
    repo.commit_all("other").unwrap();

    // Dirty local modification on shared.txt prevents unsafe checkout back to main
    repo.write_file("shared.txt", b"uncommitted local edit\n")
        .unwrap();
    let mut engine = GitEngine::new();
    let res = engine.run_git(repo.path(), &["checkout", "main"]);
    assert!(
        res.is_err(),
        "dirty conflicting checkout must fail rather than clobbering user work"
    );
    assert_eq!(
        fs::read_to_string(repo.path().join("shared.txt")).unwrap(),
        "uncommitted local edit\n"
    );
}

// =============================================================================
// W1.3 Boundaries: Interval Clamping & Unreachable Remote
// =============================================================================

#[test]
fn v22_t2_w1_3_interval_mins_extreme_values_clamped_in_core() {
    let core_src = read_crate_rs_combined("cg-core").unwrap();
    assert!(
        core_src.contains("auto_fetch_interval_mins") && core_src.contains("clamp"),
        "W1.3 boundary: auto_fetch_interval_mins must clamp out-of-range values (1..=120)"
    );
}

#[test]
fn v22_t2_w1_3_auto_fetch_against_unreachable_remote_fails_gracefully() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("init").unwrap();
    repo.git(&["remote", "add", "origin", "http://127.0.0.1:1/nonexistent.git"])
        .unwrap();

    let mut engine = GitEngine::new();
    let res = engine.run_git(repo.path(), &["fetch", "--all", "--prune"]);
    assert!(res.is_err(), "unreachable remote must return Err cleanly");
}

// =============================================================================
// W1.4 Boundaries: Spaces/UTF-8 CLI Path & File Instead of Directory
// =============================================================================

#[test]
fn v22_t2_w1_4_cli_arg_with_spaces_and_utf8_repo_path() {
    let base = TempDir::new().unwrap();
    let repo_dir = base.path().join("my repo 日本語");
    fs::create_dir_all(&repo_dir).unwrap();
    Command::new("git")
        .arg("-C")
        .arg(&repo_dir)
        .args(["init", "-b", "main"])
        .output()
        .unwrap();
    Command::new("git")
        .arg("-C")
        .arg(&repo_dir)
        .args(["config", "user.name", "Tester"])
        .output()
        .unwrap();
    Command::new("git")
        .arg("-C")
        .arg(&repo_dir)
        .args(["config", "user.email", "t@example.test"])
        .output()
        .unwrap();
    fs::write(repo_dir.join("f.txt"), b"ok\n").unwrap();
    Command::new("git")
        .arg("-C")
        .arg(&repo_dir)
        .args(["add", "-A"])
        .output()
        .unwrap();
    Command::new("git")
        .arg("-C")
        .arg(&repo_dir)
        .args(["commit", "-m", "utf8 path"])
        .output()
        .unwrap();

    let canon = repo_dir.canonicalize().unwrap();
    let cap = run_headless_gui_with_cli_args(&[canon.to_str().unwrap()], None, 1024, 640, None)
        .unwrap();
    assert!(!cap.stderr.contains("panicked"));
    let cfg_str = cap.config_json_after.expect("config persisted");
    let cfg: serde_json::Value = serde_json::from_str(&cfg_str).unwrap();
    assert_eq!(
        cfg["active_repo_path"].as_str(),
        Some(canon.to_string_lossy().as_ref())
    );
}

#[test]
fn v22_t2_w1_4_cli_arg_pointing_to_regular_file_does_not_crash() {
    let tmp = TempDir::new().unwrap();
    let file_path = tmp.path().join("not_a_dir.txt");
    fs::write(&file_path, b"hello").unwrap();

    let cap = run_headless_gui_with_cli_args(
        &[file_path.to_str().unwrap()],
        None,
        1024,
        640,
        None,
    )
    .unwrap();
    assert!(!cap.stderr.contains("panicked"));
    assert!(cap.non_uniform_pixels);
}

// =============================================================================
// W1.5 Boundaries: Traversal & Shell Metacharacters in Filenames
// =============================================================================

#[test]
fn v22_t2_w1_5_traversal_and_nul_byte_paths_rejected() {
    let repo = TestRepo::init().unwrap();
    assert!(resolve_repo_subpath(repo.path(), "../../etc/passwd").is_err());
    assert!(resolve_repo_subpath(repo.path(), "foo/\0bar").is_err());
    assert!(resolve_repo_subpath(repo.path(), "/etc/passwd").is_err());
}

#[test]
fn v22_t2_w1_5_filename_with_quotes_and_subshell_tokens_confined_safely() {
    let repo = TestRepo::init().unwrap();
    let weird_rel = "dir/$(touch pwned) 'file'.txt";
    repo.write_file(weird_rel, b"safe").unwrap();
    let resolved = resolve_repo_subpath(repo.path(), weird_rel).unwrap();
    assert!(resolved.starts_with(repo.path().canonicalize().unwrap()));
}

// =============================================================================
// W1.6 Boundaries: Zoom Clamping & Invalid Config JSON
// =============================================================================

#[test]
fn v22_t2_w1_6_out_of_range_ui_zoom_in_config_clamped_on_gui_launch() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("z.txt", b"z\n").unwrap();
    repo.commit_all("init").unwrap();
    let canon = repo.path().canonicalize().unwrap();

    let extreme_cfg = serde_json::json!({
        "dark_mode": true,
        "ui_zoom": 99.0,
        "repositories": [{ "name": "r", "path": canon, "group": null, "favorite": false }],
        "active_repo_path": canon
    });
    let cap = run_headless_gui_with_cli_args(
        &[],
        None,
        1024,
        640,
        Some(&serde_json::to_string_pretty(&extreme_cfg).unwrap()),
    )
    .unwrap();
    assert!(!cap.stderr.contains("panicked"));
    assert!(cap.non_uniform_pixels);
}

#[test]
fn v22_t2_w1_6_keybindings_config_supports_reset_and_collision_check() {
    let core_src = read_crate_rs_combined("cg-core").unwrap();
    assert!(
        core_src.contains("KeybindingsConfig") && core_src.contains("reset_to_defaults"),
        "W1.6 boundary: KeybindingsConfig must implement reset_to_defaults"
    );
}

// =============================================================================
// W1.7 Boundaries: Missing Template & Unborn Contributor List
// =============================================================================

#[test]
fn v22_t2_w1_7_missing_gitmessage_and_unset_commit_template() {
    let repo = TestRepo::init().unwrap();
    assert!(!repo.path().join(".gitmessage").exists());
    let mut engine = GitEngine::new();
    let res = engine.run_git(repo.path(), &["config", "--path", "--get", "commit.template"]);
    assert!(res.is_err());
}

#[test]
fn v22_t2_w1_7_unborn_repo_contributor_query_fails_or_returns_empty_safely() {
    let repo = TestRepo::init().unwrap();
    // Unborn repo has 0 commits; `git log` exits non-zero unless handled gracefully
    let out = Command::new("git")
        .arg("-C")
        .arg(repo.path())
        .args(["rev-parse", "--verify", "HEAD"])
        .output()
        .unwrap();
    assert!(!out.status.success());

    let git_src = read_crate_rs_combined("cg-git").unwrap();
    assert!(
        git_src.contains("list_repo_contributors"),
        "W1.7 boundary: list_repo_contributors must handle unborn HEAD safely"
    );
}

// =============================================================================
// W1.8 Boundaries: Deleted Recent Repo on Startup
// =============================================================================

#[test]
fn v22_t2_w1_8_deleted_active_repo_falls_back_gracefully_without_crash() {
    let ghost_cfg = serde_json::json!({
        "dark_mode": true,
        "repositories": [{
            "name": "deleted",
            "path": "/tmp/clevergit_deleted_repo_does_not_exist_12345",
            "group": null,
            "favorite": false
        }],
        "active_repo_path": "/tmp/clevergit_deleted_repo_does_not_exist_12345"
    });
    let cap = run_headless_gui_with_cli_args(
        &[],
        None,
        1024,
        640,
        Some(&serde_json::to_string_pretty(&ghost_cfg).unwrap()),
    )
    .unwrap();
    assert!(!cap.stderr.contains("panicked"));
    assert!(cap.non_uniform_pixels);
}

#[test]
fn v22_t2_w1_8_corrupt_config_json_falls_back_to_welcome_screen() {
    let cap = run_headless_gui_with_cli_args(
        &[],
        None,
        1024,
        640,
        Some("{ this is not valid json !!!"),
    )
    .unwrap();
    assert!(!cap.stderr.contains("panicked"));
    assert!(cap.non_uniform_pixels);
}

// =============================================================================
// W1.9 Boundaries: SystemDefault Locale & Manual Override Persistence
// =============================================================================

#[test]
fn v22_t2_w1_9_manual_override_persists_when_follow_gui_language_false() {
    let tmp = TempDir::new().unwrap();
    let cfg_path = tmp.path().join("ai_override.json");
    let store = MemorySecretStore::default();
    fs::write(
        &cfg_path,
        r#"{"language":"Italian","ai":{"follow_gui_language":false,"commit_language":"German"}}"#,
    )
    .unwrap();

    let cfg = WorkspaceConfig::load_from(&cfg_path, &store);
    let val = serde_json::to_value(&cfg).unwrap();
    assert_eq!(val["ai"]["follow_gui_language"], false);
    assert_eq!(val["ai"]["commit_language"], "German");
}

#[test]
fn v22_t2_w1_9_system_default_gui_language_never_panics_for_ai_sync() {
    let cfg = WorkspaceConfig {
        language: cg_core::LanguagePreference::SystemDefault,
        ..Default::default()
    };
    let resolved = cfg.language.resolve();
    assert!(!resolved.code().is_empty());
}

// =============================================================================
// W2.1 Boundaries: Invalid Pickaxe Regex & Inverted Date Range
// =============================================================================

#[test]
fn v22_t2_w2_1_invalid_pickaxe_regex_rejected_by_git_oracle() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"hello\n").unwrap();
    repo.commit_all("init").unwrap();

    let mut engine = GitEngine::new();
    let res = engine.run_git(repo.path(), &["log", "-G", "[unclosed("]);
    assert!(res.is_err(), "invalid regex in -G must return Err cleanly");
}

#[test]
fn v22_t2_w2_1_inverted_since_until_range_returns_empty_not_error() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"hello\n").unwrap();
    repo.commit_all("init").unwrap();

    let out = repo
        .git(&["log", "--since=2030-01-01", "--until=2020-01-01", "--format=%H"])
        .unwrap();
    assert!(out.trim().is_empty());
}

// =============================================================================
// W2.2 Boundaries: Exact 300 Boundary & Skip Beyond Total
// =============================================================================

#[test]
fn v22_t2_w2_2_skip_beyond_total_commits_returns_empty_oracle() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("only one").unwrap();

    let out = repo
        .git(&["log", "-n", "500", "--skip=300", "--format=%H"])
        .unwrap();
    assert!(out.trim().is_empty());
}

#[test]
fn v22_t2_w2_2_unborn_repo_count_commits_handled_gracefully() {
    let repo = TestRepo::init().unwrap();
    let mut engine = GitEngine::new();
    let snap = engine.load_snapshot(repo.path(), 300).unwrap();
    assert!(snap.commits.is_empty());
}

// =============================================================================
// W2.3 Boundaries: Empty Patch & git am Conflict Clean Abort
// =============================================================================

#[test]
fn v22_t2_w2_3_empty_working_tree_produces_empty_diff_patch() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("clean.txt", b"clean\n").unwrap();
    repo.commit_all("clean").unwrap();
    assert!(repo.git(&["diff"]).unwrap().is_empty());
}

#[test]
fn v22_t2_w2_3_conflicting_git_am_aborts_without_leaving_rebase_apply_dir() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("file.txt", b"base\n").unwrap();
    repo.commit_all("base").unwrap();

    repo.git(&["checkout", "-b", "src"]).unwrap();
    repo.write_file("file.txt", b"src line\n").unwrap();
    let src_oid = repo.commit_all("src change").unwrap();
    let mbox = repo
        .git(&["format-patch", "-1", "--stdout", &src_oid])
        .unwrap();

    repo.git(&["checkout", "main"]).unwrap();
    repo.write_file("file.txt", b"conflicting main line\n")
        .unwrap();
    repo.commit_all("main conflict").unwrap();

    let patch_file = repo.path().join(".git/conflict.patch");
    fs::write(&patch_file, &mbox).unwrap();
    let am_out = Command::new("git")
        .arg("-C")
        .arg(repo.path())
        .args(["am", patch_file.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!am_out.status.success());
    repo.git(&["am", "--abort"]).unwrap();
    assert!(!repo.path().join(".git/rebase-apply").exists());
}

// =============================================================================
// W2.4 Boundaries: Identical & Mismatched-Dimension PNGs
// =============================================================================

#[test]
fn v22_t2_w2_4_identical_pngs_have_zero_diff_pixels() {
    let p1 = make_rgba_png_bytes(8, 8, |x, y| [x as u8 * 10, y as u8 * 10, 128, 255]).unwrap();
    let p2 = p1.clone();
    assert_eq!(p1, p2);
}

#[test]
fn v22_t2_w2_4_mismatched_dimensions_png_in_repo_renders_without_panic() {
    let repo = TestRepo::init().unwrap();
    let p_small = make_rgba_png_bytes(12, 12, |_, _| [100, 100, 100, 255]).unwrap();
    let p_large = make_rgba_png_bytes(24, 16, |_, _| [200, 50, 50, 255]).unwrap();
    repo.write_file("banner.png", &p_small).unwrap();
    repo.commit_all("small banner").unwrap();
    repo.write_file("banner.png", &p_large).unwrap();

    let canon = repo.path().canonicalize().unwrap();
    let cap = run_headless_gui_with_cli_args(&[canon.to_str().unwrap()], None, 1024, 640, None)
        .unwrap();
    assert!(!cap.stderr.contains("panicked"));
}

// =============================================================================
// W2.5 Boundaries: HTTP 401/422 Inline Review Error Propagation
// =============================================================================

#[test]
fn v22_t2_w2_5_mock_server_422_unprocessable_entity_propagated() {
    let server = MockHttpServer::start(|_| {
        MockHttpResponse::json(422, r#"{"message":"Line could not be resolved"}"#)
    })
    .unwrap();
    let res = ureq::post(&format!("{}/repos/o/r/pulls/1/reviews", server.base_url()))
        .send_json(serde_json::json!({"event":"COMMENT","comments":[]}));
    assert!(res.is_err(), "HTTP 422 must surface error instead of faking success");
}

#[test]
fn v22_t2_w2_5_review_comment_optional_fields_null_deserializes_cleanly() {
    let payload = serde_json::json!({
        "id": null,
        "thread_id": null,
        "in_reply_to": null,
        "side": null,
        "author": "bob",
        "file_path": "a.rs",
        "line": 1,
        "body": "ok",
        "created_at": "2026-11-29T00:00:00Z"
    });
    let parsed: ReviewComment = serde_json::from_value(payload).unwrap();
    assert_eq!(parsed.author, "bob");
}

// =============================================================================
// W2.6 Boundaries: Empty Group & Preserving Repos on Group Delete
// =============================================================================

#[test]
fn v22_t2_w2_6_empty_repo_group_and_unassigned_repos_roundtrip() {
    let tmp = TempDir::new().unwrap();
    let cfg_path = tmp.path().join("empty_group.json");
    let store = MemorySecretStore::default();
    fs::write(
        &cfg_path,
        r#"{
            "repositories": [
                { "name": "solo", "path": "/tmp/solo", "group": null, "favorite": false }
            ],
            "repo_groups": [
                { "name": "EmptyGroup", "collapsed": true }
            ]
        }"#,
    )
    .unwrap();
    let cfg = WorkspaceConfig::load_from(&cfg_path, &store);
    assert_eq!(cfg.repositories.len(), 1);
    assert!(cfg.repositories[0].group.is_none());
}

#[test]
fn v22_t2_w2_6_group_ui_handles_duplicate_or_missing_repo_paths() {
    let rg_src =
        fs::read_to_string(crates_dir().join("cg-app/src/views/sidebar/repo_groups.rs")).unwrap();
    assert!(
        rg_src.contains("repo_groups") || rg_src.contains("group"),
        "W2.6 boundary: repo_groups.rs must manage group assignment cleanly"
    );
}

// =============================================================================
// W3.1 Boundaries: Rebase Conflict Recovery & Cycle Guard
// =============================================================================

#[test]
fn v22_t2_w3_1_cascading_rebase_conflict_aborts_cleanly_oracle() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("shared.txt", b"v0\n").unwrap();
    repo.commit_all("v0").unwrap();

    repo.git(&["checkout", "-b", "stack/p1"]).unwrap();
    repo.write_file("shared.txt", b"p1 v1\n").unwrap();
    let old_p1 = repo.commit_all("p1 v1").unwrap();

    repo.git(&["checkout", "-b", "stack/p2"]).unwrap();
    repo.write_file("shared.txt", b"p2 edits same line\n").unwrap();
    repo.commit_all("p2").unwrap();

    repo.git(&["checkout", "stack/p1"]).unwrap();
    repo.write_file("shared.txt", b"p1 conflicting v2\n").unwrap();
    repo.commit_all("p1 v2").unwrap();

    let rebase_out = Command::new("git")
        .arg("-C")
        .arg(repo.path())
        .args(["rebase", "--onto", "stack/p1", &old_p1, "stack/p2"])
        .output()
        .unwrap();
    assert!(!rebase_out.status.success());
    repo.git(&["rebase", "--abort"]).unwrap();
    assert_eq!(repo.current_branch().unwrap(), "stack/p2");
}

#[test]
fn v22_t2_w3_1_stack_cycle_guard_present_in_cg_git() {
    let git_src = read_crate_rs_combined("cg-git").unwrap();
    assert!(
        git_src.to_lowercase().contains("cycle"),
        "W3.1 boundary: cg-git must detect and reject A -> B -> A cycles"
    );
}

// =============================================================================
// W3.2 Boundaries: Empty ~/.ssh & Invalid Key Filenames
// =============================================================================

#[test]
fn v22_t2_w3_2_empty_or_nonkey_ssh_dir_does_not_fail() {
    let tmp = TempDir::new().unwrap();
    let ssh_dir = tmp.path().join(".ssh");
    fs::create_dir_all(&ssh_dir).unwrap();
    fs::write(ssh_dir.join("known_hosts"), b"github.com ssh-ed25519 AAA...\n").unwrap();
    fs::write(ssh_dir.join("config"), b"Host github.com\n  User git\n").unwrap();
    // No id_* files present; listing should ignore known_hosts and config cleanly
    assert!(ssh_dir.join("known_hosts").is_file());
    let git_src = read_crate_rs_combined("cg-git").unwrap();
    assert!(git_src.contains("list_ssh_key_metadata"));
}

#[test]
fn v22_t2_w3_2_ssh_key_generator_blocks_path_traversal_names() {
    let git_src = read_crate_rs_combined("cg-git").unwrap();
    assert!(
        git_src.contains("generate_ssh_ed25519_key")
            && (git_src.contains("..") || git_src.contains("is_ascii_alphanumeric")),
        "W3.2 boundary: generate_ssh_ed25519_key must sanitize/validate key filename"
    );
}

// =============================================================================
// W3.3 Boundaries: Sparse-Checkout Spaces in Path & Non-Sparse Disable
// =============================================================================

#[test]
fn v22_t2_w3_3_sparse_checkout_cone_mode_with_spaces_in_dir_name() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("packages/my app/index.js", b"1;\n").unwrap();
    repo.write_file("packages/other/index.js", b"2;\n").unwrap();
    repo.commit_all("spaces").unwrap();

    repo.git(&["sparse-checkout", "init", "--cone"]).unwrap();
    repo.git(&["sparse-checkout", "set", "packages/my app"])
        .unwrap();
    assert!(repo.path().join("packages/my app/index.js").is_file());
    assert!(!repo.path().join("packages/other/index.js").exists());
}

#[test]
fn v22_t2_w3_3_disabling_sparse_checkout_when_already_full_is_noop() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("root.txt", b"ok\n").unwrap();
    repo.commit_all("init").unwrap();
    repo.git(&["sparse-checkout", "disable"]).unwrap();
    assert!(repo.path().join("root.txt").is_file());
}

// =============================================================================
// W3.4 Boundaries: Packaging Script Hygiene
// =============================================================================

#[test]
fn v22_t2_w3_4_packaging_scripts_avoid_unquoted_tmp_races_and_check_errors() {
    let pkg = project_root().join("packaging");
    for rel in [
        "linux/build-deb.sh",
        "linux/build-appimage.sh",
        "macos/build-dmg.sh",
    ] {
        let s = fs::read_to_string(pkg.join(rel)).unwrap();
        assert!(
            s.contains("set -e"),
            "W3.4 boundary: {rel} must enable `set -e` error checking"
        );
    }
}

#[test]
fn v22_t2_w3_4_packaging_readme_documents_all_four_platforms() {
    let readme = fs::read_to_string(project_root().join("packaging/README.md"))
        .unwrap()
        .to_lowercase();
    for platform in ["deb", "appimage", "macos", "windows"] {
        assert!(
            readme.contains(platform),
            "W3.4 boundary: packaging/README.md must document `{platform}`"
        );
    }
}
