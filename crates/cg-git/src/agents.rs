use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::{CommitNode, GitEngine, validate_ref_name};

/// An isolated Coding Agent session running on its own Git Worktree & dedicated branch.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentSession {
    pub slug: String,
    pub branch: String,
    pub worktree_path: PathBuf,
    pub base_ref: String,
    pub commit_count: usize,
    pub head_oid: String,
    pub is_dirty: bool,
    pub commits: Vec<CommitNode>,
}

fn sanitize_task_slug(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.trim().to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= 36 {
            break;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "task".to_string()
    } else {
        trimmed
    }
}

impl GitEngine {
    /// Directory where CleverGit stores isolated coding agent worktrees (sibling to the repo or under temp).
    pub fn agent_worktrees_base_dir(repo: &Path) -> PathBuf {
        let repo_name = repo
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("repo");
        let parent = repo.parent().unwrap_or(repo);
        parent.join(format!(".{repo_name}-clevergit-agents"))
    }

    /// Create an isolated Git worktree and dedicated branch (`<branch_prefix><slug>`) for a Coding Agent.
    pub fn create_agent_worktree(
        &mut self,
        repo: &Path,
        branch_prefix: &str,
        task_name: &str,
        base_ref: &str,
    ) -> Result<AgentSession> {
        let slug = sanitize_task_slug(task_name);
        let prefix = branch_prefix.trim();
        let branch = if prefix.is_empty() {
            format!("agent/{slug}")
        } else {
            format!("{prefix}{slug}")
        };
        let branch = validate_ref_name(&branch)?.to_string();
        let base = validate_ref_name(base_ref.trim())?.to_string();

        let base_dir = Self::agent_worktrees_base_dir(repo);
        std::fs::create_dir_all(&base_dir)
            .with_context(|| format!("Failed to create agent worktrees directory {}", base_dir.display()))?;
        let wt_path = base_dir.join(&slug);
        if wt_path.exists() {
            bail!(
                "Agent worktree '{}' already exists at {}. Choose a different task name or clean it up first.",
                slug,
                wt_path.display()
            );
        }

        let wt_str = wt_path.to_string_lossy().to_string();
        self.run_git(repo, &["worktree", "add", "-b", &branch, &wt_str, &base])?;
        let head_oid = self
            .run_git(&wt_path, &["rev-parse", "--verify", "HEAD"])
            .unwrap_or_default()
            .trim()
            .to_string();

        Ok(AgentSession {
            slug,
            branch,
            worktree_path: wt_path,
            base_ref: base,
            commit_count: 0,
            head_oid,
            is_dirty: false,
            commits: Vec::new(),
        })
    }

    /// List all active Coding Agent worktree sessions for `repo` matching `branch_prefix`.
    pub fn list_agent_sessions(
        &mut self,
        repo: &Path,
        branch_prefix: &str,
    ) -> Result<Vec<AgentSession>> {
        let prefix = if branch_prefix.trim().is_empty() {
            "agent/"
        } else {
            branch_prefix.trim()
        };
        let worktrees = self.load_worktrees(repo)?;
        let default_base = self
            .run_git(repo, &["symbolic-ref", "--short", "HEAD"])
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "HEAD".to_string());

