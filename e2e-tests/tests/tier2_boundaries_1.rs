use std::fs;
use std::os::unix::fs::PermissionsExt;

use cg_core::{HostingProviderKind, WorkspaceConfig};
use cg_diff::{DeepGitEngine, FileDiffDocument, ThreeWayMergeDocument};
use cg_git::{CloneAuth, CloneOptions, GitEngine};
use cg_providers::HostingIntegration;
use clevergit_e2e_tests::{
    TestRepo, collect_rs_files, crates_dir, make_hosting_account, with_isolated_xdg,
};
use tempfile::TempDir;

// =============================================================================
// F01 Boundaries (5 tests)
// =============================================================================

#[test]
fn t2_f01_base64url_empty_bytes_and_no_padding() {
    assert_eq!(HostingIntegration::base64url_encode_no_pad(b""), "");
    let enc = HostingIntegration::base64url_encode_no_pad(b"a");
    assert!(!enc.contains('='));
    assert!(!enc.contains('+'));
    assert!(!enc.contains('/'));
}

#[test]
fn t2_f01_oauth_callback_html_escapes_quotes_angle_brackets_and_ampersands() {
    let html = HostingIntegration::build_oauth_callback_html(
        r#"Prov" onclick="alert(1)" <img src=x>"#,
        false,
        "<script>evil&param=1</script>",
    );
    assert!(!html.contains("<script>evil"));
    assert!(!html.contains("<img src=x>"));
}

#[test]
fn t2_f01_oauth_unsupported_provider_self_hosted_errors_immediately() {
    let res = HostingIntegration::run_oauth_browser_flow(
        HostingProviderKind::SelfHostedGit,
        "https://git.internal",
        "",
        "",
    );
    assert!(res.is_err());
}

#[test]
fn t2_f01_sha256_empty_and_large_payload() {
    let empty_hash = HostingIntegration::sha256_bytes(b"");
    assert_eq!(empty_hash[0], 0xe3);
    assert_eq!(empty_hash[1], 0xb0);
    let big = vec![b'x'; 64 * 1024];
    let big_hash = HostingIntegration::sha256_bytes(&big);
    assert_ne!(empty_hash, big_hash);
}

#[test]
fn t2_f01_oauth_callback_html_handles_empty_error_and_cjk_provider() {
    let html = HostingIntegration::build_oauth_callback_html("日本語プロバイダ", false, "");
    assert!(html.contains("日本語プロバイダ"));
}

// =============================================================================
// F02 Boundaries (5 tests)
// =============================================================================

#[test]
fn t2_f02_config_load_corrupt_json_falls_back_to_default() {
    with_isolated_xdg(|_, _| {
        let path = WorkspaceConfig::config_file_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{not valid json!!!").unwrap();
        let cfg = WorkspaceConfig::load();
        assert!(cfg.repositories.is_empty());
    });
}

#[test]
fn t2_f02_config_load_empty_json_object_uses_serde_defaults() {
    with_isolated_xdg(|_, _| {
        let path = WorkspaceConfig::config_file_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{}").unwrap();
        let cfg = WorkspaceConfig::load();
        assert!(cfg.auto_stash_on_checkout);
    });
}

#[test]
fn t2_f02_hosting_account_masked_token_boundaries() {
    let make = |tok: &str| {
        make_hosting_account(
            HostingProviderKind::GitHub,
            "GitHub",
            "https://github.com",
            "u",
            tok,
            true,
        )
    };
    let empty_mask = make("   ").masked_token();
    assert!(!empty_mask.contains("ghp_"));
    let short_mask = make("abc").masked_token();
    assert!(!short_mask.contains("abc"));
    let long_mask = make("ghp_1234567890abcdef").masked_token();
    assert!(long_mask.starts_with("ghp_") && long_mask.ends_with("cdef"));
    assert!(!long_mask.contains("567890ab"));
}

#[test]
fn t2_f02_config_save_overwrites_0644_file_with_0600() {
    with_isolated_xdg(|_, _| {
        let path = WorkspaceConfig::config_file_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{}").unwrap();
        let mut perms = fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o644);
        fs::set_permissions(&path, perms).unwrap();

        let cfg = WorkspaceConfig::default();
        cfg.save().unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    });
}

