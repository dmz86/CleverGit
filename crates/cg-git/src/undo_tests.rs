use super::*;
use crate::ResetMode;
use crate::tests::init_temp_git_repo;
use std::fs;

#[test]
fn test_undo_commit_and_root_commit_soft() {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let repo = dir.path();
    let mut engine = init_temp_git_repo(repo);

    let snap_before = engine.capture_head_state(repo).expect("capture head");
    assert!(snap_before.head_oid.is_some());
    assert_eq!(snap_before.head_branch.as_deref(), Some("main"));
    assert!(!snap_before.is_detached);

    fs::write(repo.join("feature.txt"), "new work\n").expect("write");
    engine.stage_file(repo, "feature.txt").expect("stage");
    engine
        .commit(repo, "feat: second commit", false, false, false)
        .expect("commit");

    let rec = GitUndoRecord::new(UndoOpKind::Commit, "Undo commit", snap_before.clone());
    engine.restore_undo_record(repo, &rec).expect("undo commit");
    let head_after = engine
        .run_git(repo, &["rev-parse", "--verify", "HEAD"])
        .expect("head")
        .trim()
        .to_string();
    assert_eq!(Some(head_after), snap_before.head_oid);
    let staged = engine
        .run_git(repo, &["diff", "--cached", "--name-only"])
        .expect("staged");
    assert!(staged.contains("feature.txt"));

    // Root commit undo on a fresh unborn-initialised repo
    let root_dir = tempfile::TempDir::new().expect("root dir");
    let root_repo = root_dir.path();
    let mut root_engine = GitEngine::new();
    root_engine
        .run_git(root_repo, &["init", "-b", "main"])
        .expect("init");
    root_engine
        .run_git(root_repo, &["config", "user.name", "Test User"])
        .expect("name");
    root_engine
        .run_git(root_repo, &["config", "user.email", "test@example.com"])
        .expect("email");
    let unborn_snap = root_engine.capture_head_state(root_repo).expect("unborn");
    assert!(unborn_snap.head_oid.is_none());
    assert_eq!(unborn_snap.head_branch.as_deref(), Some("main"));

    fs::write(root_repo.join("root.txt"), "root\n").expect("write root");
    root_engine.stage_file(root_repo, "root.txt").expect("stage");
    root_engine
        .commit(root_repo, "root commit", false, false, false)
        .expect("root commit");

    let root_rec = GitUndoRecord::new(UndoOpKind::Commit, "Undo root", unborn_snap);
    root_engine
        .restore_undo_record(root_repo, &root_rec)
        .expect("undo root commit");
    assert!(
        root_engine
            .run_git(root_repo, &["rev-parse", "--verify", "HEAD"])
            .is_err()
    );
    let ls_staged = root_engine
        .run_git(root_repo, &["ls-files", "--cached"])
        .expect("ls-files");
    assert!(ls_staged.contains("root.txt"));
}

#[test]
fn test_undo_amend_restores_previous_oid() {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let repo = dir.path();
    let mut engine = init_temp_git_repo(repo);

    fs::write(repo.join("a.txt"), "v1\n").expect("write");
    engine.stage_file(repo, "a.txt").expect("stage");
    engine
        .commit(repo, "original msg", false, false, false)
        .expect("commit");

    let before_amend = engine.capture_head_state(repo).expect("capture");
    fs::write(repo.join("a.txt"), "v2\n").expect("write v2");
    engine.stage_file(repo, "a.txt").expect("stage v2");
    engine
        .commit(repo, "amended msg", true, false, false)
        .expect("amend");

    let mut rec = GitUndoRecord::new(UndoOpKind::Amend, "Undo amend", before_amend.clone());
    rec.message_backup = Some("original msg".to_string());
    engine.restore_undo_record(repo, &rec).expect("undo amend");

    let head_after = engine
        .run_git(repo, &["rev-parse", "HEAD"])
        .expect("head")
        .trim()
        .to_string();
    assert_eq!(Some(head_after), before_amend.head_oid);
    let subj = engine
        .run_git(repo, &["log", "-1", "--pretty=%s"])
        .expect("subj");
    assert_eq!(subj.trim(), "original msg");
}

