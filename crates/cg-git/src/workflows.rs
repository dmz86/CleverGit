use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Result, bail};
use cg_core::GitFlowConfig;
use serde::{Deserialize, Serialize};

use crate::{
    ActiveGitOperation, CloneAuth, CommitNode, GitEngine, ResetMode, RunGitOptions,
    normalize_repo_rel_posix, resolve_repo_leaf_no_follow, validate_clone_url, validate_ref_name,
};

/// Options for `GitEngine::merge_with_options`.
#[derive(Debug, Clone, Default)]
pub struct MergeOptions {
    pub no_ff: bool,
    pub ff_only: bool,
    pub squash: bool,
    pub no_commit: bool,
    pub message: Option<String>,
}

/// Options for `GitEngine::rebase_with_options`.
#[derive(Debug, Clone, Default)]
pub struct RebaseOptions {
    pub rebase_merges: bool,
    pub autostash: bool,
    pub onto_new_base: Option<String>,
}

/// Action for an individual commit row in an interactive rebase plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InteractiveRebaseAction {
    Pick,
    Reword,
    Edit,
    Squash,
    Fixup,
    Drop,
}

impl InteractiveRebaseAction {
    pub fn git_cmd(&self) -> &'static str {
        match self {
            Self::Pick => "pick",
            Self::Reword => "reword",
            Self::Edit => "edit",
            Self::Squash => "squash",
            Self::Fixup => "fixup",
            Self::Drop => "drop",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Pick => "pick",
            Self::Reword => "reword",
            Self::Edit => "edit",
            Self::Squash => "squash",
            Self::Fixup => "fixup",
            Self::Drop => "drop",
        }
    }
}

/// Single commit entry in an interactive rebase sequence.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InteractiveRebaseItem {
    pub oid: String,
    pub action: InteractiveRebaseAction,
    pub message: Option<String>,
}

/// Entry from `git reflog show`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReflogEntry {
    pub selector: String,
    pub oid: String,
    pub short_oid: String,
    pub action: String,
    pub date_relative: String,
    pub author: String,
}

struct EphemeralRebaseEnv {
    dir: PathBuf,
    todo_path: PathBuf,
    seq_editor_path: PathBuf,
    commit_editor_path: PathBuf,
}

impl EphemeralRebaseEnv {
    fn create_in(base_tmp: &Path, todo_content: &str, editor_slots: &[Option<String>]) -> Result<Self> {
        static REBASE_SEQ: AtomicU64 = AtomicU64::new(0);
        let pid = std::process::id();

        let mut created_dir = None;
        for _ in 0..32 {
            let seq = REBASE_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate = base_tmp.join(format!("clevergit-irebase-{pid}-{seq}"));
            let res = {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    fs::DirBuilder::new().mode(0o700).create(&candidate)
                }
                #[cfg(not(unix))]
                {
                    fs::create_dir(&candidate)
                }
            };
            match res {
                Ok(()) => {
                    created_dir = Some(candidate);
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        let dir = created_dir
            .ok_or_else(|| anyhow::anyhow!("Failed to create temporary interactive rebase dir"))?;

        let todo_path = dir.join("todo.txt");
        fs::write(&todo_path, todo_content)?;
        fs::write(dir.join("idx"), "0")?;

        for (i, msg_opt) in editor_slots.iter().enumerate() {
            if let Some(msg) = msg_opt {
                let msg_path = dir.join(format!("msg_{}.txt", i + 1));
                fs::write(msg_path, msg)?;
            }
        }

        #[cfg(unix)]
        let seq_editor_path = dir.join("seq_editor.sh");
        #[cfg(windows)]
        let seq_editor_path = dir.join("seq_editor.cmd");
        #[cfg(unix)]
        let seq_script = "#!/bin/sh\ncp -- \"$CLEVERGIT_REBASE_TODO_SRC\" \"$1\"\n";
        #[cfg(windows)]
        let seq_script = "@echo off\r\ncopy /Y \"%CLEVERGIT_REBASE_TODO_SRC%\" \"%~1\" >nul\r\n";
        write_executable_script(&seq_editor_path, seq_script)?;

        #[cfg(unix)]
        let commit_editor_path = dir.join("commit_editor.sh");
        #[cfg(windows)]
        let commit_editor_path = dir.join("commit_editor.cmd");
        #[cfg(unix)]
        let commit_script = concat!(
            "#!/bin/sh\n",
            "IDX_FILE=\"$CLEVERGIT_MSG_DIR/idx\"\n",
            "CUR=$(cat \"$IDX_FILE\" 2>/dev/null || echo 0)\n",
            "NEXT=$((CUR + 1))\n",
            "printf '%s' \"$NEXT\" > \"$IDX_FILE\"\n",
            "MSG_FILE=\"$CLEVERGIT_MSG_DIR/msg_${NEXT}.txt\"\n",
            "if [ -f \"$MSG_FILE\" ]; then\n",
            "    cp -- \"$MSG_FILE\" \"$1\"\n",
            "else\n",
            "    grep -v '^#' \"$1\" > \"$1.cg_clean\" || true\n",
            "    mv -- \"$1.cg_clean\" \"$1\"\n",
            "fi\n",
        );
        #[cfg(windows)]
        let commit_script = concat!(
            "@echo off\r\n",
            "setlocal EnableExtensions EnableDelayedExpansion\r\n",
            "set \"IDX_FILE=%CLEVERGIT_MSG_DIR%\\idx\"\r\n",
            "set /p CUR=<\"!IDX_FILE!\"\r\n",
            "set /a NEXT=CUR+1\r\n",
            ">\"!IDX_FILE!\" echo(!NEXT!\r\n",
            "set \"MSG_FILE=%CLEVERGIT_MSG_DIR%\\msg_!NEXT!.txt\"\r\n",
            "if exist \"!MSG_FILE!\" copy /Y \"!MSG_FILE!\" \"%~1\" >nul\r\n",
        );
        write_executable_script(&commit_editor_path, commit_script)?;

        Ok(Self {
            dir,
            todo_path,
            seq_editor_path,
            commit_editor_path,
        })
    }

    fn extra_env(&self) -> Vec<(String, String)> {
        vec![
            (
                "GIT_SEQUENCE_EDITOR".to_string(),
                quote_rebase_editor_path(&self.seq_editor_path),
            ),
            (
                "CLEVERGIT_REBASE_TODO_SRC".to_string(),
                self.todo_path.to_string_lossy().into_owned(),
            ),
            (
                "GIT_EDITOR".to_string(),
                quote_rebase_editor_path(&self.commit_editor_path),
            ),
            (
                "CLEVERGIT_MSG_DIR".to_string(),
                self.dir.to_string_lossy().into_owned(),
            ),
        ]
    }
}

fn quote_rebase_editor_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    #[cfg(windows)]
    {
        format!("\"{}\"", raw.replace('"', "\\\""))
    }
    #[cfg(not(windows))]
    {
        crate::shell_single_quote(&raw)
    }
}

impl Drop for EphemeralRebaseEnv {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn write_executable_script(path: &Path, content: &str) -> Result<()> {
    let mut file = {
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o700)
                .open(path)?
        }
        #[cfg(not(unix))]
        {
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)?
        }
    };
    file.write_all(content.as_bytes())?;
    file.flush()?;
    Ok(())
}

fn build_editor_slots(items: &[InteractiveRebaseItem]) -> Vec<Option<String>> {
    let mut slots = Vec::new();
    let mut i = 0;
    while i < items.len() {
        match items[i].action {
            InteractiveRebaseAction::Reword => {
                slots.push(items[i].message.clone());
                i += 1;
            }
            InteractiveRebaseAction::Squash | InteractiveRebaseAction::Fixup => {
                let mut has_squash = false;
                let mut last_squash_msg: Option<String> = None;
                while i < items.len()
                    && matches!(
                        items[i].action,
                        InteractiveRebaseAction::Squash | InteractiveRebaseAction::Fixup
                    )
                {
                    if items[i].action == InteractiveRebaseAction::Squash {
                        has_squash = true;
                        if let Some(msg) = &items[i].message {
                            last_squash_msg = Some(msg.clone());
                        }
                    }
                    i += 1;
                }
                if has_squash {
                    slots.push(last_squash_msg);
                }
            }
            InteractiveRebaseAction::Pick
            | InteractiveRebaseAction::Edit
            | InteractiveRebaseAction::Drop => {
                i += 1;
            }
        }
    }
    slots
}

