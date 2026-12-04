use std::path::PathBuf;

use cg_core::{
    LanguagePreference, StandardSubView, WindowPerspective, WorkspaceConfig,
};
use cg_diff::FileDiffDocument;
use cg_git::{BranchInfo, CommitNode, RepositorySnapshot};
use cg_graph::CommitGraphLayout;
use eframe::egui;

use crate::app::CleverGitApp;
use crate::tests::collect_egui_text_shapes;
use crate::views::workspace::parity_extras::wrap_line_preserving_indent;

#[test]
fn test_word_wrap_preserving_indent_splits_long_lines_cleanly() {
    let line = "        let very_long_variable_name = compute_something(alpha, beta, gamma, delta);";
    let wrapped = wrap_line_preserving_indent(line, 40);
    assert!(wrapped.len() >= 2, "Expected long line to wrap into >=2 segments");
    assert!(
        wrapped[1].starts_with("        "),
        "Continuation line must preserve 8-space leading indentation: {:?}",
        wrapped
    );
}

#[test]
fn test_multi_tab_repo_bar_and_standard_my_history_render_cleanly_at_1024x640() {
    let mut cfg = WorkspaceConfig {
        active_perspective: WindowPerspective::Standard,
        standard_sub_view: StandardSubView::MyHistory,
        language: LanguagePreference::Italian,
        open_repo_tabs: vec![
            PathBuf::from("/tmp/repo-alpha"),
            PathBuf::from("/tmp/repo-beta"),
        ],
        active_repo_path: Some(PathBuf::from("/tmp/repo-alpha")),
        ..WorkspaceConfig::default()
    };
    cfg.diff.diff_word_wrap = true;
    let mut app = CleverGitApp::new_for_test(cfg);
    app.snapshot = RepositorySnapshot {
        root_path: PathBuf::from("/tmp/repo-alpha"),
        head_branch: "feature/payments".into(),
        head_oid: "1111111111111111111111111111111111111111".into(),
        branches_local: vec![
            BranchInfo {
                name: "feature/payments".into(),
                full_ref: "refs/heads/feature/payments".into(),
                is_current: true,
                is_remote: false,
                upstream: Some("origin/feature/payments".into()),
                ahead: 2,
                behind: 1,
                head_oid: "11111111".into(),
                last_subject: "PROJ-42: wire checkout".into(),
            },
            BranchInfo {
                name: "main".into(),
                full_ref: "refs/heads/main".into(),
                is_current: false,
                is_remote: false,
                upstream: Some("origin/main".into()),
                ahead: 0,
                behind: 0,
                head_oid: "00000000".into(),
                last_subject: "Initial release".into(),
            },
        ],
        ..RepositorySnapshot::default()
    };

    let ctx = egui::Context::default();
    ctx.options_mut(|o| o.warn_on_id_clash = true);
    let out = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1024.0, 640.0),
            )),
            ..Default::default()
        },
        |c| app.render_obsidian_frame(c),
    );
    let mut texts = Vec::new();
    collect_egui_text_shapes(&out.shapes, &mut texts);
    assert!(texts.iter().any(|t| t.contains("repo-alpha")));
    assert!(texts.iter().any(|t| t.contains("repo-beta")));
    assert!(texts.iter().any(|t| t.contains("feature/payments")));
}

#[test]
fn test_parity_modals_render_with_zero_id_clashes() {
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
    app.parity.feature_flow_open = true;
    app.parity.lfs_modal_open = true;
    app.parity.gerrit_modal_open = true;
    app.parity.agents_modal_open = true;
    app.parity.pending_commit_drop = Some(("aaaaaaa".into(), "bbbbbbb".into()));
    app.parity.reword_modal_open = true;
    app.parity.reword_target_oid = "aaaaaaa".into();
    app.parity.reword_draft = "Updated commit subject".into();
    app.parity.reword_target_is_signed = true;

    let ctx = egui::Context::default();
    ctx.options_mut(|o| o.warn_on_id_clash = true);
    let out = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        },
        |c| app.render_parity_modals(c),
    );
    let mut texts = Vec::new();
    collect_egui_text_shapes(&out.shapes, &mut texts);
    let clashes: Vec<&String> = texts
        .iter()
        .filter(|t| t.contains("First use of") || t.contains("Double use of"))
        .collect();
    assert!(clashes.is_empty(), "Modal ID clashes detected: {clashes:?}");
}