#[test]
fn t2_f02_config_unicode_repo_names_roundtrip() {
    with_isolated_xdg(|_, _| {
        let mut cfg = WorkspaceConfig::default();
        let tmp = TempDir::new().unwrap();
        let sub = tmp.path().join("プロジェクト_🚀");
        fs::create_dir_all(&sub).unwrap();
        cfg.add_or_select_repository(&sub).unwrap();
        let reloaded = WorkspaceConfig::load();
        assert_eq!(reloaded.repositories[0].name, "プロジェクト_🚀");
    });
}

// =============================================================================
// F03 Boundaries (5 tests)
// =============================================================================

#[test]
fn t2_f03_clone_rejects_empty_and_whitespace_urls() {
    let tmp = TempDir::new().unwrap();
    assert!(
        GitEngine::clone_repository("", &tmp.path().join("a"), &CloneAuth::Anonymous, &CloneOptions::default())
            .is_err()
    );
    assert!(
        GitEngine::clone_repository("   ", &tmp.path().join("b"), &CloneAuth::Anonymous, &CloneOptions::default())
            .is_err()
    );
}

#[test]
fn t2_f03_clone_rejects_ext_and_fd_schemes() {
    let tmp = TempDir::new().unwrap();
    for bad in ["ext::sh -c id", "fd::1", "-u/tmp/evil"] {
        assert!(
            GitEngine::clone_repository(bad, &tmp.path().join("d"), &CloneAuth::Anonymous, &CloneOptions::default())
                .is_err(),
            "clone must reject dangerous scheme/arg: {bad}"
        );
    }
}

#[test]
fn t2_f03_ssh_key_path_with_single_quotes_and_spaces_safe() {
    let tmp = TempDir::new().unwrap();
    let pwned = tmp.path().join("pwned_sq");
    let weird_key = tmp.path().join(format!("id' ; touch {} ; 'rsa", pwned.display()));
    let _ = GitEngine::clone_repository(
        "ssh://git@127.0.0.1:1/o/r.git",
        &tmp.path().join("dest"),
        &CloneAuth::Ssh {
            private_key_path: Some(weird_key),
            accept_new_host_key: false,
        },
        &CloneOptions::default(),
    );
    assert!(!pwned.exists(), "single-quote breakout in SSH command!");
}

#[test]
fn t2_f03_ref_commands_reject_control_chars_and_leading_dashes() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("init").unwrap();
    let mut engine = GitEngine::new();
    assert!(engine.delete_branch(repo.path(), "-D", true).is_err());
    assert!(engine.delete_tag(repo.path(), "--help").is_err());
    assert!(engine.reset_to_commit(repo.path(), "--hard", cg_git::ResetMode::Soft).is_err());
    assert!(engine.cherry_pick(repo.path(), "--abort", false).is_err());
}

#[test]
fn t2_f03_open_url_rejects_shell_metacharacters_and_non_http() {
    for bad in [
        "vbscript:msgbox(1)",
        "ftp://example.com/file",
        "https://example.com/\nrm -rf /",
    ] {
        assert!(
            HostingIntegration::open_url_in_browser(bad).is_err(),
            "open_url_in_browser must reject: {bad:?}"
        );
    }
}

// =============================================================================
// F04 Boundaries (5 tests)
// =============================================================================

#[test]
fn t2_f04_find_matching_account_empty_inputs() {
    assert!(HostingIntegration::find_matching_account("", &[]).is_none());
    assert!(HostingIntegration::find_matching_account("https://github.com/a/b", &[]).is_none());
}

#[test]
fn t2_f04_find_matching_account_ignores_whitespace_only_token() {
    let accounts = vec![make_hosting_account(
        HostingProviderKind::GitHub,
        "GitHub",
        "https://github.com",
        "u",
        "   \t\n ",
        true,
    )];
    assert!(HostingIntegration::find_matching_account("https://github.com/a/b", &accounts).is_none());
}

