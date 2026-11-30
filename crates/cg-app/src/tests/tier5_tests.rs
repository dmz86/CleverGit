use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cg_core::{AiProviderKind, AiSettings, ThemePalette, WindowPerspective, WorkspaceConfig};
use cg_diff::{ConflictChoice, FileDiffDocument, ThreeWayMergeDocument};
use cg_git::{CommitNode, FileChangeKind, FileStatusEntry, RepositorySnapshot};
use cg_graph::CommitGraphLayout;
use cg_providers::PrChangedFile;
use egui::{Event, FontFamily, FontId, Key, Modifiers, Pos2, RawInput, Rect};

use crate::app::CleverGitApp;
use crate::state::caches::{DiffPairMeta, SyntaxLayoutJobCache};
use crate::syntax::{
    SyntaxLanguage, syntax_highlight_line_job_with_matches, syntax_highlight_spans_for_lang,
};
use crate::views::hosting_prs::detail::pr_changed_file_to_diff_doc;
use crate::widgets::diff_search::find_match_byte_ranges;
use crate::worker::ai_hosting_jobs::AiJobOp;
use crate::worker::config_saver::ConfigSaveManager;
use crate::worker::fs_watcher::is_relevant_repo_path;
use crate::worker::{JobOutput, JobSlot};

const ALL_SYNTAX_LANGS: [SyntaxLanguage; 16] = [
    SyntaxLanguage::Auto,
    SyntaxLanguage::Rust,
    SyntaxLanguage::TypeScript,
    SyntaxLanguage::JavaScript,
    SyntaxLanguage::Python,
    SyntaxLanguage::Go,
    SyntaxLanguage::CCpp,
    SyntaxLanguage::Json,
    SyntaxLanguage::Toml,
    SyntaxLanguage::Yaml,
    SyntaxLanguage::HtmlXml,
    SyntaxLanguage::Css,
    SyntaxLanguage::Sql,
    SyntaxLanguage::Shell,
    SyntaxLanguage::Markdown,
    SyntaxLanguage::PlainText,
];

fn make_conflict_doc(path: &str, marker: &str) -> ThreeWayMergeDocument {
    let text = format!(
        "head\n<<<<<<< HEAD\nours_{marker}\n=======\ntheirs_{marker}\n>>>>>>> branch\ntail\n"
    );
    ThreeWayMergeDocument::parse_conflicted_text(path, &text)
}

fn make_commit(oid: &str, short_oid: &str, subject: &str, parents: Vec<String>) -> CommitNode {
    CommitNode {
        oid: oid.to_string(),
        short_oid: short_oid.to_string(),
        parents,
        author_name: "Test Author".to_string(),
        author_email: "test@example.com".to_string(),
        timestamp: 1_700_000_000,
        date_relative: "now".to_string(),
        subject: subject.to_string(),
        body: String::new(),
        refs: Vec::new(),
        is_head: false,
        is_unpushed: false,
        is_signed: false,
    }
}

