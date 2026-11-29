use anyhow::{Result, bail};
use cg_core::{HostingAccount, HostingProviderKind};

use crate::http::{AuthHeader, base64_encode, map_ureq_error, percent_encode, send_request_raw};
use crate::{
    CiCheckRun, CiCheckStatus, HostingVerifyResult, MergeStrategy, PrChangedFile, PrCommitItem,
    PullRequestItem, PullRequestState, RemoteIssueItem, RemoteRepositoryItem, ReviewComment,
};

fn azure_basic_b64(token: &str) -> String {
    base64_encode(format!(":{token}").as_bytes())
}

/// Parse an Azure DevOps slug into `(org, project, repo)`.
/// Supports:
/// - `org/project/_git/repo`
/// - `org/project/repo`
/// - `project/repo` (with `org` coming from `account.username` or `api_base` path)
fn parse_azure_slug(
    account: &HostingAccount,
    api_base: &str,
    repo_slug: &str,
) -> Result<(String, String, String)> {
    let clean = repo_slug.trim().trim_matches('/');
    let segs: Vec<&str> = clean.split('/').filter(|s| !s.is_empty()).collect();
    if segs.len() >= 4 && segs[2].eq_ignore_ascii_case("_git") {
        return Ok((
            segs[0].to_string(),
            segs[1].to_string(),
            segs[3].to_string(),
        ));
    }
    if segs.len() >= 3 && segs[1].eq_ignore_ascii_case("_git") {
        let org = extract_org_from_base_or_user(account, api_base)?;
        return Ok((org, segs[0].to_string(), segs[2].to_string()));
    }
    if segs.len() == 3 {
        return Ok((
            segs[0].to_string(),
            segs[1].to_string(),
            segs[2].to_string(),
        ));
    }
    if segs.len() == 2 {
        let org = extract_org_from_base_or_user(account, api_base)?;
        return Ok((org, segs[0].to_string(), segs[1].to_string()));
    }
    bail!(
        "Expected Azure DevOps repository slug 'org/project/_git/repo' or 'org/project/repo', got '{repo_slug}'"
    )
}

fn extract_org_from_base_or_user(account: &HostingAccount, api_base: &str) -> Result<String> {
    if let Some(after_scheme) = api_base.split("://").nth(1) {
        let parts: Vec<&str> = after_scheme.split('/').filter(|s| !s.is_empty()).collect();
        if parts.len() >= 2 {
            return Ok(parts[1].to_string());
        }
    }
    let user = account.username.trim();
    if !user.is_empty() {
        return Ok(user.to_string());
    }
    bail!("Configure Azure DevOps Organization in Host URL (https://dev.azure.com/<org>) or Username field.")
}

fn azure_org_root(account: &HostingAccount, api_base: &str, org: &str) -> String {
    let base = api_base.trim().trim_end_matches('/');
    let lower = base.to_ascii_lowercase();
    if lower.starts_with("http://127.0.0.1") || lower.starts_with("http://localhost") {
        return format!("{base}/{org}");
    }
    if lower.ends_with(&format!("/{}", org.to_ascii_lowercase())) {
        base.to_string()
    } else if !account.host_url.trim().is_empty()
        && account
            .host_url
            .trim()
            .trim_end_matches('/')
            .to_ascii_lowercase()
            .ends_with(&format!("/{}", org.to_ascii_lowercase()))
    {
        account.host_url.trim().trim_end_matches('/').to_string()
    } else {
        format!("{base}/{org}")
    }
}

fn azure_request_json(
    method: &str,
    url: &str,
    token: &str,
    body: Option<&serde_json::Value>,
) -> Result<serde_json::Value> {
    let b64 = azure_basic_b64(token);
    let resp = send_request_raw(
        method,
        url,
        Some("application/json"),
        &AuthHeader::Basic(&b64),
        body,
        12,
    )
    .map_err(|e| map_ureq_error("Azure DevOps", *e, token))?;
    let text = resp.into_string().unwrap_or_default();
    if text.trim().is_empty() {
        return Ok(serde_json::Value::Null);
    }
    serde_json::from_str(&text)
        .map_err(|e| anyhow::anyhow!("Azure DevOps JSON parse error: {e}"))
}

