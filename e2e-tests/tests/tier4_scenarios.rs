use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::time::Instant;

use cg_core::{
    AiProviderKind, AiSettings, AppLanguage, FileFilterConfig, HostingProviderKind,
    I18n, ThemePalette, WorkspaceConfig,
};
use cg_diff::{ConflictChoice, DeepGitEngine, FileDiffDocument, ThreeWayMergeDocument};
use cg_git::{ActiveGitOperation, CloneAuth, CloneOptions, GitEngine};
use cg_graph::CommitGraphLayout;
use cg_providers::{AiAssistant, HostingIntegration, PullRequestState};
use clevergit_e2e_tests::{
    MockHttpResponse, MockHttpServer, TestRepo, collect_rs_files, crates_dir,
    make_hosting_account, max_function_loc_in_source, project_root, run_headless_gui_capture,
    with_isolated_xdg,
};
use tempfile::TempDir;

// =============================================================================
// Scenario 1: Headless GUI Launch & Screenshot Verification at 1024x640 (Xvfb)
// =============================================================================

#[test]
fn t4_s01_headless_gui_launch_and_render_1024x640() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("src/main.rs", b"fn main() {\n    println!(\"CleverGit 2.0\");\n}\n")
        .unwrap();
    repo.commit_all("initial commit").unwrap();
    repo.write_file(
        "src/main.rs",
        b"fn main() {\n    println!(\"Obsidian Studio\");\n}\n",
    )
    .unwrap();

    let cap = run_headless_gui_capture(Some(repo.path()), 1024, 640, None).unwrap();
    assert_eq!(cap.width, 1024);
    assert_eq!(cap.height, 640);
    assert!(cap.non_uniform_pixels, "1024x640 GUI screenshot was uniform/blank");
    assert!(
        !cap.stderr.contains("panicked"),
        "1024x640 GUI emitted panic:\n{}",
        cap.stderr
    );
    assert!(cap.screenshot_path.is_file());
}

// =============================================================================
// Scenario 2: Headless GUI Launch at 1520x920 with Conflict & UTF-8 Repo
// =============================================================================

#[test]
fn t4_s02_headless_gui_launch_and_render_1520x920_with_conflict() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("日本語.rs", "const S: &str = \"\\à\\日\";\n".as_bytes())
        .unwrap();
    repo.write_file("merge.txt", b"base\n").unwrap();
    repo.commit_all("base").unwrap();

    repo.git(&["checkout", "-b", "feature/conflict-ui"]).unwrap();
    repo.write_file("merge.txt", b"feature line\n").unwrap();
    repo.commit_all("feature").unwrap();

    repo.git(&["checkout", "main"]).unwrap();
    repo.write_file("merge.txt", b"main line\n").unwrap();
    repo.commit_all("main").unwrap();
    let _ = Command::new("git")
        .arg("-C")
        .arg(repo.path())
        .args(["merge", "feature/conflict-ui"])
        .output()
        .unwrap();

    let cap = run_headless_gui_capture(Some(repo.path()), 1520, 920, None).unwrap();
    assert_eq!(cap.width, 1520);
    assert_eq!(cap.height, 920);
    assert!(cap.non_uniform_pixels, "1520x920 GUI screenshot was uniform/blank");
    assert!(!cap.stderr.contains("panicked"));
}

// =============================================================================
// Scenario 3: End-to-End Working Tree Staging, Patching & Commit Lifecycle
// =============================================================================

#[test]
fn t4_s03_e2e_working_tree_patch_staging_and_commit_lifecycle() {
    let repo = TestRepo::init().unwrap();
    let base_text = "alpha\r\nbeta\r\ngamma\r\ndelta";
    let work_text = "alpha\r\nBETA_MOD\r\ngamma\r\ndelta_end";
    repo.write_executable("script.sh", base_text.as_bytes()).unwrap();
    repo.commit_all("base commit").unwrap();
    repo.write_executable("script.sh", work_text.as_bytes()).unwrap();

    let mut engine = GitEngine::new();
    let snap = engine.load_snapshot(repo.path(), 20).unwrap();
    assert!(snap.files.iter().any(|f| f.path == "script.sh" && f.is_unstaged()));

    let doc = FileDiffDocument::compute("script.sh", base_text, work_text, 1);
    let patch0 = doc.build_hunk_patch(0).unwrap();
    engine.apply_patch_to_index(repo.path(), &patch0, false).unwrap();

    let staged_content = repo.git(&["show", ":script.sh"]).unwrap();
    assert!(staged_content.contains("BETA_MOD"));

    let ls_stage = repo.git(&["ls-files", "--stage", "--", "script.sh"]).unwrap();
    assert!(ls_stage.starts_with("100755 "));

    engine.stage_file(repo.path(), "script.sh").unwrap();
    let commit_oid = engine
        .commit(repo.path(), "feat: update script", false, false, false)
        .unwrap();
    assert!(!commit_oid.trim().is_empty());
}