fn find_text_rect_center(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<Pos2> {
    fn walk(shape: &egui::epaint::Shape, needle: &str) -> Option<Rect> {
        match shape {
            egui::epaint::Shape::Text(text) => {
                if text.galley.text().contains(needle) {
                    Some(Rect::from_min_size(text.pos, text.galley.size()))
                } else {
                    None
                }
            }
            egui::epaint::Shape::Vec(children) => children.iter().find_map(|ch| walk(ch, needle)),
            _ => None,
        }
    }
    shapes.iter().find_map(|cs| walk(&cs.shape, needle)).map(|r| r.center())
}

#[test]
fn test_t5_repro_stale_ai_compose_commit_runs_across_repo_switch() {
    let ctx = egui::Context::default();
    let cfg = WorkspaceConfig {
        active_repo_path: Some(PathBuf::from("/tmp/t5_repo_a")),
        ..Default::default()
    };
    let mut app = CleverGitApp::new_for_test(cfg);

    let settings = AiSettings {
        provider: AiProviderKind::Ollama,
        ollama_endpoint: "http://127.0.0.1:1".to_string(),
        timeout_ollama_secs: 1,
        max_retries: 0,
        ..Default::default()
    };
    app.jobs.dispatch_ai_op(
        &ctx,
        AiJobOp::ComposeCommit {
            settings,
            files: Vec::new(),
            active_diff: None,
        },
        "Compose Repo A".to_string(),
    );
    app.switch_active_repo(&ctx, PathBuf::from("/tmp/t5_repo_b"));
    app.selection.commit_message = "feat(B): keep my draft".to_string();

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && app.jobs.is_ai_busy() {
        app.poll_background_tasks(&ctx);
        std::thread::sleep(Duration::from_millis(15));
    }
    app.poll_background_tasks(&ctx);

    assert!(
        app.selection.ai_compose_error.is_none(),
        "stale ComposeCommit error from Repo A leaked into Repo B: {:?}",
        app.selection.ai_compose_error
    );

    app.jobs.push_test_output(
        JobSlot::AiOp,
        JobOutput::AiCommitMessage {
            result: Ok("feat(A): stale overwrite".to_string()),
            provider_label: "mock".to_string(),
            model: "mock-1".to_string(),
        },
    );
    app.poll_background_tasks(&ctx);
    assert_eq!(
        app.selection.commit_message, "feat(B): keep my draft",
        "stale AiCommitMessage overwrote Repo B commit draft"
    );
}

#[test]
fn test_t5_repro_stale_ai_diff_explained_overwrites_other_file() {
    let ctx = egui::Context::default();
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
    app.selection.selected_file_path = Some("b.rs".to_string());

    app.jobs.push_test_output(
        JobSlot::AiOp,
        JobOutput::AiDiffExplained {
            file_path: "a.rs".to_string(),
            for_hosting_pr: false,
            result: Ok("stale explanation for a.rs".to_string()),
            provider_label: "mock".to_string(),
            model: "mock-1".to_string(),
        },
    );
    app.poll_background_tasks(&ctx);

    assert!(
        app.selection.ai_diff_explanation.is_none(),
        "stale AiDiffExplained for a.rs populated b.rs explanation: {:?}",
        app.selection.ai_diff_explanation
    );
}

#[test]
fn test_t5_repro_stale_ai_conflict_doc_overwrites_other_file() {
    let ctx = egui::Context::default();
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
    app.conflict.conflict_doc = make_conflict_doc("b.rs", "B");

    app.jobs.push_test_output(
        JobSlot::AiOp,
        JobOutput::AiConflictDocumentResolved {
            result: Ok((make_conflict_doc("a.rs", "stale"), 1)),
            provider_label: "mock".to_string(),
            model: "mock-1".to_string(),
        },
    );
    app.poll_background_tasks(&ctx);

    assert_eq!(
        app.conflict.conflict_doc.file_path, "b.rs",
        "stale AiConflictDocumentResolved for a.rs replaced b.rs conflict_doc"
    );
}

#[test]
fn test_t5_repro_switch_active_repo_resets_workflow_modals() {
    let ctx = egui::Context::default();
    let cfg = WorkspaceConfig {
        active_repo_path: Some(PathBuf::from("/tmp/t5_repo_one")),
        ..Default::default()
    };
    let mut app = CleverGitApp::new_for_test(cfg);
    app.modals.workflows.merge.open_for("feature/repo-one");

    app.switch_active_repo(&ctx, PathBuf::from("/tmp/t5_repo_two"));

    assert!(
        !app.modals.workflows.merge.open,
        "switch_active_repo left Repo One's merge workflow dialog open for Repo Two"
    );
}

#[test]
fn test_t5_repro_switch_active_repo_releases_remote_op_slot() {
    let ctx = egui::Context::default();
    let cfg = WorkspaceConfig {
        active_repo_path: Some(PathBuf::from("/tmp/t5_repo_one")),
        ..Default::default()
    };
    let mut app = CleverGitApp::new_for_test(cfg);
    let (gate_tx, gate_rx) = std::sync::mpsc::channel::<()>();

    app.jobs.dispatch_test_job(
        &ctx,
        JobSlot::RemoteOp,
        true,
        "RepoOne fetch",
        Duration::from_secs(30),
        move |_tok| {
            let _ = gate_rx.recv();
            Some("done".to_string())
        },
    );
    assert!(app.jobs.is_remote_busy());

    app.switch_active_repo(&ctx, PathBuf::from("/tmp/t5_repo_two"));
    let _ = gate_tx.send(());

    assert!(
        !app.jobs.is_remote_busy(),
        "switch_active_repo left Repo One's RemoteOp slot busy, locking out Repo Two"
    );
}

#[test]
fn test_t5_repro_standard_perspective_dual_focus_on_arrow_down() {
    let ctx = egui::Context::default();
    let cfg = WorkspaceConfig {
        active_perspective: WindowPerspective::Standard,
        ..Default::default()
    };
    let mut app = CleverGitApp::new_for_test(cfg);

    let oid1 = "1111111111111111111111111111111111111111";
    let oid2 = "2222222222222222222222222222222222222222";
    let snap = RepositorySnapshot {
        root_path: PathBuf::from("/tmp/t5_std_repo"),
        files: vec![
            FileStatusEntry {
                path: "alpha.rs".to_string(),
                orig_path: None,
                index_status: FileChangeKind::Clean,
                worktree_status: FileChangeKind::Modified,
                is_conflicted: false,
                is_submodule: false,
            },
            FileStatusEntry {
                path: "beta.rs".to_string(),
                orig_path: None,
                index_status: FileChangeKind::Clean,
                worktree_status: FileChangeKind::Modified,
                is_conflicted: false,
                is_submodule: false,
            },
        ],
        commits: vec![
            make_commit(oid1, "1111111", "first", vec![oid2.to_string()]),
            make_commit(oid2, "2222222", "second", vec![]),
        ],
        ..Default::default()
    };
    app.graph_layout = CommitGraphLayout::build(&snap.commits, &app.config.ref_group_spec);
    app.snapshot = snap;

    app.selection.selected_file_path = Some("alpha.rs".to_string());
    app.selection.files_focus_staged = Some(false);
    app.selection.selected_commit_oid = Some(oid1.to_string());
    app.selection.commit_graph_focused = true;

    let raw = RawInput {
        events: vec![Event::Key {
            key: Key::ArrowDown,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        ..Default::default()
    };
    let _ = ctx.run(raw, |c| app.render_obsidian_frame(c));

    let both_moved = app.selection.selected_file_path.as_deref() == Some("beta.rs")
        && app.selection.selected_commit_oid.as_deref() == Some(oid2);
    assert!(
        !both_moved,
        "ArrowDown moved BOTH file selection (beta.rs) and commit selection ({oid2}) due to dual focus"
    );
}

#[test]
fn test_t5_repro_alt_num_shortcut_fires_when_text_edit_wants_keyboard_input() {
    let ctx = egui::Context::default();
    let cfg = WorkspaceConfig {
        active_perspective: WindowPerspective::WorkingTree,
        ..Default::default()
    };
    let mut app = CleverGitApp::new_for_test(cfg);

    let mut text = String::from("hello");
    let _ = ctx.run(RawInput::default(), |c| {
        egui::CentralPanel::default().show(c, |ui| {
            let resp = ui.text_edit_singleline(&mut text);
            resp.request_focus();
        });
    });

    let alt = Modifiers {
        alt: true,
        ..Default::default()
    };
    let raw = RawInput {
        modifiers: alt,
        events: vec![Event::Key {
            key: Key::Num5,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: alt,
        }],
        ..Default::default()
    };
    let _ = ctx.run(raw, |c| {
        egui::CentralPanel::default().show(c, |ui| {
            ui.text_edit_singleline(&mut text);
        });
        assert!(c.wants_keyboard_input());
        app.handle_shortcuts(c);
    });

    assert_eq!(
        app.config.active_perspective,
        WindowPerspective::WorkingTree,
        "Alt+5 switched perspective to DeepGit while TextEdit had keyboard focus"
    );
}

#[test]
fn test_t5_repro_conflict_zero_conflict_undo_not_recorded() {
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
    app.conflict.conflict_doc = ThreeWayMergeDocument::default();

    app.conflict
        .apply_choice_with_history(1, ConflictChoice::TakeOurs);
    assert!(
        !app.conflict.history.can_undo(),
        "apply_choice_with_history pushed undo entry for nonexistent conflict_id=1"
    );
}

#[test]
fn test_t5_repro_conflict_empty_path_ctrl_s_save_guard() {
    let ctx = egui::Context::default();
    let cfg = WorkspaceConfig {
        active_perspective: WindowPerspective::ConflictSolver,
        active_repo_path: Some(PathBuf::from("/tmp/t5_conflict_repo")),
        ..Default::default()
    };
    let mut app = CleverGitApp::new_for_test(cfg);
    app.conflict.conflict_doc = ThreeWayMergeDocument::default();

    let ctrl = Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    let raw = RawInput {
        modifiers: ctrl,
        events: vec![Event::Key {
            key: Key::S,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: ctrl,
        }],
        ..Default::default()
    };
    let _ = ctx.run(raw, |c| app.handle_shortcuts(c));
    assert!(
        app.conflict.save_guard_error.is_some() && app.modals.status_toast.is_empty(),
        "Ctrl+S on empty conflict_doc.file_path bypassed guard and dispatched local mutation (toast='{}')",
        app.modals.status_toast
    );
}

#[test]
fn test_t5_repro_ctrl_click_deselect_last_file_clears_stale_diff() {
    let ctx = egui::Context::default();
    let cfg = WorkspaceConfig {
        active_perspective: WindowPerspective::WorkingTree,
        ..Default::default()
    };
    let mut app = CleverGitApp::new_for_test(cfg);
    app.snapshot.root_path = PathBuf::from("/tmp/t5_deselect");
    app.snapshot.files = vec![FileStatusEntry {
        path: "alpha.rs".to_string(),
        orig_path: None,
        index_status: FileChangeKind::Clean,
        worktree_status: FileChangeKind::Modified,
        is_conflicted: false,
        is_submodule: false,
    }];
    app.selection.selected_file_path = Some("alpha.rs".to_string());
    app.selection.selected_file_staged = false;
    app.selection.selected_file_paths.insert("alpha.rs".to_string());
    app.selection.current_diff = Some(FileDiffDocument {
        file_path: "alpha.rs".to_string(),
        ..Default::default()
    });

    let raw1 = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 640.0))),
        ..Default::default()
    };
    let out1 = ctx.run(raw1, |c| app.render_obsidian_frame(c));
    let pos = find_text_rect_center(&out1.shapes, "alpha.rs").expect("alpha.rs row visible");

    let ctrl = Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    let raw2 = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 640.0))),
        modifiers: ctrl,
        events: vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: ctrl,
            },
            Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: ctrl,
            },
        ],
        ..Default::default()
    };
    let _ = ctx.run(raw2, |c| app.render_obsidian_frame(c));

    assert!(app.selection.selected_file_path.is_none());
    assert!(
        app.selection.current_diff.is_none(),
        "Ctrl+Click deselecting last file left stale current_diff for {:?}",
        app.selection.current_diff.as_ref().map(|d| &d.file_path)
    );
}

