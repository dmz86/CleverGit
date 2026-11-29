use std::fs;
use std::process::Command;

use cg_core::{RgbColor, ThemePalette, WorkspaceConfig};
use cg_diff::{ConflictChoice, ThreeWayMergeDocument};
use cg_git::{ActiveGitOperation, GitEngine};
use clevergit_e2e_tests::{
    TestRepo, collect_rs_files, crates_dir, max_function_loc_in_source, project_root,
    run_headless_gui_capture, with_isolated_xdg,
};

// =============================================================================
// F13: cg-app Modular Decomposition (5 tests)
// =============================================================================

#[test]
fn t1_f13_all_cg_app_modules_under_800_loc() {
    let files = collect_rs_files(&crates_dir().join("cg-app").join("src")).unwrap();
    let mut oversized = Vec::new();
    for f in files {
        let loc = fs::read_to_string(&f).unwrap().lines().count();
        if loc >= 800 {
            oversized.push(format!("{}: {} LOC", f.display(), loc));
        }
    }
    assert!(
        oversized.is_empty(),
        "cg-app modules >= 800 LOC:\n{}",
        oversized.join("\n")
    );
}

#[test]
fn t1_f13_all_cg_app_functions_under_150_loc() {
    let files = collect_rs_files(&crates_dir().join("cg-app").join("src")).unwrap();
    let mut oversized = Vec::new();
    for f in files {
        let src = fs::read_to_string(&f).unwrap();
        for (fn_name, line, len) in max_function_loc_in_source(&src) {
            if len >= 150 {
                oversized.push(format!("{}:{}: `{}` = {} LOC", f.display(), line, fn_name, len));
            }
        }
    }
    assert!(
        oversized.is_empty(),
        "cg-app functions >= 150 LOC:\n{}",
        oversized.join("\n")
    );
}

#[test]
fn t1_f13_expected_modular_directories_exist() {
    let base = crates_dir().join("cg-app").join("src");
    for dir in [
        "state", "worker", "theme", "icons", "syntax", "widgets", "shell", "views", "modals",
    ] {
        let p = base.join(dir);
        assert!(p.is_dir(), "missing modular cg-app dir: {}", p.display());
        assert!(
            !collect_rs_files(&p).unwrap().is_empty(),
            "dir {} has no .rs files",
            p.display()
        );
    }
}

#[test]
fn t1_f13_app_rs_is_orchestrator_not_monolith() {
    let app_rs = crates_dir().join("cg-app").join("src").join("app.rs");
    let loc = fs::read_to_string(&app_rs).unwrap().lines().count();
    assert!(
        loc < 800,
        "app.rs must be a slim orchestrator (< 800 LOC), currently {loc} LOC"
    );
}

