use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cg_core::{PersistedDiffStyle, WorkspaceConfig};
use cg_diff::{BlameLineEntry, DeepGitOriginStep, FileDiffDocument, SideBySideRow};
use cg_git::CommitFileDelta;

use super::DiffViewStyle;
use super::caches::DiffPairMeta;
use crate::widgets::diff_search::DiffSearchState;

pub(crate) type AgyModelsFetchResult =
    (bool, Result<Vec<cg_providers::AgyModelEntry>, String>);
pub(crate) type CommitErgonomicsLoadResult = (PathBuf, Option<String>, Vec<(String, String)>);

pub(crate) struct SelectionState {
    // Working Tree Selection & Diff State
    pub(crate) selected_file_path: Option<String>,
    pub(crate) selected_file_staged: bool,
    pub(crate) selected_file_paths: BTreeSet<String>,
    pub(crate) selected_file_anchor: Option<(bool, String)>,
    pub(crate) files_focus_staged: Option<bool>,
    pub(crate) wt_file_sort: super::caches_filters::FileSortSpec,
    pub(crate) staged_file_sort: super::caches_filters::FileSortSpec,
    pub(crate) current_diff: Option<FileDiffDocument>,
    pub(crate) current_diff_meta: Option<DiffPairMeta>,
    pub(crate) cached_sbs_rows: Arc<Vec<SideBySideRow>>,
    pub(crate) diff_style: DiffViewStyle,
    pub(crate) diff_compact: bool,
    pub(crate) diff_ignore_ws: bool,
    pub(crate) expanded_diff_blocks: HashSet<usize>,
    pub(crate) diff_h_scroll_x: f32,
    pub(crate) max_sbs_code_width: f32,
    pub(crate) diff_search: DiffSearchState,

    // Commit & AI Composer State
    pub(crate) commit_message: String,
    pub(crate) repo_commit_drafts: HashMap<PathBuf, String>,
    pub(crate) commit_amend: bool,
    pub(crate) commit_signoff: bool,
    pub(crate) commit_allow_empty: bool,
    pub(crate) commit_no_verify: bool,
    pub(crate) commit_template_repo: Option<PathBuf>,
    pub(crate) commit_template_text: Option<String>,
    pub(crate) commit_ergonomics_loading: bool,
    pub(crate) commit_ergonomics_loaded_repo: Option<PathBuf>,
    pub(crate) repo_contributors: Vec<(String, String)>,
    pub(crate) co_author_custom_name: String,
    pub(crate) co_author_custom_email: String,
    pub(crate) commit_ergonomics_rx:
        Option<std::sync::mpsc::Receiver<CommitErgonomicsLoadResult>>,
    pub(crate) ai_compose_error: Option<String>,
    pub(crate) ai_diff_explanation: Option<(String, String)>,
    pub(crate) ai_diff_error: Option<String>,
    pub(crate) ai_test_feedback: Option<(bool, String)>,
    pub(crate) agy_models: Vec<cg_providers::AgyModelEntry>,
    pub(crate) agy_models_loading: bool,
    pub(crate) agy_models_error: Option<String>,
    pub(crate) agy_models_rx: Option<std::sync::mpsc::Receiver<AgyModelsFetchResult>>,

    // Log / Graph & Commit Inspector State
    pub(crate) log_search_query: String,
    pub(crate) commit_graph_focused: bool,
    pub(crate) journal_focused: bool,
    pub(crate) commit_files_focused: bool,
    pub(crate) deepgit_blame_focused: bool,
    pub(crate) log_split_ratio: f32,
    pub(crate) log_scroll_to_selected: bool,
    pub(crate) commit_details_loading: bool,
    pub(crate) selected_commit_from_deepgit: bool,
    pub(crate) log_max_commits: usize,
    pub(crate) selected_commit_oid: Option<String>,
    pub(crate) selected_commit_body: String,
    pub(crate) selected_commit_files: Vec<CommitFileDelta>,
    pub(crate) selected_commit_file_path: Option<String>,
    pub(crate) selected_commit_file_diff: Option<FileDiffDocument>,
    pub(crate) selected_commit_file_meta: Option<DiffPairMeta>,
    pub(crate) commit_diff_search: DiffSearchState,

    // Index Editor Buffers
    pub(crate) index_editor_path: Option<String>,
    pub(crate) index_editor_staged_buf: String,
    pub(crate) index_editor_worktree_buf: String,

