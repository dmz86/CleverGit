pub(crate) mod dock_layout_tests;
mod m4_layout_regression_tests;
mod m4_workflows_tests;
mod m5_ssh_scale_tests;
mod m5_stacks_tests;
mod parity_tests;
mod remote_ops_tests;
mod shell_layout_tests;
mod tier5_tests;

use crate::app::CleverGitApp;
use crate::state::caches::DiffPairMeta;
use crate::state::{can_execute_commit, PendingConfirmAction};
use crate::theme::to_color32;
use crate::worker::JobOutput;
use crate::worker::MutationPostHint;
use cg_core::{ThemePalette, WorkspaceConfig};
use cg_git::FileChangeKind;
use egui::{FontFamily, FontId};
use std::path::PathBuf;

pub(crate) fn collect_egui_text_shapes(
    shapes: &[egui::epaint::ClippedShape],
    out: &mut Vec<String>,
) {
    fn walk(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
        match shape {
            egui::epaint::Shape::Text(text) => out.push(text.galley.text().to_string()),
            egui::epaint::Shape::Vec(children) => {
                for child in children {
                    walk(child, out);
                }
            }
            _ => {}
        }
    }
    for clipped in shapes {
        walk(&clipped.shape, out);
    }
}

pub(crate) fn collect_egui_text_rects(
    shapes: &[egui::epaint::ClippedShape],
) -> Vec<(String, egui::Rect, egui::Rect)> {
    fn walk(
        shape: &egui::epaint::Shape,
        clip: egui::Rect,
        out: &mut Vec<(String, egui::Rect, egui::Rect)>,
    ) {
        match shape {
            egui::epaint::Shape::Text(text) => {
                out.push((
                    text.galley.text().to_string(),
                    text.visual_bounding_rect(),
                    clip,
                ));
            }
            egui::epaint::Shape::Vec(children) => {
                for child in children {
                    walk(child, clip, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in shapes {
        walk(&clipped.shape, clipped.clip_rect, &mut out);
    }
    out
}

#[test]
fn test_syntax_highlight_spans_jetbrains_palette() {
    let dark_palette = ThemePalette::dark();
    let line = "def text_to_adf_content_inline(text: str) -> list:";
    let spans = crate::syntax::syntax_highlight_spans(line, &dark_palette);
    let kw_color = to_color32(dark_palette.syntax.keyword);
    let fn_color = to_color32(dark_palette.syntax.function);
    let builtin_color = to_color32(dark_palette.syntax.builtin);

    assert!(spans
        .iter()
        .any(|&(s, e, c)| &line[s..e] == "def" && c == kw_color));
    assert!(spans
        .iter()
        .any(|&(s, e, c)| &line[s..e] == "text_to_adf_content_inline" && c == fn_color));
    assert!(spans
        .iter()
        .any(|&(s, e, c)| &line[s..e] == "str" && c == builtin_color));
    assert!(spans
        .iter()
        .any(|&(s, e, c)| &line[s..e] == "list" && c == builtin_color));

    let raw_line = "    parts = re.split(r'(`[^`]+`|\\*\\*[^*]+\\*\\*)', text) # Inline comment";
    let raw_spans = crate::syntax::syntax_highlight_spans(raw_line, &dark_palette);
    let str_color = to_color32(dark_palette.syntax.string);
    let comment_color = to_color32(dark_palette.syntax.comment);

    assert!(raw_spans
        .iter()
        .any(|&(s, e, c)| raw_line[s..e].starts_with("r'(") && c == str_color));
    assert!(raw_spans
        .iter()
        .any(|&(s, e, c)| &raw_line[s..e] == "# Inline comment" && c == comment_color));

    let num_line = "        elif part.startswith('**') and len(part) > 4:";
    let num_spans = crate::syntax::syntax_highlight_spans(num_line, &dark_palette);
    let num_color = to_color32(dark_palette.syntax.number);
    assert!(num_spans
        .iter()
        .any(|&(s, e, c)| &num_line[s..e] == "elif" && c == kw_color));
    assert!(num_spans
        .iter()
        .any(|&(s, e, c)| &num_line[s..e] == "and" && c == kw_color));
    assert!(num_spans
        .iter()
        .any(|&(s, e, c)| &num_line[s..e] == "len" && c == builtin_color));
    assert!(num_spans
        .iter()
        .any(|&(s, e, c)| &num_line[s..e] == "4" && c == num_color));
}

#[test]
fn test_syntax_highlight_utf8_escapes_and_trailing_backslash_no_panic() {
    let cases = [
        "let s = \"\\a \\- \\u{65E5} \\u{1F980}\";",
        "let unclosed = \"abc\\",
        "let c = '\\a' + '\\-' + '\\u{65E5}';",
        "let trailing = 'abc\\",
        "doc = \"\"\"\\a \\- \\u{65E5}\"\"\" + '''\\u{65E5}\\'''",
        "unclosed = \"\"\"abc\\",
        "let backtick = `\\u{1F980}\\a`;",
    ];
    for palette in [ThemePalette::dark(), ThemePalette::light()] {
        for line in cases {
            let spans = crate::syntax::syntax_highlight_spans(line, &palette);
            for (s, e, _) in spans {
                assert!(
                    line.is_char_boundary(s),
                    "start {s} not char boundary in {line}"
                );
                assert!(line.is_char_boundary(e), "end {e} not char boundary in {line}");
                assert!(s <= e && e <= line.len());
            }
            let _job = crate::syntax::syntax_highlight_layout_job(
                line,
                FontId::new(12.0, FontFamily::Monospace),
                &palette,
            );
        }
    }
}

#[test]
fn test_can_execute_commit_guards() {
    assert!(!can_execute_commit(false, 1, false, false, "feat: x"));
    assert!(!can_execute_commit(true, 0, false, false, "feat: x"));
    assert!(!can_execute_commit(true, 1, false, false, ""));
    assert!(!can_execute_commit(true, 1, false, false, "   \n\t  "));
    assert!(can_execute_commit(true, 1, false, false, "feat: ok"));
    assert!(can_execute_commit(true, 0, true, false, "amend msg"));
    assert!(can_execute_commit(true, 0, false, true, "empty commit"));
}

#[test]
fn test_confirm_dialog_and_error_reporting_state() {
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig {
        language: cg_core::LanguagePreference::English,
        ..WorkspaceConfig::default()
    });
    let repo = PathBuf::from("/tmp/nonexistent-repo");

    app.report_engine_error("Delete branch", "branch not found");
    assert!(app.modals.toast_is_error);
    assert!(app.modals.status_toast.contains("Delete branch failed"));
    assert!(app.modals.status_toast.contains("branch not found"));

    app.report_engine_ok("Done");
    assert!(!app.modals.toast_is_error);
    assert_eq!(app.modals.status_toast, "Done");

    let actions = vec![
        PendingConfirmAction::DiscardFile {
            repo: repo.clone(),
            path: "a.txt".to_string(),
            untracked: false,
        },
        PendingConfirmAction::DiscardFile {
            repo: repo.clone(),
            path: "new.txt".to_string(),
            untracked: true,
        },
        PendingConfirmAction::DiscardPatch {
            repo: repo.clone(),
            path: "a.txt".to_string(),
            patch: "diff".to_string(),
        },
        PendingConfirmAction::ResetHard {
            repo: repo.clone(),
            oid: "1234567890".to_string(),
            short_oid: "1234567".to_string(),
        },
        PendingConfirmAction::DeleteBranch {
            repo: repo.clone(),
            branch_name: "feature/x".to_string(),
            force: false,
        },
        PendingConfirmAction::DeleteTag {
            repo: repo.clone(),
            tag_name: "v1.0".to_string(),
        },
        PendingConfirmAction::DropStash {
            repo: repo.clone(),
            selector: "stash@{0}".to_string(),
        },
        PendingConfirmAction::SquashCommits {
            repo: repo.clone(),
            count: 2,
            message: "squash".to_string(),
        },
        PendingConfirmAction::UndoLastCommit { repo: repo.clone() },
        PendingConfirmAction::ForcePushWithLease {
            repo,
            branch_name: "main".to_string(),
        },
    ];

    for act in actions {
        app.request_confirmation(act);
        let dlg = app
            .modals
            .confirm_dialog
            .take()
            .expect("confirm_dialog populated");
        assert!(!dlg.title.is_empty());
        assert!(!dlg.message.is_empty());
        assert!(!dlg.confirm_label.is_empty());
    }
}

fn run_confirmed_and_wait(
    app: &mut CleverGitApp,
    ctx: &egui::Context,
    action: PendingConfirmAction,
) {
    app.execute_confirmed_action(ctx, action);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while app.jobs.is_slot_busy(crate::worker::JobSlot::RepoRefresh) {
        app.poll_background_tasks(ctx);
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for local mutation job"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    app.poll_background_tasks(ctx);
}

fn setup_three_commit_test_repo() -> (tempfile::TempDir, CleverGitApp, String) {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let repo = dir.path().to_path_buf();
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());

    app.engine.run_git(&repo, &["init", "-b", "main"]).expect("init");
    app.engine.run_git(&repo, &["config", "user.name", "Test"]).expect("name");
    app.engine
        .run_git(&repo, &["config", "user.email", "test@example.com"])
        .expect("email");

    std::fs::write(repo.join("file.txt"), "v1\n").expect("write v1");
    app.engine.run_git(&repo, &["add", "file.txt"]).expect("add1");
    app.engine.commit(&repo, "c1", false, false, false).expect("c1");
    let c1_oid = app
        .engine
        .run_git(&repo, &["rev-parse", "HEAD"])
        .unwrap()
        .trim()
        .to_string();

    std::fs::write(repo.join("file.txt"), "v2\n").expect("write v2");
    app.engine.run_git(&repo, &["add", "file.txt"]).expect("add2");
    app.engine.commit(&repo, "c2", false, false, false).expect("c2");

    std::fs::write(repo.join("file.txt"), "v3\n").expect("write v3");
    app.engine.run_git(&repo, &["add", "file.txt"]).expect("add3");
    app.engine.commit(&repo, "c3", false, false, false).expect("c3");
    (dir, app, c1_oid)
}

#[test]
fn test_execute_confirmed_discard_branch_tag_and_stash() {
    let (dir, mut app, _c1_oid) = setup_three_commit_test_repo();
    let repo = dir.path().to_path_buf();
    let ctx = egui::Context::default();

    std::fs::write(repo.join("file.txt"), "dirty\n").expect("dirty");
    run_confirmed_and_wait(
        &mut app,
        &ctx,
        PendingConfirmAction::DiscardFile {
            repo: repo.clone(),
            path: "file.txt".to_string(),
            untracked: false,
        },
    );
    assert!(!app.modals.toast_is_error);
    assert_eq!(std::fs::read_to_string(repo.join("file.txt")).unwrap(), "v3\n");

    std::fs::write(repo.join("untracked.txt"), "tmp\n").expect("untracked");
    run_confirmed_and_wait(
        &mut app,
        &ctx,
        PendingConfirmAction::DiscardFile {
            repo: repo.clone(),
            path: "untracked.txt".to_string(),
            untracked: true,
        },
    );
    assert!(!app.modals.toast_is_error);
    assert!(!repo.join("untracked.txt").exists());

    app.engine.create_branch(&repo, "tmp-br", "HEAD", false).expect("branch");
    run_confirmed_and_wait(
        &mut app,
        &ctx,
        PendingConfirmAction::DeleteBranch {
            repo: repo.clone(),
            branch_name: "tmp-br".to_string(),
            force: false,
        },
    );
    assert!(!app.modals.toast_is_error);
    run_confirmed_and_wait(
        &mut app,
        &ctx,
        PendingConfirmAction::DeleteBranch {
            repo: repo.clone(),
            branch_name: "nonexistent-br".to_string(),
            force: false,
        },
    );
    assert!(app.modals.toast_is_error);

    app.engine.create_tag(&repo, "v0.1", "HEAD", None).expect("tag");
    run_confirmed_and_wait(
        &mut app,
        &ctx,
        PendingConfirmAction::DeleteTag {
            repo: repo.clone(),
            tag_name: "v0.1".to_string(),
        },
    );
    assert!(!app.modals.toast_is_error);
    run_confirmed_and_wait(
        &mut app,
        &ctx,
        PendingConfirmAction::DeleteTag {
            repo: repo.clone(),
            tag_name: "nonexistent-tag".to_string(),
        },
    );
    assert!(app.modals.toast_is_error);

    std::fs::write(repo.join("file.txt"), "stashed\n").expect("stash dirty");
    app.engine.stash_save(&repo, "s1", false).expect("stash save");
    run_confirmed_and_wait(
        &mut app,
        &ctx,
        PendingConfirmAction::DropStash {
            repo: repo.clone(),
            selector: "stash@{0}".to_string(),
        },
    );
    assert!(!app.modals.toast_is_error);
    run_confirmed_and_wait(
        &mut app,
        &ctx,
        PendingConfirmAction::DropStash {
            repo,
            selector: "stash@{99}".to_string(),
        },
    );
    assert!(app.modals.toast_is_error);
}

#[test]
fn test_execute_confirmed_squash_undo_and_reset_hard() {
    let (dir, mut app, c1_oid) = setup_three_commit_test_repo();
    let repo = dir.path().to_path_buf();
    let ctx = egui::Context::default();

    run_confirmed_and_wait(
        &mut app,
        &ctx,
        PendingConfirmAction::SquashCommits {
            repo: repo.clone(),
            count: 2,
            message: "squashed c2+c3".to_string(),
        },
    );
    assert!(!app.modals.toast_is_error);

    run_confirmed_and_wait(
        &mut app,
        &ctx,
        PendingConfirmAction::UndoLastCommit { repo: repo.clone() },
    );
    assert!(!app.modals.toast_is_error);

    let short = c1_oid.chars().take(7).collect();
    run_confirmed_and_wait(
        &mut app,
        &ctx,
        PendingConfirmAction::ResetHard {
            repo: repo.clone(),
            oid: c1_oid,
            short_oid: short,
        },
    );
    assert!(!app.modals.toast_is_error);
    assert_eq!(std::fs::read_to_string(repo.join("file.txt")).unwrap(), "v1\n");
}

#[test]
fn test_confirm_dialog_escape_and_remote_git_error_toast() {
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
    let ctx = egui::Context::default();

    app.request_confirmation(PendingConfirmAction::UndoLastCommit {
        repo: PathBuf::from("/tmp/nonexistent-repo"),
    });
    assert!(app.modals.confirm_dialog.is_some());
    let raw_input = egui::RawInput {
        events: vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    };
    let _ = ctx.run(raw_input, |c| {
        app.render_confirm_dialog(c);
    });
    assert!(app.modals.confirm_dialog.is_none());
    assert!(!app.modals.toast_is_error);

    app.jobs.push_test_output(
        crate::worker::JobSlot::RemoteOp,
        JobOutput::RemoteGitCompleted {
            repo: PathBuf::new(),
            toast: "Pull failed: authentication required".to_string(),
            is_error: true,
            mutates_history: true,
            command_records: Vec::new(),
            refreshed_account: None,
        },
    );
    app.poll_background_tasks(&ctx);
    assert!(app.modals.toast_is_error);
    assert_eq!(app.modals.status_toast, "Pull failed: authentication required");
    assert!(!app.jobs.is_remote_busy());

    app.jobs.push_test_output(
        crate::worker::JobSlot::RemoteOp,
        JobOutput::RemoteGitCompleted {
            repo: PathBuf::new(),
            toast: "Pull completed.".to_string(),
            is_error: false,
            mutates_history: true,
            command_records: Vec::new(),
            refreshed_account: None,
        },
    );
    app.poll_background_tasks(&ctx);
    assert!(!app.modals.toast_is_error);
    assert_eq!(app.modals.status_toast, "Pull completed.");
}

#[test]
fn test_switch_active_repo_advances_generation_and_clears_diff_state() {
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
    let ctx = egui::Context::default();

    app.selection.selected_file_path = Some("src/main.rs".to_string());
    app.selection.current_diff_meta = Some(DiffPairMeta {
        old_is_binary: false,
        new_is_binary: true,
        old_is_truncated: false,
        new_is_truncated: true,
        old_byte_len: 12,
        new_byte_len: 4096,
        binary_preview: None,
    });
    let prev_diff_gen = app.caches.diff_generation;
    let prev_snap_gen = app.caches.snapshot_generation;
    let prev_repo_gen = app.jobs.repo_generation();

    app.switch_active_repo(&ctx, PathBuf::from("/tmp/clevergit-nonexistent-switch-test"));

    assert_eq!(app.caches.diff_generation, prev_diff_gen + 1);
    assert_eq!(app.caches.snapshot_generation, prev_snap_gen + 1);
    assert_eq!(app.jobs.repo_generation(), prev_repo_gen + 1);
    assert!(app.selection.selected_file_path.is_none());
    assert!(app.selection.current_diff_meta.is_none());
}

#[test]
fn test_status_bar_detached_head_and_binary_diff_meta_render() {
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
    let ctx = egui::Context::default();

    app.snapshot.is_detached_head = true;
    app.snapshot.head_branch = "HEAD".to_string();
    app.snapshot.ahead = 3;
    app.snapshot.behind = 2;
    app.selection.current_diff_meta = Some(DiffPairMeta {
        old_is_binary: false,
        new_is_binary: true,
        old_is_truncated: false,
        new_is_truncated: false,
        old_byte_len: 100,
        new_byte_len: 2048,
        binary_preview: None,
    });

    let _ = ctx.run(egui::RawInput::default(), |c| {
        app.render_status_bar(c);
        egui::CentralPanel::default().show(c, |ui| {
            app.render_smartgit_changes_dock(ui, 320.0);
        });
    });
}

#[test]
fn test_split_files_table_has_no_duplicate_widget_ids() {
    let mut cfg = WorkspaceConfig::default();
    cfg.file_filter.split_staged_table = true;
    cfg.file_filter.show_modified = true;
    cfg.file_filter.show_staged = true;
    cfg.file_filter.show_untracked = true;

    let mut app = CleverGitApp::new_for_test(cfg);
    app.snapshot.files = vec![
        cg_git::FileStatusEntry {
            path: "src/main.rs".to_string(),
            orig_path: None,
            index_status: FileChangeKind::Clean,
            worktree_status: FileChangeKind::Modified,
            is_conflicted: false,
            is_submodule: false,
        },
        cg_git::FileStatusEntry {
            path: "src/staged.rs".to_string(),
            orig_path: None,
            index_status: FileChangeKind::Added,
            worktree_status: FileChangeKind::Clean,
            is_conflicted: false,
            is_submodule: false,
        },
    ];
    app.caches.bump_snapshot();

    let ctx = egui::Context::default();
    ctx.options_mut(|opt| opt.warn_on_id_clash = true);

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
                egui::CentralPanel::default().show(c, |ui| {
                    app.render_smartgit_files_dock(ui, 420.0);
                });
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
            "frame {frame} emitted egui widget ID clash warnings: {clashes:?}"
        );
    }
}

#[test]
fn test_init_and_open_repo_advances_generation_and_clears_diff() {
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
    let ctx = egui::Context::default();

    app.selection.selected_file_path = Some("stale.rs".to_string());
    app.selection.current_diff_meta = Some(DiffPairMeta {
        old_is_binary: false,
        new_is_binary: true,
        old_is_truncated: false,
        new_is_truncated: false,
        old_byte_len: 10,
        new_byte_len: 20,
        binary_preview: None,
    });
    app.selection.selected_commit_oid = Some("deadbeef".to_string());
    let prev_repo_gen = app.jobs.repo_generation();
    let prev_diff_gen = app.caches.diff_generation;
    let prev_snap_gen = app.caches.snapshot_generation;

    let new_repo = PathBuf::from("/tmp/clevergit-nonexistent-init-open-test");
    app.jobs.push_test_output(
        crate::worker::JobSlot::RepoRefresh,
        JobOutput::MutationCompleted {
            repo: new_repo.clone(),
            action_label: "Init repo".to_string(),
            ok_toast: "Initialized".to_string(),
            op_result: Ok(()),
            snapshot_result: None,
            command_records: Vec::new(),
            post_hint: MutationPostHint::None,
            opened_repo: Some(new_repo),
            undo_record: None,
            is_undo_restore: false,
            clear_undo_stack: false,
        },
    );
    app.poll_background_tasks(&ctx);

    assert_eq!(app.jobs.repo_generation(), prev_repo_gen + 1);
    assert_eq!(app.caches.diff_generation, prev_diff_gen + 1);
    assert_eq!(app.caches.snapshot_generation, prev_snap_gen + 1);
    assert!(app.selection.selected_file_path.is_none());
    assert!(app.selection.current_diff.is_none());
    assert!(app.selection.current_diff_meta.is_none());
    assert!(app.selection.selected_commit_oid.is_none());
}

#[test]
fn test_ai_job_error_surfaces_in_toast_and_inline_banners() {
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
    let ctx = egui::Context::default();

    app.jobs.push_test_output(
        crate::worker::JobSlot::AiOp,
        JobOutput::AiCommitMessage {
            result: Err("rate limit reached".into()),
            provider_label: "OpenAI".into(),
            model: "gpt-4o".into(),
        },
    );
    app.poll_background_tasks(&ctx);
    assert!(app.modals.toast_is_error);
    assert!(app.modals.status_toast.contains("rate limit reached"));
    assert_eq!(app.selection.ai_compose_error.as_deref(), Some("rate limit reached"));

    app.config.active_perspective = cg_core::WindowPerspective::Standard;
    app.jobs.push_test_output(
        crate::worker::JobSlot::AiOp,
        JobOutput::AiDiffExplained {
            file_path: "src/lib.rs".into(),
            for_hosting_pr: false,
            result: Err("invalid api key".into()),
            provider_label: "Gemini".into(),
            model: "gemini-2.5".into(),
        },
    );
    app.poll_background_tasks(&ctx);
    assert!(app.modals.toast_is_error);
    assert!(app.modals.status_toast.contains("invalid api key"));
    assert_eq!(app.selection.ai_diff_error.as_deref(), Some("invalid api key"));

    app.config.active_perspective = cg_core::WindowPerspective::Hosting;
    app.jobs.push_test_output(
        crate::worker::JobSlot::AiOp,
        JobOutput::AiDiffExplained {
            file_path: "src/pr.rs".into(),
            for_hosting_pr: true,
            result: Err("hosting ai error".into()),
            provider_label: "Gemini".into(),
            model: "gemini-2.5".into(),
        },
    );
    app.poll_background_tasks(&ctx);
    assert!(app.modals.toast_is_error);
    assert_eq!(app.hosting_ui.pr_ai_error.as_deref(), Some("hosting ai error"));

    app.jobs.push_test_output(
        crate::worker::JobSlot::AiOp,
        JobOutput::AiConflictRegionResolved {
            conflict_id: 1,
            result: Err("solver timeout".into()),
            provider_label: "Claude".into(),
            model: "sonnet".into(),
        },
    );
    app.poll_background_tasks(&ctx);
    assert!(app.modals.toast_is_error);
    assert!(app.conflict.conflict_ai_popover_open);
    assert_eq!(app.conflict.ai_error.as_deref(), Some("solver timeout"));

    app.jobs.push_test_output(
        crate::worker::JobSlot::AiOp,
        JobOutput::AiConflictDocumentResolved {
            result: Err("quota exceeded".into()),
            provider_label: "Claude".into(),
            model: "sonnet".into(),
        },
    );
    app.poll_background_tasks(&ctx);
    assert!(app.modals.toast_is_error);
    assert_eq!(app.conflict.ai_error.as_deref(), Some("quota exceeded"));
}

#[test]
fn test_hosting_sync_empty_prs_clears_sample_list() {
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
    let ctx = egui::Context::default();

    app.hosting_ui.pull_requests = vec![cg_providers::PullRequestItem {
        number: 999,
        title: "Stale sample PR".into(),
        author: "sample".into(),
        source_branch: "feature/stale".into(),
        target_branch: "main".into(),
        state: cg_providers::PullRequestState::Open,
        ci_status: cg_providers::CiCheckStatus::Success,
        updated_at: "1h ago".into(),
        description: "Stale".into(),
        comments: Vec::new(),
    }];
    app.hosting_ui.selected_pr_number = Some(999);

    app.jobs.push_test_output(
        crate::worker::JobSlot::HostingSync,
        JobOutput::HostingPullRequestsSynced {
            prs: Some(Vec::new()),
            toast: "Synced 0 PR(s)".into(),
            is_error: false,
            refreshed_account: None,
        },
    );
    app.poll_background_tasks(&ctx);

    assert!(app.hosting_ui.pull_requests.is_empty());
    assert!(app.hosting_ui.selected_pr_number.is_none());
    assert!(!app.modals.toast_is_error);
}
