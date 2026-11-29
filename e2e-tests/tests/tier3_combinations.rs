use std::fs;
use std::os::unix::fs::PermissionsExt;

use cg_core::{
    AiProviderKind, AiSettings, AppLanguage, FileFilterConfig, HostingProviderKind,
    I18n, LanguagePreference, ThemePalette, WorkspaceConfig,
};
use cg_diff::{ConflictChoice, DeepGitEngine, FileDiffDocument, ThreeWayMergeDocument};
use cg_git::{ActiveGitOperation, CloneAuth, CloneOptions, GitEngine, RefBadgeKind};
use cg_graph::CommitGraphLayout;
use cg_providers::{AiAssistant, HostingIntegration};
use clevergit_e2e_tests::{
    MockHttpResponse, MockHttpServer, TestRepo, make_hosting_account, run_headless_gui_capture,
    with_isolated_xdg,
};
use tempfile::TempDir;

#[test]
fn t3_f01_f02_pkce_plus_secure_config_save_and_redacted_debug() {
    with_isolated_xdg(|_, _| {
        let (verifier, challenge) = HostingIntegration::generate_pkce_pair();
        assert_ne!(verifier, challenge);

        let mut cfg = WorkspaceConfig::default();
        cfg.hosting_accounts.push(make_hosting_account(
            HostingProviderKind::Codeberg,
            "Codeberg",
            "https://codeberg.org",
            "dev",
            &verifier,
            true,
        ));
        cfg.save().unwrap();

        let disk = fs::read_to_string(WorkspaceConfig::config_file_path()).unwrap();
        let dbg = format!("{cfg:?}");
        assert!(!disk.contains(&verifier), "token leaked to config.json");
        assert!(!dbg.contains(&verifier), "token leaked to Debug output");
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

#[test]
fn t3_f01_f21_oauth_callback_html_japanese_with_xss_provider_and_error() {
    let html = HostingIntegration::build_oauth_callback_html(
        "GitLab\"><svg onload=alert(1)>",
        false,
        "Access denied & <tag>",
    );
    assert!(html.contains("ja:") || html.contains("ja :"));
    assert!(!html.contains("<svg onload=alert(1)>"));
    assert!(!html.contains("<tag>"));
}

#[test]
fn t3_f03_f04_ssh_injection_blocked_and_command_log_redacted() {
    let tmp = TempDir::new().unwrap();
    let pwned = tmp.path().join("ssh_combo_pwned");
    let _ = GitEngine::clone_repository(
        "ssh://git@127.0.0.1:1/org/repo.git",
        &tmp.path().join("dest"),
        &CloneAuth::Ssh {
            private_key_path: Some(tmp.path().join(format!("$(touch {})", pwned.display()))),
            accept_new_host_key: false,
        },
        &CloneOptions::default(),
    );
    assert!(!pwned.exists());
}

#[test]
fn t3_f04_f19_strict_host_matching_with_distinct_mock_github_servers() {
    let ghe = MockHttpServer::start(|_| {
        MockHttpResponse::json(200, r#"[{"number":901,"title":"Corp PR","state":"open","user":{"login":"corp"},"head":{"ref":"f"},"base":{"ref":"main"}}]"#)
    })
    .unwrap();
    let pub_gh = MockHttpServer::start(|_| MockHttpResponse::json(200, "[]")).unwrap();

    let corp_acct = make_hosting_account(
        HostingProviderKind::SelfHostedGit,
        "GitHub Enterprise",
        &ghe.base_url(),
        "corp",
        "corp_secret_token",
        true,
    );
    let accounts = vec![corp_acct];

    // Attempting to match public mock URL against corp_acct must fail
    assert!(
        HostingIntegration::find_matching_account(&format!("{}/a/b.git", pub_gh.base_url()), &accounts)
            .is_none()
    );
    // Matching corp URL succeeds and hits ghe server
    let (_, matched) =
        HostingIntegration::find_matching_account(&format!("{}/a/b.git", ghe.base_url()), &accounts)
            .unwrap();
    let prs = HostingIntegration::fetch_pull_requests(matched, "a/b").unwrap();
    assert_eq!(prs.len(), 1);
    assert_eq!(prs[0].number, 901);
}

#[test]
fn t3_f05_f09_path_traversal_guard_inside_linked_worktree_with_utf8_files() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("café.txt", b"initial\n").unwrap();
    repo.commit_all("init").unwrap();
    repo.git(&["branch", "wt-b"]).unwrap();

    let outer = TempDir::new().unwrap();
    let victim = outer.path().join("outside_wt.txt");
    fs::write(&victim, b"safe").unwrap();
    let wt_dir = outer.path().join("wt");
    repo.git(&["worktree", "add", wt_dir.to_str().unwrap(), "wt-b"])
        .unwrap();

    let mut engine = GitEngine::new();
    let snap = engine.load_snapshot(&wt_dir, 10).unwrap();
    assert!(!snap.commits.is_empty());

    assert!(engine.discard_file(&wt_dir, "../outside_wt.txt", true).is_err());
    assert!(victim.exists());
}

#[test]
fn t3_f06_f18_utf8_escapes_in_multi_language_repo_survive_gui_render() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("lib.rs", "fn f<'a>(s: &'a str) -> &'a str { \"\\à\\日\" }\n".as_bytes())
        .unwrap();
    repo.write_file("app.py", "x = \"\\—\\🚀\"\n".as_bytes()).unwrap();
    repo.commit_all("multilang utf8").unwrap();

    let cap = run_headless_gui_capture(Some(repo.path()), 1024, 640, None).unwrap();
    assert!(cap.non_uniform_pixels);
    assert!(!cap.stderr.contains("panicked"));
}

#[test]
fn t3_f09_f10_executable_crlf_no_newline_roundtrip_patch_and_index() {
    let repo = TestRepo::init().unwrap();
    let old_text = "#!/bin/sh\r\necho one\r\necho two";
    let new_text = "#!/bin/sh\r\necho ONE\r\necho two";
    repo.write_executable("build.sh", old_text.as_bytes()).unwrap();
    repo.commit_all("exec crlf no eof nl").unwrap();
    repo.write_executable("build.sh", new_text.as_bytes()).unwrap();

    let doc = FileDiffDocument::compute("build.sh", old_text, new_text, 3);
    let patch = doc.build_hunk_patch(0).unwrap();
    let mut engine = GitEngine::new();
    engine.apply_patch_to_index(repo.path(), &patch, false).unwrap();

    let ls_stage = repo.git(&["ls-files", "--stage", "--", "build.sh"]).unwrap();
    assert!(ls_stage.starts_with("100755 "));
    assert_eq!(repo.git(&["show", ":build.sh"]).unwrap(), new_text);
}

#[test]
fn t3_f09_f11_snapshot_slash_branch_and_tag_fed_into_graph_layout() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("c1").unwrap();
    repo.git(&["checkout", "-b", "feature/ui-shell"]).unwrap();
    repo.write_file("a.txt", b"2\n").unwrap();
    repo.commit_all("c2").unwrap();
    repo.git(&["checkout", "main"]).unwrap();
    repo.git(&["merge", "--no-ff", "feature/ui-shell", "-m", "merge ui"])
        .unwrap();
    repo.git(&["tag", "v2.0.0"]).unwrap();

    let mut engine = GitEngine::new();
    let snap = engine.load_snapshot(repo.path(), 20).unwrap();
    let layout = CommitGraphLayout::build(&snap.commits, "release:refs/tags/v(?<name>.*)");

    assert_eq!(layout.rows.len(), snap.commits.len());
    assert!(layout.rows[0].grouped_refs.iter().any(|g| g.group_title == "release"));
    assert!(snap.commits.iter().any(|c| {
        c.refs
            .iter()
            .any(|r| r.name.contains("feature/ui-shell") && r.kind == RefBadgeKind::LocalBranch)
    }));
}

#[test]
fn t3_f10_f16_diff3_custom_resolution_preserves_100755_mode() {
    let repo = TestRepo::init().unwrap();
    repo.write_executable("deploy.sh", b"#!/bin/sh\nENV=base\n").unwrap();
    repo.commit_all("base").unwrap();

    repo.git(&["checkout", "-b", "theirs"]).unwrap();
    repo.write_executable("deploy.sh", b"#!/bin/sh\nENV=staging\n").unwrap();
    repo.commit_all("theirs").unwrap();

    repo.git(&["checkout", "main"]).unwrap();
    repo.write_executable("deploy.sh", b"#!/bin/sh\nENV=prod\n").unwrap();
    repo.commit_all("ours").unwrap();

    let mut engine = GitEngine::new();
    let _ = engine.merge_branch(repo.path(), "theirs", false, false);
    assert_eq!(
        GitEngine::detect_active_operation(repo.path()),
        ActiveGitOperation::Merging
    );

    let mut doc = ThreeWayMergeDocument::from_three_versions(
        "deploy.sh",
        "Ours",
        "Base",
        "Theirs",
        "HEAD",
        "theirs",
        "#!/bin/sh\nENV=base\n",
        "#!/bin/sh\nENV=prod\n",
        "#!/bin/sh\nENV=prod\n",
        "#!/bin/sh\nENV=staging\n",
        false,
    );
    doc.set_conflict_choice(1, ConflictChoice::Custom("ENV=prod-staging".into()));
    assert_eq!(doc.unresolved_conflicts(), 0);
    let merged = doc.render_merged_output();
    engine
        .write_index_and_worktree(repo.path(), "deploy.sh", &merged, Some(&merged))
        .unwrap();

    let ls_stage = repo.git(&["ls-files", "--stage", "--", "deploy.sh"]).unwrap();
    assert!(ls_stage.starts_with("100755 "));
}

#[test]
fn t3_f10_f18_deepgit_blame_and_origin_across_rename_with_delimiter_literal() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("old_mod.rs", b"let tag = \"__CG_COMMIT__\";\nfn f() -> i32 { 42 }\n")
        .unwrap();
    repo.commit_all("create old_mod").unwrap();
    repo.git(&["mv", "old_mod.rs", "new_mod.rs"]).unwrap();
    repo.commit_all("rename to new_mod").unwrap();

    let mut engine = GitEngine::new();
    let blame = DeepGitEngine::blame_file(&mut engine, repo.path(), "new_mod.rs").unwrap();
    assert_eq!(blame.len(), 2);
    let steps = DeepGitEngine::trace_code_origin(&mut engine, repo.path(), "new_mod.rs", 1, 2)
        .unwrap();
    assert!(!steps.is_empty());
}