#[test]
fn test_t5_repro_syntax_unsorted_or_overlapping_search_matches_dropped() {
    let line = "let alpha_beta_gamma = 42;";
    let job = syntax_highlight_line_job_with_matches(
        line,
        SyntaxLanguage::Rust,
        FontId::new(13.0, FontFamily::Monospace),
        &ThemePalette::dark(),
        None,
        &[(15, 20, false), (4, 9, true)],
    );
    let highlighted: String = job
        .sections
        .iter()
        .filter(|s| s.format.background != egui::Color32::TRANSPARENT)
        .map(|s| &job.text[s.byte_range.clone()])
        .collect();
    assert!(
        highlighted.contains("alpha") && highlighted.contains("gamma"),
        "unsorted search match was dropped! highlighted='{highlighted}'"
    );
}

#[test]
fn test_t5_repro_pr_diff_ignores_no_newline_marker() {
    let file = PrChangedFile {
        filename: "src/lib.rs".to_string(),
        status: "modified".to_string(),
        additions: 1,
        deletions: 1,
        patch: "@@ -40,3 +50,3 @@\n context\n-old\n+new\n\\ No newline at end of file\n"
            .to_string(),
    };
    let doc = pr_changed_file_to_diff_doc(&file);
    assert_eq!(doc.hunks.len(), 1);
    assert_eq!(
        doc.hunks[0].lines.len(),
        3,
        "'\\ No newline at end of file' was parsed as a diff context line"
    );
}

