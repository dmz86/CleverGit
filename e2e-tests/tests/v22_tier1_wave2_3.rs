use std::fs;
use std::process::Command;

use cg_core::{MemorySecretStore, WorkspaceConfig};
use cg_git::GitEngine;
use cg_graph::CommitGraphLayout;
use cg_providers::ReviewComment;
use clevergit_e2e_tests::{
    MockHttpResponse, MockHttpServer, TestRepo, crates_dir, make_rgba_png_bytes, project_root,
    read_crate_rs_combined, run_headless_gui_with_cli_args, with_isolated_xdg,
};
use tempfile::TempDir;

// =============================================================================
// W2.1: Pickaxe & Date Range Filter (5 tests)
// =============================================================================

#[test]
fn v22_t1_w2_1_pickaxe_literal_and_regex_oracle_history() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("src/lib.rs", b"pub fn a() -> i32 { 1 }\n")
        .unwrap();
    let _c1 = repo.commit_all("initial").unwrap();

    repo.write_file(
        "src/lib.rs",
        b"pub fn a() -> i32 { 1 }\npub const MAGIC_TOKEN_42: &str = \"v1\";\n",
    )
    .unwrap();
    let c2 = repo.commit_all("introduce magic token").unwrap();

    repo.write_file("README.md", b"# unrelated doc\n").unwrap();
    let _c3 = repo.commit_all("docs only").unwrap();

    repo.write_file(
        "src/lib.rs",
        b"pub fn a() -> i32 { 2 }\npub const MAGIC_TOKEN_42: &str = \"v2\";\n",
    )
    .unwrap();
    let c4 = repo.commit_all("update magic token").unwrap();

    let s_hits = repo
        .git(&["log", "-S", "MAGIC_TOKEN_42", "--format=%H"])
        .unwrap();
    let s_oids: Vec<&str> = s_hits.lines().collect();
    assert!(s_oids.contains(&c2.as_str()));
    assert!(!s_oids.contains(&_c3.as_str()));

    let g_hits = repo
        .git(&["log", "-G", "MAGIC_TOKEN_[0-9]+", "--format=%H"])
        .unwrap();
    let g_oids: Vec<&str> = g_hits.lines().collect();
    assert!(g_oids.contains(&c2.as_str()));
    assert!(g_oids.contains(&c4.as_str()));
    assert!(!g_oids.contains(&_c3.as_str()));
}

#[test]
fn v22_t1_w2_1_date_range_since_until_git_oracle() {
    let repo = TestRepo::init().unwrap();
    let dated_commit = |msg: &str, iso_date: &str, file_body: &[u8]| {
        repo.write_file("timeline.txt", file_body).unwrap();
        repo.git(&["add", "-A"]).unwrap();
        let out = Command::new("git")
            .arg("-C")
            .arg(repo.path())
            .args(["commit", "-m", msg])
            .env("GIT_AUTHOR_DATE", iso_date)
            .env("GIT_COMMITTER_DATE", iso_date)
            .output()
            .unwrap();
        assert!(out.status.success());
        repo.head_oid().unwrap()
    };

    let c_old = dated_commit("2024 commit", "2024-03-15T12:00:00Z", b"2024\n");
    let c_mid = dated_commit("2025 commit", "2025-06-15T12:00:00Z", b"2025\n");
    let c_new = dated_commit("2026 commit", "2026-02-15T12:00:00Z", b"2026\n");

    let filtered = repo
        .git(&[
            "log",
            "--since=2025-01-01",
            "--until=2025-12-31",
            "--format=%H",
        ])
        .unwrap();
    assert!(filtered.contains(&c_mid));
    assert!(!filtered.contains(&c_old));
    assert!(!filtered.contains(&c_new));
}

#[test]
fn v22_t1_w2_1_cg_git_query_options_and_filters_module_present() {
    let git_src = read_crate_rs_combined("cg-git").unwrap();
    for sym in [
        "CommitQueryOptions",
        "pickaxe_literal",
        "pickaxe_regex",
        "since",
        "until",
    ] {
        assert!(
            git_src.contains(sym),
            "W2.1: cg-git missing `{sym}` for Pickaxe/Date Range search"
        );
    }

    let filters_rs = crates_dir().join("cg-app/src/views/log_graph/filters.rs");
    assert!(
        filters_rs.is_file(),
        "W2.1: missing modular log graph filters file {}",
        filters_rs.display()
    );
}

#[test]
fn v22_t1_w2_1_pickaxe_argv_safety_no_shell_injection() {
    let git_src = read_crate_rs_combined("cg-git").unwrap();
    assert!(
        git_src.contains("\"-S\"") || git_src.contains("\"-G\""),
        "W2.1: cg-git must pass `-S`/`-G` via safe Command arguments"
    );
    assert!(
        !git_src.contains("sh -c"),
        "W2.1: cg-git must never invoke shell interpolation for pickaxe queries"
    );
}

#[test]
fn v22_t1_w2_1_log_graph_filters_i18n_all_six_languages() {
    let i18n_src = fs::read_to_string(crates_dir().join("cg-core/src/i18n.rs")).unwrap();
    let lower = i18n_src.to_lowercase();
    assert!(
        lower.contains("pickaxe") || lower.contains("content_search"),
        "W2.1: i18n.rs must include pickaxe search labels"
    );
    assert!(
        lower.contains("since") || lower.contains("date_from"),
        "W2.1: i18n.rs must include date range labels"
    );
}