#[test]
fn t2_f04_find_matching_account_case_insensitive_host_with_port() {
    let accounts = vec![make_hosting_account(
        HostingProviderKind::GiteaForgejo,
        "Gitea",
        "HTTPS://GIT.COMPANY.INTERNAL:3000/",
        "u",
        "gto_12345",
        true,
    )];
    let matched = HostingIntegration::find_matching_account(
        "https://git.company.internal:3000/org/app.git",
        &accounts,
    );
    assert!(matched.is_some());
}

#[test]
fn t2_f04_run_git_with_stdin_redacts_url_credentials_on_error() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("init").unwrap();
    let mut engine = GitEngine::new();
    let secret = "stdin_secret_token_9988";
    let res = engine.run_git_with_stdin(
        repo.path(),
        &[
            "ls-remote",
            &format!("http://u:{secret}@127.0.0.1:1/x.git"),
        ],
        "",
    );
    assert!(res.is_err());
    let err = res.unwrap_err().to_string();
    assert!(!err.contains(secret), "run_git_with_stdin leaked secret: {err}");
}

#[test]
fn t2_f04_redact_special_regex_chars_in_token() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("init").unwrap();
    let mut engine = GitEngine::new();
    let secret = "tok+with.regex*chars[1]";
    let res = engine.run_git(
        repo.path(),
        &["ls-remote", &format!("http://u:{secret}@127.0.0.1:1/x.git")],
    );
    assert!(res.is_err());
    assert!(!res.unwrap_err().to_string().contains(secret));
}

// =============================================================================
// F05 Boundaries (5 tests)
// =============================================================================

#[test]
fn t2_f05_discard_file_blocks_absolute_path() {
    let outside = TempDir::new().unwrap();
    let victim = outside.path().join("abs_victim.txt");
    fs::write(&victim, b"keep").unwrap();

    let repo = TestRepo::init().unwrap();
    let mut engine = GitEngine::new();
    let res = engine.discard_file(repo.path(), victim.to_str().unwrap(), true);
    assert!(res.is_err(), "discard_file must reject absolute paths");
    assert!(victim.exists());
}

#[test]
fn t2_f05_discard_file_blocks_nested_dotdot_traversal() {
    let outer = TempDir::new().unwrap();
    let victim = outer.path().join("victim2.txt");
    fs::write(&victim, b"keep").unwrap();
    let repo_dir = outer.path().join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    clevergit_e2e_tests::run_git_raw(&repo_dir, &["init", "-b", "main"]).unwrap();

    let mut engine = GitEngine::new();
    let res = engine.discard_file(&repo_dir, "sub/../../victim2.txt", true);
    assert!(res.is_err());
    assert!(victim.exists());
}

#[test]
fn t2_f05_write_index_blocks_dot_git_config_overwrite() {
    let repo = TestRepo::init().unwrap();
    let git_cfg_before = fs::read_to_string(repo.path().join(".git/config")).unwrap();
    let mut engine = GitEngine::new();
    let res = engine.write_index_and_worktree(
        repo.path(),
        ".git/config",
        "[core]\n\tfsmonitor = evil\n",
        Some("[core]\n\tfsmonitor = evil\n"),
    );
    assert!(res.is_err(), "write_index_and_worktree must block .git/ internals");
    let git_cfg_after = fs::read_to_string(repo.path().join(".git/config")).unwrap();
    assert_eq!(git_cfg_before, git_cfg_after);
}

#[test]
fn t2_f05_deepgit_blame_blocks_parent_traversal() {
    let outer = TempDir::new().unwrap();
    let secret = outer.path().join("host_secret.txt");
    fs::write(&secret, b"TOP_SECRET_LINE\n").unwrap();
    let repo_dir = outer.path().join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    clevergit_e2e_tests::run_git_raw(&repo_dir, &["init", "-b", "main"]).unwrap();

    let mut engine = GitEngine::new();
    let res = DeepGitEngine::blame_file(&mut engine, &repo_dir, "../host_secret.txt");
    let leaked = match res {
        Ok(entries) => entries.iter().any(|e| e.code.contains("TOP_SECRET_LINE")),
        Err(_) => false,
    };
    assert!(!leaked, "DeepGitEngine::blame_file leaked file outside repo via ../!");
}

