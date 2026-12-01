pub(crate) mod actions;
pub(crate) mod actions_ai;
pub(crate) mod actions_async;
pub(crate) mod actions_confirm;
pub(crate) mod actions_hosting;
pub(crate) mod caches;
pub(crate) mod caches_filters;
pub(crate) mod caches_repo_rows;
pub(crate) mod caches_rows;
pub(crate) mod caches_syntax;
#[cfg(test)]
mod caches_tests;
pub(crate) mod conflict_state;
pub(crate) mod dispatch;
pub(crate) mod dispatch_ai;
pub(crate) mod dispatch_hosting;
#[cfg(test)]
mod dispatch_hosting_tests;
pub(crate) mod git_workflow_state;
pub(crate) mod hosting_state;
pub(crate) mod layout_state;
pub(crate) mod parity_state;
pub(crate) mod pref_page;
pub(crate) mod selection;
pub(crate) mod snapshot_cache;
pub(crate) mod stack_state;
pub(crate) mod undo_stack;

pub(crate) use conflict_state::ConflictSolverState;
pub(crate) use git_workflow_state::*;
pub(crate) use hosting_state::*;
pub(crate) use layout_state::*;
pub(crate) use parity_state::{LogBranchScope, ParityExtensionsState};
pub(crate) use pref_page::PreferencePage;
pub(crate) use undo_stack::GitUndoStack;