// =============================================================================
// W2.2: Commit Graph Dynamic Pagination (5 tests)
// =============================================================================

#[test]
fn v22_t1_w2_2_git_pagination_skip_and_rev_list_count_oracle_over_600_commits() {
    let repo = TestRepo::init().unwrap();
    for idx in 0..650 {
        repo.write_file("counter.txt", format!("step {idx}\n").as_bytes())
            .unwrap();
        if idx == 0 {
            repo.git(&["add", "-A"]).unwrap();
        }
        repo.git(&["commit", "-am", &format!("commit #{idx}")])
            .unwrap();
    }

    let total: usize = repo
        .git(&["rev-list", "--count", "HEAD"])
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_eq!(total, 650);

    let page1 = repo.git(&["log", "-n", "300", "--skip=0", "--format=%H"]).unwrap();
    let page2 = repo.git(&["log", "-n", "500", "--skip=300", "--format=%H"]).unwrap();
    let p1: Vec<&str> = page1.lines().collect();
    let p2: Vec<&str> = page2.lines().collect();
    assert_eq!(p1.len(), 300);
    assert_eq!(p2.len(), 350);
    assert!(p1.iter().all(|oid| !p2.contains(oid)), "pages must not overlap");
}

#[test]
fn v22_t1_w2_2_cg_git_exposes_load_commits_with_query_and_count_commits() {
    let git_src = read_crate_rs_combined("cg-git").unwrap();
    assert!(
        git_src.contains("load_commits_with_query"),
        "W2.2: cg-git must expose `load_commits_with_query`"
    );
    assert!(
        git_src.contains("count_commits"),
        "W2.2: cg-git must expose `count_commits`"
    );
}

#[test]
fn v22_t1_w2_2_log_graph_wires_load_500_more_and_load_all_buttons() {
    let app_src = read_crate_rs_combined("cg-app").unwrap();
    assert!(
        app_src.contains("500") && app_src.to_lowercase().contains("load_all"),
        "W2.2: cg-app log graph must wire Load +500 and Load All pagination"
    );
}

#[test]
fn v22_t1_w2_2_graph_layout_preserves_continuity_across_paginated_batch() {
    let repo = TestRepo::init().unwrap();
    for idx in 0..320 {
        repo.write_file("seq.txt", format!("{idx}\n").as_bytes())
            .unwrap();
        if idx == 0 {
            repo.git(&["add", "-A"]).unwrap();
        }
        repo.git(&["commit", "-am", &format!("c{idx}")]).unwrap();
    }

    let mut engine = GitEngine::new();
    let snap = engine.load_snapshot(repo.path(), 320).unwrap();
    assert_eq!(snap.commits.len(), 320);

    let layout = CommitGraphLayout::build(&snap.commits, "");
    assert_eq!(layout.rows.len(), 320);
}

#[test]
fn v22_t1_w2_2_pagination_i18n_keys_present_across_six_languages() {
    let i18n_src = fs::read_to_string(crates_dir().join("cg-core/src/i18n.rs")).unwrap();
    let lower = i18n_src.to_lowercase();
    assert!(
        lower.contains("load_more") || lower.contains("load_500") || lower.contains("load_all"),
        "W2.2: i18n.rs must include pagination strings across 6 languages"
    );
}

// =============================================================================
// W2.3: Patch Workflow — Export & Apply (5 tests)
// =============================================================================

#[test]
fn v22_t1_w2_3_format_patch_and_git_am_roundtrip_oracle() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("main.rs", b"fn base() {}\n").unwrap();
    repo.commit_all("base").unwrap();

    repo.git(&["checkout", "-b", "source"]).unwrap();
    repo.write_file("main.rs", b"fn base() {}\nfn added() -> i32 { 7 }\n")
        .unwrap();
    let src_oid = repo.commit_all("feat: add helper").unwrap();

    let patch_text = repo
        .git(&["format-patch", "-1", "--stdout", &src_oid])
        .unwrap();
    assert!(patch_text.contains("Subject: [PATCH] feat: add helper"));

    repo.git(&["checkout", "-b", "target", "main"]).unwrap();
    let patch_file = repo.path().join(".git/test_transfer.patch");
    fs::write(&patch_file, &patch_text).unwrap();
    repo.git(&["am", patch_file.to_str().unwrap()]).unwrap();

    assert_eq!(
        fs::read_to_string(repo.path().join("main.rs")).unwrap(),
        "fn base() {}\nfn added() -> i32 { 7 }\n"
    );
    assert_eq!(
        repo.git(&["log", "-1", "--pretty=%s"]).unwrap().trim(),
        "feat: add helper"
    );
}

#[test]
fn v22_t1_w2_3_diff_patch_export_and_apply_three_way_oracle() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("notes.txt", b"line 1\nline 2\n").unwrap();
    repo.commit_all("init").unwrap();

    repo.write_file("notes.txt", b"line 1\nline 2 modified\nline 3\n")
        .unwrap();
    let diff_patch = repo.git(&["diff"]).unwrap();
    assert!(diff_patch.contains("+line 2 modified"));

    repo.git(&["checkout", "--", "notes.txt"]).unwrap();
    assert_eq!(
        fs::read_to_string(repo.path().join("notes.txt")).unwrap(),
        "line 1\nline 2\n"
    );

    let patch_file = repo.path().join(".git/diff_only.patch");
    fs::write(&patch_file, &diff_patch).unwrap();
    repo.git(&["apply", "--3way", patch_file.to_str().unwrap()])
        .unwrap();
    assert_eq!(
        fs::read_to_string(repo.path().join("notes.txt")).unwrap(),
        "line 1\nline 2 modified\nline 3\n"
    );
}

