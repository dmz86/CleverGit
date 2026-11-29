use std::path::PathBuf;

use cg_core::{
    DiffPreferencesConfig, LanguagePreference, PersistedDiffStyle, RepositoryEntry,
    WindowPerspective, WorkspaceConfig,
};
use cg_diff::{
    BlameLineEntry, ConflictSolverLayout, DeepGitConfidence, DeepGitMatchKind, DeepGitOriginStep,
    FileDiffDocument, ThreeWayMergeDocument,
};
use cg_git::{
    ActiveGitOperation, BranchInfo, CommitFileDelta, CommitNode, CommitRefBadge, FileChangeKind,
    FileStatusEntry, RefBadgeKind, RemoteInfo,
};
use cg_graph::CommitGraphLayout;

use super::{collect_egui_text_rects, collect_egui_text_shapes};
use crate::app::CleverGitApp;
use crate::state::DiffViewStyle;

fn sample_diff_document(file_path: &str) -> FileDiffDocument {
    let old_text = "\
line 01 unchanged
line 02 old value
line 03 unchanged
line 04 unchanged
line 05 unchanged
line 06 unchanged
line 07 unchanged
line 08 unchanged
line 09 unchanged
line 10 unchanged
line 11 old tail
line 12 unchanged
line 13 unchanged
line 14 unchanged
";
    let new_text = "\
line 01 unchanged
line 02 updated value
line 03 added line
line 04 unchanged
line 05 unchanged
line 06 unchanged
line 07 unchanged
line 08 unchanged
line 09 unchanged
line 10 unchanged
line 11 unchanged
line 12 updated tail
line 13 extra tail
line 14 unchanged
line 15 unchanged
";
    FileDiffDocument::compute(file_path, old_text, new_text, 3)
}

fn sample_commits() -> Vec<CommitNode> {
    vec![
        CommitNode {
            oid: "1111111111111111111111111111111111111111".into(),
            short_oid: "1111111".into(),
            parents: vec!["2222222222222222222222222222222222222222".into()],
            author_name: "Alice Dev".into(),
            author_email: "alice@example.com".into(),
            timestamp: 1_700_000_200,
            date_relative: "2m".into(),
            subject: "feat: tighten obsidian dock header budget".into(),
            body: "Detailed commit body for layout tests.".into(),
            refs: vec![
                CommitRefBadge {
                    name: "main".into(),
                    full_ref: "refs/heads/main".into(),
                    kind: RefBadgeKind::LocalBranch,
                },
                CommitRefBadge {
                    name: "origin/main".into(),
                    full_ref: "refs/remotes/origin/main".into(),
                    kind: RefBadgeKind::RemoteBranch,
                },
            ],
            is_head: true,
            is_unpushed: true,
            is_signed: false,
        },
        CommitNode {
            oid: "2222222222222222222222222222222222222222".into(),
            short_oid: "2222222".into(),
            parents: vec!["3333333333333333333333333333333333333333".into()],
            author_name: "Bob Maintainer".into(),
            author_email: "bob@example.com".into(),
            timestamp: 1_700_000_100,
            date_relative: "1h".into(),
            subject: "fix: avoid header overlap in working tree".into(),
            body: String::new(),
            refs: Vec::new(),
            is_head: false,
            is_unpushed: false,
            is_signed: false,
        },
        CommitNode {
            oid: "3333333333333333333333333333333333333333".into(),
            short_oid: "3333333".into(),
            parents: Vec::new(),
            author_name: "Carol Init".into(),
            author_email: "carol@example.com".into(),
            timestamp: 1_700_000_000,
            date_relative: "2d".into(),
            subject: "chore: initial repository scaffold".into(),
            body: String::new(),
            refs: Vec::new(),
            is_head: false,
            is_unpushed: false,
            is_signed: false,
        },
    ]
}

