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
    #[serde(default)]
    pub hooks_initialized: bool,
    pub version: String,
    #[serde(default)]
    pub os_install_hint: String,
    pub tracked_patterns: Vec<String>,
    pub tracked_files: Vec<String>,
    pub locks: Vec<LfsLockInfo>,
}

fn binary_in_path(bin: &str) -> bool {
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(bin);
        if candidate.is_file() {
            return true;
        }
        #[cfg(windows)]
        if dir.join(format!("{bin}.exe")).is_file() {
            return true;
        }
    }
    false
}

/// Returns the recommended OS command to install the `git-lfs` system binary.
pub fn detect_git_lfs_os_install_hint() -> String {
    #[cfg(target_os = "macos")]
    {
        return "brew install git-lfs".to_string();
    }
    #[cfg(target_os = "windows")]
    {
        return "winget install -e --id GitHub.GitLFS".to_string();
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if binary_in_path("apt-get") {
            "sudo apt install -y git-lfs".to_string()
        } else if binary_in_path("dnf") {
            "sudo dnf install -y git-lfs".to_string()
        } else if binary_in_path("pacman") {
            "sudo pacman -S --noconfirm git-lfs".to_string()
        } else if binary_in_path("zypper") {
            "sudo zypper install -y git-lfs".to_string()
        } else if binary_in_path("apk") {
            "sudo apk add git-lfs".to_string()
        } else {
            "git-lfs (https://git-lfs.com)".to_string()
        }
    }
}

fn validate_lfs_pattern(pattern: &str) -> Result<&str> {
    let pat = pattern.trim();
    if pat.is_empty() {
        bail!("LFS track pattern cannot be empty.");
    }
    if pat.starts_with('-') || pat.contains('\n') || pat.contains('\r') {
        bail!("Invalid LFS pattern '{pat}'.");
    }
    Ok(pat)
}

