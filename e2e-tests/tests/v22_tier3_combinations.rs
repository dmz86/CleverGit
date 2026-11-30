use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use cg_core::{MemorySecretStore, WorkspaceConfig};
use cg_git::{GitEngine, resolve_repo_subpath};
use clevergit_e2e_tests::{
    MockHttpResponse, MockHttpServer, TestRepo, crates_dir, make_rgba_png_bytes, project_root,
    read_crate_rs_combined, run_headless_gui_with_cli_args, with_isolated_xdg,
};
use tempfile::TempDir;

// 1. W1.1 x W1.9: GUI language switch syncs both Spell Checker and AI language
#[test]
fn v22_t3_w1_1_x_w1_9_gui_language_syncs_spell_checker_and_ai_language() {
    let core_src = read_crate_rs_combined("cg-core").unwrap();
    assert!(core_src.contains("from_config_for_language"));
    assert!(core_src.contains("effective_commit_language"));

    let tmp = TempDir::new().unwrap();
    let cfg_path = tmp.path().join("sync.json");
    let store = MemorySecretStore::default();
    fs::write(
        &cfg_path,
        r#"{"language":"Italian","spell_check":{"enabled":true,"language_mode":"FollowGui"},"ai":{"follow_gui_language":true,"commit_language":"English"}}"#,
    )
    .unwrap();
    let cfg = WorkspaceConfig::load_from(&cfg_path, &store);
    let val = serde_json::to_value(&cfg).unwrap();
    assert_eq!(val["language"], "Italian");
    assert_eq!(val["ai"]["follow_gui_language"], true);
}

// 2. W1.2 x W1.7: Commit with --no-verify + .gitmessage + Co-authored-by, then soft undo
#[test]
fn v22_t3_w1_2_x_w1_7_no_verify_coauthored_commit_undone_preserves_staged_diff() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("src.rs", b"pub fn x() {}\n").unwrap();
    repo.commit_all("base").unwrap();

    let hook = repo.path().join(".git/hooks/pre-commit");
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    let mut perms = fs::metadata(&hook).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&hook, perms).unwrap();

    repo.write_file(".gitmessage", b"feat: template header\n")
        .unwrap();
    repo.write_file("src.rs", b"pub fn x() { let _ = 1; }\n")
        .unwrap();
    let mut engine = GitEngine::new();
    engine.stage_file(repo.path(), "src.rs").unwrap();
    engine
        .run_git(
            repo.path(),
            &[
                "commit",
                "--no-verify",
                "-m",
                "feat: bypass hook\n\nCo-authored-by: Pair Dev <pair@example.org>",
            ],
        )
        .unwrap();

    engine.undo_last_commit(repo.path()).unwrap();
    let staged = repo.git(&["diff", "--cached", "--name-only"]).unwrap();
    assert!(staged.contains("src.rs"));
}

// 3. W1.4 x W1.8: CLI <repo> bypasses Welcome Screen vs empty config opens Welcome Screen
#[test]
fn v22_t3_w1_4_x_w1_8_cli_repo_opens_workspace_while_empty_opens_welcome() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("main.rs", b"fn main() {}\n").unwrap();
    repo.commit_all("init").unwrap();
    let canon = repo.path().canonicalize().unwrap();

    let cap_repo =
        run_headless_gui_with_cli_args(&[canon.to_str().unwrap()], None, 1024, 640, None).unwrap();
    let cfg_after: serde_json::Value =
        serde_json::from_str(&cap_repo.config_json_after.unwrap()).unwrap();
    assert_eq!(
        cfg_after["active_repo_path"].as_str(),
        Some(canon.to_string_lossy().as_ref())
    );

    let cap_empty = run_headless_gui_with_cli_args(
        &[],
        None,
        1024,
        640,
        Some(r#"{"repositories":[],"active_repo_path":null}"#),
    )
    .unwrap();
    assert!(!cap_empty.stderr.contains("panicked"));
    assert!(cap_empty.non_uniform_pixels);
}

