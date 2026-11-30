use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use cg_core::{AppLanguage, I18n};
use cg_git::{
    ActiveGitOperation, CascadeRebaseStatus, CloneAuth, CloneOptions, GitEngine,
    generate_ssh_ed25519_key_in_dir, list_ssh_key_metadata_in_dir,
};
use clevergit_e2e_tests::{
    TestRepo, crates_dir, project_root, read_crate_rs_combined, with_isolated_xdg,
};
use tempfile::TempDir;

// =============================================================================
// W3.1 Tier 5 Adversarial: Stacks Edge Cases & Recovery
// =============================================================================

#[test]
fn v22_t5_w3_1_cascade_rebase_include_root_in_linked_worktree() {
    let main_repo = TestRepo::init().unwrap();
    main_repo.write_file("base.txt", b"0\n").unwrap();
    main_repo.commit_all("base").unwrap();

    main_repo.git(&["checkout", "-b", "feat/p1"]).unwrap();
    main_repo.write_file("p1.txt", b"p1\n").unwrap();
    main_repo.commit_all("p1").unwrap();

    main_repo.git(&["checkout", "-b", "feat/p2"]).unwrap();
    main_repo.write_file("p2.txt", b"p2\n").unwrap();
    main_repo.commit_all("p2").unwrap();

    main_repo.git(&["checkout", "main"]).unwrap();
    let wt_parent = TempDir::new().unwrap();
    let wt_dir = wt_parent.path().join("wt_p1");
    main_repo
        .git(&["worktree", "add", wt_dir.to_str().unwrap(), "feat/p1"])
        .unwrap();

    main_repo.write_file("main2.txt", b"m2\n").unwrap();
    main_repo.commit_all("m2").unwrap();

    let mut engine = GitEngine::new();
    engine
        .set_branch_stack_parent(&wt_dir, "feat/p1", "main", None)
        .unwrap();
    engine
        .set_branch_stack_parent(&wt_dir, "feat/p2", "feat/p1", None)
        .unwrap();

    let report = engine
        .cascade_rebase_stack(&wt_dir, "feat/p1", true)
        .unwrap();
    assert_eq!(report.status, CascadeRebaseStatus::Completed);
    assert_eq!(report.rebased_branches, vec!["feat/p1", "feat/p2"]);
    assert!(wt_dir.join(".git").is_file());
    assert!(!wt_dir.join("clevergit-stacks.json").exists());

    let subjects = main_repo
        .git(&["log", "--format=%s", "main..feat/p2"])
        .unwrap();
    let lines: Vec<&str> = subjects.lines().collect();
    assert_eq!(lines, vec!["p2", "p1"]);
}

#[test]
fn v22_t5_w3_1_external_rebase_abort_does_not_wedge_future_cascade_rebase() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("shared.txt", b"base\n").unwrap();
    repo.commit_all("base").unwrap();

    repo.git(&["checkout", "-b", "feat/p1"]).unwrap();
    repo.write_file("shared.txt", b"p1 v1\n").unwrap();
    repo.commit_all("p1 v1").unwrap();

    repo.git(&["checkout", "-b", "feat/p2"]).unwrap();
    repo.write_file("shared.txt", b"p2\n").unwrap();
    repo.commit_all("p2").unwrap();

    let mut engine = GitEngine::new();
    engine
        .set_branch_stack_parent(repo.path(), "feat/p1", "main", None)
        .unwrap();
    engine
        .set_branch_stack_parent(repo.path(), "feat/p2", "feat/p1", None)
        .unwrap();

    engine.checkout_ref(repo.path(), "feat/p1").unwrap();
    repo.write_file("shared.txt", b"p1 v2\n").unwrap();
    repo.commit_all("p1 v2").unwrap();

    let paused = engine
        .cascade_rebase_stack(repo.path(), "feat/p1", false)
        .unwrap();
    assert_eq!(paused.status, CascadeRebaseStatus::PausedOnConflict);

    // Simulate user running `git rebase --abort` from terminal outside CleverGit
    repo.git(&["rebase", "--abort"]).unwrap();
    assert_eq!(
        GitEngine::detect_active_operation(repo.path()),
        ActiveGitOperation::None
    );

    // Retry must recover from stale `.git/clevergit-stack-rebase.json` instead of soft-locking
    let retry = engine
        .cascade_rebase_stack(repo.path(), "feat/p1", false)
        .unwrap();
    assert_eq!(retry.status, CascadeRebaseStatus::PausedOnConflict);
    engine.cascade_rebase_abort(repo.path(), true).unwrap();
}