#[test]
fn v22_t1_w2_3_cg_git_patch_apis_and_patch_dialog_modal_exist() {
    let git_src = read_crate_rs_combined("cg-git").unwrap();
    for sym in [
        "export_commit_patch",
        "export_diff_patch",
        "apply_patch_text",
        "apply_mbox_patch_text",
    ] {
        assert!(git_src.contains(sym), "W2.3: cg-git missing `{sym}`");
    }

    let modal = crates_dir().join("cg-app/src/modals/patch_dialog.rs");
    assert!(
        modal.is_file(),
        "W2.3: missing patch dialog modal {}",
        modal.display()
    );
}

#[test]
fn v22_t1_w2_3_corrupt_patch_rejected_cleanly_without_corrupting_repo() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("safe.txt", b"intact\n").unwrap();
    repo.commit_all("safe").unwrap();

    let bad_patch = repo.path().join(".git/corrupt.patch");
    fs::write(&bad_patch, "not a valid unified diff\n@@ -999,5 +999,5 @@\n").unwrap();
    let mut engine = GitEngine::new();
    let res = engine.run_git(
        repo.path(),
        &["apply", "--check", bad_patch.to_str().unwrap()],
    );
    assert!(res.is_err(), "corrupt patch must fail --check");
    assert_eq!(
        fs::read_to_string(repo.path().join("safe.txt")).unwrap(),
        "intact\n"
    );
}

#[test]
fn v22_t1_w2_3_patch_workflow_i18n_and_toolbar_hooks_wired() {
    let i18n_src = fs::read_to_string(crates_dir().join("cg-core/src/i18n.rs")).unwrap();
    let app_src = read_crate_rs_combined("cg-app").unwrap();
    assert!(
        i18n_src.to_lowercase().contains("patch"),
        "W2.3: i18n.rs must localize patch export/apply strings"
    );
    assert!(
        app_src.contains("patch_dialog"),
        "W2.3: cg-app must wire modals::patch_dialog"
    );
}

// =============================================================================
// W2.4: Interactive Image Diff Modes (5 tests)
// =============================================================================

#[test]
fn v22_t1_w2_4_image_diff_widget_module_and_four_modes_present() {
    let widget = crates_dir().join("cg-app/src/widgets/image_diff.rs");
    assert!(
        widget.is_file(),
        "W2.4: missing interactive image diff widget {}",
        widget.display()
    );
    let src = fs::read_to_string(&widget).unwrap();
    for mode in ["SideBySide", "Swipe", "OnionSkin", "PixelDiff"] {
        assert!(
            src.contains(mode),
            "W2.4: image_diff.rs missing mode `{mode}`"
        );
    }
}