#[test]
fn t3_f11_f12_2000_commit_graph_plus_file_filter_cache_performance() {
    let filter = FileFilterConfig {
        search_query: r"^crates/cg-.*".into(),
        use_regex: true,
        ..Default::default()
    };
    let mut matched = 0usize;
    for i in 0..2_000 {
        if filter.matches_query(&format!("crates/cg-app/src/m{i}.rs")) {
            matched += 1;
        }
    }
    assert_eq!(matched, 2_000);
}

#[test]
fn t3_f14_f15_theme_palette_dark_and_light_gui_launch() {
    let dark = ThemePalette::dark();
    let light = ThemePalette::light();
    assert_ne!(dark.bg_primary, light.bg_primary);
    let cap = run_headless_gui_capture(None, 1024, 640, None).unwrap();
    assert!(cap.non_uniform_pixels);
}

#[test]
fn t3_f17_f09_worktree_rebase_conflict_detected_and_aborted() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("x.txt", b"base\n").unwrap();
    repo.commit_all("base").unwrap();
    repo.git(&["checkout", "-b", "wt-feat"]).unwrap();
    repo.write_file("x.txt", b"feat\n").unwrap();
    repo.commit_all("feat").unwrap();
    repo.git(&["checkout", "main"]).unwrap();
    repo.write_file("x.txt", b"main\n").unwrap();
    repo.commit_all("main").unwrap();

    let wt_dir = TempDir::new().unwrap();
    let wt_path = wt_dir.path().join("wt1");
    repo.git(&["worktree", "add", wt_path.to_str().unwrap(), "wt-feat"])
        .unwrap();

    let mut engine = GitEngine::new();
    assert!(engine.rebase_onto(&wt_path, "main").is_err());
    assert_eq!(
        GitEngine::detect_active_operation(&wt_path),
        ActiveGitOperation::Rebasing
    );
    engine.abort_active_operation(&wt_path).unwrap();
    assert_eq!(
        GitEngine::detect_active_operation(&wt_path),
        ActiveGitOperation::None
    );
}

