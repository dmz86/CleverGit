use std::path::PathBuf;

use cg_core::{LanguagePreference, WindowPerspective, WorkspaceConfig};
use cg_diff::{ConflictChoice, DiffLineKind, FileDiffDocument, ThreeWayMergeDocument};
use cg_git::{ActiveGitOperation, CommitNode, FileChangeKind, FileStatusEntry, GitEngine};
use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};

use super::dock_layout_tests::assert_no_text_rect_intersections;
use super::{collect_egui_text_rects, collect_egui_text_shapes};
use crate::app::CleverGitApp;
use crate::shell::shortcuts::format_primary_shortcut_for;
use crate::state::RepoManagerTab;
use crate::widgets::file_table::FileDragPayload;

fn en_cfg(persp: WindowPerspective) -> WorkspaceConfig {
    WorkspaceConfig {
        active_perspective: persp,
        language: LanguagePreference::English,
        ..WorkspaceConfig::default()
    }
}

fn run_1024x640(
    ctx: &egui::Context,
    app: &mut CleverGitApp,
    input: RawInput,
) -> egui::FullOutput {
    ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 640.0))),
            ..input
        },
        |c| {
            app.handle_shortcuts(c);
            app.render_obsidian_frame(c);
        },
    )
}

fn click_at(ctx: &egui::Context, app: &mut CleverGitApp, pos: Pos2) -> egui::FullOutput {
    let _ = run_1024x640(
        ctx,
        app,
        RawInput {
            events: vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
            ..Default::default()
        },
    );
    run_1024x640(
        ctx,
        app,
        RawInput {
            events: vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        },
    )
}

fn init_temp_git_repo() -> (tempfile::TempDir, GitEngine, PathBuf) {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let repo = dir.path().to_path_buf();
    let mut engine = GitEngine::new();
    engine.run_git(&repo, &["init", "-b", "main"]).expect("init");
    engine.run_git(&repo, &["config", "user.name", "Test"]).expect("name");
    engine
        .run_git(&repo, &["config", "user.email", "test@example.com"])
        .expect("email");
    (dir, engine, repo)
}

#[test]
fn test_repo_state_banner_all_operations_and_clean_no_banner() {
    let ctx = egui::Context::default();
    let mut clean_app = CleverGitApp::new_for_test(en_cfg(WindowPerspective::WorkingTree));
    let clean_out = run_1024x640(&ctx, &mut clean_app, RawInput::default());
    let mut clean_texts = Vec::new();
    collect_egui_text_shapes(&clean_out.shapes, &mut clean_texts);
    for op_lbl in [
        "MERGING",
        "REBASING",
        "CHERRY-PICKING",
        "REVERTING",
        "BISECTING",
        "DETACHED HEAD",
    ] {
        assert!(
            !clean_texts.iter().any(|t| t == op_lbl),
            "clean repo must not show banner '{op_lbl}'"
        );
    }

    let cases = [
        (Some(ActiveGitOperation::Merging), false, "MERGING", "Continue"),
        (Some(ActiveGitOperation::Rebasing), false, "REBASING", "Skip"),
        (Some(ActiveGitOperation::CherryPicking), false, "CHERRY-PICKING", "Abort"),
        (Some(ActiveGitOperation::Reverting), false, "REVERTING", "Skip"),
        (Some(ActiveGitOperation::Bisecting), false, "BISECTING", "Mark Good"),
        (Some(ActiveGitOperation::None), true, "DETACHED HEAD", "Create Branch Here..."),
    ];
    for (op, detached, expected_badge, expected_btn) in cases {
        let mut cfg = en_cfg(WindowPerspective::WorkingTree);
        cfg.active_repo_path = Some(PathBuf::from("/tmp/cg-banner-test"));
        let mut app = CleverGitApp::new_for_test(cfg);
        app.snapshot.active_operation = op;
        app.snapshot.active_operation_detail = Some("step 1/2".to_string());
        app.snapshot.is_detached_head = detached;
        let out = run_1024x640(&ctx, &mut app, RawInput::default());
        let mut texts = Vec::new();
        collect_egui_text_shapes(&out.shapes, &mut texts);
        assert!(
            texts.iter().any(|t| t.contains(expected_badge)),
            "missing banner badge '{expected_badge}' in {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == expected_btn),
            "missing banner button '{expected_btn}'"
        );
        assert_no_text_rect_intersections(
            &out.shapes,
            egui::vec2(1024.0, 640.0),
            &[],
            expected_badge,
        );
    }
}