#[test]
fn test_wrapped_diff_and_log_overlap_render_cleanly() {
    let mut cfg = WorkspaceConfig {
        active_perspective: WindowPerspective::LogGraph,
        ..WorkspaceConfig::default()
    };
    cfg.diff.diff_word_wrap = true;
    let mut app = CleverGitApp::new_for_test(cfg);
    app.snapshot.commits = vec![
        CommitNode {
            oid: "2222222222222222222222222222222222222222".into(),
            short_oid: "2222222".into(),
            parents: vec!["1111111111111111111111111111111111111111".into()],
            author_name: "Alice".into(),
            author_email: "alice@example.com".into(),
            timestamp: 2000,
            date_relative: "1m ago".into(),
            subject: "Update shared.rs".into(),
            body: String::new(),
            refs: vec![],
            is_head: true,
            is_unpushed: true,
            is_signed: true,
        },
        CommitNode {
            oid: "1111111111111111111111111111111111111111".into(),
            short_oid: "1111111".into(),
            parents: vec![],
            author_name: "Bob".into(),
            author_email: "bob@example.com".into(),
            timestamp: 1000,
            date_relative: "5m ago".into(),
            subject: "Add shared.rs".into(),
            body: String::new(),
            refs: vec![],
            is_head: false,
            is_unpushed: false,
            is_signed: false,
        },
    ];
    app.snapshot
        .commit_touched_files
        .insert("2222222222222222222222222222222222222222".into(), vec!["src/shared.rs".into()]);
    app.snapshot
        .commit_touched_files
        .insert("1111111111111111111111111111111111111111".into(), vec!["src/shared.rs".into()]);
    app.graph_layout = CommitGraphLayout::build(&app.snapshot.commits, "");
    app.selection.selected_commit_oid = Some("2222222222222222222222222222222222222222".into());
    app.selection.current_diff = Some(FileDiffDocument::compute(
        "src/shared.rs",
        "    let a = 1;\n",
        "    let a = 1234567890_1234567890_1234567890_1234567890_1234567890;\n",
        3,
    ));

    let ctx = egui::Context::default();
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        },
        |c| app.render_obsidian_frame(c),
    );
    assert_eq!(
        app.parity
            .commit_overlaps
            .get("1111111111111111111111111111111111111111")
            .map(|o| o.shared_with_anchor),
        Some(1)
    );
}

#[test]
fn ai_settings_follow_active_gui_language() {
    let mut app = CleverGitApp::new_for_test(cg_core::WorkspaceConfig::default());
    app.config.ai.commit_language = "en".to_string();

    app.config.language = cg_core::LanguagePreference::Italian;
    assert_eq!(app.ai_settings_for_gui_language().commit_language, "ita");

    app.config.language = cg_core::LanguagePreference::Japanese;
    assert_eq!(app.ai_settings_for_gui_language().commit_language, "jpn");

    app.config.language = cg_core::LanguagePreference::German;
    assert_eq!(app.ai_settings_for_gui_language().commit_language, "deu");

    app.config.language = cg_core::LanguagePreference::English;
    assert_eq!(app.ai_settings_for_gui_language().commit_language, "eng");

    app.config.ai.follow_gui_language = false;
    app.config.ai.commit_language = "fr".to_string();
    app.config.language = cg_core::LanguagePreference::Italian;
    assert_eq!(app.ai_settings_for_gui_language().commit_language, "fr");
}

#[test]
fn agy_models_discovery_defaults_to_flash_when_present() {
    let mut app = CleverGitApp::new_for_test(cg_core::WorkspaceConfig::default());
    app.config.ai.provider = cg_core::AiProviderKind::GeminiAgy;
    app.config.ai.model = "obsolete-model-id".to_string();

    let sample = vec![
        cg_providers::AgyModelEntry {
            id: "gemini-4-neon-high".into(),
            label: "Gemini 4 Neon (High)".into(),
        },
        cg_providers::AgyModelEntry {
            id: "gemini-3.8-flash-high".into(),
            label: "Gemini 3.8 Flash (High)".into(),
        },
        cg_providers::AgyModelEntry {
            id: "gemini-3.8-flash-low".into(),
            label: "Gemini 3.8 Flash (Low)".into(),
        },
    ];
    app.apply_discovered_agy_models(sample.clone(), false);
    assert_eq!(app.config.ai.model, "gemini-3.8-flash-low");
    assert_eq!(app.selection.agy_models[0].id, "gemini-3.8-flash-low");

    // Explicit user choice present in Antigravity list is preserved on regular refresh
    app.config.ai.model = "gemini-4-neon-high".to_string();
    app.apply_discovered_agy_models(sample.clone(), false);
    assert_eq!(app.config.ai.model, "gemini-4-neon-high");

    // Switching back / forcing default always restores Flash when present
    app.apply_discovered_agy_models(sample, true);
    assert_eq!(app.config.ai.model, "gemini-3.8-flash-low");
}

