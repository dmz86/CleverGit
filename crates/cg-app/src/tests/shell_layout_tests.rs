use std::path::PathBuf;

use super::dock_layout_tests::assert_no_text_rect_intersections;
use super::{collect_egui_text_rects, collect_egui_text_shapes};
use crate::app::{left_sidebar_visible_for_perspective, CleverGitApp};
use crate::state::DiffViewStyle;
use cg_core::{
    DiffPreferencesConfig, LanguagePreference, PersistedDiffStyle, WindowPerspective,
    WorkspaceConfig, WorkspaceLayoutConfig,
};

#[test]
fn test_sidebar_visibility_contract_by_perspective() {
    assert!(left_sidebar_visible_for_perspective(
        WindowPerspective::WorkingTree
    ));
    assert!(left_sidebar_visible_for_perspective(
        WindowPerspective::Standard
    ));
    assert!(left_sidebar_visible_for_perspective(
        WindowPerspective::LogGraph
    ));
    assert!(!left_sidebar_visible_for_perspective(
        WindowPerspective::DeepGit
    ));
    assert!(!left_sidebar_visible_for_perspective(
        WindowPerspective::ConflictSolver
    ));
    assert!(!left_sidebar_visible_for_perspective(
        WindowPerspective::Hosting
    ));
}

#[test]
fn test_workspace_layout_and_diff_preferences_sync_preserves_conflict_solver() {
    let cfg = WorkspaceConfig {
        active_perspective: WindowPerspective::ConflictSolver,
        layout: WorkspaceLayoutConfig {
            window_width: 1280.0,
            window_height: 800.0,
            window_x: Some(40.0),
            window_y: Some(25.0),
            window_maximized: false,
            left_sidebar_width: 310.0,
            left_sidebar_split_ratio: 0.48,
            files_split_ratio: 0.56,
            diff_sbs_split_ratio: 0.52,
            deepgit_split_ratio: 0.58,
            ..WorkspaceLayoutConfig::default()
        },
        diff: DiffPreferencesConfig {
            diff_style: PersistedDiffStyle::Unified,
            diff_compact: true,
            diff_ignore_ws: true,
            ..DiffPreferencesConfig::default()
        },
        ..WorkspaceConfig::default()
    };

    let mut app = CleverGitApp::new_for_test(cfg);
    assert_eq!(
        app.config.active_perspective,
        WindowPerspective::ConflictSolver
    );
    assert_eq!(app.layout_state.left_sidebar_width, 310.0);
    assert_eq!(app.layout_state.files_split_ratio, 0.56);
    assert_eq!(app.layout_state.window_width, 1280.0);
    assert_eq!(app.selection.diff_style, DiffViewStyle::Unified);
    assert!(app.selection.diff_compact);
    assert!(app.selection.diff_ignore_ws);

    app.layout_state.left_sidebar_width = 275.0;
    app.layout_state.files_split_ratio = 0.44;
    app.layout_state.window_width = 1440.0;
    app.layout_state.window_height = 900.0;
    app.selection.diff_style = DiffViewStyle::SideBySide;
    app.selection.diff_compact = false;
    app.sync_layout_to_config();

    assert_eq!(app.config.layout.left_sidebar_width, 275.0);
    assert_eq!(app.config.layout.files_split_ratio, 0.44);
    assert_eq!(app.config.layout.window_width, 1440.0);
    assert_eq!(app.config.layout.window_height, 900.0);
    assert_eq!(app.config.diff.diff_style, PersistedDiffStyle::SideBySide);
    assert!(!app.config.diff.diff_compact);
    assert_eq!(
        app.config.active_perspective,
        WindowPerspective::ConflictSolver
    );
}

