use std::collections::HashMap;
use std::path::Path;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::{
    CloneAuth, CommitNode, FileChangeKind, FileStatusEntry, GitEngine, SubmoduleEntry,
    validate_ref_name,
};

/// A single Git LFS file lock entry (`git lfs locks --json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LfsLockInfo {
    pub id: String,
    pub path: String,
    pub owner: String,
    pub locked_at: String,
}

/// Summary of Git LFS configuration, tracked patterns, tracked files, and locks for a repository.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LfsRepoStatus {
    pub installed: bool,
    pub version: String,
    pub tracked_patterns: Vec<String>,
    pub tracked_files: Vec<String>,
    pub locks: Vec<LfsLockInfo>,
}

impl LfsRepoStatus {
    pub fn is_lfs_file(&self, path: &str) -> bool {
        self.tracked_files.iter().any(|p| p == path)
    }

    pub fn lock_owner(&self, path: &str) -> Option<&str> {
        self.locks
            .iter()
            .find(|l| l.path == path)
            .map(|l| l.owner.as_str())
    }
}

/// Detected Gerrit code-review remote metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GerritRemoteInfo {
    pub remote_name: String,
    pub default_branch: String,
    pub host: String,
}

/// A Working Tree file belonging to an active Git submodule (for SmartGit's unified recursive view).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubmoduleFileEntry {
    pub submodule_path: String,
    pub entry: FileStatusEntry,
}

impl GitEngine {
    // =========================================================================
    // Git LFS Operations
    // =========================================================================

    pub fn load_lfs_status(&mut self, repo: &Path) -> LfsRepoStatus {
        self.load_lfs_status_inner(repo, true)
    }

    pub fn load_lfs_status_remote(&mut self, repo: &Path) -> LfsRepoStatus {
        self.load_lfs_status_inner(repo, false)
    }

