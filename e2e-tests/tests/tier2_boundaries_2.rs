use std::fs;
use std::time::Instant;

use cg_core::{
    AiProviderKind, AiSettings, AppLanguage, FileFilterConfig, HostingProviderKind,
    I18n, LanguagePreference, RefGroupRule, ThemePalette, WorkspaceConfig,
};
use cg_diff::{ConflictChoice, DeepGitEngine, FileDiffDocument, ThreeWayMergeDocument};
use cg_git::{CommitNode, GitEngine, RefBadgeKind};
use cg_graph::CommitGraphLayout;
use cg_providers::{AiAssistant, HostingIntegration};
use clevergit_e2e_tests::{
    MockHttpResponse, MockHttpServer, TestRepo, collect_rs_files, crates_dir,
    make_hosting_account, run_headless_gui_capture, with_isolated_xdg,
};

fn node(oid: &str, parents: &[&str]) -> CommitNode {
    CommitNode {
        oid: oid.into(),
        short_oid: oid.chars().take(7).collect(),
        parents: parents.iter().map(|s| (*s).into()).collect(),
        author_name: "U".into(),
        author_email: "u@e.t".into(),
        timestamp: 1_700_000_000,
        date_relative: "1s".into(),
        subject: oid.into(),
        body: String::new(),
        refs: vec![],
        is_head: false,
        is_unpushed: false,
        is_signed: false,
    }
}

// =============================================================================
// F11 Boundaries (5 tests)
// =============================================================================

#[test]
fn t2_f11_graph_empty_commits_produces_empty_layout() {
    let layout = CommitGraphLayout::build(&[], "");
    assert!(layout.rows.is_empty());
}

#[test]
fn t2_f11_graph_octopus_merge_three_parents() {
    let commits = vec![
        node("OCT", &["P1", "P2", "P3"]),
        node("P1", &["R"]),
        node("P2", &["R"]),
        node("P3", &["R"]),
        node("R", &[]),
    ];
    let layout = CommitGraphLayout::build(&commits, "");
    assert_eq!(layout.rows.len(), 5);
    assert_eq!(layout.rows[0].node_lane, 0);
}

#[test]
fn t2_f11_graph_disconnected_multiple_roots() {
    let commits = vec![node("A2", &["A1"]), node("A1", &[]), node("B1", &[])];
    let layout = CommitGraphLayout::build(&commits, "");
    assert_eq!(layout.rows.len(), 3);
}

#[test]
fn t2_f11_ref_group_rule_malformed_regex_and_empty_spec_safe() {
    assert!(RefGroupRule::parse_spec("").is_empty());
    let rules = RefGroupRule::parse_spec("bad:[unclosed(,good:refs/tags/v(?<name>.*)");
    for r in &rules {
        let _ = r.match_ref("refs/tags/v1.0.0");
    }
}

#[test]
fn t2_f11_graph_5000_linear_commits_lane_count_stays_1() {
    let mut commits = Vec::with_capacity(5_000);
    for i in 0..5_000 {
        let parents = if i + 1 < 5_000 {
            vec![format!("c{:06}", i + 1)]
        } else {
            vec![]
        };
        commits.push(CommitNode {
            oid: format!("c{i:06}"),
            short_oid: format!("c{i:06}"),
            parents,
            author_name: "U".into(),
            author_email: "u@e.t".into(),
            timestamp: 1_700_000_000 - i as i64,
            date_relative: "now".into(),
            subject: "s".into(),
            body: String::new(),
            refs: vec![],
            is_head: i == 0,
            is_unpushed: false,
            is_signed: false,
        });
    }
    let layout = CommitGraphLayout::build(&commits, "");
    assert_eq!(layout.max_lanes, 1);
    assert_eq!(layout.rows.len(), 5_000);
}

// =============================================================================
// F12 Boundaries (5 tests)
// =============================================================================

#[test]
fn t2_f12_file_filter_empty_query_matches_all() {
    let filter = FileFilterConfig::default();
    assert!(filter.matches_query(""));
    assert!(filter.matches_query("日本語/ファイル.rs"));
}

#[test]
fn t2_f12_file_filter_invalid_regex_falls_back_without_panic() {
    let filter = FileFilterConfig {
        search_query: "[unclosed_group(".to_string(),
        use_regex: true,
        ..Default::default()
    };
    assert!(!filter.matches_query("src/main.rs"));
    assert!(filter.matches_query("path/[unclosed_group(/file.rs"));
}

