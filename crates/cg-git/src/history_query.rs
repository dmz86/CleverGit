use std::collections::HashSet;
use std::path::Path;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::{CommitNode, GitEngine, normalize_repo_rel_posix};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CommitQueryOptions {
    pub rev_args: Vec<String>,
    pub limit: Option<usize>,
    pub skip: usize,
    pub author: Option<String>,
    pub file_path: Option<String>,
    pub pickaxe_literal: Option<String>,
    pub pickaxe_regex: Option<String>,
    pub since: Option<String>,
    pub until: Option<String>,
}

fn validate_safe_rev_arg(rev: &str) -> Result<&str> {
    let trimmed = rev.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        bail!("Invalid empty or control-character revision argument.");
    }
    if trimmed.starts_with('-')
        && !matches!(
            trimmed,
            "--all" | "--branches" | "--tags" | "--remotes"
        )
    {
        bail!("Unsupported revision flag: {trimmed}");
    }
    Ok(trimmed)
}

fn validate_no_control_chars<'a>(field: &str, value: &'a str) -> Result<&'a str> {
    if value.chars().any(|c| c == '\0' || c == '\n' || c == '\r' || c.is_control()) {
        bail!("Invalid control characters in {field}");
    }
    Ok(value)
}

impl GitEngine {
    fn repo_has_any_commits(&self, repo: &Path) -> bool {
        if self
            .read_git_stdout_unlogged(repo, &["rev-parse", "--verify", "HEAD"])
            .is_some()
        {
            return true;
        }
        self.read_git_stdout_unlogged(repo, &["for-each-ref", "--count=1", "refs/heads"])
            .is_some_and(|s| !s.is_empty())
    }

