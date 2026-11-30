use std::collections::HashSet;
use std::path::{Path, PathBuf};

use cg_git::{
    ActiveGitOperation, GitEngine, GitUndoRecord, GitUndoSnapshot, ResetMode, UndoOpKind,
};

use crate::worker::LocalGitOp;

pub(crate) struct PreOpUndoCapture {
    pub(crate) repo: PathBuf,
    pub(crate) kind: UndoOpKind,
    pub(crate) description: String,
    pub(crate) snapshot: GitUndoSnapshot,
    pub(crate) target_branch: Option<String>,
    pub(crate) target_oid: Option<String>,
    pub(crate) affected_paths: Vec<String>,
    pub(crate) was_staged: bool,
    pub(crate) message_backup: Option<String>,
    pub(crate) reset_mode: Option<ResetMode>,
    pub(crate) pre_staged_paths: Vec<String>,
}

pub(crate) fn read_staged_paths(engine: &mut GitEngine, repo: &Path) -> Vec<String> {
    let Ok(bytes) = engine.run_git_bytes(
        repo,
        &["-c", "core.quotePath=false", "diff", "--cached", "--name-only", "-z"],
    ) else {
        return Vec::new();
    };
    bytes
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect()
}

fn first_line_preview(msg: &str) -> String {
    let first = msg.lines().next().unwrap_or("").trim();
    if first.chars().count() > 48 {
        let prefix: String = first.chars().take(45).collect();
        format!("{prefix}...")
    } else {
        first.to_string()
    }
}

pub(crate) fn capture_pre_op_undo_context(
    engine: &mut GitEngine,
    op: &LocalGitOp,
) -> Option<PreOpUndoCapture> {
    match op {
        LocalGitOp::Commit {
            repo,
            message,
            amend,
            ..
        } => {
            let snapshot = engine.capture_head_state(repo).ok()?;
            if *amend {
                snapshot.head_oid.as_ref()?;
                let prev_msg = engine
                    .run_git(repo, &["log", "-1", "--format=%B"])
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                Some(PreOpUndoCapture {
                    repo: repo.clone(),
                    kind: UndoOpKind::Amend,
                    description: prev_msg.as_deref().map(first_line_preview).unwrap_or_default(),
                    snapshot,
                    target_branch: None,
                    target_oid: None,
                    affected_paths: Vec::new(),
                    was_staged: false,
                    message_backup: prev_msg,
                    reset_mode: None,
                    pre_staged_paths: Vec::new(),
                })
            } else {
                Some(PreOpUndoCapture {
                    repo: repo.clone(),
                    kind: UndoOpKind::Commit,
                    description: first_line_preview(message),
                    snapshot,
                    target_branch: None,
                    target_oid: None,
                    affected_paths: Vec::new(),
                    was_staged: false,
                    message_backup: Some(message.clone()),
                    reset_mode: None,
                    pre_staged_paths: Vec::new(),
                })
            }
        }
        LocalGitOp::JournalRewordHead { repo, .. } => {
            let snapshot = engine.capture_head_state(repo).ok()?;
            snapshot.head_oid.as_ref()?;
            let prev_msg = engine
                .run_git(repo, &["log", "-1", "--format=%B"])
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            Some(PreOpUndoCapture {
                repo: repo.clone(),
                kind: UndoOpKind::Amend,
                description: prev_msg.as_deref().map(first_line_preview).unwrap_or_default(),
                snapshot,
                target_branch: None,
                target_oid: None,
                affected_paths: Vec::new(),
                was_staged: false,
                message_backup: prev_msg,
                reset_mode: None,
                pre_staged_paths: Vec::new(),
            })
        }
        LocalGitOp::CheckoutWithAutostash { repo, target, .. } => {
            let snapshot = engine.capture_head_state(repo).ok()?;
            Some(PreOpUndoCapture {
                repo: repo.clone(),
                kind: UndoOpKind::Checkout,
                description: target.clone(),
                snapshot,
                target_branch: Some(target.clone()),
                target_oid: None,
                affected_paths: Vec::new(),
                was_staged: false,
                message_backup: None,
                reset_mode: None,
                pre_staged_paths: Vec::new(),
            })
        }
        LocalGitOp::StageFile { repo, path } => Some(PreOpUndoCapture {
            repo: repo.clone(),
            kind: UndoOpKind::Stage,
            description: path.clone(),
            snapshot: GitUndoSnapshot::default(),
            target_branch: None,
            target_oid: None,
            affected_paths: vec![path.clone()],
            was_staged: false,
            message_backup: None,
            reset_mode: None,
            pre_staged_paths: Vec::new(),
        }),
        LocalGitOp::StageFiles { repo, paths } if !paths.is_empty() => Some(PreOpUndoCapture {
            repo: repo.clone(),
            kind: UndoOpKind::Stage,
            description: format!("{} file(s)", paths.len()),
            snapshot: GitUndoSnapshot::default(),
            target_branch: None,
            target_oid: None,
            affected_paths: paths.clone(),
            was_staged: false,
            message_backup: None,
            reset_mode: None,
            pre_staged_paths: Vec::new(),
        }),
        LocalGitOp::StageAll { repo } => {
            let pre_staged = read_staged_paths(engine, repo);
            Some(PreOpUndoCapture {
                repo: repo.clone(),
                kind: UndoOpKind::Stage,
                description: "all".to_string(),
                snapshot: GitUndoSnapshot::default(),
                target_branch: None,
                target_oid: None,
                affected_paths: Vec::new(),
                was_staged: false,
                message_backup: None,
                reset_mode: None,
                pre_staged_paths: pre_staged,
            })
        }
        _ => capture_unstage_branch_merge_reset(engine, op),
    }
}

