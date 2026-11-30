use std::collections::HashSet;
use std::path::PathBuf;

use cg_core::HostingProviderKind;
#[cfg(feature = "demo")]
use cg_providers::HostingIntegration;
use cg_providers::{
    CiCheckRun, InlineReviewDraft, MergeStrategy, PrChangedFile, PrCommitItem, PrReviewEvent,
    PullRequestItem, RemoteRepositoryItem,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InlineCommentComposer {
    pub(crate) file_path: String,
    pub(crate) line: usize,
    pub(crate) side: String,
    pub(crate) body: String,
}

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
    pub(crate) pr_inline_drafts: Vec<InlineReviewDraft>,
    pub(crate) pr_inline_composer: Option<InlineCommentComposer>,
    pub(crate) pr_inline_scroll_to_composer: bool,
    pub(crate) pr_review_event: PrReviewEvent,
    pub(crate) pr_review_summary: String,
    pub(crate) pr_reply_target_id: Option<String>,
    pub(crate) pr_reply_draft: String,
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
            pr_inline_drafts: Vec::new(),
            pr_inline_composer: None,
            pr_inline_scroll_to_composer: false,
            pr_review_event: PrReviewEvent::Comment,
            pr_review_summary: String::new(),
            pr_reply_target_id: None,
            pr_reply_draft: String::new(),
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
    pub(crate) fn clear_inline_review_state(&mut self) {
        self.pr_inline_drafts.clear();
        self.pr_inline_composer = None;
        self.pr_inline_scroll_to_composer = false;
        self.pr_review_event = PrReviewEvent::Comment;
        self.pr_review_summary.clear();
        self.pr_reply_target_id = None;
        self.pr_reply_draft.clear();
    }

    pub(crate) fn select_pr(&mut self, pr_number: u64) {
        if self.selected_pr_number != Some(pr_number) {
            self.selected_pr_number = Some(pr_number);
            self.pr_details_loaded_for = None;
            self.pr_details_loading = false;
            self.pr_commits.clear();
            self.pr_files.clear();
            self.pr_ci_checks.clear();
            self.pr_selected_file_idx = 0;
            self.pr_ai_explanation = None;
            self.pr_ai_error = None;
            self.new_review_comment.clear();
            self.pr_comment_file.clear();
            self.pr_comment_line = 0;
            self.clear_inline_review_state();
        }
    }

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
        self.clear_inline_review_state();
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
    pub(crate) clone_partial_blobless: bool,
    pub(crate) clone_sparse_cone: bool,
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
            clone_partial_blobless: false,
            clone_sparse_cone: false,
            clone_status_msg: String::new(),
            clone_status_is_error: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_pr_clears_inline_review_and_stale_details_only_on_change() {
        let mut st = HostingPrState {
            selected_pr_number: Some(10),
            pr_details_loaded_for: Some(10),
            pr_selected_file_idx: 2,
            pr_ai_explanation: Some("summary".to_string()),
            pr_ai_error: Some("err".to_string()),
            new_review_comment: "old body".to_string(),
            pr_comment_file: "src/lib.rs".to_string(),
            pr_comment_line: 5,
            pr_inline_scroll_to_composer: true,
            pr_review_event: PrReviewEvent::Approve,
            pr_review_summary: "LGTM".to_string(),
            pr_reply_target_id: Some("t1".to_string()),
            pr_reply_draft: "thanks".to_string(),
            ..Default::default()
        };
        st.pr_commits.push(PrCommitItem {
            sha: "abc123456789".to_string(),
            short_sha: "abc1234".to_string(),
            message: "feat".to_string(),
            author: "dev".to_string(),
            date: "2026-01-01".to_string(),
        });
        st.pr_files.push(PrChangedFile {
            filename: "src/lib.rs".to_string(),
            status: "modified".to_string(),
            additions: 2,
            deletions: 1,
            patch: String::new(),
        });
        st.pr_ci_checks.push(CiCheckRun {
            name: "build".to_string(),
            status: cg_providers::CiCheckStatus::Success,
            conclusion: "success".to_string(),
            details_url: String::new(),
        });
        st.pr_inline_drafts.push(InlineReviewDraft {
            file_path: "src/lib.rs".to_string(),
            line: 5,
            side: "RIGHT".to_string(),
            body: "nit".to_string(),
        });
        st.pr_inline_composer = Some(InlineCommentComposer {
            file_path: "src/lib.rs".to_string(),
            line: 5,
            side: "RIGHT".to_string(),
            body: "draft".to_string(),
        });

        // Selecting the same PR preserves everything.
        st.select_pr(10);
        assert_eq!(st.selected_pr_number, Some(10));
        assert_eq!(st.pr_details_loaded_for, Some(10));
        assert_eq!(st.pr_inline_drafts.len(), 1);
        assert!(st.pr_inline_composer.is_some());
        assert!(st.pr_inline_scroll_to_composer);
        assert_eq!(st.pr_review_event, PrReviewEvent::Approve);
        assert_eq!(st.pr_review_summary, "LGTM");
        assert_eq!(st.pr_reply_target_id.as_deref(), Some("t1"));
        assert_eq!(st.pr_reply_draft, "thanks");
        assert_eq!(st.pr_files.len(), 1);

        // Selecting a different PR clears stale details and inline review state.
        st.select_pr(20);
        assert_eq!(st.selected_pr_number, Some(20));
        assert!(st.pr_details_loaded_for.is_none());
        assert!(!st.pr_details_loading);
        assert!(st.pr_commits.is_empty());
        assert!(st.pr_files.is_empty());
        assert!(st.pr_ci_checks.is_empty());
        assert_eq!(st.pr_selected_file_idx, 0);
        assert!(st.pr_ai_explanation.is_none());
        assert!(st.pr_ai_error.is_none());
        assert!(st.new_review_comment.is_empty());
        assert!(st.pr_comment_file.is_empty());
        assert_eq!(st.pr_comment_line, 0);
        assert!(st.pr_inline_drafts.is_empty());
        assert!(st.pr_inline_composer.is_none());
        assert!(!st.pr_inline_scroll_to_composer);
        assert_eq!(st.pr_review_event, PrReviewEvent::Comment);
        assert!(st.pr_review_summary.is_empty());
        assert!(st.pr_reply_target_id.is_none());
        assert!(st.pr_reply_draft.is_empty());
    }
}