fn populate_test_snapshot(app: &mut CleverGitApp) {
    let commits = sample_commits();
    app.snapshot.head_branch = "main".into();
    app.snapshot.head_oid = commits[0].oid.clone();
    app.snapshot.upstream_branch = Some("origin/main".into());
    app.snapshot.ahead = 2;
    app.snapshot.behind = 1;
    app.snapshot.files = vec![
        FileStatusEntry {
            path: "README.md".into(),
            orig_path: None,
            index_status: FileChangeKind::Clean,
            worktree_status: FileChangeKind::Modified,
            is_conflicted: false,
            is_submodule: false,
        },
        FileStatusEntry {
            path: "src/engine.rs".into(),
            orig_path: None,
            index_status: FileChangeKind::Modified,
            worktree_status: FileChangeKind::Modified,
            is_conflicted: false,
            is_submodule: false,
        },
        FileStatusEntry {
            path: "src/conflict.rs".into(),
            orig_path: None,
            index_status: FileChangeKind::Conflicted,
            worktree_status: FileChangeKind::Conflicted,
            is_conflicted: true,
            is_submodule: false,
        },
    ];
    app.snapshot.directories = vec!["src".into(), "crates/cg-app/src/views/workspace".into()];
    app.snapshot.commits = commits;
    app.snapshot.branches_local = vec![
        BranchInfo {
            name: "main".into(),
            full_ref: "refs/heads/main".into(),
            is_current: true,
            is_remote: false,
            upstream: Some("origin/main".into()),
            ahead: 2,
            behind: 1,
            head_oid: app.snapshot.head_oid.clone(),
            last_subject: "feat: tighten obsidian dock header budget".into(),
        },
        BranchInfo {
            name: "feature/obsidian-ui".into(),
            full_ref: "refs/heads/feature/obsidian-ui".into(),
            is_current: false,
            is_remote: false,
            upstream: None,
            ahead: 0,
            behind: 0,
            head_oid: "2222222222222222222222222222222222222222".into(),
            last_subject: "fix: avoid header overlap".into(),
        },
    ];
    app.snapshot.branches_remote = vec![BranchInfo {
        name: "origin/main".into(),
        full_ref: "refs/remotes/origin/main".into(),
        is_current: false,
        is_remote: true,
        upstream: None,
        ahead: 0,
        behind: 0,
        head_oid: "2222222222222222222222222222222222222222".into(),
        last_subject: "fix: avoid header overlap".into(),
    }];
    app.snapshot.remotes = vec![RemoteInfo {
        name: "origin".into(),
        fetch_url: "https://github.com/clevergit/clevergit.git".into(),
        push_url: "https://github.com/clevergit/clevergit.git".into(),
    }];
    app.graph_layout = CommitGraphLayout::build(&app.snapshot.commits, &app.config.ref_group_spec);
}