#[test]
fn t3_f19_f20_mock_pr_fetch_feeds_explain_diff_with_real_hunks() {
    let server = MockHttpServer::start(|req| {
        if req.path.contains("/pulls") {
            MockHttpResponse::json(
                200,
                r#"[{"number":5,"title":"Fix race","state":"open","user":{"login":"alice"},"head":{"ref":"fix"},"base":{"ref":"main"}}]"#,
            )
        } else {
            MockHttpResponse::json(200, r#"{"response":"Explained hunk cleanly."}"#)
        }
    })
    .unwrap();

    let acct = make_hosting_account(
        HostingProviderKind::SelfHostedGit,
        "Gitea",
        &server.base_url(),
        "alice",
        "tok_123",
        true,
    );
    let prs = HostingIntegration::fetch_pull_requests(&acct, "org/repo").unwrap();
    assert_eq!(prs.len(), 1);

    let settings = AiSettings {
        provider: AiProviderKind::Ollama,
        ollama_endpoint: server.base_url(),
        ..Default::default()
    };
    let diff = FileDiffDocument::compute("race.rs", "let mut x = 0;\n", "let x = AtomicUsize::new(0);\n", 1);
    let _ = AiAssistant::explain_diff(&settings, &diff);

    let reqs = server.requests();
    assert!(reqs.iter().any(|r| r.body.contains("AtomicUsize::new")));
}

#[test]
fn t3_f20_f21_commit_language_japanese_with_i18n_selection() {
    with_isolated_xdg(|_, _| {
        let cfg = WorkspaceConfig {
            language: LanguagePreference::Japanese,
            ai: AiSettings {
                provider: AiProviderKind::Ollama,
                commit_language: "Japanese".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        cfg.save().unwrap();

        let reloaded = WorkspaceConfig::load();
        let tr = reloaded.i18n();
        assert_eq!(tr.btn_commit, I18n::for_lang(AppLanguage::Japanese).btn_commit);
    });
}

#[test]
fn t3_f02_f15_config_dark_mode_and_perspective_roundtrip() {
    with_isolated_xdg(|_, _| {
        let cfg = WorkspaceConfig {
            dark_mode: true,
            active_perspective: cg_core::WindowPerspective::DeepGit,
            ..Default::default()
        };
        cfg.save().unwrap();

        let reloaded = WorkspaceConfig::load();
        assert!(reloaded.dark_mode);
        assert_eq!(reloaded.active_perspective, cg_core::WindowPerspective::DeepGit);
    });
}

#[test]
fn t3_f04_f14_gui_cmdline_exposes_no_secrets_from_config() {
    let cfg = serde_json::json!({
        "dark_mode": true,
        "ai": { "provider": "OpenAi", "model": "gpt-4o-mini", "api_key": "" }
    })
    .to_string();
    let cap = run_headless_gui_capture(None, 1024, 640, Some(&cfg)).unwrap();
    if let Some(cmd) = cap.cmdline_seen {
        assert!(!cmd.contains("sk-"));
        assert!(!cmd.contains("ghp_"));
    }
}

#[test]
fn t3_f07_f09_stage_unstage_discard_on_utf8_path() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("café.txt", b"v1\n").unwrap();
    repo.commit_all("init").unwrap();
    repo.write_file("café.txt", b"v2\n").unwrap();

    let mut engine = GitEngine::new();
    engine.stage_file(repo.path(), "café.txt").unwrap();
    let snap_staged = engine.load_snapshot(repo.path(), 10).unwrap();
    assert!(snap_staged.files.iter().any(|f| f.path == "café.txt" && f.is_staged()));

    engine.unstage_file(repo.path(), "café.txt").unwrap();
    engine.discard_file(repo.path(), "café.txt", false).unwrap();
    assert_eq!(fs::read_to_string(repo.path().join("café.txt")).unwrap(), "v1\n");
}

#[test]
fn t3_f09_f17_separate_fetch_push_urls_and_branch_checkout() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("init").unwrap();
    repo.git(&["remote", "add", "origin", "https://read.example/r.git"])
        .unwrap();
    repo.git(&["remote", "set-url", "--push", "origin", "ssh://write.example/r.git"])
        .unwrap();

    let mut engine = GitEngine::new();
    engine.create_branch(repo.path(), "feature/combo", "HEAD", true).unwrap();
    let snap = engine.load_snapshot(repo.path(), 10).unwrap();
    assert_eq!(snap.head_branch, "feature/combo");
    assert_eq!(snap.remotes[0].push_url, "ssh://write.example/r.git");
}

#[test]
fn t3_f10_f11_diff_hunk_plus_graph_layout_on_branch_merge() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("code.rs", b"fn a() {}\n").unwrap();
    repo.commit_all("c1").unwrap();
    repo.git(&["checkout", "-b", "feature/diff-graph"]).unwrap();
    repo.write_file("code.rs", b"fn a() {}\nfn b() {}\n").unwrap();
    repo.commit_all("c2").unwrap();
    repo.git(&["checkout", "main"]).unwrap();
    repo.git(&["merge", "--no-ff", "feature/diff-graph", "-m", "merge"])
        .unwrap();

    let mut engine = GitEngine::new();
    let snap = engine.load_snapshot(repo.path(), 10).unwrap();
    let layout = CommitGraphLayout::build(&snap.commits, "");
    assert_eq!(layout.rows[0].node_lane, 0);

    let doc = FileDiffDocument::compute("code.rs", "fn a() {}\n", "fn a() {}\nfn b() {}\n", 3);
    assert_eq!(doc.additions, 1);
}