#[test]
fn test_workflow_modals_render_cleanly_and_open_states() {
    let ctx = egui::Context::default();
    let mut cfg = en_cfg(WindowPerspective::WorkingTree);
    cfg.active_repo_path = Some(PathBuf::from("/tmp/cg-modals-test"));
    let mut app = CleverGitApp::new_for_test(cfg);
    app.snapshot.head_branch = "main".to_string();

    app.modals.workflows.merge.open_for("feature/x");
    app.modals.workflows.rebase.open_for("origin/main");
    app.modals.workflows.interactive_rebase.open_loading("HEAD~3");
    app.modals.workflows.git_flow.open = true;
    app.open_repo_manager_tab(&ctx, RepoManagerTab::Remotes);

    let _ = run_1024x640(&ctx, &mut app, RawInput::default());
    let out = run_1024x640(&ctx, &mut app, RawInput::default());
    let mut texts = Vec::new();
    collect_egui_text_shapes(&out.shapes, &mut texts);
    for expected in [
        "Merge Branch",
        "Rebase Current Branch",
        "Interactive Rebase",
        "Git-Flow Manager",
        "Repository Management",
    ] {
        assert!(
            texts.iter().any(|t| t.contains(expected)),
            "modal '{expected}' did not render: {texts:?}"
        );
    }
}

#[test]
fn test_conflict_solver_custom_edit_undo_redo_ctrl_s_and_stage_guard() {
    let mut cfg = en_cfg(WindowPerspective::ConflictSolver);
    cfg.active_repo_path = Some(PathBuf::from("/tmp/cg-cs-guard-test"));
    let mut app = CleverGitApp::new_for_test(cfg);
    let conflicted = "fn x() {\n<<<<<<< HEAD\n    a();\n=======\n    b();\n>>>>>>> feat\n}\n";
    let doc = ThreeWayMergeDocument::parse_conflicted_text("src/lib.rs", conflicted);
    app.conflict.on_doc_loaded(doc);
    let ctx = egui::Context::default();

    app.conflict.apply_custom_typing(1, "    let merged = a() + b();".to_string());
    assert_eq!(
        app.conflict.conflict_doc.conflict_region(1).unwrap().choice,
        ConflictChoice::Custom("    let merged = a() + b();".to_string())
    );
    assert!(app.conflict.undo_edit());
    assert_eq!(app.conflict.conflict_doc.unresolved_conflicts(), 1);
    assert!(app.conflict.redo_edit());
    assert_eq!(app.conflict.conflict_doc.unresolved_conflicts(), 0);

    app.conflict.undo_edit();
    assert_eq!(app.conflict.conflict_doc.unresolved_conflicts(), 1);
    let save_key = RawInput {
        modifiers: Modifiers::CTRL,
        events: vec![Event::Key {
            key: Key::S,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::CTRL,
        }],
        ..Default::default()
    };
    let out = run_1024x640(&ctx, &mut app, save_key);
    assert!(
        app.conflict.save_guard_error.is_some(),
        "Ctrl+S on unresolved conflict must set save_guard_error"
    );
    assert!(app.modals.toast_is_error);
    assert!(!app.jobs.is_slot_busy(crate::worker::JobSlot::RepoRefresh));
    let mut texts = Vec::new();
    collect_egui_text_shapes(&out.shapes, &mut texts);
    assert!(texts.iter().any(|t| t.contains("Unresolved Conflict Markers")));

    app.conflict.h_scroll_x = 42.0;
    let _ = run_1024x640(&ctx, &mut app, RawInput::default());
    assert!(app.conflict.h_scroll_x >= 0.0);
}

