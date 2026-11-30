use std::path::Path;

use anyhow::{Result, bail};

use crate::{GitEngine, normalize_repo_rel_posix, validate_ref_name};

impl GitEngine {
    /// Export a single commit as a `git format-patch` mailbox patch string.
    pub fn export_commit_patch(&mut self, repo: &Path, oid: &str) -> Result<String> {
        let oid = validate_ref_name(oid.trim())?;
        self.run_git(repo, &["rev-parse", "--verify", &format!("{oid}^{{commit}}")])?;
        self.run_git(repo, &["format-patch", "-1", "--stdout", oid])
    }

    /// Export unstaged or staged (`--cached`) working tree diff as a `.patch` string.
    pub fn export_diff_patch(
        &mut self,
        repo: &Path,
        staged: bool,
        paths: &[String],
    ) -> Result<String> {
        let mut owned_args = vec!["--literal-pathspecs".to_string(), "diff".to_string()];
        if staged {
            owned_args.push("--cached".to_string());
        }
        if !paths.is_empty() {
            owned_args.push("--".to_string());
            for p in paths {
                owned_args.push(normalize_repo_rel_posix(p)?);
            }
        }
        let arg_refs: Vec<&str> = owned_args.iter().map(String::as_str).collect();
        self.run_git(repo, &arg_refs)
    }

    /// Apply unified diff text to the repository using `git apply [--3way] [--check] -`.
    pub fn apply_patch_text(
        &mut self,
        repo: &Path,
        patch: &str,
        three_way: bool,
        check_only: bool,
    ) -> Result<()> {
        if patch.trim().is_empty() {
            bail!("Patch text is empty.");
        }
        let mut args = vec!["apply"];
        if three_way {
            args.push("--3way");
        }
        if check_only {
            args.push("--check");
        }
        args.push("-");
        self.run_git_with_stdin(repo, &args, patch)?;
        Ok(())
    }

    /// Apply a `git format-patch` mailbox patch via `git am` from stdin, preserving author/trailers.
    /// Cleans up `.git/rebase-apply` via `git am --abort` if applying fails so no stale session remains.
    pub fn apply_mbox_patch_text(&mut self, repo: &Path, mbox: &str) -> Result<()> {
        if mbox.trim().is_empty() {
            bail!("Mailbox patch text is empty.");
        }
        let git_dir = Self::resolve_git_dir(repo);
        if git_dir.join("rebase-apply").exists() || git_dir.join("rebase-merge").exists() {
            bail!("A rebase or git-am session is already in progress.");
        }
        match self.run_git_with_stdin(repo, &["am"], mbox) {
            Ok(_) => Ok(()),
            Err(err) => {
                if git_dir.join("rebase-apply").exists() {
                    let _ = self.run_git(repo, &["am", "--abort"]);
                }
                Err(err)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::tests::init_temp_git_repo;
    use std::fs;

    #[test]
    fn test_export_commit_patch_and_apply_mbox_preserves_co_authored_by() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        engine
            .create_branch(repo, "source", "main", true)
            .expect("branch");
        fs::write(repo.join("helper.rs"), "pub fn help() -> i32 { 42 }\n").expect("write");
        engine.stage_file(repo, "helper.rs").expect("stage");
        engine
            .commit(
                repo,
                "feat: add helper\n\nCo-authored-by: Pair Dev <pair@example.org>",
                false,
                false,
                false,
            )
            .expect("commit");
        let src_oid = engine
            .run_git(repo, &["rev-parse", "HEAD"])
            .expect("oid")
            .trim()
            .to_string();

        let mbox = engine
            .export_commit_patch(repo, &src_oid)
            .expect("export format-patch");
        assert!(mbox.contains("Subject: [PATCH] feat: add helper"));
        assert!(mbox.contains("Co-authored-by: Pair Dev <pair@example.org>"));

        engine
            .create_branch(repo, "target", "main", true)
            .expect("target");
        engine
            .apply_mbox_patch_text(repo, &mbox)
            .expect("apply mbox");

        let body = engine
            .run_git(repo, &["log", "-1", "--pretty=%B"])
            .expect("body");
        assert!(body.contains("Co-authored-by: Pair Dev <pair@example.org>"));
        assert_eq!(
            fs::read_to_string(repo.join("helper.rs")).expect("read"),
            "pub fn help() -> i32 { 42 }\n"
        );
    }

    #[test]
    fn test_export_diff_patch_unstaged_staged_and_empty_worktree() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        let clean = engine
            .export_diff_patch(repo, false, &[])
            .expect("clean diff");
        assert!(clean.is_empty());

        fs::write(repo.join("README.md"), "hello\nunstaged line\n").expect("write");
        let unstaged = engine
            .export_diff_patch(repo, false, &["README.md".to_string()])
            .expect("unstaged diff");
        assert!(unstaged.contains("+unstaged line"));

        engine.stage_file(repo, "README.md").expect("stage");
        let staged = engine
            .export_diff_patch(repo, true, &[])
            .expect("staged diff");
        assert!(staged.contains("+unstaged line"));
    }

    #[test]
    fn test_apply_patch_text_check_and_three_way_and_reject_corrupt() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        fs::write(repo.join("README.md"), "hello\nworld\n").expect("write");
        let patch = engine
            .export_diff_patch(repo, false, &[])
            .expect("export diff");
        engine
            .run_git(repo, &["checkout", "--", "README.md"])
            .expect("revert");

        engine
            .apply_patch_text(repo, &patch, false, true)
            .expect("check");
        assert_eq!(
            fs::read_to_string(repo.join("README.md")).expect("still clean"),
            "hello\n"
        );

        engine
            .apply_patch_text(repo, &patch, true, false)
            .expect("apply 3way");
        assert_eq!(
            fs::read_to_string(repo.join("README.md")).expect("applied"),
            "hello\nworld\n"
        );

        assert!(
            engine
                .apply_patch_text(repo, "not a patch\n@@ -999,1 +999,1 @@\n", false, true)
                .is_err()
        );
        assert!(engine.apply_patch_text(repo, "   ", false, false).is_err());
    }

    #[test]
    fn test_apply_mbox_conflict_cleans_up_rebase_apply_dir() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        engine.create_branch(repo, "src", "main", true).expect("src");
        fs::write(repo.join("README.md"), "source line\n").expect("write src");
        engine.stage_file(repo, "README.md").expect("stage src");
        engine.commit(repo, "src change", false, false, false).expect("commit src");
        let src_oid = engine
            .run_git(repo, &["rev-parse", "HEAD"])
            .expect("oid")
            .trim()
            .to_string();
        let mbox = engine.export_commit_patch(repo, &src_oid).expect("export");

        engine.checkout_ref(repo, "main").expect("main");
        fs::write(repo.join("README.md"), "conflicting main line\n").expect("write main");
        engine.stage_file(repo, "README.md").expect("stage main");
        engine.commit(repo, "main conflict", false, false, false).expect("commit main");

        let res = engine.apply_mbox_patch_text(repo, &mbox);
        assert!(res.is_err());
        assert!(!repo.join(".git/rebase-apply").exists());
    }
}