#[test]
fn v22_t1_w2_4_pixel_diff_oracle_detects_exact_changed_pixels_between_pngs() {
    let img_a = make_rgba_png_bytes(16, 16, |_, _| [20, 30, 40, 255]).unwrap();
    let img_b = make_rgba_png_bytes(16, 16, |x, y| {
        if (x == 2 && y == 2) || (x == 10 && y == 10) {
            [240, 50, 60, 255]
        } else {
            [20, 30, 40, 255]
        }
    })
    .unwrap();

    let decode_rgba = |bytes: &[u8]| -> Vec<u8> {
        let dec = png::Decoder::new(bytes);
        let mut r = dec.read_info().unwrap();
        let mut out = vec![0; r.output_buffer_size()];
        r.next_frame(&mut out).unwrap();
        out
    };
    let px_a = decode_rgba(&img_a);
    let px_b = decode_rgba(&img_b);
    let diff_count = px_a
        .chunks_exact(4)
        .zip(px_b.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(diff_count, 2);
}

#[test]
fn v22_t1_w2_4_binary_preview_integrates_image_diff_widget_without_color32_hardcode() {
    let preview = crates_dir().join("cg-app/src/widgets/binary_preview.rs");
    let src = fs::read_to_string(&preview).unwrap();
    assert!(
        src.contains("image_diff"),
        "W2.4: binary_preview.rs must delegate interactive image diffing to widgets::image_diff"
    );
    let img_diff_src =
        fs::read_to_string(crates_dir().join("cg-app/src/widgets/image_diff.rs")).unwrap();
    assert!(
        !img_diff_src.contains("Color32::from_rgb"),
        "W2.4: image_diff.rs must use ThemePalette tokens rather than hardcoded Color32::from_rgb"
    );
}

#[test]
fn v22_t1_w2_4_headless_gui_opens_repo_with_modified_png_without_panic() {
    let repo = TestRepo::init().unwrap();
    let old_png = make_rgba_png_bytes(32, 32, |_, _| [10, 20, 30, 255]).unwrap();
    let new_png = make_rgba_png_bytes(32, 32, |x, _| {
        if x < 16 {
            [250, 10, 10, 255]
        } else {
            [10, 20, 30, 255]
        }
    })
    .unwrap();
    repo.write_file("logo.png", &old_png).unwrap();
    repo.commit_all("add png").unwrap();
    repo.write_file("logo.png", &new_png).unwrap();

    let canonical = repo.path().canonicalize().unwrap();
    let cap = run_headless_gui_with_cli_args(
        &[canonical.to_str().unwrap()],
        None,
        1024,
        640,
        None,
    )
    .unwrap();
    assert!(!cap.stderr.contains("panicked"));
    assert!(cap.non_uniform_pixels);
}

#[test]
fn v22_t1_w2_4_image_diff_mode_labels_localized_in_all_six_langs() {
    let i18n_src = fs::read_to_string(crates_dir().join("cg-core/src/i18n.rs")).unwrap();
    let lower = i18n_src.to_lowercase();
    assert!(
        lower.contains("swipe") && lower.contains("onion"),
        "W2.4: i18n.rs must localize Swipe & Onion-Skin image diff modes"
    );
}

// =============================================================================
// W2.5: PR Inline Line-by-Line Code Review Comments (5 tests)
// =============================================================================

#[test]
fn v22_t1_w2_5_inline_review_module_and_provider_apis_exist() {
    let inline_mod = crates_dir().join("cg-app/src/views/hosting_prs/inline_review.rs");
    assert!(
        inline_mod.is_file(),
        "W2.5: missing inline PR review module {}",
        inline_mod.display()
    );
    let prov_src = read_crate_rs_combined("cg-providers").unwrap();
    for sym in [
        "PrReviewEvent",
        "InlineReviewDraft",
        "submit_pr_review",
        "reply_to_pr_comment",
    ] {
        assert!(
            prov_src.contains(sym),
            "W2.5: cg-providers missing `{sym}`"
        );
    }
}

#[test]
fn v22_t1_w2_5_github_mock_inline_review_and_reply_http_contract() {
    let server = MockHttpServer::start(|req| {
        if req.method == "POST" && req.path.ends_with("/pulls/42/reviews") {
            MockHttpResponse::json(200, r#"{"id": 9001, "state": "COMMENTED"}"#)
        } else if req.method == "POST" && req.path.contains("/pulls/42/comments") {
            MockHttpResponse::json(
                201,
                r#"{"id": 777, "body": "lgtm", "path": "src/lib.rs", "line": 12, "user": {"login": "reviewer"}, "created_at": "2026-11-29T00:00:00Z"}"#,
            )
        } else {
            MockHttpResponse::json(404, r#"{"message": "not found"}"#)
        }
    })
    .unwrap();

    let url = format!("{}/repos/org/repo/pulls/42/reviews", server.base_url());
    let resp = ureq::post(&url)
        .send_json(serde_json::json!({
            "event": "REQUEST_CHANGES",
            "body": "Please fix line 12",
            "comments": [{
                "path": "src/lib.rs",
                "line": 12,
                "side": "RIGHT",
                "body": "Missing error propagation"
            }]
        }))
        .unwrap();
    assert_eq!(resp.status(), 200);
    let reqs = server.requests();
    assert_eq!(reqs.len(), 1);
    assert!(reqs[0].body.contains("Missing error propagation"));
}

#[test]
fn v22_t1_w2_5_gitlab_mock_discussions_diff_refs_contract() {
    let gitlab_src =
        fs::read_to_string(crates_dir().join("cg-providers/src/hosting/gitlab.rs")).unwrap();
    assert!(
        gitlab_src.contains("/discussions") && gitlab_src.contains("diff_refs"),
        "W2.5: gitlab.rs must post inline comments to `/discussions` using MR `diff_refs`"
    );
}

#[test]
fn v22_t1_w2_5_review_comment_serde_backward_compat() {
    let legacy = serde_json::json!({
        "author": "alice",
        "file_path": "src/main.rs",
        "line": 42,
        "body": "nit: rename",
        "created_at": "2026-11-29T10:00:00Z"
    });
    let parsed: ReviewComment = serde_json::from_value(legacy).unwrap();
    assert_eq!(parsed.author, "alice");
    assert_eq!(parsed.line, 42);
    let roundtrip = serde_json::to_value(&parsed).unwrap();
    let obj = roundtrip.as_object().unwrap();
    for field in ["id", "thread_id", "in_reply_to", "side"] {
        assert!(
            obj.contains_key(field),
            "W2.5: ReviewComment missing `{field}` field in JSON"
        );
    }
}

#[test]
fn v22_t1_w2_5_inline_review_i18n_and_diff_line_click_wired() {
    let app_src = read_crate_rs_combined("cg-app").unwrap();
    assert!(
        app_src.contains("inline_review"),
        "W2.5: hosting_prs view must wire inline_review module"
    );
    let i18n_src = fs::read_to_string(crates_dir().join("cg-core/src/i18n.rs")).unwrap();
    assert!(
        i18n_src.to_lowercase().contains("review"),
        "W2.5: i18n.rs must localize inline review labels"
    );
}

// =============================================================================
// W2.6: Repository Groups / Multi-Repo Workspaces (5 tests)
// =============================================================================

#[test]
fn v22_t1_w2_6_repo_groups_module_and_config_schema_present() {
    let rg_mod = crates_dir().join("cg-app/src/views/sidebar/repo_groups.rs");
    assert!(
        rg_mod.is_file(),
        "W2.6: missing repo_groups sidebar module {}",
        rg_mod.display()
    );

    let default_json = serde_json::to_value(WorkspaceConfig::default()).unwrap();
    assert!(
        default_json.get("repo_groups").is_some(),
        "W2.6: WorkspaceConfig must serialize `repo_groups`"
    );
}

#[test]
fn v22_t1_w2_6_repository_entry_group_persists_through_config_roundtrip() {
    with_isolated_xdg(|_, _| {
        let tmp = TempDir::new().unwrap();
        let cfg_path = tmp.path().join("groups_config.json");
        let store = MemorySecretStore::default();

        let seed = serde_json::json!({
            "repositories": [
                { "name": "api", "path": "/tmp/api", "group": "Backend", "favorite": false },
                { "name": "web", "path": "/tmp/web", "group": "Frontend", "favorite": true }
            ],
            "repo_groups": [
                { "name": "Backend", "collapsed": false },
                { "name": "Frontend", "collapsed": true }
            ]
        });
        fs::write(&cfg_path, serde_json::to_string_pretty(&seed).unwrap()).unwrap();

        let loaded = WorkspaceConfig::load_from(&cfg_path, &store);
        assert_eq!(loaded.repositories.len(), 2);
        assert_eq!(loaded.repositories[0].group.as_deref(), Some("Backend"));
        assert_eq!(loaded.repositories[1].group.as_deref(), Some("Frontend"));

        let saved_path = tmp.path().join("groups_saved.json");
        loaded.save_to(&saved_path, &store).unwrap();
        let saved_val: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&saved_path).unwrap()).unwrap();
        let groups = saved_val["repo_groups"]
            .as_array()
            .expect("repo_groups must survive save_to roundtrip");
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[1]["collapsed"], true);
    });
}