fn populate_test_selection(app: &mut CleverGitApp, diff_file: &str, selected_dir: Option<&str>) {
    app.layout_state.selected_directory = selected_dir.map(str::to_string);
    app.selection.selected_file_path = Some(diff_file.into());
    app.selection.current_diff = Some(sample_diff_document(diff_file));
    app.selection.rebuild_sbs_cache();
    app.selection.commit_message = "feat: tighten obsidian dock header budget".into();
    app.selection.selected_commit_oid = Some(app.snapshot.commits[0].oid.clone());
    app.selection.selected_commit_body = app.snapshot.commits[0].body.clone();
    app.selection.selected_commit_files = vec![CommitFileDelta {
        status: "M".into(),
        path: diff_file.into(),
        orig_path: None,
        additions: 3,
        deletions: 2,
    }];
    app.selection.selected_commit_file_path = Some(diff_file.into());
    app.selection.selected_commit_file_diff = Some(sample_diff_document(diff_file));
    app.selection.deepgit_file_path = "src/engine.rs".into();
    app.selection.blame_entries = vec![BlameLineEntry {
        lineno: 1,
        commit_oid: app.snapshot.commits[0].oid.clone(),
        short_oid: "1111111".into(),
        author: "Alice Dev".into(),
        timestamp: 1_700_000_200,
        summary: "feat: tighten obsidian dock header budget".into(),
        orig_path: "src/engine.rs".into(),
        code: "pub fn render_header() {}".into(),
        recency_heat: 0.85,
    }];
    app.selection.origin_steps = vec![DeepGitOriginStep {
        commit_oid: app.snapshot.commits[0].oid.clone(),
        short_oid: "1111111".into(),
        author: "Alice Dev".into(),
        date_relative: "2m".into(),
        subject: "feat: tighten obsidian dock header budget".into(),
        file_path: "src/engine.rs".into(),
        match_kind: DeepGitMatchKind::Creation,
        confidence: DeepGitConfidence::High,
        diff_excerpt: "+ pub fn render_header() {}".into(),
    }];
    let conflict_doc = ThreeWayMergeDocument::parse_conflicted_text(
        "src/conflict.rs",
        "fn a() {\n<<<<<<< HEAD\n    let res = compute_obsidian_ours_with_long_identifier(alpha_param, beta_param, gamma_param);\n||||||| base\n    base();\n=======\n    let res = compute_obsidian_theirs_with_long_identifier(alpha_param, beta_param, delta_param);\n>>>>>>> feature/in\n}\n",
    );
    app.conflict.on_doc_loaded(conflict_doc);
    app.hosting_ui.pull_requests = vec![cg_providers::PullRequestItem {
        number: 142,
        title: "feat: obsidian 6-language hosting hub".into(),
        author: "alice".into(),
        source_branch: "feature/hosting-hub".into(),
        target_branch: "main".into(),
        state: cg_providers::PullRequestState::Open,
        ci_status: cg_providers::CiCheckStatus::Success,
        updated_at: "2m ago".into(),
        description: "Populated fixture PR for layout verification.".into(),
        comments: Vec::new(),
    }];
    app.hosting_ui.selected_pr_number = Some(142);
    app.hosting_ui.pr_commits = vec![cg_providers::PrCommitItem {
        sha: "1111111111111111111111111111111111111111".into(),
        short_sha: "1111111".into(),
        message: "feat: tighten obsidian dock header budget".into(),
        author: "Alice Dev".into(),
        date: "2m".into(),
    }];
    app.hosting_ui.pr_files = vec![cg_providers::PrChangedFile {
        filename: "src/engine.rs".into(),
        status: "modified".into(),
        additions: 12,
        deletions: 2,
        patch: String::new(),
    }];
    app.hosting_ui.pr_ci_checks = vec![cg_providers::CiCheckRun {
        name: "clippy-ci".into(),
        status: cg_providers::CiCheckStatus::Success,
        conclusion: "success".into(),
        details_url: String::new(),
    }];
}

fn build_populated_test_app(
    persp: WindowPerspective,
    dark_mode: bool,
    language: LanguagePreference,
    diff_file: &str,
    diff_style: DiffViewStyle,
    diff_compact: bool,
    selected_dir: Option<&str>,
) -> CleverGitApp {
    let repo_path = PathBuf::from("/tmp/cg-layout-fixture");
    let cfg = WorkspaceConfig {
        active_perspective: persp,
        dark_mode,
        language,
        active_repo_path: Some(repo_path.clone()),
        repositories: vec![RepositoryEntry {
            name: "clevergit".into(),
            path: repo_path,
            group: None,
            favorite: true,
        }],
        diff: DiffPreferencesConfig {
            diff_style: match diff_style {
                DiffViewStyle::Unified => PersistedDiffStyle::Unified,
                DiffViewStyle::SideBySide => PersistedDiffStyle::SideBySide,
            },
            diff_compact,
            deepgit_investigate_mode: true,
            ..DiffPreferencesConfig::default()
        },
        ..WorkspaceConfig::default()
    };

    let mut app = CleverGitApp::new_for_test(cfg);
    populate_test_snapshot(&mut app);
    populate_test_selection(&mut app, diff_file, selected_dir);
    app.caches.bump_snapshot();
    app.caches.bump_diff();
    app.caches.bump_commit_diff();
    app.caches.bump_deepgit();
    app
}

fn render_two_frames_at_1024x640(app: &mut CleverGitApp) -> Vec<egui::epaint::ClippedShape> {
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
                if frame == 0 {
                    app.apply_theme(c);
                }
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
            "frame {frame} emitted egui ID clashes: {clashes:?}"
        );
        last_shapes = output.shapes;
    }
    last_shapes
}

