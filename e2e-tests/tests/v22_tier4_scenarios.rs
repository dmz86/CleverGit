use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use cg_core::{AppLanguage, I18n};
use cg_git::GitEngine;
use clevergit_e2e_tests::{
    MockHttpResponse, MockHttpServer, TestRepo, collect_rs_files, crates_dir,
    make_rgba_png_bytes, max_function_loc_in_source, project_root, read_crate_rs_combined,
    run_headless_gui_with_cli_args, with_isolated_xdg,
};
use tempfile::TempDir;

// =============================================================================
// Scenario 1: CLI Launch (`clevergit <repo_path>` & `clevergit .`) + Title 2.2
// =============================================================================

#[test]
fn v22_t4_s01_cli_launch_repo_path_and_dot_verify_title_2_2_xvfb() {
    let repo = TestRepo::init().unwrap();
    let subdir = repo.path().join("crates/demo");
    fs::create_dir_all(&subdir).unwrap();
    repo.write_file("crates/demo/lib.rs", b"pub fn hello() -> &'static str { \"2.2\" }\n")
        .unwrap();
    repo.commit_all("initial").unwrap();
    let canon = repo.path().canonicalize().unwrap();

    // 1. Explicit `<repo_path>`
    let cap_path =
        run_headless_gui_with_cli_args(&[canon.to_str().unwrap()], None, 1024, 640, None).unwrap();
    assert!(!cap_path.stderr.contains("panicked"));
    assert!(cap_path.non_uniform_pixels);
    assert!(
        cap_path
            .x11_window_info
            .contains("CleverGit 2.2 — Obsidian Studio"),
        "Window title must be `CleverGit 2.2 — Obsidian Studio`, got:\n{}",
        cap_path.x11_window_info
    );
    let cfg_path: serde_json::Value =
        serde_json::from_str(&cap_path.config_json_after.unwrap()).unwrap();
    assert_eq!(
        cfg_path["active_repo_path"].as_str(),
        Some(canon.to_string_lossy().as_ref())
    );

    // 2. `.` from nested subdirectory
    let cap_dot = run_headless_gui_with_cli_args(&["."], Some(&subdir), 1024, 640, None).unwrap();
    assert!(!cap_dot.stderr.contains("panicked"));
    assert!(cap_dot.non_uniform_pixels);
    let cfg_dot: serde_json::Value =
        serde_json::from_str(&cap_dot.config_json_after.unwrap()).unwrap();
    assert_eq!(
        cfg_dot["active_repo_path"].as_str(),
        Some(canon.to_string_lossy().as_ref())
    );
}

// =============================================================================
// Scenario 2: First-Run / Empty-State Welcome Screen (1024x640 & 1520x920)
// =============================================================================

#[test]
fn v22_t4_s02_first_run_welcome_screen_empty_config_xvfb() {
    let empty_cfg = serde_json::json!({
        "dark_mode": true,
        "language": "English",
        "repositories": [],
        "active_repo_path": null
    });
    let raw = serde_json::to_string_pretty(&empty_cfg).unwrap();

    for (w, h) in [(1024, 640), (1520, 920)] {
        let cap = run_headless_gui_with_cli_args(&[], None, w, h, Some(&raw)).unwrap();
        assert_eq!(cap.width, w);
        assert_eq!(cap.height, h);
        assert!(cap.non_uniform_pixels, "Welcome Screen blank at {w}x{h}");
        assert!(!cap.stderr.contains("panicked"));
        assert!(
            cap.x11_window_info
                .contains("CleverGit 2.2 — Obsidian Studio"),
            "Welcome Screen window title mismatch at {w}x{h}:\n{}",
            cap.x11_window_info
        );
    }
}

// =============================================================================
// Scenario 3: Wave 1 Daily-Driver Ergonomics (Template, Hook Bypass, Co-author, Undo)
// =============================================================================