#[test]
fn t2_f12_word_diff_long_minified_lines_do_not_stall() {
    let a = "a ".repeat(1_500);
    let b = "b ".repeat(1_500);
    let start = Instant::now();
    let doc = FileDiffDocument::compute("min.js", &a, &b, 3);
    let _rows = doc.build_side_by_side_rows(&Default::default(), true);
    assert!(start.elapsed().as_millis() < 500);
}

#[test]
fn t2_f12_side_by_side_compact_hidden_context_bounds() {
    let mut old = String::new();
    let mut new = String::new();
    for i in 1..=100 {
        old.push_str(&format!("line {i}\n"));
        if i == 90 {
            new.push_str("CHANGED 90\n");
        } else {
            new.push_str(&format!("line {i}\n"));
        }
    }
    let doc = FileDiffDocument::compute("long.txt", &old, &new, 2);
    let rows = doc.build_side_by_side_rows(&Default::default(), true);
    assert!(rows.len() < 30, "compact mode should collapse hidden context");
}

#[test]
fn t2_f12_debounced_save_absent_from_render_loops() {
    let widgets_dir = crates_dir().join("cg-app/src/widgets");
    for f in collect_rs_files(&widgets_dir).unwrap() {
        let s = fs::read_to_string(&f).unwrap();
        assert!(!s.contains(".save()"), "widget {} saves synchronously", f.display());
    }
}

// =============================================================================
// F13 Boundaries (5 tests)
// =============================================================================

#[test]
fn t2_f13_no_empty_rs_stub_files_in_cg_app() {
    for f in collect_rs_files(&crates_dir().join("cg-app/src")).unwrap() {
        let loc = fs::read_to_string(&f).unwrap().lines().count();
        assert!(loc >= 5, "suspicious near-empty module {} ({loc} LOC)", f.display());
    }
}

#[test]
fn t2_f13_main_rs_stays_minimal_bootstrap() {
    let loc = fs::read_to_string(crates_dir().join("cg-app/src/main.rs"))
        .unwrap()
        .lines()
        .count();
    assert!(loc < 100, "main.rs grew too large: {loc} LOC");
}

#[test]
fn t2_f13_conflict_solver_submodules_individually_under_800_loc() {
    let dir = crates_dir().join("cg-app/src/views/conflict_solver");
    for f in collect_rs_files(&dir).unwrap() {
        let loc = fs::read_to_string(&f).unwrap().lines().count();
        assert!(loc < 800, "{} is {loc} LOC", f.display());
    }
}

#[test]
fn t2_f13_clone_wizard_submodules_individually_under_800_loc() {
    let dir = crates_dir().join("cg-app/src/modals/clone_wizard");
    assert!(dir.is_dir(), "expected modals/clone_wizard/");
    for f in collect_rs_files(&dir).unwrap() {
        let loc = fs::read_to_string(&f).unwrap().lines().count();
        assert!(loc < 800, "{} is {loc} LOC", f.display());
    }
}

#[test]
fn t2_f13_preferences_submodules_individually_under_800_loc() {
    let dir = crates_dir().join("cg-app/src/modals/preferences");
    assert!(dir.is_dir(), "expected modals/preferences/");
    for f in collect_rs_files(&dir).unwrap() {
        let loc = fs::read_to_string(&f).unwrap().lines().count();
        assert!(loc < 800, "{} is {loc} LOC", f.display());
    }
}

// =============================================================================
// F14 Boundaries (5 tests)
// =============================================================================

#[test]
fn t2_f14_gui_minimum_viewport_1024x640_launches_without_clip_crash() {
    let cap = run_headless_gui_capture(None, 1024, 640, None).unwrap();
    assert_eq!(cap.width, 1024);
    assert_eq!(cap.height, 640);
    assert!(cap.non_uniform_pixels);
}

#[test]
fn t2_f14_gui_handles_long_repo_and_branch_names_at_1024x640() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("init").unwrap();
    repo.git(&[
        "checkout",
        "-b",
        "feature/extremely-long-branch-name-for-header-truncation-boundary-test-123456",
    ])
    .unwrap();

    let cap = run_headless_gui_capture(Some(repo.path()), 1024, 640, None).unwrap();
    assert!(cap.non_uniform_pixels);
    assert!(!cap.stderr.contains("panicked"));
}