#[test]
fn test_undo_checkout_success_and_dirty_conflict_blocked() {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let repo = dir.path();
    let mut engine = init_temp_git_repo(repo);

    fs::write(repo.join("shared.txt"), "main\n").expect("write");
    engine.stage_file(repo, "shared.txt").expect("stage");
    engine
        .commit(repo, "shared main", false, false, false)
        .expect("commit");

    let snap_main = engine.capture_head_state(repo).expect("capture main");
    engine
        .create_branch(repo, "feat/other", "main", true)
        .expect("branch");
    fs::write(repo.join("shared.txt"), "other\n").expect("write other");
    engine.stage_file(repo, "shared.txt").expect("stage other");
    engine
        .commit(repo, "other commit", false, false, false)
        .expect("commit");

    // Dirty conflicting edit must fail without clobbering
    fs::write(repo.join("shared.txt"), "dirty edit\n").expect("dirty");
    let rec = GitUndoRecord::new(UndoOpKind::Checkout, "Undo checkout", snap_main.clone());
    assert!(engine.restore_undo_record(repo, &rec).is_err());
    assert_eq!(
        fs::read_to_string(repo.join("shared.txt")).expect("read"),
        "dirty edit\n"
    );

    // Clean worktree succeeds and returns to main
    engine
        .run_git(repo, &["checkout", "--", "shared.txt"])
        .expect("clean");
    engine
        .restore_undo_record(repo, &rec)
        .expect("undo checkout");
    let cur = engine
        .run_git(repo, &["symbolic-ref", "--short", "HEAD"])
        .expect("branch");
    assert_eq!(cur.trim(), "main");
}

#[test]
fn test_undo_stage_and_unstage_paths() {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let repo = dir.path();
    let mut engine = init_temp_git_repo(repo);

    fs::write(repo.join("one.txt"), "1\n").expect("w1");
    fs::write(repo.join("two.txt"), "2\n").expect("w2");
    engine
        .stage_files(repo, &["one.txt".to_string(), "two.txt".to_string()])
        .expect("stage");
    let snap = engine.capture_head_state(repo).expect("snap");

    // Undo Stage of one.txt only
    let mut stage_rec = GitUndoRecord::new(UndoOpKind::Stage, "Undo stage", snap.clone());
    stage_rec.affected_paths = vec!["one.txt".to_string()];
    engine
        .restore_undo_record(repo, &stage_rec)
        .expect("undo stage");
    let cached = engine
        .run_git(repo, &["diff", "--cached", "--name-only"])
        .expect("cached");
    assert!(!cached.contains("one.txt"));
    assert!(cached.contains("two.txt"));

    // Undo Unstage re-stages one.txt
    let mut unstage_rec = GitUndoRecord::new(UndoOpKind::Unstage, "Undo unstage", snap);
    unstage_rec.affected_paths = vec!["one.txt".to_string()];
    engine
        .restore_undo_record(repo, &unstage_rec)
        .expect("undo unstage");
    let cached2 = engine
        .run_git(repo, &["diff", "--cached", "--name-only"])
        .expect("cached2");
    assert!(cached2.contains("one.txt"));
    assert!(cached2.contains("two.txt"));
}

#[test]
fn test_undo_branch_delete_restores_exact_oid_and_blocks_existing() {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let repo = dir.path();
    let mut engine = init_temp_git_repo(repo);

    engine
        .create_branch(repo, "feat/drop", "main", true)
        .expect("branch");
    fs::write(repo.join("d.txt"), "drop\n").expect("write");
    engine.stage_file(repo, "d.txt").expect("stage");
    engine
        .commit(repo, "drop commit", false, false, false)
        .expect("commit");
    let drop_oid = engine
        .run_git(repo, &["rev-parse", "HEAD"])
        .expect("oid")
        .trim()
        .to_string();

    engine.checkout_ref(repo, "main").expect("main");
    engine.delete_branch(repo, "feat/drop", true).expect("delete");

    let snap = engine.capture_head_state(repo).expect("snap");
    let mut rec = GitUndoRecord::new(UndoOpKind::BranchDelete, "Restore branch", snap);
    rec.target_branch = Some("feat/drop".to_string());
    rec.target_oid = Some(drop_oid.clone());

    engine
        .restore_undo_record(repo, &rec)
        .expect("restore deleted branch");
    let restored = engine
        .run_git(repo, &["rev-parse", "refs/heads/feat/drop"])
        .expect("restored")
        .trim()
        .to_string();
    assert_eq!(restored, drop_oid);

    // Restoring again when branch already exists must fail safely
    assert!(engine.restore_undo_record(repo, &rec).is_err());
}