use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DiffViewStyle {
    Unified,
    SideBySide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LeftBottomTab {
    Branches,
    PullRequests,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PendingConfirmAction {
    DiscardFile {
        repo: PathBuf,
        path: String,
        untracked: bool,
    },
    DiscardPatch {
        repo: PathBuf,
        path: String,
        patch: String,
    },
    ResetHard {
        repo: PathBuf,
        oid: String,
        short_oid: String,
    },
    DeleteBranch {
        repo: PathBuf,
        branch_name: String,
        force: bool,
    },
    DeleteTag {
        repo: PathBuf,
        tag_name: String,
    },
    DropStash {
        repo: PathBuf,
        selector: String,
    },
    SquashCommits {
        repo: PathBuf,
        count: usize,
        message: String,
    },
    UndoLastCommit {
        repo: PathBuf,
    },
    ForcePushWithLease {
        repo: PathBuf,
        branch_name: String,
    },
    AbortActiveOperation {
        repo: PathBuf,
        op_label: String,
    },
    RemoveRemote {
        repo: PathBuf,
        name: String,
    },
    RemoveWorktree {
        repo: PathBuf,
        path: PathBuf,
        force: bool,
    },
    DeinitSubmodule {
        repo: PathBuf,
        path: String,
        force: bool,
    },
    ResetRef {
        repo: PathBuf,
        target: String,
        short_label: String,
        mode: cg_git::ResetMode,
    },
    DiscardFiles {
        repo: PathBuf,
        items: Vec<(String, bool)>,
    },
}

impl PendingConfirmAction {
    pub(crate) fn repo_path(&self) -> &std::path::Path {
        match self {
            Self::DiscardFile { repo, .. }
            | Self::DiscardPatch { repo, .. }
            | Self::ResetHard { repo, .. }
            | Self::DeleteBranch { repo, .. }
            | Self::DeleteTag { repo, .. }
            | Self::DropStash { repo, .. }
            | Self::SquashCommits { repo, .. }
            | Self::UndoLastCommit { repo }
            | Self::ForcePushWithLease { repo, .. }
            | Self::AbortActiveOperation { repo, .. }
            | Self::RemoveRemote { repo, .. }
            | Self::RemoveWorktree { repo, .. }
            | Self::DeinitSubmodule { repo, .. }
            | Self::ResetRef { repo, .. }
            | Self::DiscardFiles { repo, .. } => repo.as_path(),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ConfirmDialogState {
    pub(crate) title: String,
    pub(crate) message: String,
    pub(crate) confirm_label: String,
    pub(crate) action: PendingConfirmAction,
}

pub(crate) fn can_execute_commit(
    has_repo: bool,
    staged_count: usize,
    amend: bool,
    allow_empty: bool,
    message: &str,
) -> bool {
    has_repo && !message.trim().is_empty() && (staged_count > 0 || amend || allow_empty)
}

pub(crate) struct ModalState {
    pub(crate) show_index_editor_modal: bool,
    pub(crate) show_command_console_modal: bool,
    pub(crate) show_command_palette: bool,
    pub(crate) command_palette_query: String,
    pub(crate) command_palette_selected_idx: usize,
    pub(crate) show_branch_modal: bool,
    pub(crate) new_branch_name: String,
    pub(crate) new_branch_checkout: bool,
    pub(crate) branch_modal_start_point: String,
    pub(crate) show_tag_modal: bool,
    pub(crate) new_tag_name: String,
    pub(crate) new_tag_message: String,
    pub(crate) tag_modal_target: String,
    pub(crate) show_reword_head_modal: bool,
    pub(crate) reword_head_buf: String,
    pub(crate) show_stash_modal: bool,
    pub(crate) new_stash_message: String,
    pub(crate) new_stash_untracked: bool,
    pub(crate) show_gitflow_modal: bool,
    pub(crate) gitflow_feature_name: String,
    pub(crate) workflows: GitWorkflowModalState,
    pub(crate) show_settings_modal: bool,
    pub(crate) selected_pref_page: PreferencePage,
    pub(crate) pref_search_query: String,
    pub(crate) expanded_pref_categories: HashSet<String>,
    pub(crate) kb_capturing_action: Option<cg_core::ShortcutAction>,
    pub(crate) confirm_dialog: Option<ConfirmDialogState>,
    pub(crate) file_compare: crate::modals::file_compare::FileCompareModalState,
    pub(crate) patch_dialog: crate::modals::patch_dialog::PatchDialogState,
    pub(crate) stacks: crate::state::stack_state::StackModalState,
    pub(crate) ssh_keys: crate::modals::ssh_keys::SshKeysModalState,
    pub(crate) monorepo_scale: crate::modals::monorepo_scale::MonorepoScaleModalState,
    pub(crate) status_toast: String,
    pub(crate) toast_is_error: bool,
}

impl ModalState {
    pub(crate) fn new(initial_toast: String, toast_is_error: bool) -> Self {
        let mut expanded_pref_categories = HashSet::new();
        for (cat_id, _) in PreferencePage::tree_hierarchy() {
            expanded_pref_categories.insert((*cat_id).to_string());
        }
        Self {
            show_index_editor_modal: false,
            show_command_console_modal: false,
            show_command_palette: false,
            command_palette_query: String::new(),
            command_palette_selected_idx: 0,
            show_branch_modal: false,
            new_branch_name: String::new(),
            new_branch_checkout: true,
            branch_modal_start_point: "HEAD".to_string(),
            show_tag_modal: false,
            new_tag_name: String::new(),
            new_tag_message: String::new(),
            tag_modal_target: "HEAD".to_string(),
            show_reword_head_modal: false,
            reword_head_buf: String::new(),
            show_stash_modal: false,
            new_stash_message: String::new(),
            new_stash_untracked: true,
            show_gitflow_modal: false,
            gitflow_feature_name: String::new(),
            workflows: GitWorkflowModalState::default(),
            show_settings_modal: false,
            selected_pref_page: PreferencePage::AppearanceLanguage,
            pref_search_query: String::new(),
            expanded_pref_categories,
            kb_capturing_action: None,
            confirm_dialog: None,
            file_compare: crate::modals::file_compare::FileCompareModalState::default(),
            patch_dialog: crate::modals::patch_dialog::PatchDialogState::default(),
            stacks: crate::state::stack_state::StackModalState::default(),
            ssh_keys: crate::modals::ssh_keys::SshKeysModalState::default(),
            monorepo_scale: crate::modals::monorepo_scale::MonorepoScaleModalState::default(),
            status_toast: initial_toast,
            toast_is_error,
        }
    }

    pub(crate) fn reset_for_repo_switch(&mut self) {
        self.show_index_editor_modal = false;
        self.show_branch_modal = false;
        self.new_branch_name.clear();
        self.branch_modal_start_point = "HEAD".to_string();
        self.show_tag_modal = false;
        self.new_tag_name.clear();
        self.new_tag_message.clear();
        self.tag_modal_target = "HEAD".to_string();
        self.show_reword_head_modal = false;
        self.reword_head_buf.clear();
        self.show_stash_modal = false;
        self.new_stash_message.clear();
        self.show_gitflow_modal = false;
        self.gitflow_feature_name.clear();
        self.confirm_dialog = None;
        self.patch_dialog.open = false;
        self.patch_dialog.clear_paste_request();
        self.patch_dialog.busy = false;
        self.patch_dialog.status = None;
        self.file_compare.open = false;
        self.file_compare.rx = None;
        self.file_compare.loading = false;
        self.workflows.reset_for_repo_switch();
        self.workflows.repo_managers.open = false;
        self.stacks.reset_for_repo_switch();
        self.monorepo_scale.reset_for_repo_switch();
        self.monorepo_scale.open = false;
    }
}
