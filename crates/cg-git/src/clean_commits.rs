use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
use cg_core::{FeatureFinishMode, FeatureFlowConfig};
use serde::{Deserialize, Serialize};

use crate::{
    CloneAuth, GitEngine, InteractiveRebaseAction, InteractiveRebaseItem, MergeOptions,
    RebaseOptions, validate_ref_name,
};

/// Result summary of SmartGit-style `Smart Pull`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SmartPullReport {
    pub current_branch_summary: String,
    pub updated_branches: Vec<String>,
    pub force_synced_branches: Vec<String>,
    pub skipped_branches: Vec<(String, String)>,
}

impl SmartPullReport {
    pub fn format_summary(&self) -> String {
        let mut parts = Vec::new();
        if !self.current_branch_summary.trim().is_empty() {
            parts.push(self.current_branch_summary.trim().to_string());
        }
        if !self.updated_branches.is_empty() {
            parts.push(format!(
                "Updated {} branch(es): {}",
                self.updated_branches.len(),
                self.updated_branches.join(", ")
            ));
        }
        if !self.force_synced_branches.is_empty() {
            parts.push(format!(
                "Re-synced {} force-pushed branch(es): {}",
                self.force_synced_branches.len(),
                self.force_synced_branches.join(", ")
            ));
        }
        if !self.skipped_branches.is_empty() {
            parts.push(format!(
                "Skipped {} diverged branch(es)",
                self.skipped_branches.len()
            ));
        }
        if parts.is_empty() {
            "Smart Pull complete: all branches up to date.".to_string()
        } else {
            parts.join(" · ")
        }
    }
}

/// Action requested when dragging a commit onto another commit in the Commit Graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GraphCommitDropAction {
    ReorderBefore,
    ReorderAfter,
    SquashInto,
    FixupInto,
    RebaseOnto,
}

impl GitEngine {
    /// Collect the linear sequence of commits from `base` (exclusive) to `HEAD` (inclusive) in chronological order
    /// (oldest first) suitable for interactive rebase rewriting.
    fn collect_linear_commits_from_ancestor(
        &mut self,
        repo: &Path,
        target_oid: &str,
    ) -> Result<(String, Vec<String>)> {
        let target_oid = validate_ref_name(target_oid)?;
        let full_target = self
            .run_git(repo, &["rev-parse", "--verify", target_oid])?
            .trim()
            .to_string();

        // Ensure `full_target` is an ancestor of HEAD
        self.run_git(repo, &["merge-base", "--is-ancestor", &full_target, "HEAD"])
            .context("Only commits on the current branch history (ancestors of HEAD) can be rewritten.")?;

        // Determine parent of target_oid (if root commit, use `--root` marker)
        let parent_res = self.run_git(repo, &["rev-parse", "--verify", &format!("{full_target}^")]);
        let (base_ref, rev_range) = match parent_res {
            Ok(p) if !p.trim().is_empty() => {
                let parent = p.trim().to_string();
                let range = format!("{parent}..HEAD");
                (parent, range)
            }
            _ => ("--root".to_string(), "HEAD".to_string()),
        };

        let raw = self.run_git(repo, &["rev-list", "--reverse", "--first-parent", &rev_range])?;
        let commits: Vec<String> = raw
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        if !commits.iter().any(|c| c == &full_target) {
            bail!("Target commit {full_target} was not found on the current branch first-parent chain.");
        }
        Ok((base_ref, commits))
    }

    fn run_rebase_plan_supporting_root(
        &mut self,
        repo: &Path,
        base_ref: &str,
        items: &[InteractiveRebaseItem],
    ) -> Result<String> {
        if base_ref == "--root" {
            // Re-use `interactive_rebase` style sequence editor with `--root`
            self.interactive_rebase_root(repo, items)
        } else {
            self.interactive_rebase(repo, base_ref, items)
        }
    }

    /// Start modifying an earlier (non-HEAD) commit by launching an interactive rebase stopped at `target_oid` (`edit`).
    /// The user can then edit files/stage changes, amend, and click `Continue Rebase`.
    pub fn modify_non_head_commit_start(&mut self, repo: &Path, target_oid: &str) -> Result<String> {
        let full_target = self
            .run_git(repo, &["rev-parse", "--verify", validate_ref_name(target_oid)?])?
            .trim()
            .to_string();
        let (base_ref, commits) = self.collect_linear_commits_from_ancestor(repo, &full_target)?;
        let items: Vec<InteractiveRebaseItem> = commits
            .into_iter()
            .map(|oid| InteractiveRebaseItem {
                action: if oid == full_target {
                    InteractiveRebaseAction::Edit
                } else {
                    InteractiveRebaseAction::Pick
                },
                oid,
                message: None,
            })
            .collect();
        self.run_rebase_plan_supporting_root(repo, &base_ref, &items)
    }