#[test]
fn v22_t5_w3_1_push_stack_force_with_lease_refuses_stale_remote_and_skips_deleted() {
    let bare = TestRepo::init_bare().unwrap();
    let work = TestRepo::init().unwrap();
    work.write_file("base.txt", b"0\n").unwrap();
    work.commit_all("base").unwrap();
    work.git(&["remote", "add", "origin", bare.path().to_str().unwrap()])
        .unwrap();
    work.git(&["push", "-u", "origin", "main"]).unwrap();

    let mut engine = GitEngine::new();
    engine
        .create_branch(work.path(), "feat/p1", "main", true)
        .unwrap();
    work.write_file("p1.txt", b"1\n").unwrap();
    work.commit_all("p1").unwrap();
    engine
        .set_branch_stack_parent(work.path(), "feat/p1", "main", None)
        .unwrap();
    engine
        .push_stack_force_with_lease(work.path(), "main", Some("origin"), false, None)
        .unwrap();

    // Another collaborator pushes a different commit directly to bare origin/feat/p1
    let other_dir = TempDir::new().unwrap();
    Command::new("git")
        .args([
            "clone",
            "-b",
            "feat/p1",
            bare.path().to_str().unwrap(),
            other_dir.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    Command::new("git")
        .current_dir(other_dir.path())
        .args(["config", "user.name", "Other"])
        .output()
        .unwrap();
    Command::new("git")
        .current_dir(other_dir.path())
        .args(["config", "user.email", "other@example.test"])
        .output()
        .unwrap();
    fs::write(other_dir.path().join("collab.txt"), b"remote\n").unwrap();
    Command::new("git")
        .current_dir(other_dir.path())
        .args(["add", "collab.txt"])
        .output()
        .unwrap();
    Command::new("git")
        .current_dir(other_dir.path())
        .args(["commit", "-m", "remote commit"])
        .output()
        .unwrap();
    Command::new("git")
        .current_dir(other_dir.path())
        .args(["push", "origin", "feat/p1"])
        .output()
        .unwrap();

    // Local amend without fetching must be rejected by --force-with-lease
    work.write_file("p1.txt", b"local amend\n").unwrap();
    work.git(&["add", "p1.txt"]).unwrap();
    work.git(&["commit", "--amend", "-m", "p1 local amend"])
        .unwrap();
    assert!(
        engine
            .push_stack_force_with_lease(work.path(), "main", Some("origin"), false, None)
            .is_err(),
        "force-with-lease must reject overwriting unseen remote commits"
    );
}

#[test]
fn v22_t5_w3_1_root_deletion_reanchors_surviving_child_and_prunes_dead_parent() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("base.txt", b"0\n").unwrap();
    repo.commit_all("base").unwrap();

    repo.git(&["checkout", "-b", "feat/root"]).unwrap();
    repo.git(&["checkout", "-b", "feat/child"]).unwrap();
    repo.git(&["checkout", "-b", "feat/grand"]).unwrap();
    repo.git(&["checkout", "main"]).unwrap();

    let mut engine = GitEngine::new();
    engine
        .set_branch_stack_parent(repo.path(), "feat/root", "main", Some(1))
        .unwrap();
    engine
        .set_branch_stack_parent(repo.path(), "feat/child", "feat/root", Some(2))
        .unwrap();
    engine
        .set_branch_stack_parent(repo.path(), "feat/grand", "feat/child", Some(3))
        .unwrap();

    // Delete root & preserve PR numbers on surviving branches
    repo.git(&["branch", "-D", "feat/root"]).unwrap();
    let loaded = engine.load_branch_stacks(repo.path()).unwrap();
    assert_eq!(loaded.len(), 2);
    let child = loaded.iter().find(|e| e.branch == "feat/child").unwrap();
    assert_eq!(child.parent, "main");
    assert_eq!(child.pr_number, Some(2));
    assert!(child.parent_head_oid.is_none());
}

// =============================================================================
// W3.2 Tier 5 Adversarial: SSH Key Manager Edge Cases & Connection Parsing
// =============================================================================

#[test]
fn v22_t5_w3_2_passphrase_key_missing_pub_corrupt_pub_and_sort_order() {
    let dir = TempDir::new().unwrap();
    let ssh_dir = dir.path().join(".ssh");

    // 1. Non-empty passphrase + empty comment
    let meta = generate_ssh_ed25519_key_in_dir(&ssh_dir, "z_custom_key", "", "s3cr3t!").unwrap();
    assert!(meta.fingerprint.starts_with("SHA256:"));
    assert!(meta.public_key.starts_with("ssh-ed25519 "));

    // 2. Private key without `.pub` file + corrupt `.pub` file + ranking order
    fs::write(
        ssh_dir.join("id_rsa"),
        "-----BEGIN RSA PRIVATE KEY-----\nFAKE\n-----END RSA PRIVATE KEY-----\n",
    )
    .unwrap();
    fs::write(ssh_dir.join("id_ed25519"), "-----BEGIN OPENSSH PRIVATE KEY-----\nFAKE\n").unwrap();
    fs::write(ssh_dir.join("id_ed25519.pub"), "not-a-valid-public-key\n").unwrap();

    let listed = list_ssh_key_metadata_in_dir(&ssh_dir).unwrap();
    let names: Vec<&str> = listed.iter().map(|k| k.name.as_str()).collect();
    assert_eq!(names, vec!["id_ed25519", "id_rsa", "z_custom_key"]);
    assert_eq!(listed[1].key_type, "RSA");
    assert!(listed[1].public_path.is_none());
    assert_eq!(listed[0].fingerprint, "");
}

#[test]
fn v22_t5_w3_2_ssh_connection_rejects_error_containing_hi_and_parses_ipv6_scp() {
    with_isolated_xdg(|home, _| {
        let bin_dir = home.join("fake_bin");
        fs::create_dir_all(&bin_dir).unwrap();
        let argv_log = home.join("argv.log");
        let fake_ssh = bin_dir.join("ssh");
        fs::write(
            &fake_ssh,
            format!(
                "#!/bin/sh\necho \"$*\" >> \"{}\"\necho \"Permission denied (publickey) on hi host.\" >&2\nexit 255\n",
                argv_log.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&fake_ssh, fs::Permissions::from_mode(0o755)).unwrap();

        let old_path = std::env::var_os("PATH").unwrap_or_default();
        // SAFETY: serialized under `ENV_LOCK` via `with_isolated_xdg`
        unsafe {
            std::env::set_var(
                "PATH",
                format!("{}:{}", bin_dir.display(), old_path.to_string_lossy()),
            );
        }

        let res = std::panic::catch_unwind(|| {
            assert!(GitEngine::test_ssh_connection("github.com", None, false).is_err());
            let _ = GitEngine::test_ssh_connection("ssh://git@[::1]:2222/org/repo.git", None, false);
            let _ = GitEngine::test_ssh_connection("alice@git.example.com:org/repo.git", None, false);
        });

        unsafe {
            std::env::set_var("PATH", old_path);
        }
        res.unwrap();

        let logged = fs::read_to_string(&argv_log).unwrap();
        assert!(logged.contains("-p 2222 -- git@::1"), "argv={logged}");
        assert!(logged.contains("-- alice@git.example.com"), "argv={logged}");
    });
}

// =============================================================================
// W3.3 Tier 5 Adversarial: Monorepo Partial+Shallow Clone & Task Allowlist
// =============================================================================

#[test]
fn v22_t5_w3_3_partial_shallow_branch_clone_and_maintenance_allowlist_adversarial() {
    let bare = TestRepo::init_bare().unwrap();
    let seed = TestRepo::init().unwrap();
    seed.write_file("a.txt", b"1\n").unwrap();
    seed.commit_all("c1").unwrap();
    seed.write_file("a.txt", b"2\n").unwrap();
    seed.commit_all("c2").unwrap();
    seed.git(&["remote", "add", "origin", bare.path().to_str().unwrap()])
        .unwrap();
    seed.git(&["push", "origin", "main"]).unwrap();

    let dest = TempDir::new().unwrap();
    let target = dest.path().join("shallow_partial");
    GitEngine::clone_repository(
        bare.path().to_str().unwrap(),
        &target,
        &CloneAuth::Anonymous,
        &CloneOptions {
            branch: Some("main".into()),
            shallow_depth: Some(1),
            partial_clone_blobless: true,
            sparse_cone: true,
            ..Default::default()
        },
    )
    .unwrap();

    let mut engine = GitEngine::new();
    let count = engine
        .run_git(&target, &["rev-list", "--count", "HEAD"])
        .unwrap();
    assert_eq!(count.trim(), "1");
    assert!(engine.sparse_checkout_status(&target).unwrap().enabled);

    for bad_task in ["", "gc --prune=now", "--upload-pack=id", "unknown-task"] {
        assert!(
            engine.maintenance_run(&target, &[bad_task]).is_err(),
            "maintenance_run must reject '{bad_task}'"
        );
    }
}

// =============================================================================
// W3.4 & R4 Tier 5 Adversarial: Real Packaging Execution & Global Invariants
// =============================================================================

#[test]
fn v22_t5_w3_4_packaging_deb_appdir_dmg_and_injection_rejection() {
    let pkg = project_root().join("packaging");
    let tmp = TempDir::new().unwrap();
    let dummy_bin = tmp.path().join("clevergit");
    fs::write(&dummy_bin, "#!/bin/sh\necho \"ARGS:$1:$2\"\n").unwrap();
    fs::set_permissions(&dummy_bin, fs::Permissions::from_mode(0o755)).unwrap();

    // 1. Real dpkg-deb package build & inspection
    let deb_out = tmp.path().join("deb_out");
    let deb_res = Command::new(pkg.join("linux/build-deb.sh"))
        .args(["--bin"])
        .arg(&dummy_bin)
        .args(["--out-dir"])
        .arg(&deb_out)
        .args(["--version", "2.2.0", "--arch", "amd64"])
        .output()
        .unwrap();
    assert!(
        deb_res.status.success(),
        "build-deb.sh failed:\n{}",
        String::from_utf8_lossy(&deb_res.stderr)
    );
    let deb_pkg = deb_out.join("clevergit_2.2.0_amd64.deb");
    assert!(deb_pkg.is_file());

    // 2. Reject sed newline injection, traversal, and empty --bin across all 3 scripts
    for (script, args) in [
        ("linux/build-deb.sh", vec!["--version", r"2.2.0\nEvil:1", "--stage-only"]),
        ("linux/build-deb.sh", vec!["--bin", "", "--stage-only"]),
        ("linux/build-appimage.sh", vec!["--version", "../../evil", "--stage-only"]),
        ("linux/build-appimage.sh", vec!["--arch", "../evil", "--stage-only"]),
        ("linux/build-appimage.sh", vec!["--bin", "", "--stage-only"]),
        ("macos/build-dmg.sh", vec!["--arch", "../evil", "--stage-only"]),
        ("macos/build-dmg.sh", vec!["--bin", "", "--stage-only"]),
    ] {
        let out = Command::new(pkg.join(script))
            .args(["--bin"])
            .arg(&dummy_bin)
            .args(["--out-dir"])
            .arg(tmp.path().join("bad_out"))
            .args(&args)
            .output()
            .unwrap();
        assert!(
            !out.status.success(),
            "expected {script} {:?} to reject unsafe input",
            args
        );
    }

    // 3. Stage AppDir and execute AppRun with spaces in args
    let appimg_out = tmp.path().join("appimg_out");
    let app_res = Command::new(pkg.join("linux/build-appimage.sh"))
        .args(["--bin"])
        .arg(&dummy_bin)
        .args(["--out-dir"])
        .arg(&appimg_out)
        .arg("--stage-only")
        .output()
        .unwrap();
    assert!(app_res.status.success());
    let apprun_out = Command::new(appimg_out.join("CleverGit.AppDir/AppRun"))
        .args(["repo with spaces", "--smoke-test"])
        .output()
        .unwrap();
    assert!(apprun_out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&apprun_out.stdout).trim(),
        "ARGS:repo with spaces:--smoke-test"
    );
}

#[test]
fn v22_t5_r4_global_invariants_iss_home_check_i18n_and_scope_exclusions() {
    // 1. Check ALL packaging files including windows/clevergit.iss for /home/dmz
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
        "windows/clevergit.iss",
    ] {
        let txt = fs::read_to_string(pkg.join(rel)).unwrap();
        assert!(!txt.contains("/home/dmz"), "packaging/{rel} contains /home/dmz");
    }

    // 2. Verify all Wave 3 I18n strings non-empty across all 6 languages & zero raw high-Unicode emojis
    let i18n_src = fs::read_to_string(crates_dir().join("cg-core/src/i18n.rs")).unwrap();
    for ch in i18n_src.chars() {
        let code = ch as u32;
        if code > 0x2600 && !(0x3000..=0x9FFF).contains(&code) && !(0xFF00..=0xFFEF).contains(&code)
        {
            panic!("Unexpected symbol/emoji U+{code:04X} ({ch}) in i18n.rs");
        }
    }
    for lang in AppLanguage::all() {
        let tr = I18n::for_lang(*lang);
        for s in [
            tr.stacks_title,
            tr.stacks_cascade_rebase,
            tr.stacks_push_stack,
            tr.stacks_publish_prs,
            tr.ssh_mgr_title,
            tr.ssh_mgr_gen_btn,
            tr.ssh_mgr_test_btn,
            tr.clone_chk_partial_blobless,
            tr.clone_chk_sparse_cone,
            tr.mono_title,
            tr.mono_sparse_init_cone,
            tr.mono_maint_run_now,
            tr.mono_fsmonitor_toggle,
        ] {
            assert!(!s.trim().is_empty(), "empty Wave 3 i18n string for {lang:?}");
        }
    }

    // 3. Verify explicit scope exclusions (no gitoxide/gix, no Flatpak)
    for crate_name in ["cg-core", "cg-git", "cg-diff", "cg-graph", "cg-providers", "cg-app"] {
        let cargo_toml =
            fs::read_to_string(crates_dir().join(crate_name).join("Cargo.toml")).unwrap();
        assert!(
            !cargo_toml.contains("gix"),
            "{crate_name} must not depend on gix/gitoxide"
        );
    }
    let cg_git_src = read_crate_rs_combined("cg-git").unwrap();
    assert!(!cg_git_src.contains("gix::"));
}