    fn load_lfs_status_inner(&mut self, repo: &Path, local_only: bool) -> LfsRepoStatus {
        let mut status = LfsRepoStatus::default();
        // Parse `.gitattributes` for `filter=lfs` patterns first (zero subprocess cost if absent)
        if let Ok(attrs) = std::fs::read_to_string(repo.join(".gitattributes")) {
            for line in attrs.lines() {
                let t = line.trim();
                if t.is_empty() || t.starts_with('#') {
                    continue;
                }
                if t.contains("filter=lfs")
                    && let Some(pat) = t.split_whitespace().next()
                {
                    status.tracked_patterns.push(pat.to_string());
                }
            }
        }

        if local_only && status.tracked_patterns.is_empty() {
            return status;
        }

        if let Ok(ver) = self.run_git(repo, &["lfs", "version"]) {
            let trimmed = ver.trim();
            if !trimmed.is_empty() {
                status.installed = true;
                status.version = trimmed.lines().next().unwrap_or(trimmed).to_string();
            }
        }

        if !status.installed {
            return status;
        }

        if let Ok(ls_out) = self.run_git(repo, &["lfs", "ls-files", "-n"]) {
            status.tracked_files = ls_out
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect();
        }

        let lock_args: &[&str] = if local_only {
            &["lfs", "locks", "--local", "--json"]
        } else {
            &["lfs", "locks", "--json"]
        };
        if let Ok(locks_json) = self.run_git(repo, lock_args)
            && let Ok(val) = serde_json::from_str::<serde_json::Value>(&locks_json)
            && let Some(arr) = val.as_array()
        {
            for item in arr {
                let id = item
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                let path = item
                    .get("path")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                let owner = item
                    .get("owner")
                    .and_then(|o| o.get("name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown")
                    .to_string();
                let locked_at = item
                    .get("locked_at")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                if !path.is_empty() {
                    status.locks.push(LfsLockInfo {
                        id,
                        path,
                        owner,
                        locked_at,
                    });
                }
            }
        }

        status
    }

    pub fn lfs_install(&mut self, repo: &Path) -> Result<String> {
        self.run_git(repo, &["lfs", "install", "--local"])
    }

    pub fn lfs_track(&mut self, repo: &Path, pattern: &str) -> Result<String> {
        let pat = pattern.trim();
        if pat.is_empty() {
            bail!("LFS track pattern cannot be empty.");
        }
        self.run_git(repo, &["lfs", "track", pat])
    }

    pub fn lfs_untrack(&mut self, repo: &Path, pattern: &str) -> Result<String> {
        let pat = pattern.trim();
        if pat.is_empty() {
            bail!("LFS untrack pattern cannot be empty.");
        }
        self.run_git(repo, &["lfs", "untrack", pat])
    }

    pub fn lfs_lock(&mut self, repo: &Path, path: &str) -> Result<String> {
        let p = path.trim();
        if p.is_empty() {
            bail!("File path is required for LFS lock.");
        }
        self.run_git(repo, &["lfs", "lock", "--", p])
    }

    pub fn lfs_unlock(&mut self, repo: &Path, path: &str, force: bool) -> Result<String> {
        let p = path.trim();
        if p.is_empty() {
            bail!("File path is required for LFS unlock.");
        }
        if force {
            self.run_git(repo, &["lfs", "unlock", "--force", "--", p])
        } else {
            self.run_git(repo, &["lfs", "unlock", "--", p])
        }
    }

    pub fn lfs_pull(&mut self, repo: &Path) -> Result<String> {
        self.run_git(repo, &["lfs", "pull"])
    }

    pub fn lfs_fetch(&mut self, repo: &Path) -> Result<String> {
        self.run_git(repo, &["lfs", "fetch"])
    }

    // =========================================================================
    // Push to Gerrit (`refs/for/<branch>`)
    // =========================================================================

    pub fn detect_gerrit_remote(&mut self, repo: &Path) -> Option<GerritRemoteInfo> {
        // 1. Check `.gitreview` file (standard Gerrit convention)
        let gitreview_path = repo.join(".gitreview");
        if let Ok(text) = std::fs::read_to_string(&gitreview_path) {
            let mut host = String::new();
            let mut remote_name = "gerrit".to_string();
            let mut default_branch = "main".to_string();
            for line in text.lines() {
                let t = line.trim();
                if let Some((k, v)) = t.split_once('=') {
                    match k.trim().to_ascii_lowercase().as_str() {
                        "host" => host = v.trim().to_string(),
                        "defaultremote" => remote_name = v.trim().to_string(),
                        "defaultbranch" => default_branch = v.trim().to_string(),
                        _ => {}
                    }
                }
            }
            if !host.is_empty() {
                return Some(GerritRemoteInfo {
                    remote_name,
                    default_branch,
                    host,
                });
            }
        }

        // 2. Inspect remotes for Gerrit markers (`gerrit` name/URL or port 29418)
        let remotes_raw = self.run_git(repo, &["remote", "-v"]).ok()?;
        for line in remotes_raw.lines() {
            let mut parts = line.split_whitespace();
            let Some(name) = parts.next() else {
                continue;
            };
            let Some(url) = parts.next() else {
                continue;
            };
            let lower_name = name.to_ascii_lowercase();
            let lower_url = url.to_ascii_lowercase();
            if lower_name.contains("gerrit")
                || lower_url.contains("gerrit")
                || lower_url.contains(":29418")
                || lower_url.contains(".googlesource.com")
            {
                let cur_branch = self
                    .run_git(repo, &["symbolic-ref", "--short", "HEAD"])
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "main".to_string());
                return Some(GerritRemoteInfo {
                    remote_name: name.to_string(),
                    default_branch: cur_branch,
                    host: cg_core::extract_url_host(url),
                });
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub fn push_to_gerrit_with_auth(
        &mut self,
        repo: &Path,
        remote: &str,
        target_branch: &str,
        topic: Option<&str>,
        reviewers: &[String],
        wip: bool,
        auth: Option<&CloneAuth>,
    ) -> Result<String> {
        let remote = validate_ref_name(remote.trim())?;
        let target_branch = validate_ref_name(target_branch.trim())?;
        let mut opts = Vec::new();
        if let Some(t) = topic.map(str::trim).filter(|s| !s.is_empty()) {
            opts.push(format!("topic={t}"));
        }
        if wip {
            opts.push("wip".to_string());
        }
        for rev in reviewers {
            let r = rev.trim();
            if !r.is_empty() {
                opts.push(format!("r={r}"));
            }
        }
        let refspec = if opts.is_empty() {
            format!("HEAD:refs/for/{target_branch}")
        } else {
            format!("HEAD:refs/for/{target_branch}%{}", opts.join(","))
        };
        self.run_remote_git_with_auth(repo, &["push", remote, &refspec], auth)
    }

    // =========================================================================
    // Commit Overlap Batch Loader, Bugtraq Config, Recursive Submodules, Journal Aux
    // =========================================================================

    /// Load the list of files touched by the latest `limit` commits in a single fast Git call
    /// (powers SmartGit's Commit Overlap column).
    pub fn load_commits_touched_files(
        &mut self,
        repo: &Path,
        limit: usize,
    ) -> HashMap<String, Vec<String>> {
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        let limit_str = limit.clamp(10, 400).to_string();
        let Ok(out) = self.run_git(
            repo,
            &[
                "log",
                "--all",
                "--no-renames",
                "--name-only",
                "--format=___CG_OID___%H",
                "-n",
                &limit_str,
            ],
        ) else {
            return map;
        };
        let mut current_oid: Option<String> = None;
        for line in out.lines() {
            let t = line.trim();
            if let Some(oid) = t.strip_prefix("___CG_OID___") {
                current_oid = Some(oid.trim().to_string());
                map.entry(oid.trim().to_string()).or_default();
            } else if !t.is_empty()
                && let Some(ref oid) = current_oid
            {
                map.entry(oid.clone()).or_default().push(t.to_string());
            }
        }
        map
    }

    /// Read `bugtraq.*` issue-linking rules from the repository's `.git/config`.
    pub fn load_bugtraq_config(&mut self, repo: &Path) -> Vec<cg_core::BugtraqRule> {
        let Ok(raw) = self.run_git(repo, &["config", "--get-regexp", "^bugtraq\\."]) else {
            return Vec::new();
        };
        cg_core::parse_bugtraq_git_config(&raw)
    }

    /// Load modified/staged/untracked files inside every active submodule for SmartGit's unified recursive view.
    pub fn load_submodule_working_tree_files(
        &mut self,
        repo: &Path,
        submodules: &[SubmoduleEntry],
    ) -> Vec<SubmoduleFileEntry> {
        let mut out = Vec::new();
        for sub in submodules {
            let sub_dir = repo.join(&sub.path);
            if !sub_dir.is_dir() {
                continue;
            }
            let Ok(porcelain) = self.run_git(&sub_dir, &["status", "--porcelain=v1", "-uall"]) else {
                continue;
            };
            for line in porcelain.lines() {
                if line.len() < 4 {
                    continue;
                }
                let bytes = line.as_bytes();
                let x = bytes[0] as char;
                let y = bytes[1] as char;
                let raw_path = line[3..].trim();
                let rel_path = raw_path
                    .split(" -> ")
                    .last()
                    .unwrap_or(raw_path)
                    .trim_matches('"')
                    .to_string();
                let index_status = parse_xy_char(x);
                let worktree_status = parse_xy_char(y);
                let is_conflicted = matches!(
                    (x, y),
                    ('U', _) | (_, 'U') | ('A', 'A') | ('D', 'D')
                );
                out.push(SubmoduleFileEntry {
                    submodule_path: sub.path.clone(),
                    entry: FileStatusEntry {
                        path: format!("{}/{}", sub.path.trim_end_matches('/'), rel_path),
                        orig_path: None,
                        index_status,
                        worktree_status,
                        is_conflicted,
                        is_submodule: true,
                    },
                });
            }
        }
        out
    }

    /// Load commits for the distraction-free Journal view: current branch + upstream + optional auxiliary branch.
    pub fn load_journal_commits_with_aux(
        &mut self,
        repo: &Path,
        aux_branch: Option<&str>,
        limit: usize,
    ) -> Result<Vec<CommitNode>> {
        let mut rev_args: Vec<String> = vec!["HEAD".to_string()];
        if self
            .run_git(repo, &["rev-parse", "--verify", "@{upstream}"])
            .is_ok()
        {
            rev_args.push("@{upstream}".to_string());
        }
        if let Some(aux) = aux_branch.map(str::trim).filter(|s| !s.is_empty())
            && validate_ref_name(aux).is_ok()
            && self.run_git(repo, &["rev-parse", "--verify", aux]).is_ok()
        {
            rev_args.push(aux.to_string());
        }
        self.load_commits_for_revs(repo, &rev_args, limit, None, None)
    }

    /// Load commits filtered by optional branch list, author substring, and file path (`-- <path>`).
    pub fn load_filtered_commits(
        &mut self,
        repo: &Path,
        branches: &[String],
        author: Option<&str>,
        file_path: Option<&str>,
        limit: usize,
    ) -> Result<Vec<CommitNode>> {
        let rev_args: Vec<String> = if branches.is_empty() {
            vec!["--all".to_string()]
        } else {
            branches
                .iter()
                .filter(|b| validate_ref_name(b.trim()).is_ok())
                .cloned()
                .collect()
        };
        self.load_commits_for_revs(repo, &rev_args, limit, author, file_path)
    }
}

fn parse_xy_char(c: char) -> FileChangeKind {
    match c {
        'M' => FileChangeKind::Modified,
        'A' => FileChangeKind::Added,
        'D' => FileChangeKind::Deleted,
        'R' => FileChangeKind::Renamed,
        'C' => FileChangeKind::Copied,
        '?' => FileChangeKind::Untracked,
        '!' => FileChangeKind::Ignored,
        'U' => FileChangeKind::Conflicted,
        _ => FileChangeKind::Clean,
    }
}