#[test]
fn test_t5_repro_pr_diff_parses_hunk_start_line_numbers() {
    let file = PrChangedFile {
        filename: "src/lib.rs".to_string(),
        status: "modified".to_string(),
        additions: 1,
        deletions: 1,
        patch: "@@ -40,3 +50,3 @@\n context\n-old\n+new\n".to_string(),
    };
    let doc = pr_changed_file_to_diff_doc(&file);
    assert_eq!(doc.hunks[0].lines[0].old_lineno, Some(40));
    assert_eq!(doc.hunks[0].lines[0].new_lineno, Some(50));
}

#[test]
fn test_t5_hardening_syntax_all_16_languages_adversarial_utf8_fuzz() {
    let long_crab = "\u{1F980}a".repeat(256);
    let samples = [
        "",
        " \t\r\n",
        "\u{FEFF}let x = \"\u{1F980}\\\r\n",
        "r###\"unclosed raw \u{1F980} \"# \"##",
        "#[doc = \"nested [ ] 'a /* comment */\"] fn f<'a>() -> &'a str { b'\\' }",
        "// trailing backslash \\\n/* unclosed block \u{1F980}",
        "\"\\x\" '\\' `template ${a + \"\u{1F980}\"}` <<EOF",
        "SELECT 'it''s \u{1F980}' -- comment\r\nFROM t WHERE x=\"y\\\"",
        long_crab.as_str(),
    ];
    let font = FontId::new(13.0, FontFamily::Monospace);
    let light = ThemePalette::light();

    for lang in ALL_SYNTAX_LANGS {
        for &sample in &samples {
            let line = sample.trim_end_matches(['\r', '\n']);
            let spans = syntax_highlight_spans_for_lang(line, lang, &light);
            let mut prev_end = 0usize;
            for (s, e, _) in &spans {
                assert!(*s <= *e && *e <= line.len(), "oob span on {lang:?}: {s}..{e}");
                assert!(*s >= prev_end, "non-monotonic spans on {lang:?}");
                assert!(line.is_char_boundary(*s) && line.is_char_boundary(*e));
                prev_end = *e;
            }
            let job = syntax_highlight_line_job_with_matches(
                line,
                lang,
                font.clone(),
                &light,
                None,
                &[(1, 3, false), (9999, 10050, true)],
            );
            assert_eq!(job.text, line);
            for sec in &job.sections {
                assert!(line.is_char_boundary(sec.byte_range.start));
                assert!(line.is_char_boundary(sec.byte_range.end));
            }
        }
    }
}