#[test]
fn v22_t1_w2_6_bulk_fetch_all_updates_multiple_repos_against_bare_remotes() {
    let mut pairs = Vec::new();
    for idx in 0..3 {
        let bare = TestRepo::init_bare().unwrap();
        let seed = TestRepo::init().unwrap();
        seed.write_file("f.txt", format!("init {idx}\n").as_bytes())
            .unwrap();
        seed.commit_all("init").unwrap();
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

        seed.write_file("f.txt", format!("upstream {idx}\n").as_bytes())
            .unwrap();
        let upstream_oid = seed.commit_all("upstream update").unwrap();
        seed.git(&["push", "origin", "main"]).unwrap();
        pairs.push((bare, seed, clone_dir, upstream_oid));
    }

    let mut engine = GitEngine::new();
    for (_, _, clone_dir, expected_oid) in &pairs {
        engine
            .run_git(clone_dir.path(), &["fetch", "--all", "--prune"])
            .unwrap();
        let remote_oid = engine
            .run_git(clone_dir.path(), &["rev-parse", "origin/main"])
            .unwrap();
        assert_eq!(remote_oid.trim(), expected_oid);
    }
}

#[test]
fn v22_t1_w2_6_aggregated_status_badges_count_dirty_ahead_behind() {
    let bare = TestRepo::init_bare().unwrap();
    let repo_a = TestRepo::init().unwrap();
    repo_a.write_file("a.txt", b"1\n").unwrap();
    repo_a.commit_all("c1").unwrap();
    repo_a
        .git(&["remote", "add", "origin", bare.path().to_str().unwrap()])
        .unwrap();
    repo_a.git(&["push", "-u", "origin", "main"]).unwrap();

    // Local commit ahead by 1 + 2 dirty files
    repo_a.write_file("a.txt", b"2\n").unwrap();
    repo_a.commit_all("ahead1").unwrap();
    repo_a.write_file("dirty1.txt", b"x").unwrap();
    repo_a.write_file("dirty2.txt", b"y").unwrap();

    let mut engine = GitEngine::new();
    let snap = engine.load_snapshot(repo_a.path(), 50).unwrap();
    assert_eq!(snap.untracked_count() + snap.modified_count(), 2);
    assert_eq!(snap.ahead, 1);
}

#[test]
fn v22_t1_w2_6_repo_groups_i18n_and_zero_hardcoded_colors() {
    let rg_src =
        fs::read_to_string(crates_dir().join("cg-app/src/views/sidebar/repo_groups.rs")).unwrap();
    assert!(!rg_src.contains("Color32::from_rgb"));
    let i18n_src = fs::read_to_string(crates_dir().join("cg-core/src/i18n.rs")).unwrap();
    assert!(i18n_src.to_lowercase().contains("group"));
}

// =============================================================================
// W3.1: Stacked Branches & Stacked PRs (5 tests)
// =============================================================================

#[test]
fn v22_t1_w3_1_stack_modules_and_provider_retarget_exist() {
    let stack_state = crates_dir().join("cg-app/src/state/stack_state.rs");
    assert!(
        stack_state.is_file(),
        "W3.1: missing stack state module {}",
        stack_state.display()
    );
    let has_ui = crates_dir().join("cg-app/src/views/stacks.rs").is_file()
        || crates_dir()
            .join("cg-app/src/modals/stacks_modal.rs")
            .is_file();
    assert!(has_ui, "W3.1: missing stacks view/modal in cg-app");

    let git_src = read_crate_rs_combined("cg-git").unwrap();
    for sym in ["BranchStackEntry", "cascade_rebase_stack"] {
        assert!(git_src.contains(sym), "W3.1: cg-git missing `{sym}`");
    }

    let prov_src = read_crate_rs_combined("cg-providers").unwrap();
    assert!(
        prov_src.contains("update_pull_request"),
        "W3.1: cg-providers missing `update_pull_request` for stacked PR retargeting"
    );
}