    /// Start splitting a non-HEAD (or HEAD) commit visually: stops rebase at `target_oid` and runs `git reset HEAD~1`
    /// so all changes from that commit appear unstaged in the Working Tree for atomic staging & committing.
    pub fn split_commit_start(&mut self, repo: &Path, target_oid: &str) -> Result<String> {
        let full_target = self
            .run_git(repo, &["rev-parse", "--verify", validate_ref_name(target_oid)?])?
            .trim()
            .to_string();
        let head_oid = self
            .run_git(repo, &["rev-parse", "--verify", "HEAD"])?
            .trim()
            .to_string();
        let parent_oid = self
            .run_git(repo, &["rev-parse", "--verify", &format!("{full_target}^")])
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        if full_target == head_oid {
            if parent_oid.is_some() {
                // Splitting HEAD directly: mixed reset HEAD~1 leaves all changes unstaged in Working Tree
                self.run_git(repo, &["reset", "--mixed", "HEAD~1", "--"])?;
            } else {
                // Splitting single root commit at HEAD: only transition to unborn when HEAD is a symbolic branch ref!
                let sym = self
                    .run_git(repo, &["symbolic-ref", "-q", "HEAD"])
                    .map_err(|_| {
                        anyhow::anyhow!(
                            "Cannot split root commit while HEAD is detached (refusing to delete .git/HEAD); switch to a branch first."
                        )
                    })?;
                let sym_trimmed = sym.trim();
                if !sym_trimmed.starts_with("refs/heads/") {
                    bail!("Cannot split root commit on non-branch symbolic ref '{sym_trimmed}'.");
                }
                let sym_ref = validate_ref_name(sym_trimmed)?;
                self.run_git(repo, &["update-ref", "-d", sym_ref])?;
                self.unstage_all(repo)?;
            }
            return Ok(format!(
                "Split HEAD ({}): changes are now unstaged in Working Tree. Stage & commit in atomic pieces.",
                &full_target[..full_target.len().min(7)]
            ));
        }

        if parent_oid.is_none() {
            bail!(
                "Cannot split non-HEAD root commit directly while rebase detaches HEAD; use Interactive Rebase Edit + Amend instead."
            );
        }

        let _ = self.modify_non_head_commit_start(repo, &full_target)?;
        // Unpack the stopped commit into the Working Tree (guaranteed to have HEAD~1 since parent_oid.is_some())
        self.run_git(repo, &["reset", "--mixed", "HEAD~1", "--"])?;
        Ok(format!(
            "Splitting commit {}: changes unpacked into Working Tree. Create 2+ commits, then click Continue Rebase.",
            &full_target[..full_target.len().min(7)]
        ))
    }

    /// Reword the commit message of any commit (HEAD or non-HEAD) cleanly without manual editor interaction.
    pub fn reword_non_head_commit(
        &mut self,
        repo: &Path,
        target_oid: &str,
        new_message: &str,
    ) -> Result<String> {
        let msg = new_message.trim();
        if msg.is_empty() {
            bail!("Commit message cannot be empty.");
        }
        let full_target = self
            .run_git(repo, &["rev-parse", "--verify", validate_ref_name(target_oid)?])?
            .trim()
            .to_string();
        let head_oid = self
            .run_git(repo, &["rev-parse", "--verify", "HEAD"])?
            .trim()
            .to_string();
        if full_target == head_oid {
            return self.run_git(
                repo,
                &["-c", "commit.cleanup=verbatim", "commit", "--amend", "--only", "-m", msg],
            );
        }

        let (base_ref, commits) = self.collect_linear_commits_from_ancestor(repo, &full_target)?;
        let items: Vec<InteractiveRebaseItem> = commits
            .into_iter()
            .map(|oid| {
                let is_target = oid == full_target;
                InteractiveRebaseItem {
                    action: if is_target {
                        InteractiveRebaseAction::Reword
                    } else {
                        InteractiveRebaseAction::Pick
                    },
                    oid,
                    message: is_target.then(|| msg.to_string()),
                }
            })
            .collect();
        self.run_rebase_plan_supporting_root(repo, &base_ref, &items)
    }