#[test]
fn test_obsidian_shell_all_perspectives_render_cleanly_at_1024x640() {
    for persp in [
        WindowPerspective::WorkingTree,
        WindowPerspective::Standard,
        WindowPerspective::LogGraph,
        WindowPerspective::DeepGit,
        WindowPerspective::ConflictSolver,
        WindowPerspective::Hosting,
    ] {
        let cfg = WorkspaceConfig {
            active_perspective: persp,
            language: LanguagePreference::English,
            active_repo_path: Some(PathBuf::from("/tmp/cg-shell-perspectives-test")),
            ..WorkspaceConfig::default()
        };
        let mut app = CleverGitApp::new_for_test(cfg);
        let ctx = egui::Context::default();
        ctx.options_mut(|opt| opt.warn_on_id_clash = true);

        let mut last_shapes = Vec::new();
        for frame in 0..2 {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1024.0, 640.0),
                    )),
                    ..Default::default()
                },
                |c| {
                    app.render_obsidian_frame(c);
                },
            );
            let mut texts = Vec::new();
            collect_egui_text_shapes(&output.shapes, &mut texts);
            let clashes: Vec<String> = texts
                .into_iter()
                .filter(|t| {
                    t.contains("\u{1F525}")
                        || t.contains("First use of")
                        || t.contains("Second use of")
                        || t.contains("Double use of")
                })
                .collect();
            assert!(
                clashes.is_empty(),
                "perspective {:?} frame {frame} emitted widget ID clashes: {clashes:?}",
                persp
            );
            last_shapes = output.shapes;
        }
        assert_no_text_rect_intersections(
            &last_shapes,
            egui::vec2(1024.0, 640.0),
            &[],
            &format!("default-{persp:?}"),
        );
    }
}

#[test]
fn test_ctrl_p_and_cmd_p_toggle_command_palette_open_and_closed() {
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
    let ctx = egui::Context::default();
    assert!(!app.modals.show_command_palette);

    let key_input = |ctrl: bool, command: bool| {
        let modifiers = egui::Modifiers {
            ctrl,
            command,
            ..Default::default()
        };
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1024.0, 640.0),
            )),
            modifiers,
            events: vec![egui::Event::Key {
                key: egui::Key::P,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        }
    };

    let _ = ctx.run(key_input(true, false), |c| {
        app.handle_shortcuts(c);
        app.render_obsidian_frame(c);
    });
    assert!(app.modals.show_command_palette, "Ctrl+P should open palette");

    let _ = ctx.run(key_input(true, false), |c| {
        app.handle_shortcuts(c);
        app.render_obsidian_frame(c);
    });
    assert!(
        !app.modals.show_command_palette,
        "Second Ctrl+P should close palette"
    );

    let _ = ctx.run(key_input(false, true), |c| {
        app.handle_shortcuts(c);
        app.render_obsidian_frame(c);
    });
    assert!(app.modals.show_command_palette, "Cmd+P should open palette");

    let _ = ctx.run(key_input(false, true), |c| {
        app.handle_shortcuts(c);
        app.render_obsidian_frame(c);
    });
    assert!(
        !app.modals.show_command_palette,
        "Second Cmd+P should close palette"
    );
}

