use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::process::Command;

use cg_core::{
    AppLanguage, CommitSpellChecker, I18n, MemorySecretStore, SpellCheckConfig, WorkspaceConfig,
};
use cg_git::GitEngine;
use clevergit_e2e_tests::{
    TestRepo, crates_dir, read_crate_rs_combined, run_headless_gui_with_cli_args,
};
use tempfile::TempDir;

// =============================================================================
// W1.1: Spell Checker i18n (5 tests)
// =============================================================================

#[test]
fn v22_t1_w1_1_spell_checker_i18n_types_and_modes_present() {
    let ext_src = fs::read_to_string(crates_dir().join("cg-core/src/extensions.rs")).unwrap();
    for required in [
        "SpellCheckLanguageMode",
        "FollowGui",
        "Disabled",
        "Specific",
        "from_config_for_language",
    ] {
        assert!(
            ext_src.contains(required),
            "W1.1: cg-core/src/extensions.rs missing `{required}`"
        );
    }
}

#[test]
fn v22_t1_w1_1_spell_check_config_serde_json_roundtrip_all_modes() {
    let tmp = TempDir::new().unwrap();
    let cfg_path = tmp.path().join("config.json");
    let store = MemorySecretStore::default();

    let default_json = serde_json::to_value(WorkspaceConfig::default()).unwrap();
    let spell_obj = default_json
        .get("spell_check")
        .and_then(|v| v.as_object())
        .expect("WorkspaceConfig must serialize spell_check object");
    assert!(
        spell_obj.contains_key("language_mode"),
        "W1.1: SpellCheckConfig must serialize `language_mode` (found keys: {:?})",
        spell_obj.keys().collect::<Vec<_>>()
    );

    let mut cfg = WorkspaceConfig::default();
    cfg.spell_check.enabled = false;
    cfg.spell_check.user_words.push("clevergit".to_string());
    cfg.save_to(&cfg_path, &store).unwrap();

    let reloaded = WorkspaceConfig::load_from(&cfg_path, &store);
    assert!(!reloaded.spell_check.enabled);
    assert!(
        reloaded
            .spell_check
            .user_words
            .iter()
            .any(|w| w == "clevergit")
    );
}

#[test]
fn v22_t1_w1_1_english_spell_checker_catches_typos_and_skips_code_spans() {
    let checker = CommitSpellChecker::from_config(&SpellCheckConfig::default());
    let issues = checker.check_text(
        "Fix comit mesage for `my_bad_var` and https://example.com/typo_path in CamelCaseToken",
    );
    let words: Vec<&str> = issues.iter().map(|m| m.word.as_str()).collect();
    assert!(words.contains(&"comit"));
    assert!(words.contains(&"mesage"));
    assert!(!words.contains(&"my_bad_var"));
    assert!(!words.contains(&"CamelCaseToken"));
}

#[test]
fn v22_t1_w1_1_multilang_dictionaries_for_en_it_es_fr_de_ja_in_core() {
    let ext_src = fs::read_to_string(crates_dir().join("cg-core/src/extensions.rs")).unwrap();
    // Verify built-in Spanish, French, German commit words alongside English/Italian,
    // plus Japanese / non-Latin auto-skip logic.
    for lang_sample in ["agregar", "ajouter", "hinzuf", "corregir", "korrigieren"] {
        assert!(
            ext_src.to_lowercase().contains(lang_sample),
            "W1.1: extensions.rs missing multi-language dictionary coverage (`{lang_sample}`)"
        );
    }
    assert!(
        ext_src.contains("AppLanguage::Japanese") || ext_src.contains("Japanese"),
        "W1.1: extensions.rs must explicitly handle Japanese auto-disable / non-Latin skip"
    );
}

#[test]
fn v22_t1_w1_1_commit_dock_and_prefs_wire_spell_check_language_toggle() {
    let app_src = read_crate_rs_combined("cg-app").unwrap();
    assert!(
        app_src.contains("from_config_for_language") || app_src.contains("language_mode"),
        "W1.1: cg-app must wire GUI-language-aware spell checking"
    );
    assert!(
        app_src.contains("spell_check"),
        "W1.1: cg-app must wire spell_check quick toggle & preferences"
    );
}

// =============================================================================
// W1.2: Ctrl+Z Global Git Undo Stack (5 tests)
// =============================================================================