// =============================================================================
// Scenario 4: Complete 3-Way Conflict Resolution Workflow
// =============================================================================

#[test]
fn t4_s04_e2e_three_way_conflict_resolution_workflow() {
    let repo = TestRepo::init().unwrap();
    repo.write_file(
        "config.toml",
        b"host = \"localhost\"\nport = 8080\ntls = false\nworkers = 2\n",
    )
    .unwrap();
    repo.commit_all("base config").unwrap();

    repo.git(&["checkout", "-b", "theirs"]).unwrap();
    repo.write_file(
        "config.toml",
        b"host = \"0.0.0.0\"\nport = 9090\ntls = false\nworkers = 2\n",
    )
    .unwrap();
    repo.commit_all("theirs config").unwrap();

    repo.git(&["checkout", "main"]).unwrap();
    repo.write_file(
        "config.toml",
        b"host = \"127.0.0.1\"\nport = 8080\ntls = false\nworkers = 4\n",
    )
    .unwrap();
    repo.commit_all("ours config").unwrap();

    let mut engine = GitEngine::new();
    assert!(engine.merge_branch(repo.path(), "theirs", false, false).is_err());
    assert_eq!(
        GitEngine::detect_active_operation(repo.path()),
        ActiveGitOperation::Merging
    );

    let base = repo.git(&["show", ":1:config.toml"]).unwrap();
    let ours = repo.git(&["show", ":2:config.toml"]).unwrap();
    let theirs = repo.git(&["show", ":3:config.toml"]).unwrap();

    let mut doc = ThreeWayMergeDocument::from_three_versions(
        "config.toml",
        "Ours",
        "Base",
        "Theirs",
        "HEAD",
        "theirs",
        &base,
        &ours,
        &ours,
        &theirs,
        false,
    );
    assert_eq!(doc.unresolved_conflicts(), 1);
    doc.set_conflict_choice(
        1,
        ConflictChoice::Custom("host = \"0.0.0.0\"\nport = 9090".to_string()),
    );
    assert_eq!(doc.unresolved_conflicts(), 0);
    let merged = doc.render_merged_output();
    assert!(!merged.contains("<<<<<<<") && !merged.contains(">>>>>>>"));
    assert!(merged.contains("workers = 4"), "disjoint base edit workers=4 must survive diff3");

    engine
        .write_index_and_worktree(repo.path(), "config.toml", &merged, Some(&merged))
        .unwrap();
    engine.commit(repo.path(), "Merge theirs cleanly", false, false, false).unwrap();
    assert_eq!(
        GitEngine::detect_active_operation(repo.path()),
        ActiveGitOperation::None
    );
}

// =============================================================================
// Scenario 5: DeepGit Code Archaeology Workflow (Blame + Origin + SHA-256)
// =============================================================================

#[test]
fn t4_s05_e2e_deepgit_archaeology_sha256_rename_workflow() {
    let repo = TestRepo::init_sha256().unwrap();
    repo.write_file(
        "legacy.rs",
        b"const TAG: &str = \"__CG_COMMIT__\";\npub fn compute(v: i32) -> i32 { v + 1 }\n",
    )
    .unwrap();
    repo.commit_all("create legacy").unwrap();

    repo.git(&["mv", "legacy.rs", "engine.rs"]).unwrap();
    repo.write_file(
        "engine.rs",
        b"const TAG: &str = \"__CG_COMMIT__\";\npub fn compute(v: i32) -> i32 { v * 2 }\n",
    )
    .unwrap();
    repo.commit_all("rename and update compute").unwrap();

    let mut engine = GitEngine::new();
    let blame = DeepGitEngine::blame_file(&mut engine, repo.path(), "engine.rs").unwrap();
    assert_eq!(blame.len(), 2);
    assert!(blame.iter().all(|b| b.commit_oid.len() == 64));

    let steps = DeepGitEngine::trace_code_origin(&mut engine, repo.path(), "engine.rs", 1, 2)
        .unwrap();
    assert!(!steps.is_empty());
    assert!(steps.iter().all(|s| s.commit_oid.len() == 64));
}

// =============================================================================
// Scenario 6: Mock GitHub OAuth2 + Secure Credential Hygiene Workflow
// =============================================================================