#[test]
fn test_undo_merge_active_abort_and_completed_clean_vs_dirty_blocked() {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let repo = dir.path();
    let mut engine = init_temp_git_repo(repo);

    // Create divergent branch for conflicting merge
    engine
        .create_branch(repo, "feat/conflict", "main", true)
        .expect("branch");
    fs::write(repo.join("README.md"), "branch version\n").expect("write br");
    engine.stage_file(repo, "README.md").expect("stage br");
    engine
        .commit(repo, "branch edit", false, false, false)
        .expect("commit br");

    engine.checkout_ref(repo, "main").expect("main");
    fs::write(repo.join("README.md"), "main version\n").expect("write main");
    engine.stage_file(repo, "README.md").expect("stage main");
    engine
        .commit(repo, "main edit", false, false, false)
        .expect("commit main");

    let snap_before_conflict = engine.capture_head_state(repo).expect("snap");
    assert!(engine.merge_branch(repo, "feat/conflict", true, false).is_err());
    assert_eq!(
        GitEngine::detect_active_operation(repo),
        ActiveGitOperation::Merging
    );
    let conflict_rec =
        GitUndoRecord::new(UndoOpKind::Merge, "Abort merge", snap_before_conflict);
    engine
        .restore_undo_record(repo, &conflict_rec)
        .expect("abort active merge");
    assert_eq!(
        GitEngine::detect_active_operation(repo),
        ActiveGitOperation::None
    );

    // Completed clean merge vs dirty worktree blocked
    engine
        .create_branch(repo, "feat/clean", "main", true)
        .expect("clean br");
    fs::write(repo.join("clean.txt"), "clean\n").expect("write clean");
    engine.stage_file(repo, "clean.txt").expect("stage clean");
    engine
        .commit(repo, "clean commit", false, false, false)
        .expect("commit clean");
    engine.checkout_ref(repo, "main").expect("main");

    let snap_pre_merge = engine.capture_head_state(repo).expect("pre merge");
    engine
        .merge_branch(repo, "feat/clean", true, false)
        .expect("merge");
    let merge_rec = GitUndoRecord::new(UndoOpKind::Merge, "Undo merge", snap_pre_merge.clone());

    fs::write(repo.join("README.md"), "dirty after merge\n").expect("dirty");
    assert!(engine.restore_undo_record(repo, &merge_rec).is_err());

    engine
        .run_git(repo, &["checkout", "--", "README.md"])
        .expect("clean readme");
    engine
        .restore_undo_record(repo, &merge_rec)
        .expect("undo completed merge");
    let head_after = engine
        .run_git(repo, &["rev-parse", "HEAD"])
        .expect("head")
        .trim()
        .to_string();
    assert_eq!(Some(head_after), snap_pre_merge.head_oid);
}

#[test]
fn test_undo_reset_clean_hard_and_dirty_blocked_and_soft_restored() {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let repo = dir.path();
    let mut engine = init_temp_git_repo(repo);

    let c1 = engine
        .run_git(repo, &["rev-parse", "HEAD"])
        .expect("c1")
        .trim()
        .to_string();
    fs::write(repo.join("f.txt"), "second\n").expect("write");
    engine.stage_file(repo, "f.txt").expect("stage");
    engine
        .commit(repo, "second", false, false, false)
        .expect("commit");
    let snap_c2 = engine.capture_head_state(repo).expect("snap c2");

    // Soft reset to c1 leaves f.txt staged; undo reset restores c2 softly
    engine
        .reset_to_commit(repo, &c1, ResetMode::Soft)
        .expect("soft reset");
    let rec_soft = GitUndoRecord::new(UndoOpKind::Reset, "Undo soft reset", snap_c2.clone());
    engine
        .restore_undo_record(repo, &rec_soft)
        .expect("undo soft reset");
    assert_eq!(
        Some(
            engine
                .run_git(repo, &["rev-parse", "HEAD"])
                .expect("head")
                .trim()
                .to_string()
        ),
        snap_c2.head_oid
    );

    // Hard reset to c1 then dirty worktree blocks undo; clean worktree restores c2
    engine
        .reset_to_commit(repo, &c1, ResetMode::Hard)
        .expect("hard reset");
    let rec_hard = GitUndoRecord::new(UndoOpKind::Reset, "Undo hard reset", snap_c2.clone());
    fs::write(repo.join("README.md"), "uncommitted\n").expect("dirty");
    assert!(engine.restore_undo_record(repo, &rec_hard).is_err());

    engine
        .run_git(repo, &["checkout", "--", "README.md"])
        .expect("clean");
    engine
        .restore_undo_record(repo, &rec_hard)
        .expect("undo hard reset");
    assert_eq!(
        Some(
            engine
                .run_git(repo, &["rev-parse", "HEAD"])
                .expect("head")
                .trim()
                .to_string()
        ),
        snap_c2.head_oid
    );
}