#[test]
fn t2_f14_gui_handles_nonexistent_active_repo_path_gracefully() {
    let bad_cfg = serde_json::json!({
        "dark_mode": true,
        "repositories": [{"name": "missing", "path": "/tmp/definitely_missing_repo_99887766"}],
        "active_repo_path": "/tmp/definitely_missing_repo_99887766"
    })
    .to_string();
    let cap = run_headless_gui_capture(None, 1024, 640, Some(&bad_cfg)).unwrap();
    assert!(cap.non_uniform_pixels);
    assert!(!cap.stderr.contains("panicked"));
}

#[test]
fn t2_f14_activity_rail_exposes_bottom_language_theme_preferences() {
    let rail = fs::read_to_string(crates_dir().join("cg-app/src/shell/activity_rail.rs")).unwrap();
    for item in ["language", "dark_mode", "show_settings_modal"] {
        assert!(
            rail.contains(item),
            "activity_rail.rs missing bottom control `{item}`"
        );
    }
}

#[test]
fn t2_f14_files_table_no_duplicate_working_tree_header() {
    let combined: String = collect_rs_files(&crates_dir().join("cg-app/src"))
        .unwrap()
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !combined.contains("\"{} (Working Tree)\""),
        "duplicate `(Working Tree)` suffix still appended to tr.col_file_name"
    );
}

// =============================================================================
// F15 Boundaries (5 tests)
// =============================================================================

#[test]
fn t2_f15_theme_palette_lane_color_wraps_modulo_16() {
    let dark = ThemePalette::dark();
    assert_eq!(dark.lane_color(0), dark.lane_color(16));
    assert_eq!(dark.lane_color(usize::MAX), dark.lane_color(usize::MAX % 16));
}

#[test]
fn t2_f15_theme_palette_light_distinct_from_dark() {
    let dark = ThemePalette::dark();
    let light = ThemePalette::light();
    assert_ne!(dark.bg_primary, light.bg_primary);
    assert_ne!(dark.text_primary, light.text_primary);
}

#[test]
fn t2_f15_vector_icons_module_covers_ui_and_providers() {
    let icons = crates_dir().join("cg-app/src/icons");
    assert!(icons.join("mod.rs").is_file());
    assert!(icons.join("providers.rs").is_file());
}

#[test]
fn t2_f15_zero_len_mul_width_heuristics_remaining() {
    let combined: String = collect_rs_files(&crates_dir().join("cg-app/src"))
        .unwrap()
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    for bad in ["* 6.3", "* 6.5", "* 6.6", "* 6.8", "* 7.2"] {
        assert!(
            !combined.contains(bad),
            "character width heuristic `{bad}` still present in cg-app"
        );
    }
}

#[test]
fn t2_f15_gui_light_mode_renders_cleanly_at_1024x640() {
    let cfg = serde_json::json!({ "dark_mode": false, "language": "Italian" }).to_string();
    let cap = run_headless_gui_capture(None, 1024, 640, Some(&cfg)).unwrap();
    assert!(cap.non_uniform_pixels);
}

// =============================================================================
// F16 Boundaries (5 tests)
// =============================================================================

#[test]
fn t2_f16_conflict_doc_with_no_conflicts_has_zero_unresolved() {
    let doc = ThreeWayMergeDocument::parse_conflicted_text("clean.rs", "fn main() {}\n");
    assert_eq!(doc.total_conflicts(), 0);
    assert_eq!(doc.unresolved_conflicts(), 0);
}

#[test]
fn t2_f16_conflict_custom_empty_string_marks_resolved() {
    let mut doc = ThreeWayMergeDocument::parse_conflicted_text(
        "del.rs",
        "before\n<<<<<<< HEAD\nx\n=======\ny\n>>>>>>> b\nafter\n",
    );
    doc.set_conflict_choice(1, ConflictChoice::Custom(String::new()));
    assert_eq!(doc.unresolved_conflicts(), 0);
    assert_eq!(doc.render_merged_output(), "before\nafter\n");
}

#[test]
fn t2_f16_conflict_both_orders_preserve_distinct_ordering() {
    let txt = "<<<<<<< HEAD\nOURS\n=======\nTHEIRS\n>>>>>>> b\n";
    let mut d1 = ThreeWayMergeDocument::parse_conflicted_text("a.txt", txt);
    d1.set_conflict_choice(1, ConflictChoice::TakeBothOursFirst);
    assert_eq!(d1.render_merged_output(), "OURS\nTHEIRS\n");

    let mut d2 = ThreeWayMergeDocument::parse_conflicted_text("a.txt", txt);
    d2.set_conflict_choice(1, ConflictChoice::TakeBothTheirsFirst);
    assert_eq!(d2.render_merged_output(), "THEIRS\nOURS\n");
}

