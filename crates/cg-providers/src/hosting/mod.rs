#[cfg(test)]
pub(crate) mod azure_devops;
#[cfg(not(test))]
mod azure_devops;
#[cfg(test)]
pub(crate) mod bitbucket;
#[cfg(not(test))]
mod bitbucket;
mod github_gitea;
#[cfg(test)]
pub(crate) mod gitlab;
#[cfg(not(test))]
mod gitlab;

use std::path::Path;

use anyhow::Result;
use cg_core::{HostingAccount, HostingProviderKind};

use crate::{
    CiCheckRun, HostingVerifyResult, InlineReviewDraft, MergeStrategy, PrChangedFile, PrCommitItem,
    PrReviewEvent, PullRequestItem, RemoteIssueItem, RemoteRepositoryItem, ReviewComment,
};

fn require_token(account: &HostingAccount) -> Result<&str> {
    let token = account.token.trim();
    if token.is_empty() {
        anyhow::bail!("No token configured for {}", account.provider_name);
    }
    Ok(token)
}

fn host_base_and_domain(account: &HostingAccount, kind: HostingProviderKind) -> (String, String) {
    let host_base = if account.host_url.trim().is_empty() {
        kind.default_host_url().to_string()
    } else {
        account.host_url.trim().trim_end_matches('/').to_string()
    };
    let host_domain = host_base
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .split('/')
        .next()
        .unwrap_or("github.com")
        .to_string();
    (host_base, host_domain)
}

pub(crate) fn try_detect_cli_or_env_token(
    kind: HostingProviderKind,
    host_url: &str,
) -> Option<(String, String)> {
    match kind {
        HostingProviderKind::GitHub => {
            for env_var in ["GH_TOKEN", "GITHUB_TOKEN"] {
                if let Ok(val) = std::env::var(env_var)
                    && !val.trim().is_empty()
                {
                    return Some((val.trim().to_string(), format!("env ${env_var}")));
                }
            }
            let host = host_url
                .trim()
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .split('/')
                .next()
                .unwrap_or("github.com");
            if let Ok(out) = std::process::Command::new("gh")
                .args(["auth", "token", "--hostname", host])
                .output()
                && out.status.success()
            {
                let tok = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !tok.is_empty() {
                    return Some((tok, format!("GitHub CLI (gh auth token @ {host})")));
                }
            }
        }
        HostingProviderKind::GitLab => {
            for env_var in ["GITLAB_TOKEN", "GL_TOKEN", "GITLAB_PRIVATE_TOKEN"] {
                if let Ok(val) = std::env::var(env_var)
                    && !val.trim().is_empty()
                {
                    return Some((val.trim().to_string(), format!("env ${env_var}")));
                }
            }
            if let Ok(out) = std::process::Command::new("glab")
                .args(["config", "get", "token"])
                .output()
                && out.status.success()
            {
                let tok = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !tok.is_empty() {
                    return Some((tok, "GitLab CLI (glab config)".to_string()));
                }
            }
        }
        HostingProviderKind::Bitbucket => {
            for env_var in ["BITBUCKET_TOKEN", "BITBUCKET_APP_PASSWORD"] {
                if let Ok(val) = std::env::var(env_var)
                    && !val.trim().is_empty()
                {
                    return Some((val.trim().to_string(), format!("env ${env_var}")));
                }
            }
        }
        HostingProviderKind::GiteaForgejo | HostingProviderKind::Codeberg => {
            for env_var in ["GITEA_TOKEN", "FORGEJO_TOKEN", "CODEBERG_TOKEN"] {
                if let Ok(val) = std::env::var(env_var)
                    && !val.trim().is_empty()
                {
                    return Some((val.trim().to_string(), format!("env ${env_var}")));
                }
            }
        }
        HostingProviderKind::AzureDevOps => {
            for env_var in ["AZURE_DEVOPS_EXT_PAT", "SYSTEM_ACCESSTOKEN", "AZDO_PAT"] {
                if let Ok(val) = std::env::var(env_var)
                    && !val.trim().is_empty()
                {
                    return Some((val.trim().to_string(), format!("env ${env_var}")));
                }
            }
        }
        HostingProviderKind::SelfHostedGit => {}
    }

    let host_domain = host_url
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .split('/')
        .next()
        .unwrap_or("");
    if !host_domain.is_empty()
        && let Ok(home) = std::env::var("HOME")
    {
        let cred_path = Path::new(&home).join(".git-credentials");
        if let Ok(contents) = std::fs::read_to_string(cred_path) {
            for line in contents.lines() {
                let l = line.trim();
                if l.contains(host_domain)
                    && let Some(after_scheme) = l.split("://").nth(1)
                    && let Some((userinfo, _)) = after_scheme.split_once('@')
                    && let Some((_user, pass)) = userinfo.split_once(':')
                    && !pass.is_empty()
                {
                    return Some((pass.to_string(), "~/.git-credentials".to_string()));
                }
            }
        }
    }

    None
}