pub(crate) fn assert_no_text_rect_intersections(
    shapes: &[egui::epaint::ClippedShape],
    screen: egui::Vec2,
    required_unclipped: &[&str],
    context_label: &str,
) {
    let rects = collect_egui_text_rects(shapes);
    let mut visible: Vec<(String, egui::Rect)> = Vec::new();
    for (text, raw_rect, clip) in &rects {
        if text.trim().is_empty() {
            continue;
        }
        let vis = raw_rect.intersect(*clip);
        if vis.width() > 0.5 && vis.height() > 0.5 {
            visible.push((text.clone(), vis));
        }
    }

    for i in 0..visible.len() {
        for j in (i + 1)..visible.len() {
            let (lbl_a, vis_a) = &visible[i];
            let (lbl_b, vis_b) = &visible[j];
            let inter = vis_a.intersect(*vis_b);
            assert!(
                !(inter.width() > 0.5 && inter.height() > 0.5),
                "[{context_label}] Shape::Text overlap between {lbl_a:?} ({vis_a:?}) and {lbl_b:?} ({vis_b:?}), intersection={inter:?}"
            );
        }
    }

    for needle in required_unclipped {
        let found = rects
            .iter()
            .find(|(t, _, _)| t == needle)
            .unwrap_or_else(|| panic!("[{context_label}] required control {needle:?} missing"));
        let (_, r, clip) = found;
        assert!(
            r.left() >= -0.5
                && r.top() >= -0.5
                && r.right() <= screen.x + 0.5
                && r.bottom() <= screen.y + 0.5,
            "[{context_label}] control {needle:?} outside screen {screen:?}: {r:?}"
        );
        assert!(
            r.left() >= clip.left() - 1.5
                && r.top() >= clip.top() - 1.5
                && r.right() <= clip.right() + 1.5
                && r.bottom() <= clip.bottom() + 1.5,
            "[{context_label}] control {needle:?} clipped by {clip:?}: {r:?}"
        );
    }
}

#[test]
fn test_standard_dark_light_en_de_zero_text_overlap_at_1024x640() {
    for dark_mode in [true, false] {
        for lang in [LanguagePreference::English, LanguagePreference::German] {
            for (diff_file, style, compact) in [
                ("README.md", DiffViewStyle::SideBySide, true),
                ("src/engine.rs", DiffViewStyle::Unified, false),
            ] {
                let mut app = build_populated_test_app(
                    WindowPerspective::Standard,
                    dark_mode,
                    lang,
                    diff_file,
                    style,
                    compact,
                    Some("crates/cg-app/src/views/workspace"),
                );
                let shapes = render_two_frames_at_1024x640(&mut app);
                let tr = cg_core::I18n::for_lang(lang.resolve());
                let required_storage: Vec<&str> = if lang == LanguagePreference::English {
                    vec![
                        "::",
                        tr.changes_unified,
                        tr.changes_side_by_side,
                        tr.commit_prompt,
                        tr.commit_history,
                    ]
                } else {
                    vec!["::", tr.changes_options, tr.commit_prompt, tr.commit_history]
                };
                assert_no_text_rect_intersections(
                    &shapes,
                    egui::vec2(1024.0, 640.0),
                    &required_storage,
                    &format!("Standard dark={dark_mode} lang={lang:?} file={diff_file}"),
                );
            }
        }
    }
}

#[test]
fn test_working_tree_dark_and_light_zero_text_overlap_at_1024x640() {
    for dark_mode in [true, false] {
        for diff_file in ["README.md", "src/engine.rs"] {
            let mut app = build_populated_test_app(
                WindowPerspective::WorkingTree,
                dark_mode,
                LanguagePreference::English,
                diff_file,
                DiffViewStyle::SideBySide,
                true,
                Some("crates/cg-app/src/views/workspace"),
            );
            let shapes = render_two_frames_at_1024x640(&mut app);
            assert_no_text_rect_intersections(
                &shapes,
                egui::vec2(1024.0, 640.0),
                &["::", "AI", "Prompt", "History", "Unified", "Side by Side", "Amend", "Commit"],
                &format!("WorkingTree dark={dark_mode} file={diff_file}"),
            );
        }
    }
}