#[test]
fn test_debounced_mark_config_dirty_persists_layout_diff_and_window_without_on_exit() {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let cfg_path = dir.path().join("workspace.json");
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
    app.config_saver = crate::worker::ConfigSaveManager::new_for_test(
        cfg_path.clone(),
        std::time::Duration::from_millis(20),
    );
    let ctx = egui::Context::default();

    app.layout_state.left_sidebar_width = 295.0;
    app.layout_state.window_width = 1366.0;
    app.layout_state.window_height = 768.0;
    app.layout_state.window_x = Some(48.0);
    app.layout_state.window_y = Some(32.0);
    app.selection.diff_style = DiffViewStyle::Unified;
    app.selection.diff_compact = true;
    app.selection.diff_ignore_ws = true;
    app.conflict.conflict_show_base_changes = true;
    app.mark_config_dirty(&ctx);

    std::thread::sleep(std::time::Duration::from_millis(35));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !cfg_path.exists() {
        app.poll_background_tasks(&ctx);
        assert!(std::time::Instant::now() < deadline, "config never flushed");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    let loaded =
        WorkspaceConfig::load_from(&cfg_path, &cg_core::MemorySecretStore::new());
    assert_eq!(loaded.layout.left_sidebar_width, 295.0);
    assert_eq!(loaded.layout.window_width, 1366.0);
    assert_eq!(loaded.layout.window_height, 768.0);
    assert_eq!(loaded.layout.window_x, Some(48.0));
    assert_eq!(loaded.layout.window_y, Some(32.0));
    assert_eq!(loaded.diff.diff_style, PersistedDiffStyle::Unified);
    assert!(loaded.diff.diff_compact);
    assert!(loaded.diff.diff_ignore_ws);
    assert!(loaded.diff.conflict_show_base_changes);
}

#[test]
fn test_conflict_solver_cold_start_and_file_selection_hydrates_and_resets_on_repo_switch() {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).expect("create repo dir");
    let mut engine = cg_git::GitEngine::new();
    engine.run_git(&repo, &["init", "-b", "main"]).expect("init");
    engine.run_git(&repo, &["config", "user.name", "Test"]).expect("name");
    engine
        .run_git(&repo, &["config", "user.email", "test@example.com"])
        .expect("email");

    std::fs::write(repo.join("clean.txt"), "clean\n").expect("clean");
    std::fs::write(repo.join("conflict.txt"), "base\n").expect("base");
    engine.run_git(&repo, &["add", "."]).expect("add");
    engine
        .commit(&repo, "base commit", false, false, false)
        .expect("base commit");

    engine
        .run_git(&repo, &["checkout", "-b", "incoming"])
        .expect("branch incoming");
    std::fs::write(repo.join("conflict.txt"), "incoming line\n").expect("incoming");
    engine.run_git(&repo, &["add", "conflict.txt"]).expect("add");
    engine
        .commit(&repo, "incoming change", false, false, false)
        .expect("incoming commit");

    engine.run_git(&repo, &["checkout", "main"]).expect("checkout main");
    std::fs::write(repo.join("conflict.txt"), "ours line\n").expect("ours");
    engine.run_git(&repo, &["add", "conflict.txt"]).expect("add ours");
    engine
        .commit(&repo, "ours change", false, false, false)
        .expect("ours commit");
    std::fs::write(repo.join("clean.txt"), "clean modified\n").expect("modify clean");

    let merge_res = engine.run_git(&repo, &["merge", "incoming"]);
    assert!(merge_res.is_err(), "merge should produce conflict");

    let cfg = WorkspaceConfig {
        active_perspective: WindowPerspective::ConflictSolver,
        active_repo_path: Some(repo.clone()),
        repositories: vec![cg_core::RepositoryEntry {
            name: "repo".to_string(),
            path: repo.clone(),
            group: None,
            favorite: false,
        }],
        ..WorkspaceConfig::default()
    };
    let mut app = CleverGitApp::new_for_test(cfg);
    app.config_saver = crate::worker::ConfigSaveManager::new_for_test(
        dir.path().join("cfg.json"),
        std::time::Duration::from_millis(400),
    );
    let ctx = egui::Context::default();
    app.request_refresh_repository(&ctx);

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while app.conflict.conflict_doc.file_path != "conflict.txt" {
        app.poll_background_tasks(&ctx);
        assert!(std::time::Instant::now() < deadline, "conflict doc never loaded");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(app.conflict.conflict_doc.total_conflicts(), 1);

    app.request_select_working_tree_file(&ctx, "clean.txt", false);
    let deadline2 = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while app.conflict.conflict_doc.file_path != "clean.txt" {
        app.poll_background_tasks(&ctx);
        assert!(std::time::Instant::now() < deadline2, "clean.txt never loaded");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    app.switch_active_repo(&ctx, dir.path().join("nonexistent-b"));
    assert!(app.conflict.conflict_doc.file_path.is_empty());
    assert!(app.conflict.conflict_doc.segments.is_empty());
}

#[test]
fn test_apply_viewport_geometry_preserves_windowed_bounds_when_maximized() {
    let cfg = WorkspaceConfig {
        layout: WorkspaceLayoutConfig {
            window_width: 1280.0,
            window_height: 800.0,
            window_x: Some(40.0),
            window_y: Some(25.0),
            window_maximized: false,
            ..WorkspaceLayoutConfig::default()
        },
        ..WorkspaceConfig::default()
    };
    let mut app = CleverGitApp::new_for_test(cfg);
    let ctx = egui::Context::default();

    app.apply_viewport_geometry(&ctx, Some((1920.0, 1080.0)), Some((0.0, 0.0)), true);

    assert!(app.layout_state.window_maximized);
    assert!(app.config_saver.is_dirty());
    assert_eq!(app.layout_state.window_width, 1280.0);
    assert_eq!(app.layout_state.window_height, 800.0);
    assert_eq!(app.layout_state.window_x, Some(40.0));
    assert_eq!(app.layout_state.window_y, Some(25.0));
}

#[test]
fn test_deepgit_investigate_origin_chain_stays_within_1024x640_bounds() {
    let cfg = WorkspaceConfig {
        active_perspective: WindowPerspective::DeepGit,
        language: cg_core::LanguagePreference::English,
        ..WorkspaceConfig::default()
    };
    let mut app = CleverGitApp::new_for_test(cfg);
    app.selection.deepgit_investigate_mode = true;
    app.selection.deepgit_file_path = "src/main.rs".to_string();
    app.selection.blame_entries = vec![cg_diff::BlameLineEntry {
        lineno: 1,
        commit_oid: "9f2f93d0123456789abcdef0123456789abcdef0".to_string(),
        short_oid: "9f2f93d".to_string(),
        author: "Elena Rostova".to_string(),
        timestamp: 1_700_000_000,
        summary: "chore: initial project scaffolding".to_string(),
        orig_path: "src/main.rs".to_string(),
        code: "pub fn main() {}".to_string(),
        recency_heat: 0.9,
    }];
    app.selection.origin_steps = vec![cg_diff::DeepGitOriginStep {
        commit_oid: "9f2f93d0123456789abcdef0123456789abcdef0".to_string(),
        short_oid: "9f2f93d".to_string(),
        author: "Elena Rostova".to_string(),
        date_relative: "2 minutes ago".to_string(),
        subject: "chore: initial project scaffolding with a longer commit title to verify wrapping".to_string(),
        file_path: "src/main.rs".to_string(),
        match_kind: cg_diff::DeepGitMatchKind::Creation,
        confidence: cg_diff::DeepGitConfidence::High,
        diff_excerpt: "+ pub fn very_long_signature_that_must_scroll_inside_card(alpha: &str, beta: usize) -> Result<(), String> { Ok(()) }".to_string(),
    }];
    app.caches.bump_deepgit();

    let ctx = egui::Context::default();
    let mut shapes = Vec::new();
    for _ in 0..2 {
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1024.0, 640.0),
                )),
                ..Default::default()
            },
            |c| app.render_obsidian_frame(c),
        );
        shapes = output.shapes;
    }

    let rects = collect_egui_text_rects(&shapes);
    let block_rect = rects
        .iter()
        .find(|(t, _, _)| t == "Block Creation")
        .expect("Block Creation label missing")
        .1;
    let open_rect = rects
        .iter()
        .find(|(t, _, _)| t == "Open in Log")
        .expect("Open in Log button missing")
        .1;
    let explain_rect = rects
        .iter()
        .find(|(t, _, _)| t == "AI Explain")
        .expect("AI Explain button missing")
        .1;

    for (lbl, r, clip) in [
        ("Block Creation", block_rect, rects.iter().find(|(t, _, _)| t == "Block Creation").unwrap().2),
        ("Open in Log", open_rect, rects.iter().find(|(t, _, _)| t == "Open in Log").unwrap().2),
        ("AI Explain", explain_rect, rects.iter().find(|(t, _, _)| t == "AI Explain").unwrap().2),
    ] {
        assert!(r.left() >= 0.0 && r.right() <= 1024.0, "{lbl} outside X: {r:?}");
        assert!(r.top() >= 0.0 && r.bottom() <= 640.0, "{lbl} outside Y: {r:?}");
        assert!(
            r.right() <= clip.right() + 1.5 && r.bottom() <= clip.bottom() + 1.5,
            "{lbl} clipped by {clip:?}: {r:?}"
        );
    }
    assert!(
        open_rect.top() > block_rect.bottom(),
        "card buttons should stack below header: open={open_rect:?}, block={block_rect:?}"
    );
}