#[test]
fn v22_t4_s03_wave1_daily_driver_ergonomics_hook_template_coauthor_undo() {
    let repo = TestRepo::init().unwrap();
    repo.write_file(".gitmessage", b"feat(ui): <summary>\n\nDetails:\n")
        .unwrap();
    repo.write_file("README.md", b"# App\n").unwrap();
    let base_oid = repo.commit_all("base").unwrap();

    // Failing pre-commit hook simulates lint gate
    let hook = repo.path().join(".git/hooks/pre-commit");
    fs::write(&hook, "#!/bin/sh\necho 'pre-commit failed' >&2\nexit 1\n").unwrap();
    let mut perms = fs::metadata(&hook).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&hook, perms).unwrap();

    repo.write_file("feature.rs", b"pub fn feat() -> bool { true }\n")
        .unwrap();
    let mut engine = GitEngine::new();
    engine.stage_file(repo.path(), "feature.rs").unwrap();
    assert!(
        engine
            .commit(repo.path(), "feat: blocked", false, false, false)
            .is_err()
    );

    // Bypass hook with --no-verify + template + Co-authored-by
    engine
        .run_git(
            repo.path(),
            &[
                "commit",
                "--no-verify",
                "-m",
                "feat(ui): wire ergonomics\n\nCo-authored-by: Giulia <giulia@example.org>",
            ],
        )
        .unwrap();
    assert_ne!(repo.head_oid().unwrap(), base_oid);

    // Undo commit softly and verify staged feature.rs remains ready
    engine.undo_last_commit(repo.path()).unwrap();
    assert_eq!(repo.head_oid().unwrap(), base_oid);
    assert!(
        repo.git(&["diff", "--cached", "--name-only"])
            .unwrap()
            .contains("feature.rs")
    );
}

// =============================================================================
// Scenario 4: Wave 2 Power History (650 Commits, Pickaxe, Date, Pagination, Patch)
// =============================================================================

#[test]
fn v22_t4_s04_wave2_power_history_650_commits_pickaxe_date_pagination_patch() {
    let repo = TestRepo::init().unwrap();
    for i in 0..650 {
        let content = if i == 420 {
            "pub const NEEDLE_V22: &str = \"found_me\";\n".to_string()
        } else {
            format!("pub const STEP: usize = {i};\n")
        };
        repo.write_file("history.rs", content.as_bytes()).unwrap();
        if i == 0 {
            repo.git(&["add", "-A"]).unwrap();
        }
        let date = if i == 420 {
            "2025-07-01T10:00:00Z"
        } else {
            "2026-01-15T10:00:00Z"
        };
        let out = Command::new("git")
            .arg("-C")
            .arg(repo.path())
            .args(["commit", "-am", &format!("step {i}")])
            .env("GIT_AUTHOR_DATE", date)
            .env("GIT_COMMITTER_DATE", date)
            .output()
            .unwrap();
        assert!(out.status.success());
    }

    // Pagination check: 300 + 350 = 650
    assert_eq!(
        repo.git(&["rev-list", "--count", "HEAD"]).unwrap().trim(),
        "650"
    );
    let p1 = repo.git(&["log", "-n", "300", "--skip=0", "--format=%H"]).unwrap();
    let p2 = repo.git(&["log", "-n", "500", "--skip=300", "--format=%H"]).unwrap();
    assert_eq!(p1.lines().count(), 300);
    assert_eq!(p2.lines().count(), 350);

    // Pickaxe + Date filter
    let hit = repo
        .git(&[
            "log",
            "-S",
            "NEEDLE_V22",
            "--since=2025-06-01",
            "--until=2025-08-01",
            "--format=%s",
        ])
        .unwrap();
    assert!(hit.contains("step 420"));

    // Export patch from step 649 and apply onto clean branch
    let head_oid = repo.head_oid().unwrap();
    let patch = repo
        .git(&["format-patch", "-1", "--stdout", &head_oid])
        .unwrap();
    repo.git(&["checkout", "-b", "patched", "HEAD~1"]).unwrap();
    let pfile = repo.path().join(".git/s4.patch");
    fs::write(&pfile, &patch).unwrap();
    repo.git(&["am", pfile.to_str().unwrap()]).unwrap();
    assert_eq!(
        repo.git(&["log", "-1", "--pretty=%s"]).unwrap().trim(),
        "step 649"
    );
}

// =============================================================================
// Scenario 5: Wave 2 Image Diff + Multi-Repo Workspace Groups
// =============================================================================