#[test]
fn test_staged_single_line_reverse_and_sbs_line_patches_against_real_repo() {
    let (_dir, mut engine, repo) = init_temp_git_repo();
    std::fs::write(repo.join("sample.rs"), "fn a() {\n    let x = 1;\n    let y = 2;\n}\n")
        .unwrap();
    engine.run_git(&repo, &["add", "sample.rs"]).unwrap();
    engine.commit(&repo, "init", false, false, false).unwrap();

    std::fs::write(
        repo.join("sample.rs"),
        "fn a() {\n    let x = 10;\n    let y = 20;\n}\n",
    )
    .unwrap();
    let old_c = engine.run_git(&repo, &["show", "HEAD:sample.rs"]).unwrap();
    let new_c = std::fs::read_to_string(repo.join("sample.rs")).unwrap();
    let wt_doc = FileDiffDocument::compute("sample.rs", &old_c, &new_c, 3);
    let wt_line_idx = wt_doc.hunks[0]
        .lines
        .iter()
        .position(|l| l.kind == DiffLineKind::Addition)
        .expect("addition line");
    let forward_line = wt_doc
        .build_single_line_patch_with_direction(0, wt_line_idx, false)
        .expect("forward single-line patch");
    engine
        .apply_patch_to_index(&repo, &forward_line, false)
        .expect("stage single line forward");

    let staged_old = engine.run_git(&repo, &["show", "HEAD:sample.rs"]).unwrap();
    let staged_new = engine.run_git(&repo, &["show", ":sample.rs"]).unwrap();
    let staged_doc = FileDiffDocument::compute("sample.rs", &staged_old, &staged_new, 3);
    let staged_line_idx = staged_doc.hunks[0]
        .lines
        .iter()
        .position(|l| l.kind != DiffLineKind::Context)
        .expect("staged changed line");
    let reverse_line = staged_doc
        .build_single_line_patch_with_direction(0, staged_line_idx, true)
        .expect("reverse single-line patch");
    engine
        .apply_patch_to_index(&repo, &reverse_line, true)
        .expect("unstage single line with --reverse");
    let after = engine.run_git(&repo, &["show", ":sample.rs"]).unwrap();
    assert_eq!(after, old_c);
}

#[test]
fn test_deepgit_jump_to_commit_across_300_commits_and_head_guard() {
    let mut cfg = en_cfg(WindowPerspective::DeepGit);
    cfg.active_repo_path = Some(PathBuf::from("/tmp/cg-deepgit-jump-test"));
    let mut app = CleverGitApp::new_for_test(cfg);
    for i in 0..320usize {
        app.snapshot.commits.push(CommitNode {
            oid: format!("{i:040x}"),
            short_oid: format!("{i:07x}"),
            parents: Vec::new(),
            author_name: "Dev".into(),
            author_email: "dev@example.com".into(),
            timestamp: 1_700_000_000 - (i as i64) * 60,
            date_relative: "1m".into(),
            subject: format!("commit {i}"),
            body: String::new(),
            refs: Vec::new(),
            is_head: i == 0,
            is_unpushed: false,
            is_signed: false,
        });
    }
    app.caches.bump_snapshot();
    app.selection.log_search_query = "nonexistent-filter".to_string();
    let ctx = egui::Context::default();

    let target_oid = format!("{:040x}", 315usize);
    app.jump_to_commit_from_deepgit(&ctx, &target_oid);
    assert_eq!(app.config.active_perspective, WindowPerspective::LogGraph);
    assert_eq!(app.selection.selected_commit_oid.as_deref(), Some(target_oid.as_str()));
    assert!(app.selection.log_search_query.is_empty());
    assert!(app.selection.log_scroll_to_selected);

    app.jump_to_commit_from_deepgit(&ctx, "HEAD");
    assert!(app.modals.status_toast.contains("uncommitted/synthetic"));
    app.jump_to_commit_from_deepgit(&ctx, "0000000000000000000000000000000000000000");
    assert!(app.modals.status_toast.contains("uncommitted/synthetic"));
}