#[test]
fn test_hosting_pr_sticky_footer_and_header_unclipped_at_1024x640() {
    let cfg = WorkspaceConfig {
        active_perspective: WindowPerspective::Hosting,
        language: cg_core::LanguagePreference::English,
        ..WorkspaceConfig::default()
    };
    let mut app = CleverGitApp::new_for_test(cfg);
    app.snapshot.remotes = vec![cg_git::RemoteInfo {
        name: "origin".to_string(),
        fetch_url: "https://github.com/very-long-organization-name/extremely-long-repository-slug-name.git".to_string(),
        push_url: String::new(),
    }];
    app.hosting_ui.pull_requests = vec![cg_providers::PullRequestItem {
        number: 101,
        title: "feat: live hosting hub".to_string(),
        author: "alice".to_string(),
        source_branch: "feature/live-hub".to_string(),
        target_branch: "main".to_string(),
        state: cg_providers::PullRequestState::Open,
        ci_status: cg_providers::CiCheckStatus::Success,
        updated_at: "just now".to_string(),
        description: "Test PR body".to_string(),
        comments: Vec::new(),
    }];
    app.hosting_ui.selected_pr_number = Some(101);
    app.hosting_ui.pr_details_loaded_for = Some(101);

    let ctx = egui::Context::default();
    let mut shapes = Vec::new();
    for _ in 0..2 {
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1024.0, 640.0),
                )),
                ..Default::default()
            },
            |c| app.render_obsidian_frame(c),
        );
        shapes = output.shapes;
    }

    let rects = collect_egui_text_rects(&shapes);
    for needle in [
        "Checkout Branch Locally",
        "Request Changes",
        "Approve",
        "Squash & Merge",
    ] {
        let (_, r, clip) = rects
            .iter()
            .find(|(t, _, _)| t == needle)
            .unwrap_or_else(|| panic!("footer button '{needle}' missing"));
        assert!(
            r.top() >= clip.top() - 1.5 && r.bottom() <= clip.bottom() + 1.5,
            "footer '{needle}' clipped vertically: r={r:?}, clip={clip:?}"
        );
        assert!(
            r.bottom() <= 616.0 && r.right() <= 1024.0,
            "footer '{needle}' overlaps status bar or edge: {r:?}"
        );
    }

    let slug_rect = rects
        .iter()
        .find(|(t, _, _)| t.starts_with("GitHub"))
        .expect("GitHub header slug missing")
        .1;
    for btn_label in ["Configure Hosting", "Sync Live", "New Pull Request"] {
        if let Some((_, btn_rect, _)) = rects.iter().find(|(t, _, _)| t.contains(btn_label)) {
            assert!(
                !slug_rect.intersects(*btn_rect),
                "slug {slug_rect:?} intersects {btn_label} {btn_rect:?}"
            );
        }
    }
}