    // DeepGit & Annotate State
    pub(crate) deepgit_investigate_mode: bool,
    pub(crate) deepgit_split_ratio: f32,
    pub(crate) deepgit_file_path: String,
    pub(crate) deepgit_start_line: usize,
    pub(crate) deepgit_end_line: usize,
    pub(crate) deepgit_anchor_line: Option<usize>,
    pub(crate) blame_entries: Vec<BlameLineEntry>,
    pub(crate) origin_steps: Vec<DeepGitOriginStep>,
    pub(crate) blame_search: DiffSearchState,
}

impl Default for SelectionState {
    fn default() -> Self {
        Self {
            selected_file_path: None,
            selected_file_staged: false,
            selected_file_paths: BTreeSet::new(),
            selected_file_anchor: None,
            files_focus_staged: None,
            wt_file_sort: super::caches_filters::FileSortSpec::default(),
            staged_file_sort: super::caches_filters::FileSortSpec::default(),
            current_diff: None,
            current_diff_meta: None,
            cached_sbs_rows: Arc::new(Vec::new()),
            diff_style: DiffViewStyle::SideBySide,
            diff_compact: true,
            diff_ignore_ws: false,
            expanded_diff_blocks: HashSet::new(),
            diff_h_scroll_x: 0.0,
            max_sbs_code_width: 0.0,
            diff_search: DiffSearchState::default(),
            commit_message: String::new(),
            repo_commit_drafts: HashMap::new(),
            commit_amend: false,
            commit_signoff: false,
            commit_allow_empty: false,
            commit_no_verify: false,
            commit_template_repo: None,
            commit_template_text: None,
            commit_ergonomics_loading: false,
            commit_ergonomics_loaded_repo: None,
            repo_contributors: Vec::new(),
            co_author_custom_name: String::new(),
            co_author_custom_email: String::new(),
            commit_ergonomics_rx: None,
            ai_compose_error: None,
            ai_diff_explanation: None,
            ai_diff_error: None,
            ai_test_feedback: None,
            agy_models: Vec::new(),
            agy_models_loading: false,
            agy_models_error: None,
            agy_models_rx: None,
            log_search_query: String::new(),
            commit_graph_focused: false,
            journal_focused: false,
            commit_files_focused: false,
            deepgit_blame_focused: false,
            log_split_ratio: 0.48,
            log_scroll_to_selected: false,
            commit_details_loading: false,
            selected_commit_from_deepgit: false,
            log_max_commits: 300,
            selected_commit_oid: None,
            selected_commit_body: String::new(),
            selected_commit_files: Vec::new(),
            selected_commit_file_path: None,
            selected_commit_file_diff: None,
            selected_commit_file_meta: None,
            commit_diff_search: DiffSearchState::default(),
            index_editor_path: None,
            index_editor_staged_buf: String::new(),
            index_editor_worktree_buf: String::new(),
            deepgit_investigate_mode: false,
            deepgit_split_ratio: 0.46,
            deepgit_file_path: String::new(),
            deepgit_start_line: 1,
            deepgit_end_line: 14,
            deepgit_anchor_line: None,
            blame_entries: Vec::new(),
            origin_steps: Vec::new(),
            blame_search: DiffSearchState::default(),
        }
    }
}

impl SelectionState {
    pub(crate) fn from_config(cfg: &WorkspaceConfig) -> Self {
        let diff_style = match cfg.diff.diff_style {
            PersistedDiffStyle::Unified => DiffViewStyle::Unified,
            PersistedDiffStyle::SideBySide => DiffViewStyle::SideBySide,
        };
        Self {
            diff_style,
            diff_compact: cfg.diff.diff_compact,
            diff_ignore_ws: cfg.diff.diff_ignore_ws,
            deepgit_investigate_mode: cfg.diff.deepgit_investigate_mode,
            deepgit_split_ratio: cfg.layout.deepgit_split_ratio.clamp(0.15, 0.85),
            ..Self::default()
        }
    }