pub(crate) fn verify_account_connection(account: &HostingAccount) -> Result<HostingVerifyResult> {
    let token = account.token.trim();
    if token.is_empty() {
        anyhow::bail!("Token is empty. Generate or paste a token first.");
    }
    let kind = account.effective_kind();
    let api_base = kind.default_api_url(&account.host_url);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => {
            github_gitea::verify_connection(kind, &api_base, token)
        }
        HostingProviderKind::GitLab => gitlab::verify_connection(&api_base, token),
        HostingProviderKind::Bitbucket => bitbucket::verify_connection(account, &api_base, token),
        HostingProviderKind::AzureDevOps => {
            azure_devops::verify_connection(account, &api_base, token)
        }
    }
}

pub(crate) fn fetch_pull_requests(
    account: &HostingAccount,
    repo_slug: &str,
) -> Result<Vec<PullRequestItem>> {
    let token = require_token(account)?;
    let kind = account.effective_kind();
    let api_base = kind.default_api_url(&account.host_url);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => {
            github_gitea::fetch_pull_requests(kind, &api_base, token, repo_slug)
        }
        HostingProviderKind::GitLab => gitlab::fetch_pull_requests(&api_base, token, repo_slug),
        HostingProviderKind::Bitbucket => {
            bitbucket::fetch_pull_requests(account, &api_base, token, repo_slug)
        }
        HostingProviderKind::AzureDevOps => {
            azure_devops::fetch_pull_requests(account, &api_base, token, repo_slug)
        }
    }
}

pub(crate) fn create_pull_request(
    account: &HostingAccount,
    repo_slug: &str,
    title: &str,
    source_branch: &str,
    target_branch: &str,
    description: &str,
) -> Result<PullRequestItem> {
    let token = require_token(account)?;
    let kind = account.effective_kind();
    let api_base = kind.default_api_url(&account.host_url);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => github_gitea::create_pull_request(
            kind,
            &api_base,
            token,
            repo_slug,
            title,
            source_branch,
            target_branch,
            description,
        ),
        HostingProviderKind::GitLab => gitlab::create_pull_request(
            &api_base,
            token,
            repo_slug,
            title,
            source_branch,
            target_branch,
            description,
        ),
        HostingProviderKind::Bitbucket => bitbucket::create_pull_request(
            account,
            &api_base,
            token,
            repo_slug,
            title,
            source_branch,
            target_branch,
            description,
        ),
        HostingProviderKind::AzureDevOps => azure_devops::create_pull_request(
            account,
            &api_base,
            token,
            repo_slug,
            title,
            source_branch,
            target_branch,
            description,
        ),
    }
}

pub(crate) fn approve_pull_request(
    account: &HostingAccount,
    repo_slug: &str,
    pr_number: u64,
) -> Result<()> {
    let token = require_token(account)?;
    let kind = account.effective_kind();
    let api_base = kind.default_api_url(&account.host_url);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => {
            github_gitea::approve_pull_request(kind, &api_base, token, repo_slug, pr_number)
        }
        HostingProviderKind::GitLab => {
            gitlab::approve_pull_request(&api_base, token, repo_slug, pr_number)
        }
        HostingProviderKind::Bitbucket => {
            bitbucket::approve_pull_request(account, &api_base, token, repo_slug, pr_number)
        }
        HostingProviderKind::AzureDevOps => {
            azure_devops::approve_pull_request(account, &api_base, token, repo_slug, pr_number)
        }
    }
}