#[test]
fn test_t5_hardening_diff_search_utf8_multibyte_and_case_folding() {
    let hay = "Straße \u{1F980} STRAßE İstanbul café";
    let matches = find_match_byte_ranges(hay, "straße", false);
    assert_eq!(matches.len(), 2);
    assert_eq!(&hay[matches[0].0..matches[0].1], "Straße");
    assert_eq!(&hay[matches[1].0..matches[1].1], "STRAßE");

    let istanbul = find_match_byte_ranges(hay, "i\u{307}stanbul", false);
    assert_eq!(istanbul.len(), 1);
    assert_eq!(&hay[istanbul[0].0..istanbul[0].1], "İstanbul");

    let m2 = find_match_byte_ranges("\u{1F980}aaa\u{1F980}", "aa", false);
    for (s, e) in &m2 {
        assert!("\u{1F980}aaa\u{1F980}".is_char_boundary(*s) && "\u{1F980}aaa\u{1F980}".is_char_boundary(*e));
        assert!(s < e);
    }
}

#[test]
fn test_t5_hardening_syntax_cache_eviction_and_theme_invalidation() {
    let mut cache = SyntaxLayoutJobCache::with_capacity(16);
    let font = FontId::new(13.0, FontFamily::Monospace);
    let dark = ThemePalette::dark();
    let light = ThemePalette::light();
    for idx in 0..40usize {
        let line = format!("let var_{idx} = {idx};");
        let _ = cache.get_or_build_for_lang(
            &line,
            idx,
            SyntaxLanguage::Rust,
            true,
            &font,
            0,
            || {
                syntax_highlight_line_job_with_matches(
                    &line,
                    SyntaxLanguage::Rust,
                    font.clone(),
                    &dark,
                    None,
                    &[],
                )
            },
        );
    }
    assert!(cache.len() <= 24, "bounded LRU cache failed to evict old entries");

    let j_dark = cache.get_or_build_for_lang(
        "fn main() {}",
        0,
        SyntaxLanguage::Rust,
        true,
        &font,
        0,
        || {
            syntax_highlight_line_job_with_matches(
                "fn main() {}",
                SyntaxLanguage::Rust,
                font.clone(),
                &dark,
                None,
                &[],
            )
        },
    );
    let j_light = cache.get_or_build_for_lang(
        "fn main() {}",
        0,
        SyntaxLanguage::Rust,
        false,
        &font,
        0,
        || {
            syntax_highlight_line_job_with_matches(
                "fn main() {}",
                SyntaxLanguage::Rust,
                font.clone(),
                &light,
                None,
                &[],
            )
        },
    );
    assert!(!Arc::ptr_eq(&j_dark, &j_light), "theme flip must invalidate cached LayoutJob");
}