    pub(crate) fn sync_to_config(&self, cfg: &mut WorkspaceConfig) {
        cfg.diff.diff_style = match self.diff_style {
            DiffViewStyle::Unified => PersistedDiffStyle::Unified,
            DiffViewStyle::SideBySide => PersistedDiffStyle::SideBySide,
        };
        cfg.diff.diff_compact = self.diff_compact;
        cfg.diff.diff_ignore_ws = self.diff_ignore_ws;
        cfg.diff.deepgit_investigate_mode = self.deepgit_investigate_mode;
        cfg.layout.deepgit_split_ratio = self.deepgit_split_ratio.clamp(0.15, 0.85);
    }

    pub(crate) fn clear_selected_diff(&mut self) {
        self.selected_file_path = None;
        self.selected_file_anchor = None;
        self.files_focus_staged = None;
        self.current_diff = None;
        self.current_diff_meta = None;
        self.cached_sbs_rows = Arc::new(Vec::new());
        self.diff_h_scroll_x = 0.0;
        self.max_sbs_code_width = 0.0;
        self.ai_diff_explanation = None;
        self.ai_diff_error = None;
    }

    pub(crate) fn save_commit_draft(&mut self, repo: &Path) {
        let key = repo.canonicalize().unwrap_or_else(|_| repo.to_path_buf());
        if self.commit_message.is_empty() {
            self.repo_commit_drafts.remove(&key);
            self.repo_commit_drafts.remove(repo);
        } else {
            self.repo_commit_drafts
                .insert(key, self.commit_message.clone());
        }
    }

    pub(crate) fn restore_commit_draft(&mut self, repo: &Path) {
        let key = repo.canonicalize().unwrap_or_else(|_| repo.to_path_buf());
        self.commit_message = self
            .repo_commit_drafts
            .get(&key)
            .or_else(|| self.repo_commit_drafts.get(repo))
            .cloned()
            .unwrap_or_default();
    }

    pub(crate) fn reset_for_repo_switch(&mut self) {
        self.clear_selected_diff();
        self.selected_file_paths.clear();
        self.diff_search.close();
        self.commit_message.clear();
        self.commit_amend = false;
        self.commit_signoff = false;
        self.commit_allow_empty = false;
        self.commit_no_verify = false;
        self.commit_template_repo = None;
        self.commit_template_text = None;
        self.commit_ergonomics_loading = false;
        self.commit_ergonomics_loaded_repo = None;
        self.repo_contributors.clear();
        self.co_author_custom_name.clear();
        self.co_author_custom_email.clear();
        self.commit_ergonomics_rx = None;
        self.ai_compose_error = None;
        self.commit_graph_focused = false;
        self.journal_focused = false;
        self.commit_files_focused = false;
        self.deepgit_blame_focused = false;
        self.log_scroll_to_selected = false;
        self.commit_details_loading = false;
        self.selected_commit_from_deepgit = false;
        self.log_max_commits = 300;
        self.selected_commit_oid = None;
        self.selected_commit_body.clear();
        self.selected_commit_files.clear();
        self.selected_commit_file_path = None;
        self.selected_commit_file_diff = None;
        self.selected_commit_file_meta = None;
        self.commit_diff_search.close();
        self.index_editor_path = None;
        self.index_editor_staged_buf.clear();
        self.index_editor_worktree_buf.clear();
        self.deepgit_anchor_line = None;
        self.blame_entries.clear();
        self.origin_steps.clear();
        self.blame_search.close();
    }

    pub(crate) fn compute_max_sbs_code_width(rows: &[SideBySideRow]) -> f32 {
        let max_chars = rows
            .iter()
            .filter_map(|r| match r {
                SideBySideRow::LinePair { left, right, .. } => {
                    let lc = left.as_ref().map_or(0, |c| c.text.chars().count());
                    let rc = right.as_ref().map_or(0, |c| c.text.chars().count());
                    Some(lc.max(rc))
                }
                SideBySideRow::HiddenContext { .. } => None,
            })
            .max()
            .unwrap_or(0);
        (max_chars as f32) * 7.6 + 48.0
    }

    pub(crate) fn rebuild_sbs_cache(&mut self) {
        if let Some(ref doc) = self.current_diff {
            let rows = doc.build_side_by_side_rows(&self.expanded_diff_blocks, self.diff_compact);
            self.max_sbs_code_width = Self::compute_max_sbs_code_width(&rows);
            self.cached_sbs_rows = Arc::new(rows);
        } else {
            self.max_sbs_code_width = 0.0;
            self.cached_sbs_rows = Arc::new(Vec::new());
        }
    }
}