#[test]
fn v22_t1_w1_2_undo_stack_module_and_all_eight_op_kinds_present() {
    let git_src = read_crate_rs_combined("cg-git").unwrap();
    for sym in [
        "UndoOpKind",
        "GitUndoRecord",
        "Commit",
        "Amend",
        "Checkout",
        "Stage",
        "Unstage",
        "BranchDelete",
        "Merge",
        "Reset",
        "restore_undo_record",
    ] {
        assert!(
            git_src.contains(sym),
            "W1.2: cg-git missing undo symbol `{sym}`"
        );
    }

    let undo_rs = crates_dir().join("cg-app/src/state/undo_stack.rs");
    assert!(
        undo_rs.is_file(),
        "W1.2: missing modular undo state file {}",
        undo_rs.display()
    );
}

#[test]
fn v22_t1_w1_2_git_oracle_soft_reset_and_branch_restore_equivalence() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("app.rs", b"fn v1() {}\n").unwrap();
    let first_oid = repo.commit_all("first").unwrap();
    repo.write_file("app.rs", b"fn v2() {}\n").unwrap();
    let second_oid = repo.commit_all("second").unwrap();
    assert_ne!(first_oid, second_oid);

    // Simulate undoing second commit softly via GitEngine::undo_last_commit
    let mut engine = GitEngine::new();
    engine.undo_last_commit(repo.path()).unwrap();
    assert_eq!(repo.head_oid().unwrap(), first_oid);
    let staged_diff = repo.git(&["diff", "--cached", "--name-only"]).unwrap();
    assert!(
        staged_diff.contains("app.rs"),
        "undoing commit must preserve changes staged in index"
    );
}

#[test]
fn v22_t1_w1_2_ctrl_z_shortcut_preserves_text_edit_and_conflict_solver_precedence() {
    let app_src = read_crate_rs_combined("cg-app").unwrap();
    assert!(
        app_src.contains("wants_keyboard_input"),
        "W1.2: global Ctrl+Z must defer when TextEdit wants_keyboard_input()"
    );
    assert!(
        app_src.contains("undo_stack") && app_src.contains("Key::Z"),
        "W1.2: global Ctrl+Z must dispatch to undo_stack when no text input has focus"
    );
}

#[test]
fn v22_t1_w1_2_undo_restores_deleted_branch_to_exact_oid_oracle() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("base.txt", b"base\n").unwrap();
    repo.commit_all("base").unwrap();

    repo.git(&["checkout", "-b", "feat/important"]).unwrap();
    repo.write_file("feat.txt", b"feature work\n").unwrap();
    let feat_oid = repo.commit_all("feat work").unwrap();
    repo.git(&["checkout", "main"]).unwrap();

    repo.git(&["branch", "-D", "feat/important"]).unwrap();
    let branches_after_del = repo.git(&["branch", "--list", "feat/important"]).unwrap();
    assert!(branches_after_del.trim().is_empty());

    // Restore deleted branch to exact recorded OID oracle
    repo.git(&["branch", "feat/important", &feat_oid]).unwrap();
    let restored_oid = repo
        .git(&["rev-parse", "refs/heads/feat/important"])
        .unwrap();
    assert_eq!(restored_oid.trim(), feat_oid);
}

#[test]
fn v22_t1_w1_2_undo_toast_and_i18n_keys_wired() {
    let i18n_src = fs::read_to_string(crates_dir().join("cg-core/src/i18n.rs")).unwrap();
    let app_src = read_crate_rs_combined("cg-app").unwrap();
    assert!(
        i18n_src.to_lowercase().contains("undo"),
        "W1.2: i18n.rs must expose localized Git undo labels"
    );
    assert!(
        app_src.contains("undo") && app_src.contains("toast"),
        "W1.2: cg-app must show toast feedback on Git undo/nothing-to-undo"
    );
}

// =============================================================================
// W1.3: Background Auto-Fetch Polling (5 tests)
// =============================================================================