#[test]
fn test_all_six_perspectives_populated_zero_text_overlap_at_1024x640() {
    for persp in [
        WindowPerspective::WorkingTree,
        WindowPerspective::Standard,
        WindowPerspective::LogGraph,
        WindowPerspective::DeepGit,
        WindowPerspective::ConflictSolver,
        WindowPerspective::Hosting,
    ] {
        let mut app = build_populated_test_app(
            persp,
            true,
            LanguagePreference::English,
            "README.md",
            DiffViewStyle::SideBySide,
            true,
            None,
        );
        let shapes = render_two_frames_at_1024x640(&mut app);
        let required: &[&str] = match persp {
            WindowPerspective::ConflictSolver => &[
                "0 / 1 Conflicts Resolved",
                "1 remaining",
                "Save & Stage Resolved",
                "Layout: All",
            ],
            _ => &[],
        };
        assert_no_text_rect_intersections(
            &shapes,
            egui::vec2(1024.0, 640.0),
            required,
            &format!("Populated-{persp:?}"),
        );
    }
}

fn build_merge_below_conflict_text(long_125: bool, tall_file: bool) -> String {
    let ours_line = if long_125 {
        "    let merged_result = compute_obsidian_studio_conflict_solver_ours_branch_expression(alpha_argument, beta_argument, gamma_argument, delta_argument);"
    } else {
        "    let res = compute_obsidian_ours_with_long_identifier(alpha_param, beta_param, gamma_param);"
    };
    let theirs_line = if long_125 {
        "    let merged_result = compute_obsidian_studio_conflict_solver_theirs_branch_expression(alpha_argument, beta_argument, epsilon_argument, zeta_argument);"
    } else {
        "    let res = compute_obsidian_theirs_with_long_identifier(alpha_param, beta_param, delta_param);"
    };
    let mut text = String::new();
    if tall_file {
        for idx in 1..=12 {
            text.push_str(&format!("let prefix_context_line_{idx:02} = {idx};\n"));
        }
    }
    text.push_str(&format!(
        "<<<<<<< HEAD\n{ours_line}\n||||||| base\n    let base_val = 0;\n=======\n{theirs_line}\n>>>>>>> feature/in\n"
    ));
    if tall_file {
        for idx in 1..=10 {
            text.push_str(&format!("let suffix_context_line_{idx:02} = {idx};\n"));
        }
    }
    text
}

fn render_standalone_conflict_at_820x440(app: &mut CleverGitApp) -> Vec<egui::epaint::ClippedShape> {
    let ctx = egui::Context::default();
    ctx.options_mut(|opt| opt.warn_on_id_clash = true);
    let mut last_shapes = Vec::new();
    for frame in 0..2 {
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(820.0, 440.0),
                )),
                ..Default::default()
            },
            |c| {
                if frame == 0 {
                    app.apply_theme(c);
                }
                let panel_bg = crate::theme::to_color32(app.palette.bg_primary);
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.fill(panel_bg).inner_margin(egui::Margin::symmetric(6, 4)))
                    .show(c, |ui| {
                        app.render_conflict_solver_contents(ui, true);
                    });
            },
        );
        last_shapes = output.shapes;
    }
    last_shapes
}