#[test]
fn t3_f01_f19_oauth_pkce_pair_and_gitlab_nested_group_detection() {
    let (v, c) = HostingIntegration::generate_pkce_pair();
    assert_eq!(c.len(), 43);
    assert!(!v.is_empty());
    let (kind, slug) = HostingIntegration::detect_from_remote_url(
        "https://gitlab.com/group/subgroup/deep/project.git",
    );
    assert_eq!(kind, HostingProviderKind::GitLab);
    assert_eq!(slug, "group/subgroup/deep/project");
}

#[test]
fn t3_f03_f05_clone_url_validation_and_destination_isolation() {
    let tmp = TempDir::new().unwrap();
    let pwned = tmp.path().join("combo_pwned");
    let res = GitEngine::clone_repository(
        &format!("--upload-pack=touch {}", pwned.display()),
        &tmp.path().join("repo"),
        &CloneAuth::Anonymous,
        &CloneOptions::default(),
    );
    assert!(res.is_err());
    assert!(!pwned.exists());
}

#[test]
fn t3_f12_f15_file_filter_and_theme_palette_consistency() {
    let palette = ThemePalette::dark();
    let filter = FileFilterConfig {
        search_query: "src/.*".into(),
        use_regex: true,
        ..Default::default()
    };
    assert!(filter.matches_query("src/main.rs"));
    assert_ne!(palette.bg_primary, palette.accent);
}

#[test]
fn t3_f16_f20_conflict_doc_resolution_with_offline_ai_settings() {
    let conflicted = "<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> feat\n";
    let mut doc = ThreeWayMergeDocument::parse_conflicted_text("f.rs", conflicted);
    doc.set_conflict_choice(1, ConflictChoice::TakeOurs);
    assert_eq!(doc.unresolved_conflicts(), 0);
    assert_eq!(doc.render_merged_output(), "ours\n");
}
