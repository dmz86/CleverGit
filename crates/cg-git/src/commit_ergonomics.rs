use std::collections::HashSet;
use std::fs;
use std::path::Path;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::GitEngine;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitOptions {
    pub amend: bool,
    pub signoff: bool,
    pub allow_empty: bool,
    pub gpg_sign: bool,
    pub no_verify: bool,
}

impl GitEngine {
    /// Commit with full ergonomics options including `--no-verify` (skip pre-commit/commit-msg hooks).
    pub fn commit_with_full_options(
        &mut self,
        repo: &Path,
        message: &str,
        opts: CommitOptions,
    ) -> Result<String> {
        let mut args = vec!["-c", "commit.cleanup=verbatim", "commit", "-m", message];
        if opts.amend {
            args.push("--amend");
        }
        if opts.signoff {
            args.push("--signoff");
        }
        if opts.allow_empty {
            args.push("--allow-empty");
        }
        if opts.gpg_sign {
            args.push("-S");
        }
        if opts.no_verify {
            args.push("--no-verify");
        }
        self.run_git(repo, &args)
    }

    /// Resolve `commit.template` from git config (relative to `repo` if not absolute),
    /// falling back to `<repo>/.gitmessage`. Returns `Ok(None)` when absent or blank.
    pub fn read_commit_template(&mut self, repo: &Path) -> Result<Option<String>> {
        if !repo.is_dir() {
            bail!("Repository path not found: {}", repo.display());
        }
        if let Some(raw) =
            self.read_git_stdout_unlogged(repo, &["config", "--path", "--get", "commit.template"])
            && !raw.is_empty()
        {
            let p = Path::new(&raw);
            let resolved = if p.is_relative() {
                repo.join(p)
            } else {
                p.to_path_buf()
            };
            if resolved.is_file() {
                let text = fs::read_to_string(&resolved)?;
                if !text.trim().is_empty() {
                    return Ok(Some(text));
                }
            }
        }

        let fallback = repo.join(".gitmessage");
        if let Ok(meta) = fs::symlink_metadata(&fallback) {
            if meta.file_type().is_symlink() {
                bail!("Refusing to read symlinked .gitmessage commit template.");
            }
            if meta.is_file() {
                let text = fs::read_to_string(&fallback)?;
                if !text.trim().is_empty() {
                    return Ok(Some(text));
                }
            }
        }
        Ok(None)
    }

    /// List unique repository contributors `(name, email)` for `Co-authored-by:` pickers.
    /// Safely returns `Ok(vec![])` on unborn repositories.
    pub fn list_repo_contributors(
        &mut self,
        repo: &Path,
        limit: usize,
    ) -> Result<Vec<(String, String)>> {
        if !repo.is_dir() {
            bail!("Repository path not found: {}", repo.display());
        }
        if limit == 0 {
            return Ok(Vec::new());
        }
        if self
            .read_git_stdout_unlogged(repo, &["rev-parse", "--verify", "HEAD"])
            .is_none()
        {
            return Ok(Vec::new());
        }

        let scan_cap = limit.saturating_mul(25).clamp(250, 5000).to_string();
        let raw = self.run_git(
            repo,
            &["log", "--all", "-n", &scan_cap, "--format=%aN%x1f%aE"],
        )?;

        let mut seen: HashSet<(String, String)> = HashSet::new();
        let mut out: Vec<(String, String)> = Vec::new();
        for line in raw.lines() {
            let Some((raw_name, raw_email)) = line.split_once('\x1f') else {
                continue;
            };
            let name = raw_name.trim().to_string();
            let email = raw_email.trim().to_string();
            if name.is_empty() && email.is_empty() {
                continue;
            }
            let dedup_key = if email.is_empty() {
                (name.to_lowercase(), String::new())
            } else {
                (String::new(), email.to_lowercase())
            };
            if seen.insert(dedup_key) {
                out.push((name, email));
                if out.len() >= limit {
                    break;
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::init_temp_git_repo;

    #[test]
    fn test_commit_with_full_options_no_verify_bypasses_pre_commit_hook() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        let hook_path = repo.join(".git/hooks/pre-commit");
        fs::write(&hook_path, "#!/bin/sh\necho 'blocked' >&2\nexit 1\n").expect("write hook");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&hook_path).expect("meta").permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&hook_path, perms).expect("chmod");
        }

        fs::write(repo.join("file.txt"), "v2\n").expect("write");
        engine.stage_file(repo, "file.txt").expect("stage");

        let normal = engine.commit_with_full_options(
            repo,
            "should fail",
            CommitOptions {
                no_verify: false,
                ..Default::default()
            },
        );
        assert!(normal.is_err());

        engine
            .commit_with_full_options(
                repo,
                "bypassed",
                CommitOptions {
                    no_verify: true,
                    ..Default::default()
                },
            )
            .expect("no-verify succeeds");
        let subj = engine
            .run_git(repo, &["log", "-1", "--pretty=%s"])
            .expect("log");
        assert_eq!(subj.trim(), "bypassed");
    }

