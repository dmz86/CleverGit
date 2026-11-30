use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use cg_core::HostingAccount;
use cg_git::{BranchStackEntry, CascadeRebaseReport, GitCommandRecord, GitEngine, StackTreeNode};
use cg_providers::PullRequestItem;

use crate::worker::fs_watcher::resolve_git_dir_for_watch;

pub(crate) enum StackJobOutput {
    Loaded {
        repo: PathBuf,
        generation: u64,
        entries: Result<Vec<BranchStackEntry>, String>,
        trees: Result<Vec<StackTreeNode>, String>,
        paused_cascade: bool,
        command_records: Vec<GitCommandRecord>,
    },
    Mutated {
        repo: PathBuf,
        toast: String,
        is_error: bool,
        refresh_repo: bool,
        entries: Option<Vec<BranchStackEntry>>,
        trees: Option<Vec<StackTreeNode>>,
        cascade_report: Option<CascadeRebaseReport>,
        paused_cascade: bool,
        command_records: Vec<GitCommandRecord>,
    },
    PrsPublished {
        repo: PathBuf,
        toast: String,
        is_error: bool,
        entries: Option<Vec<BranchStackEntry>>,
        trees: Option<Vec<StackTreeNode>>,
        prs: Option<Vec<PullRequestItem>>,
        refreshed_account: Option<HostingAccount>,
        command_records: Vec<GitCommandRecord>,
    },
}

pub(crate) struct StackModalState {
    pub(crate) open: bool,
    pub(crate) job_tx: Sender<StackJobOutput>,
    pub(crate) job_rx: Receiver<StackJobOutput>,
    pub(crate) busy: bool,
    pub(crate) generation: u64,
    pub(crate) loaded_repo: Option<PathBuf>,
    pub(crate) loaded_snapshot_gen: u64,
    pub(crate) entries: Vec<BranchStackEntry>,
    pub(crate) trees: Vec<StackTreeNode>,
    pub(crate) selected_branch: Option<String>,
    pub(crate) new_child_name: String,
    pub(crate) new_child_parent: String,
    pub(crate) new_child_checkout: bool,
    pub(crate) edit_parent_branch: String,
    pub(crate) paused_cascade: bool,
    pub(crate) last_cascade_report: Option<CascadeRebaseReport>,
    pub(crate) status: Option<(bool, String)>,
}

impl Default for StackModalState {
    fn default() -> Self {
        let (job_tx, job_rx) = mpsc::channel();
        Self {
            open: false,
            job_tx,
            job_rx,
            busy: false,
            generation: 0,
            loaded_repo: None,
            loaded_snapshot_gen: 0,
            entries: Vec::new(),
            trees: Vec::new(),
            selected_branch: None,
            new_child_name: String::new(),
            new_child_parent: String::new(),
            new_child_checkout: true,
            edit_parent_branch: String::new(),
            paused_cascade: false,
            last_cascade_report: None,
            status: None,
        }
    }
}

impl StackModalState {
    pub(crate) fn reset_for_repo_switch(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.busy = false;
        self.loaded_repo = None;
        self.loaded_snapshot_gen = 0;
        self.entries.clear();
        self.trees.clear();
        self.selected_branch = None;
        self.new_child_name.clear();
        self.new_child_parent.clear();
        self.edit_parent_branch.clear();
        self.paused_cascade = false;
        self.last_cascade_report = None;
        self.status = None;
    }

    pub(crate) fn find_entry(&self, branch: &str) -> Option<&BranchStackEntry> {
        self.entries.iter().find(|e| e.branch == branch)
    }

    pub(crate) fn sync_edit_parent_from_selected(&mut self) {
        self.edit_parent_branch = self
            .selected_branch
            .as_deref()
            .and_then(|br| self.find_entry(br))
            .map(|e| e.parent.clone())
            .unwrap_or_default();
    }

    pub(crate) fn select_branch(&mut self, branch: Option<String>) {
        self.selected_branch = branch;
        self.sync_edit_parent_from_selected();
    }

    pub(crate) fn find_node<'a>(
        nodes: &'a [StackTreeNode],
        branch: &str,
    ) -> Option<&'a StackTreeNode> {
        for node in nodes {
            if node.branch == branch {
                return Some(node);
            }
            if let Some(found) = Self::find_node(&node.children, branch) {
                return Some(found);
            }
        }
        None
    }

    pub(crate) fn is_paused_on_disk(repo: &Path) -> bool {
        let state_file = resolve_git_dir_for_watch(repo).join("clevergit-stack-rebase.json");
        state_file.is_file()
            && GitEngine::detect_active_operation(repo) == cg_git::ActiveGitOperation::Rebasing
    }
}