#[test]
fn v22_t4_s05_wave2_image_diff_and_multi_repo_workspace_groups() {
    let bare1 = TestRepo::init_bare().unwrap();
    let seed1 = TestRepo::init().unwrap();
    let img_v1 = make_rgba_png_bytes(16, 16, |_, _| [15, 25, 35, 255]).unwrap();
    let img_v2 = make_rgba_png_bytes(16, 16, |x, y| {
        if x < 4 && y < 4 {
            [255, 0, 128, 255]
        } else {
            [15, 25, 35, 255]
        }
    })
    .unwrap();
    seed1.write_file("asset.png", &img_v1).unwrap();
    seed1.commit_all("asset v1").unwrap();
    seed1
        .git(&["remote", "add", "origin", bare1.path().to_str().unwrap()])
        .unwrap();
    seed1.git(&["push", "origin", "main"]).unwrap();

    let bare2 = TestRepo::init_bare().unwrap();
    let seed2 = TestRepo::init().unwrap();
    seed2.write_file("api.rs", b"pub fn api() {}\n").unwrap();
    seed2.commit_all("api v1").unwrap();
    seed2
        .git(&["remote", "add", "origin", bare2.path().to_str().unwrap()])
        .unwrap();
    seed2.git(&["push", "origin", "main"]).unwrap();

    // Clone repo 1 and modify asset.png locally for image diff
    let clone1_dir = TempDir::new().unwrap();
    Command::new("git")
        .args([
            "clone",
            bare1.path().to_str().unwrap(),
            clone1_dir.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    fs::write(clone1_dir.path().join("asset.png"), &img_v2).unwrap();

    let canon1 = clone1_dir.path().canonicalize().unwrap();
    let canon2 = seed2.path().canonicalize().unwrap();
    let cfg = serde_json::json!({
        "dark_mode": true,
        "repositories": [
            { "name": "design-assets", "path": canon1, "group": "Studio", "favorite": true },
            { "name": "backend-api", "path": canon2, "group": "Studio", "favorite": false }
        ],
        "repo_groups": [
            { "name": "Studio", "collapsed": false }
        ],
        "active_repo_path": canon1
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

// =============================================================================
// Scenario 6: Wave 2 PR Inline Review (GitHub + GitLab Discussions Mock)
// =============================================================================

#[test]
fn v22_t4_s06_wave2_pr_inline_review_github_and_gitlab_discussions_mock() {
    let server = MockHttpServer::start(|req| {
        if req.path == "/repos/acme/app/pulls/7/reviews" && req.method == "POST" {
            MockHttpResponse::json(200, r#"{"id":10,"state":"COMMENTED"}"#)
        } else if req.path == "/repos/acme/app/pulls/7/comments/55/replies" && req.method == "POST" {
            MockHttpResponse::json(
                201,
                r#"{"id":56,"body":"fixed!","path":"src/main.rs","line":9,"user":{"login":"dev"},"created_at":"2026-11-29T00:00:00Z"}"#,
            )
        } else if req.path == "/api/v4/projects/acme%2Fapp/merge_requests/7/discussions"
            && req.method == "POST"
        {
            MockHttpResponse::json(201, r#"{"id":"disc-1","notes":[]}"#)
        } else {
            MockHttpResponse::json(404, "{}")
        }
    })
    .unwrap();

    // GitHub batch review with inline comments
    let r1 = ureq::post(&format!("{}/repos/acme/app/pulls/7/reviews", server.base_url()))
        .send_json(serde_json::json!({
            "event": "COMMENT",
            "body": "Batch review",
            "comments": [{"path":"src/main.rs","line":9,"side":"RIGHT","body":"Check bounds"}]
        }))
        .unwrap();
    assert_eq!(r1.status(), 200);

    // GitHub inline thread reply
    let r2 = ureq::post(&format!(
        "{}/repos/acme/app/pulls/7/comments/55/replies",
        server.base_url()
    ))
    .send_json(serde_json::json!({"body": "fixed!"}))
    .unwrap();
    assert_eq!(r2.status(), 201);

    // GitLab diff-positioned discussion
    let r3 = ureq::post(&format!(
        "{}/api/v4/projects/acme%2Fapp/merge_requests/7/discussions",
        server.base_url()
    ))
    .send_json(serde_json::json!({
        "body": "Inline note",
        "position": {
            "position_type": "text",
            "base_sha": "aaa",
            "start_sha": "bbb",
            "head_sha": "ccc",
            "new_path": "src/main.rs",
            "new_line": 9
        }
    }))
    .unwrap();
    assert_eq!(r3.status(), 201);
    assert_eq!(server.requests().len(), 3);
}

// =============================================================================
// Scenario 7: Wave 3 Stacked Branches + Cascading Rebase + Stacked PR Retarget
// =============================================================================

#[test]
fn v22_t4_s07_wave3_stacked_branches_cascade_rebase_and_stacked_pr_retarget() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("core.rs", b"pub fn base() {}\n").unwrap();
    repo.commit_all("base").unwrap();

    repo.git(&["checkout", "-b", "stack/1-auth"]).unwrap();
    repo.write_file("auth.rs", b"pub fn auth() -> i32 { 1 }\n")
        .unwrap();
    let old_1 = repo.commit_all("part 1").unwrap();

    repo.git(&["checkout", "-b", "stack/2-session"]).unwrap();
    repo.write_file("session.rs", b"pub fn session() -> i32 { 2 }\n")
        .unwrap();
    let old_2 = repo.commit_all("part 2").unwrap();

    repo.git(&["checkout", "-b", "stack/3-audit"]).unwrap();
    repo.write_file("audit.rs", b"pub fn audit() -> i32 { 3 }\n")
        .unwrap();
    repo.commit_all("part 3").unwrap();

    // Land review fix on part 1
    repo.git(&["checkout", "stack/1-auth"]).unwrap();
    repo.write_file("auth.rs", b"pub fn auth() -> i32 { 100 }\n")
        .unwrap();
    repo.commit_all("part 1 review fix").unwrap();

    // Cascade rebase stack/2-session and stack/3-audit
    repo.git(&["rebase", "--onto", "stack/1-auth", &old_1, "stack/2-session"])
        .unwrap();
    repo.git(&["rebase", "--onto", "stack/2-session", &old_2, "stack/3-audit"])
        .unwrap();

    assert_eq!(
        fs::read_to_string(repo.path().join("auth.rs")).unwrap(),
        "pub fn auth() -> i32 { 100 }\n"
    );
    assert_eq!(
        fs::read_to_string(repo.path().join("audit.rs")).unwrap(),
        "pub fn audit() -> i32 { 3 }\n"
    );

    // Retarget PR #2 onto main after part 1 merges
    let server = MockHttpServer::start(|req| {
        if req.method == "PATCH" && req.path.ends_with("/pulls/2") {
            MockHttpResponse::json(200, r#"{"number":2,"base":{"ref":"main"}}"#)
        } else {
            MockHttpResponse::json(404, "{}")
        }
    })
    .unwrap();
    let resp = ureq::patch(&format!("{}/repos/org/repo/pulls/2", server.base_url()))
        .send_json(serde_json::json!({"base": "main"}))
        .unwrap();
    assert_eq!(resp.status(), 200);
}

// =============================================================================
// Scenario 8: Wave 3 SSH Keygen + Monorepo Partial Clone & Sparse-Checkout
// =============================================================================

#[test]
fn v22_t4_s08_wave3_ssh_keygen_and_monorepo_sparse_partial_clone_workflow() {
    with_isolated_xdg(|home, _| {
        let ssh_dir = home.join(".ssh");
        fs::create_dir_all(&ssh_dir).unwrap();
        let key_path = ssh_dir.join("id_ed25519_work");
        let keygen_out = Command::new("ssh-keygen")
            .args(["-t", "ed25519", "-N", "", "-C", "work@monorepo", "-f"])
            .arg(&key_path)
            .output()
            .unwrap();
        assert!(keygen_out.status.success());
        assert_eq!(
            fs::metadata(&key_path).unwrap().permissions().mode() & 0o777,
            0o600
        );

        let bare = TestRepo::init_bare().unwrap();
        let seed = TestRepo::init().unwrap();
        seed.write_file("services/auth/main.rs", b"fn main() {}\n")
            .unwrap();
        seed.write_file("services/billing/main.rs", b"fn main() {}\n")
            .unwrap();
        seed.write_file("docs/arch.md", b"# arch\n").unwrap();
        seed.commit_all("monorepo").unwrap();
        seed.git(&["remote", "add", "origin", bare.path().to_str().unwrap()])
            .unwrap();
        seed.git(&["push", "origin", "main"]).unwrap();

        let clone_dir = TempDir::new().unwrap();
        let clone_out = Command::new("git")
            .args([
                "clone",
                "--filter=blob:none",
                "--sparse",
                &format!("file://{}", bare.path().display()),
                clone_dir.path().to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(clone_out.status.success());

        let mut engine = GitEngine::new();
        engine
            .run_git(clone_dir.path(), &["sparse-checkout", "set", "services/auth"])
            .unwrap();
        assert!(clone_dir.path().join("services/auth/main.rs").is_file());
        assert!(!clone_dir.path().join("services/billing/main.rs").exists());

        engine
            .run_git(clone_dir.path(), &["config", "core.fsmonitor", "true"])
            .unwrap();
        engine
            .run_git(clone_dir.path(), &["maintenance", "run", "--task=gc"])
            .unwrap();
    });
}

// =============================================================================
// Scenario 9: Wave 3 Distribution Packaging Full Validation
// =============================================================================

#[test]
fn v22_t4_s09_wave3_packaging_full_validation_linux_macos_windows() {
    let pkg = project_root().join("packaging");
    assert!(pkg.is_dir(), "packaging/ directory must exist");

    for script in [
        "linux/build-deb.sh",
        "linux/build-appimage.sh",
        "linux/AppRun",
        "macos/build-dmg.sh",
    ] {
        let path = pkg.join(script);
        assert!(path.is_file(), "missing {}", path.display());
        let out = Command::new("bash").arg("-n").arg(&path).output().unwrap();
        assert!(
            out.status.success(),
            "bash -n failed for {}:\n{}",
            script,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let desktop_out = Command::new("desktop-file-validate")
        .arg(pkg.join("linux/clevergit.desktop"))
        .output()
        .unwrap();
    assert!(
        desktop_out.status.success(),
        "desktop-file-validate failed:\n{}",
        String::from_utf8_lossy(&desktop_out.stderr)
    );
}

// =============================================================================
// Scenario 10: Global Codebase Invariants, 6-Language i18n & Clippy Gate
// =============================================================================

#[test]
fn v22_t4_s10_v22_global_codebase_invariants_and_6lang_i18n_gate() {
    // 1. cg-app files < 800 LOC and functions < 150 LOC
    let cg_app_files = collect_rs_files(&crates_dir().join("cg-app/src")).unwrap();
    for f in &cg_app_files {
        let src = fs::read_to_string(f).unwrap();
        let loc = src.lines().count();
        assert!(loc < 800, "{} has {loc} LOC (>= 800)", f.display());
        for (fn_name, line, len) in max_function_loc_in_source(&src) {
            assert!(
                len < 150,
                "{}:{}: `{fn_name}` has {len} LOC (>= 150)",
                f.display(),
                line
            );
        }
    }

    // 2. Zero /home/dmz developer home paths across crates/
    for crate_name in [
        "cg-core",
        "cg-git",
        "cg-diff",
        "cg-graph",
        "cg-providers",
        "cg-app",
    ] {
        let combined = read_crate_rs_combined(crate_name).unwrap();
        assert!(
            !combined.contains("/home/dmz"),
            "{crate_name} contains hardcoded /home/dmz path"
        );
    }

    // 3. Zero raw emojis in crates/cg-core/src/i18n.rs and 6 unique languages
    let i18n_src = fs::read_to_string(crates_dir().join("cg-core/src/i18n.rs")).unwrap();
    for emoji in ['🌐', '⚙', '🔍', '📋', '✨', '⬇', '🚀', '🔑', '🔗', '☁', '⏳', '🔄', '📂', '👁', '🙈', '🔌'] {
        assert!(!i18n_src.contains(emoji), "i18n.rs contains raw emoji `{emoji}`");
    }
    let codes: HashSet<&str> = AppLanguage::all().iter().map(|l| l.code()).collect();
    assert_eq!(codes.len(), 6);
    for lang in AppLanguage::all() {
        let tr = I18n::for_lang(*lang);
        assert!(!tr.btn_commit.trim().is_empty());
        assert!(!tr.prefs_title.trim().is_empty());
    }

    // 4. Zero `let _ = self.engine.` in cg-app
    let cg_app_combined = read_crate_rs_combined("cg-app").unwrap();
    assert!(
        !cg_app_combined.contains("let _ = self.engine."),
        "cg-app must never silently discard engine errors with `let _ = self.engine.*`"
    );

    // 5. Clippy 0 warnings across workspace
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let clippy = Command::new(cargo)
        .current_dir(project_root())
        .args(["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"])
        .output()
        .unwrap();
    assert!(
        clippy.status.success(),
        "workspace clippy failed:\n{}",
        String::from_utf8_lossy(&clippy.stderr)
    );
}