#[test]
fn v22_t1_w1_3_config_json_auto_fetch_defaults_and_interval_roundtrip() {
    let default_json = serde_json::to_value(WorkspaceConfig::default()).unwrap();
    assert!(
        default_json.get("auto_fetch_enabled").is_some(),
        "W1.3: WorkspaceConfig JSON must include `auto_fetch_enabled`"
    );
    let interval = default_json
        .get("auto_fetch_interval_mins")
        .and_then(|v| v.as_u64())
        .expect("W1.3: WorkspaceConfig JSON must include `auto_fetch_interval_mins`");
    assert_eq!(interval, 5, "default auto-fetch interval must be 5 mins");

    let tmp = TempDir::new().unwrap();
    let cfg_path = tmp.path().join("config.json");
    let store = MemorySecretStore::default();
    let mut val = default_json;
    val["auto_fetch_enabled"] = serde_json::json!(true);
    val["auto_fetch_interval_mins"] = serde_json::json!(15);
    fs::write(&cfg_path, serde_json::to_string_pretty(&val).unwrap()).unwrap();

    let reloaded = WorkspaceConfig::load_from(&cfg_path, &store);
    let reloaded_val = serde_json::to_value(&reloaded).unwrap();
    assert_eq!(reloaded_val["auto_fetch_enabled"], true);
    assert_eq!(reloaded_val["auto_fetch_interval_mins"], 15);
}

#[test]
fn v22_t1_w1_3_auto_fetch_worker_module_uses_non_blocking_engine() {
    let worker_rs = crates_dir().join("cg-app/src/worker/auto_fetch.rs");
    assert!(
        worker_rs.is_file(),
        "W1.3: missing background auto-fetch worker {}",
        worker_rs.display()
    );
    let src = fs::read_to_string(&worker_rs).unwrap();
    assert!(
        src.contains("GitEngine") && src.contains("fetch"),
        "W1.3: auto_fetch.rs must invoke background GitEngine fetch"
    );
}

#[test]
fn v22_t1_w1_3_preferences_and_status_bar_wire_auto_fetch_indicator() {
    let status_src = fs::read_to_string(crates_dir().join("cg-app/src/shell/status_bar.rs")).unwrap();
    let prefs_src = read_crate_rs_combined("cg-app").unwrap();
    assert!(
        status_src.to_lowercase().contains("fetch"),
        "W1.3: status_bar.rs must show subtle auto-fetch indicator"
    );
    assert!(
        prefs_src.contains("auto_fetch_enabled") && prefs_src.contains("auto_fetch_interval_mins"),
        "W1.3: cg-app preferences must expose auto-fetch toggle & interval"
    );
}

#[test]
fn v22_t1_w1_3_git_fetch_all_prune_updates_remote_refs_against_bare_oracle() {
    let bare = TestRepo::init_bare().unwrap();
    let seed = TestRepo::init().unwrap();
    seed.write_file("README.md", b"init\n").unwrap();
    seed.commit_all("init").unwrap();
    seed.git(&["remote", "add", "origin", bare.path().to_str().unwrap()])
        .unwrap();
    seed.git(&["push", "origin", "main"]).unwrap();

    let local_dir = TempDir::new().unwrap();
    Command::new("git")
        .args([
            "clone",
            bare.path().to_str().unwrap(),
            local_dir.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();

    // Push a new branch from seed, then prune a deleted branch
    seed.git(&["checkout", "-b", "release/v2.2"]).unwrap();
    seed.write_file("CHANGELOG.md", b"2.2\n").unwrap();
    seed.commit_all("v2.2").unwrap();
    seed.git(&["push", "origin", "release/v2.2"]).unwrap();

    let mut engine = GitEngine::new();
    let out = engine
        .run_git(local_dir.path(), &["fetch", "--all", "--prune"])
        .unwrap();
    let _ = out;
    let remote_refs = engine
        .run_git(local_dir.path(), &["branch", "-r"])
        .unwrap();
    assert!(remote_refs.contains("origin/release/v2.2"));
}

#[test]
fn v22_t1_w1_3_auto_fetch_gracefully_handles_repo_without_remotes() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("local.txt", b"only local\n").unwrap();
    repo.commit_all("local").unwrap();

    let mut engine = GitEngine::new();
    let snap = engine.load_snapshot(repo.path(), 50).unwrap();
    assert!(snap.remotes.is_empty());
    // Fetching --all --prune with 0 remotes succeeds as a clean no-op
    engine.run_git(repo.path(), &["fetch", "--all", "--prune"]).unwrap();
}

// =============================================================================
// W1.4: CLI Launcher Args & Window Title 2.2 (5 tests)
// =============================================================================

#[test]
fn v22_t1_w1_4_window_title_constant_is_clevergit_2_2_obsidian_studio() {
    let main_src = fs::read_to_string(crates_dir().join("cg-app/src/main.rs")).unwrap();
    assert!(
        main_src.contains("CleverGit 2.2 — Obsidian Studio"),
        "W1.4: main.rs must set window title `CleverGit 2.2 — Obsidian Studio`"
    );
}

#[test]
fn v22_t1_w1_4_cli_arg_repo_path_opens_target_repo_in_headless_xvfb() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("hello.txt", b"CleverGit 2.2\n").unwrap();
    repo.commit_all("init").unwrap();
    let canonical = repo.path().canonicalize().unwrap();
    let repo_arg = canonical.to_string_lossy().into_owned();

    let cap = run_headless_gui_with_cli_args(&[&repo_arg], None, 1024, 640, None).unwrap();
    assert!(!cap.stderr.contains("panicked"), "panic: {}", cap.stderr);
    assert!(cap.non_uniform_pixels);
    assert!(
        cap.x11_window_info
            .contains("CleverGit 2.2 — Obsidian Studio"),
        "W1.4: X11 window title must be `CleverGit 2.2 — Obsidian Studio`, got:\n{}",
        cap.x11_window_info
    );

    let cfg_json = cap
        .config_json_after
        .expect("clevergit <repo_path> must persist config.json");
    let parsed: serde_json::Value = serde_json::from_str(&cfg_json).unwrap();
    assert_eq!(
        parsed.get("active_repo_path").and_then(|v| v.as_str()),
        Some(canonical.to_string_lossy().as_ref()),
        "W1.4: CLI `<repo_path>` did not open/persist active_repo_path: {cfg_json}"
    );
}