pub(crate) fn request_changes_pull_request(
    account: &HostingAccount,
    repo_slug: &str,
    pr_number: u64,
    body: &str,
) -> Result<()> {
    let token = require_token(account)?;
    let kind = account.effective_kind();
    let api_base = kind.default_api_url(&account.host_url);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => github_gitea::request_changes_pull_request(
            kind, &api_base, token, repo_slug, pr_number, body,
        ),
        HostingProviderKind::GitLab => {
            gitlab::request_changes_pull_request(&api_base, token, repo_slug, pr_number, body)
        }
        HostingProviderKind::Bitbucket => bitbucket::request_changes_pull_request(
            account, &api_base, token, repo_slug, pr_number, body,
        ),
        HostingProviderKind::AzureDevOps => azure_devops::request_changes_pull_request(
            account, &api_base, token, repo_slug, pr_number, body,
        ),
    }
}

pub(crate) fn merge_pull_request(
    account: &HostingAccount,
    repo_slug: &str,
    pr_number: u64,
    squash: bool,
) -> Result<()> {
    let strategy = if squash {
        MergeStrategy::Squash
    } else {
        MergeStrategy::Merge
    };
    merge_pull_request_with_strategy(account, repo_slug, pr_number, strategy)
}

pub(crate) fn merge_pull_request_with_strategy(
    account: &HostingAccount,
    repo_slug: &str,
    pr_number: u64,
    strategy: MergeStrategy,
) -> Result<()> {
    let token = require_token(account)?;
    let kind = account.effective_kind();
    let api_base = kind.default_api_url(&account.host_url);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => github_gitea::merge_pull_request(
            kind, &api_base, token, repo_slug, pr_number, strategy,
        ),
        HostingProviderKind::GitLab => {
            gitlab::merge_pull_request(&api_base, token, repo_slug, pr_number, strategy)
        }
        HostingProviderKind::Bitbucket => {
            bitbucket::merge_pull_request(account, &api_base, token, repo_slug, pr_number, strategy)
        }
        HostingProviderKind::AzureDevOps => azure_devops::merge_pull_request(
            account, &api_base, token, repo_slug, pr_number, strategy,
        ),
    }
}

pub(crate) fn close_pull_request(
    account: &HostingAccount,
    repo_slug: &str,
    pr_number: u64,
) -> Result<()> {
    let token = require_token(account)?;
    let kind = account.effective_kind();
    let api_base = kind.default_api_url(&account.host_url);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => {
            github_gitea::close_pull_request(kind, &api_base, token, repo_slug, pr_number)
        }
        HostingProviderKind::GitLab => {
            gitlab::close_pull_request(&api_base, token, repo_slug, pr_number)
        }
        HostingProviderKind::Bitbucket => {
            bitbucket::close_pull_request(account, &api_base, token, repo_slug, pr_number)
        }
        HostingProviderKind::AzureDevOps => {
            azure_devops::close_pull_request(account, &api_base, token, repo_slug, pr_number)
        }
    }
}

pub(crate) fn fetch_pr_comments(
    account: &HostingAccount,
    repo_slug: &str,
    pr_number: u64,
) -> Result<Vec<ReviewComment>> {
    let token = require_token(account)?;
    let kind = account.effective_kind();
    let api_base = kind.default_api_url(&account.host_url);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => {
            github_gitea::fetch_pr_comments(kind, &api_base, token, repo_slug, pr_number)
        }
        HostingProviderKind::GitLab => {
            gitlab::fetch_pr_comments(&api_base, token, repo_slug, pr_number)
        }
        HostingProviderKind::Bitbucket => {
            bitbucket::fetch_pr_comments(account, &api_base, token, repo_slug, pr_number)
        }
        HostingProviderKind::AzureDevOps => {
            azure_devops::fetch_pr_comments(account, &api_base, token, repo_slug, pr_number)
        }
    }
}