fn capture_unstage_branch_merge_reset(
    engine: &mut GitEngine,
    op: &LocalGitOp,
) -> Option<PreOpUndoCapture> {
    match op {
        LocalGitOp::UnstageFile { repo, path } => Some(PreOpUndoCapture {
            repo: repo.clone(),
            kind: UndoOpKind::Unstage,
            description: path.clone(),
            snapshot: GitUndoSnapshot::default(),
            target_branch: None,
            target_oid: None,
            affected_paths: vec![path.clone()],
            was_staged: true,
            message_backup: None,
            reset_mode: None,
            pre_staged_paths: Vec::new(),
        }),
        LocalGitOp::UnstageFiles { repo, paths } if !paths.is_empty() => Some(PreOpUndoCapture {
            repo: repo.clone(),
            kind: UndoOpKind::Unstage,
            description: format!("{} file(s)", paths.len()),
            snapshot: GitUndoSnapshot::default(),
            target_branch: None,
            target_oid: None,
            affected_paths: paths.clone(),
            was_staged: true,
            message_backup: None,
            reset_mode: None,
            pre_staged_paths: Vec::new(),
        }),
        LocalGitOp::UnstageAll { repo } => {
            let staged = read_staged_paths(engine, repo);
            if staged.is_empty() {
                return None;
            }
            Some(PreOpUndoCapture {
                repo: repo.clone(),
                kind: UndoOpKind::Unstage,
                description: format!("{} file(s)", staged.len()),
                snapshot: GitUndoSnapshot::default(),
                target_branch: None,
                target_oid: None,
                affected_paths: staged,
                was_staged: true,
                message_backup: None,
                reset_mode: None,
                pre_staged_paths: Vec::new(),
            })
        }
        LocalGitOp::DeleteBranch { repo, name, .. } => {
            let oid = engine
                .run_git(
                    repo,
                    &["rev-parse", "--verify", &format!("refs/heads/{name}")],
                )
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())?;
            Some(PreOpUndoCapture {
                repo: repo.clone(),
                kind: UndoOpKind::BranchDelete,
                description: name.clone(),
                snapshot: GitUndoSnapshot::default(),
                target_branch: Some(name.clone()),
                target_oid: Some(oid),
                affected_paths: Vec::new(),
                was_staged: false,
                message_backup: None,
                reset_mode: None,
                pre_staged_paths: Vec::new(),
            })
        }
        LocalGitOp::MergeBranch { repo, branch, .. }
        | LocalGitOp::MergeWithOptions { repo, branch, .. } => {
            let snapshot = engine.capture_head_state(repo).ok()?;
            Some(PreOpUndoCapture {
                repo: repo.clone(),
                kind: UndoOpKind::Merge,
                description: branch.clone(),
                snapshot,
                target_branch: Some(branch.clone()),
                target_oid: None,
                affected_paths: Vec::new(),
                was_staged: false,
                message_backup: None,
                reset_mode: None,
                pre_staged_paths: Vec::new(),
            })
        }
        LocalGitOp::ResetToCommit { repo, oid, mode } => {
            let snapshot = engine.capture_head_state(repo).ok()?;
            snapshot.head_oid.as_ref()?;
            Some(PreOpUndoCapture {
                repo: repo.clone(),
                kind: UndoOpKind::Reset,
                description: oid.chars().take(8).collect(),
                snapshot,
                target_branch: None,
                target_oid: Some(oid.clone()),
                affected_paths: Vec::new(),
                was_staged: false,
                message_backup: None,
                reset_mode: Some(*mode),
                pre_staged_paths: Vec::new(),
            })
        }
        LocalGitOp::ResetRefWithMode { repo, target, mode } => {
            let snapshot = engine.capture_head_state(repo).ok()?;
            snapshot.head_oid.as_ref()?;
            Some(PreOpUndoCapture {
                repo: repo.clone(),
                kind: UndoOpKind::Reset,
                description: target.clone(),
                snapshot,
                target_branch: None,
                target_oid: Some(target.clone()),
                affected_paths: Vec::new(),
                was_staged: false,
                message_backup: None,
                reset_mode: Some(*mode),
                pre_staged_paths: Vec::new(),
            })
        }
        _ => None,
    }
}