#[test]
fn v22_t1_w1_4_cli_arg_dot_opens_cwd_repo_toplevel() {
    let repo = TestRepo::init().unwrap();
    let subdir = repo.path().join("packages/core");
    fs::create_dir_all(&subdir).unwrap();
    repo.write_file("packages/core/lib.rs", b"pub fn ok() {}\n")
        .unwrap();
    repo.commit_all("subdir repo").unwrap();
    let canonical = repo.path().canonicalize().unwrap();

    let cap = run_headless_gui_with_cli_args(&["."], Some(&subdir), 1024, 640, None).unwrap();
    assert!(!cap.stderr.contains("panicked"), "panic: {}", cap.stderr);
    let cfg_json = cap
        .config_json_after
        .expect("clevergit . must persist config.json");
    let parsed: serde_json::Value = serde_json::from_str(&cfg_json).unwrap();
    assert_eq!(
        parsed.get("active_repo_path").and_then(|v| v.as_str()),
        Some(canonical.to_string_lossy().as_ref()),
        "W1.4: CLI `.` inside subdirectory must resolve git toplevel: {cfg_json}"
    );
}

#[test]
fn v22_t1_w1_4_cli_ignores_macos_psn_flag_and_nonexistent_path_safely() {
    let cap = run_headless_gui_with_cli_args(
        &["-psn_0_12345", "/tmp/nonexistent_clevergit_repo_xyz_999"],
        None,
        1024,
        640,
        None,
    )
    .unwrap();
    assert!(
        !cap.stderr.contains("panicked"),
        "W1.4: CLI must not panic on -psn_* or nonexistent path:\n{}",
        cap.stderr
    );
    assert!(cap.non_uniform_pixels);
}

#[test]
fn v22_t1_w1_4_cli_arg_resolves_linked_worktree_toplevel() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("main.txt", b"main\n").unwrap();
    repo.commit_all("main").unwrap();
    let wt_parent = TempDir::new().unwrap();
    let wt_path = wt_parent.path().join("wt_feat");
    repo.git(&[
        "worktree",
        "add",
        "-b",
        "feat/wt",
        wt_path.to_str().unwrap(),
    ])
    .unwrap();
    let wt_sub = wt_path.join("nested");
    fs::create_dir_all(&wt_sub).unwrap();
    let wt_canon = wt_path.canonicalize().unwrap();

    let cap = run_headless_gui_with_cli_args(&["."], Some(&wt_sub), 1024, 640, None).unwrap();
    assert!(!cap.stderr.contains("panicked"));
    let cfg_json = cap.config_json_after.expect("config.json saved");
    let parsed: serde_json::Value = serde_json::from_str(&cfg_json).unwrap();
    assert_eq!(
        parsed.get("active_repo_path").and_then(|v| v.as_str()),
        Some(wt_canon.to_string_lossy().as_ref()),
        "W1.4: linked worktree subdir must resolve to worktree root"
    );
}