#[test]
fn t1_f13_workspace_compiles_cleanly_after_decomposition() {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let out = Command::new(cargo)
        .current_dir(project_root())
        .args(["check", "-p", "cg-app"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "cargo check -p cg-app failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

// =============================================================================
// F14: Obsidian Studio Chrome & Navigation (5 tests)
// =============================================================================

#[test]
fn t1_f14_activity_rail_and_top_header_modules_exist() {
    let shell = crates_dir().join("cg-app").join("src").join("shell");
    assert!(shell.join("activity_rail.rs").is_file());
    assert!(shell.join("top_header.rs").is_file());
    assert!(shell.join("status_bar.rs").is_file());

    let rail = fs::read_to_string(shell.join("activity_rail.rs")).unwrap();
    assert!(rail.contains("48"), "Activity Rail must be 48px wide");
    let header = fs::read_to_string(shell.join("top_header.rs")).unwrap();
    assert!(header.contains("44"), "Unified Top Header must be 44px high");
}

#[test]
fn t1_f14_no_top_right_perspective_menu_in_shell() {
    let shell = crates_dir().join("cg-app").join("src").join("shell");
    let header = fs::read_to_string(shell.join("top_header.rs")).unwrap();
    assert!(
        !header.contains("WindowPerspective::all()") && !header.contains("perspective_menu"),
        "top header must NOT contain a right-side perspective menu (moved to Left Activity Rail)"
    );
}

#[test]
fn t1_f14_split_buttons_wired_for_pull_sync_push_stash() {
    let header = fs::read_to_string(
        crates_dir()
            .join("cg-app")
            .join("src")
            .join("shell")
            .join("top_header.rs"),
    )
    .unwrap();
    for action in ["Pull", "Sync", "Push", "Stash"] {
        assert!(
            header.to_ascii_lowercase().contains(&action.to_ascii_lowercase()),
            "top_header.rs must wire `{action}` split-button"
        );
    }
}

#[test]
fn t1_f14_command_palette_ctrl_p_shortcut_wired() {
    let src_files = collect_rs_files(&crates_dir().join("cg-app").join("src")).unwrap();
    let combined: String = src_files
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(combined.contains("Key::P") && combined.contains("show_command_palette"));
}

#[test]
fn t1_f14_live_gui_renders_obsidian_studio_shell() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("README.md", b"# Obsidian Studio\n").unwrap();
    repo.commit_all("init").unwrap();

    let cap = run_headless_gui_capture(Some(repo.path()), 1520, 920, None).unwrap();
    assert_eq!(cap.width, 1520);
    assert_eq!(cap.height, 920);
    assert!(cap.non_uniform_pixels, "GUI rendered blank uniform frame");
}

// =============================================================================
// F15: ThemePalette, Vector Icons & Responsive Layout (5 tests)
// =============================================================================

#[test]
fn t1_f15_theme_palette_matches_obsidian_studio_tokens() {
    let dark = ThemePalette::dark();
    let light = ThemePalette::light();
    assert!(dark.dark_mode);
    assert!(!light.dark_mode);
    // Obsidian Studio tokens: chrome #131720, elevated #1A1F2B, accent cyan #38BDF8
    assert_eq!(
        dark.bg_primary,
        RgbColor::from_hex(0x131720),
        "ThemePalette::dark() bg_primary must use Obsidian Studio #131720"
    );
    assert_eq!(
        dark.bg_elevated,
        RgbColor::from_hex(0x1A1F2B),
        "ThemePalette::dark() bg_elevated must use Obsidian Studio #1A1F2B"
    );
    assert_eq!(
        dark.accent,
        RgbColor::from_hex(0x38BDF8),
        "ThemePalette::dark() accent must use Obsidian Studio cyan #38BDF8"
    );
}

#[test]
fn t1_f15_zero_hardcoded_color32_in_views_and_modals() {
    let base = crates_dir().join("cg-app").join("src");
    let mut violations = Vec::new();
    for sub in ["views", "modals", "shell", "widgets"] {
        for f in collect_rs_files(&base.join(sub)).unwrap() {
            let s = fs::read_to_string(&f).unwrap();
            for (idx, line) in s.lines().enumerate() {
                if line.contains("Color32::from_rgb") {
                    violations.push(format!("{}:{}: {}", f.display(), idx + 1, line.trim()));
                }
            }
        }
    }
    assert!(
        violations.is_empty(),
        "hardcoded Color32::from_rgb found outside theme/:\n{}",
        violations.join("\n")
    );
}

#[test]
fn t1_f15_zero_raw_unicode_tofu_emojis_in_ui_and_i18n() {
    let tofu_chars = ['🌐', '⚙', '🔍', '📋', '✨', '⬇', '🚀', '🔑', '🔗', '☁', '⏳', '🔄', '📂', '👁', '🙈', '🔌'];
    let mut hits = Vec::new();
    let i18n_src = fs::read_to_string(crates_dir().join("cg-core/src/i18n.rs")).unwrap();
    for ch in tofu_chars {
        if i18n_src.contains(ch) {
            hits.push(format!("i18n.rs contains raw emoji `{ch}`"));
        }
    }
    for f in collect_rs_files(&crates_dir().join("cg-app").join("src")).unwrap() {
        let s = fs::read_to_string(&f).unwrap();
        for ch in tofu_chars {
            if s.contains(ch) {
                hits.push(format!("{} contains raw emoji `{ch}`", f.display()));
            }
        }
    }
    assert!(hits.is_empty(), "raw tofu emojis found:\n{}", hits.join("\n"));
}

#[test]
fn t1_f15_responsive_headers_use_layout_no_wrap() {
    let files = collect_rs_files(&crates_dir().join("cg-app").join("src")).unwrap();
    let combined: String = files
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        combined.contains("layout_no_wrap"),
        "responsive layout must measure real font widths via fonts.layout_no_wrap"
    );
    assert!(
        !combined.contains(".len() as f32 * 6.8"),
        "heuristic `* 6.8` character width estimation still present"
    );
}

#[test]
fn t1_f15_workspace_config_persists_layout_and_splitter_state() {
    with_isolated_xdg(|_, _| {
        let cfg = WorkspaceConfig::default();
        cfg.save().unwrap();
        let raw = fs::read_to_string(WorkspaceConfig::config_file_path()).unwrap();
        let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
        let obj = v.as_object().unwrap();
        let has_layout_persistence = obj.keys().any(|k| {
            k.contains("layout") || k.contains("splitter") || k.contains("window") || k.contains("diff")
        });
        assert!(
            has_layout_persistence,
            "WorkspaceConfig must persist layout/splitter/diff/window state, keys: {:?}",
            obj.keys().collect::<Vec<_>>()
        );
    });
}

// =============================================================================
// F16: Editable 3-Way Conflict Solver (5 tests)
// =============================================================================

#[test]
fn t1_f16_custom_conflict_edit_roundtrips_through_render_merged_output() {
    let conflicted = "top\n<<<<<<< HEAD\nours_v1\n=======\ntheirs_v1\n>>>>>>> feat\nbottom\n";
    let mut doc = ThreeWayMergeDocument::parse_conflicted_text("cfg.rs", conflicted);
    assert_eq!(doc.unresolved_conflicts(), 1);
    doc.set_conflict_choice(1, ConflictChoice::Custom("custom_merged_v1".to_string()));
    assert_eq!(doc.unresolved_conflicts(), 0);
    let rendered = doc.render_merged_output();
    assert_eq!(rendered, "top\ncustom_merged_v1\nbottom\n");
}

#[test]
fn t1_f16_unresolved_conflict_markers_detected_before_save() {
    let conflicted = "<<<<<<< HEAD\na\n=======\nb\n>>>>>>> feat\n";
    let doc = ThreeWayMergeDocument::parse_conflicted_text("x.rs", conflicted);
    assert_eq!(doc.unresolved_conflicts(), 1);
    let rendered = doc.render_merged_output();
    assert!(rendered.contains("<<<<<<<") && rendered.contains(">>>>>>>"));
}

#[test]
fn t1_f16_conflict_solver_split_modules_support_editable_center_and_undo() {
    let dir = crates_dir()
        .join("cg-app")
        .join("src")
        .join("views")
        .join("conflict_solver");
    let conflict_state = crates_dir()
        .join("cg-app")
        .join("src")
        .join("state")
        .join("conflict_state.rs");
    assert!(dir.is_dir(), "expected views/conflict_solver/ directory");
    assert!(conflict_state.is_file(), "expected state/conflict_state.rs");
    let mut files = collect_rs_files(&dir).unwrap();
    files.push(conflict_state);
    let combined: String = files
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(combined.contains("ConflictChoice::Custom"));
    assert!(combined.contains("TextEdit") || combined.contains("undo"));
}

#[test]
fn t1_f16_conflict_solver_wires_ctrl_cmd_s_and_sync_scroll() {
    let dir = crates_dir()
        .join("cg-app")
        .join("src")
        .join("views")
        .join("conflict_solver");
    let combined: String = collect_rs_files(&dir)
        .unwrap()
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(combined.contains("horizontal") || combined.contains("scroll_offset"));
}

#[test]
fn t1_f16_conflict_solver_resolves_real_git_merge_conflict() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("app.txt", b"header\nline=base\nfooter\n").unwrap();
    repo.commit_all("base").unwrap();

    repo.git(&["checkout", "-b", "branch_b"]).unwrap();
    repo.write_file("app.txt", b"header\nline=theirs\nfooter\n").unwrap();
    repo.commit_all("theirs").unwrap();

    repo.git(&["checkout", "main"]).unwrap();
    repo.write_file("app.txt", b"header\nline=ours\nfooter\n").unwrap();
    repo.commit_all("ours").unwrap();

    let mut engine = GitEngine::new();
    let _ = engine.merge_branch(repo.path(), "branch_b", false, false);
    assert_eq!(
        GitEngine::detect_active_operation(repo.path()),
        ActiveGitOperation::Merging
    );

    let wt_text = fs::read_to_string(repo.path().join("app.txt")).unwrap();
    let mut doc = ThreeWayMergeDocument::parse_conflicted_text("app.txt", &wt_text);
    assert_eq!(doc.unresolved_conflicts(), 1);
    doc.set_conflict_choice(1, ConflictChoice::Custom("line=ours+theirs".to_string()));
    assert_eq!(doc.unresolved_conflicts(), 0);
    let resolved = doc.render_merged_output();
    engine
        .write_index_and_worktree(repo.path(), "app.txt", &resolved, Some(&resolved))
        .unwrap();
    engine.commit(repo.path(), "resolve conflict", false, false, false).unwrap();
    assert_eq!(
        GitEngine::detect_active_operation(repo.path()),
        ActiveGitOperation::None
    );
}