        let mut sessions = Vec::new();
        for wt in worktrees {
            let br = wt.branch.trim_start_matches("refs/heads/");
            if !br.starts_with(prefix) {
                continue;
            }
            let slug = br.strip_prefix(prefix).unwrap_or(br).to_string();
            let wt_path = PathBuf::from(&wt.path);
            let is_dirty = wt_path.is_dir()
                && !self
                    .run_git(&wt_path, &["status", "--porcelain"])
                    .unwrap_or_default()
                    .trim()
                    .is_empty();
            let range = format!("{default_base}..{br}");
            let commits = self
                .load_commits_for_revs(repo, &[range], 40, None, None)
                .unwrap_or_default();
            sessions.push(AgentSession {
                slug,
                branch: br.to_string(),
                worktree_path: wt_path,
                base_ref: default_base.clone(),
                commit_count: commits.len(),
                head_oid: wt.head_oid,
                is_dirty,
                commits,
            });
        }
        Ok(sessions)
    }

    /// Execute a coding agent CLI (`agy`, `claude`, `codex`, or custom) inside an isolated worktree directory.
    pub fn run_coding_agent_in_worktree(
        worktree_path: &Path,
        program: &str,
        prompt: &str,
    ) -> Result<String> {
        let prog = program.trim();
        if prog.is_empty() {
            bail!("Coding agent command cannot be empty.");
        }
        if prompt.trim().is_empty() {
            bail!("Task prompt cannot be empty.");
        }
        if !worktree_path.is_dir() {
            bail!("Agent worktree does not exist: {}", worktree_path.display());
        }

        let resolved_prog = if prog == "agy"
            && let Ok(home) = std::env::var("HOME")
        {
            let candidate = PathBuf::from(format!("{home}/.local/bin/agy"));
            if candidate.exists() {
                candidate.to_string_lossy().to_string()
            } else {
                prog.to_string()
            }
        } else {
            prog.to_string()
        };
        let lower = prog.to_ascii_lowercase();
        let mut cmd = Command::new(&resolved_prog);
        cmd.current_dir(worktree_path).stdin(Stdio::null());
        if let Ok(home) = std::env::var("HOME") {
            let cur_path = std::env::var("PATH").unwrap_or_default();
            cmd.env("PATH", format!("{home}/.local/bin:{cur_path}"));
        }
        if lower.ends_with("claude") || lower.ends_with("claude.exe") {
            cmd.args(["-p", "--", prompt]);
        } else if lower.ends_with("codex") || lower.ends_with("codex.exe") {
            cmd.args(["exec", "--", prompt]);
        } else if lower.ends_with("agy") || lower.ends_with("agy.exe") {
            cmd.args(["-p", prompt]);
        } else {
            cmd.args(["--", prompt]);
        }

        let output = cmd
            .output()
            .with_context(|| format!("Failed to execute coding agent CLI '{prog}'"))?;
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if !output.status.success() {
            bail!(
                "Agent '{prog}' exited with {}: {}",
                output.status,
                if !stderr.is_empty() { stderr } else { stdout }
            );
        }
        if !stdout.is_empty() {
            Ok(stdout)
        } else if !stderr.is_empty() {
            Ok(stderr)
        } else {
            Ok(format!("Agent '{prog}' finished cleanly in {}", worktree_path.display()))
        }
    }

    /// Remove an agent's isolated worktree and optionally delete its dedicated branch.
    pub fn cleanup_agent_worktree(
        &mut self,
        repo: &Path,
        worktree_path: &Path,
        branch: &str,
        delete_branch: bool,
    ) -> Result<String> {
        let _ = self.remove_worktree(repo, worktree_path, true)?;
        let _ = self.prune_worktree(repo);
        if delete_branch && !branch.trim().is_empty() {
            let _ = self.delete_branch(repo, branch.trim(), true);
        }
        Ok(format!("Cleaned up agent worktree for branch '{branch}'"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn test_run_coding_agent_in_worktree_closes_stdin_and_passes_double_dash() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::TempDir::new().expect("tempdir");
        let wt = dir.path().join("wt");
        std::fs::create_dir_all(&wt).expect("mkdir wt");

        for bin_name in ["claude", "codex", "custom-agent"] {
            let script_path = dir.path().join(bin_name);
            // `cat` consumes stdin immediately (proving Stdio::null() does not hang), then prints argv
            let script = "#!/bin/sh\ncat >/dev/null\nprintf '%s|' \"$@\"\n";
            std::fs::write(&script_path, script).expect("write mock agent");
            std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755))
                .expect("chmod");

            let out = GitEngine::run_coding_agent_in_worktree(
                &wt,
                script_path.to_str().unwrap(),
                "--dangerous-flag-looking-prompt",
            )
            .expect("run mock coding agent");
            assert!(
                out.contains("--|--dangerous-flag-looking-prompt|"),
                "expected `--` separator before prompt for {bin_name}, got: {out}"
            );
        }
    }
}