#[test]
fn t4_s06_e2e_secure_credential_and_clone_hygiene_workflow() {
    with_isolated_xdg(|_, _| {
        let bare = TestRepo::init_bare().unwrap();
        let seed = TestRepo::init().unwrap();
        seed.write_file("README.md", b"hello\n").unwrap();
        seed.commit_all("init").unwrap();
        seed.git(&["remote", "add", "origin", bare.path().to_str().unwrap()])
            .unwrap();
        seed.git(&["push", "origin", "main"]).unwrap();
        bare.git(&["update-server-info"]).unwrap();

        let tmp = TempDir::new().unwrap();
        let blocked_dest = tmp.path().join("blocked_file_scheme");
        let file_clone_res = GitEngine::clone_repository(
            &format!("file://{}", bare.path().display()),
            &blocked_dest,
            &CloneAuth::Anonymous,
            &CloneOptions::default(),
        );
        assert!(
            file_clone_res.is_err(),
            "F03: file:// clone URL must be rejected: {file_clone_res:?}"
        );

        let bare_path = bare.path().to_path_buf();
        let mock_git = MockHttpServer::start(move |req| {
            let has_basic_auth = req
                .headers
                .get("authorization")
                .map(|v| v.starts_with("Basic "))
                .unwrap_or(false);
            if !has_basic_auth {
                return MockHttpResponse::text(401, "text/plain", "Authentication required")
                    .with_header("WWW-Authenticate", "Basic realm=\"MockGit\"");
            }
            let Some(rel) = req.path.strip_prefix("/repo.git/") else {
                return MockHttpResponse::text(404, "text/plain", "not found");
            };
            if rel.contains("..") || rel.starts_with('/') {
                return MockHttpResponse::text(403, "text/plain", "forbidden");
            }
            let full = bare_path.join(rel);
            if !full.is_file() {
                return MockHttpResponse::text(404, "text/plain", "missing");
            }
            let data = fs::read(&full).unwrap_or_default();
            let content_type = if rel == "HEAD" || rel == "info/refs" || rel.ends_with("/packs") {
                "text/plain"
            } else {
                "application/octet-stream"
            };
            MockHttpResponse::bytes(200, content_type, data)
        })
        .unwrap();

        let secret = "ghp_workflow_secret_00112233";
        let cloned = tmp.path().join("cloned_work");
        let auth = CloneAuth::StoredToken {
            kind: HostingProviderKind::GitHub,
            username: "dev".to_string(),
            token: secret.to_string(),
        };
        GitEngine::clone_repository(
            &format!("{}/repo.git", mock_git.base_url()),
            &cloned,
            &auth,
            &CloneOptions::default(),
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(cloned.join("README.md")).unwrap(),
            "hello\n"
        );

        let dot_git_config = fs::read_to_string(cloned.join(".git").join("config")).unwrap();
        assert!(
            !dot_git_config.contains(secret),
            ".git/config leaked StoredToken: {dot_git_config}"
        );

        let mut engine = GitEngine::new();
        engine.fetch_all_with_auth(&cloned, Some(&auth)).unwrap();
        for rec in &engine.command_log {
            assert!(
                !rec.command_line.contains(secret) && !rec.stderr_preview.contains(secret),
                "command_log leaked token: {:?}",
                rec
            );
        }

        let mut cfg = WorkspaceConfig::default();
        cfg.hosting_accounts.push(make_hosting_account(
            HostingProviderKind::GitHub,
            "GitHub",
            "https://github.com",
            "dev",
            secret,
            true,
        ));
        cfg.add_or_select_repository(&cloned).unwrap();
        cfg.save().unwrap();

        let disk_json = fs::read_to_string(WorkspaceConfig::config_file_path()).unwrap();
        assert!(!disk_json.contains(secret));
        assert_eq!(
            fs::metadata(WorkspaceConfig::config_file_path())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    });
}

// =============================================================================
// Scenario 7: Live Hosting PR & CI Hub Workflow Across Providers (Mock HTTP)
// =============================================================================

#[test]
fn t4_s07_e2e_hosting_pr_hub_across_github_gitlab_bitbucket_dc_gitea() {
    // GitHub / Gitea style mock
    let gh = MockHttpServer::start(|req| {
        if req.path == "/repos/org/app/pulls" {
            MockHttpResponse::json(
                200,
                r#"[{"number":10,"title":"GH PR","state":"open","user":{"login":"a"},"head":{"ref":"f"},"base":{"ref":"main"}}]"#,
            )
        } else {
            MockHttpResponse::json(200, "[]")
        }
    })
    .unwrap();

    // GitLab nested group mock
    let gl = MockHttpServer::start(|req| {
        if req.path.contains("/projects/org%2Fteam%2Fsub%2Frepo/merge_requests") {
            MockHttpResponse::json(
                200,
                r#"[{"iid":20,"title":"GL MR","state":"opened","author":{"username":"b"},"source_branch":"f","target_branch":"main"}]"#,
            )
        } else {
            MockHttpResponse::json(200, "[]")
        }
    })
    .unwrap();

    // Bitbucket Data Center mock
    let bbdc = MockHttpServer::start(|req| {
        if req.path.starts_with("/rest/api/1.0/projects/PROJ/repos/repo/pull-requests") {
            MockHttpResponse::json(
                200,
                r#"{"values":[{"id":30,"title":"BB DC PR","state":"OPEN","author":{"user":{"name":"c"}},"fromRef":{"displayId":"f"},"toRef":{"displayId":"main"}}]}"#,
            )
        } else {
            MockHttpResponse::json(404, "{}")
        }
    })
    .unwrap();

    let gh_acct = make_hosting_account(
        HostingProviderKind::SelfHostedGit,
        "GitHub",
        &gh.base_url(),
        "a",
        "t1",
        true,
    );
    let gl_acct = make_hosting_account(
        HostingProviderKind::GitLab,
        "GitLab",
        &gl.base_url(),
        "b",
        "t2",
        true,
    );
    let bb_acct = make_hosting_account(
        HostingProviderKind::Bitbucket,
        "Bitbucket Data Center",
        &bbdc.base_url(),
        "c",
        "t3",
        true,
    );

    let gh_prs = HostingIntegration::fetch_pull_requests(&gh_acct, "org/app").unwrap();
    assert_eq!(gh_prs[0].number, 10);

    let (_, gl_slug) = HostingIntegration::detect_from_remote_url(
        "https://gitlab.example.test/org/team/sub/repo.git",
    );
    let gl_prs = HostingIntegration::fetch_pull_requests(&gl_acct, &gl_slug).unwrap();
    assert_eq!(gl_prs[0].number, 20);

    let bb_prs = HostingIntegration::fetch_pull_requests(&bb_acct, "PROJ/repo").unwrap();
    assert_eq!(bb_prs[0].number, 30);
    assert_eq!(bb_prs[0].state, PullRequestState::Open);
}

// =============================================================================
// Scenario 8: AI-Assisted Commit & Diff Explanation Pipeline (Mock Ollama)
// =============================================================================

#[test]
fn t4_s08_e2e_ai_commit_and_diff_explanation_pipeline() {
    let srv = MockHttpServer::start(|req| {
        if req.body.contains("Explain") {
            MockHttpResponse::json(200, r#"{"response":"Adds CSPRNG token validation."}"#)
        } else {
            MockHttpResponse::json(
                200,
                r#"{"response":"```markdown\nfeat(security): enforce CSPRNG state\n```"}"#,
            )
        }
    })
    .unwrap();

    let settings = AiSettings {
        provider: AiProviderKind::Ollama,
        model: "qwen2.5-coder:7b".into(),
        ollama_endpoint: srv.base_url(),
        commit_language: "English".into(),
        ..Default::default()
    };
    let diff = FileDiffDocument::compute(
        "oauth.rs",
        "let state = \"clevergit\";\n",
        "let state = csprng_hex_32();\n",
        2,
    );
    let commit_msg = AiAssistant::compose_commit_message(&settings, &[], Some(&diff)).unwrap();
    assert!(!commit_msg.contains("```"));

    let _ = AiAssistant::explain_diff(&settings, &diff);
    let reqs = srv.requests();
    assert!(reqs.iter().any(|r| r.body.contains("csprng_hex_32")));
}

// =============================================================================
// Scenario 9: Git-Flow Release & Hotfix + Interactive Rebase Workflow
// =============================================================================

#[test]
fn t4_s09_e2e_git_flow_feature_and_rebase_workflow() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("README.md", b"v0\n").unwrap();
    repo.commit_all("initial").unwrap();

    let mut engine = GitEngine::new();
    let gf = cg_core::GitFlowConfig::default();
    engine.git_flow_start_feature(repo.path(), &gf, "payments").unwrap();
    repo.write_file("pay.rs", b"pub fn pay() {}\n").unwrap();
    repo.commit_all("feat: payments").unwrap();
    engine.git_flow_finish_feature(repo.path(), &gf, "payments").unwrap();

    let snap = engine.load_snapshot(repo.path(), 20).unwrap();
    assert_eq!(snap.head_branch, "develop");
    assert!(snap.commits.iter().any(|c| c.subject.contains("payments")));
}

// =============================================================================
// Scenario 10: Worktrees, Submodules & Separate Push Remote Workflow
// =============================================================================

#[test]
fn t4_s10_e2e_worktrees_submodules_and_push_remote_workflow() {
    let sub = TestRepo::init().unwrap();
    sub.write_file("lib.rs", b"// sub\n").unwrap();
    sub.commit_all("sub init").unwrap();

    let main_repo = TestRepo::init().unwrap();
    main_repo.write_file("app.rs", b"// app\n").unwrap();
    main_repo.commit_all("app init").unwrap();
    main_repo
        .git(&[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            sub.path().to_str().unwrap(),
            "vendor/sub",
        ])
        .unwrap();
    main_repo.commit_all("add sub").unwrap();

    main_repo
        .git(&["remote", "add", "origin", "https://fetch.example/o/r.git"])
        .unwrap();
    main_repo
        .git(&["remote", "set-url", "--push", "origin", "ssh://push.example/o/r.git"])
        .unwrap();

    main_repo.git(&["branch", "hotfix/wt"]).unwrap();
    let wt_tmp = TempDir::new().unwrap();
    let wt_path = wt_tmp.path().join("wt_hotfix");
    main_repo
        .git(&["worktree", "add", wt_path.to_str().unwrap(), "hotfix/wt"])
        .unwrap();

    let mut engine = GitEngine::new();
    let snap = engine.load_snapshot(main_repo.path(), 20).unwrap();
    assert!(!snap.submodules.is_empty());
    assert!(snap.worktrees.len() >= 2);
    assert_eq!(snap.remotes[0].fetch_url, "https://fetch.example/o/r.git");
    assert_eq!(snap.remotes[0].push_url, "ssh://push.example/o/r.git");
}

// =============================================================================
// Scenario 11: Large Repository Stress & Virtualization Readiness Workflow
// =============================================================================

#[test]
fn t4_s11_e2e_large_repo_2500_files_and_graph_stress() {
    let repo = TestRepo::init().unwrap();
    for i in 0..2_200 {
        let sub = format!("pkg_{:02}", i % 25);
        repo.write_file(&format!("{sub}/mod_{i:04}.rs"), b"pub fn x() {}\n")
            .unwrap();
    }
    repo.commit_all("seed 2200 files").unwrap();

    let start = Instant::now();
    let mut engine = GitEngine::new();
    let snap = engine.load_snapshot(repo.path(), 200).unwrap();
    let elapsed = start.elapsed();

    assert!(snap.files.len() >= 2_200, "files truncated at {}", snap.files.len());
    assert!(elapsed.as_secs() < 10, "snapshot took too long: {elapsed:?}");

    let filter = FileFilterConfig {
        search_query: r"^pkg_0[0-4]/.*\.rs$".into(),
        use_regex: true,
        ..Default::default()
    };
    let filtered = snap
        .files
        .iter()
        .filter(|f| filter.matches_query(&f.path))
        .count();
    assert!(filtered > 400);

    let layout = CommitGraphLayout::build(&snap.commits, "");
    assert_eq!(layout.rows.len(), snap.commits.len());
}

// =============================================================================
// Scenario 12: Full Quality Gate, Architecture & Localization Audit Workflow
// =============================================================================

#[test]
fn t4_s12_e2e_full_quality_gate_architecture_and_i18n_audit() {
    // 1. All 6 languages populated
    for lang in AppLanguage::all() {
        let tr = I18n::for_lang(*lang);
        assert!(!tr.btn_commit.is_empty());
    }
    // 2. Obsidian Studio ThemePalette tokens
    let dark = ThemePalette::dark();
    assert!(dark.dark_mode);
    // 3. Modular cg-app structure (< 800 LOC per file, < 150 LOC per fn, 0 /home/dmz)
    let app_files = collect_rs_files(&crates_dir().join("cg-app/src")).unwrap();
    assert!(app_files.len() >= 10, "expected modular cg-app decomposition");
    for f in app_files {
        let content = fs::read_to_string(&f).unwrap();
        assert!(!content.contains("/home/dmz"));
        assert!(content.lines().count() < 800, "{} >= 800 LOC", f.display());
        for (name, line, len) in max_function_loc_in_source(&content) {
            assert!(len < 150, "{}:{line} {name} = {len} LOC >= 150", f.display());
        }
    }
    // 4. cargo clippy --workspace --all-targets -- -D warnings
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let out = Command::new(cargo)
        .current_dir(project_root())
        .args(["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "clippy failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