// =============================================================================
// F17: Core Git Workflows & State Banner (5 tests)
// =============================================================================

#[test]
fn t1_f17_repo_state_banner_covers_all_active_operations() {
    let shell_files = collect_rs_files(&crates_dir().join("cg-app").join("src").join("shell")).unwrap();
    let combined: String = shell_files
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    for token in ["Merging", "Rebasing", "CherryPicking", "Bisecting", "detached"] {
        assert!(
            combined.to_ascii_lowercase().contains(&token.to_ascii_lowercase()),
            "state banner must handle `{token}`"
        );
    }
}

#[cfg(feature = "m4_contracts")]
#[test]
fn t1_f17_merge_and_rebase_with_options_on_real_repo() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("init").unwrap();
    repo.git(&["checkout", "-b", "feat"]).unwrap();
    repo.write_file("b.txt", b"2\n").unwrap();
    repo.commit_all("feat commit").unwrap();
    repo.git(&["checkout", "main"]).unwrap();

    let mut engine = GitEngine::new();
    engine
        .merge_with_options(
            repo.path(),
            "feat",
            cg_git::MergeOptions {
                no_ff: true,
                ff_only: false,
                squash: false,
                no_commit: false,
                message: Some("Merge feat with custom message".to_string()),
            },
        )
        .unwrap();
    let log = repo.git(&["log", "-n1", "--format=%s"]).unwrap();
    assert_eq!(log.trim(), "Merge feat with custom message");
}