    #[test]
    fn test_read_commit_template_config_relative_and_gitmessage_fallback_and_none() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        assert_eq!(engine.read_commit_template(repo).expect("none"), None);

        fs::write(repo.join(".gitmessage"), "feat(ui): summary\n").expect("gitmessage");
        assert_eq!(
            engine.read_commit_template(repo).expect("gitmessage").as_deref(),
            Some("feat(ui): summary\n")
        );

        fs::write(repo.join("tpl.txt"), "chore: custom\n").expect("tpl");
        engine
            .run_git(repo, &["config", "commit.template", "tpl.txt"])
            .expect("config");
        assert_eq!(
            engine.read_commit_template(repo).expect("config tpl").as_deref(),
            Some("chore: custom\n")
        );

        #[cfg(unix)]
        {
            engine
                .run_git(repo, &["config", "--unset", "commit.template"])
                .expect("unset commit.template");
            fs::remove_file(repo.join(".gitmessage")).expect("rm .gitmessage");
            let outside = dir.path().join("secret_key");
            fs::write(&outside, "PRIVATE KEY DATA\n").expect("write secret");
            std::os::unix::fs::symlink(&outside, repo.join(".gitmessage"))
                .expect("symlink .gitmessage");
            let res = engine.read_commit_template(repo);
            assert!(
                res.is_err(),
                "symlinked .gitmessage must be refused, got: {res:?}"
            );
        }
    }

    #[test]
    fn test_list_repo_contributors_dedup_limit_and_unborn_head() {
        let unborn_dir = tempfile::TempDir::new().expect("unborn");
        let mut engine = GitEngine::new();
        engine
            .run_git(unborn_dir.path(), &["init", "-b", "main"])
            .expect("init");
        assert!(
            engine
                .list_repo_contributors(unborn_dir.path(), 10)
                .expect("unborn empty")
                .is_empty()
        );

        let dir = tempfile::TempDir::new().expect("repo");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        for (i, (name, email)) in [
            ("Alice Dev", "alice@example.org"),
            ("Alice Alias", "ALICE@EXAMPLE.ORG"),
            ("Bob Ops", "bob@example.org"),
            ("Carol Sec", "carol@example.org"),
        ]
        .iter()
        .enumerate()
        {
            fs::write(repo.join("c.txt"), format!("{i}\n")).expect("write");
            engine.stage_file(repo, "c.txt").expect("stage");
            engine
                .run_git(
                    repo,
                    &[
                        "-c",
                        &format!("user.name={name}"),
                        "-c",
                        &format!("user.email={email}"),
                        "commit",
                        "-m",
                        &format!("c{i}"),
                    ],
                )
                .expect("commit");
        }

        let all = engine.list_repo_contributors(repo, 10).expect("all");
        assert_eq!(all.len(), 4); // Carol, Bob, Alice, Test User
        assert!(all.iter().any(|(_, e)| e.eq_ignore_ascii_case("alice@example.org")));
        let alice_matches = all
            .iter()
            .filter(|(_, e)| e.eq_ignore_ascii_case("alice@example.org"))
            .count();
        assert_eq!(alice_matches, 1);

        let limited = engine.list_repo_contributors(repo, 2).expect("limit 2");
        assert_eq!(limited.len(), 2);
    }
}