fn validate_worktree_path(path: &Path) -> Result<String> {
    let raw = path
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("Worktree path is not valid UTF-8."))?
        .trim();
    if raw.is_empty() || raw.contains('\0') || raw.contains('\n') || raw.contains('\r') {
        bail!("Worktree path is empty or contains invalid control characters.");
    }
    Ok(raw.to_string())
}

fn normalize_flow_branch(prefix: &str, name_or_branch: &str) -> Result<String> {
    let raw = name_or_branch.trim();
    if raw.is_empty() {
        bail!("Git-Flow branch name cannot be empty.");
    }
    let full = if !prefix.is_empty() && raw.starts_with(prefix) {
        raw.to_string()
    } else {
        format!("{prefix}{raw}")
    };
    validate_ref_name(&full)?;
    Ok(full)
}

fn strip_flow_prefix<'a>(prefix: &str, name_or_branch: &'a str) -> &'a str {
    let raw = name_or_branch.trim();
    if !prefix.is_empty()
        && let Some(stripped) = raw.strip_prefix(prefix)
    {
        stripped
    } else {
        raw
    }
}

impl GitEngine {
    /// Extract human-readable detail about an ongoing repository operation from `git_dir`
    /// (`rebase-merge/msgnum`+`end`, `rebase-apply/next`+`last`, `MERGE_MSG` line 1, `BISECT_TERMS`).
    pub(crate) fn detect_active_operation_detail(repo: &Path) -> Option<String> {
        let git_dir = Self::resolve_git_dir(repo);
        let rebase_merge = git_dir.join("rebase-merge");
        if rebase_merge.exists() {
            let cur = fs::read_to_string(rebase_merge.join("msgnum"))
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let end = fs::read_to_string(rebase_merge.join("end"))
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if let (Some(c), Some(e)) = (cur, end) {
                return Some(format!("Step {c}/{e}"));
            }
            return None;
        }
        let rebase_apply = git_dir.join("rebase-apply");
        if rebase_apply.exists() {
            let next = fs::read_to_string(rebase_apply.join("next"))
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let last = fs::read_to_string(rebase_apply.join("last"))
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if let (Some(n), Some(l)) = (next, last) {
                return Some(format!("Step {n}/{l}"));
            }
            return None;
        }
        if git_dir.join("MERGE_HEAD").exists() {
            return fs::read_to_string(git_dir.join("MERGE_MSG"))
                .ok()
                .and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
                .filter(|s| !s.is_empty());
        }
        if git_dir.join("CHERRY_PICK_HEAD").exists() {
            return fs::read_to_string(git_dir.join("CHERRY_PICK_HEAD"))
                .ok()
                .map(|s| s.trim().chars().take(8).collect::<String>())
                .filter(|s| !s.is_empty());
        }
        if git_dir.join("REVERT_HEAD").exists() {
            return fs::read_to_string(git_dir.join("REVERT_HEAD"))
                .ok()
                .map(|s| s.trim().chars().take(8).collect::<String>())
                .filter(|s| !s.is_empty());
        }
        if git_dir.join("BISECT_LOG").exists() {
            let terms = fs::read_to_string(git_dir.join("BISECT_TERMS"))
                .ok()
                .map(|s| {
                    s.lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .collect::<Vec<_>>()
                        .join("/")
                })
                .filter(|s| !s.is_empty());
            return Some(terms.unwrap_or_else(|| "bisect active".to_string()));
        }
        None
    }

    pub fn skip_active_operation(&mut self, repo: &Path) -> Result<()> {
        match Self::detect_active_operation(repo) {
            ActiveGitOperation::Rebasing => {
                if Self::resolve_git_dir(repo)
                    .join("rebase-apply")
                    .join("applying")
                    .exists()
                {
                    self.run_git(repo, &["am", "--skip"])?;
                } else {
                    self.run_git(repo, &["-c", "core.editor=true", "rebase", "--skip"])?;
                }
            }
            ActiveGitOperation::CherryPicking => {
                self.run_git(repo, &["cherry-pick", "--skip"])?;
            }
            ActiveGitOperation::Reverting => {
                self.run_git(repo, &["revert", "--skip"])?;
            }
            ActiveGitOperation::Bisecting => {
                self.run_git(repo, &["bisect", "skip"])?;
            }
            ActiveGitOperation::Merging => {
                bail!("Merge does not support skip; resolve conflicts and Continue, or Abort.");
            }
            ActiveGitOperation::None => {}
        }
        Ok(())
    }

    pub fn bisect_mark(&mut self, repo: &Path, good: bool) -> Result<String> {
        let sub = if good { "good" } else { "bad" };
        self.run_git(repo, &["bisect", sub])
    }

    pub fn merge_with_options(
        &mut self,
        repo: &Path,
        branch: &str,
        opts: MergeOptions,
    ) -> Result<String> {
        let branch = validate_ref_name(branch)?;
        if opts.no_ff && opts.ff_only {
            bail!("Cannot combine --no-ff and --ff-only merge options.");
        }
        let mut args = vec!["-c", "core.editor=true"];
        let custom_msg = if !opts.squash && !opts.ff_only && !opts.no_commit {
            opts.message
                .as_deref()
                .map(str::trim)
                .filter(|m| !m.is_empty())
        } else {
            None
        };
        if custom_msg.is_some() {
            args.push("-c");
            args.push("commit.cleanup=verbatim");
        }
        args.push("merge");
        if opts.no_ff {
            args.push("--no-ff");
        }
        if opts.ff_only {
            args.push("--ff-only");
        }
        if opts.squash {
            args.push("--squash");
        }
        if opts.no_commit {
            args.push("--no-commit");
        }
        if let Some(msg) = custom_msg {
            args.push("-m");
            args.push(msg);
        }
        args.push("--");
        args.push(branch);
        self.run_git(repo, &args)
    }

    pub fn rebase_with_options(
        &mut self,
        repo: &Path,
        upstream: &str,
        opts: RebaseOptions,
    ) -> Result<String> {
        let upstream = validate_ref_name(upstream)?;
        let onto_validated = opts
            .onto_new_base
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(validate_ref_name)
            .transpose()?;

        let mut args = vec!["-c", "core.editor=true", "rebase"];
        if opts.rebase_merges {
            args.push("--rebase-merges");
        }
        if opts.autostash {
            args.push("--autostash");
        }
        if let Some(onto) = onto_validated {
            args.push("--onto");
            args.push(onto);
        }
        args.push("--");
        args.push(upstream);
        self.run_git(repo, &args)
    }

    pub fn load_commits_for_interactive_rebase(
        &mut self,
        repo: &Path,
        base: &str,
    ) -> Result<Vec<CommitNode>> {
        let base = validate_ref_name(base)?;
        let range = format!("{base}..HEAD");
        let head_oid = self
            .read_git_stdout_unlogged(repo, &["rev-parse", "HEAD"])
            .unwrap_or_default();
        let format_arg = "--format=%H%x1f%h%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%ar%x1f%D%x1fN%x1f%s";
        let log_out = self.run_git(
            repo,
            &[
                "log",
                "--reverse",
                "--decorate=full",
                format_arg,
                &range,
                "--",
            ],
        )?;
        let empty_unpushed = HashSet::new();
        let commits = log_out
            .lines()
            .filter_map(|line| Self::parse_commit_log_line(line, &head_oid, &empty_unpushed))
            .collect();
        Ok(commits)
    }

    pub fn interactive_rebase(
        &mut self,
        repo: &Path,
        base: &str,
        items: &[InteractiveRebaseItem],
    ) -> Result<String> {
        self.interactive_rebase_in_tmp(repo, base, items, &std::env::temp_dir())
    }

    pub fn interactive_rebase_root(
        &mut self,
        repo: &Path,
        items: &[InteractiveRebaseItem],
    ) -> Result<String> {
        if items.is_empty() {
            bail!("Interactive rebase requires at least one commit item.");
        }
        let mut todo_lines = Vec::with_capacity(items.len());
        for item in items {
            let oid = validate_ref_name(item.oid.trim())?;
            todo_lines.push(format!("{} {oid}", item.action.git_cmd()));
        }
        let mut todo_content = todo_lines.join("\n");
        todo_content.push('\n');
        let slots = build_editor_slots(items);
        let has_custom_msg = slots.iter().any(|s| s.is_some());
        let env_guard = EphemeralRebaseEnv::create_in(&std::env::temp_dir(), &todo_content, &slots)?;
        let args: &[&str] = if has_custom_msg {
            &["-c", "commit.cleanup=verbatim", "rebase", "-i", "--root"]
        } else {
            &["rebase", "-i", "--root"]
        };
        self.run_git_internal(
            repo,
            args,
            RunGitOptions {
                stdin_data: None,
                extra_env: env_guard.extra_env(),
                extra_secrets: Vec::new(),
            },
        )
    }

