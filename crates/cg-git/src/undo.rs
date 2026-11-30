use std::path::Path;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::{ActiveGitOperation, GitEngine, ResetMode, normalize_repo_rel_posix, validate_ref_name};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UndoOpKind {
    Commit,
    Amend,
    Checkout,
    Stage,
    Unstage,
    BranchDelete,
    Merge,
    Reset,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitUndoSnapshot {
    pub head_oid: Option<String>,
    pub head_branch: Option<String>,
    pub is_detached: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitUndoRecord {
    pub kind: UndoOpKind,
    pub description: String,
    pub snapshot: GitUndoSnapshot,
    pub target_branch: Option<String>,
    pub target_oid: Option<String>,
    pub affected_paths: Vec<String>,
    pub was_staged: bool,
    pub message_backup: Option<String>,
    #[serde(default)]
    pub reset_mode: Option<ResetMode>,
    #[serde(default)]
    pub post_head_oid: Option<String>,
}

impl GitUndoRecord {
    pub fn new(
        kind: UndoOpKind,
        description: impl Into<String>,
        snapshot: GitUndoSnapshot,
    ) -> Self {
        Self {
            kind,
            description: description.into(),
            snapshot,
            target_branch: None,
            target_oid: None,
            affected_paths: Vec::new(),
            was_staged: false,
            message_backup: None,
            reset_mode: None,
            post_head_oid: None,
        }
    }

    pub fn with_post_head_oid(mut self, oid: Option<String>) -> Self {
        self.post_head_oid = oid;
        self
    }
}

impl GitEngine {
    /// Capture current HEAD OID, symbolic branch, and detached status before a Git action.
    pub fn capture_head_state(&mut self, repo: &Path) -> Result<GitUndoSnapshot> {
        if !repo.is_dir() {
            bail!("Repository path not found: {}", repo.display());
        }
        let head_oid = self
            .read_git_stdout_unlogged(repo, &["rev-parse", "--verify", "HEAD"])
            .filter(|s| !s.is_empty());
        let head_branch = self
            .read_git_stdout_unlogged(repo, &["symbolic-ref", "--quiet", "--short", "HEAD"])
            .filter(|s| !s.is_empty());
        let is_detached = head_branch.is_none() && head_oid.is_some();
        Ok(GitUndoSnapshot {
            head_oid,
            head_branch,
            is_detached,
        })
    }

    /// Inspect working tree & index via `status --porcelain=v1 -z`, ignoring untracked/ignored files.
    /// Returns `(has_staged, has_unstaged_tracked, has_conflicts)`.
    fn has_worktree_or_index_changes(&mut self, repo: &Path) -> Result<(bool, bool, bool)> {
        let bytes = self.run_git_bytes(
            repo,
            &["-c", "core.quotePath=false", "status", "--porcelain=v1", "-z"],
        )?;
        let mut has_staged = false;
        let mut has_unstaged_tracked = false;
        let mut has_conflicts = false;

        let mut tokens = bytes.split(|&b| b == 0);
        while let Some(raw) = tokens.next() {
            if raw.is_empty() {
                continue;
            }
            let entry = String::from_utf8_lossy(raw);
            let mut chars = entry.chars();
            let x = chars.next().unwrap_or(' ');
            let y = chars.next().unwrap_or(' ');

            if x == 'R' || x == 'C' || y == 'R' || y == 'C' {
                let _ = tokens.next();
            }

            if (x == '?' && y == '?') || (x == '!' && y == '!') {
                continue;
            }
            if x == 'U' || y == 'U' || (x == 'A' && y == 'A') || (x == 'D' && y == 'D') {
                has_conflicts = true;
                continue;
            }
            if x != ' ' {
                has_staged = true;
            }
            if y != ' ' {
                has_unstaged_tracked = true;
            }
        }

        Ok((has_staged, has_unstaged_tracked, has_conflicts))
    }

    fn verify_undo_head_continuity(
        &self,
        repo: &Path,
        op_label: &str,
        record: &GitUndoRecord,
    ) -> Result<()> {
        let snapshot = &record.snapshot;
        let current_br = self
            .read_git_stdout_unlogged(repo, &["symbolic-ref", "--quiet", "--short", "HEAD"])
            .filter(|s| !s.is_empty());
        if snapshot.is_detached {
            if let Some(cur) = current_br {
                bail!(
                    "Cannot undo {op_label}: HEAD is now on branch '{cur}' instead of detached HEAD."
                );
            }
        } else if let Some(expected_br) = snapshot.head_branch.as_deref()
            && current_br.as_deref() != Some(expected_br)
        {
            let cur_desc = current_br.as_deref().unwrap_or("(detached HEAD)");
            bail!(
                "Cannot undo {op_label}: current branch '{cur_desc}' differs from recorded '{expected_br}'."
            );
        }

        if let Some(expected_post) = record
            .post_head_oid
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let current_oid = self
                .read_git_stdout_unlogged(repo, &["rev-parse", "--verify", "HEAD"])
                .filter(|s| !s.is_empty());
            if current_oid.as_deref() != Some(expected_post) {
                let cur_desc = current_oid.as_deref().unwrap_or("(unborn HEAD)");
                bail!(
                    "Cannot undo {op_label}: HEAD has moved from '{expected_post}' to '{cur_desc}' since the recorded operation."
                );
            }
        }
        Ok(())
    }

    /// Safely restore repository state from a previously recorded `GitUndoRecord`.
    pub fn restore_undo_record(&mut self, repo: &Path, record: &GitUndoRecord) -> Result<String> {
        if !repo.is_dir() {
            bail!("Repository path not found: {}", repo.display());
        }

        match record.kind {
            UndoOpKind::Commit => {
                if Self::detect_active_operation(repo) != ActiveGitOperation::None {
                    bail!("Cannot undo commit while a merge, rebase, or cherry-pick is active.");
                }
                self.verify_undo_head_continuity(repo, "commit", record)?;
                if let Some(prev_oid) = record.snapshot.head_oid.as_deref() {
                    let prev_oid = validate_ref_name(prev_oid)?;
                    self.run_git(repo, &["rev-parse", "--verify", &format!("{prev_oid}^{{commit}}")])?;
                    self.run_git(repo, &["reset", "--soft", prev_oid, "--"])?;
                    Ok(format!("Undid commit (soft reset to {prev_oid})"))
                } else if let Some(br) = record.snapshot.head_branch.as_deref() {
                    let br = validate_ref_name(br)?;
                    self.run_git(repo, &["update-ref", "-d", &format!("refs/heads/{br}")])?;
                    Ok(format!("Undid root commit on branch '{br}'"))
                } else if let Ok(sym) = self.run_git(repo, &["symbolic-ref", "-q", "HEAD"]) {
                    let sym_trimmed = sym.trim();
                    if sym_trimmed.starts_with("refs/heads/") {
                        let sym_ref = validate_ref_name(sym_trimmed)?;
                        self.run_git(repo, &["update-ref", "-d", sym_ref])?;
                        Ok(format!("Undid root commit on '{sym_ref}'"))
                    } else {
                        bail!("Cannot undo root commit on non-branch symbolic ref '{sym_trimmed}'.");
                    }
                } else {
                    bail!(
                        "Cannot undo root commit while HEAD is detached (refusing to delete .git/HEAD)."
                    );
                }
            }
            UndoOpKind::Amend => {
                if Self::detect_active_operation(repo) != ActiveGitOperation::None {
                    bail!("Cannot undo amend while a merge, rebase, or cherry-pick is active.");
                }
                self.verify_undo_head_continuity(repo, "amend", record)?;
                let prev_oid = record
                    .snapshot
                    .head_oid
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("No previous commit OID recorded to undo amend."))?;
                let prev_oid = validate_ref_name(prev_oid)?;
                self.run_git(repo, &["rev-parse", "--verify", &format!("{prev_oid}^{{commit}}")])?;
                self.run_git(repo, &["reset", "--soft", prev_oid, "--"])?;
                Ok(format!("Undid amend (restored {prev_oid})"))
            }
            UndoOpKind::Checkout => {
                if Self::detect_active_operation(repo) != ActiveGitOperation::None {
                    bail!("Cannot undo checkout while a merge, rebase, or cherry-pick is active.");
                }
                if let Some(br) = record.snapshot.head_branch.as_deref()
                    && !record.snapshot.is_detached
                {
                    let br = validate_ref_name(br)?;
                    self.run_git(repo, &["checkout", br, "--"])?;
                    Ok(format!("Switched back to branch '{br}'"))
                } else if let Some(oid) = record.snapshot.head_oid.as_deref() {
                    let oid = validate_ref_name(oid)?;
                    self.run_git(repo, &["rev-parse", "--verify", &format!("{oid}^{{commit}}")])?;
                    self.run_git(repo, &["checkout", "--detach", oid])?;
                    Ok(format!("Checked out detached HEAD at {oid}"))
                } else {
                    bail!("No previous branch or commit recorded to restore checkout.");
                }
            }
            UndoOpKind::Stage => {
                if record.affected_paths.is_empty() {
                    self.unstage_all(repo)?;
                    Ok("Unstaged all staged changes".to_string())
                } else {
                    let normalized: Vec<String> = record
                        .affected_paths
                        .iter()
                        .map(|p| normalize_repo_rel_posix(p))
                        .collect::<Result<Vec<_>>>()?;
                    self.unstage_files(repo, &normalized)?;
                    Ok(format!("Unstaged {} path(s)", normalized.len()))
                }
            }
            UndoOpKind::Unstage => {
                if record.affected_paths.is_empty() {
                    bail!("No affected paths recorded to re-stage.");
                }
                let normalized: Vec<String> = record
                    .affected_paths
                    .iter()
                    .map(|p| normalize_repo_rel_posix(p))
                    .collect::<Result<Vec<_>>>()?;
                self.stage_files(repo, &normalized)?;
                Ok(format!("Re-staged {} path(s)", normalized.len()))
            }
            UndoOpKind::BranchDelete => {
                let br = record
                    .target_branch
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("No deleted branch name recorded."))?;
                let br = validate_ref_name(br)?;
                let oid = record
                    .target_oid
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("No deleted branch commit OID recorded."))?;
                let oid = validate_ref_name(oid)?;
                if self
                    .read_git_stdout_unlogged(
                        repo,
                        &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{br}")],
                    )
                    .is_some()
                {
                    bail!("Branch '{br}' already exists; cannot restore deleted branch.");
                }
                self.run_git(repo, &["rev-parse", "--verify", &format!("{oid}^{{commit}}")])?;
                self.run_git(repo, &["branch", "--", br, oid])?;
                Ok(format!("Restored deleted branch '{br}' at {oid}"))
            }
            UndoOpKind::Merge => {
                if Self::resolve_git_dir(repo).join("MERGE_HEAD").exists() {
                    self.run_git(repo, &["merge", "--abort"])?;
                    return Ok("Aborted in-progress merge".to_string());
                }
                if Self::detect_active_operation(repo) != ActiveGitOperation::None {
                    bail!("Cannot undo merge while another Git operation is active.");
                }
                let prev_oid = record
                    .snapshot
                    .head_oid
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("No pre-merge HEAD OID recorded."))?;
                let prev_oid = validate_ref_name(prev_oid)?;
                self.run_git(repo, &["rev-parse", "--verify", &format!("{prev_oid}^{{commit}}")])?;
                let (staged, unstaged, conflicts) = self.has_worktree_or_index_changes(repo)?;
                if staged || unstaged || conflicts {
                    bail!("Cannot undo merge while working tree or index has uncommitted changes.");
                }
                self.verify_undo_head_continuity(repo, "merge", record)?;
                self.run_git(repo, &["reset", "--hard", prev_oid, "--"])?;
                Ok(format!("Undid merge (reset to {prev_oid})"))
            }
            UndoOpKind::Reset => self.restore_reset_record(repo, record),
        }
    }

    fn restore_reset_record(&mut self, repo: &Path, record: &GitUndoRecord) -> Result<String> {
        if Self::detect_active_operation(repo) != ActiveGitOperation::None {
            bail!("Cannot undo reset while a merge, rebase, or cherry-pick is active.");
        }
        self.verify_undo_head_continuity(repo, "reset", record)?;
        let prev_oid = record
            .snapshot
            .head_oid
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("No pre-reset HEAD OID recorded."))?;
        let prev_oid = validate_ref_name(prev_oid)?;
        self.run_git(repo, &["rev-parse", "--verify", &format!("{prev_oid}^{{commit}}")])?;
        let (staged, unstaged, conflicts) = self.has_worktree_or_index_changes(repo)?;
        if conflicts {
            bail!("Cannot undo reset while working tree has unresolved conflicts.");
        }
        match record.reset_mode {
            Some(ResetMode::Soft) => {
                self.run_git(repo, &["reset", "--soft", prev_oid, "--"])?;
            }
            Some(ResetMode::Mixed) => {
                if staged {
                    bail!("Cannot undo mixed reset while index has staged changes.");
                }
                self.run_git(repo, &["reset", "--mixed", prev_oid, "--"])?;
            }
            _ => {
                if unstaged {
                    bail!("Cannot undo reset while working tree has uncommitted changes.");
                }
                if staged {
                    self.run_git(repo, &["reset", "--soft", prev_oid, "--"])?;
                } else {
                    self.run_git(repo, &["reset", "--hard", prev_oid, "--"])?;
                }
            }
        }
        Ok(format!("Undid reset (restored {prev_oid})"))
    }
}

#[cfg(test)]
#[path = "undo_tests.rs"]
mod tests;