    /// Reorder, squash, or fixup `source_oid` relative to `target_oid` on the current branch (Graph Drag & Drop).
    pub fn apply_graph_commit_drop(
        &mut self,
        repo: &Path,
        source_oid: &str,
        target_oid: &str,
        action: GraphCommitDropAction,
    ) -> Result<String> {
        let src = self
            .run_git(repo, &["rev-parse", "--verify", validate_ref_name(source_oid)?])?
            .trim()
            .to_string();
        let dst = self
            .run_git(repo, &["rev-parse", "--verify", validate_ref_name(target_oid)?])?
            .trim()
            .to_string();
        if src == dst {
            bail!("Source and target commits are identical.");
        }

        if action == GraphCommitDropAction::RebaseOnto {
            return self.rebase_with_options(
                repo,
                &dst,
                RebaseOptions {
                    onto_new_base: None,
                    autostash: true,
                    rebase_merges: false,
                },
            );
        }

        // Find the older of (src, dst) to establish the rebase base
        let src_is_older = self
            .run_git(repo, &["merge-base", "--is-ancestor", &src, &dst])
            .is_ok();
        let older = if src_is_older { &src } else { &dst };
        let (base_ref, mut commits) = self.collect_linear_commits_from_ancestor(repo, older)?;

        let Some(src_pos) = commits.iter().position(|c| c == &src) else {
            bail!("Source commit is not on the current branch history.");
        };
        let moving_oid = commits.remove(src_pos);
        let Some(dst_pos) = commits.iter().position(|c| c == &dst) else {
            bail!("Target commit is not on the current branch history.");
        };

        let insert_idx = match action {
            GraphCommitDropAction::ReorderBefore => dst_pos,
            GraphCommitDropAction::ReorderAfter
            | GraphCommitDropAction::SquashInto
            | GraphCommitDropAction::FixupInto => dst_pos + 1,
            GraphCommitDropAction::RebaseOnto => unreachable!(),
        };
        commits.insert(insert_idx, moving_oid);

        let items: Vec<InteractiveRebaseItem> = commits
            .into_iter()
            .map(|oid| {
                let act = if oid == src {
                    match action {
                        GraphCommitDropAction::SquashInto => InteractiveRebaseAction::Squash,
                        GraphCommitDropAction::FixupInto => InteractiveRebaseAction::Fixup,
                        _ => InteractiveRebaseAction::Pick,
                    }
                } else {
                    InteractiveRebaseAction::Pick
                };
                InteractiveRebaseItem {
                    oid,
                    action: act,
                    message: None,
                }
            })
            .collect();

        self.run_rebase_plan_supporting_root(repo, &base_ref, &items)
    }

    // =========================================================================
    // SmartGit Smart Pull
    // =========================================================================