pub(crate) fn finalize_undo_record(
    engine: &mut GitEngine,
    pre: Option<PreOpUndoCapture>,
    op_ok: bool,
) -> Option<GitUndoRecord> {
    let mut cap = pre?;
    let post_head_oid = if cap.kind == UndoOpKind::Merge {
        let merge_active =
            GitEngine::detect_active_operation(&cap.repo) == ActiveGitOperation::Merging;
        let after_head = op_ok
            .then(|| {
                engine
                    .capture_head_state(&cap.repo)
                    .ok()
                    .and_then(|s| s.head_oid)
            })
            .flatten();
        let head_changed = op_ok && after_head != cap.snapshot.head_oid;
        if !merge_active && !head_changed {
            return None;
        }
        after_head
    } else if !op_ok {
        return None;
    } else if matches!(
        cap.kind,
        UndoOpKind::Commit | UndoOpKind::Amend | UndoOpKind::Checkout | UndoOpKind::Reset
    ) {
        engine
            .capture_head_state(&cap.repo)
            .ok()
            .and_then(|s| s.head_oid)
    } else {
        None
    };

    if cap.kind == UndoOpKind::Stage && cap.affected_paths.is_empty() {
        let before: HashSet<String> = cap.pre_staged_paths.iter().cloned().collect();
        let after = read_staged_paths(engine, &cap.repo);
        let newly_staged: Vec<String> = after
            .into_iter()
            .filter(|p| !before.contains(p))
            .collect();
        if newly_staged.is_empty() {
            return None;
        }
        cap.description = format!("{} file(s)", newly_staged.len());
        cap.affected_paths = newly_staged;
    }

    let mut rec =
        GitUndoRecord::new(cap.kind, cap.description, cap.snapshot).with_post_head_oid(post_head_oid);
    rec.target_branch = cap.target_branch;
    rec.target_oid = cap.target_oid;
    rec.affected_paths = cap.affected_paths;
    rec.was_staged = cap.was_staged;
    rec.message_backup = cap.message_backup;
    rec.reset_mode = cap.reset_mode;
    Some(rec)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn init_repo(dir: &Path) -> GitEngine {
        let mut engine = GitEngine::new();
        engine.run_git(dir, &["init", "-b", "main"]).unwrap();
        engine.run_git(dir, &["config", "user.name", "Tester"]).unwrap();
        engine
            .run_git(dir, &["config", "user.email", "t@example.org"])
            .unwrap();
        fs::write(dir.join("base.txt"), "base\n").unwrap();
        engine.stage_all(dir).unwrap();
        engine.commit(dir, "base", false, false, false).unwrap();
        engine
    }

    #[test]
    fn capture_and_restore_commit_and_stage_roundtrip() {
        let tmp = TempDir::new().unwrap();
        let repo = tmp.path();
        let mut engine = init_repo(repo);

        fs::write(repo.join("new.txt"), "hello\n").unwrap();
        let stage_op = LocalGitOp::StageAll {
            repo: repo.to_path_buf(),
        };
        let pre_stage = capture_pre_op_undo_context(&mut engine, &stage_op);
        engine.stage_all(repo).unwrap();
        let stage_rec = finalize_undo_record(&mut engine, pre_stage, true).expect("stage record");
        assert_eq!(stage_rec.kind, UndoOpKind::Stage);
        assert_eq!(stage_rec.affected_paths, vec!["new.txt".to_string()]);

        let commit_op = LocalGitOp::Commit {
            repo: repo.to_path_buf(),
            message: "feat: add new".to_string(),
            amend: false,
            signoff: false,
            allow_empty: false,
            gpg_sign: false,
            no_verify: false,
        };
        let pre_commit = capture_pre_op_undo_context(&mut engine, &commit_op);
        engine
            .commit(repo, "feat: add new", false, false, false)
            .unwrap();
        let commit_rec =
            finalize_undo_record(&mut engine, pre_commit, true).expect("commit record");
        assert_eq!(commit_rec.kind, UndoOpKind::Commit);
        assert_eq!(commit_rec.message_backup.as_deref(), Some("feat: add new"));

        engine.restore_undo_record(repo, &commit_rec).unwrap();
        assert_eq!(read_staged_paths(&mut engine, repo), vec!["new.txt".to_string()]);
        engine.restore_undo_record(repo, &stage_rec).unwrap();
        assert!(read_staged_paths(&mut engine, repo).is_empty());
    }

    #[test]
    fn unstage_all_on_empty_index_returns_none() {
        let tmp = TempDir::new().unwrap();
        let repo = tmp.path();
        let mut engine = init_repo(repo);
        let op = LocalGitOp::UnstageAll {
            repo: repo.to_path_buf(),
        };
        assert!(capture_pre_op_undo_context(&mut engine, &op).is_none());
    }

    #[test]
    fn capture_and_restore_mixed_reset_roundtrip() {
        let tmp = TempDir::new().unwrap();
        let repo = tmp.path();
        let mut engine = init_repo(repo);
        let c1 = engine
            .run_git(repo, &["rev-parse", "HEAD"])
            .unwrap()
            .trim()
            .to_string();

        fs::write(repo.join("base.txt"), "v2\n").unwrap();
        engine.stage_all(repo).unwrap();
        engine.commit(repo, "c2", false, false, false).unwrap();
        let c2 = engine
            .run_git(repo, &["rev-parse", "HEAD"])
            .unwrap()
            .trim()
            .to_string();

        let reset_op = LocalGitOp::ResetRefWithMode {
            repo: repo.to_path_buf(),
            target: c1.clone(),
            mode: ResetMode::Mixed,
        };
        let pre = capture_pre_op_undo_context(&mut engine, &reset_op);
        engine
            .reset_to_commit(repo, &c1, ResetMode::Mixed)
            .unwrap();
        let rec = finalize_undo_record(&mut engine, pre, true).expect("mixed reset record");
        assert_eq!(rec.kind, UndoOpKind::Reset);
        assert_eq!(rec.reset_mode, Some(ResetMode::Mixed));

        engine.restore_undo_record(repo, &rec).unwrap();
        let head_after = engine
            .run_git(repo, &["rev-parse", "HEAD"])
            .unwrap()
            .trim()
            .to_string();
        assert_eq!(head_after, c2);
        assert!(
            engine
                .run_git(repo, &["status", "--porcelain"])
                .unwrap()
                .trim()
                .is_empty()
        );
    }
}