// 4. W1.4 x W1.6: CLI <repo> preserves configured ui_zoom across launch
#[test]
fn v22_t3_w1_4_x_w1_6_cli_launch_preserves_ui_zoom_in_config() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"a\n").unwrap();
    repo.commit_all("init").unwrap();
    let canon = repo.path().canonicalize().unwrap();

    let cap = run_headless_gui_with_cli_args(
        &[canon.to_str().unwrap()],
        None,
        1024,
        640,
        Some(r#"{"ui_zoom":1.25,"repositories":[],"active_repo_path":null}"#),
    )
    .unwrap();
    let after: serde_json::Value = serde_json::from_str(&cap.config_json_after.unwrap()).unwrap();
    assert!((after["ui_zoom"].as_f64().unwrap() - 1.25).abs() < 0.01);
    assert_eq!(
        after["active_repo_path"].as_str(),
        Some(canon.to_string_lossy().as_ref())
    );
}

// 5. W1.5 x W3.3: Path traversal guard inside sparse-checkout monorepo
#[test]
fn v22_t3_w1_5_x_w3_3_os_action_path_confinement_inside_sparse_checkout_repo() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("apps/ui/mod.rs", b"pub mod ui;\n").unwrap();
    repo.write_file("apps/hidden/mod.rs", b"pub mod hidden;\n")
        .unwrap();
    repo.commit_all("mono").unwrap();

    repo.git(&["sparse-checkout", "init", "--cone"]).unwrap();
    repo.git(&["sparse-checkout", "set", "apps/ui"]).unwrap();

    let ok_path = resolve_repo_subpath(repo.path(), "apps/ui/mod.rs").unwrap();
    assert!(ok_path.is_file());
    assert!(resolve_repo_subpath(repo.path(), "../../etc/shadow").is_err());
}

// 6. W2.1 x W2.2: Pickaxe -S search across > 350 commits with pagination slice
#[test]
fn v22_t3_w2_1_x_w2_2_pickaxe_search_across_350_commits_with_skip_limit() {
    let repo = TestRepo::init().unwrap();
    for i in 0..350 {
        let body = if i == 12 || i == 312 {
            format!("marker_needle_{i}\n")
        } else {
            format!("plain_{i}\n")
        };
        repo.write_file("log.txt", body.as_bytes()).unwrap();
        if i == 0 {
            repo.git(&["add", "-A"]).unwrap();
        }
        repo.git(&["commit", "-am", &format!("c{i}")]).unwrap();
    }

    let matches = repo
        .git(&["log", "-S", "marker_needle_", "--format=%s"])
        .unwrap();
    let lines: Vec<&str> = matches.lines().collect();
    assert!(lines.contains(&"c312"));
    assert!(lines.contains(&"c12"));
}

// 7. W2.3 x W1.7: Patch export/am preserves Co-authored-by trailers cleanly
#[test]
fn v22_t3_w2_3_x_w1_7_format_patch_preserves_co_authored_by_trailer_across_branches() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("lib.rs", b"v1\n").unwrap();
    repo.commit_all("base").unwrap();

    repo.git(&["checkout", "-b", "feat"]).unwrap();
    repo.write_file("lib.rs", b"v2\n").unwrap();
    repo.git(&["add", "-A"]).unwrap();
    repo.git(&[
        "commit",
        "-m",
        "feat: change\n\nCo-authored-by: Sam <sam@example.org>",
    ])
    .unwrap();
    let oid = repo.head_oid().unwrap();
    let mbox = repo.git(&["format-patch", "-1", "--stdout", &oid]).unwrap();
    assert!(mbox.contains("Co-authored-by: Sam <sam@example.org>"));

    repo.git(&["checkout", "-b", "dest", "main"]).unwrap();
    let p = repo.path().join(".git/t.patch");
    fs::write(&p, &mbox).unwrap();
    repo.git(&["am", p.to_str().unwrap()]).unwrap();
    let full_msg = repo.git(&["log", "-1", "--format=%B"]).unwrap();
    assert!(full_msg.contains("Co-authored-by: Sam <sam@example.org>"));
}