    /// Smart Pull: fetches all remotes with `--prune`, updates the current branch,
    /// AND automatically updates all other unchanged local branches whose upstream moved
    /// (including safely re-syncing after upstream force-pushes when the local branch has no unpushed work).
    pub fn smart_pull_with_auth(
        &mut self,
        repo: &Path,
        rebase_current: bool,
        auto_stash: bool,
        auth: Option<&CloneAuth>,
    ) -> Result<SmartPullReport> {
        self.fetch_all_with_auth(repo, auth)?;
        let mut report = SmartPullReport::default();

        let head_branch = self
            .run_git(repo, &["symbolic-ref", "--short", "HEAD"])
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        // 1. Update current branch if it has an upstream
        if let Some(ref cur) = head_branch
            && self
                .run_git(repo, &["rev-parse", "--verify", &format!("{cur}@{{upstream}}")])
                .is_ok()
        {
            let out = self.pull_with_auth(repo, rebase_current, auto_stash, auth)?;
            report.current_branch_summary = if out.trim().is_empty() {
                format!("{cur} updated")
            } else {
                out.lines().next().unwrap_or("Updated").to_string()
            };
        }

        // 2. Inspect all other local branches with an upstream tracking branch
        let raw = self.run_git(
            repo,
            &[
                "for-each-ref",
                "--format=%(refname:short)\t%(upstream:short)\t%(objectname)",
                "refs/heads",
            ],
        )?;

        for line in raw.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() < 3 {
                continue;
            }
            let local_br = parts[0].trim();
            let upstream = parts[1].trim();
            let local_oid = parts[2].trim();
            if local_br.is_empty() || upstream.is_empty() {
                continue;
            }
            if head_branch.as_deref() == Some(local_br) {
                continue;
            }
            let Ok(upstream_oid_raw) = self.run_git(repo, &["rev-parse", "--verify", upstream]) else {
                continue;
            };
            let upstream_oid = upstream_oid_raw.trim();
            if local_oid == upstream_oid {
                continue;
            }

            // Check ahead/behind counts
            let Ok(counts) = self.run_git(
                repo,
                &[
                    "rev-list",
                    "--left-right",
                    "--count",
                    &format!("{local_br}...{upstream}"),
                ],
            ) else {
                continue;
            };
            let nums: Vec<usize> = counts
                .split_whitespace()
                .filter_map(|n| n.parse::<usize>().ok())
                .collect();
            let (ahead, behind) = if nums.len() == 2 {
                (nums[0], nums[1])
            } else {
                (0, 0)
            };

            if ahead == 0 && behind > 0 {
                // Pure fast-forward! Safe to update local branch directly.
                if self
                    .run_git(repo, &["branch", "-f", local_br, upstream])
                    .is_ok()
                {
                    report.updated_branches.push(local_br.to_string());
                }
            } else if ahead > 0 && behind > 0 {
                // Check if upstream was force-pushed while local branch was never modified locally
                // (i.e. local tip appeared in the upstream's reflog before the force push).
                let upstream_reflog = self
                    .run_git(repo, &["reflog", "show", "--format=%H", "-n", "25", upstream])
                    .unwrap_or_default();
                let was_previous_upstream_tip = upstream_reflog
                    .lines()
                    .any(|h| h.trim() == local_oid);
                if was_previous_upstream_tip {
                    if self
                        .run_git(repo, &["branch", "-f", local_br, upstream])
                        .is_ok()
                    {
                        report.force_synced_branches.push(local_br.to_string());
                    }
                } else {
                    report.skipped_branches.push((
                        local_br.to_string(),
                        format!("+{ahead} / -{behind} diverged"),
                    ));
                }
            }
        }