#[test]
fn file_compare_modal_renders_old_vs_new_side_by_side_cleanly() {
    let mut app = CleverGitApp::new_for_test(cg_core::WorkspaceConfig::default());
    let doc = FileDiffDocument::compute("src/demo.rs", "let old = 1;\n", "let new = 2;\n", 3);
    app.modals.file_compare.open = true;
    app.modals.file_compare.title_path = "src/demo.rs".into();
    app.modals.file_compare.old_label = "abcd1234^".into();
    app.modals.file_compare.new_label = "abcd1234".into();
    app.modals.file_compare.doc = Some(doc);
    app.modals.file_compare.rebuild_sbs_rows();
    assert!(!app.modals.file_compare.sbs_rows.is_empty());

    let ctx = egui::Context::default();
    ctx.options_mut(|o| o.warn_on_id_clash = true);
    let mut last_shapes = Vec::new();
    for _ in 0..2 {
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 800.0),
                )),
                ..Default::default()
            },
            |c| app.render_obsidian_frame(c),
        );
        last_shapes = out.shapes;
    }
    let texts: Vec<String> = crate::tests::collect_egui_text_rects(&last_shapes)
        .into_iter()
        .map(|(t, _, _)| t)
        .collect();
    assert!(texts.iter().any(|t| t.contains("abcd1234^")));
    assert!(texts.iter().any(|t| t.contains("abcd1234")));
}

#[test]
fn markdown_ai_popup_parses_formatting_and_preserves_snake_case() {
    let palette = cg_core::ThemePalette::dark();
    let job = crate::widgets::markdown::build_inline_markdown_job(
        "**Scopo:** salvataggio (*WIP*) su `feature/T-6_New_Branch` e T-6_New_Branch",
        13.0,
        &palette,
    );
    assert!(job.text.contains("Scopo:"));
    assert!(job.text.contains("WIP"));
    assert!(job.text.contains("feature/T-6_New_Branch"));
    assert!(job.text.contains("T-6_New_Branch"));
    assert!(!job.text.contains("**"));
    assert!(!job.text.contains("*WIP*"));

    let mut app = CleverGitApp::new_for_test(cg_core::WorkspaceConfig::default());
    app.parity.custom_ai_result_open = true;
    app.parity.custom_ai_result_title = "Spiega con AI — 505d3ed9".into();
    app.parity.custom_ai_result_body =
        "## Riepilogo\n- **Scopo:** Salvataggio intermedio su `feature/T-6_New_Branch`.\n```rust\nlet x = 1;\n```"
            .into();

    let ctx = egui::Context::default();
    ctx.options_mut(|o| o.warn_on_id_clash = true);
    let mut last_shapes = Vec::new();
    for _ in 0..2 {
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 800.0),
                )),
                ..Default::default()
            },
            |c| app.render_obsidian_frame(c),
        );
        last_shapes = out.shapes;
    }
    let texts: Vec<String> = crate::tests::collect_egui_text_rects(&last_shapes)
        .into_iter()
        .map(|(t, _, _)| t)
        .collect();
    assert!(texts.iter().any(|t| t.contains("Riepilogo")));
    assert!(texts.iter().any(|t| t.contains("Scopo:")));
    assert!(texts.iter().any(|t| t.contains("let x = 1;")));
}