#[test]
fn test_t5_hardening_config_saver_rapid_coalesce_and_fs_watcher_edge_paths() {
    let dir = tempfile::tempdir().expect("tempdir");
    let cfg_path = dir.path().join("workspace.json");
    let mut saver = ConfigSaveManager::new_for_test(cfg_path.clone(), Duration::from_millis(20));

    for i in 0..15 {
        let c = WorkspaceConfig {
            active_repo_path: Some(PathBuf::from(format!("/tmp/repo_{i}"))),
            ..Default::default()
        };
        saver.save_now_async(c);
    }
    let final_cfg = WorkspaceConfig {
        active_repo_path: Some(PathBuf::from("/tmp/repo_final")),
        ..Default::default()
    };
    saver.flush_sync(&final_cfg).expect("flush_sync");

    let text = std::fs::read_to_string(&cfg_path).expect("saved json");
    assert!(text.contains("/tmp/repo_final"), "final coalesced config must be on disk: {text}");

    let repo = PathBuf::from("/repo");
    let git = repo.join(".git");
    assert!(!is_relevant_repo_path(&git.join("index.lock"), &repo, &git));
    assert!(!is_relevant_repo_path(&git.join("objects/ab/cd"), &repo, &git));
    assert!(!is_relevant_repo_path(&git.join("logs/HEAD"), &repo, &git));
    assert!(!is_relevant_repo_path(&git.join("refs/remotes/origin/main"), &repo, &git));
    assert!(is_relevant_repo_path(&git.join("refs/heads/main"), &repo, &git));
    assert!(is_relevant_repo_path(&git.join("MERGE_HEAD"), &repo, &git));
    assert!(is_relevant_repo_path(&repo.join("src/main.rs"), &repo, &git));
    assert!(!is_relevant_repo_path(&repo.join("target/debug/app"), &repo, &git));
}

#[test]
fn test_t5_hardening_job_scheduler_timeout_releases_slot_for_next_job() {
    let ctx = egui::Context::default();
    let cfg = WorkspaceConfig::default();
    let mut app = CleverGitApp::new_for_test(cfg);
    let (tx, rx) = std::sync::mpsc::channel::<()>();

    app.jobs.dispatch_test_job(
        &ctx,
        JobSlot::DeepGit,
        false,
        "Slow deepgit",
        Duration::from_millis(30),
        move |_tok| {
            let _ = rx.recv_timeout(Duration::from_millis(500));
            Some("late".to_string())
        },
    );
    assert!(app.jobs.is_slot_busy(JobSlot::DeepGit));

    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        app.poll_background_tasks(&ctx);
        if !app.jobs.is_slot_busy(JobSlot::DeepGit) {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    let _ = tx.send(());
    assert!(!app.jobs.is_slot_busy(JobSlot::DeepGit), "timeout should release DeepGit slot");
    let _ = DiffPairMeta::default();
}