    /// Load commit history with pickaxe (`-S`/`-G`), date range (`--since`/`--until`),
    /// `--skip`, and unclamped `limit` (`None` loads all matching commits).
    pub fn load_commits_with_query(
        &mut self,
        repo: &Path,
        opts: &CommitQueryOptions,
    ) -> Result<Vec<CommitNode>> {
        if !repo.is_dir() {
            bail!("Repository path not found: {}", repo.display());
        }
        if matches!(opts.limit, Some(0)) {
            return Ok(Vec::new());
        }
        if !self.repo_has_any_commits(repo) {
            return Ok(Vec::new());
        }
        let non_empty_revs: Vec<&str> = opts
            .rev_args
            .iter()
            .map(|r| r.trim())
            .filter(|r| !r.is_empty())
            .collect();
        if non_empty_revs == ["HEAD"]
            && self
                .read_git_stdout_unlogged(repo, &["rev-parse", "--verify", "HEAD"])
                .is_none()
        {
            return Ok(Vec::new());
        }

        let head_oid = self
            .read_git_stdout_unlogged(repo, &["rev-parse", "--verify", "HEAD"])
            .unwrap_or_default();
        let mut unpushed_oids = HashSet::new();
        if let Some(raw_unpushed) =
            self.read_git_stdout_unlogged(repo, &["rev-list", "--branches", "--not", "--remotes"])
        {
            for line in raw_unpushed.lines() {
                let s = line.trim();
                if !s.is_empty() {
                    unpushed_oids.insert(s.to_string());
                }
            }
        }

        let mut owned_args: Vec<String> = Vec::new();
        if opts
            .file_path
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
        {
            owned_args.push("--literal-pathspecs".to_string());
        }
        owned_args.extend([
            "log".to_string(),
            "--topo-order".to_string(),
            "--decorate=full".to_string(),
            "--format=%H%x1f%h%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%ar%x1f%D%x1fN%x1f%s".to_string(),
        ]);

        if let Some(n) = opts.limit {
            owned_args.push(format!("-n{n}"));
        }
        if opts.skip > 0 {
            owned_args.push(format!("--skip={}", opts.skip));
        }
        if let Some(auth) = opts.author.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            validate_no_control_chars("author", auth)?;
            owned_args.push(format!("--author={auth}"));
            owned_args.push("--regexp-ignore-case".to_string());
        }
        if let Some(needle) = opts
            .pickaxe_literal
            .as_deref()
            .filter(|s| !s.is_empty())
        {
            validate_no_control_chars("pickaxe_literal", needle)?;
            owned_args.push("-S".to_string());
            owned_args.push(needle.to_string());
        }
        if let Some(pattern) = opts
            .pickaxe_regex
            .as_deref()
            .filter(|s| !s.is_empty())
        {
            validate_no_control_chars("pickaxe_regex", pattern)?;
            owned_args.push("-G".to_string());
            owned_args.push(pattern.to_string());
        }
        if let Some(since) = opts.since.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            validate_no_control_chars("since", since)?;
            owned_args.push(format!("--since={since}"));
        }
        if let Some(until) = opts.until.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            validate_no_control_chars("until", until)?;
            owned_args.push(format!("--until={until}"));
        }

        if non_empty_revs.is_empty() {
            owned_args.push("--all".to_string());
        } else {
            for rev in non_empty_revs {
                owned_args.push(validate_safe_rev_arg(rev)?.to_string());
            }
        }

        owned_args.push("--".to_string());
        if let Some(fp) = opts
            .file_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            owned_args.push(normalize_repo_rel_posix(fp)?);
        }

        let arg_refs: Vec<&str> = owned_args.iter().map(String::as_str).collect();
        let raw = self.run_git(repo, &arg_refs)?;
        let mut commits = Vec::new();
        for line in raw.lines() {
            if let Some(node) = Self::parse_commit_log_line(line, &head_oid, &unpushed_oids) {
                commits.push(node);
            }
        }
        Ok(commits)
    }

    /// Count total reachable commits for `rev_args` (defaults to `--all`). Returns `0` on unborn repos.
    pub fn count_commits(&mut self, repo: &Path, rev_args: &[String]) -> Result<usize> {
        if !repo.is_dir() {
            bail!("Repository path not found: {}", repo.display());
        }
        if !self.repo_has_any_commits(repo) {
            return Ok(0);
        }
        let non_empty_revs: Vec<&str> = rev_args
            .iter()
            .map(|r| r.trim())
            .filter(|r| !r.is_empty())
            .collect();
        if non_empty_revs == ["HEAD"]
            && self
                .read_git_stdout_unlogged(repo, &["rev-parse", "--verify", "HEAD"])
                .is_none()
        {
            return Ok(0);
        }

        let mut owned_args = vec!["rev-list".to_string(), "--count".to_string()];
        if non_empty_revs.is_empty() {
            owned_args.push("--all".to_string());
        } else {
            for rev in non_empty_revs {
                owned_args.push(validate_safe_rev_arg(rev)?.to_string());
            }
        }
        owned_args.push("--".to_string());

        let arg_refs: Vec<&str> = owned_args.iter().map(String::as_str).collect();
        let out = self.run_git(repo, &arg_refs)?;
        Ok(out.trim().parse::<usize>().unwrap_or(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::init_temp_git_repo;
    use std::fs;
    use std::process::Command;

    #[test]
    fn test_pickaxe_literal_and_regex_and_leading_dash_safety() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        fs::write(repo.join("src.rs"), "pub const TOK: &str = \"--exec=id\";\n").expect("w1");
        engine.stage_file(repo, "src.rs").expect("s1");
        engine.commit(repo, "add token", false, false, false).expect("c1");

        fs::write(repo.join("other.txt"), "unrelated\n").expect("w2");
        engine.stage_file(repo, "other.txt").expect("s2");
        engine.commit(repo, "unrelated", false, false, false).expect("c2");

        fs::write(repo.join("src.rs"), "pub const TOK: &str = \"--exec=id v2\";\n").expect("w3");
        engine.stage_file(repo, "src.rs").expect("s3");
        engine.commit(repo, "update token", false, false, false).expect("c3");

        let s_hits = engine
            .load_commits_with_query(
                repo,
                &CommitQueryOptions {
                    pickaxe_literal: Some("--exec=id".to_string()),
                    ..Default::default()
                },
            )
            .expect("pickaxe -S");
        assert!(!s_hits.is_empty());
        assert!(s_hits.iter().all(|c| c.subject != "unrelated"));

        let g_hits = engine
            .load_commits_with_query(
                repo,
                &CommitQueryOptions {
                    pickaxe_regex: Some("TOK.*--exec=id".to_string()),
                    ..Default::default()
                },
            )
            .expect("pickaxe -G");
        assert_eq!(g_hits.len(), 2);
    }

    #[test]
    fn test_pickaxe_invalid_regex_returns_err() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        let res = engine.load_commits_with_query(
            repo,
            &CommitQueryOptions {
                pickaxe_regex: Some("[unclosed(".to_string()),
                ..Default::default()
            },
        );
        assert!(res.is_err());
    }

    #[test]
    fn test_date_range_since_until_and_inverted_returns_empty() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        let dated = |msg: &str, iso: &str, body: &str| {
            fs::write(repo.join("timeline.txt"), body).expect("write");
            Command::new("git")
                .arg("-C")
                .arg(repo)
                .args(["add", "timeline.txt"])
                .output()
                .expect("add");
            let out = Command::new("git")
                .arg("-C")
                .arg(repo)
                .args(["commit", "-m", msg])
                .env("GIT_AUTHOR_DATE", iso)
                .env("GIT_COMMITTER_DATE", iso)
                .output()
                .expect("commit");
            assert!(out.status.success());
        };

        dated("2024", "2024-03-10T12:00:00Z", "2024");
        dated("2025", "2025-06-10T12:00:00Z", "2025");
        dated("2026", "2026-02-10T12:00:00Z", "2026");

        let hits = engine
            .load_commits_with_query(
                repo,
                &CommitQueryOptions {
                    since: Some("2025-01-01".to_string()),
                    until: Some("2025-12-31".to_string()),
                    ..Default::default()
                },
            )
            .expect("date range");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].subject, "2025");

        let inverted = engine
            .load_commits_with_query(
                repo,
                &CommitQueryOptions {
                    since: Some("2030-01-01".to_string()),
                    until: Some("2020-01-01".to_string()),
                    ..Default::default()
                },
            )
            .expect("inverted date range returns empty");
        assert!(inverted.is_empty());
    }

    #[test]
    fn test_pagination_skip_unclamped_limit_and_load_all_over_350_commits() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        // Use git fast-import or quick commits; 360 quick commits via single add/commit-tree is instant,
        // or standard git commit with --allow-empty (~1s total).
        for idx in 1..=360 {
            engine
                .run_git(
                    repo,
                    &["commit", "--allow-empty", "-m", &format!("step {idx}")],
                )
                .expect("empty commit");
        }

        let total = engine.count_commits(repo, &[]).expect("count");
        assert_eq!(total, 361);

        let page1 = engine
            .load_commits_with_query(
                repo,
                &CommitQueryOptions {
                    limit: Some(300),
                    skip: 0,
                    ..Default::default()
                },
            )
            .expect("page1");
        assert_eq!(page1.len(), 300);

        let page2 = engine
            .load_commits_with_query(
                repo,
                &CommitQueryOptions {
                    limit: Some(300),
                    skip: 300,
                    ..Default::default()
                },
            )
            .expect("page2");
        assert_eq!(page2.len(), 61);
        assert!(page1.iter().all(|a| page2.iter().all(|b| a.oid != b.oid)));

        // Load All (`limit: None`) is NOT clamped
        let all = engine
            .load_commits_with_query(
                repo,
                &CommitQueryOptions {
                    limit: None,
                    skip: 0,
                    ..Default::default()
                },
            )
            .expect("load all");
        assert_eq!(all.len(), 361);
    }

    #[test]
    fn test_count_commits_populated_and_unborn_repo() {
        let unborn_dir = tempfile::TempDir::new().expect("unborn");
        let mut engine = GitEngine::new();
        engine
            .run_git(unborn_dir.path(), &["init", "-b", "main"])
            .expect("init");
        assert_eq!(
            engine.count_commits(unborn_dir.path(), &[]).expect("count unborn"),
            0
        );
        assert!(
            engine
                .load_commits_with_query(unborn_dir.path(), &CommitQueryOptions::default())
                .expect("load unborn")
                .is_empty()
        );

        let dir = tempfile::TempDir::new().expect("populated");
        let mut engine = init_temp_git_repo(dir.path());
        assert_eq!(engine.count_commits(dir.path(), &[]).expect("count"), 1);
    }

    #[test]
    fn test_load_commits_with_query_remote_branch_decoration_and_author_date() {
        let bare_dir = tempfile::TempDir::new().expect("bare");
        let mut bare_engine = GitEngine::new();
        bare_engine
            .run_git(bare_dir.path(), &["init", "--bare", "-b", "main"])
            .expect("bare init");

        let work_dir = tempfile::TempDir::new().expect("work");
        let repo = work_dir.path();
        let mut engine = init_temp_git_repo(repo);

        fs::write(repo.join("dated.txt"), "author vs committer\n").expect("write");
        Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["add", "dated.txt"])
            .output()
            .expect("add");
        let commit_out = Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["commit", "-m", "distinct author and committer dates"])
            .env("GIT_AUTHOR_DATE", "2022-01-15T10:00:00Z")
            .env("GIT_COMMITTER_DATE", "2026-05-20T18:30:00Z")
            .output()
            .expect("commit");
        assert!(commit_out.status.success());

        engine
            .run_git(
                repo,
                &[
                    "remote",
                    "add",
                    "origin",
                    bare_dir.path().to_str().expect("utf8"),
                ],
            )
            .expect("remote add");
        engine
            .run_git(repo, &["push", "-u", "origin", "main"])
            .expect("push");

        let queried = engine
            .load_commits_with_query(repo, &CommitQueryOptions::default())
            .expect("query");
        let snap = engine.load_snapshot(repo, 50).expect("snapshot");

        assert!(!queried.is_empty());
        assert_eq!(queried[0].timestamp, snap.commits[0].timestamp);
        assert_eq!(queried[0].timestamp, 1_642_240_800);

        let remote_badge = queried[0]
            .refs
            .iter()
            .find(|r| r.full_ref == "refs/remotes/origin/main")
            .expect("expected refs/remotes/origin/main badge");
        assert_eq!(remote_badge.kind, crate::RefBadgeKind::RemoteBranch);
        assert_eq!(remote_badge.name, "origin/main");
    }
}