#[test]
fn test_undo_reset_mixed_restores_head_and_index_and_preserves_dirty_edits() {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let repo = dir.path();
    let mut engine = init_temp_git_repo(repo);

    fs::write(repo.join("other.txt"), "base\n").expect("write other");
    engine.stage_file(repo, "other.txt").expect("stage other");
    engine
        .commit(repo, "c1", false, false, false)
        .expect("commit c1");
    let c1 = engine
        .run_git(repo, &["rev-parse", "HEAD"])
        .expect("c1")
        .trim()
        .to_string();

    fs::write(repo.join("README.md"), "updated in c2\n").expect("write readme");
    fs::write(repo.join("added.txt"), "added in c2\n").expect("write added");
    engine.stage_file(repo, "README.md").expect("stage readme");
    engine.stage_file(repo, "added.txt").expect("stage added");
    engine
        .commit(repo, "c2", false, false, false)
        .expect("commit c2");
    let snap_c2 = engine.capture_head_state(repo).expect("snap c2");

    // Mixed reset to c1 moves c2 changes into unstaged/untracked working tree
    engine
        .reset_to_commit(repo, &c1, ResetMode::Mixed)
        .expect("mixed reset");
    assert_eq!(
        engine
            .run_git(repo, &["rev-parse", "HEAD"])
            .expect("head")
            .trim(),
        c1
    );
    let unstaged = engine
        .run_git(repo, &["diff", "--name-only"])
        .expect("unstaged diff");
    assert!(unstaged.contains("README.md"));

    // Undo mixed reset restores HEAD to c2 and index to c2 (clean status)
    let mut rec_mixed = GitUndoRecord::new(UndoOpKind::Reset, "Undo mixed reset", snap_c2.clone());
    rec_mixed.reset_mode = Some(ResetMode::Mixed);
    engine
        .restore_undo_record(repo, &rec_mixed)
        .expect("undo mixed reset");
    assert_eq!(
        Some(
            engine
                .run_git(repo, &["rev-parse", "HEAD"])
                .expect("head after")
                .trim()
                .to_string()
        ),
        snap_c2.head_oid
    );
    assert!(
        engine
            .run_git(repo, &["status", "--porcelain"])
            .expect("status")
            .trim()
            .is_empty()
    );

    // Mixed reset again with an extra unrelated worktree edit in other.txt:
    // undo succeeds and preserves other.txt worktree content, while staged == true blocks safely.
    engine
        .reset_to_commit(repo, &c1, ResetMode::Mixed)
        .expect("mixed reset 2");
    fs::write(repo.join("other.txt"), "local edit\n").expect("dirty other");

    engine.stage_file(repo, "README.md").expect("stage readme");
    let staged_err = engine.restore_undo_record(repo, &rec_mixed);
    assert!(staged_err.is_err());

    engine.unstage_file(repo, "README.md").expect("unstage readme");
    engine
        .restore_undo_record(repo, &rec_mixed)
        .expect("undo mixed reset preserves unrelated edit");
    assert_eq!(
        Some(
            engine
                .run_git(repo, &["rev-parse", "HEAD"])
                .expect("head 2")
                .trim()
                .to_string()
        ),
        snap_c2.head_oid
    );
    assert_eq!(
        fs::read_to_string(repo.join("other.txt")).expect("read other"),
        "local edit\n"
    );
}