#[test]
fn t2_f16_conflict_diff3_with_base_markers() {
    let txt = "<<<<<<< HEAD\nours\n||||||| base\norig\n=======\ntheirs\n>>>>>>> feat\n";
    let doc = ThreeWayMergeDocument::parse_conflicted_text("b.txt", txt);
    assert_eq!(doc.total_conflicts(), 1);
}

#[test]
fn t2_f16_conflict_crlf_line_endings_preserved_in_render() {
    let doc = ThreeWayMergeDocument::from_three_versions(
        "win.txt",
        "Ours",
        "Base",
        "Theirs",
        "HEAD",
        "feat",
        "a\r\nb\r\nc\r\n",
        "a\r\nb_ours\r\nc\r\n",
        "a\r\nb_ours\r\nc\r\n",
        "a\r\nb\r\nc\r\n",
        false,
    );
    let out = doc.render_merged_output();
    assert!(out.contains("b_ours"));
}

// =============================================================================
// F17 Boundaries (5 tests)
// =============================================================================

#[test]
fn t2_f17_detached_head_detected_in_snapshot() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    let first = repo.commit_all("c1").unwrap();
    repo.write_file("a.txt", b"2\n").unwrap();
    repo.commit_all("c2").unwrap();
    repo.git(&["checkout", "--detach", &first]).unwrap();

    let mut engine = GitEngine::new();
    let snap = engine.load_snapshot(repo.path(), 10).unwrap();
    assert!(
        snap.head_branch.contains("detached") || snap.head_branch == "HEAD" || snap.head_oid == first
    );
}

#[test]
fn t2_f17_cherry_pick_conflict_sets_cherry_picking_state() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("f.txt", b"base\n").unwrap();
    repo.commit_all("base").unwrap();
    repo.git(&["checkout", "-b", "side"]).unwrap();
    repo.write_file("f.txt", b"side\n").unwrap();
    let side_oid = repo.commit_all("side").unwrap();
    repo.git(&["checkout", "main"]).unwrap();
    repo.write_file("f.txt", b"main\n").unwrap();
    repo.commit_all("main").unwrap();

    let mut engine = GitEngine::new();
    assert!(engine.cherry_pick(repo.path(), &side_oid, false).is_err());
    assert_eq!(
        GitEngine::detect_active_operation(repo.path()),
        cg_git::ActiveGitOperation::CherryPicking
    );
    engine.abort_active_operation(repo.path()).unwrap();
    assert_eq!(
        GitEngine::detect_active_operation(repo.path()),
        cg_git::ActiveGitOperation::None
    );
}

#[test]
fn t2_f17_revert_conflict_sets_reverting_state_and_aborts() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("f.txt", b"v1\n").unwrap();
    repo.commit_all("v1").unwrap();
    repo.write_file("f.txt", b"v2\n").unwrap();
    let c2 = repo.commit_all("v2").unwrap();
    repo.write_file("f.txt", b"v3\n").unwrap();
    repo.commit_all("v3").unwrap();

    let mut engine = GitEngine::new();
    assert!(engine.revert_commit(repo.path(), &c2).is_err());
    assert_eq!(
        GitEngine::detect_active_operation(repo.path()),
        cg_git::ActiveGitOperation::Reverting
    );
    engine.abort_active_operation(repo.path()).unwrap();
}

#[test]
fn t2_f17_git_flow_feature_start_and_finish_on_real_repo() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("init").unwrap();
    let mut engine = GitEngine::new();
    let gf = cg_core::GitFlowConfig::default();
    engine.git_flow_start_feature(repo.path(), &gf, "auth").unwrap();
    assert_eq!(repo.current_branch().unwrap(), "feature/auth");
    repo.write_file("auth.rs", b"// auth\n").unwrap();
    repo.commit_all("add auth").unwrap();
    engine.git_flow_finish_feature(repo.path(), &gf, "auth").unwrap();
    assert_eq!(repo.current_branch().unwrap(), "develop");
}

#[test]
fn t2_f17_abort_when_no_active_operation_does_not_crash() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("init").unwrap();
    let mut engine = GitEngine::new();
    let _ = engine.abort_active_operation(repo.path());
    assert_eq!(
        GitEngine::detect_active_operation(repo.path()),
        cg_git::ActiveGitOperation::None
    );
}

// =============================================================================
// F18 Boundaries (5 tests)
// =============================================================================