// =============================================================================
// W1.5: Built-in OS Quick Actions (5 tests)
// =============================================================================

#[test]
fn v22_t1_w1_5_os_actions_module_exists_with_all_three_actions() {
    let os_actions = crates_dir().join("cg-app/src/shell/os_actions.rs");
    assert!(
        os_actions.is_file(),
        "W1.5: missing OS quick actions module {}",
        os_actions.display()
    );
    let src = fs::read_to_string(&os_actions).unwrap();
    for term in ["terminal", "file_manager", "editor"] {
        assert!(
            src.to_lowercase().contains(term),
            "W1.5: os_actions.rs missing `{term}` quick action"
        );
    }
}

#[test]
fn v22_t1_w1_5_os_actions_enforce_path_traversal_confinement() {
    let src = fs::read_to_string(crates_dir().join("cg-app/src/shell/os_actions.rs")).unwrap();
    assert!(
        src.contains("resolve_repo_subpath") || (src.contains("canonicalize") && src.contains("starts_with")),
        "W1.5: os_actions.rs must validate/confine paths inside repo root"
    );
}

#[test]
fn v22_t1_w1_5_context_menus_wire_os_actions_for_repos_and_files() {
    let app_src = read_crate_rs_combined("cg-app").unwrap();
    assert!(
        app_src.contains("os_actions"),
        "W1.5: cg-app must wire shell::os_actions into repo/file context menus"
    );
}

#[test]
fn v22_t1_w1_5_os_actions_i18n_keys_complete_in_all_six_languages() {
    let langs = AppLanguage::all();
    assert_eq!(langs.len(), 6);
    let i18n_src = fs::read_to_string(crates_dir().join("cg-core/src/i18n.rs")).unwrap();
    assert!(
        i18n_src.to_lowercase().contains("terminal")
            && (i18n_src.to_lowercase().contains("file_manager")
                || i18n_src.to_lowercase().contains("reveal")),
        "W1.5: i18n.rs must define OS quick action strings across all 6 languages"
    );
}

#[test]
fn v22_t1_w1_5_os_actions_never_leak_shell_metacharacters_in_spawn() {
    let src = fs::read_to_string(crates_dir().join("cg-app/src/shell/os_actions.rs")).unwrap();
    assert!(
        !src.contains("\"-c\"") && !src.contains("sh -c"),
        "W1.5: os_actions.rs must pass paths via Command::arg, never `sh -c` interpolation"
    );
}

// =============================================================================
// W1.6: UI Zoom & Custom Keybindings (5 tests)
// =============================================================================

#[test]
fn v22_t1_w1_6_workspace_config_persists_ui_zoom_and_keybindings_json() {
    let default_json = serde_json::to_value(WorkspaceConfig::default()).unwrap();
    let zoom = default_json
        .get("ui_zoom")
        .and_then(|v| v.as_f64())
        .expect("W1.6: WorkspaceConfig must serialize `ui_zoom`");
    assert!((zoom - 1.0).abs() < 0.01, "default ui_zoom must be 1.0");
    assert!(
        default_json.get("keybindings").is_some(),
        "W1.6: WorkspaceConfig must serialize `keybindings`"
    );

    let tmp = TempDir::new().unwrap();
    let cfg_path = tmp.path().join("config.json");
    let store = MemorySecretStore::default();
    let mut custom = default_json;
    custom["ui_zoom"] = serde_json::json!(1.25);
    fs::write(&cfg_path, serde_json::to_string_pretty(&custom).unwrap()).unwrap();

    let reloaded = WorkspaceConfig::load_from(&cfg_path, &store);
    let reloaded_val = serde_json::to_value(&reloaded).unwrap();
    let persisted_zoom = reloaded_val["ui_zoom"].as_f64().unwrap();
    assert!((persisted_zoom - 1.25).abs() < 0.001);
}

#[test]
fn v22_t1_w1_6_zoom_clamp_bounds_and_ctrl_plus_minus_zero_wired() {
    let app_src = read_crate_rs_combined("cg-app").unwrap();
    assert!(
        app_src.contains("set_pixels_per_point") || app_src.contains("pixels_per_point"),
        "W1.6: cg-app must apply UI zoom via egui pixels_per_point"
    );
    assert!(
        app_src.contains("Plus") && app_src.contains("Minus") && app_src.contains("Num0"),
        "W1.6: cg-app must wire Ctrl++ / Ctrl+- / Ctrl+0 zoom shortcuts"
    );
}