pub(crate) fn verify_connection(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
) -> Result<HostingVerifyResult> {
    let org = extract_org_from_base_or_user(account, api_base)?;
    let root = azure_org_root(account, api_base, &org);
    let url = format!("{root}/_apis/projects?api-version=7.1&$top=1");
    let json = azure_request_json("GET", &url, token, None)?;
    let count = json
        .get("count")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    Ok(HostingVerifyResult {
        verified: true,
        username: org.clone(),
        display_name: format!("Azure DevOps ({org})"),
        scopes_or_info: format!("{count} project(s) accessible"),
        summary_message: format!("Connected to Azure DevOps org '{org}' ({count} projects)"),
    })
}

pub(crate) fn list_user_repositories(
    account: &HostingAccount,
    api_base: &str,
    _host_base: &str,
    token: &str,
) -> Result<Vec<RemoteRepositoryItem>> {
    let org = extract_org_from_base_or_user(account, api_base)?;
    let root = azure_org_root(account, api_base, &org);
    let url = format!("{root}/_apis/git/repositories?api-version=7.1");
    let json = azure_request_json("GET", &url, token, None)?;
    let mut items = Vec::new();
    if let Some(arr) = json.get("value").and_then(|v| v.as_array()) {
        for r in arr {
            let name = r
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let project = r
                .get("project")
                .and_then(|p| p.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("default")
                .to_string();
            let clone_url = r
                .get("remoteUrl")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let ssh_url = r
                .get("sshUrl")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let default_branch = r
                .get("defaultBranch")
                .and_then(|v| v.as_str())
                .unwrap_or("refs/heads/main")
                .trim_start_matches("refs/heads/")
                .to_string();
            let private = r
                .get("project")
                .and_then(|p| p.get("visibility"))
                .and_then(|v| v.as_str())
                .is_none_or(|vis| vis != "public");
            items.push(RemoteRepositoryItem {
                provider_kind: HostingProviderKind::AzureDevOps,
                full_name: format!("{org}/{project}/_git/{name}"),
                name,
                owner: format!("{org}/{project}"),
                description: format!("Azure DevOps project: {project}"),
                private,
                fork: false,
                default_branch,
                language: String::new(),
                updated_at: String::new(),
                clone_url_https: clone_url,
                clone_url_ssh: ssh_url,
            });
        }
    }
    Ok(items)
}

pub(crate) fn search_provider_repositories(
    account: &HostingAccount,
    api_base: &str,
    host_base: &str,
    token: &str,
    query: &str,
) -> Result<Vec<RemoteRepositoryItem>> {
    let q = query.trim().to_ascii_lowercase();
    let all = list_user_repositories(account, api_base, host_base, token)?;
    if q.is_empty() {
        return Ok(all);
    }
    Ok(all
        .into_iter()
        .filter(|r| {
            r.full_name.to_ascii_lowercase().contains(&q)
                || r.description.to_ascii_lowercase().contains(&q)
        })
        .collect())
}

pub(crate) fn create_remote_repository(
    account: &HostingAccount,
    api_base: &str,
    _host_base: &str,
    token: &str,
    name: &str,
    _description: &str,
    private: bool,
) -> Result<RemoteRepositoryItem> {
    let org = extract_org_from_base_or_user(account, api_base)?;
    let root = azure_org_root(account, api_base, &org);
    let (project, repo_name) = name.split_once('/').unwrap_or((name, name));
    let url = format!(
        "{root}/{}/_apis/git/repositories?api-version=7.1",
        percent_encode(project)
    );
    let body = serde_json::json!({ "name": repo_name });
    let r = azure_request_json("POST", &url, token, Some(&body))?;
    Ok(RemoteRepositoryItem {
        provider_kind: HostingProviderKind::AzureDevOps,
        full_name: format!("{org}/{project}/_git/{repo_name}"),
        name: repo_name.to_string(),
        owner: format!("{org}/{project}"),
        description: String::new(),
        private,
        fork: false,
        default_branch: "main".to_string(),
        language: String::new(),
        updated_at: String::new(),
        clone_url_https: r
            .get("remoteUrl")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        clone_url_ssh: r
            .get("sshUrl")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
    })
}

pub(crate) fn fetch_pull_requests(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
) -> Result<Vec<PullRequestItem>> {
    let (org, project, repo) = parse_azure_slug(account, api_base, repo_slug)?;
    let root = azure_org_root(account, api_base, &org);
    let url = format!(
        "{root}/{}/_apis/git/repositories/{}/pullrequests?searchCriteria.status=all&api-version=7.1",
        percent_encode(&project),
        percent_encode(&repo)
    );
    let json = azure_request_json("GET", &url, token, None)?;
    let mut out = Vec::new();
    if let Some(arr) = json.get("value").and_then(|v| v.as_array()) {
        for pr in arr {
            let number = pr
                .get("pullRequestId")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let title = pr
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let description = pr
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let author = pr
                .get("createdBy")
                .and_then(|c| c.get("displayName"))
                .and_then(|v| v.as_str())
                .unwrap_or("unknown")
                .to_string();
            let source_branch = pr
                .get("sourceRefName")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .trim_start_matches("refs/heads/")
                .to_string();
            let target_branch = pr
                .get("targetRefName")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .trim_start_matches("refs/heads/")
                .to_string();
            let is_draft = pr
                .get("isDraft")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let status_str = pr
                .get("status")
                .and_then(|v| v.as_str())
                .unwrap_or("active");
            let state = if is_draft && status_str == "active" {
                PullRequestState::Draft
            } else {
                match status_str {
                    "completed" => PullRequestState::Merged,
                    "abandoned" => PullRequestState::Closed,
                    _ => PullRequestState::Open,
                }
            };
            let updated_at = pr
                .get("creationDate")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            out.push(PullRequestItem {
                number,
                title,
                author,
                source_branch,
                target_branch,
                state,
                ci_status: CiCheckStatus::Warning,
                updated_at,
                description,
                comments: Vec::new(),
            });
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn create_pull_request(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    title: &str,
    source_branch: &str,
    target_branch: &str,
    description: &str,
) -> Result<PullRequestItem> {
    let (org, project, repo) = parse_azure_slug(account, api_base, repo_slug)?;
    let root = azure_org_root(account, api_base, &org);
    let url = format!(
        "{root}/{}/_apis/git/repositories/{}/pullrequests?api-version=7.1",
        percent_encode(&project),
        percent_encode(&repo)
    );
    let body = serde_json::json!({
        "sourceRefName": format!("refs/heads/{}", source_branch.trim_start_matches("refs/heads/")),
        "targetRefName": format!("refs/heads/{}", target_branch.trim_start_matches("refs/heads/")),
        "title": title,
        "description": description,
    });
    let pr = azure_request_json("POST", &url, token, Some(&body))?;
    Ok(PullRequestItem {
        number: pr.get("pullRequestId").and_then(|v| v.as_u64()).unwrap_or(0),
        title: title.to_string(),
        author: account.username.clone(),
        source_branch: source_branch.to_string(),
        target_branch: target_branch.to_string(),
        state: PullRequestState::Open,
        ci_status: CiCheckStatus::Warning,
        updated_at: "just now".to_string(),
        description: description.to_string(),
        comments: Vec::new(),
    })
}

pub(crate) fn approve_pull_request(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<()> {
    add_pr_comment(
        account,
        api_base,
        token,
        repo_slug,
        pr_number,
        "",
        0,
        "Approved via CleverGit.",
    )
}

pub(crate) fn request_changes_pull_request(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    body: &str,
) -> Result<()> {
    let msg = if body.trim().is_empty() {
        "Changes requested via CleverGit."
    } else {
        body
    };
    add_pr_comment(account, api_base, token, repo_slug, pr_number, "", 0, msg)
}

pub(crate) fn merge_pull_request(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    strategy: MergeStrategy,
) -> Result<()> {
    let (org, project, repo) = parse_azure_slug(account, api_base, repo_slug)?;
    let root = azure_org_root(account, api_base, &org);
    let url = format!(
        "{root}/{}/_apis/git/repositories/{}/pullrequests/{pr_number}?api-version=7.1",
        percent_encode(&project),
        percent_encode(&repo)
    );
    let pr = azure_request_json("GET", &url, token, None)?;
    let last_merge_commit = pr
        .get("lastMergeSourceCommit")
        .and_then(|c| c.get("commitId"))
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let merge_strategy = match strategy {
        MergeStrategy::Squash => "squash",
        MergeStrategy::Rebase => "rebase",
        MergeStrategy::Merge => "noFastForward",
    };
    let body = serde_json::json!({
        "status": "completed",
        "lastMergeSourceCommit": { "commitId": last_merge_commit },
        "completionOptions": {
            "mergeStrategy": merge_strategy,
            "deleteSourceBranch": false
        }
    });
    azure_request_json("PATCH", &url, token, Some(&body))?;
    Ok(())
}

pub(crate) fn close_pull_request(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<()> {
    let (org, project, repo) = parse_azure_slug(account, api_base, repo_slug)?;
    let root = azure_org_root(account, api_base, &org);
    let url = format!(
        "{root}/{}/_apis/git/repositories/{}/pullrequests/{pr_number}?api-version=7.1",
        percent_encode(&project),
        percent_encode(&repo)
    );
    let body = serde_json::json!({ "status": "abandoned" });
    azure_request_json("PATCH", &url, token, Some(&body))?;
    Ok(())
}

pub(crate) fn fetch_pr_comments(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<Vec<ReviewComment>> {
    let (org, project, repo) = parse_azure_slug(account, api_base, repo_slug)?;
    let root = azure_org_root(account, api_base, &org);
    let url = format!(
        "{root}/{}/_apis/git/repositories/{}/pullrequests/{pr_number}/threads?api-version=7.1",
        percent_encode(&project),
        percent_encode(&repo)
    );
    let json = azure_request_json("GET", &url, token, None)?;
    let mut out = Vec::new();
    if let Some(threads) = json.get("value").and_then(|v| v.as_array()) {
        for thread in threads {
            let file_path = thread
                .get("threadContext")
                .and_then(|c| c.get("filePath"))
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .trim_start_matches('/')
                .to_string();
            let line = thread
                .get("threadContext")
                .and_then(|c| c.get("rightFileStart"))
                .and_then(|s| s.get("line"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as usize;
            if let Some(comments) = thread.get("comments").and_then(|v| v.as_array()) {
                for c in comments {
                    let body = c
                        .get("content")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    if body.is_empty() {
                        continue;
                    }
                    let author = c
                        .get("author")
                        .and_then(|a| a.get("displayName"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("unknown")
                        .to_string();
                    let created_at = c
                        .get("publishedDate")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    out.push(ReviewComment {
                        author,
                        file_path: file_path.clone(),
                        line,
                        body,
                        created_at,
                    });
                }
            }
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn add_pr_comment(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    file_path: &str,
    line: usize,
    body: &str,
) -> Result<()> {
    let (org, project, repo) = parse_azure_slug(account, api_base, repo_slug)?;
    let root = azure_org_root(account, api_base, &org);
    let url = format!(
        "{root}/{}/_apis/git/repositories/{}/pullrequests/{pr_number}/threads?api-version=7.1",
        percent_encode(&project),
        percent_encode(&repo)
    );
    let mut payload = serde_json::json!({
        "comments": [{ "parentCommentId": 0, "content": body, "commentType": 1 }],
        "status": 1
    });
    if !file_path.trim().is_empty() && line > 0 {
        payload["threadContext"] = serde_json::json!({
            "filePath": format!("/{}", file_path.trim_start_matches('/')),
            "rightFileStart": { "line": line, "offset": 1 },
            "rightFileEnd": { "line": line, "offset": 1 }
        });
    }
    azure_request_json("POST", &url, token, Some(&payload))?;
    Ok(())
}

pub(crate) fn fetch_pr_commits(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<Vec<PrCommitItem>> {
    let (org, project, repo) = parse_azure_slug(account, api_base, repo_slug)?;
    let root = azure_org_root(account, api_base, &org);
    let url = format!(
        "{root}/{}/_apis/git/repositories/{}/pullrequests/{pr_number}/commits?api-version=7.1",
        percent_encode(&project),
        percent_encode(&repo)
    );
    let json = azure_request_json("GET", &url, token, None)?;
    let mut out = Vec::new();
    if let Some(arr) = json.get("value").and_then(|v| v.as_array()) {
        for c in arr {
            let sha = c
                .get("commitId")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            out.push(PrCommitItem {
                short_sha: sha.chars().take(7).collect(),
                sha,
                message: c
                    .get("comment")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
                author: c
                    .get("author")
                    .and_then(|a| a.get("name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
                date: c
                    .get("author")
                    .and_then(|a| a.get("date"))
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
            });
        }
    }
    Ok(out)
}

pub(crate) fn fetch_pr_diff(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<Vec<PrChangedFile>> {
    let (org, project, repo) = parse_azure_slug(account, api_base, repo_slug)?;
    let root = azure_org_root(account, api_base, &org);
    let iter_url = format!(
        "{root}/{}/_apis/git/repositories/{}/pullrequests/{pr_number}/iterations?api-version=7.1",
        percent_encode(&project),
        percent_encode(&repo)
    );
    let iter_json = azure_request_json("GET", &iter_url, token, None)?;
    let last_iter_id = iter_json
        .get("value")
        .and_then(|v| v.as_array())
        .and_then(|a| a.last())
        .and_then(|i| i.get("id"))
        .and_then(|v| v.as_u64())
        .unwrap_or(1);
    let chg_url = format!(
        "{root}/{}/_apis/git/repositories/{}/pullrequests/{pr_number}/iterations/{last_iter_id}/changes?api-version=7.1",
        percent_encode(&project),
        percent_encode(&repo)
    );
    let json = azure_request_json("GET", &chg_url, token, None)?;
    let mut out = Vec::new();
    if let Some(arr) = json.get("changeEntries").and_then(|v| v.as_array()) {
        for ch in arr {
            let path = ch
                .get("item")
                .and_then(|i| i.get("path"))
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .trim_start_matches('/')
                .to_string();
            let status = ch
                .get("changeType")
                .and_then(|v| v.as_str())
                .unwrap_or("edit")
                .to_string();
            if !path.is_empty() {
                out.push(PrChangedFile {
                    filename: path,
                    status,
                    additions: 0,
                    deletions: 0,
                    patch: String::new(),
                });
            }
        }
    }
    Ok(out)
}

pub(crate) fn fetch_ci_checks(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<Vec<CiCheckRun>> {
    let (org, project, repo) = parse_azure_slug(account, api_base, repo_slug)?;
    let root = azure_org_root(account, api_base, &org);
    let url = format!(
        "{root}/{}/_apis/git/repositories/{}/pullrequests/{pr_number}/statuses?api-version=7.1",
        percent_encode(&project),
        percent_encode(&repo)
    );
    let json = azure_request_json("GET", &url, token, None)?;
    let mut out = Vec::new();
    if let Some(arr) = json.get("value").and_then(|v| v.as_array()) {
        for s in arr {
            let name = s
                .get("context")
                .and_then(|c| c.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("Azure Pipelines")
                .to_string();
            let state_raw = s
                .get("state")
                .and_then(|v| v.as_str())
                .unwrap_or("notSet");
            let status = match state_raw {
                "succeeded" => CiCheckStatus::Success,
                "failed" | "error" => CiCheckStatus::Failed,
                "pending" => CiCheckStatus::Running,
                _ => CiCheckStatus::Warning,
            };
            let conclusion = s
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or(state_raw)
                .to_string();
            let details_url = s
                .get("targetUrl")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            out.push(CiCheckRun {
                name,
                status,
                conclusion,
                details_url,
            });
        }
    }
    Ok(out)
}

pub(crate) fn list_issues(
    _account: &HostingAccount,
    _api_base: &str,
    _token: &str,
    _repo_slug: &str,
) -> Result<Vec<RemoteIssueItem>> {
    Ok(Vec::new())
}

pub(crate) fn create_issue(
    _account: &HostingAccount,
    _api_base: &str,
    _token: &str,
    _repo_slug: &str,
    _title: &str,
    _body: &str,
) -> Result<RemoteIssueItem> {
    bail!("Work Item creation in Azure Boards is managed via Jira/Azure Boards URL.")
}

pub(crate) fn close_issue(
    _account: &HostingAccount,
    _api_base: &str,
    _token: &str,
    _repo_slug: &str,
    _issue_number: u64,
) -> Result<()> {
    Ok(())
}

pub(crate) fn create_remote_branch(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    branch_name: &str,
    from_ref: &str,
) -> Result<()> {
    let (org, project, repo) = parse_azure_slug(account, api_base, repo_slug)?;
    let root = azure_org_root(account, api_base, &org);
    let url = format!(
        "{root}/{}/_apis/git/repositories/{}/refs?api-version=7.1",
        percent_encode(&project),
        percent_encode(&repo)
    );
    let body = serde_json::json!([{
        "name": format!("refs/heads/{}", branch_name.trim_start_matches("refs/heads/")),
        "oldObjectId": "0000000000000000000000000000000000000000",
        "newObjectId": from_ref
    }]);
    azure_request_json("POST", &url, token, Some(&body))?;
    Ok(())
}