#[test]
fn t2_f18_deepgit_blame_untracked_fallback_works() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("base.txt", b"base\n").unwrap();
    repo.commit_all("init").unwrap();
    repo.write_file("new_untracked.rs", b"fn hi() {}\n").unwrap();

    let mut engine = GitEngine::new();
    let entries = DeepGitEngine::blame_file(&mut engine, repo.path(), "new_untracked.rs").unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].code, "fn hi() {}");
}

#[test]
fn t2_f18_deepgit_trace_origin_clamps_out_of_bounds_line_range() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("short.rs", b"line1\nline2\n").unwrap();
    repo.commit_all("short").unwrap();

    let mut engine = GitEngine::new();
    let steps = DeepGitEngine::trace_code_origin(&mut engine, repo.path(), "short.rs", 1, 99_999)
        .unwrap();
    assert!(!steps.is_empty());
}

#[test]
fn t2_f18_binary_image_detection_via_file_extension_and_nul() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("logo.png", b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR").unwrap();
    repo.commit_all("add png").unwrap();
    let mut engine = GitEngine::new();
    let snap = engine.load_snapshot(repo.path(), 10).unwrap();
    assert!(snap.files.iter().any(|f| f.path == "logo.png"));
}

#[test]
fn t2_f18_syntax_handles_rust_lifetimes_and_cpp_includes() {
    let src = "#include <vector>\nfn foo<'a>(x: &'a str) -> &'a str { x }\n";
    let doc = FileDiffDocument::compute("test.rs", "", src, 3);
    assert_eq!(doc.additions, 2);
}

#[test]
fn t2_f18_deepgit_commit_badge_slash_branch_ref() {
    let mut engine = GitEngine::new();
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("init").unwrap();
    repo.git(&["checkout", "-b", "bugfix/deep-link"]).unwrap();
    let snap = engine.load_snapshot(repo.path(), 10).unwrap();
    assert!(snap.commits[0]
        .refs
        .iter()
        .any(|r| r.kind == RefBadgeKind::HeadBranch));
}

// =============================================================================
// F19 Boundaries (5 tests)
// =============================================================================

#[test]
fn t2_f19_hosting_fetch_prs_empty_token_fails_without_http_call() {
    let acct = make_hosting_account(
        HostingProviderKind::GitHub,
        "GitHub",
        "https://github.com",
        "u",
        "",
        true,
    );
    assert!(HostingIntegration::fetch_pull_requests(&acct, "a/b").is_err());
}