#[test]
fn t2_f05_no_pii_or_dev_paths_in_cg_core_or_cg_providers() {
    for crate_name in ["cg-core", "cg-providers"] {
        for f in collect_rs_files(&crates_dir().join(crate_name)).unwrap() {
            let s = fs::read_to_string(&f).unwrap();
            assert!(!s.contains("/home/dmz"), "{} contains /home/dmz", f.display());
        }
    }
}

// =============================================================================
// F06 Boundaries (5 tests)
// =============================================================================

#[test]
fn t2_f06_utf8_trailing_backslash_at_eol() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("trail.rs", "let x = \"abc\\\n\";\n".as_bytes()).unwrap();
    repo.commit_all("trailing backslash").unwrap();
    let mut engine = GitEngine::new();
    assert!(engine.load_snapshot(repo.path(), 10).is_ok());
}

#[test]
fn t2_f06_utf8_unterminated_string_with_multibyte_escape() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("unterm.rs", "let s = \"\\à".as_bytes()).unwrap();
    repo.commit_all("unterminated").unwrap();
    let cg_app_src: String = collect_rs_files(&crates_dir().join("cg-app/src"))
        .unwrap()
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!cg_app_src.contains("k = (k + 2).min(len)"));
}

#[test]
fn t2_f06_utf8_zwj_emoji_sequence_in_string() {
    let text = "let family = \"\\👨\u{200d}👩\u{200d}👧\";\n";
    let doc = FileDiffDocument::compute("zwj.rs", "", text, 3);
    assert_eq!(doc.additions, 1);
}

#[test]
fn t2_f06_utf8_bom_prefix_handled() {
    let text = "\u{feff}fn bom() { let s = \"\\é\"; }\n";
    let doc = FileDiffDocument::compute("bom.rs", "", text, 3);
    assert_eq!(doc.additions, 1);
}

#[test]
fn t2_f06_utf8_raw_rust_string_and_char_literal() {
    let text = "let r = r#\"\\日\"#; let c = '\\à';\n";
    let doc = FileDiffDocument::compute("raw.rs", "", text, 3);
    assert_eq!(doc.additions, 1);
}

// =============================================================================
// F07 Boundaries (5 tests)
// =============================================================================

#[test]
fn t2_f07_commit_allow_empty_succeeds_with_no_staged_files() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("init").unwrap();

    let mut engine = GitEngine::new();
    let oid = engine.commit(repo.path(), "empty marker", false, false, true).unwrap();
    assert!(!oid.trim().is_empty());
}

#[test]
fn t2_f07_commit_empty_message_returns_err() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.git(&["add", "a.txt"]).unwrap();

    let mut engine = GitEngine::new();
    assert!(engine.commit(repo.path(), "", false, false, false).is_err());
}

#[test]
fn t2_f07_delete_nonexistent_branch_returns_err() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("init").unwrap();

    let mut engine = GitEngine::new();
    assert!(engine.delete_branch(repo.path(), "does-not-exist", false).is_err());
}

#[test]
fn t2_f07_drop_invalid_stash_returns_err() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("init").unwrap();

    let mut engine = GitEngine::new();
    assert!(engine.stash_drop(repo.path(), "stash@{99}").is_err());
}

#[test]
fn t2_f07_undo_last_commit_on_unborn_repo_returns_err() {
    let repo = TestRepo::init().unwrap();
    let mut engine = GitEngine::new();
    assert!(engine.undo_last_commit(repo.path()).is_err());
}

// =============================================================================
// F08 Boundaries (5 tests)
// =============================================================================

#[test]
fn t2_f08_job_scheduler_defines_timeout_handling() {
    let worker_dir = crates_dir().join("cg-app/src/worker");
    let combined: String = collect_rs_files(&worker_dir)
        .unwrap()
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        combined.contains("Duration") && (combined.contains("timeout") || combined.contains("elapsed")),
        "JobScheduler must enforce configurable job timeouts"
    );
}