#[test]
fn test_preferences_hosting_account_card_no_collision_at_720px() {
    let mut cfg = WorkspaceConfig {
        language: cg_core::LanguagePreference::English,
        ..WorkspaceConfig::default()
    };
    cfg.hosting_accounts.push(cg_core::HostingAccount {
        kind: cg_core::HostingProviderKind::GitLab,
        provider_name: "GitLab Self-Hosted".to_string(),
        host_url: "https://gitlab.internal.enterprise-company.example.com/platform".to_string(),
        username: "dev".to_string(),
        token: "secret".to_string(),
        verified: true,
        last_status: "OK".to_string(),
        use_for_git_https: true,
        ..Default::default()
    });
    let mut app = CleverGitApp::new_for_test(cfg);
    let ctx = egui::Context::default();
    let mut shapes = Vec::new();
    for _ in 0..2 {
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(720.0, 460.0),
                )),
                ..Default::default()
            },
            |c| {
                egui::SidePanel::left("prefs_left")
                    .exact_width(255.0)
                    .show(c, |_ui| {});
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(18, 14)))
                    .show(c, |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            app.render_pref_hosting_providers(ui, c);
                        });
                    });
            },
        );
        shapes = output.shapes;
    }

    let rects = collect_egui_text_rects(&shapes);
    assert!(rects.iter().any(|(t, _, _)| t == "GitLab Self-Hosted"));
    let (_, url_rect, _) = rects
        .iter()
        .find(|(t, _, _)| t.starts_with("https://gitlab."))
        .expect("truncated URL label missing");

    for btn in ["Verify API", "Edit / Token", "Remove"] {
        let (_, btn_rect, clip) = rects
            .iter()
            .find(|(t, _, _)| t == btn)
            .unwrap_or_else(|| panic!("account button '{btn}' missing"));
        assert!(
            !url_rect.intersects(*btn_rect),
            "URL {url_rect:?} collides with '{btn}' {btn_rect:?}"
        );
        assert!(
            btn_rect.right() <= clip.right() + 1.5 && btn_rect.right() <= 720.0,
            "button '{btn}' clipped at 720px: {btn_rect:?}, clip={clip:?}"
        );
    }
}