#[test]
fn test_undo_commit_amend_reset_blocked_after_branch_switch_or_detach() {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let repo = dir.path();
    let mut engine = init_temp_git_repo(repo);

    engine
        .create_branch(repo, "other", "main", false)
        .expect("create other");

    // 1. Commit on main, switch to other -> Commit undo blocked without mutating other
    let snap_pre_commit = engine.capture_head_state(repo).expect("snap pre commit");
    fs::write(repo.join("c.txt"), "c\n").expect("w");
    engine.stage_file(repo, "c.txt").expect("s");
    engine
        .commit(repo, "c on main", false, false, false)
        .expect("commit");
    let c_oid = engine
        .run_git(repo, &["rev-parse", "HEAD"])
        .expect("c oid")
        .trim()
        .to_string();

    engine.checkout_ref(repo, "other").expect("co other");
    let other_before = engine
        .run_git(repo, &["rev-parse", "HEAD"])
        .expect("other oid")
        .trim()
        .to_string();

    let commit_rec = GitUndoRecord::new(UndoOpKind::Commit, "Undo commit", snap_pre_commit);
    assert!(engine.restore_undo_record(repo, &commit_rec).is_err());
    assert_eq!(
        engine
            .run_git(repo, &["rev-parse", "refs/heads/other"])
            .expect("other after")
            .trim(),
        other_before
    );

    // Detach HEAD from main -> Commit undo also blocked
    engine
        .run_git(repo, &["checkout", "--detach", &c_oid])
        .expect("detach");
    assert!(engine.restore_undo_record(repo, &commit_rec).is_err());

    // 2. Amend on main, switch to other -> Amend undo blocked
    engine.checkout_ref(repo, "main").expect("co main");
    let snap_pre_amend = engine.capture_head_state(repo).expect("snap pre amend");
    fs::write(repo.join("c.txt"), "c amended\n").expect("w2");
    engine.stage_file(repo, "c.txt").expect("s2");
    engine
        .commit(repo, "c amended", true, false, false)
        .expect("amend");
    engine.checkout_ref(repo, "other").expect("co other2");
    let amend_rec = GitUndoRecord::new(UndoOpKind::Amend, "Undo amend", snap_pre_amend);
    assert!(engine.restore_undo_record(repo, &amend_rec).is_err());
    assert_eq!(
        engine
            .run_git(repo, &["rev-parse", "refs/heads/other"])
            .expect("other after amend")
            .trim(),
        other_before
    );

    // 3. Reset on main, switch to other -> Reset undo blocked
    engine.checkout_ref(repo, "main").expect("co main2");
    let snap_pre_reset = engine.capture_head_state(repo).expect("snap pre reset");
    engine
        .reset_to_commit(repo, &other_before, ResetMode::Hard)
        .expect("reset");
    engine.checkout_ref(repo, "other").expect("co other3");
    let reset_rec = GitUndoRecord::new(UndoOpKind::Reset, "Undo reset", snap_pre_reset);
    assert!(engine.restore_undo_record(repo, &reset_rec).is_err());

    // 4. Commit while detached, then checkout branch -> Commit undo blocked
    engine
        .run_git(repo, &["checkout", "--detach", &other_before])
        .expect("detach2");
    let snap_detached = engine.capture_head_state(repo).expect("snap detached");
    assert!(snap_detached.is_detached);
    fs::write(repo.join("d.txt"), "detached\n").expect("wd");
    engine.stage_file(repo, "d.txt").expect("sd");
    engine
        .commit(repo, "detached commit", false, false, false)
        .expect("detached c");
    engine.checkout_ref(repo, "main").expect("co main3");
    let detached_rec =
        GitUndoRecord::new(UndoOpKind::Commit, "Undo detached commit", snap_detached);
    assert!(engine.restore_undo_record(repo, &detached_rec).is_err());
}