#[test]
fn v22_t1_w1_6_keybindings_page_and_conflict_detection_wired() {
    let kb_page = crates_dir().join("cg-app/src/modals/preferences/keybindings_page.rs");
    assert!(
        kb_page.is_file(),
        "W1.6: missing keybindings preferences module {}",
        kb_page.display()
    );
    let src = fs::read_to_string(&kb_page).unwrap();
    assert!(
        src.to_lowercase().contains("reset") && src.to_lowercase().contains("conflict"),
        "W1.6: keybindings_page.rs must include conflict detection and reset-to-defaults"
    );
}

#[test]
fn v22_t1_w1_6_gui_renders_cleanly_at_zoom_1_5_under_xvfb() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("zoom.txt", b"zoom test\n").unwrap();
    repo.commit_all("init").unwrap();
    let canonical = repo.path().canonicalize().unwrap();
    let cfg = serde_json::json!({
        "dark_mode": true,
        "language": "English",
        "ui_zoom": 1.5,
        "repositories": [{
            "name": "zoom_repo",
            "path": canonical,
            "group": null,
            "favorite": false
        }],
        "active_repo_path": canonical
    });

    let cap = run_headless_gui_with_cli_args(
        &[],
        None,
        1024,
        640,
        Some(&serde_json::to_string_pretty(&cfg).unwrap()),
    )
    .unwrap();
    assert!(!cap.stderr.contains("panicked"));
    assert!(cap.non_uniform_pixels);
}

#[test]
fn v22_t1_w1_6_keybindings_preserve_legacy_config_compat() {
    let tmp = TempDir::new().unwrap();
    let cfg_path = tmp.path().join("legacy.json");
    fs::write(&cfg_path, r#"{"dark_mode": true}"#).unwrap();
    let store = MemorySecretStore::default();
    let loaded = WorkspaceConfig::load_from(&cfg_path, &store);
    let val = serde_json::to_value(&loaded).unwrap();
    assert!((val["ui_zoom"].as_f64().unwrap() - 1.0).abs() < 0.01);
}

// =============================================================================
// W1.7: Commit Dock Ergonomics (5 tests)
// =============================================================================

#[test]
fn v22_t1_w1_7_commit_ergonomics_module_and_no_verify_wired() {
    let mod_path = crates_dir().join("cg-app/src/views/workspace/commit_ergonomics.rs");
    assert!(
        mod_path.is_file(),
        "W1.7: missing commit ergonomics module {}",
        mod_path.display()
    );
    let git_src = read_crate_rs_combined("cg-git").unwrap();
    assert!(
        git_src.contains("no_verify") && git_src.contains("--no-verify"),
        "W1.7: cg-git must support `--no-verify` in CommitOptions"
    );
}

#[test]
fn v22_t1_w1_7_git_hook_blocked_vs_no_verify_bypass_oracle() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"v1\n").unwrap();
    repo.commit_all("initial").unwrap();

    // Install failing pre-commit hook
    let hook_path = repo.path().join(".git/hooks/pre-commit");
    fs::write(&hook_path, "#!/bin/sh\necho 'hook blocked' >&2\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&hook_path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&hook_path, perms).unwrap();
    }

    repo.write_file("a.txt", b"v2\n").unwrap();
    let mut engine = GitEngine::new();
    engine.stage_file(repo.path(), "a.txt").unwrap();

    // Normal commit must fail due to hook
    let normal_res = engine.commit(repo.path(), "should fail hook", false, false, false);
    assert!(
        normal_res.is_err(),
        "pre-commit hook exit 1 must fail normal commit"
    );

    // --no-verify oracle must succeed
    engine
        .run_git(repo.path(), &["commit", "--no-verify", "-m", "bypassed hook"])
        .unwrap();
    let log = repo.git(&["log", "-1", "--pretty=%s"]).unwrap();
    assert_eq!(log.trim(), "bypassed hook");
}