pub(crate) fn add_pr_comment(
    account: &HostingAccount,
    repo_slug: &str,
    pr_number: u64,
    file_path: &str,
    line: usize,
    body: &str,
) -> Result<()> {
    let token = require_token(account)?;
    if !file_path.trim().is_empty() && file_path.trim().trim_start_matches('/').is_empty() {
        anyhow::bail!("Inline review comment file_path cannot be empty");
    }
    let kind = account.effective_kind();
    let api_base = kind.default_api_url(&account.host_url);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => github_gitea::add_pr_comment(
            kind, &api_base, token, repo_slug, pr_number, file_path, line, body,
        ),
        HostingProviderKind::GitLab => {
            gitlab::add_pr_comment(&api_base, token, repo_slug, pr_number, file_path, line, body)
        }
        HostingProviderKind::Bitbucket => bitbucket::add_pr_comment(
            account, &api_base, token, repo_slug, pr_number, file_path, line, body,
        ),
        HostingProviderKind::AzureDevOps => azure_devops::add_pr_comment(
            account, &api_base, token, repo_slug, pr_number, file_path, line, body,
        ),
    }
}

pub(crate) fn submit_pr_review(
    account: &HostingAccount,
    repo_slug: &str,
    pr_number: u64,
    event: PrReviewEvent,
    body: &str,
    inline_comments: &[InlineReviewDraft],
) -> Result<()> {
    let token = require_token(account)?;
    for draft in inline_comments {
        if draft.file_path.trim().trim_start_matches('/').is_empty() {
            anyhow::bail!("Inline review comment file_path cannot be empty");
        }
        if draft.body.trim().is_empty() {
            anyhow::bail!("Inline review comment body cannot be empty");
        }
    }
    if event == PrReviewEvent::Comment && body.trim().is_empty() && inline_comments.is_empty() {
        anyhow::bail!("Review comment body or inline comments cannot be empty");
    }
    let kind = account.effective_kind();
    let api_base = kind.default_api_url(&account.host_url);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => github_gitea::submit_pr_review(
            kind,
            &api_base,
            token,
            repo_slug,
            pr_number,
            event,
            body,
            inline_comments,
        ),
        HostingProviderKind::GitLab => gitlab::submit_pr_review(
            &api_base,
            token,
            repo_slug,
            pr_number,
            event,
            body,
            inline_comments,
        ),
        HostingProviderKind::Bitbucket => bitbucket::submit_pr_review(
            account,
            &api_base,
            token,
            repo_slug,
            pr_number,
            event,
            body,
            inline_comments,
        ),
        HostingProviderKind::AzureDevOps => azure_devops::submit_pr_review(
            account,
            &api_base,
            token,
            repo_slug,
            pr_number,
            event,
            body,
            inline_comments,
        ),
    }
}

pub(crate) fn reply_to_pr_comment(
    account: &HostingAccount,
    repo_slug: &str,
    pr_number: u64,
    thread_or_comment_id: &str,
    body: &str,
) -> Result<ReviewComment> {
    let token = require_token(account)?;
    if thread_or_comment_id.trim().is_empty() {
        anyhow::bail!("Reply target comment/thread ID cannot be empty");
    }
    if body.trim().is_empty() {
        anyhow::bail!("Reply comment body cannot be empty");
    }
    let kind = account.effective_kind();
    let api_base = kind.default_api_url(&account.host_url);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => github_gitea::reply_to_pr_comment(
            kind,
            &api_base,
            token,
            repo_slug,
            pr_number,
            thread_or_comment_id,
            body,
        ),
        HostingProviderKind::GitLab => gitlab::reply_to_pr_comment(
            &api_base,
            token,
            repo_slug,
            pr_number,
            thread_or_comment_id,
            body,
        ),
        HostingProviderKind::Bitbucket => bitbucket::reply_to_pr_comment(
            account,
            &api_base,
            token,
            repo_slug,
            pr_number,
            thread_or_comment_id,
            body,
        ),
        HostingProviderKind::AzureDevOps => azure_devops::reply_to_pr_comment(
            account,
            &api_base,
            token,
            repo_slug,
            pr_number,
            thread_or_comment_id,
            body,
        ),
    }
}

