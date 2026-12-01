use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};

use cg_core::{
    CiConnectorKind, CommitSpellChecker, ExternalToolScope, FeatureFinishMode, MisspelledWord,
    WorkspaceConfig,
};
use cg_git::{AgentSession, CommitNode, LfsRepoStatus, RepositorySnapshot};
use cg_graph::{CommitGraphLayout, CommitOverlapInfo};
use cg_providers::{ExternalCiBuildStatus, JiraIssue};

use crate::worker::parity_jobs::ParityJobOutput;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum LogBranchScope {
    #[default]
    CurrentBranch,
    AllBranches,
    SelectedBranches,
}

/// Cohesive runtime UI & async-cache state for CleverGit 2.1 SmartGit Parity & Beyond features.
pub(crate) struct ParityExtensionsState {
    // Async channel for extended non-blocking operations (Clean Commits, Smart Pull, Feature Flow, LFS, Gerrit, Jira, CI, Agents, Ask-AI)
    pub(crate) job_tx: Sender<ParityJobOutput>,
    pub(crate) job_rx: Receiver<ParityJobOutput>,
    pub(crate) busy_label: Option<String>,

    // Multi-Tab Repository instant cache
    pub(crate) tab_snapshots: HashMap<PathBuf, (RepositorySnapshot, CommitGraphLayout)>,

    // Log Graph structured filters, branch visibility (`≡`), Overlap column, Drag & Drop, Clean Commits
    pub(crate) log_author_filter: String,
    pub(crate) log_path_filter: String,
    pub(crate) log_branch_scope: LogBranchScope,
    pub(crate) log_visible_branches: HashSet<String>,
    pub(crate) log_branch_menu_filter: String,
    pub(crate) log_filtered_commits: Option<Vec<CommitNode>>,
    pub(crate) log_query: crate::views::log_graph::filters::LogHistoryQueryState,
    pub(crate) log_virtual_wt_selected: bool,
    pub(crate) show_overlap_column: bool,
    pub(crate) commit_overlaps: HashMap<String, CommitOverlapInfo>,
    pub(crate) last_overlap_anchor: Option<String>,
    pub(crate) last_overlap_snapshot_gen: u64,
    pub(crate) dragging_commit_oid: Option<String>,
    pub(crate) pending_commit_drop: Option<(String, String)>,
    pub(crate) dragging_branch_name: Option<String>,
    pub(crate) pending_branch_drop: Option<(String, String)>,
    pub(crate) active_split_commit_oid: Option<String>,
    pub(crate) active_modify_commit_oid: Option<String>,

    // Non-HEAD Reword dialog (with signed-commit safeguard)
    pub(crate) reword_modal_open: bool,
    pub(crate) reword_target_oid: String,
    pub(crate) reword_draft: String,
    pub(crate) reword_target_is_signed: bool,

    // Journal auxiliary comparison branch commits
    pub(crate) journal_aux_commits: Option<Vec<CommitNode>>,

    // Commit message Spell Checker cache
    pub(crate) spell_checker: CommitSpellChecker,
    pub(crate) last_spell_gui_lang: cg_core::AppLanguage,
    pub(crate) last_spell_config: cg_core::SpellCheckConfig,
    pub(crate) last_spell_text: String,
    pub(crate) misspelled_words: Vec<MisspelledWord>,

    // Feature Flow modal
    pub(crate) feature_flow_open: bool,
    pub(crate) ff_selected_trunk: String,
    pub(crate) ff_new_feature_name: String,
    pub(crate) ff_finish_mode: FeatureFinishMode,
    pub(crate) ff_trunks_edit_buf: String,

    // Git LFS Manager modal
    pub(crate) lfs_modal_open: bool,
    pub(crate) lfs_track_pattern_buf: String,
    pub(crate) lfs_lock_path_buf: String,
    pub(crate) lfs_remote_status: Option<LfsRepoStatus>,