    fn interactive_rebase_in_tmp(
        &mut self,
        repo: &Path,
        base: &str,
        items: &[InteractiveRebaseItem],
        base_tmp: &Path,
    ) -> Result<String> {
        let base = validate_ref_name(base)?;
        if items.is_empty() {
            bail!("Interactive rebase requires at least one commit item.");
        }
        let mut todo_lines = Vec::with_capacity(items.len());
        for item in items {
            let oid = validate_ref_name(item.oid.trim())?;
            todo_lines.push(format!("{} {oid}", item.action.git_cmd()));
        }
        let mut todo_content = todo_lines.join("\n");
        todo_content.push('\n');

        let slots = build_editor_slots(items);
        let has_custom_msg = slots.iter().any(|s| s.is_some());
        let env_guard = EphemeralRebaseEnv::create_in(base_tmp, &todo_content, &slots)?;
        let args: &[&str] = if has_custom_msg {
            &["-c", "commit.cleanup=verbatim", "rebase", "-i", "--", base]
        } else {
            &["rebase", "-i", "--", base]
        };
        self.run_git_internal(
            repo,
            args,
            RunGitOptions {
                stdin_data: None,
                extra_env: env_guard.extra_env(),
                extra_secrets: Vec::new(),
            },
        )
    }

    // =========================================================================
    // Full Git-Flow Lifecycle
    // =========================================================================

    pub(crate) fn local_branch_exists(&mut self, repo: &Path, branch: &str) -> bool {
        self.run_git(
            repo,
            &[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("refs/heads/{branch}"),
            ],
        )
        .is_ok()
    }

