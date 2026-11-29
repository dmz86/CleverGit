pub(crate) mod actions;
pub(crate) mod actions_async;
pub(crate) mod actions_confirm;
pub(crate) mod actions_hosting;
pub(crate) mod caches;
pub(crate) mod caches_filters;
pub(crate) mod caches_rows;
pub(crate) mod caches_syntax;
#[cfg(test)]
mod caches_tests;
pub(crate) mod conflict_state;
pub(crate) mod dispatch;
pub(crate) mod dispatch_hosting;
pub(crate) mod git_workflow_state;
pub(crate) mod parity_state;
pub(crate) mod selection;
pub(crate) mod snapshot_cache;

pub(crate) use conflict_state::ConflictSolverState;
pub(crate) use git_workflow_state::*;
pub(crate) use parity_state::ParityExtensionsState;

use std::collections::HashSet;
use std::path::PathBuf;

use cg_core::{
    HostingProviderKind, I18n, PersistedLeftBottomTab, PersistedTileId, PersistedTileRow,
    WorkspaceConfig,
};
#[cfg(feature = "demo")]
use cg_providers::HostingIntegration;
use cg_providers::{
    CiCheckRun, MergeStrategy, PrChangedFile, PrCommitItem, PullRequestItem, RemoteRepositoryItem,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloneWizardTab {
    FromUrl,
    BrowseProviders,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloneUrlAuthChoice {
    AutoStoredOrOAuth,
    UsernamePassword,
    Ssh,
    Anonymous,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloneRepoVisibilityFilter {
    All,
    PrivateOnly,
    PublicOnly,
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum PrListFilter {
    #[default]
    Open,
    Draft,
    Merged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum PrDetailTab {
    #[default]
    Overview,
    Commits,
    FilesChanged,
    CiChecks,
}

/// Extensible pages for the left-tree + right-panel Preferences window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PreferencePage {
    AppearanceLanguage,
    WindowLayout,
    BranchingAndStash,
    CommitGraphAndRefs,
    GitFlowWorkflow,
    DiffViewer,
    ConflictSolver,
    AiProviderConnection,
    AiCommitPrompt,
    AiConflictPrompt,
    HostingProviders,
    ToolsAndIntegrations,
    DiagnosticsMaintenance,
}

impl PreferencePage {
    pub fn category_id(&self) -> &'static str {
        match self {
            Self::AppearanceLanguage | Self::WindowLayout => "general",
            Self::BranchingAndStash | Self::CommitGraphAndRefs | Self::GitFlowWorkflow => "git",
            Self::DiffViewer | Self::ConflictSolver => "diff",
            Self::AiProviderConnection | Self::AiCommitPrompt | Self::AiConflictPrompt => "ai",
            Self::HostingProviders | Self::ToolsAndIntegrations | Self::DiagnosticsMaintenance => {
                "integrations"
            }
        }
    }

    pub fn category_label(&self, tr: &'static I18n) -> &'static str {
        match self.category_id() {
            "general" => tr.prefs_cat_general,
            "git" => tr.prefs_cat_git,
            "diff" => tr.prefs_cat_diff_conflict,
            "ai" => tr.prefs_cat_ai,
            _ => tr.prefs_cat_integrations,
        }
    }

    pub fn title(&self, tr: &'static I18n) -> &'static str {
        match self {
            Self::AppearanceLanguage => tr.prefs_page_appearance_lang,
            Self::WindowLayout => tr.prefs_page_window_layout,
            Self::BranchingAndStash => tr.prefs_page_branching_stash,
            Self::CommitGraphAndRefs => tr.prefs_page_commit_graph,
            Self::GitFlowWorkflow => tr.prefs_page_git_flow,
            Self::DiffViewer => tr.prefs_page_diff_viewer,
            Self::ConflictSolver => tr.prefs_page_conflict_solver,
            Self::AiProviderConnection => tr.prefs_page_ai_provider,
            Self::AiCommitPrompt => tr.prefs_page_ai_commit_prompt,
            Self::AiConflictPrompt => tr.prefs_page_ai_conflict_prompt,
            Self::HostingProviders => tr.prefs_page_hosting,
            Self::ToolsAndIntegrations => tr.pref_tab_integrations,
            Self::DiagnosticsMaintenance => tr.prefs_page_diagnostics,
        }
    }

    pub fn search_keywords(&self) -> &'static str {
        match self {
            Self::AppearanceLanguage => {
                "language lingua idioma langue sprache 日本語 theme dark light appearance"
            }
            Self::WindowLayout => {
                "layout tiles sidebar split working tree standard perspective reset"
            }
            Self::BranchingAndStash => "branch checkout stash autostash pull rebase merge",
            Self::CommitGraphAndRefs => "commit graph log ref group regex signoff amend",
            Self::GitFlowWorkflow => "gitflow git-flow feature release hotfix main develop",
            Self::DiffViewer => "diff side by side unified compact whitespace word wrap",
            Self::ConflictSolver => "conflict solver 3-way merge ours theirs base",
            Self::AiProviderConnection => {
                "ai gemini agy claude openai ollama model api key connection"
            }
            Self::AiCommitPrompt => "ai commit prompt template conventional reword",
            Self::AiConflictPrompt => "ai conflict resolution prompt 3-way merge",
            Self::HostingProviders => "hosting github gitlab bitbucket azure pull request pr ci",
            Self::ToolsAndIntegrations => {
                "external diff merge tool bugtraq jira jenkins teamcity spell check hunspell prompt template coding agent"
            }
            Self::DiagnosticsMaintenance => "diagnostics console log git gc maintenance config",
        }
    }

    pub fn tree_hierarchy() -> &'static [(&'static str, &'static [PreferencePage])] {
        &[
            ("general", &[Self::AppearanceLanguage, Self::WindowLayout]),
            (
                "git",
                &[
                    Self::BranchingAndStash,
                    Self::CommitGraphAndRefs,
                    Self::GitFlowWorkflow,
                ],
            ),
            ("diff", &[Self::DiffViewer, Self::ConflictSolver]),
            (
                "ai",
                &[
                    Self::AiProviderConnection,
                    Self::AiCommitPrompt,
                    Self::AiConflictPrompt,
                ],
            ),
            (
                "integrations",
                &[Self::HostingProviders, Self::DiagnosticsMaintenance],
            ),
        ]
    }
}

/// Dockable and resizable tiles inside the right workspace area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WorkspaceTile {
    Files,
    Commit,
    Changes,
    Journal,
    CommitGraph,
}

impl WorkspaceTile {
    fn to_persisted(self) -> PersistedTileId {
        match self {
            Self::Files => PersistedTileId::Files,
            Self::Commit => PersistedTileId::Commit,
            Self::Changes => PersistedTileId::Changes,
            Self::Journal => PersistedTileId::Journal,
            Self::CommitGraph => PersistedTileId::CommitGraph,
        }
    }

    fn from_persisted(id: PersistedTileId) -> Self {
        match id {
            PersistedTileId::Files => Self::Files,
            PersistedTileId::Commit => Self::Commit,
            PersistedTileId::Changes => Self::Changes,
            PersistedTileId::Journal => Self::Journal,
            PersistedTileId::CommitGraph => Self::CommitGraph,
        }
    }
}

/// A horizontal row of resizable tiles inside the right workspace area.
#[derive(Debug, Clone)]
pub struct TileRow {
    pub height_weight: f32,
    pub tiles: Vec<(WorkspaceTile, f32)>,
}

/// Drop zone when dragging a tile onto another tile in the right workspace area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileDropZone {
    Swap,
    DockLeft,
    DockRight,
    InsertRowAbove,
    InsertRowBelow,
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

pub(crate) struct WorkspaceLayoutState {
    pub(crate) left_bottom_tab: LeftBottomTab,
    pub(crate) left_sidebar_width: f32,
    pub(crate) left_sidebar_split_ratio: f32,
    pub(crate) selected_directory: Option<String>,
    pub(crate) expanded_repos: HashSet<PathBuf>,
    pub(crate) expanded_dirs: HashSet<String>,
    pub(crate) collapsed_branch_sections: HashSet<String>,
    pub(crate) branch_filter_query: String,
    pub(crate) branch_tree_cursor: Option<usize>,
    pub(crate) branch_tree_focused: bool,
    pub(crate) wt_tile_rows: Vec<TileRow>,
    pub(crate) std_tile_rows: Vec<TileRow>,
    pub(crate) dragging_tile: Option<WorkspaceTile>,
    pub(crate) pending_tile_action: Option<(WorkspaceTile, WorkspaceTile, TileDropZone)>,
    pub(crate) reset_tiles_requested: bool,
    pub(crate) files_split_ratio: f32,
    pub(crate) diff_sbs_split_ratio: f32,
    pub(crate) window_width: f32,
    pub(crate) window_height: f32,
    pub(crate) window_x: Option<f32>,
    pub(crate) window_y: Option<f32>,
    pub(crate) window_maximized: bool,
}

impl WorkspaceLayoutState {
    pub(crate) fn default_wt_tile_rows() -> Vec<TileRow> {
        vec![
            TileRow {
                height_weight: 0.35,
                tiles: vec![
                    (WorkspaceTile::Files, 0.66),
                    (WorkspaceTile::Commit, 0.34),
                ],
            },
            TileRow {
                height_weight: 0.40,
                tiles: vec![(WorkspaceTile::Changes, 1.0)],
            },
            TileRow {
                height_weight: 0.25,
                tiles: vec![(WorkspaceTile::Journal, 1.0)],
            },
        ]
    }

    pub(crate) fn default_std_tile_rows() -> Vec<TileRow> {
        vec![
            TileRow {
                height_weight: 0.50,
                tiles: vec![
                    (WorkspaceTile::Files, 0.48),
                    (WorkspaceTile::Changes, 0.52),
                ],
            },
            TileRow {
                height_weight: 0.50,
                tiles: vec![
                    (WorkspaceTile::CommitGraph, 0.54),
                    (WorkspaceTile::Commit, 0.46),
                ],
            },
        ]
    }

    pub(crate) fn from_config(cfg: &WorkspaceConfig) -> Self {
        let mut expanded_repos = HashSet::new();
        for r in &cfg.repositories {
            expanded_repos.insert(r.path.clone());
        }
        let mut expanded_dirs = HashSet::new();
        expanded_dirs.insert(".github".to_string());
        expanded_dirs.insert("tests".to_string());
        expanded_dirs.insert("crates".to_string());

        let left_bottom_tab = match cfg.layout.left_bottom_tab {
            PersistedLeftBottomTab::Branches => LeftBottomTab::Branches,
            PersistedLeftBottomTab::PullRequests => LeftBottomTab::PullRequests,
        };
        let wt_rows = convert_from_persisted_rows(&cfg.layout.wt_tile_rows);
        let std_rows = convert_from_persisted_rows(&cfg.layout.std_tile_rows);

        Self {
            left_bottom_tab,
            left_sidebar_width: cfg.layout.left_sidebar_width.clamp(160.0, 520.0),
            left_sidebar_split_ratio: cfg.layout.left_sidebar_split_ratio.clamp(0.15, 0.85),
            selected_directory: None,
            expanded_repos,
            expanded_dirs,
            collapsed_branch_sections: HashSet::new(),
            branch_filter_query: String::new(),
            branch_tree_cursor: None,
            branch_tree_focused: false,
            wt_tile_rows: if wt_rows.is_empty() {
                Self::default_wt_tile_rows()
            } else {
                wt_rows
            },
            std_tile_rows: if std_rows.is_empty() {
                Self::default_std_tile_rows()
            } else {
                std_rows
            },
            dragging_tile: None,
            pending_tile_action: None,
            reset_tiles_requested: false,
            files_split_ratio: cfg.layout.files_split_ratio.clamp(0.15, 0.85),
            diff_sbs_split_ratio: cfg.layout.diff_sbs_split_ratio.clamp(0.20, 0.80),
            window_width: cfg.layout.window_width.max(1024.0),
            window_height: cfg.layout.window_height.max(640.0),
            window_x: cfg.layout.window_x,
            window_y: cfg.layout.window_y,
            window_maximized: cfg.layout.window_maximized,
        }
    }

    pub(crate) fn sync_to_config(&self, cfg: &mut WorkspaceConfig) {
        cfg.layout.left_bottom_tab = match self.left_bottom_tab {
            LeftBottomTab::Branches => PersistedLeftBottomTab::Branches,
            LeftBottomTab::PullRequests => PersistedLeftBottomTab::PullRequests,
        };
        cfg.layout.left_sidebar_width = self.left_sidebar_width.clamp(160.0, 520.0);
        cfg.layout.left_sidebar_split_ratio = self.left_sidebar_split_ratio.clamp(0.15, 0.85);
        cfg.layout.wt_tile_rows = convert_to_persisted_rows(&self.wt_tile_rows);
        cfg.layout.std_tile_rows = convert_to_persisted_rows(&self.std_tile_rows);
        cfg.layout.files_split_ratio = self.files_split_ratio.clamp(0.15, 0.85);
        cfg.layout.diff_sbs_split_ratio = self.diff_sbs_split_ratio.clamp(0.20, 0.80);
        cfg.layout.window_width = self.window_width.max(1024.0);
        cfg.layout.window_height = self.window_height.max(640.0);
        cfg.layout.window_x = self.window_x;
        cfg.layout.window_y = self.window_y;
        cfg.layout.window_maximized = self.window_maximized;
    }
}

fn convert_from_persisted_rows(rows: &[PersistedTileRow]) -> Vec<TileRow> {
    rows.iter()
        .filter(|r| !r.tiles.is_empty())
        .map(|r| TileRow {
            height_weight: r.height_weight.max(0.1),
            tiles: r
                .tiles
                .iter()
                .map(|&(id, w)| (WorkspaceTile::from_persisted(id), w.max(0.1)))
                .collect(),
        })
        .collect()
}

fn convert_to_persisted_rows(rows: &[TileRow]) -> Vec<PersistedTileRow> {
    rows.iter()
        .filter(|r| !r.tiles.is_empty())
        .map(|r| PersistedTileRow {
            height_weight: r.height_weight.max(0.1),
            tiles: r
                .tiles
                .iter()
                .map(|&(id, w)| (id.to_persisted(), w.max(0.1)))
                .collect(),
        })
        .collect()
}

pub(crate) struct HostingPrState {
    pub(crate) pull_requests: Vec<PullRequestItem>,
    pub(crate) selected_pr_number: Option<u64>,
    pub(crate) pr_list_filter: PrListFilter,
    pub(crate) pr_detail_tab: PrDetailTab,
    pub(crate) pr_search_query: String,
    pub(crate) show_new_pr_form: bool,
    pub(crate) new_pr_title: String,
    pub(crate) new_pr_source: String,
    pub(crate) new_pr_target: String,
    pub(crate) new_pr_description: String,
    pub(crate) new_review_comment: String,
    pub(crate) pr_comment_file: String,
    pub(crate) pr_comment_line: usize,
    pub(crate) pr_merge_strategy: MergeStrategy,
    pub(crate) pr_commits: Vec<PrCommitItem>,
    pub(crate) pr_files: Vec<PrChangedFile>,
    pub(crate) pr_ci_checks: Vec<CiCheckRun>,
    pub(crate) pr_details_loaded_for: Option<u64>,
    pub(crate) pr_details_loading: bool,
    pub(crate) pr_selected_file_idx: usize,
    pub(crate) pr_ai_explanation: Option<String>,
    pub(crate) pr_ai_error: Option<String>,
    pub(crate) hosting_wizard_open: bool,
    pub(crate) hosting_wizard_step: u8,
    pub(crate) hosting_wizard_edit_idx: Option<usize>,
    pub(crate) hosting_wizard_kind: HostingProviderKind,
    pub(crate) hosting_wizard_host_url: String,
    pub(crate) hosting_wizard_username: String,
    pub(crate) hosting_wizard_token: String,
    pub(crate) hosting_wizard_refresh_token: String,
    pub(crate) hosting_wizard_expires_at: Option<i64>,
    pub(crate) hosting_wizard_show_token: bool,
    pub(crate) hosting_wizard_use_https: bool,
    pub(crate) hosting_wizard_verified: bool,
    pub(crate) hosting_wizard_status_msg: String,
    pub(crate) hosting_wizard_oauth_client_id: String,
    pub(crate) hosting_wizard_oauth_client_secret: String,
}

impl Default for HostingPrState {
    fn default() -> Self {
        #[cfg(feature = "demo")]
        let (pull_requests, selected_pr_number, new_pr_source, new_pr_target) = (
            HostingIntegration::sample_pull_requests(),
            Some(42),
            "feature/deepgit-blame".to_string(),
            "develop".to_string(),
        );
        #[cfg(not(feature = "demo"))]
        let (pull_requests, selected_pr_number, new_pr_source, new_pr_target) =
            (Vec::new(), None, String::new(), "main".to_string());

        Self {
            pull_requests,
            selected_pr_number,
            pr_list_filter: PrListFilter::Open,
            pr_detail_tab: PrDetailTab::Overview,
            pr_search_query: String::new(),
            show_new_pr_form: false,
            new_pr_title: String::new(),
            new_pr_source,
            new_pr_target,
            new_pr_description: String::new(),
            new_review_comment: String::new(),
            pr_comment_file: String::new(),
            pr_comment_line: 0,
            pr_merge_strategy: MergeStrategy::Squash,
            pr_commits: Vec::new(),
            pr_files: Vec::new(),
            pr_ci_checks: Vec::new(),
            pr_details_loaded_for: None,
            pr_details_loading: false,
            pr_selected_file_idx: 0,
            pr_ai_explanation: None,
            pr_ai_error: None,
            hosting_wizard_open: false,
            hosting_wizard_step: 1,
            hosting_wizard_edit_idx: None,
            hosting_wizard_kind: HostingProviderKind::GitHub,
            hosting_wizard_host_url: HostingProviderKind::GitHub.default_host_url().to_string(),
            hosting_wizard_username: String::new(),
            hosting_wizard_token: String::new(),
            hosting_wizard_refresh_token: String::new(),
            hosting_wizard_expires_at: None,
            hosting_wizard_show_token: false,
            hosting_wizard_use_https: true,
            hosting_wizard_verified: false,
            hosting_wizard_status_msg: String::new(),
            hosting_wizard_oauth_client_id: String::new(),
            hosting_wizard_oauth_client_secret: String::new(),
        }
    }
}

impl HostingPrState {
    pub(crate) fn reset_for_repo_switch(&mut self) {
        self.pull_requests.clear();
        self.selected_pr_number = None;
        self.pr_search_query.clear();
        self.show_new_pr_form = false;
        self.new_pr_title.clear();
        self.new_pr_source.clear();
        self.new_pr_target = "main".to_string();
        self.new_pr_description.clear();
        self.new_review_comment.clear();
        self.pr_comment_file.clear();
        self.pr_comment_line = 0;
        self.pr_commits.clear();
        self.pr_files.clear();
        self.pr_ci_checks.clear();
        self.pr_details_loaded_for = None;
        self.pr_details_loading = false;
        self.pr_selected_file_idx = 0;
        self.pr_ai_explanation = None;
        self.pr_ai_error = None;
    }
}

pub(crate) struct CloneWizardState {
    pub(crate) show_clone_wizard: bool,
    pub(crate) clone_wizard_tab: CloneWizardTab,
    pub(crate) clone_url_input: String,
    pub(crate) clone_url_auth_choice: CloneUrlAuthChoice,
    pub(crate) clone_basic_username: String,
    pub(crate) clone_basic_password: String,
    pub(crate) clone_basic_show_password: bool,
    pub(crate) clone_basic_save_account: bool,
    pub(crate) clone_ssh_keys: Vec<PathBuf>,
    pub(crate) clone_ssh_selected_key: Option<PathBuf>,
    pub(crate) clone_ssh_accept_new_host_key: bool,
    pub(crate) clone_ssh_status_msg: String,
    pub(crate) clone_provider_account_idx: usize,
    pub(crate) clone_provider_repos: Vec<RemoteRepositoryItem>,
    pub(crate) clone_provider_selected_repos: HashSet<String>,
    pub(crate) clone_provider_search: String,
    pub(crate) clone_provider_vis_filter: CloneRepoVisibilityFilter,
    pub(crate) clone_provider_use_ssh: bool,
    pub(crate) clone_parent_dir: String,
    pub(crate) clone_folder_name: String,
    pub(crate) clone_folder_custom_edited: bool,
    pub(crate) clone_recurse_submodules: bool,
    pub(crate) clone_branch: String,
    pub(crate) clone_shallow: bool,
    pub(crate) clone_shallow_depth: u32,
    pub(crate) clone_status_msg: String,
    pub(crate) clone_status_is_error: Option<bool>,
}

impl Default for CloneWizardState {
    fn default() -> Self {
        let clone_parent_dir = dirs::document_dir()
            .map(|d| d.join("Projects"))
            .filter(|p| p.exists())
            .or_else(dirs::document_dir)
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir)
            .display()
            .to_string();
        Self {
            show_clone_wizard: false,
            clone_wizard_tab: CloneWizardTab::FromUrl,
            clone_url_input: String::new(),
            clone_url_auth_choice: CloneUrlAuthChoice::AutoStoredOrOAuth,
            clone_basic_username: String::new(),
            clone_basic_password: String::new(),
            clone_basic_show_password: false,
            clone_basic_save_account: true,
            clone_ssh_keys: Vec::new(),
            clone_ssh_selected_key: None,
            clone_ssh_accept_new_host_key: true,
            clone_ssh_status_msg: String::new(),
            clone_provider_account_idx: 0,
            clone_provider_repos: Vec::new(),
            clone_provider_selected_repos: HashSet::new(),
            clone_provider_search: String::new(),
            clone_provider_vis_filter: CloneRepoVisibilityFilter::All,
            clone_provider_use_ssh: false,
            clone_parent_dir,
            clone_folder_name: String::new(),
            clone_folder_custom_edited: false,
            clone_recurse_submodules: true,
            clone_branch: String::new(),
            clone_shallow: false,
            clone_shallow_depth: 1,
            clone_status_msg: String::new(),
            clone_status_is_error: None,
        }
    }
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
    pub(crate) confirm_dialog: Option<ConfirmDialogState>,
    pub(crate) file_compare: crate::modals::file_compare::FileCompareModalState,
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
            confirm_dialog: None,
            file_compare: crate::modals::file_compare::FileCompareModalState::default(),
            status_toast: initial_toast,
            toast_is_error,
        }
    }
}