    // Push to Gerrit modal
    pub(crate) gerrit_modal_open: bool,
    pub(crate) gerrit_remote: String,
    pub(crate) gerrit_target_branch: String,
    pub(crate) gerrit_topic: String,
    pub(crate) gerrit_reviewers: String,
    pub(crate) gerrit_wip: bool,

    // Jira issue picker & post-push resolve prompt
    pub(crate) jira_picker_open: bool,
    pub(crate) jira_issues: Vec<JiraIssue>,
    pub(crate) jira_loading: bool,
    pub(crate) jira_error: Option<String>,
    pub(crate) jira_resolve_candidates: Vec<String>,
    pub(crate) jira_resolve_modal_open: bool,

    // Standalone CI (Jenkins / TeamCity)
    pub(crate) external_ci_builds: Vec<ExternalCiBuildStatus>,
    pub(crate) external_ci_loading: bool,
    pub(crate) external_ci_errors: Vec<String>,

    // Coding Agents Worktree Orchestrator
    pub(crate) agents_modal_open: bool,
    pub(crate) agent_sessions: Vec<AgentSession>,
    pub(crate) agent_task_name: String,
    pub(crate) agent_prompt: String,
    pub(crate) agent_base_ref: String,
    pub(crate) agent_selected_slug: Option<String>,
    pub(crate) agent_output_log: String,
    pub(crate) agent_running: bool,

    // Custom Ask-AI & Explain-Commit Markdown modal output + Stash AI summary state
    pub(crate) custom_ai_result_open: bool,
    pub(crate) custom_ai_result_title: String,
    pub(crate) custom_ai_result_body: String,
    pub(crate) custom_ai_result_raw_mode: bool,
    pub(crate) custom_ai_result_allow_commit_use: bool,
    pub(crate) stash_ai_loading: bool,

    // Preferences draft inputs for Tools, Bugtraq, CI Connectors, AI Prompt Templates
    pub(crate) new_bugtraq_name: String,
    pub(crate) new_bugtraq_pattern: String,
    pub(crate) new_bugtraq_url: String,
    pub(crate) new_ext_tool_name: String,
    pub(crate) new_ext_tool_scope: ExternalToolScope,
    pub(crate) new_ext_tool_prog: String,
    pub(crate) new_ext_tool_args: String,
    pub(crate) new_ext_tool_confirm: bool,
    pub(crate) new_ci_name: String,
    pub(crate) new_ci_kind: CiConnectorKind,
    pub(crate) new_ci_url: String,
    pub(crate) new_ci_user: String,
    pub(crate) new_ci_token: String,
    pub(crate) new_ci_job: String,
    pub(crate) new_ai_tpl_name: String,
    pub(crate) new_ai_tpl_prompt: String,
    pub(crate) ext_diff_prog_buf: String,
    pub(crate) ext_diff_args_buf: String,
    pub(crate) ext_merge_prog_buf: String,
    pub(crate) ext_merge_args_buf: String,
}