#[test]
fn test_conflict_solver_merge_below_short_tall_ai_show_base_and_h_scroll() {
    let ai_multiline = "    let line_1 = resolve_a();\n    let line_2 = resolve_b();\n    let line_3 = resolve_c();\n    let line_4 = resolve_d();\n    let line_5 = resolve_e();\n    let line_6 = resolve_f();";
    for (long_125, tall_file) in [(false, false), (true, false), (true, true)] {
        let mut app = build_populated_test_app(
            WindowPerspective::ConflictSolver,
            true,
            LanguagePreference::English,
            "src/conflict.rs",
            DiffViewStyle::SideBySide,
            true,
            None,
        );
        app.snapshot.active_operation = Some(ActiveGitOperation::Merging);
        app.conflict.conflict_layout = ConflictSolverLayout::LeftRightAboveMerge;
        let doc = ThreeWayMergeDocument::parse_conflicted_text(
            "src/conflict.rs",
            &build_merge_below_conflict_text(long_125, tall_file),
        );
        app.conflict.on_doc_loaded(doc);
        assert_eq!(app.conflict.editing_conflict_id, Some(1));
        app.conflict.h_scroll_x = 200.0;

        let shapes = render_two_frames_at_1024x640(&mut app);
        assert!(
            (app.conflict.h_scroll_x - 200.0).abs() < 0.1,
            "h_scroll_x=200.0 must be preserved (long_125={long_125}, tall_file={tall_file}), got {}",
            app.conflict.h_scroll_x
        );
        assert_no_text_rect_intersections(
            &shapes,
            egui::vec2(1024.0, 640.0),
            &["0 / 1 Conflicts Resolved", "1 remaining", "Save & Stage Resolved", "Layout: Merge Below", "Show Base"],
            &format!("MergeBelowNormal long_125={long_125} tall={tall_file}"),
        );
    }

    let locale_cases = [
        (LanguagePreference::English, false),
        (LanguagePreference::English, true),
        (LanguagePreference::German, false),
        (LanguagePreference::German, true),
        (LanguagePreference::Italian, false),
        (LanguagePreference::Italian, true),
    ];
    for (lang, with_pending) in locale_cases {
        let tr = cg_core::I18n::for_lang(lang.resolve());
        let resolved_lbl = format!("0 / 1 {}", tr.cs_conflicts_resolved);
        let remaining_lbl = format!("1 {}", tr.cs_remaining);
        let layout_lbl = format!("{}: {}", tr.cs_layout_label, tr.cs_layout_merge_below);
        let mut required: Vec<&str> = vec![
            &resolved_lbl,
            &remaining_lbl,
            tr.cs_save_and_stage,
            &layout_lbl,
            tr.cs_show_base,
            tr.cs_dismiss_suggestion,
        ];
        if with_pending {
            required.push(tr.cs_apply_suggestion);
        }
        let mut app = build_populated_test_app(
            WindowPerspective::ConflictSolver,
            true,
            lang,
            "src/conflict.rs",
            DiffViewStyle::SideBySide,
            true,
            None,
        );
        app.snapshot.active_operation = Some(ActiveGitOperation::Merging);
        app.conflict.conflict_layout = ConflictSolverLayout::LeftRightAboveMerge;
        app.conflict.on_doc_loaded(ThreeWayMergeDocument::parse_conflicted_text(
            "src/conflict.rs",
            &build_merge_below_conflict_text(true, true),
        ));
        app.conflict.conflict_ai_popover_open = true;
        if with_pending {
            app.conflict.ai_pending_suggestion = Some((1, ai_multiline.to_string()));
        }
        let shapes = render_two_frames_at_1024x640(&mut app);
        assert_no_text_rect_intersections(
            &shapes,
            egui::vec2(1024.0, 640.0),
            &required,
            &format!("MergeBelowAI lang={lang:?} pending={with_pending}"),
        );
    }

    for tall_file in [false, true] {
        let mut base_app = build_populated_test_app(
            WindowPerspective::ConflictSolver,
            true,
            LanguagePreference::English,
            "src/conflict.rs",
            DiffViewStyle::SideBySide,
            true,
            None,
        );
        base_app.snapshot.active_operation = Some(ActiveGitOperation::Merging);
        base_app.conflict.conflict_layout = ConflictSolverLayout::LeftRightAboveMerge;
        base_app.conflict.conflict_show_base_changes = true;
        base_app.conflict.on_doc_loaded(ThreeWayMergeDocument::parse_conflicted_text(
            "src/conflict.rs",
            &build_merge_below_conflict_text(true, tall_file),
        ));
        let base_shapes = render_two_frames_at_1024x640(&mut base_app);
        assert_no_text_rect_intersections(
            &base_shapes,
            egui::vec2(1024.0, 640.0),
            &["0 / 1 Conflicts Resolved", "1 remaining", "Save & Stage Resolved", "Layout: Merge Below", "Show Base"],
            &format!("MergeBelowShowBase tall={tall_file}"),
        );
    }
}