        Ok(report)
    }

    // =========================================================================
    // SmartGit Feature Flow (Start / Integrate / Atomic Finish)
    // =========================================================================

    pub fn feature_flow_start(
        &mut self,
        repo: &Path,
        cfg: &FeatureFlowConfig,
        trunk_branch: &str,
        feature_name: &str,
    ) -> Result<String> {
        let trunk = validate_ref_name(trunk_branch.trim())?;
        let clean_name = feature_name.trim().trim_start_matches('/');
        if clean_name.is_empty() {
            bail!("Feature name cannot be empty.");
        }
        let prefix = cfg.feature_prefix.trim();
        let full_branch = if !prefix.is_empty() && !clean_name.starts_with(prefix) {
            format!("{prefix}{clean_name}")
        } else {
            clean_name.to_string()
        };
        let full_branch = validate_ref_name(&full_branch)?.to_string();
        self.create_branch(repo, &full_branch, trunk, true)?;
        Ok(full_branch)
    }

    /// Feature Flow `Integrate`: fetches upstream trunk (if remote exists) and rebases the current
    /// feature branch onto the latest trunk so conflicts are resolved on the feature branch.
    pub fn feature_flow_integrate(
        &mut self,
        repo: &Path,
        trunk_branch: &str,
        auth: Option<&CloneAuth>,
    ) -> Result<String> {
        let trunk = validate_ref_name(trunk_branch.trim())?;
        // Best-effort fetch so trunk upstream is fresh
        let _ = self.fetch_all_with_auth(repo, auth);
        // Fast-forward local trunk if origin/<trunk> exists and trunk is not checked out
        let current = self
            .run_git(repo, &["symbolic-ref", "--short", "HEAD"])?
            .trim()
            .to_string();
        if current == trunk {
            bail!("Switch to a feature branch before running Feature Flow Integrate.");
        }
        let remote_trunk = format!("origin/{trunk}");
        let rebase_target = if self
            .run_git(repo, &["rev-parse", "--verify", &remote_trunk])
            .is_ok()
        {
            // Fast-forward local trunk if possible
            let _ = self.run_git(repo, &["fetch", "origin", &format!("{trunk}:{trunk}")]);
            remote_trunk
        } else {
            trunk.to_string()
        };
        self.rebase_with_options(
            repo,
            &rebase_target,
            RebaseOptions {
                onto_new_base: None,
                autostash: true,
                rebase_merges: false,
            },
        )
    }

    /// Feature Flow `Finish` (Atomic): verifies clean working tree, applies feature onto trunk via
    /// Merge / Rebase / Squash / SideLoopMerge (`--no-ff` after rebase), optionally deletes branch and pushes.
    pub fn feature_flow_finish(
        &mut self,
        repo: &Path,
        cfg: &FeatureFlowConfig,
        trunk_branch: &str,
        feature_branch: &str,
        mode: FeatureFinishMode,
        auth: Option<&CloneAuth>,
    ) -> Result<String> {
        let trunk = validate_ref_name(trunk_branch.trim())?.to_string();
        let feature = validate_ref_name(feature_branch.trim())?.to_string();
        if trunk == feature {
            bail!("Feature branch cannot be the same as trunk branch '{trunk}'.");
        }
        // Atomic safeguard: require clean working tree before finishing
        let porcelain = self.run_git(repo, &["status", "--porcelain"])?;
        if !porcelain.trim().is_empty() {
            bail!("Working tree has uncommitted changes. Commit or stash them before Feature Flow Finish.");
        }

        // For Rebase or SideLoopMerge, rebase feature cleanly onto trunk first so the merge onto trunk is guaranteed atomic
        if matches!(mode, FeatureFinishMode::Rebase | FeatureFinishMode::SideLoopMerge) {
            self.checkout_ref(repo, &feature)?;
            self.rebase_with_options(repo, &trunk, RebaseOptions::default())?;
        }

        self.checkout_ref(repo, &trunk)?;
        match mode {
            FeatureFinishMode::Merge => {
                self.merge_with_options(
                    repo,
                    &feature,
                    MergeOptions {
                        no_ff: true,
                        ..Default::default()
                    },
                )?;
            }
            FeatureFinishMode::Rebase => {
                self.merge_with_options(
                    repo,
                    &feature,
                    MergeOptions {
                        ff_only: true,
                        ..Default::default()
                    },
                )?;
            }
            FeatureFinishMode::Squash => {
                self.merge_with_options(
                    repo,
                    &feature,
                    MergeOptions {
                        squash: true,
                        ..Default::default()
                    },
                )?;
                let msg = format!("Finish feature {feature}");
                self.commit(repo, &msg, false, false, false)?;
            }
            FeatureFinishMode::SideLoopMerge => {
                self.merge_with_options(
                    repo,
                    &feature,
                    MergeOptions {
                        no_ff: true,
                        message: Some(format!("Finish feature '{feature}' (side-loop)")),
                        ..Default::default()
                    },
                )?;
            }
        }

        if cfg.delete_branch_on_finish {
            let force_del = matches!(mode, FeatureFinishMode::Squash);
            let _ = self.delete_branch(repo, &feature, force_del);
        }
        if cfg.push_after_finish {
            self.push_with_auth(repo, false, false, auth)?;
        }
        Ok(format!(
            "Finished feature '{feature}' into '{trunk}' ({mode:?})"
        ))
    }
}

/// Launch an external diff, merge, or custom tool without blocking the UI thread.
pub fn launch_external_tool(
    program: &str,
    args_template: &str,
    vars: &HashMap<&str, String>,
    cwd: &Path,
) -> Result<String> {
    let prog = program.trim();
    if prog.is_empty() {
        bail!("External tool program path is empty.");
    }
    let parsed_args = parse_command_args(args_template);
    let expanded_args: Vec<String> = parsed_args
        .into_iter()
        .map(|arg| {
            let mut s = arg;
            for (k, v) in vars {
                s = s.replace(k, v);
            }
            s
        })
        .collect();

    Command::new(prog)
        .args(&expanded_args)
        .current_dir(cwd)
        .spawn()
        .with_context(|| format!("Failed to launch external tool '{prog}'"))?;

    Ok(format!("Launched {prog} {}", expanded_args.join(" ")))
}