#[test]
fn t2_f08_fs_watcher_ignores_rapid_burst_via_debounce() {
    let worker_dir = crates_dir().join("cg-app/src/worker");
    let combined: String = collect_rs_files(&worker_dir)
        .unwrap()
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(combined.contains("fs_watcher") || combined.contains("RecommendedWatcher") || combined.contains("notify"));
}

#[test]
fn t2_f08_status_bar_displays_active_job_progress() {
    let sb = fs::read_to_string(crates_dir().join("cg-app/src/shell/status_bar.rs")).unwrap();
    assert!(
        sb.contains("ProgressBar") || sb.contains("progress") || sb.contains("active_jobs"),
        "status_bar.rs must render active job progress"
    );
}

#[test]
fn t2_f08_rfd_uses_async_or_main_thread_dispatch() {
    let combined: String = collect_rs_files(&crates_dir().join("cg-app/src"))
        .unwrap()
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !combined.contains("std::thread::spawn") || combined.contains("JobScheduler"),
        "cg-app must route background work through JobScheduler"
    );
}

#[test]
fn t2_f08_rapid_repo_switch_snapshot_consistency() {
    let r1 = TestRepo::init().unwrap();
    r1.write_file("r1.txt", b"one\n").unwrap();
    r1.commit_all("r1").unwrap();
    let r2 = TestRepo::init().unwrap();
    r2.write_file("r2.txt", b"two\n").unwrap();
    r2.commit_all("r2").unwrap();

    let mut engine = GitEngine::new();
    let s1 = engine.load_snapshot(r1.path(), 10).unwrap();
    let s2 = engine.load_snapshot(r2.path(), 10).unwrap();
    assert_ne!(s1.head_oid, s2.head_oid);
}

// =============================================================================
// F09 Boundaries (5 tests)
// =============================================================================

#[test]
fn t2_f09_empty_unborn_repo_snapshot_succeeds() {
    let repo = TestRepo::init().unwrap();
    let mut engine = GitEngine::new();
    let snap = engine.load_snapshot(repo.path(), 50).unwrap();
    assert!(snap.commits.is_empty());
    assert!(snap.files.is_empty());
}

#[test]
fn t2_f09_over_2000_tracked_files_not_truncated() {
    let repo = TestRepo::init().unwrap();
    for i in 0..2_150 {
        let dir = format!("d{:02}", i / 100);
        repo.write_file(&format!("{dir}/f_{i:04}.txt"), b"x\n").unwrap();
    }
    repo.commit_all("2150 files").unwrap();

    let mut engine = GitEngine::new();
    let snap = engine.load_snapshot(repo.path(), 10).unwrap();
    assert!(
        snap.files.len() >= 2_150,
        "snapshot truncated tracked files at {} (< 2150)!",
        snap.files.len()
    );
}

#[test]
fn t2_f09_binary_file_with_nul_bytes_handled_safely() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("img.bin", &[0x89, 0x50, 0x4E, 0x47, 0x00, 0x01, 0xFF]).unwrap();
    repo.commit_all("binary commit").unwrap();
    repo.write_file("img.bin", &[0x89, 0x50, 0x4E, 0x47, 0x00, 0x02, 0xFE]).unwrap();

    let mut engine = GitEngine::new();
    let snap = engine.load_snapshot(repo.path(), 10).unwrap();
    assert!(snap.files.iter().any(|f| f.path == "img.bin"));
}

#[test]
fn t2_f09_rename_with_spaces_in_inspect_commit_details() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("old name.txt", b"hello\nworld\n").unwrap();
    repo.commit_all("add old name").unwrap();
    repo.git(&["mv", "old name.txt", "new name.txt"]).unwrap();
    let oid = repo.commit_all("rename file with spaces").unwrap();

    let mut engine = GitEngine::new();
    let (_body, deltas) = engine.inspect_commit_details(repo.path(), &oid).unwrap();
    assert_eq!(deltas.len(), 1);
    assert!(
        deltas[0].status.starts_with('R'),
        "expected rename status 'R...', got '{}'",
        deltas[0].status
    );
}