#[test]
fn snapshot_disk_cache_roundtrip_and_repo_path_guard() {
    let tmp = tempfile::TempDir::new().unwrap();
    let repo_a = tmp.path().join("repo_a");
    let repo_b = tmp.path().join("repo_b");
    let cache_file = tmp.path().join("snap_cache.json");

    let snap = cg_git::RepositorySnapshot {
        root_path: repo_a.clone(),
        head_branch: "main".into(),
        head_oid: "1111111111111111111111111111111111111111".into(),
        ..Default::default()
    };
    crate::state::snapshot_cache::save_cached_snapshot_to_path(&cache_file, &snap).unwrap();

    let loaded = crate::state::snapshot_cache::load_cached_snapshot_from_path(&cache_file, &repo_a)
        .expect("cached snapshot should load for matching repo");
    assert_eq!(loaded.head_branch, "main");
    assert_eq!(loaded.head_oid, snap.head_oid);

    // Must ignore cache if repo path does not match (hash collision guard)
    assert!(
        crate::state::snapshot_cache::load_cached_snapshot_from_path(&cache_file, &repo_b)
            .is_none()
    );
}

#[test]
fn test_clicking_across_branches_files_commit_graph_changes_keeps_arrow_focus_exclusive() {
    use cg_git::{FileChangeKind, FileStatusEntry};
    use eframe::egui::{Event, Key, Modifiers, RawInput};

    let ctx = egui::Context::default();
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig {
        active_perspective: WindowPerspective::Standard,
        ..Default::default()
    });
    let oid1 = "1111111111111111111111111111111111111111";
    let oid2 = "2222222222222222222222222222222222222222";
    app.snapshot.branches_local = vec![
        BranchInfo {
            name: "main".into(),
            full_ref: "refs/heads/main".into(),
            is_current: true,
            is_remote: false,
            upstream: None,
            ahead: 0,
            behind: 0,
            head_oid: oid1.into(),
            last_subject: "first".into(),
        },
        BranchInfo {
            name: "dev".into(),
            full_ref: "refs/heads/dev".into(),
            is_current: false,
            is_remote: false,
            upstream: None,
            ahead: 0,
            behind: 0,
            head_oid: oid2.into(),
            last_subject: "second".into(),
        },
    ];
    app.snapshot.files = vec![
        FileStatusEntry {
            path: "a.rs".into(),
            orig_path: None,
            index_status: FileChangeKind::Clean,
            worktree_status: FileChangeKind::Modified,
            is_conflicted: false,
            is_submodule: false,
        },
        FileStatusEntry {
            path: "b.rs".into(),
            orig_path: None,
            index_status: FileChangeKind::Clean,
            worktree_status: FileChangeKind::Modified,
            is_conflicted: false,
            is_submodule: false,
        },
    ];
    let mk = |oid: &str, short: &str, parents: Vec<String>| CommitNode {
        oid: oid.into(),
        short_oid: short.into(),
        parents,
        author_name: "Dev".into(),
        author_email: "dev@example.com".into(),
        timestamp: 1_700_000_000,
        date_relative: "now".into(),
        subject: short.into(),
        body: String::new(),
        refs: vec![],
        is_head: oid == oid1,
        is_unpushed: false,
        is_signed: false,
    };
    app.snapshot.commits = vec![mk(oid1, "1111111", vec![oid2.into()]), mk(oid2, "2222222", vec![])];
    app.graph_layout = CommitGraphLayout::build(&app.snapshot.commits, &app.config.ref_group_spec);
    app.selection.selected_file_path = Some("a.rs".into());
    app.selection.selected_commit_oid = Some(oid1.into());
    let _ = ctx.run(RawInput::default(), |c| app.render_obsidian_frame(c));

    app.focus_branch_tree(&ctx, Some(0));
    app.focus_files_table(&ctx, false);
    app.focus_commit_graph(&ctx);
    assert!(!app.layout_state.branch_tree_focused);
    assert!(app.selection.files_focus_staged.is_none());
    let arrow_down = RawInput {
        events: vec![Event::Key {
            key: Key::ArrowDown,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        ..Default::default()
    };
    let _ = ctx.run(arrow_down, |c| app.render_obsidian_frame(c));
    assert_eq!(app.layout_state.branch_tree_cursor, Some(0));
    assert_eq!(app.selection.selected_file_path.as_deref(), Some("a.rs"));
    assert_eq!(app.selection.selected_commit_oid.as_deref(), Some(oid2));

    app.clear_all_tile_list_focus();
    let arrow_up = RawInput {
        events: vec![Event::Key {
            key: Key::ArrowUp,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        ..Default::default()
    };
    let _ = ctx.run(arrow_up, |c| app.render_obsidian_frame(c));
    assert_eq!(app.selection.selected_commit_oid.as_deref(), Some(oid2));
    assert_eq!(app.selection.selected_file_path.as_deref(), Some("a.rs"));
}