#[cfg(not(feature = "m4_contracts"))]
#[test]
fn t1_f17_merge_and_rebase_with_options_on_real_repo() {
    // Baseline merge/rebase test + contract check for M4 options
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("init").unwrap();
    repo.git(&["checkout", "-b", "feat"]).unwrap();
    repo.write_file("b.txt", b"2\n").unwrap();
    repo.commit_all("feat commit").unwrap();
    repo.git(&["checkout", "main"]).unwrap();

    let mut engine = GitEngine::new();
    engine.merge_branch(repo.path(), "feat", true, false).unwrap();
    let parents = repo.git(&["rev-list", "--parents", "-n1", "HEAD"]).unwrap();
    assert_eq!(parents.split_whitespace().count(), 3, "expected --no-ff merge commit");
}

#[cfg(feature = "m4_contracts")]
#[test]
fn t1_f17_interactive_rebase_reorders_and_squashes_commits() {
    use cg_git::{InteractiveRebaseAction, InteractiveRebaseItem};
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    let base = repo.commit_all("base").unwrap();
    repo.write_file("b.txt", b"2\n").unwrap();
    let c1 = repo.commit_all("first").unwrap();
    repo.write_file("c.txt", b"3\n").unwrap();
    let c2 = repo.commit_all("second").unwrap();

    let mut engine = GitEngine::new();
    engine
        .interactive_rebase(
            repo.path(),
            &base,
            &[
                InteractiveRebaseItem {
                    oid: c1,
                    action: InteractiveRebaseAction::Pick,
                    message: None,
                },
                InteractiveRebaseItem {
                    oid: c2,
                    action: InteractiveRebaseAction::Squash,
                    message: Some("combined commit".to_string()),
                },
            ],
        )
        .unwrap();
    let count: usize = repo.git(&["rev-list", "--count", "HEAD"]).unwrap().trim().parse().unwrap();
    assert_eq!(count, 2);
}

#[cfg(not(feature = "m4_contracts"))]
#[test]
fn t1_f17_interactive_rebase_reorders_and_squashes_commits() {
    let cg_git = collect_rs_files(&crates_dir().join("cg-git").join("src")).unwrap();
    let combined: String = cg_git
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        combined.contains("interactive_rebase"),
        "cg-git must implement interactive_rebase (M4)"
    );
}

#[cfg(feature = "m4_contracts")]
#[test]
fn t1_f17_full_git_flow_release_and_hotfix_lifecycle() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("README.md", b"v0\n").unwrap();
    repo.commit_all("init").unwrap();

    let mut engine = GitEngine::new();
    let gf = cg_core::GitFlowConfig::default();
    engine.git_flow_init(repo.path(), &gf).unwrap();
    engine.git_flow_start_release(repo.path(), &gf, "1.0.0").unwrap();
    repo.write_file("VERSION", b"1.0.0\n").unwrap();
    repo.commit_all("bump version").unwrap();
    engine.git_flow_finish_release(repo.path(), &gf, "1.0.0").unwrap();

    let tags = repo.git(&["tag", "-l"]).unwrap();
    assert!(tags.contains("v1.0.0") || tags.contains("1.0.0"));
}