pub(crate) fn update_pull_request(
    account: &HostingAccount,
    repo_slug: &str,
    pr_number: u64,
    title: Option<&str>,
    body: Option<&str>,
    target_branch: Option<&str>,
) -> Result<PullRequestItem> {
    let token = require_token(account)?;
    if title.is_none() && body.is_none() && target_branch.is_none() {
        anyhow::bail!("At least one of title, body, or target_branch must be provided");
    }
    if title.is_some_and(|t| t.trim().is_empty()) {
        anyhow::bail!("Pull request title cannot be empty");
    }
    if target_branch.is_some_and(|b| b.trim().is_empty()) {
        anyhow::bail!("Target branch cannot be empty");
    }
    let kind = account.effective_kind();
    let api_base = kind.default_api_url(&account.host_url);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => github_gitea::update_pull_request(
            kind,
            &api_base,
            token,
            repo_slug,
            pr_number,
            title,
            body,
            target_branch,
        ),
        HostingProviderKind::GitLab => gitlab::update_pull_request(
            &api_base,
            token,
            repo_slug,
            pr_number,
            title,
            body,
            target_branch,
        ),
        HostingProviderKind::Bitbucket => bitbucket::update_pull_request(
            account,
            &api_base,
            token,
            repo_slug,
            pr_number,
            title,
            body,
            target_branch,
        ),
        HostingProviderKind::AzureDevOps => azure_devops::update_pull_request(
            account,
            &api_base,
            token,
            repo_slug,
            pr_number,
            title,
            body,
            target_branch,
        ),
    }
}

pub(crate) fn fetch_pr_commits(
    account: &HostingAccount,
    repo_slug: &str,
    pr_number: u64,
) -> Result<Vec<PrCommitItem>> {
    let token = require_token(account)?;
    let kind = account.effective_kind();
    let api_base = kind.default_api_url(&account.host_url);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => {
            github_gitea::fetch_pr_commits(kind, &api_base, token, repo_slug, pr_number)
        }
        HostingProviderKind::GitLab => {
            gitlab::fetch_pr_commits(&api_base, token, repo_slug, pr_number)
        }
        HostingProviderKind::Bitbucket => {
            bitbucket::fetch_pr_commits(account, &api_base, token, repo_slug, pr_number)
        }
        HostingProviderKind::AzureDevOps => {
            azure_devops::fetch_pr_commits(account, &api_base, token, repo_slug, pr_number)
        }
    }
}

pub(crate) fn fetch_pr_diff(
    account: &HostingAccount,
    repo_slug: &str,
    pr_number: u64,
) -> Result<Vec<PrChangedFile>> {
    let token = require_token(account)?;
    let kind = account.effective_kind();
    let api_base = kind.default_api_url(&account.host_url);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => {
            github_gitea::fetch_pr_diff(kind, &api_base, token, repo_slug, pr_number)
        }
        HostingProviderKind::GitLab => {
            gitlab::fetch_pr_diff(&api_base, token, repo_slug, pr_number)
        }
        HostingProviderKind::Bitbucket => {
            bitbucket::fetch_pr_diff(account, &api_base, token, repo_slug, pr_number)
        }
        HostingProviderKind::AzureDevOps => {
            azure_devops::fetch_pr_diff(account, &api_base, token, repo_slug, pr_number)
        }
    }
}

pub(crate) fn fetch_ci_checks(
    account: &HostingAccount,
    repo_slug: &str,
    pr_number: u64,
) -> Result<Vec<CiCheckRun>> {
    let token = require_token(account)?;
    let kind = account.effective_kind();
    let api_base = kind.default_api_url(&account.host_url);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => {
            github_gitea::fetch_ci_checks(kind, &api_base, token, repo_slug, pr_number)
        }
        HostingProviderKind::GitLab => {
            gitlab::fetch_ci_checks(&api_base, token, repo_slug, pr_number)
        }
        HostingProviderKind::Bitbucket => {
            bitbucket::fetch_ci_checks(account, &api_base, token, repo_slug, pr_number)
        }
        HostingProviderKind::AzureDevOps => {
            azure_devops::fetch_ci_checks(account, &api_base, token, repo_slug, pr_number)
        }
    }
}