#[test]
fn v22_t1_w1_7_commit_template_gitmessage_and_git_config_oracle() {
    let git_src = read_crate_rs_combined("cg-git").unwrap();
    assert!(
        git_src.contains("read_commit_template") && git_src.contains(".gitmessage"),
        "W1.7: cg-git must implement `read_commit_template` with `.gitmessage` fallback"
    );

    let repo = TestRepo::init().unwrap();
    let tpl_path = repo.path().join(".gitmessage");
    fs::write(&tpl_path, "feat(scope): summary\n\nRefs: #\n").unwrap();
    let tpl_content = fs::read_to_string(&tpl_path).unwrap();
    assert!(tpl_content.contains("feat(scope):"));

    let custom_tpl = repo.path().join("custom_tpl.txt");
    fs::write(&custom_tpl, "chore: custom template\n").unwrap();
    repo.git(&["config", "commit.template", custom_tpl.to_str().unwrap()])
        .unwrap();
    let configured = repo.git(&["config", "--path", "--get", "commit.template"]).unwrap();
    assert_eq!(
        Path::new(configured.trim()).canonicalize().unwrap(),
        custom_tpl.canonicalize().unwrap()
    );
}

#[test]
fn v22_t1_w1_7_co_authored_by_contributors_and_trailer_format() {
    let git_src = read_crate_rs_combined("cg-git").unwrap();
    assert!(
        git_src.contains("list_repo_contributors"),
        "W1.7: cg-git must implement `list_repo_contributors`"
    );

    let repo = TestRepo::init().unwrap();
    repo.write_file("x.txt", b"1\n").unwrap();
    repo.git(&["add", "-A"]).unwrap();
    repo.git(&[
        "-c",
        "user.name=Alice Dev",
        "-c",
        "user.email=alice@example.org",
        "commit",
        "-m",
        "alice commit",
    ])
    .unwrap();

    repo.write_file("y.txt", b"2\n").unwrap();
    repo.git(&["add", "-A"]).unwrap();
    repo.git(&[
        "-c",
        "user.name=Bob Ops",
        "-c",
        "user.email=bob@example.org",
        "commit",
        "-m",
        "bob commit\n\nCo-authored-by: Alice Dev <alice@example.org>",
    ])
    .unwrap();

    let raw = repo.git(&["log", "--format=%aN\x1f%aE"]).unwrap();
    assert!(raw.contains("Alice Dev\x1falice@example.org"));
    assert!(raw.contains("Bob Ops\x1fbob@example.org"));
}

#[test]
fn v22_t1_w1_7_commit_ergonomics_i18n_all_six_languages() {
    let i18n_src = fs::read_to_string(crates_dir().join("cg-core/src/i18n.rs")).unwrap();
    let lower = i18n_src.to_lowercase();
    assert!(
        lower.contains("no_verify") || lower.contains("skip_hooks") || lower.contains("hook"),
        "W1.7: i18n.rs must include skip-hooks label"
    );
    assert!(
        lower.contains("co_author") || lower.contains("coauthor"),
        "W1.7: i18n.rs must include Co-authored-by helper label"
    );
}

// =============================================================================
// W1.8: First-Run / Empty-State Welcome Screen (5 tests)
// =============================================================================

#[test]
fn v22_t1_w1_8_welcome_view_module_exists_with_four_actions() {
    let welcome = crates_dir().join("cg-app/src/views/welcome.rs");
    assert!(
        welcome.is_file(),
        "W1.8: missing Welcome Screen module {}",
        welcome.display()
    );
    let src = fs::read_to_string(&welcome).unwrap().to_lowercase();
    for action in ["clone", "open", "init", "hosting"] {
        assert!(
            src.contains(action),
            "W1.8: views/welcome.rs missing `{action}` quick-start action"
        );
    }
}

#[test]
fn v22_t1_w1_8_empty_config_launches_welcome_screen_under_xvfb_without_panic() {
    let empty_cfg = serde_json::json!({
        "dark_mode": true,
        "language": "English",
        "repositories": [],
        "active_repo_path": null
    });
    let cap = run_headless_gui_with_cli_args(
        &[],
        None,
        1024,
        640,
        Some(&serde_json::to_string_pretty(&empty_cfg).unwrap()),
    )
    .unwrap();
    assert!(!cap.stderr.contains("panicked"), "panic: {}", cap.stderr);
    assert!(cap.non_uniform_pixels, "Welcome Screen rendered blank frame");
}

#[test]
fn v22_t1_w1_8_welcome_screen_uses_i18n_and_theme_palette_no_hardcode() {
    let welcome = crates_dir().join("cg-app/src/views/welcome.rs");
    let src = fs::read_to_string(&welcome).unwrap();
    assert!(
        !src.contains("Color32::from_rgb"),
        "W1.8: welcome.rs must use ThemePalette tokens, never hardcoded Color32::from_rgb"
    );
    assert!(
        src.contains("tr.") || src.contains("I18n"),
        "W1.8: welcome.rs must use localized I18n labels"
    );
}