#[test]
fn test_welcome_screen_renders_cleanly_at_1024x640_across_all_languages() {
    for lang in [
        LanguagePreference::English,
        LanguagePreference::Italian,
        LanguagePreference::Spanish,
        LanguagePreference::French,
        LanguagePreference::German,
        LanguagePreference::Japanese,
    ] {
        let mut cfg = WorkspaceConfig {
            language: lang,
            ..WorkspaceConfig::default()
        };
        cfg.repositories.push(cg_core::RepositoryEntry {
            name: "demo-repo".to_string(),
            path: PathBuf::from("/tmp/demo-repo"),
            favorite: false,
            group: None,
        });
        let mut app = CleverGitApp::new_for_test(cfg);
        assert!(app.is_welcome_screen_active());
        let ctx = egui::Context::default();
        ctx.options_mut(|opt| opt.warn_on_id_clash = true);
        let mut last_shapes = Vec::new();
        for _ in 0..2 {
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
            last_shapes = out.shapes;
        }
        assert_no_text_rect_intersections(
            &last_shapes,
            egui::vec2(1024.0, 640.0),
            &[],
            &format!("welcome-{lang:?}"),
        );
    }
}

#[test]
fn test_ui_zoom_clamping_and_pref_tree_contains_tools_and_keybindings() {
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
    let ctx = egui::Context::default();
    app.set_ui_zoom(&ctx, 99.0);
    assert!((app.config.ui_zoom - cg_core::MAX_UI_ZOOM).abs() < 0.001);
    app.set_ui_zoom(&ctx, 0.1);
    assert!((app.config.ui_zoom - cg_core::MIN_UI_ZOOM).abs() < 0.001);
    app.set_ui_zoom(&ctx, f32::NAN);
    assert!((app.config.ui_zoom - cg_core::DEFAULT_UI_ZOOM).abs() < 0.001);

    let pages: Vec<crate::state::PreferencePage> = crate::state::PreferencePage::tree_hierarchy()
        .iter()
        .flat_map(|(_, ps)| ps.iter().copied())
        .collect();
    assert!(pages.contains(&crate::state::PreferencePage::ToolsAndIntegrations));
    assert!(pages.contains(&crate::state::PreferencePage::Keybindings));
}