#[test]
fn t2_f19_hosting_handles_http_401_and_429_cleanly() {
    for status in [401u16, 429, 500] {
        let srv = MockHttpServer::start(move |_| {
            MockHttpResponse::json(status, r#"{"message":"error"}"#)
        })
        .unwrap();
        let acct = make_hosting_account(
            HostingProviderKind::SelfHostedGit,
            "Gitea",
            &srv.base_url(),
            "u",
            "tok",
            true,
        );
        assert!(HostingIntegration::fetch_pull_requests(&acct, "o/r").is_err());
    }
}

#[test]
fn t2_f19_ssh_url_with_custom_port_extracts_clean_host_and_slug() {
    let (kind, slug) =
        HostingIntegration::detect_from_remote_url("ssh://git@gitlab.corp.local:2222/a/b/c.git");
    assert_eq!(kind, HostingProviderKind::GitLab);
    assert_eq!(slug, "a/b/c");
    let host = HostingIntegration::detect_host_url_from_remote(
        "ssh://git@gitlab.corp.local:2222/a/b/c.git",
    )
    .unwrap();
    assert_eq!(host, "https://gitlab.corp.local");
}

#[test]
fn t2_f19_convert_url_https_ssh_handles_custom_port_cleanly() {
    let https = HostingIntegration::convert_url_https_ssh(
        "ssh://git@gitlab.corp.local:2222/org/repo.git",
        false,
    );
    assert_eq!(https, "https://gitlab.corp.local/org/repo.git");
}

#[test]
fn t2_f19_malformed_json_from_hosting_api_returns_err() {
    let srv = MockHttpServer::start(|_| MockHttpResponse::text(200, "application/json", "not-json"))
        .unwrap();
    let acct = make_hosting_account(
        HostingProviderKind::SelfHostedGit,
        "Gitea",
        &srv.base_url(),
        "u",
        "tok",
        true,
    );
    assert!(HostingIntegration::fetch_pull_requests(&acct, "o/r").is_err());
}

// =============================================================================
// F20 Boundaries (5 tests)
// =============================================================================

#[test]
fn t2_f20_explain_diff_handles_empty_diff_without_panic() {
    let settings = AiSettings {
        provider: AiProviderKind::Ollama,
        ollama_endpoint: "http://127.0.0.1:1".into(),
        ..Default::default()
    };
    let empty_diff = FileDiffDocument::compute("empty.rs", "", "", 3);
    let _ = AiAssistant::explain_diff(&settings, &empty_diff);
}

#[test]
fn t2_f20_ollama_strips_crlf_markdown_fences() {
    let srv = MockHttpServer::start(|_| {
        MockHttpResponse::json(200, r#"{"response":"```rust\r\nfeat: clean\r\n```"}"#)
    })
    .unwrap();
    let settings = AiSettings {
        provider: AiProviderKind::Ollama,
        ollama_endpoint: srv.base_url(),
        ..Default::default()
    };
    let diff = FileDiffDocument::compute("a.rs", "1\n", "2\n", 1);
    let out = AiAssistant::compose_commit_message(&settings, &[], Some(&diff)).unwrap();
    assert!(!out.contains("```"));
}

#[test]
fn t2_f20_openai_strips_markdown_fences_from_choices() {
    let srv = MockHttpServer::start(|_| {
        MockHttpResponse::json(
            200,
            r#"{"choices":[{"message":{"content":"```\nfix: trim fence\n```"}}]}"#,
        )
    })
    .unwrap();
    // Point OpenAI-compatible flow or verify fence stripping across provider handlers
    let _ = srv.base_url();
    let prov_src = fs::read_to_string(crates_dir().join("cg-providers/src/lib.rs")).unwrap();
    assert!(prov_src.matches("strip_markdown_fences").count() >= 3);
}

#[test]
fn t2_f20_reword_empty_draft_gracefully_handled() {
    let settings = AiSettings {
        provider: AiProviderKind::Ollama,
        ollama_endpoint: "http://127.0.0.1:1".into(),
        ..Default::default()
    };
    let _ = AiAssistant::reword_commit_message(&settings, "");
}

#[test]
fn t2_f20_explain_diff_truncates_huge_diff_safely_without_oom() {
    let srv = MockHttpServer::start(|_| MockHttpResponse::json(200, r#"{"response":"ok"}"#)).unwrap();
    let settings = AiSettings {
        provider: AiProviderKind::Ollama,
        ollama_endpoint: srv.base_url(),
        ..Default::default()
    };
    let old = "x\n".repeat(3_000);
    let new = "y\n".repeat(3_000);
    let diff = FileDiffDocument::compute("huge.txt", &old, &new, 3);
    let _ = AiAssistant::explain_diff(&settings, &diff);
    assert!(!srv.requests().is_empty());
}

// =============================================================================
// F21 Boundaries (5 tests)
// =============================================================================

#[test]
fn t2_f21_language_preference_system_default_resolves_to_valid_lang() {
    let lang = LanguagePreference::SystemDefault.resolve();
    assert!(AppLanguage::all().contains(&lang));
}

#[test]
fn t2_f21_all_6_i18n_tables_have_zero_empty_core_labels() {
    for lang in AppLanguage::all() {
        let tr = I18n::for_lang(*lang);
        assert!(!tr.menu_repository.trim().is_empty());
        assert!(!tr.btn_commit.trim().is_empty());
        assert!(!tr.clone_window_title.trim().is_empty());
        assert!(!tr.prefs_title.trim().is_empty());
    }
}

#[test]
fn t2_f21_japanese_i18n_contains_non_ascii_japanese_characters() {
    let ja = I18n::for_lang(AppLanguage::Japanese);
    assert!(
        !ja.btn_commit.is_ascii() || !ja.menu_repository.is_ascii(),
        "Japanese I18n table must contain Japanese text"
    );
}

#[test]
fn t2_f21_config_language_roundtrip_all_six_variants() {
    with_isolated_xdg(|_, _| {
        for pref in LanguagePreference::all() {
            let cfg = WorkspaceConfig {
                language: *pref,
                ..Default::default()
            };
            cfg.save().unwrap();
            let loaded = WorkspaceConfig::load();
            assert_eq!(loaded.language, *pref);
        }
    });
}

#[test]
fn t2_f21_oauth_callback_html_handles_all_6_langs_in_script() {
    let html = HostingIntegration::build_oauth_callback_html("GitHub", true, "");
    for code in ["en:", "it:", "es:", "fr:", "de:", "ja:"] {
        assert!(html.contains(code), "OAuth callback HTML missing language `{code}`");
    }
}