fn update_gitattributes_lfs_pattern(repo: &Path, pat: &str, add: bool) -> Result<String> {
    let attrs_path = repo.join(".gitattributes");
    if let Ok(meta) = std::fs::symlink_metadata(&attrs_path)
        && meta.file_type().is_symlink()
    {
        bail!("Refusing to modify symlinked .gitattributes.");
    }
    let existing = std::fs::read_to_string(&attrs_path).unwrap_or_default();
    let rule_line = format!("{pat} filter=lfs diff=lfs merge=lfs -text");
    if add {
        let already = existing.lines().any(|l| {
            let t = l.trim();
            t.contains("filter=lfs") && t.split_whitespace().next() == Some(pat)
        });
        if !already {
            let mut updated = existing;
            if !updated.is_empty() && !updated.ends_with('\n') {
                updated.push('\n');
            }
            updated.push_str(&rule_line);
            updated.push('\n');
            std::fs::write(&attrs_path, updated)?;
        }
        Ok(format!("Tracking \"{pat}\" in .gitattributes"))
    } else {
        let kept: Vec<&str> = existing
            .lines()
            .filter(|l| {
                let t = l.trim();
                !(t.contains("filter=lfs") && t.split_whitespace().next() == Some(pat))
            })
            .collect();
        let mut updated = kept.join("\n");
        if !updated.is_empty() {
            updated.push('\n');
        }
        std::fs::write(&attrs_path, updated)?;
        Ok(format!("Untracked \"{pat}\" from .gitattributes"))
    }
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
        let mut status = LfsRepoStatus {
            os_install_hint: detect_git_lfs_os_install_hint(),
            ..Default::default()
        };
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

        // Check whether Git LFS smudge/clean filter or pre-push hook is active in this repo
        let pre_push_hook = repo.join(".git").join("hooks").join("pre-push");
        let hook_has_lfs = std::fs::read_to_string(&pre_push_hook)
            .map(|s| s.contains("git lfs"))
            .unwrap_or(false);
        let filter_has_lfs = self
            .run_git(repo, &["config", "--get", "filter.lfs.clean"])
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);
        status.hooks_initialized = hook_has_lfs && filter_has_lfs;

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
        if self.run_git(repo, &["lfs", "version"]).is_err() {
            bail!(
                "System package 'git-lfs' is not installed. Run `{}` or click 'Install System git-lfs'.",
                detect_git_lfs_os_install_hint()
            );
        }
        self.run_git(repo, &["lfs", "install", "--local"])
    }

    /// Installs the `git-lfs` system binary via native OS package manager (e.g. Polkit `pkexec` on Linux,
    /// `brew` on macOS, `winget` on Windows) when missing, then runs `git lfs install --local` in `repo`.
    pub fn install_system_git_lfs_and_init(&mut self, repo: &Path) -> Result<String> {
        if self.run_git(repo, &["lfs", "version"]).is_err() {
            let hint = detect_git_lfs_os_install_hint();
            #[cfg(target_os = "macos")]
            let status_res = if binary_in_path("brew") {
                std::process::Command::new("brew")
                    .args(["install", "git-lfs"])
                    .stdin(std::process::Stdio::null())
                    .output()
            } else {
                bail!("Homebrew not found. Install git-lfs manually: {hint}");
            };

            #[cfg(target_os = "windows")]
            let status_res = if binary_in_path("winget") {
                std::process::Command::new("winget")
                    .args([
                        "install",
                        "-e",
                        "--id",
                        "GitHub.GitLFS",
                        "--accept-package-agreements",
                        "--accept-source-agreements",
                    ])
                    .stdin(std::process::Stdio::null())
                    .output()
            } else {
                bail!("winget not found. Install git-lfs manually: {hint}");
            };

            #[cfg(not(any(target_os = "macos", target_os = "windows")))]
            let status_res = {
                if !binary_in_path("pkexec") {
                    bail!("Polkit (`pkexec`) not available. Install manually in terminal: {hint}");
                }
                if binary_in_path("apt-get") {
                    std::process::Command::new("pkexec")
                        .args([
                            "env",
                            "DEBIAN_FRONTEND=noninteractive",
                            "sh",
                            "-c",
                            "apt-get install -y git-lfs || (apt-get update -qq && apt-get install -y git-lfs)",
                        ])
                        .stdin(std::process::Stdio::null())
                        .output()
                } else if binary_in_path("dnf") {
                    std::process::Command::new("pkexec")
                        .args(["dnf", "install", "-y", "git-lfs"])
                        .stdin(std::process::Stdio::null())
                        .output()
                } else if binary_in_path("pacman") {
                    std::process::Command::new("pkexec")
                        .args(["pacman", "-S", "--noconfirm", "git-lfs"])
                        .stdin(std::process::Stdio::null())
                        .output()
                } else if binary_in_path("zypper") {
                    std::process::Command::new("pkexec")
                        .args(["zypper", "--non-interactive", "install", "git-lfs"])
                        .stdin(std::process::Stdio::null())
                        .output()
                } else if binary_in_path("apk") {
                    std::process::Command::new("pkexec")
                        .args(["apk", "add", "git-lfs"])
                        .stdin(std::process::Stdio::null())
                        .output()
                } else {
                    bail!("No supported package manager found. Install manually: {hint}");
                }
            };

            let out = status_res.map_err(|e| anyhow::anyhow!("Failed to run installer: {e} ({hint})"))?;
            if !out.status.success() {
                let stderr = String::from_utf8_lossy(&out.stderr);
                let first_line = stderr.lines().find(|l| !l.trim().is_empty()).unwrap_or("installer exited with error");
                bail!("{first_line} — Manual install: `{hint}`");
            }
        }

        let ver = self
            .run_git(repo, &["lfs", "version"])
            .map_err(|_| anyhow::anyhow!("git-lfs still not found in PATH after installation."))?;
        let _ = self.run_git(repo, &["lfs", "install", "--local"])?;
        Ok(format!(
            "Git LFS installed & enabled ({})",
            ver.lines().next().unwrap_or("git-lfs").trim()
        ))
    }

    pub fn lfs_track(&mut self, repo: &Path, pattern: &str) -> Result<String> {
        let pat = validate_lfs_pattern(pattern)?;
        if self.run_git(repo, &["lfs", "version"]).is_ok() {
            self.run_git(repo, &["lfs", "track", "--", pat])
        } else {
            update_gitattributes_lfs_pattern(repo, pat, true)
        }
    }

    pub fn lfs_untrack(&mut self, repo: &Path, pattern: &str) -> Result<String> {
        let pat = validate_lfs_pattern(pattern)?;
        if self.run_git(repo, &["lfs", "version"]).is_ok() {
            self.run_git(repo, &["lfs", "untrack", "--", pat])
        } else {
            update_gitattributes_lfs_pattern(repo, pat, false)
        }
    }

    pub fn lfs_lock(&mut self, repo: &Path, path: &str) -> Result<String> {
        let p = path.trim();
        if p.is_empty() {
            bail!("File path is required for LFS lock.");
        }
        if self.run_git(repo, &["lfs", "version"]).is_err() {
            bail!(
                "System package 'git-lfs' is required for file locking (`{}`).",
                detect_git_lfs_os_install_hint()
            );
        }
        self.run_git(repo, &["lfs", "lock", "--", p])
    }

    pub fn lfs_unlock(&mut self, repo: &Path, path: &str, force: bool) -> Result<String> {
        let p = path.trim();
        if p.is_empty() {
            bail!("File path is required for LFS unlock.");
        }
        if self.run_git(repo, &["lfs", "version"]).is_err() {
            bail!(
                "System package 'git-lfs' is required for file unlocking (`{}`).",
                detect_git_lfs_os_install_hint()
            );
        }
        if force {
            self.run_git(repo, &["lfs", "unlock", "--force", "--", p])
        } else {
            self.run_git(repo, &["lfs", "unlock", "--", p])
        }
    }

    pub fn lfs_pull(&mut self, repo: &Path) -> Result<String> {
        self.lfs_pull_with_auth(repo, None)
    }

    pub fn lfs_pull_with_auth(&mut self, repo: &Path, auth: Option<&CloneAuth>) -> Result<String> {
        if self.run_git(repo, &["lfs", "version"]).is_err() {
            bail!(
                "System package 'git-lfs' is not installed (`{}`).",
                detect_git_lfs_os_install_hint()
            );
        }
        self.run_remote_git_with_auth(repo, &["lfs", "pull"], auth)
    }

    pub fn lfs_fetch(&mut self, repo: &Path) -> Result<String> {
        self.lfs_fetch_with_auth(repo, None)
    }

    pub fn lfs_fetch_with_auth(&mut self, repo: &Path, auth: Option<&CloneAuth>) -> Result<String> {
        if self.run_git(repo, &["lfs", "version"]).is_err() {
            bail!(
                "System package 'git-lfs' is not installed (`{}`).",
                detect_git_lfs_os_install_hint()
            );
        }
        self.run_remote_git_with_auth(repo, &["lfs", "fetch"], auth)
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
        let validate_gerrit_token = |field: &str, val: &str| -> Result<()> {
            if val.is_empty()
                || val.starts_with('-')
                || val.chars().any(|c| {
                    c.is_control() || c.is_whitespace() || matches!(c, ',' | '%' | ':')
                })
            {
                bail!(
                    "Invalid Gerrit {field} '{val}': must not contain ',', '%', ':', control characters, or whitespace."
                );
            }
            Ok(())
        };

        let remote = validate_ref_name(remote.trim())?;
        validate_gerrit_token("target branch", target_branch)?;
        let target_branch = validate_ref_name(target_branch)?;
        let mut opts = Vec::new();
        if let Some(t) = topic
            && !t.is_empty()
        {
            validate_gerrit_token("topic", t)?;
            opts.push(format!("topic={t}"));
        }
        if wip {
            opts.push("wip".to_string());
        }
        for rev in reviewers {
            if !rev.is_empty() {
                validate_gerrit_token("reviewer", rev)?;
                opts.push(format!("r={rev}"));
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

#[cfg(test)]
mod lfs_tests {
    use super::*;

    #[test]
    fn pure_rust_gitattributes_lfs_track_and_untrack_work_without_cli() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(!detect_git_lfs_os_install_hint().is_empty());

        assert!(validate_lfs_pattern("--upload-pack=bad").is_err());
        assert!(validate_lfs_pattern("*.psd\n*.bin").is_err());

        update_gitattributes_lfs_pattern(dir.path(), "*.psd", true).expect("track psd");
        update_gitattributes_lfs_pattern(dir.path(), "*.psd", true).expect("idempotent track");
        update_gitattributes_lfs_pattern(dir.path(), "*.zip", true).expect("track zip");

        let attrs = std::fs::read_to_string(dir.path().join(".gitattributes")).expect("read");
        assert_eq!(attrs.lines().count(), 2);
        assert!(attrs.contains("*.psd filter=lfs diff=lfs merge=lfs -text"));
        assert!(attrs.contains("*.zip filter=lfs diff=lfs merge=lfs -text"));

        update_gitattributes_lfs_pattern(dir.path(), "*.psd", false).expect("untrack psd");
        let attrs_after =
            std::fs::read_to_string(dir.path().join(".gitattributes")).expect("read after");
        assert!(!attrs_after.contains("*.psd"));
        assert!(attrs_after.contains("*.zip filter=lfs diff=lfs merge=lfs -text"));
    }

    #[test]
    fn gerrit_push_rejects_refspec_option_injection_chars() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut engine = crate::tests::init_temp_git_repo(dir.path());

        for bad_branch in ["main%submit", "main,submit", "main:other", "main branch"] {
            assert!(
                engine
                    .push_to_gerrit_with_auth(dir.path(), "origin", bad_branch, None, &[], false, None)
                    .is_err(),
                "expected rejection for target_branch={bad_branch:?}"
            );
        }
        for bad_topic in ["feat,submit", "feat%submit", "feat:x", "feat space"] {
            assert!(
                engine
                    .push_to_gerrit_with_auth(
                        dir.path(),
                        "origin",
                        "main",
                        Some(bad_topic),
                        &[],
                        false,
                        None,
                    )
                    .is_err(),
                "expected rejection for topic={bad_topic:?}"
            );
        }
        for bad_reviewer in ["a@b.com,submit", "a@b.com%wip", "a:b", "alice bob"] {
            assert!(
                engine
                    .push_to_gerrit_with_auth(
                        dir.path(),
                        "origin",
                        "main",
                        None,
                        &[bad_reviewer.to_string()],
                        false,
                        None,
                    )
                    .is_err(),
                "expected rejection for reviewer={bad_reviewer:?}"
            );
        }
    }
}
