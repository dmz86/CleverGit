pub mod ci_connectors;
pub use ci_connectors::*;
mod hosting;
mod http;
pub use http::HttpStatusError;
pub mod jira;
pub use jira::*;
mod oauth;
mod url_parse;

use std::fmt;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::Result;
pub use cg_core::{AiProviderKind, AiSettings, HostingAccount, HostingProviderKind};
use cg_diff::{
    ConflictChoice, ConflictRegion, DiffLineKind, FileDiffDocument, MergeSegment,
    ThreeWayMergeDocument,
};
use cg_git::FileStatusEntry;
use serde::{Deserialize, Serialize};

#[cfg(test)]
pub(crate) use oauth::OAuthCallbackAction;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostingVerifyResult {
    pub verified: bool,
    pub username: String,
    pub display_name: String,
    pub scopes_or_info: String,
    pub summary_message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PullRequestState {
    Open,
    Merged,
    Draft,
    Closed,
}

impl PullRequestState {
    pub fn badge(&self) -> &'static str {
        match self {
            Self::Open => "OPEN",
            Self::Merged => "MERGED",
            Self::Draft => "DRAFT",
            Self::Closed => "CLOSED",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CiCheckStatus {
    Success,
    Running,
    Warning,
    Failed,
}

impl CiCheckStatus {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Success => "Checks Passed",
            Self::Running => "In Progress",
            Self::Warning => "Warnings",
            Self::Failed => "Checks Failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewComment {
    #[serde(default)]
    pub id: Option<u64>,
    #[serde(default)]
    pub thread_id: Option<String>,
    #[serde(default)]
    pub in_reply_to: Option<u64>,
    #[serde(default)]
    pub side: Option<String>,
    pub author: String,
    pub file_path: String,
    pub line: usize,
    pub body: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrReviewEvent {
    Approve,
    RequestChanges,
    Comment,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InlineReviewDraft {
    pub file_path: String,
    pub line: usize,
    pub side: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PullRequestItem {
    pub number: u64,
    pub title: String,
    pub author: String,
    pub source_branch: String,
    pub target_branch: String,
    pub state: PullRequestState,
    pub ci_status: CiCheckStatus,
    pub updated_at: String,
    pub description: String,
    pub comments: Vec<ReviewComment>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MergeStrategy {
    Merge,
    #[default]
    Squash,
    Rebase,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrCommitItem {
    pub sha: String,
    pub short_sha: String,
    pub message: String,
    pub author: String,
    pub date: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrChangedFile {
    pub filename: String,
    pub status: String,
    pub additions: usize,
    pub deletions: usize,
    pub patch: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiCheckRun {
    pub name: String,
    pub status: CiCheckStatus,
    pub conclusion: String,
    pub details_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteIssueItem {
    pub number: u64,
    pub title: String,
    pub state: String,
    pub author: String,
    pub body: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuthTokenBundle {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: Option<i64>,
    pub scopes: String,
}

/// Repository metadata returned by a configured Hosting Provider (`GitHub`, `GitLab`, `Bitbucket`, `Codeberg`, `Gitea / Forgejo`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteRepositoryItem {
    pub provider_kind: HostingProviderKind,
    pub full_name: String,
    pub name: String,
    pub owner: String,
    pub description: String,
    pub private: bool,
    pub fork: bool,
    pub default_branch: String,
    pub language: String,
    pub updated_at: String,
    pub clone_url_https: String,
    pub clone_url_ssh: String,
}

pub struct HostingIntegration;

impl HostingIntegration {
    pub fn detect_from_remote_url(url: &str) -> (HostingProviderKind, String) {
        url_parse::detect_from_remote_url(url)
    }

    pub fn detect_host_url_from_remote(url: &str) -> Option<String> {
        url_parse::detect_host_url_from_remote(url)
    }

    pub fn is_ssh_url(url: &str) -> bool {
        url_parse::is_ssh_url(url)
    }

    pub fn extract_repo_name_from_url(url: &str) -> String {
        url_parse::extract_repo_name_from_url(url)
    }

    pub fn convert_url_https_ssh(url: &str, to_ssh: bool) -> String {
        url_parse::convert_url_https_ssh(url, to_ssh)
    }

    pub fn find_matching_account<'a>(
        url: &str,
        accounts: &'a [HostingAccount],
    ) -> Option<(usize, &'a HostingAccount)> {
        url_parse::find_matching_account(url, accounts)
    }

    pub fn validate_browser_url(url: &str) -> Result<&str> {
        url_parse::validate_browser_url(url)
    }

    pub fn open_url_in_browser(url: &str) -> Result<()> {
        url_parse::open_url_in_browser(url)
    }

    pub fn try_detect_cli_or_env_token(
        kind: HostingProviderKind,
        host_url: &str,
    ) -> Option<(String, String)> {
        hosting::try_detect_cli_or_env_token(kind, host_url)
    }

    pub fn verify_account_connection(account: &HostingAccount) -> Result<HostingVerifyResult> {
        hosting::verify_account_connection(account)
    }

    pub fn verify_or_refresh_account(
        account: &mut HostingAccount,
    ) -> Result<(HostingVerifyResult, bool)> {
        oauth::verify_or_refresh_account(account)
    }

    pub fn is_unauthorized_error(err: &anyhow::Error) -> bool {
        oauth::is_unauthorized_error(err)
    }

    pub fn is_git_auth_error(err_msg: &str) -> bool {
        oauth::is_git_auth_error(err_msg)
    }

    pub fn base64url_encode_no_pad(input: &[u8]) -> String {
        http::base64url_encode_no_pad(input)
    }

    pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
        http::sha256_bytes(data)
    }

    pub fn try_generate_pkce_pair() -> Result<(String, String)> {
        oauth::try_generate_pkce_pair()
    }

    pub fn generate_pkce_pair() -> (String, String) {
        oauth::generate_pkce_pair()
    }

    pub fn generate_oauth_state() -> Result<String> {
        oauth::generate_oauth_state()
    }

    pub fn run_oauth_browser_flow_with_tokens(
        kind: HostingProviderKind,
        host_url: &str,
        custom_client_id: &str,
        custom_client_secret: &str,
    ) -> Result<(OAuthTokenBundle, HostingVerifyResult)> {
        oauth::run_oauth_browser_flow_with_tokens(
            kind,
            host_url,
            custom_client_id,
            custom_client_secret,
        )
    }

    pub fn run_oauth_browser_flow_with_tokens_cancel(
        kind: HostingProviderKind,
        host_url: &str,
        custom_client_id: &str,
        custom_client_secret: &str,
        cancel: &AtomicBool,
    ) -> Result<(OAuthTokenBundle, HostingVerifyResult)> {
        oauth::run_oauth_browser_flow_with_tokens_cancel(
            kind,
            host_url,
            custom_client_id,
            custom_client_secret,
            Some(cancel),
        )
    }

    pub fn run_oauth_browser_flow(
        kind: HostingProviderKind,
        host_url: &str,
        custom_client_id: &str,
        custom_client_secret: &str,
    ) -> Result<(String, HostingVerifyResult)> {
        oauth::run_oauth_browser_flow(kind, host_url, custom_client_id, custom_client_secret)
    }

    pub fn refresh_oauth_token(
        account: &mut HostingAccount,
        client_id: &str,
        client_secret: &str,
    ) -> Result<String> {
        oauth::refresh_oauth_token(account, client_id, client_secret)
    }

    pub fn check_or_refresh_token(account: &mut HostingAccount) -> Result<bool> {
        oauth::check_or_refresh_token(account)
    }

    pub fn build_oauth_callback_html(
        provider_label: &str,
        success: bool,
        detail: &str,
    ) -> String {
        oauth::build_oauth_callback_html(provider_label, success, detail)
    }

    pub fn fetch_pull_requests(
        account: &HostingAccount,
        repo_slug: &str,
    ) -> Result<Vec<PullRequestItem>> {
        hosting::fetch_pull_requests(account, repo_slug)
    }

    pub fn create_pull_request(
        account: &HostingAccount,
        repo_slug: &str,
        title: &str,
        source_branch: &str,
        target_branch: &str,
        description: &str,
    ) -> Result<PullRequestItem> {
        hosting::create_pull_request(
            account,
            repo_slug,
            title,
            source_branch,
            target_branch,
            description,
        )
    }

    pub fn approve_pull_request(
        account: &HostingAccount,
        repo_slug: &str,
        pr_number: u64,
    ) -> Result<()> {
        hosting::approve_pull_request(account, repo_slug, pr_number)
    }

    pub fn request_changes_pull_request(
        account: &HostingAccount,
        repo_slug: &str,
        pr_number: u64,
        body: &str,
    ) -> Result<()> {
        hosting::request_changes_pull_request(account, repo_slug, pr_number, body)
    }

    pub fn merge_pull_request(
        account: &HostingAccount,
        repo_slug: &str,
        pr_number: u64,
        squash: bool,
    ) -> Result<()> {
        hosting::merge_pull_request(account, repo_slug, pr_number, squash)
    }

    pub fn merge_pull_request_with_strategy(
        account: &HostingAccount,
        repo_slug: &str,
        pr_number: u64,
        strategy: MergeStrategy,
    ) -> Result<()> {
        hosting::merge_pull_request_with_strategy(account, repo_slug, pr_number, strategy)
    }

    pub fn close_pull_request(
        account: &HostingAccount,
        repo_slug: &str,
        pr_number: u64,
    ) -> Result<()> {
        hosting::close_pull_request(account, repo_slug, pr_number)
    }

    pub fn fetch_pr_comments(
        account: &HostingAccount,
        repo_slug: &str,
        pr_number: u64,
    ) -> Result<Vec<ReviewComment>> {
        hosting::fetch_pr_comments(account, repo_slug, pr_number)
    }

    pub fn add_pr_comment(
        account: &HostingAccount,
        repo_slug: &str,
        pr_number: u64,
        file_path: &str,
        line: usize,
        body: &str,
    ) -> Result<()> {
        hosting::add_pr_comment(account, repo_slug, pr_number, file_path, line, body)
    }

    pub fn submit_pr_review(
        account: &HostingAccount,
        repo_slug: &str,
        pr_number: u64,
        event: PrReviewEvent,
        body: &str,
        inline_comments: &[InlineReviewDraft],
    ) -> Result<()> {
        hosting::submit_pr_review(account, repo_slug, pr_number, event, body, inline_comments)
    }

    pub fn reply_to_pr_comment(
        account: &HostingAccount,
        repo_slug: &str,
        pr_number: u64,
        thread_or_comment_id: &str,
        body: &str,
    ) -> Result<ReviewComment> {
        hosting::reply_to_pr_comment(account, repo_slug, pr_number, thread_or_comment_id, body)
    }

    pub fn update_pull_request(
        account: &HostingAccount,
        repo_slug: &str,
        pr_number: u64,
        title: Option<&str>,
        body: Option<&str>,
        target_branch: Option<&str>,
    ) -> Result<PullRequestItem> {
        hosting::update_pull_request(account, repo_slug, pr_number, title, body, target_branch)
    }

    pub fn fetch_pr_commits(
        account: &HostingAccount,
        repo_slug: &str,
        pr_number: u64,
    ) -> Result<Vec<PrCommitItem>> {
        hosting::fetch_pr_commits(account, repo_slug, pr_number)
    }

    pub fn fetch_pr_diff(
        account: &HostingAccount,
        repo_slug: &str,
        pr_number: u64,
    ) -> Result<Vec<PrChangedFile>> {
        hosting::fetch_pr_diff(account, repo_slug, pr_number)
    }

    pub fn fetch_ci_checks(
        account: &HostingAccount,
        repo_slug: &str,
        pr_number: u64,
    ) -> Result<Vec<CiCheckRun>> {
        hosting::fetch_ci_checks(account, repo_slug, pr_number)
    }

    pub fn list_issues(account: &HostingAccount, repo_slug: &str) -> Result<Vec<RemoteIssueItem>> {
        hosting::list_issues(account, repo_slug)
    }

    pub fn create_issue(
        account: &HostingAccount,
        repo_slug: &str,
        title: &str,
        body: &str,
    ) -> Result<RemoteIssueItem> {
        hosting::create_issue(account, repo_slug, title, body)
    }

    pub fn close_issue(
        account: &HostingAccount,
        repo_slug: &str,
        issue_number: u64,
    ) -> Result<()> {
        hosting::close_issue(account, repo_slug, issue_number)
    }

    pub fn create_remote_branch(
        account: &HostingAccount,
        repo_slug: &str,
        branch_name: &str,
        from_ref: &str,
    ) -> Result<()> {
        hosting::create_remote_branch(account, repo_slug, branch_name, from_ref)
    }

    pub fn create_remote_repository(
        account: &HostingAccount,
        name: &str,
        description: &str,
        private: bool,
    ) -> Result<RemoteRepositoryItem> {
        hosting::create_remote_repository(account, name, description, private)
    }

    pub fn list_user_repositories(account: &HostingAccount) -> Result<Vec<RemoteRepositoryItem>> {
        hosting::list_user_repositories(account)
    }

    pub fn search_provider_repositories(
        account: &HostingAccount,
        query: &str,
    ) -> Result<Vec<RemoteRepositoryItem>> {
        hosting::search_provider_repositories(account, query)
    }

    #[cfg(any(test, feature = "demo"))]
    pub fn sample_pull_requests() -> Vec<PullRequestItem> {
        hosting::sample_pull_requests()
    }

    #[cfg(test)]
    pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
        oauth::constant_time_eq(a, b)
    }

    #[cfg(test)]
    pub(crate) fn parse_oauth_callback_request(
        first_line: &str,
        expected_state: &str,
    ) -> OAuthCallbackAction {
        oauth::parse_oauth_callback_request(first_line, expected_state)
    }

    #[cfg(test)]
    pub(crate) fn accept_oauth_callback(
        listener: &std::net::TcpListener,
        provider_label: &str,
        expected_state: &str,
        redirect_uri: &str,
        timeout: Duration,
    ) -> Result<String> {
        oauth::accept_oauth_callback(listener, provider_label, expected_state, redirect_uri, timeout)
    }

    #[cfg(test)]
    pub(crate) fn accept_oauth_callback_with_cancel(
        listener: &std::net::TcpListener,
        provider_label: &str,
        expected_state: &str,
        redirect_uri: &str,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<String> {
        oauth::accept_oauth_callback_with_cancel(
            listener,
            provider_label,
            expected_state,
            redirect_uri,
            timeout,
            Some(cancel),
        )
    }
}

pub type AiOutput = String;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiError {
    MissingApiKey {
        provider: AiProviderKind,
    },
    MissingModel {
        provider: AiProviderKind,
    },
    InvalidInput {
        message: String,
    },
    Timeout {
        provider: AiProviderKind,
        timeout_secs: u64,
        detail: String,
    },
    HttpStatus {
        provider: AiProviderKind,
        status: u16,
        body: String,
    },
    Transport {
        provider: AiProviderKind,
        detail: String,
    },
    CliSpawn {
        binary: String,
        detail: String,
    },
    CliExit {
        binary: String,
        status: String,
        stderr: String,
    },
    ParseResponse {
        provider: AiProviderKind,
        detail: String,
    },
    EmptyResponse {
        provider: AiProviderKind,
    },
    Cancelled,
}

impl fmt::Display for AiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingApiKey { provider } => {
                write!(f, "No API key configured for {}", provider.label())
            }
            Self::MissingModel { provider } => {
                write!(f, "No AI model configured for {}", provider.label())
            }
            Self::InvalidInput { message } => write!(f, "Invalid AI input: {message}"),
            Self::Timeout {
                provider,
                timeout_secs,
                detail,
            } => write!(
                f,
                "{} timed out after {timeout_secs}s ({detail})",
                provider.label()
            ),
            Self::HttpStatus {
                provider,
                status,
                body,
            } => write!(f, "{} HTTP {status}: {body}", provider.label()),
            Self::Transport { provider, detail } => {
                write!(f, "{} connection error: {detail}", provider.label())
            }
            Self::CliSpawn { binary, detail } => {
                write!(f, "Failed to start '{binary}': {detail}")
            }
            Self::CliExit {
                binary,
                status,
                stderr,
            } => {
                if stderr.is_empty() {
                    write!(f, "'{binary}' exited with {status}")
                } else {
                    write!(f, "'{binary}' exited with {status}: {stderr}")
                }
            }
            Self::ParseResponse { provider, detail } => {
                write!(f, "Invalid JSON response from {}: {detail}", provider.label())
            }
            Self::EmptyResponse { provider } => {
                write!(f, "{} returned an empty response", provider.label())
            }
            Self::Cancelled => write!(f, "AI operation was cancelled"),
        }
    }
}

impl std::error::Error for AiError {}

static AI_HTTP_AGENT: OnceLock<ureq::Agent> = OnceLock::new();

fn shared_ai_http_agent() -> &'static ureq::Agent {
    AI_HTTP_AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .redirects(0)
            .timeout_connect(Duration::from_secs(5))
            .user_agent("CleverGit/26.1")
            .build()
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LlmOutputMode {
    Prose,
    UnwrapFences,
    ConflictCode,
}

fn truncate_utf8_safe(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn format_language_instruction(commit_language: &str) -> String {
    let raw = commit_language.trim();
    if raw.is_empty() {
        return String::new();
    }
    let display_lang = match raw.to_ascii_lowercase().as_str() {
        "en" | "eng" => "English",
        "it" | "ita" => "Italian",
        "es" | "esp" => "Spanish",
        "fr" | "fra" => "French",
        "de" | "deu" => "German",
        "ja" | "jpn" | "jp" => "Japanese",
        _ => raw,
    };
    if display_lang.eq_ignore_ascii_case(raw) {
        format!(
            "IMPORTANT: Write the entire output (including any headings or labels) strictly in {display_lang}."
        )
    } else {
        format!(
            "IMPORTANT: Write the entire output (including any headings or labels) strictly in {display_lang} ({raw})."
        )
    }
}

fn format_diff_hunks_for_prompt(diff: &FileDiffDocument, max_bytes: usize) -> String {
    let mut out = format!(
        "File: {} (+{} / -{} lines across {} hunks)\n",
        diff.file_path,
        diff.additions,
        diff.deletions,
        diff.hunks.len()
    );
    if diff.hunks.is_empty() {
        out.push_str("(No textual diff hunks available.)\n");
        return out;
    }
    let mut truncated = false;
    'hunks: for hunk in &diff.hunks {
        let header_line = format!("{}\n", hunk.header);
        if out.len() + header_line.len() > max_bytes {
            truncated = true;
            break;
        }
        out.push_str(&header_line);
        for line in &hunk.lines {
            let prefix = match line.kind {
                DiffLineKind::Context => ' ',
                DiffLineKind::Addition => '+',
                DiffLineKind::Deletion => '-',
            };
            let row = format!("{prefix}{}\n", line.text);
            if out.len() + row.len() > max_bytes {
                let avail = max_bytes.saturating_sub(out.len());
                if avail > 4 {
                    out.push_str(truncate_utf8_safe(&row, avail));
                }
                truncated = true;
                break 'hunks;
            }
            out.push_str(&row);
        }
    }
    if truncated {
        out.push_str("\n... [truncated]");
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgyModelEntry {
    pub id: String,
    pub label: String,
}

pub struct AiAssistant;

impl AiAssistant {
    pub fn compose_commit_message(
        settings: &AiSettings,
        files: &[FileStatusEntry],
        active_diff: Option<&FileDiffDocument>,
    ) -> std::result::Result<AiOutput, AiError> {
        let cancel = AtomicBool::new(false);
        Self::compose_commit_message_with_cancel(settings, files, active_diff, &cancel)
    }

    pub fn compose_commit_message_with_cancel(
        settings: &AiSettings,
        files: &[FileStatusEntry],
        active_diff: Option<&FileDiffDocument>,
        cancel: &AtomicBool,
    ) -> std::result::Result<AiOutput, AiError> {
        let diff_summary = Self::build_diff_summary_prompt(files, active_diff);
        let custom_instruction = if settings.commit_prompt.trim().is_empty() {
            cg_core::default_commit_prompt()
        } else {
            settings.commit_prompt.trim().to_string()
        };
        let lang_hint = format_language_instruction(&settings.commit_language);

        let (mut sys_prompt, user_payload) =
            if custom_instruction.contains("{diff}") || custom_instruction.contains("{files}") {
                let expanded = custom_instruction
                    .replace("{diff}", &diff_summary)
                    .replace("{files}", &diff_summary);
                (
                    "Follow the user's commit message generation instructions exactly.".to_string(),
                    expanded,
                )
            } else {
                (custom_instruction, diff_summary)
            };
        if !lang_hint.is_empty() {
            sys_prompt.push('\n');
            sys_prompt.push_str(&lang_hint);
        }

        Self::call_llm_with_mode(
            settings,
            &sys_prompt,
            &user_payload,
            LlmOutputMode::UnwrapFences,
            cancel,
        )
    }

    pub fn reword_commit_message(
        settings: &AiSettings,
        current_message: &str,
    ) -> std::result::Result<AiOutput, AiError> {
        let cancel = AtomicBool::new(false);
        Self::reword_commit_message_with_cancel(settings, current_message, &cancel)
    }

    pub fn reword_commit_message_with_cancel(
        settings: &AiSettings,
        current_message: &str,
        cancel: &AtomicBool,
    ) -> std::result::Result<AiOutput, AiError> {
        if current_message.trim().is_empty() {
            return Err(AiError::InvalidInput {
                message: "Commit message draft is empty".to_string(),
            });
        }
        let mut reword_sys = if settings.reword_prompt.trim().is_empty() {
            cg_core::default_reword_prompt()
        } else {
            settings.reword_prompt.trim().to_string()
        };
        let lang_hint = format_language_instruction(&settings.commit_language);
        if !lang_hint.is_empty() {
            reword_sys.push('\n');
            reword_sys.push_str(&lang_hint);
        }
        Self::call_llm_with_mode(
            settings,
            &reword_sys,
            current_message,
            LlmOutputMode::UnwrapFences,
            cancel,
        )
    }

    pub fn explain_diff(
        settings: &AiSettings,
        diff: &FileDiffDocument,
    ) -> std::result::Result<AiOutput, AiError> {
        let cancel = AtomicBool::new(false);
        Self::explain_diff_with_cancel(settings, diff, &cancel)
    }

    pub fn explain_diff_with_cancel(
        settings: &AiSettings,
        diff: &FileDiffDocument,
        cancel: &AtomicBool,
    ) -> std::result::Result<AiOutput, AiError> {
        let prompt = format_diff_hunks_for_prompt(diff, 10_000);
        let mut sys = "Explain the purpose and impact of this Git diff concisely:".to_string();
        let lang_hint = format_language_instruction(&settings.commit_language);
        if !lang_hint.is_empty() {
            sys.push('\n');
            sys.push_str(&lang_hint);
        }
        Self::call_llm_with_mode(settings, &sys, &prompt, LlmOutputMode::Prose, cancel)
    }

    pub fn explain_commit(
        settings: &AiSettings,
        oid: &str,
        subject: &str,
        body: &str,
        files_summary: &str,
    ) -> std::result::Result<AiOutput, AiError> {
        let cancel = AtomicBool::new(false);
        Self::explain_commit_with_cancel(settings, oid, subject, body, files_summary, &cancel)
    }

    pub fn explain_commit_with_cancel(
        settings: &AiSettings,
        oid: &str,
        subject: &str,
        body: &str,
        files_summary: &str,
        cancel: &AtomicBool,
    ) -> std::result::Result<AiOutput, AiError> {
        let short_oid: String = oid.chars().take(8).collect();
        let payload = format!(
            "Commit: {short_oid}\nSubject: {subject}\nBody:\n{body}\nChanged Files:\n{files_summary}"
        );
        let mut sys =
            "Explain the purpose, changes, and impact of this Git commit in 2-4 concise bullet points:"
                .to_string();
        let lang_hint = format_language_instruction(&settings.commit_language);
        if !lang_hint.is_empty() {
            sys.push('\n');
            sys.push_str(&lang_hint);
        }
        Self::call_llm_with_mode(settings, &sys, &payload, LlmOutputMode::Prose, cancel)
    }

    pub fn resolve_conflict_region(
        settings: &AiSettings,
        file_path: &str,
        region: &ConflictRegion,
        custom_hint: Option<&str>,
    ) -> std::result::Result<AiOutput, AiError> {
        let cancel = AtomicBool::new(false);
        Self::resolve_conflict_region_with_cancel(
            settings,
            file_path,
            region,
            custom_hint,
            &cancel,
        )
    }

    pub fn resolve_conflict_region_with_cancel(
        settings: &AiSettings,
        file_path: &str,
        region: &ConflictRegion,
        custom_hint: Option<&str>,
        cancel: &AtomicBool,
    ) -> std::result::Result<AiOutput, AiError> {
        let base_sys = if settings.conflict_prompt.trim().is_empty() {
            cg_core::default_conflict_prompt()
        } else {
            settings.conflict_prompt.trim().to_string()
        };
        let sys_prompt = if let Some(hint) = custom_hint.filter(|h| !h.trim().is_empty()) {
            format!("{base_sys}\nAdditional user instruction: {}", hint.trim())
        } else {
            base_sys
        };

        let ours_text = region.ours_lines.join("\n");
        let base_text = region.base_lines.join("\n");
        let theirs_text = region.theirs_lines.join("\n");

        let payload = format!(
            "File: {file_path}\nConflict #{}\n\n--- BASE (Common Ancestor) ---\n{base_text}\n\n--- OURS ({}) ---\n{ours_text}\n\n--- THEIRS ({}) ---\n{theirs_text}\n\nReturn ONLY the merged lines that replace this conflict block (no conflict markers, no explanation):",
            region.id, region.ours_label, region.theirs_label
        );

        let resp = Self::call_llm_with_mode(
            settings,
            &sys_prompt,
            &payload,
            LlmOutputMode::ConflictCode,
            cancel,
        )?;
        let joined = Self::strip_conflict_marker_lines(&resp);
        if joined.trim().is_empty() {
            return Err(AiError::EmptyResponse {
                provider: settings.provider,
            });
        }
        Ok(joined)
    }

    fn strip_conflict_marker_lines(raw: &str) -> String {
        raw.lines()
            .filter(|l| {
                let t = l.trim();
                !t.starts_with("<<<<<<<")
                    && !t.starts_with("=======")
                    && !t.starts_with(">>>>>>>")
                    && !t.starts_with("|||||||")
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn resolve_all_conflicts_in_document(
        settings: &AiSettings,
        doc: &ThreeWayMergeDocument,
        custom_hint: Option<&str>,
    ) -> std::result::Result<(ThreeWayMergeDocument, usize), AiError> {
        let cancel = AtomicBool::new(false);
        Self::resolve_all_conflicts_in_document_with_cancel(settings, doc, custom_hint, &cancel)
    }

    pub fn resolve_all_conflicts_in_document_with_cancel(
        settings: &AiSettings,
        doc: &ThreeWayMergeDocument,
        custom_hint: Option<&str>,
        cancel: &AtomicBool,
    ) -> std::result::Result<(ThreeWayMergeDocument, usize), AiError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        let mut updated = doc.clone();
        let force_all = doc.unresolved_conflicts() == 0;

        if settings.provider == AiProviderKind::GeminiAgy {
            return Self::resolve_all_conflicts_via_agy_single_pass(
                settings,
                &mut updated,
                force_all,
                custom_hint,
                cancel,
            )
            .map(|count| (updated, count));
        }

        let mut resolved_count = 0usize;
        for seg in &mut updated.segments {
            if cancel.load(Ordering::Relaxed) {
                return Err(AiError::Cancelled);
            }
            if let MergeSegment::Conflict(region) = seg
                && (force_all || !region.is_resolved())
            {
                let merged_text = Self::resolve_conflict_region_with_cancel(
                    settings,
                    &doc.file_path,
                    region,
                    custom_hint,
                    cancel,
                )?;
                region.choice = ConflictChoice::Custom(merged_text);
                resolved_count += 1;
            }
        }
        Ok((updated, resolved_count))
    }

    fn resolve_all_conflicts_via_agy_single_pass(
        settings: &AiSettings,
        doc: &mut ThreeWayMergeDocument,
        force_all: bool,
        custom_hint: Option<&str>,
        cancel: &AtomicBool,
    ) -> std::result::Result<usize, AiError> {
        const CONFLICT_RESOLUTIONS_JSON_SCHEMA: &str = r#"{"type":"object","properties":{"resolutions":{"type":"array","items":{"type":"object","properties":{"id":{"type":"integer"},"resolved_text":{"type":"string"}},"required":["id","resolved_text"]}}},"required":["resolutions"]}"#;

        #[derive(Deserialize)]
        struct ConflictResolutionItem {
            id: usize,
            resolved_text: String,
        }
        #[derive(Deserialize)]
        struct ConflictResolutionsEnvelope {
            resolutions: Vec<ConflictResolutionItem>,
        }

        let target_ids: Vec<usize> = doc
            .segments
            .iter()
            .filter_map(|seg| match seg {
                MergeSegment::Conflict(region) if force_all || !region.is_resolved() => {
                    Some(region.id)
                }
                _ => None,
            })
            .collect();
        if target_ids.is_empty() {
            return Ok(0);
        }

        let base_sys = if settings.conflict_prompt.trim().is_empty() {
            cg_core::default_conflict_prompt()
        } else {
            settings.conflict_prompt.trim().to_string()
        };
        let mut sys_prompt = if let Some(hint) = custom_hint.filter(|h| !h.trim().is_empty()) {
            format!("{base_sys}\nAdditional user instruction: {}", hint.trim())
        } else {
            base_sys
        };
        sys_prompt.push_str(
            "\nResolve ALL listed conflict blocks coherently across the file and return structured JSON matching the schema (`{\"resolutions\":[{\"id\":...,\"resolved_text\":\"...\"}]}`).",
        );

        let mut payload = format!(
            "File: {}\nTarget conflict IDs: {:?}\n\n",
            doc.file_path, target_ids
        );
        for seg in &doc.segments {
            match seg {
                MergeSegment::Clean(lines) => {
                    if lines.is_empty() {
                        continue;
                    }
                    payload.push_str("--- CONTEXT ---\n");
                    if lines.len() <= 24 {
                        payload.push_str(&lines.join("\n"));
                    } else {
                        payload.push_str(&lines[..10].join("\n"));
                        payload.push_str(&format!(
                            "\n... [{} unchanged lines omitted] ...\n",
                            lines.len() - 20
                        ));
                        payload.push_str(&lines[lines.len() - 10..].join("\n"));
                    }
                    payload.push('\n');
                    if payload.len() > 24_000 {
                        payload = truncate_utf8_safe(&payload, 24_000).to_string();
                        payload.push_str("\n... [context truncated]\n");
                    }
                }
                MergeSegment::Conflict(region) => {
                    if force_all || !region.is_resolved() {
                        payload.push_str(&format!(
                            "\n=== CONFLICT id={} ===\n--- BASE (Common Ancestor) ---\n{}\n--- OURS ({}) ---\n{}\n--- THEIRS ({}) ---\n{}\n=== END CONFLICT id={} ===\n",
                            region.id,
                            region.base_lines.join("\n"),
                            region.ours_label,
                            region.ours_lines.join("\n"),
                            region.theirs_label,
                            region.theirs_lines.join("\n"),
                            region.id
                        ));
                    } else {
                        let resolved = region.resolved_lines();
                        if !resolved.is_empty() {
                            payload.push_str("--- RESOLVED CONTEXT ---\n");
                            payload.push_str(&resolved.join("\n"));
                            payload.push('\n');
                        }
                    }
                }
            }
        }

        let resp = Self::call_agy_cli(
            settings,
            &sys_prompt,
            &payload,
            LlmOutputMode::UnwrapFences,
            Some(CONFLICT_RESOLUTIONS_JSON_SCHEMA),
            cancel,
        )?;

        if let Ok(envelope) = serde_json::from_str::<ConflictResolutionsEnvelope>(&resp) {
            let mut by_id = std::collections::HashMap::with_capacity(envelope.resolutions.len());
            for item in envelope.resolutions {
                let unfenced = Self::unwrap_conflict_code_fence(&item.resolved_text);
                let cleaned = Self::strip_conflict_marker_lines(&unfenced);
                by_id.insert(item.id, cleaned);
            }
            let mut resolved_count = 0usize;
            for seg in &mut doc.segments {
                if let MergeSegment::Conflict(region) = seg
                    && (force_all || !region.is_resolved())
                    && let Some(cleaned) = by_id.get(&region.id)
                {
                    region.choice = ConflictChoice::Custom(cleaned.clone());
                    resolved_count += 1;
                }
            }
            if resolved_count == 0 {
                return Err(AiError::ParseResponse {
                    provider: AiProviderKind::GeminiAgy,
                    detail: "Structured resolutions did not match any target conflict IDs"
                        .to_string(),
                });
            }
            return Ok(resolved_count);
        }

        if target_ids.len() == 1 {
            let unfenced = Self::unwrap_conflict_code_fence(&resp);
            let cleaned = Self::strip_conflict_marker_lines(&unfenced);
            if cleaned.trim().is_empty() {
                return Err(AiError::EmptyResponse {
                    provider: AiProviderKind::GeminiAgy,
                });
            }
            for seg in &mut doc.segments {
                if let MergeSegment::Conflict(region) = seg
                    && (force_all || !region.is_resolved())
                {
                    region.choice = ConflictChoice::Custom(cleaned);
                    return Ok(1);
                }
            }
        }

        Err(AiError::ParseResponse {
            provider: AiProviderKind::GeminiAgy,
            detail: "Expected JSON `{\"resolutions\":[{\"id\":...,\"resolved_text\":\"...\"}]}` from Antigravity CLI"
                .to_string(),
        })
    }

    pub fn suggest_stash_name(files: &[FileStatusEntry]) -> String {
        let names: Vec<&str> = files
            .iter()
            .filter(|f| f.is_staged() || f.is_unstaged())
            .take(3)
            .map(|f| f.path.as_str())
            .collect();
        if names.is_empty() {
            "WIP: worktree snapshot".to_string()
        } else {
            format!("WIP: changes in {}", names.join(", "))
        }
    }

    /// Generate a concise AI-powered stash summary for SmartGit-style automatic stash descriptions.
    pub fn generate_stash_summary_with_cancel(
        settings: &AiSettings,
        files: &[FileStatusEntry],
        active_diff: Option<&FileDiffDocument>,
        cancel: &AtomicBool,
    ) -> std::result::Result<AiOutput, AiError> {
        let user_prompt = format!(
            "Summarize these uncommitted changes in one concise Git stash title (max 72 chars, no quotes):\n\n{}",
            Self::build_diff_summary_prompt(files, active_diff)
        );
        let mut system = "You are a senior Git assistant. Output ONLY one concise single-line stash summary (max 72 chars).".to_string();
        let lang_hint = format_language_instruction(&settings.commit_language);
        if !lang_hint.is_empty() {
            system.push('\n');
            system.push_str(&lang_hint);
        }
        let text = Self::call_llm_with_mode(
            settings,
            &system,
            &user_prompt,
            LlmOutputMode::UnwrapFences,
            cancel,
        )?;
        let single_line = text.lines().next().unwrap_or(&text).trim().to_string();
        Ok(single_line)
    }

    /// Execute a custom Ask-AI prompt template (already interpolated with `{{branch}}`, `{{diff}}`, etc.).
    pub fn run_custom_ai_prompt_with_cancel(
        settings: &AiSettings,
        rendered_prompt: &str,
        cancel: &AtomicBool,
    ) -> std::result::Result<AiOutput, AiError> {
        let mut system = "You are a pragmatic senior software engineer assisting inside a Git GUI client. Provide clear, actionable, concise answers.".to_string();
        let lang_hint = format_language_instruction(&settings.commit_language);
        if !lang_hint.is_empty() {
            system.push('\n');
            system.push_str(&lang_hint);
        }
        Self::call_llm_with_mode(
            settings,
            &system,
            rendered_prompt,
            LlmOutputMode::Prose,
            cancel,
        )
    }

    fn build_diff_summary_prompt(
        files: &[FileStatusEntry],
        active_diff: Option<&FileDiffDocument>,
    ) -> String {
        let mut out = String::from("Changed files:\n");
        let mut count = 0usize;
        for f in files.iter().filter(|f| f.is_staged() || f.is_unstaged()) {
            out.push_str(&format!(
                "- [{}] {}\n",
                if f.is_staged() {
                    f.index_status.badge()
                } else {
                    f.worktree_status.badge()
                },
                f.path
            ));
            count += 1;
            if count >= 12 {
                break;
            }
        }
        if count == 0
            && let Some(d) = active_diff
        {
            out.push_str(&format!("- [M] {}\n", d.file_path));
        }
        if let Some(d) = active_diff {
            out.push('\n');
            out.push_str(&format_diff_hunks_for_prompt(d, 4_096));
        }
        out
    }

    pub fn resolve_agy_binary(settings: &AiSettings) -> String {
        let configured = settings.agy_binary.trim();
        if !configured.is_empty() && configured != "agy" {
            return configured.to_string();
        }
        if let Ok(home) = std::env::var("HOME") {
            let local_bin = format!("{home}/.local/bin/agy");
            if Path::new(&local_bin).exists() {
                return local_bin;
            }
        }
        "agy".to_string()
    }

    fn agy_flash_priority(entry: &AgyModelEntry) -> u8 {
        let id = entry.id.to_ascii_lowercase();
        let label = entry.label.to_ascii_lowercase();
        let is_gemini = id.contains("gemini") || label.contains("gemini");
        let is_flash = id.contains("flash") || label.contains("flash");
        let is_hydrogen = id.contains("hydrogen") || label.contains("hydrogen");
        let is_low = id.ends_with("-low") || label.contains("(low)");
        let is_high = id.ends_with("-high")
            || id.ends_with("-xhigh")
            || label.contains("(high)")
            || label.contains("(xhigh)");
        if is_gemini && is_flash {
            if is_low {
                0
            } else if !is_high {
                1
            } else {
                2
            }
        } else if is_flash {
            if is_low {
                3
            } else if !is_high {
                4
            } else {
                5
            }
        } else if is_gemini && is_hydrogen {
            if is_low {
                6
            } else if !is_high {
                7
            } else {
                8
            }
        } else if is_gemini {
            9
        } else {
            10
        }
    }

    /// Pick the default Antigravity model, always preferring a Gemini Flash model when available.
    pub fn pick_default_agy_flash_model(models: &[AgyModelEntry]) -> Option<String> {
        models
            .iter()
            .min_by_key(|m| Self::agy_flash_priority(m))
            .map(|m| m.id.clone())
    }

    /// Order Antigravity models with Flash models first, then remaining Gemini models, then others.
    pub fn order_agy_models_flash_first(mut models: Vec<AgyModelEntry>) -> Vec<AgyModelEntry> {
        models.sort_by_key(Self::agy_flash_priority);
        models
    }

    fn strip_ansi_csi(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut chars = s.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\x1b' && chars.peek() == Some(&'[') {
                let _ = chars.next();
                for esc in chars.by_ref() {
                    if esc.is_ascii_alphabetic() {
                        break;
                    }
                }
            } else {
                out.push(c);
            }
        }
        out
    }

    /// Parse stdout from `agy models` (handles both piped TSV `id\tLabel` and TTY multi-space rows).
    pub fn parse_agy_models_output(raw: &str) -> Vec<AgyModelEntry> {
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for raw_line in raw.lines() {
            let after_cr = raw_line.rsplit('\r').next().unwrap_or(raw_line);
            let clean = Self::strip_ansi_csi(after_cr);
            let line = clean.trim();
            if line.is_empty()
                || line.starts_with("Fetching")
                || line.starts_with("Usage:")
                || line.starts_with("Flags:")
                || line.starts_with("Available")
            {
                continue;
            }
            let (id_raw, label_raw) = if let Some((l, r)) = line.split_once('\t') {
                (l.trim(), r.trim())
            } else if let Some(idx) = line.find("  ") {
                (line[..idx].trim(), line[idx..].trim())
            } else {
                (line, line)
            };
            let valid_id = !id_raw.is_empty()
                && !id_raw.contains(' ')
                && id_raw
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':' | '/'));
            if !valid_id || !seen.insert(id_raw.to_string()) {
                continue;
            }
            let label = if label_raw.is_empty() {
                id_raw.to_string()
            } else {
                label_raw.to_string()
            };
            out.push(AgyModelEntry {
                id: id_raw.to_string(),
                label,
            });
        }
        out
    }

    /// Query the local Antigravity CLI (`agy models`) for the live list of available models.
    pub fn list_agy_models(settings: &AiSettings) -> std::result::Result<Vec<AgyModelEntry>, AiError> {
        let bin = Self::resolve_agy_binary(settings);
        let timeout_secs = settings.timeout_agy_secs.clamp(5, 30);
        let mut cmd = Command::new(&bin);
        cmd.current_dir(std::env::temp_dir())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .arg("models");
        if let Ok(home) = std::env::var("HOME") {
            let cur_path = std::env::var("PATH").unwrap_or_default();
            cmd.env("PATH", format!("{home}/.local/bin:{cur_path}"));
        }

        let mut child = cmd.spawn().map_err(|e| AiError::CliSpawn {
            binary: bin.clone(),
            detail: e.to_string(),
        })?;

        let stdout_handle = child.stdout.take().map(|mut out| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = std::io::Read::read_to_end(&mut out, &mut buf);
                buf
            })
        });
        let stderr_handle = child.stderr.take().map(|mut err| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = std::io::Read::read_to_end(&mut err, &mut buf);
                buf
            })
        });

        let started = Instant::now();
        let timeout_dur = Duration::from_secs(timeout_secs);
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) => {
                    if started.elapsed() >= timeout_dur {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(AiError::Timeout {
                            provider: AiProviderKind::GeminiAgy,
                            timeout_secs,
                            detail: format!("'{bin} models' exceeded {timeout_secs}s limit"),
                        });
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(e) => {
                    let _ = child.kill();
                    return Err(AiError::CliSpawn {
                        binary: bin,
                        detail: e.to_string(),
                    });
                }
            }
        };

        let stdout_buf = stdout_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();
        let stderr_buf = stderr_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();

        if !status.success() {
            let stderr = String::from_utf8_lossy(&stderr_buf).trim().to_string();
            return Err(AiError::CliExit {
                binary: bin,
                status: status.to_string(),
                stderr,
            });
        }
        let stdout = String::from_utf8_lossy(&stdout_buf);
        let models = Self::order_agy_models_flash_first(Self::parse_agy_models_output(&stdout));
        if models.is_empty() {
            return Err(AiError::ParseResponse {
                provider: AiProviderKind::GeminiAgy,
                detail: "No models returned by Antigravity CLI (`agy models`)".to_string(),
            });
        }
        Ok(models)
    }

    pub fn test_connection(settings: &AiSettings) -> std::result::Result<AiOutput, AiError> {
        let cancel = AtomicBool::new(false);
        Self::test_connection_with_cancel(settings, &cancel)
    }

    pub fn test_connection_with_cancel(
        settings: &AiSettings,
        cancel: &AtomicBool,
    ) -> std::result::Result<AiOutput, AiError> {
        let mut s = settings.clone();
        if s.model.trim().is_empty() {
            s.model = s.provider.default_model().to_string();
        }
        let mut sys = "You are integrated into CleverGit.".to_string();
        let lang_hint = format_language_instruction(&s.commit_language);
        if !lang_hint.is_empty() {
            sys.push('\n');
            sys.push_str(&lang_hint);
        }
        Self::call_llm_with_mode(
            &s,
            &sys,
            "Reply with a single short sentence confirming connection is active.",
            LlmOutputMode::UnwrapFences,
            cancel,
        )
    }

    pub fn test_gemini_agy_connection(
        settings: &AiSettings,
    ) -> std::result::Result<AiOutput, AiError> {
        let mut s = settings.clone();
        s.provider = AiProviderKind::GeminiAgy;
        if s.model.trim().is_empty() {
            s.model = AiProviderKind::GeminiAgy.default_model().to_string();
        }
        Self::test_connection(&s)
    }

    fn strip_markdown_fences(raw: &str) -> String {
        let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
        let trimmed = normalized.trim();
        if trimmed.is_empty() {
            return String::new();
        }
        if !trimmed.contains('\n')
            && let Some(inner) = trimmed.strip_prefix("```").and_then(|s| s.strip_suffix("```"))
        {
            return inner.trim().to_string();
        }

        let mut blocks: Vec<String> = Vec::new();
        let mut current: Vec<&str> = Vec::new();
        let mut in_fence = false;
        let mut saw_fence = false;

        for line in trimmed.lines() {
            let t = line.trim();
            if !in_fence {
                if let Some(after) = t.strip_prefix("```")
                    && !after.contains("```")
                {
                    in_fence = true;
                    saw_fence = true;
                    current.clear();
                }
            } else if t == "```" || (t.starts_with("```") && t[3..].trim().is_empty()) {
                blocks.push(current.join("\n").trim().to_string());
                current.clear();
                in_fence = false;
            } else {
                current.push(line);
            }
        }
        if in_fence {
            blocks.push(current.join("\n").trim().to_string());
        }
        if saw_fence {
            return blocks
                .into_iter()
                .filter(|b| !b.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n");
        }
        trimmed.to_string()
    }

    /// Unwrap outer markdown code fences for conflict resolution without trimming
    /// leading indentation on the first line of resolved code.
    pub(crate) fn unwrap_conflict_code_fence(raw: &str) -> String {
        let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
        let lines: Vec<&str> = normalized.lines().collect();
        let Some(first_idx) = lines.iter().position(|l| !l.trim().is_empty()) else {
            return String::new();
        };
        let last_idx = lines
            .iter()
            .rposition(|l| !l.trim().is_empty())
            .unwrap_or(first_idx);

        if first_idx == last_idx {
            let single_trimmed = lines[first_idx].trim();
            if let Some(inner) = single_trimmed
                .strip_prefix("```")
                .and_then(|s| s.strip_suffix("```"))
            {
                return inner.to_string();
            }
            return lines[first_idx].to_string();
        }

        let is_open_fence = |line: &str| -> bool {
            let t = line.trim();
            t.starts_with("```") && !t[3..].contains("```")
        };
        let is_close_fence = |line: &str| -> bool { line.trim() == "```" };

        if is_open_fence(lines[first_idx]) {
            let end_excl = if is_close_fence(lines[last_idx]) {
                last_idx
            } else {
                last_idx + 1
            };
            if first_idx < end_excl {
                return lines[first_idx + 1..end_excl].join("\n");
            }
            return String::new();
        }

        if let Some(rel_open) = lines[first_idx..=last_idx]
            .iter()
            .position(|l| is_open_fence(l))
        {
            let open_idx = first_idx + rel_open;
            let close_idx = lines[open_idx + 1..=last_idx]
                .iter()
                .position(|l| is_close_fence(l))
                .map(|rel| open_idx + 1 + rel)
                .unwrap_or(last_idx + 1);
            return lines[open_idx + 1..close_idx].join("\n");
        }

        lines[first_idx..=last_idx].join("\n")
    }

    /// Normalizes LLM output according to `mode`, applying `strip_markdown_fences` only when
    /// `LlmOutputMode::UnwrapFences` is requested while preserving prose for explanation modes.
    fn format_llm_output(raw: &str, mode: LlmOutputMode) -> String {
        match mode {
            LlmOutputMode::Prose => raw.replace("\r\n", "\n").replace('\r', "\n").trim().to_string(),
            LlmOutputMode::UnwrapFences => Self::strip_markdown_fences(raw),
            LlmOutputMode::ConflictCode => Self::unwrap_conflict_code_fence(raw),
        }
    }

    fn send_json_with_retry(
        provider: AiProviderKind,
        settings: &AiSettings,
        url: &str,
        headers: &[(&str, &str)],
        body: &serde_json::Value,
        cancel: &AtomicBool,
    ) -> std::result::Result<serde_json::Value, AiError> {
        if http::parse_http_origin(url).is_none() {
            return Err(AiError::InvalidInput {
                message: format!("Invalid HTTP(S) endpoint URL for {}", provider.label()),
            });
        }
        let timeout_secs = settings.effective_timeout_secs();
        let max_attempts = (settings.max_retries as usize).saturating_add(1);
        let api_key = settings.api_key.trim();

        for attempt in 0..max_attempts {
            if cancel.load(Ordering::Relaxed) {
                return Err(AiError::Cancelled);
            }
            let mut req = shared_ai_http_agent()
                .post(url)
                .timeout(Duration::from_secs(timeout_secs));
            for &(k, v) in headers {
                req = req.set(k, v);
            }

            match req.send_json(body.clone()) {
                Ok(resp) => {
                    let status = resp.status();
                    if !(200..300).contains(&status) {
                        let raw_body = resp.into_string().unwrap_or_default();
                        let redacted = http::redact_secret(&raw_body, api_key);
                        let short = truncate_utf8_safe(&redacted, 400).to_string();
                        return Err(AiError::HttpStatus {
                            provider,
                            status,
                            body: short,
                        });
                    }
                    return resp.into_json().map_err(|e| AiError::ParseResponse {
                        provider,
                        detail: http::redact_secret(&e.to_string(), api_key),
                    });
                }
                Err(ureq::Error::Status(code, resp)) => {
                    let raw_body = resp.into_string().unwrap_or_default();
                    let redacted = http::redact_secret(&raw_body, api_key);
                    let short = truncate_utf8_safe(&redacted, 400).to_string();
                    let transient = matches!(code, 429 | 502 | 503 | 504);
                    if transient && attempt + 1 < max_attempts {
                        std::thread::sleep(Duration::from_millis(200 * (attempt as u64 + 1)));
                        continue;
                    }
                    return Err(AiError::HttpStatus {
                        provider,
                        status: code,
                        body: short,
                    });
                }
                Err(ureq::Error::Transport(t)) => {
                    let detail = http::redact_secret(&t.to_string(), api_key);
                    let is_timeout = t.kind() == ureq::ErrorKind::Io
                        && detail.to_ascii_lowercase().contains("timed out");
                    if is_timeout && attempt + 1 < max_attempts {
                        std::thread::sleep(Duration::from_millis(200 * (attempt as u64 + 1)));
                        continue;
                    }
                    if is_timeout {
                        return Err(AiError::Timeout {
                            provider,
                            timeout_secs,
                            detail,
                        });
                    }
                    return Err(AiError::Transport { provider, detail });
                }
            }
        }
        Err(AiError::Transport {
            provider,
            detail: "Exhausted retries".to_string(),
        })
    }

    fn call_agy_cli(
        settings: &AiSettings,
        system: &str,
        user: &str,
        mode: LlmOutputMode,
        json_schema: Option<&str>,
        cancel: &AtomicBool,
    ) -> std::result::Result<AiOutput, AiError> {
        match Self::call_agy_cli_inner(settings, system, user, mode, json_schema, true, cancel) {
            Err(AiError::CliExit { ref stderr, .. })
                if stderr.contains("is not recognized as a known model") =>
            {
                Self::call_agy_cli_inner(settings, system, user, mode, json_schema, false, cancel)
            }
            other => other,
        }
    }

    fn call_agy_cli_inner(
        settings: &AiSettings,
        system: &str,
        user: &str,
        mode: LlmOutputMode,
        json_schema: Option<&str>,
        include_model_flag: bool,
        cancel: &AtomicBool,
    ) -> std::result::Result<AiOutput, AiError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        let bin = Self::resolve_agy_binary(settings);
        let model = if settings.model.trim().is_empty() {
            AiProviderKind::GeminiAgy.default_model()
        } else {
            settings.model.trim()
        };
        let timeout_secs = settings.effective_timeout_secs();
        let full_prompt = match mode {
            LlmOutputMode::Prose => format!(
                "{system}\n\nYou may inspect repository files in read-only mode if additional context around the provided Git changes is helpful.\n\n{user}"
            ),
            LlmOutputMode::UnwrapFences | LlmOutputMode::ConflictCode => format!(
                "{system}\nOutput ONLY the final requested text without extra commentary.\n\n{user}"
            ),
        };

        let stdin_payload = serde_json::json!({
            "event": "user",
            "message": { "content": full_prompt }
        })
        .to_string()
            + "\n";

        let workdir = settings
            .repo_workdir
            .as_deref()
            .filter(|p| p.is_dir())
            .map(Path::to_path_buf)
            .unwrap_or_else(std::env::temp_dir);

        let mut cmd = Command::new(&bin);
        cmd.current_dir(workdir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .arg("--sandbox");
        if include_model_flag {
            cmd.args(["--model", model]);
        }
        if let Some(schema) = json_schema {
            cmd.args(["--json-schema", schema]);
        }
        cmd.args([
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--print-timeout",
            &format!("{timeout_secs}s"),
        ]);
        if let Ok(home) = std::env::var("HOME") {
            let cur_path = std::env::var("PATH").unwrap_or_default();
            cmd.env("PATH", format!("{home}/.local/bin:{cur_path}"));
        }

        let mut child = cmd.spawn().map_err(|e| AiError::CliSpawn {
            binary: bin.clone(),
            detail: e.to_string(),
        })?;

        if let Some(mut stdin) = child.stdin.take() {
            let prompt_bytes = stdin_payload.into_bytes();
            std::thread::spawn(move || {
                let _ = stdin.write_all(&prompt_bytes);
            });
        }

        let stdout_handle = child.stdout.take().map(|mut out| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = std::io::Read::read_to_end(&mut out, &mut buf);
                buf
            })
        });
        let stderr_handle = child.stderr.take().map(|mut err| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = std::io::Read::read_to_end(&mut err, &mut buf);
                buf
            })
        });

        let started = Instant::now();
        let timeout_dur = Duration::from_secs(timeout_secs);
        let status = loop {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(AiError::Cancelled);
            }
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) => {
                    if started.elapsed() >= timeout_dur {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(AiError::Timeout {
                            provider: AiProviderKind::GeminiAgy,
                            timeout_secs,
                            detail: format!("'{bin}' exceeded {timeout_secs}s limit"),
                        });
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(e) => {
                    let _ = child.kill();
                    return Err(AiError::CliSpawn {
                        binary: bin,
                        detail: e.to_string(),
                    });
                }
            }
        };

        let stdout_buf = stdout_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();
        let stderr_buf = stderr_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();

        if !status.success() {
            let stderr_raw = String::from_utf8_lossy(&stderr_buf).trim().to_string();
            let stdout_raw = String::from_utf8_lossy(&stdout_buf);
            if stderr_raw.is_empty()
                && let Err(stream_err) = Self::parse_agy_stream_json_or_plain(&stdout_raw, &bin)
            {
                return Err(stream_err);
            }
            let stderr = if stderr_raw.is_empty() {
                stdout_raw.trim().to_string()
            } else {
                stderr_raw
            };
            return Err(AiError::CliExit {
                binary: bin,
                status: status.to_string(),
                stderr,
            });
        }
        let stdout = String::from_utf8_lossy(&stdout_buf);
        let extracted = Self::parse_agy_stream_json_or_plain(&stdout, &bin)?;
        let cleaned = Self::format_llm_output(&extracted, mode);
        if cleaned.trim().is_empty() {
            return Err(AiError::EmptyResponse {
                provider: AiProviderKind::GeminiAgy,
            });
        }
        Ok(cleaned)
    }

    /// Parse `agy --output-format stream-json` NDJSON lines, extracting `result.structured_output`
    /// or `result.response` (or surfacing `result.error`), while preserving plain-text fallback
    /// for mock/legacy CLI wrappers.
    fn parse_agy_stream_json_or_plain(
        stdout: &str,
        bin: &str,
    ) -> std::result::Result<String, AiError> {
        let mut saw_stream_event = false;
        let mut streamed_deltas = String::new();
        for line in stdout.lines() {
            let trimmed = line.trim();
            if !trimmed.starts_with('{') {
                continue;
            }
            let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) else {
                continue;
            };
            let Some(ev) = val.get("event").and_then(|v| v.as_str()) else {
                continue;
            };
            saw_stream_event = true;
            if ev == "result"
                && let Some(res) = val.get("result")
            {
                let status = res.get("status").and_then(|v| v.as_str()).unwrap_or("");
                if status.eq_ignore_ascii_case("ERROR") {
                    let err_msg = res
                        .get("error")
                        .and_then(|v| v.as_str())
                        .unwrap_or("agy returned ERROR status")
                        .to_string();
                    return Err(AiError::CliExit {
                        binary: bin.to_string(),
                        status: "ERROR".to_string(),
                        stderr: err_msg,
                    });
                }
                if let Some(structured) = res.get("structured_output")
                    && !structured.is_null()
                {
                    if let Some(s) = structured.as_str() {
                        if !s.trim().is_empty() {
                            return Ok(s.to_string());
                        }
                    } else {
                        return Ok(structured.to_string());
                    }
                }
                if let Some(resp) = res.get("response").and_then(|v| v.as_str())
                    && !resp.trim().is_empty()
                {
                    return Ok(resp.to_string());
                }
            } else if ev == "step_update"
                && let Some(su) = val.get("step_update")
                && su.get("step_type").and_then(|v| v.as_str()) == Some("agent_response")
                && let Some(delta) = su.get("text_delta").and_then(|v| v.as_str())
            {
                streamed_deltas.push_str(delta);
            }
        }
        if saw_stream_event {
            return Ok(streamed_deltas);
        }
        Ok(stdout.to_string())
    }

    fn call_llm_with_mode(
        settings: &AiSettings,
        system: &str,
        user: &str,
        mode: LlmOutputMode,
        cancel: &AtomicBool,
    ) -> std::result::Result<AiOutput, AiError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        match settings.provider {
            AiProviderKind::GeminiAgy => {
                Self::call_agy_cli(settings, system, user, mode, None, cancel)
            }
            AiProviderKind::GeminiApi => {
                let api_key = settings.api_key.trim();
                if api_key.is_empty() {
                    return Err(AiError::MissingApiKey {
                        provider: AiProviderKind::GeminiApi,
                    });
                }
                let url = settings.effective_chat_url();
                let body = serde_json::json!({
                    "system_instruction": { "parts": [{ "text": system }] },
                    "contents": [{ "role": "user", "parts": [{ "text": user }] }]
                });
                let resp = Self::send_json_with_retry(
                    AiProviderKind::GeminiApi,
                    settings,
                    &url,
                    &[("x-goog-api-key", api_key)],
                    &body,
                    cancel,
                )?;
                let parts = resp
                    .get("candidates")
                    .and_then(|c| c.get(0))
                    .and_then(|c| c.get("content"))
                    .and_then(|c| c.get("parts"))
                    .and_then(|p| p.as_array())
                    .ok_or_else(|| AiError::ParseResponse {
                        provider: AiProviderKind::GeminiApi,
                        detail: "Missing candidates[0].content.parts array".to_string(),
                    })?;
                let joined_text = parts
                    .iter()
                    .filter(|p| !p.get("thought").and_then(|t| t.as_bool()).unwrap_or(false))
                    .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
                    .collect::<Vec<_>>()
                    .join("\n");
                let cleaned = Self::format_llm_output(&joined_text, mode);
                if cleaned.trim().is_empty() {
                    return Err(AiError::EmptyResponse {
                        provider: AiProviderKind::GeminiApi,
                    });
                }
                Ok(cleaned)
            }
            AiProviderKind::Ollama => {
                let model = if settings.model.trim().is_empty() {
                    AiProviderKind::Ollama.default_model()
                } else {
                    settings.model.trim()
                };
                let url = settings.effective_chat_url();
                let body = serde_json::json!({
                    "model": model,
                    "stream": false,
                    "messages": [
                        { "role": "system", "content": system },
                        { "role": "user", "content": user }
                    ]
                });
                let resp = Self::send_json_with_retry(
                    AiProviderKind::Ollama,
                    settings,
                    &url,
                    &[],
                    &body,
                    cancel,
                )?;
                let raw_text = resp
                    .get("message")
                    .and_then(|m| m.get("content"))
                    .and_then(|c| c.as_str())
                    .or_else(|| resp.get("response").and_then(|r| r.as_str()))
                    .ok_or_else(|| AiError::ParseResponse {
                        provider: AiProviderKind::Ollama,
                        detail: "Missing message.content or response field".to_string(),
                    })?;
                let cleaned = Self::format_llm_output(raw_text, mode);
                if cleaned.trim().is_empty() {
                    return Err(AiError::EmptyResponse {
                        provider: AiProviderKind::Ollama,
                    });
                }
                Ok(cleaned)
            }
            AiProviderKind::OpenAi | AiProviderKind::Mistral => {
                let api_key = settings.api_key.trim();
                if api_key.is_empty() {
                    return Err(AiError::MissingApiKey {
                        provider: settings.provider,
                    });
                }
                let model = if settings.model.trim().is_empty() {
                    settings.provider.default_model()
                } else {
                    settings.model.trim()
                };
                let url = settings.effective_chat_url();
                let body = serde_json::json!({
                    "model": model,
                    "messages": [
                        { "role": "system", "content": system },
                        { "role": "user", "content": user }
                    ]
                });
                let bearer = format!("Bearer {api_key}");
                let resp = Self::send_json_with_retry(
                    settings.provider,
                    settings,
                    &url,
                    &[("Authorization", &bearer)],
                    &body,
                    cancel,
                )?;
                let content_val = resp
                    .get("choices")
                    .and_then(|c| c.get(0))
                    .and_then(|c| c.get("message"))
                    .and_then(|m| m.get("content"));
                let raw_text = if let Some(s) = content_val.and_then(|v| v.as_str()) {
                    s.to_string()
                } else if let Some(parts) = content_val.and_then(|v| v.as_array()) {
                    parts
                        .iter()
                        .filter_map(|p| {
                            if p.get("type").and_then(|t| t.as_str()) == Some("text") {
                                p.get("text").and_then(|t| t.as_str())
                            } else {
                                None
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                } else {
                    return Err(AiError::ParseResponse {
                        provider: settings.provider,
                        detail: "Missing choices[0].message.content".to_string(),
                    });
                };
                let cleaned = Self::format_llm_output(&raw_text, mode);
                if cleaned.trim().is_empty() {
                    return Err(AiError::EmptyResponse {
                        provider: settings.provider,
                    });
                }
                Ok(cleaned)
            }
            AiProviderKind::Anthropic => {
                let api_key = settings.api_key.trim();
                if api_key.is_empty() {
                    return Err(AiError::MissingApiKey {
                        provider: AiProviderKind::Anthropic,
                    });
                }
                let model = if settings.model.trim().is_empty() {
                    AiProviderKind::Anthropic.default_model()
                } else {
                    settings.model.trim()
                };
                let url = settings.effective_chat_url();
                let body = serde_json::json!({
                    "model": model,
                    "max_tokens": 4096,
                    "system": system,
                    "messages": [
                        { "role": "user", "content": user }
                    ]
                });
                let resp = Self::send_json_with_retry(
                    AiProviderKind::Anthropic,
                    settings,
                    &url,
                    &[("x-api-key", api_key), ("anthropic-version", "2023-06-01")],
                    &body,
                    cancel,
                )?;
                let blocks = resp
                    .get("content")
                    .and_then(|c| c.as_array())
                    .ok_or_else(|| AiError::ParseResponse {
                        provider: AiProviderKind::Anthropic,
                        detail: "Missing content array".to_string(),
                    })?;
                let joined_text = blocks
                    .iter()
                    .filter(|b| {
                        b.get("type").and_then(|t| t.as_str()).is_none_or(|t| t == "text")
                    })
                    .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
                    .collect::<Vec<_>>()
                    .join("\n");
                let cleaned = Self::format_llm_output(&joined_text, mode);
                if cleaned.trim().is_empty() {
                    return Err(AiError::EmptyResponse {
                        provider: AiProviderKind::Anthropic,
                    });
                }
                Ok(cleaned)
            }
        }
    }
}

#[cfg(test)]
mod tests;