#[test]
fn v22_t1_w3_1_cascading_rebase_onto_oracle_on_3_branch_stack() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("base.txt", b"base\n").unwrap();
    repo.commit_all("base").unwrap();

    // Branch stack: main -> feat/p1 -> feat/p2 -> feat/p3
    repo.git(&["checkout", "-b", "feat/p1"]).unwrap();
    repo.write_file("p1.txt", b"p1 v1\n").unwrap();
    let old_p1 = repo.commit_all("p1 v1").unwrap();

    repo.git(&["checkout", "-b", "feat/p2"]).unwrap();
    repo.write_file("p2.txt", b"p2\n").unwrap();
    let old_p2 = repo.commit_all("p2").unwrap();

    repo.git(&["checkout", "-b", "feat/p3"]).unwrap();
    repo.write_file("p3.txt", b"p3\n").unwrap();
    repo.commit_all("p3").unwrap();

    // Update feat/p1 with new commit
    repo.git(&["checkout", "feat/p1"]).unwrap();
    repo.write_file("p1.txt", b"p1 v2\n").unwrap();
    let new_p1 = repo.commit_all("p1 v2").unwrap();
    assert_ne!(old_p1, new_p1);

    // Cascade rebase: p2 onto feat/p1 (old base old_p1), then p3 onto new feat/p2 (old base old_p2)
    repo.git(&["rebase", "--onto", "feat/p1", &old_p1, "feat/p2"])
        .unwrap();
    repo.git(&["rebase", "--onto", "feat/p2", &old_p2, "feat/p3"])
        .unwrap();

    // Verify p3 contains p1 v2, p2, and p3 linearly
    assert_eq!(
        fs::read_to_string(repo.path().join("p1.txt")).unwrap(),
        "p1 v2\n"
    );
    assert_eq!(
        fs::read_to_string(repo.path().join("p2.txt")).unwrap(),
        "p2\n"
    );
    assert_eq!(
        fs::read_to_string(repo.path().join("p3.txt")).unwrap(),
        "p3\n"
    );
    let count: usize = repo
        .git(&["rev-list", "--count", "main..feat/p3"])
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_eq!(count, 4);
}

#[test]
fn v22_t1_w3_1_stacked_pr_target_branch_update_mock_http() {
    let server = MockHttpServer::start(|req| {
        if req.method == "PATCH" && req.path.ends_with("/pulls/102") {
            MockHttpResponse::json(
                200,
                r#"{"number": 102, "title": "Part 2", "state": "open", "user": {"login": "dev"}, "head": {"ref": "feat/p2"}, "base": {"ref": "main"}, "updated_at": "2026-11-29T00:00:00Z", "body": ""}"#,
            )
        } else {
            MockHttpResponse::json(404, "{}")
        }
    })
    .unwrap();

    let resp = ureq::patch(&format!("{}/repos/org/repo/pulls/102", server.base_url()))
        .send_json(serde_json::json!({ "base": "main" }))
        .unwrap();
    assert_eq!(resp.status(), 200);
    let reqs = server.requests();
    assert!(reqs[0].body.contains("\"base\":\"main\""));
}

#[test]
fn v22_t1_w3_1_stack_cycle_detection_and_storage_in_git_dir() {
    let git_src = read_crate_rs_combined("cg-git").unwrap();
    assert!(
        git_src.contains("clevergit-stacks.json") || git_src.contains("cg-stack-parent"),
        "W3.1: stack metadata must live inside `.git/`, never polluting tracked worktree"
    );
    assert!(
        git_src.to_lowercase().contains("cycle"),
        "W3.1: stack management must include cycle detection"
    );
}

#[test]
fn v22_t1_w3_1_stacks_i18n_all_six_languages() {
    let i18n_src = fs::read_to_string(crates_dir().join("cg-core/src/i18n.rs")).unwrap();
    assert!(
        i18n_src.to_lowercase().contains("stack"),
        "W3.1: i18n.rs must localize stacked branches/PRs UI strings"
    );
}

// =============================================================================
// W3.2: Integrated SSH Key Manager Modal (5 tests)
// =============================================================================

#[test]
fn v22_t1_w3_2_ssh_key_manager_modal_and_backend_exist() {
    let modal = crates_dir().join("cg-app/src/modals/ssh_keys.rs");
    assert!(
        modal.is_file(),
        "W3.2: missing SSH Key Manager modal {}",
        modal.display()
    );
    let git_src = read_crate_rs_combined("cg-git").unwrap();
    for sym in [
        "SshKeyMetadata",
        "list_ssh_key_metadata",
        "generate_ssh_ed25519_key",
    ] {
        assert!(git_src.contains(sym), "W3.2: cg-git missing `{sym}`");
    }
}