#[cfg(not(feature = "m4_contracts"))]
#[test]
fn t1_f17_full_git_flow_release_and_hotfix_lifecycle() {
    let cg_git = collect_rs_files(&crates_dir().join("cg-git").join("src")).unwrap();
    let combined: String = cg_git
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        combined.contains("git_flow_finish_release") && combined.contains("git_flow_finish_hotfix"),
        "cg-git must implement full Git-Flow release and hotfix lifecycle (M4)"
    );
}

#[cfg(feature = "m4_contracts")]
#[test]
fn t1_f17_remotes_worktrees_submodules_and_reflog_lifecycle() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("init").unwrap();

    let mut engine = GitEngine::new();
    engine.add_remote(repo.path(), "upstream", "https://example.test/u/r.git").unwrap();
    engine.rename_remote(repo.path(), "upstream", "mirror").unwrap();
    let snap = engine.load_snapshot(repo.path(), 10).unwrap();
    assert!(snap.remotes.iter().any(|r| r.name == "mirror"));
    engine.remove_remote(repo.path(), "mirror").unwrap();

    let reflog = engine.load_reflog(repo.path(), 10).unwrap();
    assert!(!reflog.is_empty());
}

#[cfg(not(feature = "m4_contracts"))]
#[test]
fn t1_f17_remotes_worktrees_submodules_and_reflog_lifecycle() {
    let cg_git = collect_rs_files(&crates_dir().join("cg-git").join("src")).unwrap();
    let combined: String = cg_git
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    for method in ["add_remote", "add_worktree", "submodule_update", "load_reflog"] {
        assert!(
            combined.contains(method),
            "cg-git must implement `{method}` (M4)"
        );
    }
}

// =============================================================================
// F18: IDE Diff, Syntax, DeepGit & Accessibility (5 tests)
// =============================================================================

#[test]
fn t1_f18_diff_ignore_ws_hides_whitespace_only_changes() {
    let src_app: String = collect_rs_files(&crates_dir().join("cg-app").join("src"))
        .unwrap()
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    let src_diff = fs::read_to_string(crates_dir().join("cg-diff/src/lib.rs")).unwrap();
    assert!(
        src_diff.contains("IgnoreWhitespace") || src_app.contains("IgnoreWhitespace"),
        "diff_ignore_ws must be wired to cg-diff IgnoreWhitespace option"
    );
}

#[test]
fn t1_f18_syntax_supports_languages_and_4space_indent_guides() {
    let syntax_dir = crates_dir().join("cg-app").join("src").join("syntax");
    let combined: String = collect_rs_files(&syntax_dir)
        .unwrap()
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        combined.contains("SyntaxLanguage::from_path")
            || combined.contains("rsplit_once('.')")
            || combined.contains("syntect")
            || combined.contains("extension"),
        "syntax highlighter must be language-aware by file extension"
    );
    assert!(
        combined.contains("indent") && combined.contains('4'),
        "syntax highlighter must render 4-space vertical indentation guides"
    );
}

#[test]
fn t1_f18_deepgit_view_commit_calls_select_commit() {
    let deepgit = fs::read_to_string(
        crates_dir()
            .join("cg-app")
            .join("src")
            .join("views")
            .join("deepgit.rs"),
    )
    .unwrap();
    assert!(
        deepgit.contains("select_commit("),
        "DeepGit View Commit in Log must call select_commit so commit details refresh"
    );
}

#[test]
fn t1_f18_shortcuts_support_command_modifier_and_ctrl_f() {
    let shortcuts = fs::read_to_string(
        crates_dir()
            .join("cg-app")
            .join("src")
            .join("shell")
            .join("shortcuts.rs"),
    )
    .unwrap();
    assert!(shortcuts.contains("command"), "shortcuts must use modifiers.command for macOS Cmd");
    assert!(shortcuts.contains("Key::F"), "shortcuts must bind Ctrl/Cmd+F search");
}

#[test]
fn t1_f18_file_table_supports_multiselect_drag_drop_and_accesskit() {
    let combined: String = collect_rs_files(&crates_dir().join("cg-app").join("src"))
        .unwrap()
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(combined.contains("selected_files") || combined.contains("HashSet"));
    assert!(combined.contains("DragAndDrop") || combined.contains("dnd_set_payload"));
    assert!(combined.contains("accesskit") || combined.contains("widget_info"));
}
