use cg_git::{CommitNode, InteractiveRebaseAction, InteractiveRebaseItem, ReflogEntry};

#[derive(Debug, Clone, Default)]
pub(crate) struct MergeModalState {
    pub(crate) open: bool,
    pub(crate) branch: String,
    pub(crate) no_ff: bool,
    pub(crate) ff_only: bool,
    pub(crate) squash: bool,
    pub(crate) no_commit: bool,
    pub(crate) custom_message: String,
}

impl MergeModalState {
    pub(crate) fn open_for(&mut self, branch: &str) {
        self.open = true;
        self.branch = branch.to_string();
        self.no_ff = false;
        self.ff_only = false;
        self.squash = false;
        self.no_commit = false;
        self.custom_message.clear();
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct RebaseModalState {
    pub(crate) open: bool,
    pub(crate) upstream: String,
    pub(crate) rebase_merges: bool,
    pub(crate) autostash: bool,
    pub(crate) onto_new_base: String,
}

impl RebaseModalState {
    pub(crate) fn open_for(&mut self, upstream: &str) {
        self.open = true;
        self.upstream = upstream.to_string();
        self.rebase_merges = false;
        self.autostash = true;
        self.onto_new_base.clear();
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}

#[derive(Debug, Clone)]
pub(crate) struct InteractiveRebaseRowState {
    pub(crate) oid: String,
    pub(crate) short_oid: String,
    pub(crate) author: String,
    pub(crate) original_subject: String,
    pub(crate) action: InteractiveRebaseAction,
    pub(crate) custom_message: String,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct InteractiveRebaseModalState {
    pub(crate) open: bool,
    pub(crate) base_ref: String,
    pub(crate) loading: bool,
    pub(crate) error: Option<String>,
    pub(crate) rows: Vec<InteractiveRebaseRowState>,
    pub(crate) selected_row: Option<usize>,
}

impl InteractiveRebaseModalState {
    pub(crate) fn open_loading(&mut self, base_ref: &str) {
        self.open = true;
        self.base_ref = base_ref.to_string();
        self.loading = true;
        self.error = None;
        self.rows.clear();
        self.selected_row = None;
    }

    pub(crate) fn set_loaded_commits(&mut self, commits: Vec<CommitNode>) {
        self.loading = false;
        self.error = None;
        self.rows = commits
            .into_iter()
            .map(|c| InteractiveRebaseRowState {
                oid: c.oid,
                short_oid: c.short_oid,
                author: c.author_name,
                original_subject: c.subject.clone(),
                action: InteractiveRebaseAction::Pick,
                custom_message: c.subject,
            })
            .collect();
        self.selected_row = if self.rows.is_empty() { None } else { Some(0) };
    }

    pub(crate) fn move_row_up(&mut self, idx: usize) {
        if idx > 0 && idx < self.rows.len() {
            self.rows.swap(idx, idx - 1);
            self.selected_row = Some(idx - 1);
        }
    }

    pub(crate) fn move_row_down(&mut self, idx: usize) {
        if idx + 1 < self.rows.len() {
            self.rows.swap(idx, idx + 1);
            self.selected_row = Some(idx + 1);
        }
    }

    pub(crate) fn to_items(&self) -> Vec<InteractiveRebaseItem> {
        self.rows
            .iter()
            .map(|r| {
                let message = match r.action {
                    InteractiveRebaseAction::Reword | InteractiveRebaseAction::Squash => {
                        let trimmed = r.custom_message.trim();
                        if trimmed.is_empty() {
                            None
                        } else {
                            Some(trimmed.to_string())
                        }
                    }
                    _ => None,
                };
                InteractiveRebaseItem {
                    oid: r.oid.clone(),
                    action: r.action,
                    message,
                }
            })
            .collect()
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum GitFlowTab {
    #[default]
    Feature,
    Release,
    Hotfix,
    Support,
}

#[derive(Debug, Clone)]
pub(crate) struct GitFlowModalState {
    pub(crate) open: bool,
    pub(crate) tab: GitFlowTab,
    pub(crate) name_or_version: String,
    pub(crate) finish_target: String,
    pub(crate) support_base: String,
    pub(crate) create_tag: bool,
    pub(crate) delete_branch: bool,
    pub(crate) squash_feature: bool,
    pub(crate) tag_message: String,
}

impl Default for GitFlowModalState {
    fn default() -> Self {
        Self {
            open: false,
            tab: GitFlowTab::Feature,
            name_or_version: String::new(),
            finish_target: String::new(),
            support_base: String::new(),
            create_tag: true,
            delete_branch: true,
            squash_feature: false,
            tag_message: String::new(),
        }
    }
}

impl GitFlowModalState {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum RepoManagerTab {
    #[default]
    Remotes,
    Worktrees,
    Submodules,
    Reflog,
}

#[derive(Debug, Clone)]
pub(crate) struct RepoManagersState {
    pub(crate) open: bool,
    pub(crate) active_tab: RepoManagerTab,
    pub(crate) selected_remote_name: Option<String>,
    pub(crate) remote_name_buf: String,
    pub(crate) remote_fetch_url_buf: String,
    pub(crate) remote_push_url_buf: String,
    pub(crate) remote_rename_buf: String,
    pub(crate) wt_path_buf: String,
    pub(crate) wt_branch_buf: String,
    pub(crate) wt_create_branch: bool,
    pub(crate) sub_recursive: bool,
    pub(crate) sub_init_on_update: bool,
    pub(crate) reflog_entries: Vec<ReflogEntry>,
    pub(crate) reflog_loading: bool,
    pub(crate) reflog_filter_query: String,
    pub(crate) reflog_selected_idx: Option<usize>,
}

impl Default for RepoManagersState {
    fn default() -> Self {
        Self {
            open: false,
            active_tab: RepoManagerTab::Remotes,
            selected_remote_name: None,
            remote_name_buf: String::new(),
            remote_fetch_url_buf: String::new(),
            remote_push_url_buf: String::new(),
            remote_rename_buf: String::new(),
            wt_path_buf: String::new(),
            wt_branch_buf: String::new(),
            wt_create_branch: true,
            sub_recursive: true,
            sub_init_on_update: true,
            reflog_entries: Vec::new(),
            reflog_loading: false,
            reflog_filter_query: String::new(),
            reflog_selected_idx: None,
        }
    }
}

impl RepoManagersState {
    pub(crate) fn reset_for_repo_switch(&mut self) {
        self.selected_remote_name = None;
        self.remote_name_buf.clear();
        self.remote_fetch_url_buf.clear();
        self.remote_push_url_buf.clear();
        self.remote_rename_buf.clear();
        self.wt_path_buf.clear();
        self.wt_branch_buf.clear();
        self.reflog_entries.clear();
        self.reflog_loading = false;
        self.reflog_filter_query.clear();
        self.reflog_selected_idx = None;
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct GitWorkflowModalState {
    pub(crate) merge: MergeModalState,
    pub(crate) rebase: RebaseModalState,
    pub(crate) interactive_rebase: InteractiveRebaseModalState,
    pub(crate) git_flow: GitFlowModalState,
    pub(crate) repo_managers: RepoManagersState,
}

impl GitWorkflowModalState {
    pub(crate) fn reset_for_repo_switch(&mut self) {
        self.merge.reset();
        self.rebase.reset();
        self.interactive_rebase.reset();
        self.git_flow.reset();
        self.repo_managers.reset_for_repo_switch();
    }
}