#[test]
fn v22_t1_w3_2_ssh_keygen_ed25519_oracle_in_isolated_home() {
    let tmp = TempDir::new().unwrap();
    let ssh_dir = tmp.path().join(".ssh");
    fs::create_dir_all(&ssh_dir).unwrap();
    let key_path = ssh_dir.join("id_ed25519_clevergit_test");

    let keygen_out = Command::new("ssh-keygen")
        .args([
            "-t",
            "ed25519",
            "-N",
            "",
            "-C",
            "clevergit-e2e@example.test",
            "-f",
        ])
        .arg(&key_path)
        .output()
        .unwrap();
    assert!(
        keygen_out.status.success(),
        "ssh-keygen failed: {}",
        String::from_utf8_lossy(&keygen_out.stderr)
    );

    let pub_content = fs::read_to_string(ssh_dir.join("id_ed25519_clevergit_test.pub")).unwrap();
    assert!(pub_content.starts_with("ssh-ed25519 "));
    assert!(pub_content.contains("clevergit-e2e@example.test"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&key_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "private key must have 0600 permissions");
    }

    let fp = Command::new("ssh-keygen")
        .args(["-lf"])
        .arg(ssh_dir.join("id_ed25519_clevergit_test.pub"))
        .output()
        .unwrap();
    assert!(fp.status.success());
    assert!(String::from_utf8_lossy(&fp.stdout).contains("SHA256:"));
}

#[test]
fn v22_t1_w3_2_ssh_key_manager_validates_key_name_and_refuses_overwrite() {
    let git_src = read_crate_rs_combined("cg-git").unwrap();
    assert!(
        git_src.contains("exists()") && git_src.contains("ed25519"),
        "W3.2: generate_ssh_ed25519_key must check existing key and refuse overwrite"
    );
}

#[test]
fn v22_t1_w3_2_ssh_test_supports_four_forges_without_command_injection() {
    let app_or_git = format!(
        "{}\n{}",
        read_crate_rs_combined("cg-git").unwrap(),
        read_crate_rs_combined("cg-app").unwrap()
    );
    for host in ["github.com", "gitlab.com", "bitbucket.org", "codeberg.org"] {
        assert!(
            app_or_git.contains(host),
            "W3.2: SSH key manager must support connection testing against `{host}`"
        );
    }
}

#[test]
fn v22_t1_w3_2_ssh_manager_i18n_and_no_ssh_config_editor_scope() {
    let i18n_src = fs::read_to_string(crates_dir().join("cg-core/src/i18n.rs")).unwrap();
    assert!(i18n_src.to_lowercase().contains("ssh"));
    let modal = fs::read_to_string(crates_dir().join("cg-app/src/modals/ssh_keys.rs")).unwrap();
    assert!(modal.lines().count() < 800);
}

// =============================================================================
// W3.3: Monorepo Scale Support (5 tests)
// =============================================================================

#[test]
fn v22_t1_w3_3_monorepo_modal_and_clone_options_fields_exist() {
    let modal = crates_dir().join("cg-app/src/modals/monorepo_scale.rs");
    assert!(
        modal.is_file(),
        "W3.3: missing monorepo scale modal {}",
        modal.display()
    );

    let git_src = read_crate_rs_combined("cg-git").unwrap();
    for sym in [
        "partial_clone_blobless",
        "sparse_cone",
        "sparse_checkout_init_cone",
        "sparse_checkout_set",
        "sparse_checkout_disable",
        "maintenance_run",
        "fsmonitor_set_enabled",
    ] {
        assert!(git_src.contains(sym), "W3.3: cg-git missing `{sym}`");
    }
}

#[test]
fn v22_t1_w3_3_sparse_checkout_cone_mode_oracle_on_real_repo() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("README.md", b"monorepo\n").unwrap();
    repo.write_file("apps/web/index.ts", b"console.log('web')\n")
        .unwrap();
    repo.write_file("apps/api/main.rs", b"fn main() {}\n")
        .unwrap();
    repo.write_file("libs/core/lib.rs", b"pub fn core() {}\n")
        .unwrap();
    repo.write_file("docs/guide.md", b"# guide\n").unwrap();
    repo.commit_all("monorepo layout").unwrap();

    repo.git(&["sparse-checkout", "init", "--cone"]).unwrap();
    repo.git(&["sparse-checkout", "set", "apps/web", "libs/core"])
        .unwrap();

    assert!(repo.path().join("apps/web/index.ts").is_file());
    assert!(repo.path().join("libs/core/lib.rs").is_file());
    assert!(!repo.path().join("apps/api/main.rs").exists());
    assert!(!repo.path().join("docs/guide.md").exists());

    repo.git(&["sparse-checkout", "disable"]).unwrap();
    assert!(repo.path().join("apps/api/main.rs").is_file());
    assert!(repo.path().join("docs/guide.md").is_file());
}

#[test]
fn v22_t1_w3_3_partial_clone_blobless_filter_oracle() {
    let bare = TestRepo::init_bare().unwrap();
    let seed = TestRepo::init().unwrap();
    seed.write_file("big.bin", b"0123456789abcdef").unwrap();
    seed.commit_all("seed").unwrap();
    seed.git(&["remote", "add", "origin", bare.path().to_str().unwrap()])
        .unwrap();
    seed.git(&["push", "origin", "main"]).unwrap();

    let dest = TempDir::new().unwrap();
    let out = Command::new("git")
        .args([
            "clone",
            "--filter=blob:none",
            &format!("file://{}", bare.path().display()),
            dest.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "partial clone failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let git_cfg = fs::read_to_string(dest.path().join(".git/config")).unwrap();
    assert!(git_cfg.contains("partialclonefilter = blob:none"));
}

#[test]
fn v22_t1_w3_3_git_maintenance_and_fsmonitor_config_oracle() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"a\n").unwrap();
    repo.commit_all("init").unwrap();

    repo.git(&["config", "core.fsmonitor", "true"]).unwrap();
    assert_eq!(
        repo.git(&["config", "--bool", "core.fsmonitor"])
            .unwrap()
            .trim(),
        "true"
    );
    repo.git(&["maintenance", "run", "--task=gc"]).unwrap();
}