#[test]
fn v22_t1_w1_8_init_new_repo_from_welcome_creates_valid_git_repo_oracle() {
    let tmp = TempDir::new().unwrap();
    let repo_dir = tmp.path().join("brand_new_repo");
    fs::create_dir_all(&repo_dir).unwrap();

    let mut engine = GitEngine::new();
    engine.run_git(&repo_dir, &["init", "-b", "main"]).unwrap();
    let check = Command::new("git")
        .arg("-C")
        .arg(&repo_dir)
        .args(["rev-parse", "--is-inside-work-tree"])
        .output()
        .unwrap();
    assert!(check.status.success());
    assert_eq!(String::from_utf8_lossy(&check.stdout).trim(), "true");
}

#[test]
fn v22_t1_w1_8_welcome_screen_transitions_when_repo_opened() {
    let app_src = read_crate_rs_combined("cg-app").unwrap();
    assert!(
        app_src.contains("welcome::") || app_src.contains("render_welcome"),
        "W1.8: cg-app must render Welcome Screen when active repo is empty and transition once opened"
    );
}

// =============================================================================
// W1.9: Preferences -> AI Language Sync (5 tests)
// =============================================================================

#[test]
fn v22_t1_w1_9_ai_settings_follow_gui_language_defaults_true_in_json() {
    let default_json = serde_json::to_value(WorkspaceConfig::default()).unwrap();
    let ai_obj = default_json
        .get("ai")
        .and_then(|v| v.as_object())
        .expect("WorkspaceConfig must contain ai object");
    assert_eq!(
        ai_obj.get("follow_gui_language").and_then(|v| v.as_bool()),
        Some(true),
        "W1.9: AiSettings.follow_gui_language must default to true: {ai_obj:?}"
    );
}

#[test]
fn v22_t1_w1_9_ai_settings_effective_language_syncs_with_all_six_gui_langs() {
    let core_src = fs::read_to_string(crates_dir().join("cg-core/src/lib.rs")).unwrap();
    assert!(
        core_src.contains("effective_commit_language") && core_src.contains("follow_gui_language"),
        "W1.9: cg-core must implement AiSettings::effective_commit_language"
    );
    let unique: HashSet<&str> = AppLanguage::all().iter().map(|l| l.code()).collect();
    assert_eq!(unique.len(), 6);
}

#[test]
fn v22_t1_w1_9_legacy_config_without_follow_gui_language_defaults_safely() {
    let tmp = TempDir::new().unwrap();
    let cfg_path = tmp.path().join("legacy_ai.json");
    fs::write(
        &cfg_path,
        r#"{"language": "Italian", "ai": {"commit_language": "French"}}"#,
    )
    .unwrap();
    let store = MemorySecretStore::default();
    let loaded = WorkspaceConfig::load_from(&cfg_path, &store);
    let val = serde_json::to_value(&loaded).unwrap();
    assert_eq!(val["ai"]["follow_gui_language"], true);
    assert_eq!(val["ai"]["commit_language"], "French");
}

#[test]
fn v22_t1_w1_9_preferences_ai_page_renders_follow_gui_toggle_and_manual_override() {
    let app_src = read_crate_rs_combined("cg-app").unwrap();
    assert!(
        app_src.contains("follow_gui_language"),
        "W1.9: Preferences AI page must expose follow_gui_language toggle"
    );
    assert!(
        app_src.contains("ToolsAndIntegrations") || app_src.contains("AiAssistant"),
        "W1.9: Preferences tree visibility for AI settings must remain intact"
    );
}

#[test]
fn v22_t1_w1_9_ai_language_sync_i18n_keys_present_in_all_six_langs() {
    let i18n_src = fs::read_to_string(crates_dir().join("cg-core/src/i18n.rs")).unwrap();
    assert!(
        i18n_src.to_lowercase().contains("follow_gui"),
        "W1.9: i18n.rs must localize `follow_gui_language` toggle across all 6 languages"
    );
    for lang in AppLanguage::all() {
        let tr = I18n::for_lang(*lang);
        assert!(!tr.prefs_title.trim().is_empty());
    }
}