#[test]
fn test_conflict_solver_merge_below_standalone_820x440_zero_clipping() {
    let mut app = build_populated_test_app(
        WindowPerspective::ConflictSolver,
        true,
        LanguagePreference::English,
        "src/conflict.rs",
        DiffViewStyle::SideBySide,
        true,
        None,
    );
    app.snapshot.active_operation = Some(ActiveGitOperation::Merging);
    app.conflict.conflict_layout = ConflictSolverLayout::LeftRightAboveMerge;
    app.conflict.on_doc_loaded(ThreeWayMergeDocument::parse_conflicted_text(
        "src/conflict.rs",
        &build_merge_below_conflict_text(true, true),
    ));
    let shapes = render_standalone_conflict_at_820x440(&mut app);
    assert_no_text_rect_intersections(
        &shapes,
        egui::vec2(820.0, 440.0),
        &["0 / 1 Conflicts Resolved", "1 remaining", "Show Base"],
        "MergeBelowStandalone820x440",
    );
}

#[test]
fn test_conflict_solver_merge_below_standalone_820x440_with_ai_popover_zero_clipping() {
    for with_pending in [false, true] {
        let mut app = build_populated_test_app(
            WindowPerspective::ConflictSolver,
            true,
            LanguagePreference::English,
            "src/conflict.rs",
            DiffViewStyle::SideBySide,
            true,
            None,
        );
        app.snapshot.active_operation = Some(ActiveGitOperation::Merging);
        app.conflict.conflict_layout = ConflictSolverLayout::LeftRightAboveMerge;
        app.conflict.on_doc_loaded(ThreeWayMergeDocument::parse_conflicted_text(
            "src/conflict.rs",
            &build_merge_below_conflict_text(true, true),
        ));
        app.conflict.conflict_ai_popover_open = true;
        if with_pending {
            app.conflict.ai_pending_suggestion = Some((1, "let merged = resolve_1();\nlet line_2 = resolve_2();\nlet line_3 = resolve_3();".into()));
        }
        let shapes = render_standalone_conflict_at_820x440(&mut app);
        let mut required = vec!["0 / 1 Conflicts Resolved", "1 remaining", "Save & Stage Resolved", "Dismiss"];
        if with_pending {
            required.push("Apply Suggestion");
        }
        assert_no_text_rect_intersections(&shapes, egui::vec2(820.0, 440.0), &required, &format!("Standalone820x440AI pending={with_pending}"));
    }
}

#[test]
fn test_japanese_cjk_glyphs_and_layout_1024x640() {
    let tr = &cg_core::I18N_JA;
    let font_ctx = egui::Context::default();
    crate::theme::fonts::setup_cjk_fonts(&font_ctx);
    let _ = font_ctx.run(egui::RawInput::default(), |c| {
        c.fonts(|f| {
            let fid = egui::FontId::proportional(13.0);
            let tofu_uv = f.layout_no_wrap("\u{FFFD}".into(), fid.clone(), egui::Color32::WHITE).rows[0].glyphs[0].uv_rect;
            for sample in [tr.persp_standard_window, tr.commit_prompt, tr.commit_history, tr.hdr_pull, tr.dock_commit_graph] {
                let g = f.layout_no_wrap(sample.into(), fid.clone(), egui::Color32::WHITE);
                assert!(!g.rows.is_empty() && !g.rows[0].glyphs.is_empty(), "empty galley for {sample}");
                for gl in &g.rows[0].glyphs {
                    assert!(gl.size().x > 0.0 && gl.uv_rect != tofu_uv, "missing/tofu CJK glyph for {sample}");
                }
            }
        });
    });
    for persp in [WindowPerspective::Standard, WindowPerspective::WorkingTree, WindowPerspective::LogGraph, WindowPerspective::Hosting, WindowPerspective::DeepGit] {
        let mut app = build_populated_test_app(persp, true, LanguagePreference::Japanese, "README.md", DiffViewStyle::SideBySide, true, None);
        let shapes = render_two_frames_at_1024x640(&mut app);
        let req: &[&str] = if persp == WindowPerspective::Standard {
            &["::", tr.changes_options, tr.commit_prompt, tr.commit_history]
        } else {
            &[]
        };
        assert_no_text_rect_intersections(&shapes, egui::vec2(1024.0, 640.0), req, &format!("Japanese1024x640-{persp:?}"));
    }
}