#[test]
fn test_undo_checkout_with_same_name_file_disambiguates_branch() {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let repo = dir.path();
    let mut engine = init_temp_git_repo(repo);

    engine
        .create_branch(repo, "foo", "main", true)
        .expect("create foo");
    fs::write(repo.join("foo"), "file named foo\n").expect("write foo");
    engine.stage_file(repo, "foo").expect("stage foo");
    engine
        .commit(repo, "add file foo", false, false, false)
        .expect("commit foo");

    let snap_foo = engine.capture_head_state(repo).expect("snap foo");
    engine.checkout_ref(repo, "main").expect("co main");

    let rec = GitUndoRecord::new(UndoOpKind::Checkout, "Undo checkout", snap_foo);
    engine
        .restore_undo_record(repo, &rec)
        .expect("undo checkout to branch foo despite file foo");
    let cur = engine
        .run_git(repo, &["symbolic-ref", "--short", "HEAD"])
        .expect("head")
        .trim()
        .to_string();
    assert_eq!(cur, "foo");
}

#[test]
fn test_undo_post_head_oid_blocks_clobbering_newer_commits_and_detached_root_keeps_head_file() {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let repo = dir.path();
    let mut engine = init_temp_git_repo(repo);

    // 1. Merge followed by a subsequent commit: undo merge MUST refuse to reset --hard over newer commit!
    engine
        .create_branch(repo, "feat/m", "main", true)
        .expect("create feat/m");
    fs::write(repo.join("m.txt"), "merged\n").expect("write m");
    engine.stage_file(repo, "m.txt").expect("stage m");
    engine
        .commit(repo, "feat commit", false, false, false)
        .expect("commit m");
    engine.checkout_ref(repo, "main").expect("co main");

    let snap_pre_merge = engine.capture_head_state(repo).expect("snap pre merge");
    engine
        .merge_branch(repo, "feat/m", true, false)
        .expect("merge feat/m");
    let merge_head_oid = engine
        .run_git(repo, &["rev-parse", "--verify", "HEAD"])
        .expect("merge head")
        .trim()
        .to_string();
    let merge_rec = GitUndoRecord::new(UndoOpKind::Merge, "Undo merge", snap_pre_merge)
        .with_post_head_oid(Some(merge_head_oid));

    // User creates a brand-new commit AFTER the merge
    fs::write(repo.join("important.txt"), "do not lose me\n").expect("write important");
    engine.stage_file(repo, "important.txt").expect("stage important");
    engine
        .commit(repo, "important subsequent commit", false, false, false)
        .expect("commit important");
    let newer_oid = engine
        .run_git(repo, &["rev-parse", "--verify", "HEAD"])
        .expect("newer head")
        .trim()
        .to_string();

    let err = engine
        .restore_undo_record(repo, &merge_rec)
        .expect_err("undo merge must fail when HEAD has moved past post_head_oid");
    assert!(err.to_string().contains("HEAD has moved"));
    assert_eq!(
        engine
            .run_git(repo, &["rev-parse", "--verify", "HEAD"])
            .expect("head preserved")
            .trim(),
        newer_oid
    );
    assert!(repo.join("important.txt").is_file());

    // 2. Detached root commit undo must NEVER delete `.git/HEAD`
    let root_dir = tempfile::TempDir::new().expect("root dir");
    let root_repo = root_dir.path();
    let mut root_eng = GitEngine::new();
    root_eng.run_git(root_repo, &["init", "-b", "main"]).expect("init");
    root_eng.run_git(root_repo, &["config", "user.name", "Test"]).expect("name");
    root_eng.run_git(root_repo, &["config", "user.email", "t@example.com"]).expect("email");
    fs::write(root_repo.join("r.txt"), "root\n").expect("write r");
    root_eng.stage_file(root_repo, "r.txt").expect("stage r");
    root_eng.commit(root_repo, "root", false, false, false).expect("commit root");
    let root_oid = root_eng
        .run_git(root_repo, &["rev-parse", "HEAD"])
        .expect("root oid")
        .trim()
        .to_string();
    root_eng
        .run_git(root_repo, &["checkout", "--detach", &root_oid])
        .expect("detach at root");

    let detached_unborn_rec = GitUndoRecord::new(
        UndoOpKind::Commit,
        "Undo detached root",
        GitUndoSnapshot {
            head_oid: None,
            head_branch: None,
            is_detached: true,
        },
    );
    assert!(root_eng.restore_undo_record(root_repo, &detached_unborn_rec).is_err());
    assert!(
        root_repo.join(".git/HEAD").is_file(),
        ".git/HEAD must never be deleted!"
    );
}