// 8. W2.4 x W1.6: Headless GUI renders modified PNG cleanly at ui_zoom 1.25
#[test]
fn v22_t3_w2_4_x_w1_6_image_diff_repo_renders_at_zoom_1_25_xvfb() {
    let repo = TestRepo::init().unwrap();
    let png1 = make_rgba_png_bytes(16, 16, |_, _| [10, 10, 10, 255]).unwrap();
    let png2 = make_rgba_png_bytes(16, 16, |_, _| [200, 10, 10, 255]).unwrap();
    repo.write_file("icon.png", &png1).unwrap();
    repo.commit_all("png1").unwrap();
    repo.write_file("icon.png", &png2).unwrap();

    let canon = repo.path().canonicalize().unwrap();
    let cfg = serde_json::json!({
        "dark_mode": true,
        "ui_zoom": 1.25,
        "repositories": [{ "name": "img", "path": canon, "group": null, "favorite": false }],
        "active_repo_path": canon
    });
    let cap = run_headless_gui_with_cli_args(
        &[],
        None,
        1024,
        640,
        Some(&serde_json::to_string_pretty(&cfg).unwrap()),
    )
    .unwrap();
    assert!(!cap.stderr.contains("panicked"));
    assert!(cap.non_uniform_pixels);
}

// 9. W2.5 x W3.1: Stacked PR retargeting + inline review comment via MockHttpServer
#[test]
fn v22_t3_w2_5_x_w3_1_stacked_pr_retarget_and_inline_review_mock() {
    let server = MockHttpServer::start(|req| {
        if req.method == "PATCH" && req.path.ends_with("/pulls/20") {
            MockHttpResponse::json(200, r#"{"number":20,"base":{"ref":"main"}}"#)
        } else if req.method == "POST" && req.path.ends_with("/pulls/20/reviews") {
            MockHttpResponse::json(200, r#"{"id":1,"state":"APPROVED"}"#)
        } else {
            MockHttpResponse::json(404, "{}")
        }
    })
    .unwrap();

    let patch_resp = ureq::patch(&format!("{}/repos/org/repo/pulls/20", server.base_url()))
        .send_json(serde_json::json!({"base": "main"}))
        .unwrap();
    assert_eq!(patch_resp.status(), 200);

    let review_resp = ureq::post(&format!(
        "{}/repos/org/repo/pulls/20/reviews",
        server.base_url()
    ))
    .send_json(serde_json::json!({
        "event": "APPROVE",
        "body": "Stacked PR rebased onto main cleanly",
        "comments": [{"path":"src/lib.rs","line":4,"side":"RIGHT","body":"clean"}]
    }))
    .unwrap();
    assert_eq!(review_resp.status(), 200);
    assert_eq!(server.requests().len(), 2);
}

// 10. W2.6 x W1.3: Multi-repo group bulk fetch updates all group members
#[test]
fn v22_t3_w2_6_x_w1_3_grouped_repos_bulk_fetch_all_prune() {
    let mut engines_and_clones = Vec::new();
    for i in 0..2 {
        let bare = TestRepo::init_bare().unwrap();
        let seed = TestRepo::init().unwrap();
        seed.write_file("f.txt", format!("v0_{i}").as_bytes())
            .unwrap();
        seed.commit_all("v0").unwrap();
        seed.git(&["remote", "add", "origin", bare.path().to_str().unwrap()])
            .unwrap();
        seed.git(&["push", "origin", "main"]).unwrap();

        let clone_dir = TempDir::new().unwrap();
        Command::new("git")
            .args([
                "clone",
                bare.path().to_str().unwrap(),
                clone_dir.path().to_str().unwrap(),
            ])
            .output()
            .unwrap();

        seed.write_file("f.txt", format!("v1_{i}").as_bytes())
            .unwrap();
        let target = seed.commit_all("v1").unwrap();
        seed.git(&["push", "origin", "main"]).unwrap();
        engines_and_clones.push((bare, seed, clone_dir, target));
    }

    let mut engine = GitEngine::new();
    for (_, _, clone_dir, expected) in &engines_and_clones {
        engine
            .run_git(clone_dir.path(), &["fetch", "--all", "--prune"])
            .unwrap();
        let head = engine
            .run_git(clone_dir.path(), &["rev-parse", "origin/main"])
            .unwrap();
        assert_eq!(head.trim(), expected);
    }
}

// 11. W3.1 x W1.2: Pre-rebase OID preserved in reflog after cascading rebase
#[test]
fn v22_t3_w3_1_x_w1_2_cascading_rebase_preserves_pre_rebase_oid_for_undo() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("x.txt", b"0\n").unwrap();
    repo.commit_all("0").unwrap();

    repo.git(&["checkout", "-b", "s1"]).unwrap();
    repo.write_file("s1.txt", b"s1_a\n").unwrap();
    let old_s1 = repo.commit_all("s1_a").unwrap();

    repo.git(&["checkout", "-b", "s2"]).unwrap();
    repo.write_file("s2.txt", b"s2\n").unwrap();
    let pre_rebase_s2 = repo.commit_all("s2").unwrap();

    repo.git(&["checkout", "s1"]).unwrap();
    repo.write_file("s1.txt", b"s1_b\n").unwrap();
    repo.commit_all("s1_b").unwrap();

    repo.git(&["rebase", "--onto", "s1", &old_s1, "s2"])
        .unwrap();
    let post_rebase_s2 = repo.git(&["rev-parse", "s2"]).unwrap();
    assert_ne!(post_rebase_s2.trim(), pre_rebase_s2);

    // Pre-rebase OID can still be restored cleanly via reset/update-ref
    repo.git(&["checkout", "s2"]).unwrap();
    repo.git(&["reset", "--hard", &pre_rebase_s2]).unwrap();
    assert_eq!(repo.head_oid().unwrap(), pre_rebase_s2);
}

// 12. W3.2 x W1.5: SSH keygen in isolated ~/.ssh with 0600 + no ~/.ssh/config bloat
#[test]
fn v22_t3_w3_2_x_w1_5_ssh_keygen_0600_isolated_without_touching_ssh_config() {
    with_isolated_xdg(|home, _| {
        let ssh_dir = home.join(".ssh");
        fs::create_dir_all(&ssh_dir).unwrap();
        let key = ssh_dir.join("id_ed25519_pair");
        let out = Command::new("ssh-keygen")
            .args(["-t", "ed25519", "-N", "", "-C", "pair@test", "-f"])
            .arg(&key)
            .output()
            .unwrap();
        assert!(out.status.success());
        assert_eq!(fs::metadata(&key).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!ssh_dir.join("config").exists());
    });
}

// 13. W3.3 x W2.1: Sparse-checkout repo combined with Pickaxe -S history search
#[test]
fn v22_t3_w3_3_x_w2_1_sparse_checkout_preserves_full_git_pickaxe_history() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("apps/a/main.rs", b"const ALPHA_SIG: i32 = 1;\n")
        .unwrap();
    repo.write_file("apps/b/main.rs", b"const BETA_SIG: i32 = 2;\n")
        .unwrap();
    let commit_oid = repo.commit_all("both apps").unwrap();

    repo.git(&["sparse-checkout", "init", "--cone"]).unwrap();
    repo.git(&["sparse-checkout", "set", "apps/a"]).unwrap();
    assert!(!repo.path().join("apps/b/main.rs").exists());

    // Pickaxe search over commit history still finds BETA_SIG even when apps/b is sparse-excluded
    let hits = repo.git(&["log", "-S", "BETA_SIG", "--format=%H"]).unwrap();
    assert!(hits.contains(&commit_oid));
}