pub(crate) fn list_issues(account: &HostingAccount, repo_slug: &str) -> Result<Vec<RemoteIssueItem>> {
    let token = require_token(account)?;
    let kind = account.effective_kind();
    let api_base = kind.default_api_url(&account.host_url);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => {
            github_gitea::list_issues(kind, &api_base, token, repo_slug)
        }
        HostingProviderKind::GitLab => gitlab::list_issues(&api_base, token, repo_slug),
        HostingProviderKind::Bitbucket => {
            bitbucket::list_issues(account, &api_base, token, repo_slug)
        }
        HostingProviderKind::AzureDevOps => {
            azure_devops::list_issues(account, &api_base, token, repo_slug)
        }
    }
}

pub(crate) fn create_issue(
    account: &HostingAccount,
    repo_slug: &str,
    title: &str,
    body: &str,
) -> Result<RemoteIssueItem> {
    let token = require_token(account)?;
    let kind = account.effective_kind();
    let api_base = kind.default_api_url(&account.host_url);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => {
            github_gitea::create_issue(kind, &api_base, token, repo_slug, title, body)
        }
        HostingProviderKind::GitLab => gitlab::create_issue(&api_base, token, repo_slug, title, body),
        HostingProviderKind::Bitbucket => {
            bitbucket::create_issue(account, &api_base, token, repo_slug, title, body)
        }
        HostingProviderKind::AzureDevOps => {
            azure_devops::create_issue(account, &api_base, token, repo_slug, title, body)
        }
    }
}

pub(crate) fn close_issue(
    account: &HostingAccount,
    repo_slug: &str,
    issue_number: u64,
) -> Result<()> {
    let token = require_token(account)?;
    let kind = account.effective_kind();
    let api_base = kind.default_api_url(&account.host_url);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => {
            github_gitea::close_issue(kind, &api_base, token, repo_slug, issue_number)
        }
        HostingProviderKind::GitLab => gitlab::close_issue(&api_base, token, repo_slug, issue_number),
        HostingProviderKind::Bitbucket => {
            bitbucket::close_issue(account, &api_base, token, repo_slug, issue_number)
        }
        HostingProviderKind::AzureDevOps => {
            azure_devops::close_issue(account, &api_base, token, repo_slug, issue_number)
        }
    }
}

pub(crate) fn create_remote_branch(
    account: &HostingAccount,
    repo_slug: &str,
    branch_name: &str,
    from_ref: &str,
) -> Result<()> {
    let token = require_token(account)?;
    let kind = account.effective_kind();
    let api_base = kind.default_api_url(&account.host_url);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => github_gitea::create_remote_branch(
            kind, &api_base, token, repo_slug, branch_name, from_ref,
        ),
        HostingProviderKind::GitLab => {
            gitlab::create_remote_branch(&api_base, token, repo_slug, branch_name, from_ref)
        }
        HostingProviderKind::Bitbucket => bitbucket::create_remote_branch(
            account, &api_base, token, repo_slug, branch_name, from_ref,
        ),
        HostingProviderKind::AzureDevOps => azure_devops::create_remote_branch(
            account, &api_base, token, repo_slug, branch_name, from_ref,
        ),
    }
}

pub(crate) fn create_remote_repository(
    account: &HostingAccount,
    name: &str,
    description: &str,
    private: bool,
) -> Result<RemoteRepositoryItem> {
    let token = require_token(account)?;
    let kind = account.effective_kind();
    let (host_base, host_domain) = host_base_and_domain(account, kind);
    let api_base = kind.default_api_url(&host_base);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => github_gitea::create_remote_repository(
            kind,
            &api_base,
            &host_base,
            &host_domain,
            token,
            name,
            description,
            private,
        ),
        HostingProviderKind::GitLab => gitlab::create_remote_repository(
            &api_base,
            &host_base,
            &host_domain,
            token,
            name,
            description,
            private,
        ),
        HostingProviderKind::Bitbucket => bitbucket::create_remote_repository(
            account,
            &api_base,
            &host_base,
            token,
            name,
            description,
            private,
        ),
        HostingProviderKind::AzureDevOps => azure_devops::create_remote_repository(
            account,
            &api_base,
            &host_base,
            token,
            name,
            description,
            private,
        ),
    }
}

