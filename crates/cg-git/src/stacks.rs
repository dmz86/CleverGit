use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::{ActiveGitOperation, CloneAuth, GitEngine, validate_ref_name};

const STACKS_FILE_NAME: &str = "clevergit-stacks.json";
const STACK_REBASE_STATE_FILE_NAME: &str = "clevergit-stack-rebase.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchStackEntry {
    pub branch: String,
    pub parent: String,
    #[serde(default)]
    pub pr_number: Option<u64>,
    #[serde(default)]
    pub parent_head_oid: Option<String>,
}

fn default_stack_schema_version() -> u32 {
    1
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct StackMetadataFile {
    #[serde(default = "default_stack_schema_version")]
    version: u32,
    #[serde(default)]
    entries: Vec<BranchStackEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StackTreeNode {
    pub branch: String,
    pub parent: Option<String>,
    pub pr_number: Option<u64>,
    pub head_oid: String,
    pub ahead_of_parent: usize,
    pub behind_parent: usize,
    pub needs_rebase: bool,
    pub children: Vec<StackTreeNode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CascadeRebaseStatus {
    Completed,
    PausedOnConflict,
    NothingToRebase,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CascadeRebaseStep {
    pub branch: String,
    pub parent: String,
    pub old_base_oid: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CascadeRebaseReport {
    pub status: CascadeRebaseStatus,
    pub rebased_branches: Vec<String>,
    pub remaining_branches: Vec<String>,
    pub conflicted_branch: Option<String>,
    pub conflict_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StackRebaseStateFile {
    original_branch: Option<String>,
    pre_cascade_oids: HashMap<String, String>,
    #[serde(default)]
    pre_cascade_parent_head_oids: HashMap<String, Option<String>>,
    rebased_branches: Vec<String>,
    current_step: Option<CascadeRebaseStep>,
    #[serde(default)]
    current_step_pre_oid: Option<String>,
    pending_steps: Vec<CascadeRebaseStep>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StackPushReport {
    pub pushed_branches: Vec<String>,
    pub skipped_branches: Vec<String>,
}

fn stacks_file_path(repo: &Path) -> PathBuf {
    GitEngine::resolve_git_dir(repo).join(STACKS_FILE_NAME)
}

fn stack_rebase_state_path(repo: &Path) -> PathBuf {
    GitEngine::resolve_git_dir(repo).join(STACK_REBASE_STATE_FILE_NAME)
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    static ATOMIC_JSON_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Invalid stack metadata path: {}", path.display()))?;
    fs::create_dir_all(parent)?;
    let seq = ATOMIC_JSON_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp_path = parent.join(format!(
        ".{}.tmp.{}.{}",
        path.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("stack"),
        std::process::id(),
        seq
    ));
    let payload = serde_json::to_string_pretty(value)?;
    fs::write(&tmp_path, payload)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600));
    }
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err.into());
    }
    Ok(())
}

fn validate_acyclic_entries(entries: &[BranchStackEntry]) -> Result<()> {
    let mut parent_map: HashMap<&str, &str> = HashMap::with_capacity(entries.len());
    for entry in entries {
        validate_ref_name(entry.branch.trim())?;
        validate_ref_name(entry.parent.trim())?;
        if entry.branch == entry.parent {
            bail!(
                "Cannot stack branch '{}' onto itself: cycle detected.",
                entry.branch
            );
        }
        if parent_map.insert(entry.branch.as_str(), entry.parent.as_str()).is_some() {
            bail!("Duplicate branch stack entry for '{}'.", entry.branch);
        }
    }

    for entry in entries {
        let mut visited: HashSet<&str> = HashSet::new();
        let mut cur = entry.branch.as_str();
        while let Some(&next) = parent_map.get(cur) {
            if !visited.insert(cur) {
                bail!("Cycle detected in branch stack involving '{}'.", cur);
            }
            if next == entry.branch.as_str() {
                bail!(
                    "Cannot set '{}' parent to '{}': cycle detected in branch stack.",
                    entry.branch,
                    entry.parent
                );
            }
            cur = next;
        }
    }
    Ok(())
}

pub fn collect_stack_cascade_order(
    entries: &[BranchStackEntry],
    root_branch: &str,
    include_root: bool,
) -> Vec<BranchStackEntry> {
    let by_branch: HashMap<&str, &BranchStackEntry> = entries
        .iter()
        .map(|e| (e.branch.as_str(), e))
        .collect();
    let mut children_map: HashMap<&str, Vec<&BranchStackEntry>> = HashMap::new();
    for entry in entries {
        children_map
            .entry(entry.parent.as_str())
            .or_default()
            .push(entry);
    }
    for children in children_map.values_mut() {
        children.sort_by(|a, b| a.branch.cmp(&b.branch));
    }

    let mut ordered = Vec::new();
    let mut visited = HashSet::new();

    if include_root
        && let Some(root_entry) = by_branch.get(root_branch)
        && visited.insert(root_entry.branch.clone())
    {
        ordered.push((*root_entry).clone());
    }

    fn dfs(
        parent: &str,
        children_map: &HashMap<&str, Vec<&BranchStackEntry>>,
        visited: &mut HashSet<String>,
        out: &mut Vec<BranchStackEntry>,
    ) {
        if let Some(children) = children_map.get(parent) {
            for child in children {
                if visited.insert(child.branch.clone()) {
                    out.push((*child).clone());
                    dfs(&child.branch, children_map, visited, out);
                }
            }
        }
    }

    dfs(root_branch, &children_map, &mut visited, &mut ordered);
    ordered
}

impl GitEngine {
    fn list_local_branch_set(&self, repo: &Path) -> Result<HashSet<String>> {
        if !repo.is_dir() {
            bail!("Repository path not found: {}", repo.display());
        }
        let output = Command::new(&self.git_executable)
            .current_dir(repo)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never")
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .args(["for-each-ref", "--format=%(refname:short)", "refs/heads"])
            .output()
            .context("Failed to execute git for-each-ref for local branches")?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            bail!(
                "git for-each-ref failed while listing local branches: {}",
                stderr.trim()
            );
        }
        let raw = String::from_utf8_lossy(&output.stdout);
        Ok(raw
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect())
    }

    /// Load stacked branch metadata from `.git/clevergit-stacks.json`, pruning deleted branches
    /// and reparenting surviving descendants when an intermediate branch was deleted.
    pub fn load_branch_stacks(&mut self, repo: &Path) -> Result<Vec<BranchStackEntry>> {
        if !repo.is_dir() {
            bail!("Repository path not found: {}", repo.display());
        }
        let path = stacks_file_path(repo);
        if !path.is_file() {
            return Ok(Vec::new());
        }
        let raw = fs::read_to_string(&path)
            .with_context(|| format!("Failed to read stack metadata {}", path.display()))?;
        let parsed: StackMetadataFile = serde_json::from_str(&raw)
            .with_context(|| format!("Failed to parse stack metadata {}", path.display()))?;

        let local_branches = self.list_local_branch_set(repo)?;
        let old_parent_map: HashMap<&str, &str> = parsed
            .entries
            .iter()
            .map(|e| (e.branch.as_str(), e.parent.as_str()))
            .collect();

        let mut pruned: Vec<BranchStackEntry> = Vec::with_capacity(parsed.entries.len());
        let mut changed = false;

        for entry in &parsed.entries {
            if !local_branches.contains(&entry.branch) {
                changed = true;
                continue;
            }
            if local_branches.contains(&entry.parent) {
                pruned.push(entry.clone());
                continue;
            }

            // Walk upward in old_parent_map to find nearest surviving ancestor
            let mut cur = entry.parent.as_str();
            let mut visited: HashSet<&str> = HashSet::new();
            visited.insert(entry.branch.as_str());
            let mut found_ancestor: Option<String> = None;
            while let Some(&up) = old_parent_map.get(cur) {
                if !visited.insert(cur) {
                    break;
                }
                if local_branches.contains(up) {
                    found_ancestor = Some(up.to_string());
                    break;
                }
                cur = up;
            }

            changed = true;
            if let Some(new_parent) = found_ancestor
                && new_parent != entry.branch
            {
                pruned.push(BranchStackEntry {
                    branch: entry.branch.clone(),
                    parent: new_parent,
                    pr_number: entry.pr_number,
                    parent_head_oid: None,
                });
            }
        }

        validate_acyclic_entries(&pruned)?;
        if changed {
            self.save_branch_stacks(repo, &pruned)?;
        }
        Ok(pruned)
    }

    /// Persist stacked branch entries inside `.git/clevergit-stacks.json` after cycle & ref validation.
    pub fn save_branch_stacks(&mut self, repo: &Path, entries: &[BranchStackEntry]) -> Result<()> {
        if !repo.is_dir() {
            bail!("Repository path not found: {}", repo.display());
        }
        validate_acyclic_entries(entries)?;
        let file = StackMetadataFile {
            version: default_stack_schema_version(),
            entries: entries.to_vec(),
        };
        write_json_atomic(&stacks_file_path(repo), &file)
    }

    /// Stack `branch` on top of `parent` with cycle detection and parent OID snapshot.
    pub fn set_branch_stack_parent(
        &mut self,
        repo: &Path,
        branch: &str,
        parent: &str,
        pr_number: Option<u64>,
    ) -> Result<Vec<BranchStackEntry>> {
        let branch = validate_ref_name(branch.trim())?.to_string();
        let parent = validate_ref_name(parent.trim())?.to_string();
        if branch == parent {
            bail!("Cannot stack branch '{branch}' onto itself: cycle detected.");
        }
        if !self.local_branch_exists(repo, &branch) {
            bail!("Local branch '{branch}' does not exist.");
        }
        if !self.local_branch_exists(repo, &parent) {
            bail!("Parent branch '{parent}' does not exist.");
        }

        let mut entries = self.load_branch_stacks(repo)?;
        let parent_head_oid = self
            .read_git_stdout_unlogged(
                repo,
                &["rev-parse", "--verify", &format!("refs/heads/{parent}")],
            )
            .filter(|s| !s.is_empty());

        if let Some(existing) = entries.iter_mut().find(|e| e.branch == branch) {
            existing.parent = parent;
            if pr_number.is_some() {
                existing.pr_number = pr_number;
            }
            existing.parent_head_oid = parent_head_oid;
        } else {
            entries.push(BranchStackEntry {
                branch,
                parent,
                pr_number,
                parent_head_oid,
            });
        }

        validate_acyclic_entries(&entries)?;
        self.save_branch_stacks(repo, &entries)?;
        Ok(entries)
    }

    /// Update or clear the associated pull request number for a stacked branch.
    pub fn set_branch_stack_pr(
        &mut self,
        repo: &Path,
        branch: &str,
        pr_number: Option<u64>,
    ) -> Result<Vec<BranchStackEntry>> {
        let branch = validate_ref_name(branch.trim())?.to_string();
        let mut entries = self.load_branch_stacks(repo)?;
        let Some(entry) = entries.iter_mut().find(|e| e.branch == branch) else {
            bail!("Branch '{branch}' is not registered in the stack.");
        };
        entry.pr_number = pr_number;
        self.save_branch_stacks(repo, &entries)?;
        Ok(entries)
    }

    /// Remove `branch` from the stack, reparenting any direct children to `branch`'s parent.
    pub fn remove_branch_from_stack(
        &mut self,
        repo: &Path,
        branch: &str,
    ) -> Result<Vec<BranchStackEntry>> {
        let branch = validate_ref_name(branch.trim())?.to_string();
        let mut entries = self.load_branch_stacks(repo)?;
        let removed_parent = entries
            .iter()
            .find(|e| e.branch == branch)
            .map(|e| e.parent.clone());
        entries.retain(|e| e.branch != branch);
        if let Some(grandparent) = removed_parent {
            for entry in &mut entries {
                if entry.parent == branch {
                    entry.parent = grandparent.clone();
                    entry.parent_head_oid = None;
                }
            }
        }
        self.save_branch_stacks(repo, &entries)?;
        Ok(entries)
    }

    /// Build deterministic visual stack trees with ahead/behind counts and rebase-needed flags.
    pub fn compute_stack_trees(&mut self, repo: &Path) -> Result<Vec<StackTreeNode>> {
        let entries = self.load_branch_stacks(repo)?;
        if entries.is_empty() {
            return Ok(Vec::new());
        }

        let stacked_branches: HashSet<&str> =
            entries.iter().map(|e| e.branch.as_str()).collect();
        let mut roots: BTreeSet<String> = BTreeSet::new();
        for entry in &entries {
            if !stacked_branches.contains(entry.parent.as_str()) {
                roots.insert(entry.parent.clone());
            }
        }

        let mut children_map: HashMap<String, Vec<BranchStackEntry>> = HashMap::new();
        for entry in &entries {
            children_map
                .entry(entry.parent.clone())
                .or_default()
                .push(entry.clone());
        }
        for kids in children_map.values_mut() {
            kids.sort_by(|a, b| a.branch.cmp(&b.branch));
        }

        let mut out = Vec::new();
        for root in roots {
            let mut visited = HashSet::new();
            out.push(self.build_stack_node(
                repo,
                &root,
                None,
                None,
                &children_map,
                &mut visited,
            ));
        }
        Ok(out)
    }

    fn build_stack_node(
        &self,
        repo: &Path,
        branch: &str,
        parent: Option<&str>,
        entry: Option<&BranchStackEntry>,
        children_map: &HashMap<String, Vec<BranchStackEntry>>,
        visited: &mut HashSet<String>,
    ) -> StackTreeNode {
        let head_oid = self
            .read_git_stdout_unlogged(
                repo,
                &["rev-parse", "--verify", &format!("refs/heads/{branch}")],
            )
            .unwrap_or_default();

        let (ahead_of_parent, behind_parent, needs_rebase) = if let Some(par) = parent {
            let counts = self
                .read_git_stdout_unlogged(
                    repo,
                    &[
                        "rev-list",
                        "--left-right",
                        "--count",
                        &format!("refs/heads/{par}...refs/heads/{branch}"),
                    ],
                )
                .unwrap_or_default();
            let mut parts = counts.split_whitespace();
            let behind = parts.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
            let ahead = parts.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
            let parent_oid = self
                .read_git_stdout_unlogged(
                    repo,
                    &["rev-parse", "--verify", &format!("refs/heads/{par}")],
                )
                .unwrap_or_default();
            let recorded_mismatch = entry
                .and_then(|e| e.parent_head_oid.as_deref())
                .is_some_and(|recorded| !parent_oid.is_empty() && recorded != parent_oid);
            (ahead, behind, behind > 0 || recorded_mismatch)
        } else {
            (0, 0, false)
        };

        let mut child_nodes = Vec::new();
        if visited.insert(branch.to_string())
            && let Some(kids) = children_map.get(branch)
        {
            for kid in kids {
                if !visited.contains(&kid.branch) {
                    child_nodes.push(self.build_stack_node(
                        repo,
                        &kid.branch,
                        Some(branch),
                        Some(kid),
                        children_map,
                        visited,
                    ));
                }
            }
        }

        StackTreeNode {
            branch: branch.to_string(),
            parent: parent.map(String::from),
            pr_number: entry.and_then(|e| e.pr_number),
            head_oid,
            ahead_of_parent,
            behind_parent,
            needs_rebase,
            children: child_nodes,
        }
    }

    fn resolve_step_old_base(
        &self,
        repo: &Path,
        entry: &BranchStackEntry,
        earlier_cascade_branches: &HashSet<String>,
        pre_cascade_oids: &HashMap<String, String>,
    ) -> Result<String> {
        if let Some(recorded) = entry.parent_head_oid.as_deref()
            && !recorded.is_empty()
            && self
                .read_git_stdout_unlogged(
                    repo,
                    &[
                        "merge-base",
                        "--is-ancestor",
                        recorded,
                        &format!("refs/heads/{}", entry.branch),
                    ],
                )
                .is_some()
        {
            return Ok(recorded.to_string());
        }

        if earlier_cascade_branches.contains(&entry.parent)
            && let Some(oid) = pre_cascade_oids.get(&entry.parent)
            && self
                .read_git_stdout_unlogged(
                    repo,
                    &[
                        "merge-base",
                        "--is-ancestor",
                        oid,
                        &format!("refs/heads/{}", entry.branch),
                    ],
                )
                .is_some()
        {
            return Ok(oid.clone());
        }

        if let Some(fork_point) = self
            .read_git_stdout_unlogged(
                repo,
                &[
                    "merge-base",
                    "--fork-point",
                    &format!("refs/heads/{}", entry.parent),
                    &format!("refs/heads/{}", entry.branch),
                ],
            )
            .filter(|s| !s.is_empty())
        {
            return Ok(fork_point);
        }

        self.read_git_stdout_unlogged(
            repo,
            &[
                "merge-base",
                &format!("refs/heads/{}", entry.parent),
                &format!("refs/heads/{}", entry.branch),
            ],
        )
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "Could not determine merge-base between '{}' and '{}'.",
                entry.parent,
                entry.branch
            )
        })
    }

    fn update_parent_head_oid(&mut self, repo: &Path, branch: &str, parent: &str) -> Result<()> {
        let mut entries = self.load_branch_stacks(repo)?;
        let parent_oid = self
            .read_git_stdout_unlogged(
                repo,
                &["rev-parse", "--verify", &format!("refs/heads/{parent}")],
            )
            .filter(|s| !s.is_empty());
        if let Some(e) = entries.iter_mut().find(|e| e.branch == branch) {
            e.parent_head_oid = parent_oid;
            self.save_branch_stacks(repo, &entries)?;
        }
        Ok(())
    }

    fn run_cascade_steps(
        &mut self,
        repo: &Path,
        mut state: StackRebaseStateFile,
    ) -> Result<CascadeRebaseReport> {
        while !state.pending_steps.is_empty() {
            let step = state.pending_steps.remove(0);
            let step_pre_oid = self
                .read_git_stdout_unlogged(
                    repo,
                    &["rev-parse", "--verify", &format!("refs/heads/{}", step.branch)],
                )
                .filter(|s| !s.is_empty());
            let res = self.run_git(
                repo,
                &[
                    "-c",
                    "core.editor=true",
                    "rebase",
                    "--onto",
                    &step.parent,
                    &step.old_base_oid,
                    &step.branch,
                ],
            );
            match res {
                Ok(_) => {
                    state.rebased_branches.push(step.branch.clone());
                    let _ = self.update_parent_head_oid(repo, &step.branch, &step.parent);
                }
                Err(err) => {
                    if Self::detect_active_operation(repo) == ActiveGitOperation::Rebasing {
                        let remaining: Vec<String> = state
                            .pending_steps
                            .iter()
                            .map(|s| s.branch.clone())
                            .collect();
                        let conflicted_branch = step.branch.clone();
                        state.current_step = Some(step);
                        state.current_step_pre_oid = step_pre_oid;
                        write_json_atomic(&stack_rebase_state_path(repo), &state)?;
                        return Ok(CascadeRebaseReport {
                            status: CascadeRebaseStatus::PausedOnConflict,
                            rebased_branches: state.rebased_branches,
                            remaining_branches: remaining,
                            conflicted_branch: Some(conflicted_branch),
                            conflict_message: Some(err.to_string()),
                        });
                    }
                    return Err(err);
                }
            }
        }

        if let Some(orig) = state.original_branch.as_deref()
            && self.local_branch_exists(repo, orig)
        {
            let _ = self.run_git(repo, &["checkout", orig]);
        }
        let state_path = stack_rebase_state_path(repo);
        if state_path.exists() {
            let _ = fs::remove_file(&state_path);
        }
        Ok(CascadeRebaseReport {
            status: CascadeRebaseStatus::Completed,
            rebased_branches: state.rebased_branches,
            remaining_branches: Vec::new(),
            conflicted_branch: None,
            conflict_message: None,
        })
    }

    /// Perform a cascading `git rebase --onto` across all branches stacked under `root_branch`.
    pub fn cascade_rebase_stack(
        &mut self,
        repo: &Path,
        root_branch: &str,
        include_root: bool,
    ) -> Result<CascadeRebaseReport> {
        let root_branch = validate_ref_name(root_branch.trim())?.to_string();
        if Self::detect_active_operation(repo) != ActiveGitOperation::None {
            bail!("Cannot start cascade rebase while another Git operation is in progress.");
        }
        let rebase_state_path = stack_rebase_state_path(repo);
        if rebase_state_path.exists() {
            if Self::detect_active_operation(repo) == ActiveGitOperation::Rebasing {
                bail!("A stack cascade rebase is already paused; continue or abort it first.");
            }
            let _ = fs::remove_file(&rebase_state_path);
        }
        let dirty = self
            .read_git_stdout_unlogged(repo, &["status", "--porcelain", "--untracked-files=no"])
            .unwrap_or_default();
        if !dirty.is_empty() {
            bail!("Commit or stash local changes before cascading stack rebase.");
        }

        let entries = self.load_branch_stacks(repo)?;
        let ordered = collect_stack_cascade_order(&entries, &root_branch, include_root);
        if ordered.is_empty() {
            return Ok(CascadeRebaseReport {
                status: CascadeRebaseStatus::NothingToRebase,
                rebased_branches: Vec::new(),
                remaining_branches: Vec::new(),
                conflicted_branch: None,
                conflict_message: None,
            });
        }

        let original_branch = self
            .read_git_stdout_unlogged(repo, &["symbolic-ref", "--quiet", "--short", "HEAD"])
            .filter(|s| !s.is_empty());

        let mut pre_cascade_oids: HashMap<String, String> = HashMap::new();
        if let Some(root_oid) = self
            .read_git_stdout_unlogged(
                repo,
                &["rev-parse", "--verify", &format!("refs/heads/{root_branch}")],
            )
            .filter(|s| !s.is_empty())
        {
            pre_cascade_oids.insert(root_branch.clone(), root_oid);
        }
        for entry in &ordered {
            for br in [&entry.branch, &entry.parent] {
                if !pre_cascade_oids.contains_key(br)
                    && let Some(oid) = self
                        .read_git_stdout_unlogged(
                            repo,
                            &["rev-parse", "--verify", &format!("refs/heads/{br}")],
                        )
                        .filter(|s| !s.is_empty())
                {
                    pre_cascade_oids.insert(br.clone(), oid);
                }
            }
        }

        let mut earlier_cascade_branches = HashSet::new();
        let mut pending_steps = Vec::with_capacity(ordered.len());
        for entry in &ordered {
            let old_base_oid = self.resolve_step_old_base(
                repo,
                entry,
                &earlier_cascade_branches,
                &pre_cascade_oids,
            )?;
            pending_steps.push(CascadeRebaseStep {
                branch: entry.branch.clone(),
                parent: entry.parent.clone(),
                old_base_oid,
            });
            earlier_cascade_branches.insert(entry.branch.clone());
        }

        let pre_cascade_parent_head_oids: HashMap<String, Option<String>> = entries
            .iter()
            .map(|e| (e.branch.clone(), e.parent_head_oid.clone()))
            .collect();

        let state = StackRebaseStateFile {
            original_branch,
            pre_cascade_oids,
            pre_cascade_parent_head_oids,
            rebased_branches: Vec::new(),
            current_step: None,
            current_step_pre_oid: None,
            pending_steps,
        };
        self.run_cascade_steps(repo, state)
    }

    /// Continue a paused cascading stack rebase after conflict resolution.
    pub fn cascade_rebase_continue(&mut self, repo: &Path) -> Result<CascadeRebaseReport> {
        let state_path = stack_rebase_state_path(repo);
        if !state_path.is_file() {
            bail!("No paused stack cascade rebase found to continue.");
        }
        let raw = fs::read_to_string(&state_path)?;
        let mut state: StackRebaseStateFile = serde_json::from_str(&raw)?;

        if Self::detect_active_operation(repo) == ActiveGitOperation::Rebasing {
            if let Err(err) = self.continue_active_operation(repo) {
                if Self::detect_active_operation(repo) == ActiveGitOperation::Rebasing {
                    let remaining: Vec<String> = state
                        .pending_steps
                        .iter()
                        .map(|s| s.branch.clone())
                        .collect();
                    return Ok(CascadeRebaseReport {
                        status: CascadeRebaseStatus::PausedOnConflict,
                        rebased_branches: state.rebased_branches,
                        remaining_branches: remaining,
                        conflicted_branch: state.current_step.as_ref().map(|s| s.branch.clone()),
                        conflict_message: Some(err.to_string()),
                    });
                }
                return Err(err);
            }
        } else if let Some(step) = state.current_step.as_ref() {
            let current_oid = self
                .read_git_stdout_unlogged(
                    repo,
                    &["rev-parse", "--verify", &format!("refs/heads/{}", step.branch)],
                )
                .filter(|s| !s.is_empty());
            let parent_is_ancestor = self
                .run_git(
                    repo,
                    &[
                        "merge-base",
                        "--is-ancestor",
                        &format!("refs/heads/{}", step.parent),
                        &format!("refs/heads/{}", step.branch),
                    ],
                )
                .is_ok();
            let same_as_pre_oid = state
                .current_step_pre_oid
                .as_deref()
                .is_some_and(|pre| current_oid.as_deref() == Some(pre));
            if !parent_is_ancestor && (same_as_pre_oid || state.current_step_pre_oid.is_none()) {
                let _ = fs::remove_file(&state_path);
                bail!(
                    "Paused rebase on '{}' was aborted externally; cleared stale stack state.",
                    step.branch
                );
            }
        }

        if let Some(step) = state.current_step.take() {
            state.current_step_pre_oid = None;
            state.rebased_branches.push(step.branch.clone());
            let _ = self.update_parent_head_oid(repo, &step.branch, &step.parent);
        }
        write_json_atomic(&state_path, &state)?;
        self.run_cascade_steps(repo, state)
    }

    /// Abort a paused cascading stack rebase and optionally roll back already-rebased stack branches.
    pub fn cascade_rebase_abort(
        &mut self,
        repo: &Path,
        rollback_previous_branches: bool,
    ) -> Result<()> {
        let state_path = stack_rebase_state_path(repo);
        let state: Option<StackRebaseStateFile> = if state_path.is_file() {
            let raw = fs::read_to_string(&state_path)?;
            Some(serde_json::from_str(&raw)?)
        } else {
            None
        };

        if Self::detect_active_operation(repo) == ActiveGitOperation::Rebasing {
            self.run_git(repo, &["rebase", "--abort"])?;
        }

        if let Some(st) = state
            && rollback_previous_branches
        {
            if let Some(orig) = st.original_branch.as_deref()
                && self.local_branch_exists(repo, orig)
            {
                let _ = self.run_git(repo, &["checkout", orig]);
            }
            let current_br = self
                .read_git_stdout_unlogged(repo, &["symbolic-ref", "--quiet", "--short", "HEAD"]);
            for br in &st.rebased_branches {
                if let Some(orig_oid) = st.pre_cascade_oids.get(br) {
                    if current_br.as_deref() == Some(br.as_str()) {
                        self.run_git(repo, &["reset", "--hard", orig_oid, "--"])?;
                    } else {
                        self.run_git(
                            repo,
                            &["update-ref", &format!("refs/heads/{br}"), orig_oid],
                        )?;
                    }
                }
            }
            if !st.rebased_branches.is_empty() && !st.pre_cascade_parent_head_oids.is_empty() {
                let mut stack_entries = self.load_branch_stacks(repo)?;
                let mut meta_changed = false;
                for br in &st.rebased_branches {
                    if let Some(orig_parent_oid) = st.pre_cascade_parent_head_oids.get(br)
                        && let Some(entry) = stack_entries.iter_mut().find(|e| e.branch == *br)
                    {
                        entry.parent_head_oid = orig_parent_oid.clone();
                        meta_changed = true;
                    }
                }
                if meta_changed {
                    self.save_branch_stacks(repo, &stack_entries)?;
                }
            }
        }

        if state_path.exists() {
            fs::remove_file(&state_path)?;
        }
        Ok(())
    }

    /// Push stacked branches in topological order with `--force-with-lease`.
    pub fn push_stack_force_with_lease(
        &mut self,
        repo: &Path,
        root_branch: &str,
        remote: Option<&str>,
        include_root: bool,
        auth: Option<&CloneAuth>,
    ) -> Result<StackPushReport> {
        let root_branch = validate_ref_name(root_branch.trim())?.to_string();
        let remote = validate_ref_name(remote.unwrap_or("origin").trim())?.to_string();
        let entries = self.load_branch_stacks(repo)?;
        let ordered = collect_stack_cascade_order(&entries, &root_branch, include_root);

        let mut report = StackPushReport::default();
        for entry in ordered {
            if !self.local_branch_exists(repo, &entry.branch) {
                report.skipped_branches.push(entry.branch);
                continue;
            }
            let refspec = format!("refs/heads/{0}:refs/heads/{0}", entry.branch);
            self.run_remote_git_with_auth(
                repo,
                &["push", "--force-with-lease", "-u", &remote, &refspec],
                auth,
            )?;
            report.pushed_branches.push(entry.branch);
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::init_temp_git_repo;

    #[test]
    fn test_stack_persistence_inside_git_dir_and_cycle_detection() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        engine.create_branch(repo, "feat/a", "main", false).expect("a");
        engine.create_branch(repo, "feat/b", "feat/a", false).expect("b");
        engine.create_branch(repo, "feat/c", "feat/b", false).expect("c");

        engine
            .set_branch_stack_parent(repo, "feat/a", "main", Some(101))
            .expect("stack a");
        engine
            .set_branch_stack_parent(repo, "feat/b", "feat/a", None)
            .expect("stack b");
        engine
            .set_branch_stack_parent(repo, "feat/c", "feat/b", None)
            .expect("stack c");

        assert!(repo.join(".git/clevergit-stacks.json").is_file());
        assert!(!repo.join("clevergit-stacks.json").exists());

        // Self-cycle rejected
        let self_err = engine
            .set_branch_stack_parent(repo, "feat/a", "feat/a", None)
            .expect_err("self cycle");
        assert!(self_err.to_string().to_lowercase().contains("cycle"));

        // 2-node and 3-node cycles rejected without corrupting existing file
        let two_err = engine
            .set_branch_stack_parent(repo, "feat/a", "feat/b", None)
            .expect_err("2-node cycle");
        assert!(two_err.to_string().to_lowercase().contains("cycle"));

        let three_err = engine
            .set_branch_stack_parent(repo, "feat/a", "feat/c", None)
            .expect_err("3-node cycle");
        assert!(three_err.to_string().to_lowercase().contains("cycle"));

        let loaded = engine.load_branch_stacks(repo).expect("still valid");
        assert_eq!(loaded.len(), 3);
    }

    #[test]
    fn test_stack_missing_branch_pruning_and_reparenting() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        engine.create_branch(repo, "feat/p1", "main", false).expect("p1");
        engine.create_branch(repo, "feat/p2", "feat/p1", false).expect("p2");
        engine.create_branch(repo, "feat/p3", "feat/p2", false).expect("p3");

        engine
            .set_branch_stack_parent(repo, "feat/p1", "main", None)
            .expect("s1");
        engine
            .set_branch_stack_parent(repo, "feat/p2", "feat/p1", None)
            .expect("s2");
        engine
            .set_branch_stack_parent(repo, "feat/p3", "feat/p2", None)
            .expect("s3");

        engine.delete_branch(repo, "feat/p1", true).expect("del p1");
        engine.delete_branch(repo, "feat/p3", true).expect("del p3");

        let loaded = engine.load_branch_stacks(repo).expect("pruned");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].branch, "feat/p2");
        assert_eq!(loaded[0].parent, "main");
    }

    #[test]
    fn test_compute_stack_trees_and_topological_order() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        engine.create_branch(repo, "feat/p1", "main", true).expect("p1");
        fs::write(repo.join("p1.txt"), "1\n").expect("w1");
        engine.stage_file(repo, "p1.txt").expect("s1");
        engine.commit(repo, "p1", false, false, false).expect("c1");

        engine.create_branch(repo, "feat/p2", "feat/p1", true).expect("p2");
        fs::write(repo.join("p2.txt"), "2\n").expect("w2");
        engine.stage_file(repo, "p2.txt").expect("s2");
        engine.commit(repo, "p2", false, false, false).expect("c2");

        engine.create_branch(repo, "feat/p3", "feat/p2", true).expect("p3");
        fs::write(repo.join("p3.txt"), "3\n").expect("w3");
        engine.stage_file(repo, "p3.txt").expect("s3");
        engine.commit(repo, "p3", false, false, false).expect("c3");

        engine.create_branch(repo, "feat/side", "main", false).expect("side");

        engine.set_branch_stack_parent(repo, "feat/p1", "main", Some(1)).expect("s1");
        engine.set_branch_stack_parent(repo, "feat/p2", "feat/p1", Some(2)).expect("s2");
        engine.set_branch_stack_parent(repo, "feat/p3", "feat/p2", Some(3)).expect("s3");
        engine.set_branch_stack_parent(repo, "feat/side", "main", None).expect("side");

        let trees = engine.compute_stack_trees(repo).expect("trees");
        assert_eq!(trees.len(), 1);
        assert_eq!(trees[0].branch, "main");
        assert_eq!(trees[0].children.len(), 2);
        let p1_node = trees[0]
            .children
            .iter()
            .find(|n| n.branch == "feat/p1")
            .expect("p1 node");
        assert_eq!(p1_node.ahead_of_parent, 1);
        assert_eq!(p1_node.behind_parent, 0);
        assert!(!p1_node.needs_rebase);
        assert_eq!(p1_node.children[0].branch, "feat/p2");
        assert_eq!(p1_node.children[0].children[0].branch, "feat/p3");
    }

    #[test]
    fn test_cascade_rebase_stack_three_branches_and_amended_parent() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        engine.create_branch(repo, "feat/p1", "main", true).expect("p1");
        fs::write(repo.join("p1.txt"), "p1 v1\n").expect("w1");
        engine.stage_file(repo, "p1.txt").expect("s1");
        engine.commit(repo, "p1 commit", false, false, false).expect("c1");

        engine.create_branch(repo, "feat/p2", "feat/p1", true).expect("p2");
        fs::write(repo.join("p2.txt"), "p2\n").expect("w2");
        engine.stage_file(repo, "p2.txt").expect("s2");
        engine.commit(repo, "p2 commit", false, false, false).expect("c2");

        engine.create_branch(repo, "feat/p3", "feat/p2", true).expect("p3");
        fs::write(repo.join("p3.txt"), "p3\n").expect("w3");
        engine.stage_file(repo, "p3.txt").expect("s3");
        engine.commit(repo, "p3 commit", false, false, false).expect("c3");

        engine.set_branch_stack_parent(repo, "feat/p1", "main", None).expect("s1");
        engine.set_branch_stack_parent(repo, "feat/p2", "feat/p1", None).expect("s2");
        engine.set_branch_stack_parent(repo, "feat/p3", "feat/p2", None).expect("s3");

        // Amend feat/p1 (rewrites history so naive merge-base would fail!)
        engine.checkout_ref(repo, "feat/p1").expect("co p1");
        fs::write(repo.join("p1.txt"), "p1 amended\n").expect("amend w1");
        engine.stage_file(repo, "p1.txt").expect("amend s1");
        engine
            .commit(repo, "p1 commit amended", true, false, false)
            .expect("amend c1");

        let report = engine
            .cascade_rebase_stack(repo, "feat/p1", false)
            .expect("cascade");
        assert_eq!(report.status, CascadeRebaseStatus::Completed);
        assert_eq!(report.rebased_branches, vec!["feat/p2", "feat/p3"]);

        // Verify feat/p3 has exactly 3 commits above main (no duplicate p1 commit)
        let subjects = engine
            .run_git(repo, &["log", "--format=%s", "main..feat/p3"])
            .expect("log");
        let lines: Vec<&str> = subjects.lines().collect();
        assert_eq!(lines, vec!["p3 commit", "p2 commit", "p1 commit amended"]);

        engine.checkout_ref(repo, "feat/p3").expect("co p3");
        assert_eq!(
            fs::read_to_string(repo.join("p1.txt")).expect("p1"),
            "p1 amended\n"
        );
    }

    #[test]
    fn test_cascade_rebase_conflict_pause_continue_and_abort() {
        // 1. Pause + continue
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        engine.create_branch(repo, "feat/p1", "main", true).expect("p1");
        fs::write(repo.join("shared.txt"), "p1 v1\n").expect("w1");
        engine.stage_file(repo, "shared.txt").expect("s1");
        engine.commit(repo, "p1 v1", false, false, false).expect("c1");

        engine.create_branch(repo, "feat/p2", "feat/p1", true).expect("p2");
        fs::write(repo.join("shared.txt"), "p2 change\n").expect("w2");
        engine.stage_file(repo, "shared.txt").expect("s2");
        engine.commit(repo, "p2", false, false, false).expect("c2");

        engine.create_branch(repo, "feat/p3", "feat/p2", true).expect("p3");
        fs::write(repo.join("p3.txt"), "p3\n").expect("w3");
        engine.stage_file(repo, "p3.txt").expect("s3");
        engine.commit(repo, "p3", false, false, false).expect("c3");

        engine.set_branch_stack_parent(repo, "feat/p1", "main", None).expect("s1");
        engine.set_branch_stack_parent(repo, "feat/p2", "feat/p1", None).expect("s2");
        engine.set_branch_stack_parent(repo, "feat/p3", "feat/p2", None).expect("s3");

        engine.checkout_ref(repo, "feat/p1").expect("co p1");
        fs::write(repo.join("shared.txt"), "p1 conflicting v2\n").expect("w1v2");
        engine.stage_file(repo, "shared.txt").expect("s1v2");
        engine.commit(repo, "p1 v2", false, false, false).expect("c1v2");

        let paused = engine
            .cascade_rebase_stack(repo, "feat/p1", false)
            .expect("pause");
        assert_eq!(paused.status, CascadeRebaseStatus::PausedOnConflict);
        assert_eq!(paused.conflicted_branch.as_deref(), Some("feat/p2"));
        assert_eq!(paused.remaining_branches, vec!["feat/p3"]);

        // Resolve conflict and continue
        fs::write(repo.join("shared.txt"), "resolved p2\n").expect("resolve");
        engine.stage_file(repo, "shared.txt").expect("stage resolved");
        let cont = engine.cascade_rebase_continue(repo).expect("continue");
        assert_eq!(cont.status, CascadeRebaseStatus::Completed);
        assert_eq!(cont.rebased_branches, vec!["feat/p2", "feat/p3"]);
        assert!(!repo.join(".git/clevergit-stack-rebase.json").exists());

        // 2. Pause + abort with rollback of earlier rebased branch
        let dir2 = tempfile::TempDir::new().expect("tempdir2");
        let repo2 = dir2.path();
        let mut eng2 = init_temp_git_repo(repo2);

        eng2.create_branch(repo2, "feat/p1", "main", true).expect("p1");
        fs::write(repo2.join("shared.txt"), "p1 v1\n").expect("w1");
        eng2.stage_file(repo2, "shared.txt").expect("s1");
        eng2.commit(repo2, "p1 v1", false, false, false).expect("c1");

        eng2.create_branch(repo2, "feat/p2", "feat/p1", true).expect("p2");
        fs::write(repo2.join("p2.txt"), "p2\n").expect("w2");
        eng2.stage_file(repo2, "p2.txt").expect("s2");
        eng2.commit(repo2, "p2", false, false, false).expect("c2");
        let p2_orig = eng2
            .run_git(repo2, &["rev-parse", "refs/heads/feat/p2"])
            .expect("p2 oid")
            .trim()
            .to_string();

        eng2.create_branch(repo2, "feat/p3", "feat/p2", true).expect("p3");
        fs::write(repo2.join("shared.txt"), "p3 conflict\n").expect("w3");
        eng2.stage_file(repo2, "shared.txt").expect("s3");
        eng2.commit(repo2, "p3", false, false, false).expect("c3");
        let p3_orig = eng2
            .run_git(repo2, &["rev-parse", "refs/heads/feat/p3"])
            .expect("p3 oid")
            .trim()
            .to_string();

        eng2.set_branch_stack_parent(repo2, "feat/p1", "main", None).expect("s1");
        eng2.set_branch_stack_parent(repo2, "feat/p2", "feat/p1", None).expect("s2");
        eng2.set_branch_stack_parent(repo2, "feat/p3", "feat/p2", None).expect("s3");

        eng2.checkout_ref(repo2, "feat/p1").expect("co p1");
        fs::write(repo2.join("shared.txt"), "p1 v2 conflict\n").expect("w1v2");
        eng2.stage_file(repo2, "shared.txt").expect("s1v2");
        eng2.commit(repo2, "p1 v2", false, false, false).expect("c1v2");

        let paused2 = eng2
            .cascade_rebase_stack(repo2, "feat/p1", false)
            .expect("pause2");
        assert_eq!(paused2.status, CascadeRebaseStatus::PausedOnConflict);
        assert_eq!(paused2.conflicted_branch.as_deref(), Some("feat/p3"));
        assert_eq!(paused2.rebased_branches, vec!["feat/p2"]);

        eng2.cascade_rebase_abort(repo2, true).expect("abort rollback");
        assert_eq!(
            GitEngine::detect_active_operation(repo2),
            ActiveGitOperation::None
        );
        assert_eq!(
            eng2.run_git(repo2, &["rev-parse", "refs/heads/feat/p2"])
                .expect("p2 after")
                .trim(),
            p2_orig
        );
        assert_eq!(
            eng2.run_git(repo2, &["rev-parse", "refs/heads/feat/p3"])
                .expect("p3 after")
                .trim(),
            p3_orig
        );
    }

    #[test]
    fn test_push_stack_force_with_lease_against_bare_remote() {
        let bare_dir = tempfile::TempDir::new().expect("bare");
        let mut bare_engine = GitEngine::new();
        bare_engine
            .run_git(bare_dir.path(), &["init", "--bare", "-b", "main"])
            .expect("bare init");

        let work_dir = tempfile::TempDir::new().expect("work");
        let repo = work_dir.path();
        let mut engine = init_temp_git_repo(repo);
        engine
            .run_git(
                repo,
                &["remote", "add", "origin", bare_dir.path().to_str().expect("utf8")],
            )
            .expect("remote add");
        engine.run_git(repo, &["push", "-u", "origin", "main"]).expect("push main");

        engine.create_branch(repo, "feat/p1", "main", true).expect("p1");
        fs::write(repo.join("p1.txt"), "v1\n").expect("w1");
        engine.stage_file(repo, "p1.txt").expect("s1");
        engine.commit(repo, "p1", false, false, false).expect("c1");

        engine.create_branch(repo, "feat/p2", "feat/p1", true).expect("p2");
        fs::write(repo.join("p2.txt"), "v1\n").expect("w2");
        engine.stage_file(repo, "p2.txt").expect("s2");
        engine.commit(repo, "p2", false, false, false).expect("c2");

        engine.set_branch_stack_parent(repo, "feat/p1", "main", None).expect("s1");
        engine.set_branch_stack_parent(repo, "feat/p2", "feat/p1", None).expect("s2");

        // Initial push
        let push1 = engine
            .push_stack_force_with_lease(repo, "feat/p1", Some("origin"), true, None)
            .expect("push1");
        assert_eq!(push1.pushed_branches, vec!["feat/p1", "feat/p2"]);

        // Amend feat/p1, cascade rebase, and force-with-lease push
        engine.checkout_ref(repo, "feat/p1").expect("co p1");
        fs::write(repo.join("p1.txt"), "v2\n").expect("w1v2");
        engine.stage_file(repo, "p1.txt").expect("s1v2");
        engine.commit(repo, "p1 amended", true, false, false).expect("amend");
        engine
            .cascade_rebase_stack(repo, "feat/p1", false)
            .expect("cascade");

        let push2 = engine
            .push_stack_force_with_lease(repo, "feat/p1", Some("origin"), true, None)
            .expect("push2");
        assert_eq!(push2.pushed_branches, vec!["feat/p1", "feat/p2"]);

        let local_p2 = engine
            .run_git(repo, &["rev-parse", "refs/heads/feat/p2"])
            .expect("local p2");
        let remote_p2 = bare_engine
            .run_git(bare_dir.path(), &["rev-parse", "refs/heads/feat/p2"])
            .expect("remote p2");
        assert_eq!(local_p2.trim(), remote_p2.trim());
    }

    #[test]
    fn test_cascade_rebase_from_root_after_amended_intermediate_branch() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        engine.create_branch(repo, "feat/p1", "main", true).expect("p1");
        fs::write(repo.join("p1.txt"), "p1 v1\n").expect("w1");
        engine.stage_file(repo, "p1.txt").expect("s1");
        engine.commit(repo, "p1 v1", false, false, false).expect("c1");

        engine.create_branch(repo, "feat/p2", "feat/p1", true).expect("p2");
        fs::write(repo.join("p2.txt"), "p2\n").expect("w2");
        engine.stage_file(repo, "p2.txt").expect("s2");
        engine.commit(repo, "p2", false, false, false).expect("c2");

        engine.set_branch_stack_parent(repo, "feat/p1", "main", None).expect("s1");
        engine.set_branch_stack_parent(repo, "feat/p2", "feat/p1", None).expect("s2");

        // Advance main and amend feat/p1 (so pre_cascade_oids[feat/p1] is NOT an ancestor of feat/p2)
        engine.checkout_ref(repo, "main").expect("co main");
        fs::write(repo.join("main_extra.txt"), "m1\n").expect("wm1");
        engine.stage_file(repo, "main_extra.txt").expect("sm1");
        engine.commit(repo, "m1", false, false, false).expect("cm1");

        engine.checkout_ref(repo, "feat/p1").expect("co p1");
        fs::write(repo.join("p1.txt"), "p1 amended\n").expect("w1a");
        engine.stage_file(repo, "p1.txt").expect("s1a");
        engine
            .commit(repo, "p1 amended", true, false, false)
            .expect("amend p1");

        let report = engine
            .cascade_rebase_stack(repo, "main", false)
            .expect("cascade from root main");
        assert_eq!(report.status, CascadeRebaseStatus::Completed);
        assert_eq!(report.rebased_branches, vec!["feat/p1", "feat/p2"]);

        let subjects = engine
            .run_git(repo, &["log", "--format=%s", "main..feat/p2"])
            .expect("log");
        let lines: Vec<&str> = subjects.lines().collect();
        assert_eq!(lines, vec!["p2", "p1 amended"]);
    }

    #[test]
    fn test_cascade_rebase_abort_rollback_restores_parent_head_oid() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        let m0 = engine
            .run_git(repo, &["rev-parse", "refs/heads/main"])
            .expect("m0")
            .trim()
            .to_string();

        engine.create_branch(repo, "feat/p1", "main", true).expect("p1");
        fs::write(repo.join("p1.txt"), "p1\n").expect("w1");
        engine.stage_file(repo, "p1.txt").expect("s1");
        engine.commit(repo, "p1", false, false, false).expect("c1");
        let p1_orig = engine
            .run_git(repo, &["rev-parse", "refs/heads/feat/p1"])
            .expect("p1 orig")
            .trim()
            .to_string();

        engine.create_branch(repo, "feat/p2", "feat/p1", true).expect("p2");
        fs::write(repo.join("shared.txt"), "p2 conflict\n").expect("w2");
        engine.stage_file(repo, "shared.txt").expect("s2");
        engine.commit(repo, "p2", false, false, false).expect("c2");

        engine.set_branch_stack_parent(repo, "feat/p1", "main", None).expect("s1");
        engine.set_branch_stack_parent(repo, "feat/p2", "feat/p1", None).expect("s2");

        // Advance main with a conflicting edit for feat/p2
        engine.checkout_ref(repo, "main").expect("co main");
        fs::write(repo.join("shared.txt"), "main conflict\n").expect("wm1");
        engine.stage_file(repo, "shared.txt").expect("sm1");
        engine.commit(repo, "m1 conflict", false, false, false).expect("cm1");
        let m1 = engine
            .run_git(repo, &["rev-parse", "refs/heads/main"])
            .expect("m1")
            .trim()
            .to_string();

        let paused = engine
            .cascade_rebase_stack(repo, "main", false)
            .expect("cascade pauses on feat/p2");
        assert_eq!(paused.status, CascadeRebaseStatus::PausedOnConflict);
        assert_eq!(paused.rebased_branches, vec!["feat/p1"]);
        assert_eq!(paused.conflicted_branch.as_deref(), Some("feat/p2"));

        let mid_entries = engine.load_branch_stacks(repo).expect("mid entries");
        let mid_p1 = mid_entries
            .iter()
            .find(|e| e.branch == "feat/p1")
            .expect("mid p1");
        assert_eq!(mid_p1.parent_head_oid.as_deref(), Some(m1.as_str()));

        engine
            .cascade_rebase_abort(repo, true)
            .expect("abort with rollback");
        assert_eq!(
            engine
                .run_git(repo, &["rev-parse", "refs/heads/feat/p1"])
                .expect("p1 after abort")
                .trim(),
            p1_orig
        );
        let restored_entries = engine.load_branch_stacks(repo).expect("restored entries");
        let restored_p1 = restored_entries
            .iter()
            .find(|e| e.branch == "feat/p1")
            .expect("restored p1");
        assert_eq!(restored_p1.parent_head_oid.as_deref(), Some(m0.as_str()));
    }

    #[test]
    fn test_load_branch_stacks_propagates_git_failure_without_wiping_metadata() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let fake_repo = dir.path();
        let dot_git = fake_repo.join(".git");
        fs::create_dir_all(&dot_git).expect("mkdir .git");
        let stacks_path = dot_git.join(STACKS_FILE_NAME);
        let original_json = r#"{"version":1,"entries":[{"branch":"feat/a","parent":"main","pr_number":null,"parent_head_oid":null}]}"#;
        fs::write(&stacks_path, original_json).expect("write stacks");

        let mut engine = GitEngine::new();
        let err = engine
            .load_branch_stacks(fake_repo)
            .expect_err("corrupt non-git repo must fail instead of pruning all branches");
        assert!(err.to_string().contains("for-each-ref"));
        assert_eq!(
            fs::read_to_string(&stacks_path).expect("read stacks"),
            original_json
        );
    }

    #[test]
    fn test_cascade_rebase_continue_after_external_abort_clears_stale_state() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        fs::write(repo.join("shared.txt"), "base\n").expect("w0");
        engine.stage_file(repo, "shared.txt").expect("s0");
        engine.commit(repo, "base", false, false, false).expect("c0");

        engine.create_branch(repo, "feat/p1", "main", true).expect("p1");
        fs::write(repo.join("shared.txt"), "p1 v1\n").expect("w1");
        engine.stage_file(repo, "shared.txt").expect("s1");
        engine.commit(repo, "p1 v1", false, false, false).expect("c1");

        engine.create_branch(repo, "feat/p2", "feat/p1", true).expect("p2");
        fs::write(repo.join("shared.txt"), "p2\n").expect("w2");
        engine.stage_file(repo, "shared.txt").expect("s2");
        engine.commit(repo, "p2", false, false, false).expect("c2");

        engine.set_branch_stack_parent(repo, "feat/p1", "main", None).expect("s p1");
        engine.set_branch_stack_parent(repo, "feat/p2", "feat/p1", None).expect("s p2");

        engine.checkout_ref(repo, "feat/p1").expect("co p1");
        fs::write(repo.join("shared.txt"), "p1 v2\n").expect("w1b");
        engine.stage_file(repo, "shared.txt").expect("s1b");
        engine.commit(repo, "p1 v2", false, false, false).expect("c1b");

        let paused = engine
            .cascade_rebase_stack(repo, "feat/p1", false)
            .expect("pause on conflict");
        assert_eq!(paused.status, CascadeRebaseStatus::PausedOnConflict);
        assert!(stack_rebase_state_path(repo).is_file());

        // External abort
        engine.run_git(repo, &["rebase", "--abort"]).expect("ext abort");

        let err = engine
            .cascade_rebase_continue(repo)
            .expect_err("continue after external abort must error and clear stale state");
        assert!(err.to_string().contains("aborted externally"));
        assert!(!stack_rebase_state_path(repo).exists());
    }
}