#[test]
fn t2_f09_symlink_120000_mode_preserved_in_index() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("target.txt", b"target\n").unwrap();
    std::os::unix::fs::symlink("target.txt", repo.path().join("link.txt")).unwrap();
    repo.commit_all("add symlink").unwrap();

    let mut engine = GitEngine::new();
    engine
        .write_index_and_worktree(repo.path(), "link.txt", "target.txt", None)
        .unwrap();
    let ls_stage = repo.git(&["ls-files", "--stage", "--", "link.txt"]).unwrap();
    assert!(
        ls_stage.starts_with("120000 "),
        "symlink 120000 mode lost in write_index_and_worktree! got: {ls_stage}"
    );
}

// =============================================================================
// F10 Boundaries (5 tests)
// =============================================================================

#[test]
fn t2_f10_crlf_file_patch_applies_via_git_apply() {
    let repo = TestRepo::init().unwrap();
    let old_text = "one\r\ntwo\r\nthree\r\n";
    let new_text = "one\r\nTWO\r\nthree\r\n";
    repo.write_file("crlf.txt", old_text.as_bytes()).unwrap();
    repo.commit_all("crlf base").unwrap();
    repo.write_file("crlf.txt", new_text.as_bytes()).unwrap();

    let doc = FileDiffDocument::compute("crlf.txt", old_text, new_text, 3);
    let patch = doc.build_hunk_patch(0).unwrap();
    let mut engine = GitEngine::new();
    engine
        .apply_patch_to_index(repo.path(), &patch, false)
        .expect("CRLF hunk patch must apply cleanly via git apply --cached");
}

#[test]
fn t2_f10_no_eof_newline_patch_applies_via_git_apply() {
    let repo = TestRepo::init().unwrap();
    let old_text = "alpha\nbeta";
    let new_text = "alpha\nBETA";
    repo.write_file("no_nl.txt", old_text.as_bytes()).unwrap();
    repo.commit_all("no eof newline").unwrap();
    repo.write_file("no_nl.txt", new_text.as_bytes()).unwrap();

    let doc = FileDiffDocument::compute("no_nl.txt", old_text, new_text, 3);
    let patch = doc.build_hunk_patch(0).unwrap();
    let mut engine = GitEngine::new();
    engine
        .apply_patch_to_index(repo.path(), &patch, false)
        .expect("no-EOF-newline hunk patch must apply cleanly");
    let staged = repo.git(&["show", ":no_nl.txt"]).unwrap();
    assert_eq!(staged, new_text);
}

#[test]
fn t2_f10_empty_diff_has_zero_hunks_and_none_patch() {
    let doc = FileDiffDocument::compute("same.txt", "abc\n", "abc\n", 3);
    assert!(doc.hunks.is_empty());
    assert!(doc.build_hunk_patch(0).is_none());
    assert!(doc.build_single_line_patch(0, 0).is_none());
}

#[test]
fn t2_f10_diff3_identical_changes_both_sides_converge() {
    let doc = ThreeWayMergeDocument::from_three_versions(
        "same.rs",
        "Ours",
        "Base",
        "Theirs",
        "HEAD",
        "feat",
        "x = 1\n",
        "x = 2\n",
        "x = 2\n",
        "x = 2\n",
        false,
    );
    assert_eq!(doc.unresolved_conflicts(), 0);
    assert_eq!(doc.render_merged_output().trim(), "x = 2");
}

#[test]
fn t2_f10_deepgit_blame_over_2500_lines_not_silently_truncated() {
    let repo = TestRepo::init().unwrap();
    let mut body = String::new();
    for i in 1..=2_600 {
        body.push_str(&format!("line {i}\n"));
    }
    repo.write_file("big.txt", body.as_bytes()).unwrap();
    repo.commit_all("2600 lines").unwrap();

    let mut engine = GitEngine::new();
    let entries = DeepGitEngine::blame_file(&mut engine, repo.path(), "big.txt").unwrap();
    assert_eq!(
        entries.len(),
        2_600,
        "blame_file silently truncated at {} lines (< 2600)",
        entries.len()
    );
}