impl ParityExtensionsState {
    pub(crate) fn from_config(cfg: &WorkspaceConfig) -> Self {
        let (job_tx, job_rx) = mpsc::channel();
        let ff_selected_trunk = cfg
            .feature_flow
            .trunk_branches
            .first()
            .cloned()
            .unwrap_or_else(|| "main".to_string());
        let ff_trunks_edit_buf = cfg.feature_flow.trunk_branches.join(", ");
        let (ext_diff_prog_buf, ext_diff_args_buf) = cfg
            .external_diff_tool
            .as_ref()
            .map(|t| (t.program.clone(), t.args_template.clone()))
            .unwrap_or_else(|| (String::new(), "${LOCAL} ${REMOTE}".to_string()));
        let (ext_merge_prog_buf, ext_merge_args_buf) = cfg
            .external_merge_tool
            .as_ref()
            .map(|t| (t.program.clone(), t.args_template.clone()))
            .unwrap_or_else(|| (String::new(), "${LOCAL} ${REMOTE} ${BASE} ${MERGED}".to_string()));

        Self {
            job_tx,
            job_rx,
            busy_label: None,
            tab_snapshots: HashMap::new(),
            log_author_filter: String::new(),
            log_path_filter: String::new(),
            log_branch_scope: LogBranchScope::CurrentBranch,
            log_visible_branches: HashSet::new(),
            log_branch_menu_filter: String::new(),
            log_filtered_commits: None,
            log_query: Default::default(),
            log_virtual_wt_selected: false,
            show_overlap_column: true,
            commit_overlaps: HashMap::new(),
            last_overlap_anchor: None,
            last_overlap_snapshot_gen: 0,
            dragging_commit_oid: None,
            pending_commit_drop: None,
            dragging_branch_name: None,
            pending_branch_drop: None,
            active_split_commit_oid: None,
            active_modify_commit_oid: None,
            reword_modal_open: false,
            reword_target_oid: String::new(),
            reword_draft: String::new(),
            reword_target_is_signed: false,
            journal_aux_commits: None,
            spell_checker: CommitSpellChecker::from_config_for_language(
                &cfg.spell_check,
                cfg.language.resolve(),
            ),
            last_spell_gui_lang: cfg.language.resolve(),
            last_spell_config: cfg.spell_check.clone(),
            last_spell_text: String::new(),
            misspelled_words: Vec::new(),
            feature_flow_open: false,
            ff_selected_trunk,
            ff_new_feature_name: String::new(),
            ff_finish_mode: cfg.feature_flow.default_finish_mode,
            ff_trunks_edit_buf,
            lfs_modal_open: false,
            lfs_track_pattern_buf: "*.psd".to_string(),
            lfs_lock_path_buf: String::new(),
            lfs_remote_status: None,
            gerrit_modal_open: false,
            gerrit_remote: "origin".to_string(),
            gerrit_target_branch: "main".to_string(),
            gerrit_topic: String::new(),
            gerrit_reviewers: String::new(),
            gerrit_wip: false,
            jira_picker_open: false,
            jira_issues: Vec::new(),
            jira_loading: false,
            jira_error: None,
            jira_resolve_candidates: Vec::new(),
            jira_resolve_modal_open: false,
            external_ci_builds: Vec::new(),
            external_ci_loading: false,
            external_ci_errors: Vec::new(),
            agents_modal_open: false,
            agent_sessions: Vec::new(),
            agent_task_name: String::new(),
            agent_prompt: String::new(),
            agent_base_ref: "HEAD".to_string(),
            agent_selected_slug: None,
            agent_output_log: String::new(),
            agent_running: false,
            custom_ai_result_open: false,
            custom_ai_result_title: String::new(),
            custom_ai_result_body: String::new(),
            custom_ai_result_raw_mode: false,
            custom_ai_result_allow_commit_use: false,
            stash_ai_loading: false,
            new_bugtraq_name: "Jira".to_string(),
            new_bugtraq_pattern: r"([A-Z]+-\d+)".to_string(),
            new_bugtraq_url: "https://jira.example.com/browse/%BUGID%".to_string(),
            new_ext_tool_name: String::new(),
            new_ext_tool_scope: ExternalToolScope::Commit,
            new_ext_tool_prog: String::new(),
            new_ext_tool_args: "${SHA}".to_string(),
            new_ext_tool_confirm: true,
            new_ci_name: "Jenkins".to_string(),
            new_ci_kind: CiConnectorKind::Jenkins,
            new_ci_url: String::new(),
            new_ci_user: String::new(),
            new_ci_token: String::new(),
            new_ci_job: String::new(),
            new_ai_tpl_name: String::new(),
            new_ai_tpl_prompt: String::new(),
            ext_diff_prog_buf,
            ext_diff_args_buf,
            ext_merge_prog_buf,
            ext_merge_args_buf,
        }
    }