fn parse_command_args(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    for ch in input.chars() {
        match ch {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            c if c.is_whitespace() && !in_single && !in_double => {
                if !cur.is_empty() {
                    args.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        args.push(cur);
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;
    use cg_core::{FeatureFinishMode, FeatureFlowConfig, GitFlowConfig, GitFlowMode};
    use std::fs;
    use tempfile::TempDir;

    fn init_temp_repo() -> (TempDir, GitEngine) {
        let dir = TempDir::new().expect("tempdir");
        let mut engine = GitEngine::new();
        engine.run_git(dir.path(), &["init", "-b", "main"]).expect("git init");
        engine
            .run_git(dir.path(), &["config", "user.name", "Test Dev"])
            .expect("set user.name");
        engine
            .run_git(dir.path(), &["config", "user.email", "dev@example.com"])
            .expect("set user.email");
        engine
            .run_git(dir.path(), &["config", "commit.gpgsign", "false"])
            .expect("disable gpgsign");
        (dir, engine)
    }

    fn commit_file(engine: &mut GitEngine, repo: &Path, name: &str, body: &str, msg: &str) -> String {
        fs::write(repo.join(name), body).expect("write file");
        engine.run_git(repo, &["add", name]).expect("git add");
        engine.commit(repo, msg, false, false, false).expect("git commit");
        engine
            .run_git(repo, &["rev-parse", "HEAD"])
            .expect("rev-parse")
            .trim()
            .to_string()
    }

    #[test]
    fn test_reword_and_split_non_head_commit() {
        let (dir, mut engine) = init_temp_repo();
        let repo = dir.path();
        let _c1 = commit_file(&mut engine, repo, "base.txt", "base\n", "Initial base");
        fs::write(repo.join("part_a.txt"), "a\n").unwrap();
        fs::write(repo.join("part_b.txt"), "b\n").unwrap();
        engine.run_git(repo, &["add", "."]).unwrap();
        engine.commit(repo, "Combined A and B", false, false, false).unwrap();
        let c2 = engine.run_git(repo, &["rev-parse", "HEAD"]).unwrap().trim().to_string();
        let _c3 = commit_file(&mut engine, repo, "top.txt", "top\n", "Top commit");

        // 1. Reword non-HEAD commit c2
        engine
            .reword_non_head_commit(repo, &c2, "Combined A+B (reworded)")
            .expect("reword non-HEAD");
        let log_subjects = engine.run_git(repo, &["log", "--format=%s"]).unwrap();
        assert!(log_subjects.contains("Combined A+B (reworded)"));

        // Find new SHA of reworded middle commit
        let new_c2 = engine
            .run_git(repo, &["rev-parse", "HEAD~1"])
            .unwrap()
            .trim()
            .to_string();

        // 2. Split non-HEAD commit into 2 atomic commits
        let msg = engine
            .split_commit_start(repo, &new_c2)
            .expect("split_commit_start");
        assert!(msg.contains("Splitting commit"));

        engine.run_git(repo, &["add", "part_a.txt"]).unwrap();
        engine.commit(repo, "Atomic part A", false, false, false).unwrap();
        engine.run_git(repo, &["add", "part_b.txt"]).unwrap();
        engine.commit(repo, "Atomic part B", false, false, false).unwrap();
        engine.continue_active_operation(repo).expect("continue rebase after split");

        let subjects: Vec<String> = engine
            .run_git(repo, &["log", "--format=%s"])
            .unwrap()
            .lines()
            .map(String::from)
            .collect();
        assert_eq!(
            subjects,
            vec!["Top commit", "Atomic part B", "Atomic part A", "Initial base"]
        );
    }

    #[test]
    fn test_drag_reorder_and_fixup_commits() {
        let (dir, mut engine) = init_temp_repo();
        let repo = dir.path();
        let _c1 = commit_file(&mut engine, repo, "base.txt", "base\n", "Base");
        let c2 = commit_file(&mut engine, repo, "a.txt", "a\n", "Add A");
        let c3 = commit_file(&mut engine, repo, "b.txt", "b\n", "Add B");

        // Reorder c3 before c2
        engine
            .apply_graph_commit_drop(repo, &c3, &c2, GraphCommitDropAction::ReorderBefore)
            .expect("reorder commit");
        let subjects: Vec<String> = engine
            .run_git(repo, &["log", "--format=%s"])
            .unwrap()
            .lines()
            .map(String::from)
            .collect();
        assert_eq!(subjects, vec!["Add A", "Add B", "Base"]);

        // Fixup HEAD (Add A) into HEAD~1 (Add B)
        let new_head = engine.run_git(repo, &["rev-parse", "HEAD"]).unwrap().trim().to_string();
        let prev = engine.run_git(repo, &["rev-parse", "HEAD~1"]).unwrap().trim().to_string();
        engine
            .apply_graph_commit_drop(repo, &new_head, &prev, GraphCommitDropAction::FixupInto)
            .expect("fixup commit");
        let subjects_after: Vec<String> = engine
            .run_git(repo, &["log", "--format=%s"])
            .unwrap()
            .lines()
            .map(String::from)
            .collect();
        assert_eq!(subjects_after, vec!["Add B", "Base"]);
    }

    #[test]
    fn test_feature_flow_and_git_flow_light_and_agent_worktrees() {
        let (dir, mut engine) = init_temp_repo();
        let repo = dir.path();
        commit_file(&mut engine, repo, "main.txt", "v1\n", "Init main");

        // Feature Flow Start -> commit -> Finish (SideLoopMerge)
        let ff_cfg = FeatureFlowConfig::default();
        let br = engine
            .feature_flow_start(repo, &ff_cfg, "main", "login-ui")
            .expect("feature_flow_start");
        assert_eq!(br, "feature/login-ui");
        commit_file(&mut engine, repo, "login.rs", "fn login() {}\n", "Implement login");
        let res = engine
            .feature_flow_finish(repo, &ff_cfg, "main", &br, FeatureFinishMode::SideLoopMerge, None)
            .expect("feature_flow_finish");
        assert!(res.contains("SideLoopMerge"));

        // Git-Flow Light (no develop branch created)
        let light_cfg = GitFlowConfig {
            mode: GitFlowMode::Light,
            main_branch: "main".into(),
            ..Default::default()
        };
        engine
            .git_flow_start_feature(repo, &light_cfg, "quick-fix")
            .expect("light feature start");
        commit_file(&mut engine, repo, "fix.rs", "fn fix() {}\n", "Quick fix");
        engine
            .git_flow_finish_feature_with_options(repo, &light_cfg, "quick-fix", true, false)
            .expect("light feature finish");
        assert!(engine.run_git(repo, &["rev-parse", "--verify", "refs/heads/develop"]).is_err());

        // Coding Agent Worktree lifecycle
        let session = engine
            .create_agent_worktree(repo, "agent/", "Add Unit Tests", "main")
            .expect("create_agent_worktree");
        assert_eq!(session.branch, "agent/add-unit-tests");
        assert!(session.worktree_path.is_dir());
        let listed = engine.list_agent_sessions(repo, "agent/").expect("list_agent_sessions");
        assert_eq!(listed.len(), 1);
        engine
            .cleanup_agent_worktree(repo, &session.worktree_path, &session.branch, true)
            .expect("cleanup_agent_worktree");
        assert!(!session.worktree_path.exists());
    }

    #[test]
    fn test_smart_pull_fast_forwards_inactive_local_branch() {
        let remote_dir = TempDir::new().expect("remote");
        let local_a = TempDir::new().expect("local_a");
        let local_b = TempDir::new().expect("local_b");
        let mut engine = GitEngine::new();
        engine
            .run_git(remote_dir.path(), &["init", "--bare", "-b", "main"])
            .expect("bare init");

        // Setup local_a and push main + release branches
        let remote_str = remote_dir.path().to_str().unwrap();
        engine.run_git(local_a.path(), &["init", "-b", "main"]).unwrap();
        engine.run_git(local_a.path(), &["config", "user.name", "A"]).unwrap();
        engine.run_git(local_a.path(), &["config", "user.email", "a@test"]).unwrap();
        engine.run_git(local_a.path(), &["config", "commit.gpgsign", "false"]).unwrap();
        engine.run_git(local_a.path(), &["remote", "add", "origin", remote_str]).unwrap();
        commit_file(&mut engine, local_a.path(), "f.txt", "1\n", "Initial");
        engine.run_git(local_a.path(), &["push", "-u", "origin", "main"]).unwrap();
        engine.run_git(local_a.path(), &["checkout", "-b", "release"]).unwrap();
        commit_file(&mut engine, local_a.path(), "rel.txt", "r1\n", "Release 1");
        engine.run_git(local_a.path(), &["push", "-u", "origin", "release"]).unwrap();

        // Clone into local_b and track both main & release, stay on main
        engine
            .run_git(local_b.path(), &["clone", remote_str, "."])
            .unwrap();
        engine.run_git(local_b.path(), &["config", "user.name", "B"]).unwrap();
        engine.run_git(local_b.path(), &["config", "user.email", "b@test"]).unwrap();
        engine.run_git(local_b.path(), &["checkout", "-b", "release", "--track", "origin/release"]).unwrap();
        engine.run_git(local_b.path(), &["checkout", "main"]).unwrap();

        // Push a new commit to release from local_a
        commit_file(&mut engine, local_a.path(), "rel.txt", "r2\n", "Release 2");
        engine.run_git(local_a.path(), &["push", "origin", "release"]).unwrap();
        let expected_rel_oid = engine
            .run_git(local_a.path(), &["rev-parse", "HEAD"])
            .unwrap()
            .trim()
            .to_string();

        // Run Smart Pull in local_b while sitting on `main` -> `release` should auto fast-forward!
        let report = engine
            .smart_pull_with_auth(local_b.path(), true, true, None)
            .expect("smart_pull");
        assert!(report.updated_branches.contains(&"release".to_string()));
        let actual_rel_oid = engine
            .run_git(local_b.path(), &["rev-parse", "release"])
            .unwrap()
            .trim()
            .to_string();
        assert_eq!(actual_rel_oid, expected_rel_oid);
    }

    #[test]
    fn test_split_root_commit_preserves_dot_git_head_and_reword_preserves_hash_headings() {
        // 1. Single root commit on branch `main`: split_commit_start resets `main` to unborn while keeping `.git/HEAD` intact!
        let (root_dir, mut root_eng) = init_temp_repo();
        let root_repo = root_dir.path();
        fs::write(root_repo.join("a.txt"), "a\n").unwrap();
        fs::write(root_repo.join("b.txt"), "b\n").unwrap();
        root_eng.run_git(root_repo, &["add", "."]).unwrap();
        root_eng
            .commit(root_repo, "# Heading\n\nBody line", false, false, false)
            .unwrap();
        let full_msg = root_eng.run_git(root_repo, &["log", "-1", "--format=%B"]).unwrap();
        assert!(
            full_msg.starts_with("# Heading"),
            "commit message starting with '#' must be preserved verbatim, got: {full_msg:?}"
        );
        let c_root = root_eng.run_git(root_repo, &["rev-parse", "HEAD"]).unwrap().trim().to_string();

        // Detached root split must fail safely without deleting `.git/HEAD`
        root_eng
            .run_git(root_repo, &["checkout", "--detach", &c_root])
            .unwrap();
        assert!(root_eng.split_commit_start(root_repo, &c_root).is_err());
        assert!(root_repo.join(".git/HEAD").is_file());

        // Switch back to `main` and split root commit cleanly
        root_eng.checkout_ref(root_repo, "main").unwrap();
        root_eng
            .split_commit_start(root_repo, &c_root)
            .expect("split single root commit on branch");
        assert!(root_repo.join(".git/HEAD").is_file());
        assert!(root_eng.run_git(root_repo, &["rev-parse", "--verify", "HEAD"]).is_err());
        assert!(root_repo.join("a.txt").is_file() && root_repo.join("b.txt").is_file());

        // 2. Non-HEAD root commit split must refuse before detaching/corrupting `.git/HEAD`,
        //    and reword_non_head_commit must preserve `#` Markdown headings!
        let (dir2, mut eng2) = init_temp_repo();
        let repo2 = dir2.path();
        let r1 = commit_file(&mut eng2, repo2, "f1.txt", "1\n", "First");
        let _r2 = commit_file(&mut eng2, repo2, "f2.txt", "2\n", "Second");
        assert!(eng2.split_commit_start(repo2, &r1).is_err());
        assert!(repo2.join(".git/HEAD").is_file());

        eng2.reword_non_head_commit(repo2, &r1, "First\n\n# Markdown Section\nDetails")
            .expect("reword root with # heading");
        let root_body = eng2
            .run_git(repo2, &["log", "--format=%B", "HEAD~1", "-n1"])
            .unwrap();
        assert!(
            root_body.contains("# Markdown Section"),
            "expected '# Markdown Section' preserved after rebase reword, got: {root_body:?}"
        );

        // 3. feature_flow_finish with push_after_finish=true propagates push error when no remote exists
        let br = eng2
            .feature_flow_start(repo2, &FeatureFlowConfig::default(), "main", "push-err")
            .unwrap();
        commit_file(&mut eng2, repo2, "feat.txt", "x\n", "feat");
        let push_cfg = FeatureFlowConfig {
            push_after_finish: true,
            ..Default::default()
        };
        assert!(
            eng2.feature_flow_finish(repo2, &push_cfg, "main", &br, FeatureFinishMode::Merge, None)
                .is_err(),
            "push_after_finish failure must be propagated instead of swallowed"
        );
    }
}