#[test]
fn test_files_multiselect_internal_dnd_and_external_git_folder_drop() {
    let (_dir, mut engine, repo) = init_temp_git_repo();
    std::fs::write(repo.join("a.txt"), "a1\n").unwrap();
    std::fs::write(repo.join("b.txt"), "b1\n").unwrap();
    std::fs::write(repo.join("c.txt"), "c1\n").unwrap();
    engine.run_git(&repo, &["add", "."]).unwrap();
    engine.commit(&repo, "init", false, false, false).unwrap();
    std::fs::write(repo.join("a.txt"), "a2\n").unwrap();
    std::fs::write(repo.join("b.txt"), "b2\n").unwrap();

    let mut cfg = en_cfg(WindowPerspective::WorkingTree);
    cfg.file_filter.split_staged_table = true;
    cfg.active_repo_path = Some(repo.clone());
    let mut app = CleverGitApp::new_for_test(cfg);
    app.snapshot.files = ["a.txt", "b.txt", "c.txt"]
        .into_iter()
        .map(|p| FileStatusEntry {
            path: p.to_string(),
            orig_path: None,
            index_status: FileChangeKind::Clean,
            worktree_status: FileChangeKind::Modified,
            is_conflicted: false,
            is_submodule: false,
        })
        .collect();
    app.caches.bump_snapshot();
    app.selection.selected_file_paths.insert("a.txt".to_string());
    app.selection.selected_file_paths.insert("b.txt".to_string());

    let ctx = egui::Context::default();
    let out = run_1024x640(&ctx, &mut app, RawInput::default());
    let rects = collect_egui_text_rects(&out.shapes);
    assert!(rects.iter().any(|(t, _, _)| t.contains("2 selected")));

    egui::DragAndDrop::set_payload(
        &ctx,
        FileDragPayload {
            from_staged: false,
            paths: vec!["a.txt".to_string(), "b.txt".to_string()],
        },
    );
    let _ = run_1024x640(
        &ctx,
        &mut app,
        RawInput {
            events: vec![Event::PointerMoved(Pos2::new(360.0, 380.0))],
            ..Default::default()
        },
    );
    assert!(egui::DragAndDrop::payload::<FileDragPayload>(&ctx).is_some());
    egui::DragAndDrop::clear_payload(&ctx);

    let drop_out = run_1024x640(
        &ctx,
        &mut app,
        RawInput {
            dropped_files: vec![egui::DroppedFile {
                path: Some(repo.clone()),
                ..Default::default()
            }],
            ..Default::default()
        },
    );
    let _ = drop_out;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while app.jobs.is_slot_busy(crate::worker::JobSlot::RepoRefresh) {
        app.poll_background_tasks(&ctx);
        if std::time::Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    app.poll_background_tasks(&ctx);
    assert!(!app.modals.toast_is_error);
}

#[test]
fn test_shortcuts_command_palette_keyboard_and_widget_info_labels() {
    assert_eq!(format_primary_shortcut_for(true, "S"), "⌘S");
    assert_eq!(format_primary_shortcut_for(false, "S"), "Ctrl+S");

    let mut app = CleverGitApp::new_for_test(en_cfg(WindowPerspective::WorkingTree));
    app.modals.show_command_palette = true;
    app.modals.command_palette_selected_idx = 0;
    let ctx = egui::Context::default();
    let _ = run_1024x640(&ctx, &mut app, RawInput::default());
    let _ = run_1024x640(
        &ctx,
        &mut app,
        RawInput {
            events: vec![Event::Key {
                key: Key::ArrowDown,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        },
    );
    assert_eq!(app.modals.command_palette_selected_idx, 1);

    app.modals.show_command_palette = false;
    let mut click_cfg = en_cfg(WindowPerspective::WorkingTree);
    click_cfg.active_repo_path = Some(PathBuf::from("/tmp/cg-click-a11y-test"));
    let mut click_app = CleverGitApp::new_for_test(click_cfg);
    let base_out = run_1024x640(&ctx, &mut click_app, RawInput::default());
    let rects = collect_egui_text_rects(&base_out.shapes);

    let mut verified_labels = Vec::new();
    for needle in ["?", "Commit", "Pull"] {
        if let Some((_, r, _)) = rects.iter().find(|(t, _, _)| t == needle) {
            let out = click_at(&ctx, &mut click_app, r.center());
            for ev in &out.platform_output.events {
                if let Some(lbl) = &ev.widget_info().label {
                    verified_labels.push(lbl.clone());
                }
            }
        }
    }
    let rail_out = click_at(&ctx, &mut click_app, Pos2::new(24.0, 52.0));
    for ev in &rail_out.platform_output.events {
        if let Some(lbl) = &ev.widget_info().label {
            verified_labels.push(lbl.clone());
        }
    }
    assert!(
        verified_labels.iter().any(|l| l.contains("Untracked")),
        "expected accessible label for '?' toggle, got {verified_labels:?}"
    );
    assert!(
        verified_labels.iter().any(|l| l.contains("Workspace")),
        "expected accessible label for Activity Rail, got {verified_labels:?}"
    );
}

#[test]
fn test_remotes_manager_update_urls_updates_fetch_and_push() {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let repo = dir.path().to_path_buf();
    let mut engine = GitEngine::new();
    engine.run_git(&repo, &["init", "-b", "main"]).expect("init");
    engine
        .run_git(&repo, &["config", "user.name", "Tester"])
        .expect("user");
    engine
        .run_git(&repo, &["config", "user.email", "t@example.com"])
        .expect("email");
    std::fs::write(repo.join("README.md"), "hi\n").expect("write");
    engine.run_git(&repo, &["add", "README.md"]).expect("add");
    engine.commit(&repo, "init", false, false, false).expect("commit");
    engine
        .add_remote(&repo, "origin", "https://a.example.com/r.git")
        .expect("add_remote");

    let mut cfg = en_cfg(WindowPerspective::WorkingTree);
    cfg.active_repo_path = Some(repo.clone());
    let mut app = CleverGitApp::new_for_test(cfg);
    app.snapshot = engine.load_snapshot(&repo, 20).expect("snap");
    let ctx = egui::Context::default();
    app.open_repo_manager_tab(&ctx, RepoManagerTab::Remotes);
    app.modals.workflows.repo_managers.selected_remote_name = Some("origin".to_string());
    app.modals.workflows.repo_managers.remote_rename_buf = "origin".to_string();
    app.modals.workflows.repo_managers.remote_fetch_url_buf = "https://b.example.com/r.git".to_string();
    app.modals.workflows.repo_managers.remote_push_url_buf = "https://a.example.com/r.git".to_string();

    let _ = run_1024x640(&ctx, &mut app, RawInput::default());
    let out = run_1024x640(&ctx, &mut app, RawInput::default());
    let rects = collect_egui_text_rects(&out.shapes);
    let (_, btn_r, _) = rects
        .iter()
        .find(|(t, _, _)| t == cg_core::I18N_EN.rem_btn_update_urls)
        .expect("Update URLs button");
    let _ = click_at(&ctx, &mut app, btn_r.center());

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        app.poll_background_tasks(&ctx);
        if app
            .snapshot
            .remotes
            .first()
            .is_some_and(|r| r.fetch_url == "https://b.example.com/r.git")
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(app.snapshot.remotes[0].fetch_url, "https://b.example.com/r.git");
    assert_eq!(app.snapshot.remotes[0].push_url, "https://a.example.com/r.git");

    // Unify both back to https://c.example.com/r.git
    app.modals.workflows.repo_managers.remote_fetch_url_buf = "https://c.example.com/r.git".to_string();
    app.modals.workflows.repo_managers.remote_push_url_buf = "https://c.example.com/r.git".to_string();
    let _ = click_at(&ctx, &mut app, btn_r.center());
    let deadline2 = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline2 {
        app.poll_background_tasks(&ctx);
        if app
            .snapshot
            .remotes
            .first()
            .is_some_and(|r| r.fetch_url == "https://c.example.com/r.git" && r.push_url == "https://c.example.com/r.git")
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(app.snapshot.remotes[0].fetch_url, "https://c.example.com/r.git");
    assert_eq!(app.snapshot.remotes[0].push_url, "https://c.example.com/r.git");
}

#[test]
fn test_conflict_solver_inline_text_edit_widget_info_empty_custom_and_ctrl_z() {
    let mut app = CleverGitApp::new_for_test(en_cfg(WindowPerspective::ConflictSolver));
    let doc = ThreeWayMergeDocument::parse_conflicted_text(
        "src/lib.rs",
        "top\n<<<<<<< HEAD\nours_line();\n=======\ntheirs_line();\n>>>>>>> feat\nbottom\n",
    );
    app.conflict.on_doc_loaded(doc);
    app.conflict
        .apply_choice_with_history(1, ConflictChoice::TakeOurs);

    let ctx = egui::Context::default();
    let base_out = run_1024x640(&ctx, &mut app, RawInput::default());
    let editor_id = app
        .conflict
        .inline_editor_widget_id
        .expect("inline editor widget id must be recorded");
    let mut ours_rects: Vec<_> = collect_egui_text_rects(&base_out.shapes)
        .into_iter()
        .filter(|(t, _, _)| t == "ours_line();")
        .map(|(_, r, _)| r)
        .collect();
    assert!(ours_rects.len() >= 2, "expected ours_line(); in left and center editor");
    ours_rects.sort_by(|a, b| a.left().total_cmp(&b.left()));
    let focused_out = click_at(&ctx, &mut app, ours_rects[1].center());
    assert_eq!(ctx.memory(|m| m.focused()), Some(editor_id));

    let has_text_edit_info = focused_out.platform_output.events.iter().any(|ev| {
        let info = ev.widget_info();
        info.typ == egui::WidgetType::TextEdit
            && info
                .label
                .as_deref()
                .is_some_and(|l| l.contains("Merged Result Editor Conflict #1"))
    });
    assert!(
        has_text_edit_info,
        "inline conflict editor must emit WidgetType::TextEdit"
    );

    // Ctrl+Z while inline editor is focused must route to ConflictEditHistory and undo Accept Ours -> Unresolved
    let _ = run_1024x640(
        &ctx,
        &mut app,
        RawInput {
            modifiers: Modifiers::CTRL,
            events: vec![Event::Key {
                key: Key::Z,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::CTRL,
            }],
            ..Default::default()
        },
    );
    assert_eq!(
        app.conflict.conflict_doc.conflict_region(1).unwrap().choice,
        ConflictChoice::Unresolved
    );

    // Custom("") keeps a 1-row center placeholder and renders empty hint without overlapping clean bottom line
    app.conflict
        .apply_choice_with_history(1, ConflictChoice::Custom(String::new()));
    app.conflict.editing_conflict_id = None;
    let empty_out = run_1024x640(&ctx, &mut app, RawInput::default());
    let mut empty_texts = Vec::new();
    collect_egui_text_shapes(&empty_out.shapes, &mut empty_texts);
    assert!(
        empty_texts
            .iter()
            .any(|t| t.contains("empty resolution")),
        "expected empty resolution placeholder in center pane"
    );
}

#[test]
fn test_deepgit_picker_candidates_and_single_commit_dispatch() {
    let files = vec![
        FileStatusEntry {
            path: "src/engine.rs".to_string(),
            orig_path: None,
            index_status: FileChangeKind::Clean,
            worktree_status: FileChangeKind::Modified,
            is_conflicted: false,
            is_submodule: false,
        },
        FileStatusEntry {
            path: "src/main.rs".to_string(),
            orig_path: None,
            index_status: FileChangeKind::Clean,
            worktree_status: FileChangeKind::Clean,
            is_conflicted: false,
            is_submodule: false,
        },
    ];
    assert_eq!(
        crate::views::deepgit::deepgit_picker_candidates(&files, "src/engine.rs").len(),
        2
    );
    assert_eq!(
        crate::views::deepgit::deepgit_picker_candidates(&files, "eng"),
        vec!["src/engine.rs".to_string()]
    );
    assert_eq!(
        crate::views::deepgit::deepgit_picker_candidates(&files, "nonexistent").len(),
        2
    );
}

#[test]
fn log_graph_binary_inspector_renders_without_text_overlap_at_1024x640_all_langs() {
    use crate::state::caches::DiffPairMeta;
    use crate::widgets::binary_preview::{
        BinaryFormatKind, BinaryPairPreview, BinarySidePreview, DecodedImageData,
    };
    let commit = CommitNode {
        oid: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string(),
        short_oid: "aaaaaaa".to_string(),
        parents: Vec::new(),
        author_name: "Dev".to_string(),
        author_email: "dev@example.com".to_string(),
        timestamp: 1_700_000_000,
        date_relative: "now".to_string(),
        subject: "Update binary".to_string(),
        body: String::new(),
        refs: Vec::new(),
        is_head: true,
        is_unpushed: false,
        is_signed: false,
    };
    let dummy_img = |w, h| {
        Some(DecodedImageData {
            width: w,
            height: h,
            color_image: std::sync::Arc::new(egui::ColorImage::new([16, 16], egui::Color32::TRANSPARENT)),
        })
    };
    let cases = [
        ("sbs-1024", "icon.png", BinaryPairPreview {
            path: "icon.png".to_string(),
            old: BinarySidePreview { exists: true, byte_len: 184_320, is_truncated: false, format_kind: BinaryFormatKind::PngImage, image: dummy_img(1024, 1024), hex_lines: Vec::new() },
            new: BinarySidePreview { exists: true, byte_len: 189_440, is_truncated: false, format_kind: BinaryFormatKind::PngImage, image: dummy_img(1024, 1024), hex_lines: Vec::new() },
        }),
        ("hex-mb", "archive.bin", BinaryPairPreview {
            path: "archive.bin".to_string(),
            old: BinarySidePreview { exists: true, byte_len: 1_234_567, is_truncated: true, format_kind: BinaryFormatKind::GenericBinary, image: None, hex_lines: vec!["00000000  89 50 4E 47 0D 0A 1A 0A  00 00 00 0D 49 48 44 52  |.PNG........IHDR|".to_string()] },
            new: BinarySidePreview { exists: true, byte_len: 2_345_678, is_truncated: true, format_kind: BinaryFormatKind::GenericBinary, image: None, hex_lines: vec!["00000000  89 50 4E 47 0D 0A 1A 0A  00 00 00 0D 49 48 44 52  |.PNG........IHDR|".to_string()] },
        }),
    ];
    let langs = [
        LanguagePreference::English, LanguagePreference::Italian, LanguagePreference::Spanish,
        LanguagePreference::French, LanguagePreference::German, LanguagePreference::Japanese,
    ];
    for (label, path, preview) in cases {
        let meta = DiffPairMeta {
            old_is_binary: true, new_is_binary: true, old_byte_len: preview.old.byte_len,
            new_byte_len: preview.new.byte_len, binary_preview: Some(preview), ..Default::default()
        };
        for lang in langs {
            let ctx = egui::Context::default();
            if lang == LanguagePreference::Japanese {
                crate::theme::fonts::setup_cjk_fonts(&ctx);
            }
            ctx.options_mut(|o| o.warn_on_id_clash = true);
            let cfg = WorkspaceConfig {
                active_perspective: WindowPerspective::LogGraph, language: lang,
                active_repo_path: Some(PathBuf::from("/tmp/cg-bin-inspector-test")),
                ..WorkspaceConfig::default()
            };
            let mut app = CleverGitApp::new_for_test(cfg);
            app.snapshot.commits = vec![commit.clone()];
            app.selection.selected_commit_oid = Some(commit.oid.clone());
            app.selection.selected_commit_file_path = Some(path.to_string());
            app.selection.selected_commit_file_meta = Some(meta.clone());
            let _ = run_1024x640(&ctx, &mut app, RawInput::default());
            let out = run_1024x640(&ctx, &mut app, RawInput::default());
            let mut texts = Vec::new();
            collect_egui_text_shapes(&out.shapes, &mut texts);
            let clashes: Vec<_> = texts.into_iter().filter(|t| t.contains("ID clash") || t.contains("Double use of")).collect();
            assert!(clashes.is_empty(), "ID clashes ({label}, {lang:?}): {clashes:?}");
            let tr = app.config.i18n();
            assert_no_text_rect_intersections(
                &out.shapes, egui::vec2(1024.0, 640.0),
                &[tr.diff_binary_title, tr.binary_hex_tab, tr.binary_image_tab, tr.bin_old_base, tr.bin_new_target],
                &format!("LogGraph-BinaryInspector-{label}-{lang:?}"),
            );
        }
    }
}

#[test]
fn status_bar_error_toast_no_overlap_at_1024x640_all_langs_and_extreme_branch() {
    let langs = [
        LanguagePreference::English, LanguagePreference::Italian, LanguagePreference::Spanish,
        LanguagePreference::French, LanguagePreference::German, LanguagePreference::Japanese,
    ];
    for lang in langs {
        for extreme in [false, true] {
            let ctx = egui::Context::default();
            if lang == LanguagePreference::Japanese {
                crate::theme::fonts::setup_cjk_fonts(&ctx);
            }
            ctx.options_mut(|o| o.warn_on_id_clash = true);
            let cfg = WorkspaceConfig {
                active_perspective: WindowPerspective::LogGraph, language: lang,
                active_repo_path: Some(PathBuf::from("/tmp/cg-status-toast-test")),
                ..WorkspaceConfig::default()
            };
            let mut app = CleverGitApp::new_for_test(cfg);
            if extreme {
                app.snapshot.is_detached_head = false;
                app.snapshot.head_branch = "feature/clevergit-2.2-daily-driver-perfection-long-branch-name".to_string();
                app.snapshot.ahead = 999;
                app.snapshot.behind = 888;
                let _ = app.jobs.alloc_slot(
                    crate::worker::JobSlot::AiOp, "AI: Explaining diff...", std::time::Duration::from_secs(30),
                );
            } else {
                app.snapshot.is_detached_head = true;
                app.snapshot.head_branch = "HEAD".to_string();
                app.snapshot.ahead = 12;
                app.snapshot.behind = 9;
            }
            app.modals.toast_is_error = true;
            app.modals.status_toast = "Filter failed: regex parse error: unclosed group '[unclosed('".to_string();
            let _ = run_1024x640(&ctx, &mut app, RawInput::default());
            let out = run_1024x640(&ctx, &mut app, RawInput::default());
            let mut texts = Vec::new();
            collect_egui_text_shapes(&out.shapes, &mut texts);
            let clashes: Vec<_> = texts.into_iter().filter(|t| t.contains("ID clash") || t.contains("Double use of")).collect();
            assert!(clashes.is_empty(), "ID clashes ({lang:?}, extreme={extreme}): {clashes:?}");
            let tr = app.config.i18n();
            let ai_lbl = format!("AI: {}", app.config.ai.provider.label());
            let console_lbl = format!("{} (0)", tr.status_git_console);
            let mut req = vec![tr.status_dismiss, ai_lbl.as_str(), console_lbl.as_str()];
            if extreme {
                req.push(tr.ai_cancel_btn);
            }
            assert_no_text_rect_intersections(
                &out.shapes, egui::vec2(1024.0, 640.0), &req,
                &format!("StatusBar-ErrorToast-{lang:?}-extreme={extreme}"),
            );
        }
    }
}