    pub(crate) fn reset_for_repo_switch(&mut self) {
        self.log_filtered_commits = None;
        self.log_query.reset_for_repo_switch();
        self.log_branch_scope = LogBranchScope::CurrentBranch;
        self.log_visible_branches.clear();
        self.log_branch_menu_filter.clear();
        self.log_virtual_wt_selected = false;
        self.commit_overlaps.clear();
        self.last_overlap_anchor = None;
        self.last_overlap_snapshot_gen = 0;
        self.dragging_commit_oid = None;
        self.pending_commit_drop = None;
        self.dragging_branch_name = None;
        self.pending_branch_drop = None;
        self.active_split_commit_oid = None;
        self.active_modify_commit_oid = None;
        self.reword_modal_open = false;
        self.reword_target_oid.clear();
        self.reword_draft.clear();
        self.reword_target_is_signed = false;
        self.feature_flow_open = false;
        self.lfs_modal_open = false;
        self.gerrit_modal_open = false;
        self.jira_picker_open = false;
        self.jira_resolve_modal_open = false;
        self.jira_resolve_candidates.clear();
        self.agents_modal_open = false;
        self.journal_aux_commits = None;
        self.lfs_remote_status = None;
        self.agent_sessions.clear();
    }

    pub(crate) fn refresh_spell_checker(
        &mut self,
        cfg: &cg_core::SpellCheckConfig,
        gui_lang: cg_core::AppLanguage,
    ) {
        self.spell_checker = CommitSpellChecker::from_config_for_language(cfg, gui_lang);
        self.last_spell_gui_lang = gui_lang;
        self.last_spell_config = cfg.clone();
        self.last_spell_text.clear();
        self.misspelled_words.clear();
    }

    pub(crate) fn ensure_spell_checked(
        &mut self,
        text: &str,
        cfg: &cg_core::SpellCheckConfig,
        gui_lang: cg_core::AppLanguage,
    ) {
        if self.last_spell_gui_lang != gui_lang || self.last_spell_config != *cfg {
            self.refresh_spell_checker(cfg, gui_lang);
        }
        if !cfg.enabled || !self.spell_checker.is_active() {
            self.misspelled_words.clear();
            self.last_spell_text.clear();
            return;
        }
        if self.last_spell_text != text {
            self.last_spell_text = text.to_string();
            self.misspelled_words = self.spell_checker.check_text(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cg_core::{AppLanguage, LanguagePreference, SpellCheckLanguageMode};

    #[test]
    fn spell_checker_rebuilds_on_gui_lang_and_disables_for_japanese_or_disabled_mode() {
        let mut cfg = WorkspaceConfig {
            language: LanguagePreference::Italian,
            ..WorkspaceConfig::default()
        };
        let mut parity = ParityExtensionsState::from_config(&cfg);
        assert!(parity.spell_checker.is_active());
        assert_eq!(
            parity.spell_checker.effective_language(),
            Some(AppLanguage::Italian)
        );
        parity.ensure_spell_checked("correzione bug modulo", &cfg.spell_check, AppLanguage::Italian);
        assert!(parity.misspelled_words.is_empty());

        // Switching to Japanese auto-disables cleanly with zero false positives
        parity.ensure_spell_checked("修正: ログイン処理 typo", &cfg.spell_check, AppLanguage::Japanese);
        assert!(parity.spell_checker.is_auto_disabled_for_language());
        assert!(!parity.spell_checker.is_active());
        assert!(parity.misspelled_words.is_empty());

        // Specific(English) overrides Japanese GUI language
        cfg.spell_check.language_mode = SpellCheckLanguageMode::Specific(AppLanguage::English);
        parity.ensure_spell_checked("Fix comit mesage", &cfg.spell_check, AppLanguage::Japanese);
        assert!(parity.spell_checker.is_active());
        assert_eq!(
            parity.spell_checker.effective_language(),
            Some(AppLanguage::English)
        );
        assert!(parity.misspelled_words.iter().any(|m| m.word == "comit"));

        // Disabled mode clears misspelled words
        cfg.spell_check.language_mode = SpellCheckLanguageMode::Disabled;
        parity.ensure_spell_checked("Fix comit mesage", &cfg.spell_check, AppLanguage::English);
        assert!(!parity.spell_checker.is_active());
        assert!(parity.misspelled_words.is_empty());
    }
}