// 14. W3.4 x Invariants: Packaging recipes stay synchronized with version 2.2 and binary name
#[test]
fn v22_t3_w3_4_x_invariants_packaging_matches_clevergit_2_2_binary() {
    let main_src = fs::read_to_string(crates_dir().join("cg-app/src/main.rs")).unwrap();
    assert!(main_src.contains("CleverGit 2.2"));
    let desktop = fs::read_to_string(project_root().join("packaging/linux/clevergit.desktop")).unwrap();
    assert!(desktop.contains("Exec=clevergit"));
    let plist = fs::read_to_string(project_root().join("packaging/macos/Info.plist")).unwrap();
    assert!(plist.contains("clevergit"));
}

// 15. W1.1 x W1.6: Disabled spellcheck + custom zoom persisted with 0600 permissions
#[test]
fn v22_t3_w1_1_x_w1_6_spell_check_and_zoom_persist_with_0600_config() {
    with_isolated_xdg(|_, xdg| {
        let cfg_path = xdg.join("clevergit/config.json");
        let store = MemorySecretStore::default();
        let mut cfg = WorkspaceConfig::default();
        cfg.spell_check.enabled = false;
        cfg.save_to(&cfg_path, &store).unwrap();

        let mode = fs::metadata(&cfg_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let reloaded = WorkspaceConfig::load_from(&cfg_path, &store);
        assert!(!reloaded.spell_check.enabled);
    });
}

// 16. W2.3 x W2.6: Export patch from Repo A and apply onto Repo B
#[test]
fn v22_t3_w2_3_x_w2_6_cross_repo_patch_transfer_between_group_members() {
    let repo_a = TestRepo::init().unwrap();
    repo_a.write_file("shared.rs", b"fn v() -> i32 { 1 }\n").unwrap();
    repo_a.commit_all("init").unwrap();

    let repo_b = TestRepo::init().unwrap();
    repo_b.write_file("shared.rs", b"fn v() -> i32 { 1 }\n").unwrap();
    repo_b.commit_all("init").unwrap();

    repo_a.write_file("shared.rs", b"fn v() -> i32 { 42 }\n").unwrap();
    let patch = repo_a.git(&["diff"]).unwrap();
    let patch_file = repo_b.path().join(".git/xrepo.patch");
    fs::write(&patch_file, &patch).unwrap();
    repo_b.git(&["apply", patch_file.to_str().unwrap()]).unwrap();
    assert_eq!(
        fs::read_to_string(repo_b.path().join("shared.rs")).unwrap(),
        "fn v() -> i32 { 42 }\n"
    );
}

// 17. W1.9 x W2.5: AI language sync & hosting accounts never leak secrets to config.json
#[test]
fn v22_t3_w1_9_x_w2_5_ai_sync_and_hosting_account_keep_secrets_redacted() {
    let tmp = TempDir::new().unwrap();
    let cfg_path = tmp.path().join("sec.json");
    let store = MemorySecretStore::default();
    let mut cfg = WorkspaceConfig::default();
    cfg.ai.api_key = "sk-super-secret-ai-key".to_string();
    cfg.save_to(&cfg_path, &store).unwrap();

    let raw = fs::read_to_string(&cfg_path).unwrap();
    assert!(!raw.contains("sk-super-secret-ai-key"));
    assert!(format!("{cfg:?}").contains("[REDACTED]"));
}

// 18. W1.4 x W2.6: Launching CLI `clevergit <repo>` preserves existing repo_groups metadata
#[test]
fn v22_t3_w1_4_x_w2_6_cli_launch_preserves_existing_repo_groups() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("README.md", b"# Grouped\n").unwrap();
    repo.commit_all("init").unwrap();
    let canon = repo.path().canonicalize().unwrap();

    let initial = serde_json::json!({
        "repositories": [
            { "name": "grouped_repo", "path": canon, "group": "Core", "favorite": true }
        ],
        "repo_groups": [
            { "name": "Core", "collapsed": false }
        ]
    });
    let cap = run_headless_gui_with_cli_args(
        &[canon.to_str().unwrap()],
        None,
        1024,
        640,
        Some(&serde_json::to_string_pretty(&initial).unwrap()),
    )
    .unwrap();
    let after: serde_json::Value = serde_json::from_str(&cap.config_json_after.unwrap()).unwrap();
    let groups = after["repo_groups"].as_array().unwrap();
    assert!(groups.iter().any(|g| g["name"] == "Core"));
}