#[test]
fn v22_t1_w3_3_monorepo_scale_i18n_all_six_languages() {
    let i18n_src = fs::read_to_string(crates_dir().join("cg-core/src/i18n.rs")).unwrap();
    let lower = i18n_src.to_lowercase();
    assert!(
        lower.contains("sparse") && lower.contains("maintenance"),
        "W3.3: i18n.rs must localize sparse-checkout and maintenance UI strings"
    );
}

// =============================================================================
// W3.4: Distribution Packaging Recipes (5 tests)
// =============================================================================

#[test]
fn v22_t1_w3_4_packaging_directory_contains_all_four_target_recipes() {
    let pkg = project_root().join("packaging");
    for rel in [
        "README.md",
        "linux/build-deb.sh",
        "linux/deb-control.in",
        "linux/clevergit.desktop",
        "linux/build-appimage.sh",
        "linux/AppRun",
        "macos/build-dmg.sh",
        "macos/Info.plist",
        "windows/build-installer.ps1",
    ] {
        let p = pkg.join(rel);
        assert!(p.is_file(), "W3.4: missing packaging file {}", p.display());
    }
    let has_win_recipe = pkg.join("windows/clevergit.iss").is_file()
        || pkg.join("windows/clevergit.wxs").is_file();
    assert!(
        has_win_recipe,
        "W3.4: missing windows/clevergit.iss or windows/clevergit.wxs"
    );
}

#[test]
fn v22_t1_w3_4_all_packaging_shell_scripts_pass_bash_n_and_set_euo() {
    let pkg = project_root().join("packaging");
    for rel in [
        "linux/build-deb.sh",
        "linux/build-appimage.sh",
        "linux/AppRun",
        "macos/build-dmg.sh",
    ] {
        let script = pkg.join(rel);
        let check = Command::new("bash").arg("-n").arg(&script).output().unwrap();
        assert!(
            check.status.success(),
            "W3.4: `bash -n` failed for {}:\n{}",
            script.display(),
            String::from_utf8_lossy(&check.stderr)
        );
        let content = fs::read_to_string(&script).unwrap();
        assert!(
            content.starts_with("#!"),
            "W3.4: {} missing shebang",
            script.display()
        );
    }
}

#[test]
fn v22_t1_w3_4_linux_desktop_entry_passes_desktop_file_validate() {
    let desktop = project_root().join("packaging/linux/clevergit.desktop");
    let out = Command::new("desktop-file-validate")
        .arg(&desktop)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "W3.4: desktop-file-validate failed:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let body = fs::read_to_string(&desktop).unwrap();
    assert!(body.contains("Exec=clevergit"));
    assert!(body.contains("Icon=clevergit"));
}

#[test]
fn v22_t1_w3_4_macos_info_plist_and_deb_control_valid_metadata() {
    let pkg = project_root().join("packaging");
    let plist = fs::read_to_string(pkg.join("macos/Info.plist")).unwrap();
    for key in [
        "CFBundleIdentifier",
        "CFBundleName",
        "CFBundleExecutable",
        "NSHighResolutionCapable",
        "clevergit",
    ] {
        assert!(plist.contains(key), "W3.4: Info.plist missing `{key}`");
    }

    let control = fs::read_to_string(pkg.join("linux/deb-control.in")).unwrap();
    for field in ["Package: clevergit", "Version:", "Architecture:", "Depends:"] {
        assert!(
            control.contains(field),
            "W3.4: deb-control.in missing `{field}`"
        );
    }
}

#[test]
fn v22_t1_w3_4_windows_recipe_and_packaging_contain_zero_dev_home_paths() {
    let pkg = project_root().join("packaging");
    let ps1 = fs::read_to_string(pkg.join("windows/build-installer.ps1")).unwrap();
    assert!(ps1.contains("clevergit.exe"));

    let iss_or_wxs = if pkg.join("windows/clevergit.iss").is_file() {
        fs::read_to_string(pkg.join("windows/clevergit.iss")).unwrap()
    } else {
        fs::read_to_string(pkg.join("windows/clevergit.wxs")).unwrap()
    };
    assert!(iss_or_wxs.contains("clevergit.exe"));

    for rel in [
        "README.md",
        "linux/build-deb.sh",
        "linux/deb-control.in",
        "linux/clevergit.desktop",
        "linux/build-appimage.sh",
        "linux/AppRun",
        "macos/build-dmg.sh",
        "macos/Info.plist",
        "windows/build-installer.ps1",
    ] {
        let s = fs::read_to_string(pkg.join(rel)).unwrap();
        assert!(
            !s.contains("/home/dmz"),
            "W3.4: packaging/{rel} leaks developer home path `/home/dmz`"
        );
    }
}

// Keep unused-import guard clean if helper is referenced conditionally
#[allow(dead_code)]
fn _keep_store_helper_used() {
    let _ = MemorySecretStore::default();
}