pub(crate) fn list_user_repositories(account: &HostingAccount) -> Result<Vec<RemoteRepositoryItem>> {
    let kind = account.effective_kind();
    let token = account.token.trim();
    if token.is_empty() {
        anyhow::bail!("Missing token for {} account", kind.label());
    }
    let (host_base, host_domain) = host_base_and_domain(account, kind);
    let api_base = kind.default_api_url(&host_base);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => {
            github_gitea::list_user_repositories(kind, &api_base, &host_base, &host_domain, token)
        }
        HostingProviderKind::GitLab => {
            gitlab::list_user_repositories(&api_base, &host_base, &host_domain, token)
        }
        HostingProviderKind::Bitbucket => {
            bitbucket::list_user_repositories(account, &api_base, &host_base, token)
        }
        HostingProviderKind::AzureDevOps => {
            azure_devops::list_user_repositories(account, &api_base, &host_base, token)
        }
    }
}

pub(crate) fn search_provider_repositories(
    account: &HostingAccount,
    query: &str,
) -> Result<Vec<RemoteRepositoryItem>> {
    let kind = account.effective_kind();
    let token = account.token.trim();
    let (host_base, host_domain) = host_base_and_domain(account, kind);
    let api_base = kind.default_api_url(&host_base);
    match kind {
        HostingProviderKind::GitHub
        | HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => github_gitea::search_provider_repositories(
            kind,
            &api_base,
            &host_base,
            &host_domain,
            token,
            query,
        ),
        HostingProviderKind::GitLab => {
            gitlab::search_provider_repositories(&api_base, &host_base, &host_domain, token, query)
        }
        HostingProviderKind::Bitbucket => {
            bitbucket::search_provider_repositories(account, &api_base, &host_base, token, query)
        }
        HostingProviderKind::AzureDevOps => {
            azure_devops::search_provider_repositories(account, &api_base, &host_base, token, query)
        }
    }
}

#[cfg(any(test, feature = "demo"))]
pub(crate) fn sample_pull_requests() -> Vec<PullRequestItem> {
    use crate::{CiCheckStatus, PullRequestState};
    vec![
        PullRequestItem {
            number: 42,
            title: "feat(graph): GPU-accelerated 16-lane Bezier DAG renderer".to_string(),
            author: "alex-rivera".to_string(),
            source_branch: "feature/deepgit-blame".to_string(),
            target_branch: "develop".to_string(),
            state: PullRequestState::Open,
            ci_status: CiCheckStatus::Success,
            updated_at: "12m ago".to_string(),
            description: "Implements SmartGit 26.1's 16-lane color palette (`#D99077`..`#E67E87`), regex Ref Grouping (`ttpGroupPatterns`), and virtualized row rendering.".to_string(),
            comments: vec![ReviewComment {
                id: Some(1),
                thread_id: Some("1".to_string()),
                in_reply_to: None,
                side: Some("RIGHT".to_string()),
                author: "elena-m".to_string(),
                file_path: "src/graph.rs".to_string(),
                line: 14,
                body: "Love how smooth the Bezier merge connectors look in Dark mode!".to_string(),
                created_at: "8m ago".to_string(),
            }],
        },
        PullRequestItem {
            number: 43,
            title: "feat(ai): multi-provider AI commit composer & diff explainer".to_string(),
            author: "marco-v".to_string(),
            source_branch: "feature/ai-assistant".to_string(),
            target_branch: "develop".to_string(),
            state: PullRequestState::Draft,
            ci_status: CiCheckStatus::Running,
            updated_at: "35m ago".to_string(),
            description: "Adds native support for OpenAI (`gpt-5.4-mini`), Anthropic (`claude-sonnet-4-6`), Mistral (`mistral-small-latest`), and local Ollama models.".to_string(),
            comments: vec![],
        },
        PullRequestItem {
            number: 39,
            title: "feat(conflict-solver): 3-way merge view with 4 selectable layouts".to_string(),
            author: "alex-rivera".to_string(),
            source_branch: "feature/conflict-solver".to_string(),
            target_branch: "main".to_string(),
            state: PullRequestState::Merged,
            ci_status: CiCheckStatus::Success,
            updated_at: "2d ago".to_string(),
            description: "Adds 1-click Ours/Theirs/Both conflict resolution and direct Index staging.".to_string(),
            comments: vec![],
        },
    ]
}