    fn ensure_develop_branch(&mut self, repo: &Path, cfg: &GitFlowConfig) -> Result<(String, String)> {
        let main_br = validate_ref_name(cfg.main_branch.trim())?.to_string();
        if cfg.mode == cg_core::GitFlowMode::Light {
            // Git-Flow Light: single long-lived trunk (no separate develop branch)
            let trunk = if self.local_branch_exists(repo, &main_br) {
                main_br.clone()
            } else {
                self.run_git(repo, &["symbolic-ref", "--short", "HEAD"])
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| main_br.clone())
            };
            return Ok((trunk.clone(), trunk));
        }
        let develop_br = validate_ref_name(cfg.develop_branch.trim())?.to_string();
        if !self.local_branch_exists(repo, &develop_br) {
            let base = if self.local_branch_exists(repo, &main_br) {
                main_br.as_str()
            } else {
                "HEAD"
            };
            self.create_branch(repo, &develop_br, base, false)?;
        }
        Ok((main_br, develop_br))
    }

    pub fn git_flow_init(&mut self, repo: &Path, cfg: &GitFlowConfig) -> Result<()> {
        let (main_br, develop_br) = self.ensure_develop_branch(repo, cfg)?;
        self.run_git(repo, &["config", "gitflow.branch.master", &main_br])?;
        self.run_git(repo, &["config", "gitflow.branch.develop", &develop_br])?;
        self.run_git(repo, &["config", "gitflow.prefix.feature", &cfg.feature_prefix])?;
        self.run_git(repo, &["config", "gitflow.prefix.release", &cfg.release_prefix])?;
        self.run_git(repo, &["config", "gitflow.prefix.hotfix", &cfg.hotfix_prefix])?;
        self.run_git(repo, &["config", "gitflow.prefix.support", &cfg.support_prefix])?;
        self.run_git(
            repo,
            &["config", "gitflow.prefix.versiontag", &cfg.version_tag_prefix],
        )?;
        Ok(())
    }

    pub fn git_flow_start_feature(
        &mut self,
        repo: &Path,
        cfg: &GitFlowConfig,
        name: &str,
    ) -> Result<()> {
        let (_main_br, develop_br) = self.ensure_develop_branch(repo, cfg)?;
        let branch = normalize_flow_branch(&cfg.feature_prefix, name)?;
        self.create_branch(repo, &branch, &develop_br, true)
    }

    pub fn git_flow_finish_feature(
        &mut self,
        repo: &Path,
        cfg: &GitFlowConfig,
        name_or_branch: &str,
    ) -> Result<()> {
        self.git_flow_finish_feature_with_options(repo, cfg, name_or_branch, true, false)
    }

    pub fn git_flow_finish_feature_with_options(
        &mut self,
        repo: &Path,
        cfg: &GitFlowConfig,
        name_or_branch: &str,
        delete_branch: bool,
        squash: bool,
    ) -> Result<()> {
        let (_main_br, develop_br) = self.ensure_develop_branch(repo, cfg)?;
        let branch = normalize_flow_branch(&cfg.feature_prefix, name_or_branch)?;
        self.checkout_ref(repo, &develop_br)?;
        self.merge_with_options(
            repo,
            &branch,
            MergeOptions {
                no_ff: !squash,
                squash,
                ..Default::default()
            },
        )?;
        if squash {
            let msg = format!("Finish feature {branch} (squash)");
            self.commit(repo, &msg, false, false, false)?;
        }
        if delete_branch {
            self.delete_branch(repo, &branch, squash)?;
        }
        Ok(())
    }

    pub fn git_flow_start_release(
        &mut self,
        repo: &Path,
        cfg: &GitFlowConfig,
        version: &str,
    ) -> Result<()> {
        let (_main_br, develop_br) = self.ensure_develop_branch(repo, cfg)?;
        let branch = normalize_flow_branch(&cfg.release_prefix, version)?;
        self.create_branch(repo, &branch, &develop_br, true)
    }

    pub fn git_flow_finish_release(
        &mut self,
        repo: &Path,
        cfg: &GitFlowConfig,
        version_or_branch: &str,
    ) -> Result<()> {
        self.git_flow_finish_release_with_options(repo, cfg, version_or_branch, true, None, true)
    }

    pub fn git_flow_finish_release_with_options(
        &mut self,
        repo: &Path,
        cfg: &GitFlowConfig,
        version_or_branch: &str,
        create_tag: bool,
        tag_message: Option<&str>,
        delete_branch: bool,
    ) -> Result<()> {
        let main_br = validate_ref_name(cfg.main_branch.trim())?.to_string();
        let develop_br = validate_ref_name(cfg.develop_branch.trim())?.to_string();
        let branch = normalize_flow_branch(&cfg.release_prefix, version_or_branch)?;
        let version = strip_flow_prefix(&cfg.release_prefix, version_or_branch);

        self.checkout_ref(repo, &main_br)?;
        self.merge_with_options(
            repo,
            &branch,
            MergeOptions {
                no_ff: true,
                ..Default::default()
            },
        )?;
        if create_tag {
            let tag_name = format!("{}{}", cfg.version_tag_prefix, version);
            let default_msg = format!("Release {version}");
            let msg = tag_message
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .unwrap_or(&default_msg);
            self.create_tag(repo, &tag_name, &main_br, Some(msg))?;
        }
        if self.local_branch_exists(repo, &develop_br) {
            self.checkout_ref(repo, &develop_br)?;
            self.merge_with_options(
                repo,
                &branch,
                MergeOptions {
                    no_ff: true,
                    ..Default::default()
                },
            )?;
        }
        if delete_branch {
            self.delete_branch(repo, &branch, false)?;
        }
        Ok(())
    }

    pub fn git_flow_start_hotfix(
        &mut self,
        repo: &Path,
        cfg: &GitFlowConfig,
        version: &str,
    ) -> Result<()> {
        let main_br = validate_ref_name(cfg.main_branch.trim())?.to_string();
        let _develop_br = validate_ref_name(cfg.develop_branch.trim())?.to_string();
        let branch = normalize_flow_branch(&cfg.hotfix_prefix, version)?;
        let base = if self.local_branch_exists(repo, &main_br) {
            main_br.as_str()
        } else {
            "HEAD"
        };
        self.create_branch(repo, &branch, base, true)
    }

    pub fn git_flow_finish_hotfix(
        &mut self,
        repo: &Path,
        cfg: &GitFlowConfig,
        version_or_branch: &str,
    ) -> Result<()> {
        self.git_flow_finish_hotfix_with_options(repo, cfg, version_or_branch, true, None, true)
    }

    pub fn git_flow_finish_hotfix_with_options(
        &mut self,
        repo: &Path,
        cfg: &GitFlowConfig,
        version_or_branch: &str,
        create_tag: bool,
        tag_message: Option<&str>,
        delete_branch: bool,
    ) -> Result<()> {
        let main_br = validate_ref_name(cfg.main_branch.trim())?.to_string();
        let develop_br = validate_ref_name(cfg.develop_branch.trim())?.to_string();
        let branch = normalize_flow_branch(&cfg.hotfix_prefix, version_or_branch)?;
        let version = strip_flow_prefix(&cfg.hotfix_prefix, version_or_branch);

        self.checkout_ref(repo, &main_br)?;
        self.merge_with_options(
            repo,
            &branch,
            MergeOptions {
                no_ff: true,
                ..Default::default()
            },
        )?;
        if create_tag {
            let tag_name = format!("{}{}", cfg.version_tag_prefix, version);
            let default_msg = format!("Hotfix {version}");
            let msg = tag_message
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .unwrap_or(&default_msg);
            self.create_tag(repo, &tag_name, &main_br, Some(msg))?;
        }
        if self.local_branch_exists(repo, &develop_br) {
            self.checkout_ref(repo, &develop_br)?;
            self.merge_with_options(
                repo,
                &branch,
                MergeOptions {
                    no_ff: true,
                    ..Default::default()
                },
            )?;
        }
        if delete_branch {
            self.delete_branch(repo, &branch, false)?;
        }
        Ok(())
    }

    pub fn git_flow_start_support(
        &mut self,
        repo: &Path,
        cfg: &GitFlowConfig,
        name: &str,
        base: Option<&str>,
    ) -> Result<()> {
        let main_br = validate_ref_name(cfg.main_branch.trim())?.to_string();
        let _develop_br = validate_ref_name(cfg.develop_branch.trim())?.to_string();
        let branch = normalize_flow_branch(&cfg.support_prefix, name)?;
        let start_point = match base.map(str::trim).filter(|s| !s.is_empty()) {
            Some(b) => validate_ref_name(b)?,
            None => {
                if self.local_branch_exists(repo, &main_br) {
                    main_br.as_str()
                } else {
                    "HEAD"
                }
            }
        };
        self.create_branch(repo, &branch, start_point, true)
    }

    // =========================================================================
    // Remotes, Worktrees, Submodules & Reflog
    // =========================================================================

    pub fn add_remote(&mut self, repo: &Path, name: &str, url: &str) -> Result<()> {
        let name = validate_ref_name(name)?;
        let url = validate_clone_url(url)?;
        self.run_git(repo, &["remote", "add", "--", name, &url])?;
        Ok(())
    }

    pub fn set_remote_url(
        &mut self,
        repo: &Path,
        name: &str,
        url: &str,
        push: bool,
    ) -> Result<()> {
        let name = validate_ref_name(name)?;
        let url = validate_clone_url(url)?;
        if push {
            self.run_git(repo, &["remote", "set-url", "--push", "--", name, &url])?;
        } else {
            self.run_git(repo, &["remote", "set-url", "--", name, &url])?;
        }
        Ok(())
    }

    pub fn set_remote_urls(
        &mut self,
        repo: &Path,
        name: &str,
        fetch_url: &str,
        push_url: Option<&str>,
    ) -> Result<()> {
        let name = validate_ref_name(name)?;
        let fetch_url = validate_clone_url(fetch_url)?;
        let push_url = push_url
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .map(validate_clone_url)
            .transpose()?;
        self.run_git(repo, &["remote", "set-url", "--", name, &fetch_url])?;
        match push_url {
            Some(push_u) if push_u != fetch_url => {
                self.run_git(repo, &["remote", "set-url", "--push", "--", name, &push_u])?;
            }
            _ => {
                let key = format!("remote.{name}.pushurl");
                if self.run_git(repo, &["config", "--get-all", &key]).is_ok() {
                    self.run_git(repo, &["config", "--unset-all", &key])?;
                }
            }
        }
        Ok(())
    }

    pub fn rename_remote(&mut self, repo: &Path, old_name: &str, new_name: &str) -> Result<()> {
        let old_name = validate_ref_name(old_name)?;
        let new_name = validate_ref_name(new_name)?;
        self.run_git(repo, &["remote", "rename", "--", old_name, new_name])?;
        Ok(())
    }

    pub fn remove_remote(&mut self, repo: &Path, name: &str) -> Result<()> {
        let name = validate_ref_name(name)?;
        self.run_git(repo, &["remote", "remove", "--", name])?;
        Ok(())
    }

    pub fn prune_remote(
        &mut self,
        repo: &Path,
        name: &str,
        auth: Option<&CloneAuth>,
    ) -> Result<String> {
        let name = validate_ref_name(name)?;
        self.run_remote_git_with_auth(repo, &["remote", "prune", "--", name], auth)
    }

    pub fn add_worktree(
        &mut self,
        repo: &Path,
        path: &Path,
        branch: &str,
        create_branch: bool,
    ) -> Result<String> {
        let wt_path = validate_worktree_path(path)?;
        let branch = validate_ref_name(branch)?;
        if create_branch {
            self.run_git(repo, &["worktree", "add", "-b", branch, "--", &wt_path, "HEAD"])
        } else {
            self.run_git(repo, &["worktree", "add", "--", &wt_path, branch])
        }
    }

    pub fn remove_worktree(&mut self, repo: &Path, path: &Path, force: bool) -> Result<String> {
        let wt_path = validate_worktree_path(path)?;
        if force {
            self.run_git(repo, &["worktree", "remove", "--force", "--", &wt_path])
        } else {
            self.run_git(repo, &["worktree", "remove", "--", &wt_path])
        }
    }

    pub fn prune_worktree(&mut self, repo: &Path) -> Result<String> {
        self.run_git(repo, &["worktree", "prune"])
    }

    pub fn submodule_init(&mut self, repo: &Path, path: Option<&str>) -> Result<String> {
        if let Some(p) = path.map(str::trim).filter(|s| !s.is_empty()) {
            let rel = normalize_repo_rel_posix(p)?;
            self.run_git(repo, &["submodule", "init", "--", &rel])
        } else {
            self.run_git(repo, &["submodule", "init"])
        }
    }

    pub fn submodule_update(
        &mut self,
        repo: &Path,
        recursive: bool,
        init: bool,
    ) -> Result<String> {
        self.submodule_update_with_auth(repo, recursive, init, None)
    }

    pub fn submodule_update_with_auth(
        &mut self,
        repo: &Path,
        recursive: bool,
        init: bool,
        auth: Option<&CloneAuth>,
    ) -> Result<String> {
        let mut args = vec!["submodule", "update"];
        if init {
            args.push("--init");
        }
        if recursive {
            args.push("--recursive");
        }
        self.run_remote_git_with_auth(repo, &args, auth)
    }

    pub fn submodule_sync(&mut self, repo: &Path, recursive: bool) -> Result<String> {
        if recursive {
            self.run_git(repo, &["submodule", "sync", "--recursive"])
        } else {
            self.run_git(repo, &["submodule", "sync"])
        }
    }

    pub fn submodule_deinit(
        &mut self,
        repo: &Path,
        path: &str,
        force: bool,
    ) -> Result<String> {
        let rel = normalize_repo_rel_posix(path)?;
        if force {
            self.run_git(repo, &["submodule", "deinit", "--force", "--", &rel])
        } else {
            self.run_git(repo, &["submodule", "deinit", "--", &rel])
        }
    }

    pub fn load_reflog(&mut self, repo: &Path, limit: usize) -> Result<Vec<ReflogEntry>> {
        if !repo.is_dir() {
            bail!("Repository path not found: {}", repo.display());
        }
        if self
            .read_git_stdout_unlogged(repo, &["rev-parse", "--verify", "HEAD"])
            .is_none()
        {
            return Ok(Vec::new());
        }
        let max_arg = format!("-n{}", limit.max(1));
        let out = self.run_git(
            repo,
            &[
                "reflog",
                "show",
                &max_arg,
                "--format=%gd%x1f%H%x1f%h%x1f%gs%x1f%cr%x1f%an",
            ],
        )?;
        let mut entries = Vec::new();
        for line in out.lines() {
            let cols: Vec<&str> = line.split('\x1f').collect();
            if cols.len() < 6 {
                continue;
            }
            entries.push(ReflogEntry {
                selector: cols[0].to_string(),
                oid: cols[1].to_string(),
                short_oid: cols[2].to_string(),
                action: cols[3].to_string(),
                date_relative: cols[4].to_string(),
                author: cols[5].to_string(),
            });
        }
        Ok(entries)
    }

    // =========================================================================
    // Multi-File Batch Working Tree Operations (F18 Deliverable 2)
    // =========================================================================

    pub fn stage_files(&mut self, repo: &Path, paths: &[String]) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        let normalized: Vec<String> = paths
            .iter()
            .map(|p| normalize_repo_rel_posix(p))
            .collect::<Result<Vec<_>>>()?;
        for chunk in normalized.chunks(128) {
            let mut args: Vec<&str> = Vec::with_capacity(3 + chunk.len());
            args.push("--literal-pathspecs");
            args.push("add");
            args.push("--");
            for p in chunk {
                args.push(p.as_str());
            }
            self.run_git(repo, &args)?;
        }
        Ok(())
    }

    pub fn unstage_files(&mut self, repo: &Path, paths: &[String]) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        let normalized: Vec<String> = paths
            .iter()
            .map(|p| normalize_repo_rel_posix(p))
            .collect::<Result<Vec<_>>>()?;
        let has_head = self.run_git(repo, &["rev-parse", "--verify", "HEAD"]).is_ok();
        for chunk in normalized.chunks(128) {
            if has_head {
                let mut restore_args: Vec<&str> = Vec::with_capacity(4 + chunk.len());
                restore_args.push("--literal-pathspecs");
                restore_args.push("restore");
                restore_args.push("--staged");
                restore_args.push("--");
                for p in chunk {
                    restore_args.push(p.as_str());
                }
                self.run_git(repo, &restore_args)?;
            } else {
                let mut rm_args: Vec<&str> = Vec::with_capacity(4 + chunk.len());
                rm_args.push("--literal-pathspecs");
                rm_args.push("rm");
                rm_args.push("--cached");
                rm_args.push("--");
                for p in chunk {
                    rm_args.push(p.as_str());
                }
                self.run_git(repo, &rm_args)?;
            }
        }
        Ok(())
    }

    pub fn discard_files(&mut self, repo: &Path, items: &[(String, bool)]) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let mut untracked_paths = Vec::new();
        let mut tracked_rel_paths = Vec::new();
        for (raw_path, untracked) in items {
            let safe_leaf = resolve_repo_leaf_no_follow(repo, raw_path)?;
            let git_rel = normalize_repo_rel_posix(raw_path)?;
            if *untracked {
                untracked_paths.push(safe_leaf);
            } else {
                tracked_rel_paths.push(git_rel);
            }
        }
        for leaf in untracked_paths {
            if let Ok(meta) = fs::symlink_metadata(&leaf) {
                let ft = meta.file_type();
                if ft.is_symlink() || ft.is_file() {
                    fs::remove_file(&leaf)?;
                } else if ft.is_dir() {
                    fs::remove_dir_all(&leaf)?;
                }
            }
        }
        for chunk in tracked_rel_paths.chunks(128) {
            let mut args: Vec<&str> = Vec::with_capacity(3 + chunk.len());
            args.push("--literal-pathspecs");
            args.push("checkout");
            args.push("--");
            for p in chunk {
                args.push(p.as_str());
            }
            self.run_git(repo, &args)?;
        }
        Ok(())
    }

    pub fn reset_ref_with_mode(
        &mut self,
        repo: &Path,
        target: &str,
        mode: ResetMode,
    ) -> Result<()> {
        self.reset_to_commit(repo, target, mode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::init_temp_git_repo;

    #[test]
    fn test_skip_active_operation_and_bisect_mark() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        // Build 3 commits: c1 (good), c2 (bad), c3
        fs::write(repo.join("f.txt"), "1\n").expect("write 1");
        engine.run_git(repo, &["add", "f.txt"]).expect("add");
        let c1 = engine
            .commit(repo, "c1", false, false, false)
            .and_then(|_| engine.run_git(repo, &["rev-parse", "HEAD"]))
            .expect("c1")
            .trim()
            .to_string();

        fs::write(repo.join("f.txt"), "2\n").expect("write 2");
        engine.run_git(repo, &["add", "f.txt"]).expect("add");
        engine.commit(repo, "c2", false, false, false).expect("c2");

        fs::write(repo.join("f.txt"), "3\n").expect("write 3");
        engine.run_git(repo, &["add", "f.txt"]).expect("add");
        let c3 = engine
            .commit(repo, "c3", false, false, false)
            .and_then(|_| engine.run_git(repo, &["rev-parse", "HEAD"]))
            .expect("c3")
            .trim()
            .to_string();

        // Merging must reject skip_active_operation cleanly
        engine.create_branch(repo, "side", &c1, true).expect("side");
        fs::write(repo.join("f.txt"), "side\n").expect("write side");
        engine.run_git(repo, &["add", "f.txt"]).expect("add side");
        engine.commit(repo, "side", false, false, false).expect("commit side");
        engine.checkout_ref(repo, "main").expect("checkout main");
        assert!(engine.merge_branch(repo, "side", false, false).is_err());
        assert_eq!(
            GitEngine::detect_active_operation(repo),
            ActiveGitOperation::Merging
        );
        let snap = engine.load_snapshot(repo, 20).expect("snap merge");
        assert!(snap.active_operation_detail.is_some());
        assert!(engine.skip_active_operation(repo).is_err());
        engine.abort_active_operation(repo).expect("abort merge");

        // Cherry-pick conflict -> skip_active_operation returns cleanly to None
        assert!(engine.cherry_pick(repo, &c1, false).is_ok() || GitEngine::detect_active_operation(repo) == ActiveGitOperation::CherryPicking);
        if GitEngine::detect_active_operation(repo) == ActiveGitOperation::CherryPicking {
            engine.skip_active_operation(repo).expect("skip cherry-pick");
        }
        // Trigger a guaranteed cherry-pick conflict from `side`
        let side_oid = engine
            .run_git(repo, &["rev-parse", "side"])
            .expect("side oid")
            .trim()
            .to_string();
        assert!(engine.cherry_pick(repo, &side_oid, false).is_err());
        assert_eq!(
            GitEngine::detect_active_operation(repo),
            ActiveGitOperation::CherryPicking
        );
        let snap_cp = engine.load_snapshot(repo, 20).expect("snap cp");
        assert!(snap_cp.active_operation_detail.is_some());
        engine.skip_active_operation(repo).expect("skip cherry-pick");
        assert_eq!(
            GitEngine::detect_active_operation(repo),
            ActiveGitOperation::None
        );

        // Rebase conflict -> active_operation_detail Step X/Y + skip_active_operation
        engine.checkout_ref(repo, "side").expect("checkout side");
        assert!(
            engine
                .rebase_with_options(repo, "main", RebaseOptions::default())
                .is_err()
        );
        assert_eq!(
            GitEngine::detect_active_operation(repo),
            ActiveGitOperation::Rebasing
        );
        let snap_rb = engine.load_snapshot(repo, 20).expect("snap rebase");
        assert_eq!(snap_rb.active_operation_detail.as_deref(), Some("Step 1/1"));
        engine.skip_active_operation(repo).expect("skip rebase");
        assert_eq!(
            GitEngine::detect_active_operation(repo),
            ActiveGitOperation::None
        );
        engine.checkout_ref(repo, "main").expect("checkout main");

        // Revert conflict -> skip_active_operation returns cleanly to None
        assert!(engine.revert_commit(repo, &c1).is_err());
        assert_eq!(
            GitEngine::detect_active_operation(repo),
            ActiveGitOperation::Reverting
        );
        let snap_rv = engine.load_snapshot(repo, 20).expect("snap revert");
        assert!(snap_rv.active_operation_detail.is_some());
        engine.skip_active_operation(repo).expect("skip revert");
        assert_eq!(
            GitEngine::detect_active_operation(repo),
            ActiveGitOperation::None
        );

        // Bisect start + bad/good bounds -> BISECT_TERMS detail + bisect_mark + skip + abort
        engine
            .run_git(repo, &["bisect", "start"])
            .expect("bisect start");
        assert_eq!(
            GitEngine::detect_active_operation(repo),
            ActiveGitOperation::Bisecting
        );
        let snap_bi_start = engine.load_snapshot(repo, 20).expect("snap bisect start");
        assert!(snap_bi_start.active_operation_detail.is_some());

        engine
            .run_git(repo, &["bisect", "bad", &c3])
            .expect("bad c3");
        engine
            .run_git(repo, &["bisect", "good", &c1])
            .expect("good c1");
        let snap_bi_terms = engine.load_snapshot(repo, 20).expect("snap bisect terms");
        assert_eq!(
            snap_bi_terms.active_operation_detail.as_deref(),
            Some("bad/good")
        );
        let _ = engine.skip_active_operation(repo);
        let mark_out = engine.bisect_mark(repo, true).expect("bisect_mark good");
        assert!(
            mark_out.contains("first bad commit") || mark_out.contains("Bisecting:"),
            "unexpected bisect output: {mark_out}"
        );
        engine.abort_active_operation(repo).expect("abort bisect");
        assert_eq!(
            GitEngine::detect_active_operation(repo),
            ActiveGitOperation::None
        );
    }

    #[test]
    fn test_merge_with_options_and_rebase_with_options() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        fs::write(repo.join("base.txt"), "base\n").expect("write");
        engine.run_git(repo, &["add", "base.txt"]).expect("add");
        let base_oid = engine
            .commit(repo, "base", false, false, false)
            .and_then(|_| engine.run_git(repo, &["rev-parse", "HEAD"]))
            .expect("base")
            .trim()
            .to_string();

        // Reject --no-ff + --ff-only
        assert!(
            engine
                .merge_with_options(
                    repo,
                    "main",
                    MergeOptions {
                        no_ff: true,
                        ff_only: true,
                        ..Default::default()
                    }
                )
                .is_err()
        );

        // Feature 1: --no-ff with custom message
        engine.create_branch(repo, "f1", "HEAD", true).expect("f1");
        fs::write(repo.join("f1.txt"), "1\n").expect("write f1");
        engine.run_git(repo, &["add", "f1.txt"]).expect("add f1");
        engine.commit(repo, "f1 commit", false, false, false).expect("commit f1");
        engine.checkout_ref(repo, "main").expect("main");
        engine
            .merge_with_options(
                repo,
                "f1",
                MergeOptions {
                    no_ff: true,
                    message: Some("Custom no-ff merge".to_string()),
                    ..Default::default()
                },
            )
            .expect("merge no-ff");
        let subj = engine.run_git(repo, &["log", "-n1", "--format=%s"]).expect("subj");
        assert_eq!(subj.trim(), "Custom no-ff merge");
        let parents = engine.run_git(repo, &["rev-list", "--parents", "-n1", "HEAD"]).expect("parents");
        assert_eq!(parents.split_whitespace().count(), 3);

        // Feature 2: --ff-only succeeds when fast-forwardable
        engine.create_branch(repo, "f2", "HEAD", true).expect("f2");
        fs::write(repo.join("f2.txt"), "2\n").expect("write f2");
        engine.run_git(repo, &["add", "f2.txt"]).expect("add f2");
        engine.commit(repo, "f2 commit", false, false, false).expect("commit f2");
        engine.checkout_ref(repo, "main").expect("main");
        engine
            .merge_with_options(
                repo,
                "f2",
                MergeOptions {
                    ff_only: true,
                    ..Default::default()
                },
            )
            .expect("merge ff-only");
        assert!(repo.join("f2.txt").exists());

        // Feature 3: --squash stages without creating commit
        engine.create_branch(repo, "f3", "HEAD", true).expect("f3");
        fs::write(repo.join("f3.txt"), "3\n").expect("write f3");
        engine.run_git(repo, &["add", "f3.txt"]).expect("add f3");
        engine.commit(repo, "f3 commit", false, false, false).expect("commit f3");
        engine.checkout_ref(repo, "main").expect("main");
        engine
            .merge_with_options(
                repo,
                "f3",
                MergeOptions {
                    squash: true,
                    ..Default::default()
                },
            )
            .expect("merge squash");
        let status = engine.run_git(repo, &["status", "--porcelain"]).expect("status");
        assert!(status.contains("A  f3.txt"));
        engine.commit(repo, "squashed f3", false, false, false).expect("commit squash");

        // Rebase with autostash & onto_new_base
        engine.create_branch(repo, "old_base", &base_oid, true).expect("old_base");
        fs::write(repo.join("ob.txt"), "ob\n").expect("ob");
        engine.run_git(repo, &["add", "ob.txt"]).expect("add ob");
        engine.commit(repo, "ob", false, false, false).expect("commit ob");
        engine.create_branch(repo, "topic", "HEAD", true).expect("topic");
        fs::write(repo.join("topic.txt"), "t\n").expect("topic");
        engine.run_git(repo, &["add", "topic.txt"]).expect("add topic");
        engine.commit(repo, "topic commit", false, false, false).expect("commit topic");
        // Dirty tracked file for autostash
        fs::write(repo.join("README.md"), "dirty autostash\n").expect("dirty");
        engine
            .rebase_with_options(
                repo,
                "old_base",
                RebaseOptions {
                    rebase_merges: true,
                    autostash: true,
                    onto_new_base: Some("main".to_string()),
                },
            )
            .expect("rebase onto main");
        assert!(repo.join("f3.txt").exists());
        assert!(!repo.join("ob.txt").exists());
        assert_eq!(
            fs::read_to_string(repo.join("README.md")).expect("read dirty"),
            "dirty autostash\n"
        );
    }

    #[test]
    fn test_interactive_rebase_pick_reword_squash_block_fixup_drop() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        fs::write(repo.join("a.txt"), "0\n").expect("write a");
        engine.run_git(repo, &["add", "a.txt"]).expect("add a");
        let base = engine
            .commit(repo, "base", false, false, false)
            .and_then(|_| engine.run_git(repo, &["rev-parse", "HEAD"]))
            .expect("base")
            .trim()
            .to_string();

        let mut oids = Vec::new();
        for (fname, msg) in [
            ("c1.txt", "commit 1"),
            ("c2.txt", "commit 2"),
            ("c3.txt", "commit 3"),
            ("c4.txt", "commit 4"),
            ("c5.txt", "commit 5"),
        ] {
            fs::write(repo.join(fname), format!("{msg}\n")).expect("write");
            engine.run_git(repo, &["add", fname]).expect("add");
            let oid = engine
                .commit(repo, msg, false, false, false)
                .and_then(|_| engine.run_git(repo, &["rev-parse", "HEAD"]))
                .expect("commit")
                .trim()
                .to_string();
            oids.push(oid);
        }

        let loaded = engine
            .load_commits_for_interactive_rebase(repo, &base)
            .expect("load_commits_for_interactive_rebase");
        assert_eq!(loaded.len(), 5);
        assert_eq!(loaded[0].oid, oids[0]);
        assert_eq!(loaded[4].oid, oids[4]);

        // Plan:
        // 0: Reword c1 -> "reworded 1"
        // 1: Squash c2 + 2: Squash c3 -> "squashed 2+3" (contiguous squash block!)
        // 3: Drop c4
        // 4: Pick c5 (moved before or kept at end)
        let items = vec![
            InteractiveRebaseItem {
                oid: oids[0].clone(),
                action: InteractiveRebaseAction::Reword,
                message: Some("reworded 1".to_string()),
            },
            InteractiveRebaseItem {
                oid: oids[1].clone(),
                action: InteractiveRebaseAction::Squash,
                message: None,
            },
            InteractiveRebaseItem {
                oid: oids[2].clone(),
                action: InteractiveRebaseAction::Squash,
                message: Some("squashed 1+2+3".to_string()),
            },
            InteractiveRebaseItem {
                oid: oids[3].clone(),
                action: InteractiveRebaseAction::Drop,
                message: None,
            },
            InteractiveRebaseItem {
                oid: oids[4].clone(),
                action: InteractiveRebaseAction::Pick,
                message: None,
            },
        ];

        engine
            .interactive_rebase(repo, &base, &items)
            .expect("interactive_rebase");

        let subjects = engine
            .run_git(repo, &["log", "--reverse", "--format=%s", &format!("{base}..HEAD")])
            .expect("log");
        let lines: Vec<&str> = subjects.lines().collect();
        assert_eq!(lines, vec!["squashed 1+2+3", "commit 5"]);
        assert!(!repo.join("c4.txt").exists(), "c4 must have been dropped");
        assert!(repo.join("c1.txt").exists());
        assert!(repo.join("c2.txt").exists());
        assert!(repo.join("c3.txt").exists());
        assert!(repo.join("c5.txt").exists());
    }

    #[test]
    fn test_full_git_flow_lifecycle_feature_release_hotfix_support() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);
        let cfg = GitFlowConfig::default();

        // Start feature WITHOUT calling git_flow_init first (auto-creates develop)
        engine
            .git_flow_start_feature(repo, &cfg, "auth")
            .expect("start feature");
        let cur = engine.run_git(repo, &["branch", "--show-current"]).expect("cur");
        assert_eq!(cur.trim(), "feature/auth");
        fs::write(repo.join("auth.rs"), "pub fn auth() {}\n").expect("write auth");
        engine.run_git(repo, &["add", "auth.rs"]).expect("add auth");
        engine.commit(repo, "feat: auth", false, false, false).expect("commit auth");

        // Finish using short name
        engine
            .git_flow_finish_feature(repo, &cfg, "auth")
            .expect("finish feature");
        assert_eq!(
            engine
                .run_git(repo, &["branch", "--show-current"])
                .expect("cur")
                .trim(),
            "develop"
        );
        assert!(repo.join("auth.rs").exists());

        // Init writes config
        engine.git_flow_init(repo, &cfg).expect("git_flow_init");
        let gf_dev = engine
            .run_git(repo, &["config", "--get", "gitflow.branch.develop"])
            .expect("gf config");
        assert_eq!(gf_dev.trim(), "develop");

        // Release start & finish
        engine
            .git_flow_start_release(repo, &cfg, "1.0.0")
            .expect("start release");
        assert_eq!(
            engine
                .run_git(repo, &["branch", "--show-current"])
                .expect("cur")
                .trim(),
            "release/1.0.0"
        );
        fs::write(repo.join("VERSION"), "1.0.0\n").expect("write version");
        engine.run_git(repo, &["add", "VERSION"]).expect("add version");
        engine.commit(repo, "chore: release 1.0.0", false, false, false).expect("commit rel");
        engine
            .git_flow_finish_release_with_options(
                repo,
                &cfg,
                "1.0.0",
                true,
                Some("Release v1.0.0"),
                true,
            )
            .expect("finish release");
        let tags = engine.run_git(repo, &["tag", "-l"]).expect("tags");
        assert!(tags.lines().any(|t| t == "v1.0.0"));

        // Hotfix start & finish
        engine
            .git_flow_start_hotfix(repo, &cfg, "1.0.1")
            .expect("start hotfix");
        assert_eq!(
            engine
                .run_git(repo, &["branch", "--show-current"])
                .expect("cur")
                .trim(),
            "hotfix/1.0.1"
        );
        fs::write(repo.join("VERSION"), "1.0.1\n").expect("write hotfix");
        engine.run_git(repo, &["add", "VERSION"]).expect("add hotfix");
        engine.commit(repo, "fix: hotfix 1.0.1", false, false, false).expect("commit hf");
        engine
            .git_flow_finish_hotfix(repo, &cfg, "hotfix/1.0.1")
            .expect("finish hotfix");
        let tags2 = engine.run_git(repo, &["tag", "-l"]).expect("tags2");
        assert!(tags2.lines().any(|t| t == "v1.0.1"));

        // Support start
        engine
            .git_flow_start_support(repo, &cfg, "lts-1", Some("v1.0.0"))
            .expect("start support");
        assert_eq!(
            engine
                .run_git(repo, &["branch", "--show-current"])
                .expect("cur")
                .trim(),
            "support/lts-1"
        );
    }

    #[test]
    fn test_remotes_worktrees_submodules_and_reflog() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let bare = dir.path().join("bare.git");
        fs::create_dir_all(&bare).expect("mkdir bare");
        let mut bare_eng = GitEngine::new();
        bare_eng.run_git(&bare, &["init", "--bare", "-b", "main"]).expect("init bare");

        let sub_src = dir.path().join("sub_src");
        fs::create_dir_all(&sub_src).expect("mkdir sub_src");
        let _ = init_temp_git_repo(&sub_src);

        let repo = dir.path().join("main_repo");
        fs::create_dir_all(&repo).expect("mkdir main_repo");
        let mut engine = init_temp_git_repo(&repo);

        // Remotes CRUD + prune + injection rejection
        assert!(engine.add_remote(&repo, "--bad", "https://example.com/r.git").is_err());
        assert!(engine.add_remote(&repo, "bad", "--upload-pack=evil").is_err());
        engine
            .add_remote(&repo, "upstream", bare.to_str().unwrap())
            .expect("add_remote");
        engine
            .set_remote_url(&repo, "upstream", "https://example.com/fetch.git", false)
            .expect("set_remote_url fetch");
        engine
            .set_remote_url(&repo, "upstream", "ssh://git@example.com/push.git", true)
            .expect("set_remote_url push");
        let snap = engine.load_snapshot(&repo, 20).expect("snap");
        let rem = snap.remotes.iter().find(|r| r.name == "upstream").expect("upstream");
        assert_eq!(rem.fetch_url, "https://example.com/fetch.git");
        assert_eq!(rem.push_url, "ssh://git@example.com/push.git");

        engine.rename_remote(&repo, "upstream", "origin").expect("rename_remote");
        engine
            .set_remote_url(&repo, "origin", bare.to_str().unwrap(), false)
            .expect("reset fetch url");
        engine.prune_remote(&repo, "origin", None).expect("prune_remote");
        engine.remove_remote(&repo, "origin").expect("remove_remote");

        // Worktrees add/remove/prune
        let wt_dir = dir.path().join("wt_feat");
        engine
            .add_worktree(&repo, &wt_dir, "wt-feat", true)
            .expect("add_worktree");
        assert!(wt_dir.join(".git").exists());
        engine
            .remove_worktree(&repo, &wt_dir, false)
            .expect("remove_worktree");
        engine.prune_worktree(&repo).expect("prune_worktree");

        // Submodules init/update/sync/deinit
        engine
            .run_git(
                &repo,
                &[
                    "-c",
                    "protocol.file.allow=always",
                    "submodule",
                    "add",
                    sub_src.to_str().unwrap(),
                    "vendor/sub",
                ],
            )
            .expect("submodule add");
        engine.commit(&repo, "add sub", false, false, false).expect("commit sub");
        engine.submodule_init(&repo, Some("vendor/sub")).expect("submodule_init");
        engine.submodule_sync(&repo, true).expect("submodule_sync");
        engine.submodule_update(&repo, true, false).expect("submodule_update");
        assert!(engine.submodule_deinit(&repo, "../escape", true).is_err());
        engine.submodule_deinit(&repo, "vendor/sub", true).expect("submodule_deinit");

        // Reflog
        let reflog = engine.load_reflog(&repo, 15).expect("load_reflog");
        assert!(!reflog.is_empty());
        assert!(reflog[0].selector.starts_with("HEAD@{"));
    }

    #[test]
    fn test_batch_stage_unstage_discard_files_and_path_traversal() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        // Unborn-like test on a second repo for `unstage_files` rm --cached fallback
        let unborn_dir = tempfile::TempDir::new().expect("unborn tempdir");
        let mut eng_unborn = GitEngine::new();
        eng_unborn.run_git(unborn_dir.path(), &["init", "-b", "main"]).expect("init unborn");
        fs::write(unborn_dir.path().join("u1.txt"), "1\n").expect("u1");
        fs::write(unborn_dir.path().join("u2.txt"), "2\n").expect("u2");
        eng_unborn
            .stage_files(
                unborn_dir.path(),
                &["u1.txt".to_string(), "u2.txt".to_string()],
            )
            .expect("stage unborn");
        eng_unborn
            .unstage_files(
                unborn_dir.path(),
                &["u1.txt".to_string(), "u2.txt".to_string()],
            )
            .expect("unstage unborn");
        let unborn_st = eng_unborn
            .run_git(unborn_dir.path(), &["status", "--porcelain"])
            .expect("status unborn");
        assert!(unborn_st.contains("?? u1.txt") && unborn_st.contains("?? u2.txt"));

        // Normal repo batch stage/unstage/discard
        fs::write(repo.join("t1.txt"), "v1\n").expect("t1");
        fs::write(repo.join("t2.txt"), "v1\n").expect("t2");
        engine
            .stage_files(repo, &["t1.txt".to_string(), "t2.txt".to_string()])
            .expect("stage_files");
        engine.commit(repo, "add t1 t2", false, false, false).expect("commit");

        fs::write(repo.join("t1.txt"), "v2\n").expect("mod t1");
        fs::write(repo.join("t2.txt"), "v2\n").expect("mod t2");
        fs::write(repo.join("new_untracked.txt"), "ut\n").expect("ut");

        engine
            .stage_files(repo, &["t1.txt".to_string(), "t2.txt".to_string()])
            .expect("batch stage");
        engine
            .unstage_files(repo, &["t1.txt".to_string(), "t2.txt".to_string()])
            .expect("batch unstage");

        // Path traversal must fail before deleting anything
        assert!(
            engine
                .discard_files(
                    repo,
                    &[
                        ("new_untracked.txt".to_string(), true),
                        ("../outside.txt".to_string(), true),
                    ]
                )
                .is_err()
        );
        assert!(
            repo.join("new_untracked.txt").exists(),
            "batch must reject traversal before mutating disk"
        );

        engine
            .discard_files(
                repo,
                &[
                    ("t1.txt".to_string(), false),
                    ("t2.txt".to_string(), false),
                    ("new_untracked.txt".to_string(), true),
                ],
            )
            .expect("batch discard");
        assert_eq!(fs::read_to_string(repo.join("t1.txt")).expect("t1"), "v1\n");
        assert_eq!(fs::read_to_string(repo.join("t2.txt")).expect("t2"), "v1\n");
        assert!(!repo.join("new_untracked.txt").exists());
    }

    #[test]
    fn test_interactive_rebase_with_spaced_and_quoted_temp_dir() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo).expect("mkdir repo");
        let mut engine = init_temp_git_repo(&repo);

        #[cfg(unix)]
        let spaced_tmp = dir.path().join("tmp dir with spaces and 'quote'");
        #[cfg(not(unix))]
        let spaced_tmp = dir.path().join("tmp dir with spaces");
        fs::create_dir_all(&spaced_tmp).expect("mkdir spaced_tmp");

        let env_preview = EphemeralRebaseEnv::create_in(&spaced_tmp, "pick abc\n", &[None])
            .expect("create_in spaced_tmp");
        let env_map: std::collections::HashMap<String, String> =
            env_preview.extra_env().into_iter().collect();
        let seq_ed = env_map.get("GIT_SEQUENCE_EDITOR").expect("GIT_SEQUENCE_EDITOR");
        let git_ed = env_map.get("GIT_EDITOR").expect("GIT_EDITOR");
        #[cfg(unix)]
        {
            assert!(seq_ed.starts_with('\'') && seq_ed.ends_with('\''));
            assert!(git_ed.starts_with('\'') && git_ed.ends_with('\''));
            assert!(seq_ed.contains("'\\''quote'\\''"));
        }
        #[cfg(windows)]
        {
            assert!(seq_ed.starts_with('"') && seq_ed.ends_with('"'));
            assert!(git_ed.starts_with('"') && git_ed.ends_with('"'));
        }
        drop(env_preview);

        fs::write(repo.join("base.txt"), "0\n").expect("write base");
        engine.run_git(&repo, &["add", "base.txt"]).expect("add base");
        let base = engine
            .commit(&repo, "base", false, false, false)
            .and_then(|_| engine.run_git(&repo, &["rev-parse", "HEAD"]))
            .expect("commit base")
            .trim()
            .to_string();

        let mut oids = Vec::new();
        for (fname, msg) in [
            ("f1.txt", "first"),
            ("f2.txt", "second"),
            ("f3.txt", "third"),
            ("f4.txt", "fourth"),
        ] {
            fs::write(repo.join(fname), format!("{msg}\n")).expect("write");
            engine.run_git(&repo, &["add", fname]).expect("add");
            let oid = engine
                .commit(&repo, msg, false, false, false)
                .and_then(|_| engine.run_git(&repo, &["rev-parse", "HEAD"]))
                .expect("commit")
                .trim()
                .to_string();
            oids.push(oid);
        }

        let items = vec![
            InteractiveRebaseItem {
                oid: oids[0].clone(),
                action: InteractiveRebaseAction::Reword,
                message: Some("reworded first".to_string()),
            },
            InteractiveRebaseItem {
                oid: oids[1].clone(),
                action: InteractiveRebaseAction::Squash,
                message: Some("squashed first+second".to_string()),
            },
            InteractiveRebaseItem {
                oid: oids[2].clone(),
                action: InteractiveRebaseAction::Drop,
                message: None,
            },
            InteractiveRebaseItem {
                oid: oids[3].clone(),
                action: InteractiveRebaseAction::Pick,
                message: None,
            },
        ];

        engine
            .interactive_rebase_in_tmp(&repo, &base, &items, &spaced_tmp)
            .expect("interactive_rebase_in_tmp");

        let subjects = engine
            .run_git(&repo, &["log", "--reverse", "--format=%s", &format!("{base}..HEAD")])
            .expect("log");
        let lines: Vec<&str> = subjects.lines().collect();
        assert_eq!(lines, vec!["squashed first+second", "fourth"]);
        assert!(repo.join("f1.txt").exists());
        assert!(repo.join("f2.txt").exists());
        assert!(!repo.join("f3.txt").exists());
        assert!(repo.join("f4.txt").exists());
    }

    #[test]
    fn test_set_remote_urls_preserves_and_updates_both_urls() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        engine
            .add_remote(repo, "origin", "https://a.example.com/r.git")
            .expect("add_remote");

        // Reject invalid push_url BEFORE modifying fetch_url
        assert!(
            engine
                .set_remote_urls(
                    repo,
                    "origin",
                    "https://evil-check.example.com/r.git",
                    Some("--upload-pack=evil"),
                )
                .is_err()
        );
        let snap0 = engine.load_snapshot(repo, 10).expect("snap0");
        assert_eq!(snap0.remotes[0].fetch_url, "https://a.example.com/r.git");

        // Update both fetch & push to distinct URLs
        engine
            .set_remote_urls(
                repo,
                "origin",
                "https://b.example.com/r.git",
                Some("ssh://git@push.example.com/r.git"),
            )
            .expect("set distinct urls");
        let snap1 = engine.load_snapshot(repo, 10).expect("snap1");
        assert_eq!(snap1.remotes[0].fetch_url, "https://b.example.com/r.git");
        assert_eq!(snap1.remotes[0].push_url, "ssh://git@push.example.com/r.git");

        // Update fetch while keeping push unchanged
        engine
            .set_remote_urls(
                repo,
                "origin",
                "https://b2.example.com/r.git",
                Some("ssh://git@push.example.com/r.git"),
            )
            .expect("update fetch keep push");
        let snap2 = engine.load_snapshot(repo, 10).expect("snap2");
        assert_eq!(snap2.remotes[0].fetch_url, "https://b2.example.com/r.git");
        assert_eq!(snap2.remotes[0].push_url, "ssh://git@push.example.com/r.git");

        // Unify push back to fetch: unsets remote.origin.pushurl
        engine
            .set_remote_urls(
                repo,
                "origin",
                "https://c.example.com/r.git",
                Some("https://c.example.com/r.git"),
            )
            .expect("unify urls");
        assert!(
            engine
                .run_git(repo, &["config", "--get-all", "remote.origin.pushurl"])
                .is_err()
        );
        let snap3 = engine.load_snapshot(repo, 10).expect("snap3");
        assert_eq!(snap3.remotes[0].fetch_url, "https://c.example.com/r.git");
        assert_eq!(snap3.remotes[0].push_url, "https://c.example.com/r.git");

        // Empty push_url also clears pushurl
        engine
            .set_remote_urls(
                repo,
                "origin",
                "https://c.example.com/r.git",
                Some("ssh://git@push.example.com/r.git"),
            )
            .expect("set push again");
        engine
            .set_remote_urls(repo, "origin", "https://d.example.com/r.git", None)
            .expect("clear push with None");
        assert!(
            engine
                .run_git(repo, &["config", "--get-all", "remote.origin.pushurl"])
                .is_err()
        );
        let snap4 = engine.load_snapshot(repo, 10).expect("snap4");
        assert_eq!(snap4.remotes[0].fetch_url, "https://d.example.com/r.git");
        assert_eq!(snap4.remotes[0].push_url, "https://d.example.com/r.git");
    }
}
