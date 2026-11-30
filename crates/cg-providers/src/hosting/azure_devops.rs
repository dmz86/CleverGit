use anyhow::{Result, bail};
use cg_core::{HostingAccount, HostingProviderKind};

use crate::http::{
    AuthHeader, base64_encode, encode_url_path_segment, percent_encode, send_with_auth_fallback,
};
use crate::{
    CiCheckRun, CiCheckStatus, HostingVerifyResult, InlineReviewDraft, MergeStrategy,
    PrChangedFile, PrCommitItem, PrReviewEvent, PullRequestItem, PullRequestState, RemoteIssueItem,
    RemoteRepositoryItem, ReviewComment,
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
    let org_enc = encode_url_path_segment(org.trim());
    if lower.starts_with("http://127.0.0.1") || lower.starts_with("http://localhost") {
        return format!("{base}/{org_enc}");
    }
    if lower.ends_with(&format!("/{}", org.to_ascii_lowercase()))
        || lower.ends_with(&format!("/{}", org_enc.to_ascii_lowercase()))
    {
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
        format!("{base}/{org_enc}")
    }
}

fn looks_like_oauth_bearer_token(token: &str) -> bool {
    let t = token.trim();
    t.starts_with("eyJ") || (t.matches('.').count() == 2 && t.len() > 60)
}

fn azure_request_json(
    method: &str,
    url: &str,
    token: &str,
    body: Option<&serde_json::Value>,
) -> Result<serde_json::Value> {
    let trimmed = token.trim();
    let b64 = azure_basic_b64(trimmed);
    let (primary, secondary) = if trimmed.is_empty() {
        (AuthHeader::None, None)
    } else if looks_like_oauth_bearer_token(trimmed) {
        (AuthHeader::Bearer(trimmed), Some(AuthHeader::Basic(&b64)))
    } else {
        (AuthHeader::Basic(&b64), Some(AuthHeader::Bearer(trimmed)))
    };
    let resp = send_with_auth_fallback(
        "Azure DevOps",
        method,
        url,
        Some("application/json"),
        primary,
        secondary,
        body,
        trimmed,
    )?;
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

fn parse_azure_pr(pr: &serde_json::Value) -> PullRequestItem {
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
    PullRequestItem {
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
    }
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
            out.push(parse_azure_pr(pr));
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

fn resolve_current_azure_user_id(
    account: &HostingAccount,
    root: &str,
    project: &str,
    repo: &str,
    pr_number: u64,
    token: &str,
) -> Option<String> {
    let conn_url = format!("{root}/_apis/connectionData?api-version=7.1-preview.1");
    if let Ok(json) = azure_request_json("GET", &conn_url, token, None)
        && let Some(id) = json
            .get("authenticatedUser")
            .and_then(|u| u.get("id"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        return Some(id.to_string());
    }

    let rev_url = format!(
        "{root}/{}/_apis/git/repositories/{}/pullrequests/{pr_number}/reviewers?api-version=7.1",
        percent_encode(project),
        percent_encode(repo)
    );
    if let Ok(json) = azure_request_json("GET", &rev_url, token, None)
        && let Some(arr) = json.get("value").and_then(|v| v.as_array())
    {
        let user_hint = account.username.trim();
        if !user_hint.is_empty() {
            for r in arr {
                let id = r.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
                let uname = r.get("uniqueName").and_then(|v| v.as_str()).unwrap_or("").trim();
                let dname = r.get("displayName").and_then(|v| v.as_str()).unwrap_or("").trim();
                if !id.is_empty()
                    && (id.eq_ignore_ascii_case(user_hint)
                        || uname.eq_ignore_ascii_case(user_hint)
                        || dname.eq_ignore_ascii_case(user_hint))
                {
                    return Some(id.to_string());
                }
            }
        }
        if arr.len() == 1
            && let Some(id) = arr[0]
                .get("id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            return Some(id.to_string());
        }
    }
    None
}

fn try_cast_azure_reviewer_vote(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    vote: i32,
) -> Result<bool> {
    let (org, project, repo) = parse_azure_slug(account, api_base, repo_slug)?;
    let root = azure_org_root(account, api_base, &org);
    let Some(reviewer_id) =
        resolve_current_azure_user_id(account, &root, &project, &repo, pr_number, token)
    else {
        return Ok(false);
    };
    let vote_url = format!(
        "{root}/{}/_apis/git/repositories/{}/pullrequests/{pr_number}/reviewers/{}?api-version=7.1",
        percent_encode(&project),
        percent_encode(&repo),
        encode_url_path_segment(&reviewer_id)
    );
    let payload = serde_json::json!({ "vote": vote });
    Ok(azure_request_json("PUT", &vote_url, token, Some(&payload)).is_ok())
}

pub(crate) fn approve_pull_request(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<()> {
    if try_cast_azure_reviewer_vote(account, api_base, token, repo_slug, pr_number, 10)? {
        return Ok(());
    }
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
    let voted = try_cast_azure_reviewer_vote(account, api_base, token, repo_slug, pr_number, -10)?;
    if voted {
        if !body.trim().is_empty() {
            add_pr_comment(account, api_base, token, repo_slug, pr_number, "", 0, body.trim())?;
        }
        return Ok(());
    }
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
            let thread_id = thread
                .get("id")
                .and_then(|v| v.as_u64())
                .map(|id| id.to_string());
            let ctx = thread.get("threadContext");
            let file_path = ctx
                .and_then(|c| c.get("filePath"))
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .trim_start_matches('/')
                .to_string();
            let right_line = ctx
                .and_then(|c| c.get("rightFileStart"))
                .and_then(|s| s.get("line"))
                .and_then(|v| v.as_u64());
            let left_line = ctx
                .and_then(|c| c.get("leftFileStart"))
                .and_then(|s| s.get("line"))
                .and_then(|v| v.as_u64());
            let (line, side) = if let Some(rl) = right_line {
                (rl as usize, Some("RIGHT".to_string()))
            } else if let Some(ll) = left_line {
                (ll as usize, Some("LEFT".to_string()))
            } else if !file_path.is_empty() {
                (0, Some("RIGHT".to_string()))
            } else {
                (0, None)
            };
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
                    let id = c.get("id").and_then(|v| v.as_u64());
                    let in_reply_to = c
                        .get("parentCommentId")
                        .and_then(|v| v.as_u64())
                        .filter(|&p| p > 0);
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
                        id,
                        thread_id: thread_id.clone(),
                        in_reply_to,
                        side: side.clone(),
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
fn post_thread_comment(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    file_path: &str,
    line: usize,
    side: &str,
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
    if !file_path.trim().is_empty() {
        let clean = file_path.trim().trim_start_matches('/');
        if clean.is_empty() {
            anyhow::bail!("Inline review comment file_path cannot be empty");
        }
        if line > 0 {
            let file_str = format!("/{clean}");
            if side.eq_ignore_ascii_case("LEFT") {
                payload["threadContext"] = serde_json::json!({
                    "filePath": file_str,
                    "leftFileStart": { "line": line, "offset": 1 },
                    "leftFileEnd": { "line": line, "offset": 1 }
                });
            } else {
                payload["threadContext"] = serde_json::json!({
                    "filePath": file_str,
                    "rightFileStart": { "line": line, "offset": 1 },
                    "rightFileEnd": { "line": line, "offset": 1 }
                });
            }
        }
    }
    azure_request_json("POST", &url, token, Some(&payload))?;
    Ok(())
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
    let eff_line = if file_path.trim().is_empty() {
        0
    } else {
        line.max(1)
    };
    post_thread_comment(
        account, api_base, token, repo_slug, pr_number, file_path, eff_line, "RIGHT", body,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn submit_pr_review(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    event: PrReviewEvent,
    body: &str,
    inline_comments: &[InlineReviewDraft],
) -> Result<()> {
    for draft in inline_comments {
        post_thread_comment(
            account,
            api_base,
            token,
            repo_slug,
            pr_number,
            &draft.file_path,
            draft.line.max(1),
            &draft.side,
            &draft.body,
        )?;
    }
    match event {
        PrReviewEvent::Approve => {
            let voted =
                try_cast_azure_reviewer_vote(account, api_base, token, repo_slug, pr_number, 10)?;
            if voted {
                if !body.trim().is_empty() {
                    add_pr_comment(
                        account,
                        api_base,
                        token,
                        repo_slug,
                        pr_number,
                        "",
                        0,
                        body.trim(),
                    )?;
                }
            } else {
                let msg = if body.trim().is_empty() {
                    "Approved via CleverGit."
                } else {
                    body.trim()
                };
                add_pr_comment(account, api_base, token, repo_slug, pr_number, "", 0, msg)?;
            }
        }
        PrReviewEvent::RequestChanges => {
            request_changes_pull_request(account, api_base, token, repo_slug, pr_number, body)?;
        }
        PrReviewEvent::Comment => {
            if !body.trim().is_empty() {
                add_pr_comment(
                    account,
                    api_base,
                    token,
                    repo_slug,
                    pr_number,
                    "",
                    0,
                    body.trim(),
                )?;
            }
        }
    }
    Ok(())
}

pub(crate) fn reply_to_pr_comment(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    thread_or_comment_id: &str,
    body: &str,
) -> Result<ReviewComment> {
    let thread_id: u64 = thread_or_comment_id
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|&id| id > 0)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "Invalid Azure DevOps thread ID '{}': expected positive integer",
                thread_or_comment_id.trim()
            )
        })?;
    let (org, project, repo) = parse_azure_slug(account, api_base, repo_slug)?;
    let root = azure_org_root(account, api_base, &org);
    let url = format!(
        "{root}/{}/_apis/git/repositories/{}/pullrequests/{pr_number}/threads/{thread_id}/comments?api-version=7.1",
        percent_encode(&project),
        percent_encode(&repo)
    );
    let payload = serde_json::json!({
        "content": body,
        "parentCommentId": 0,
        "commentType": 1
    });
    let c = azure_request_json("POST", &url, token, Some(&payload))?;
    let id = c.get("id").and_then(|v| v.as_u64());
    let in_reply_to = c
        .get("parentCommentId")
        .and_then(|v| v.as_u64())
        .filter(|&p| p > 0);
    let author = c
        .get("author")
        .and_then(|a| a.get("displayName"))
        .and_then(|v| v.as_str())
        .unwrap_or("unknown")
        .to_string();
    let reply_body = c
        .get("content")
        .and_then(|v| v.as_str())
        .unwrap_or(body)
        .to_string();
    let created_at = c
        .get("publishedDate")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    Ok(ReviewComment {
        id,
        thread_id: Some(thread_id.to_string()),
        in_reply_to,
        side: None,
        author,
        file_path: String::new(),
        line: 0,
        body: reply_body,
        created_at,
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update_pull_request(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    title: Option<&str>,
    body: Option<&str>,
    target_branch: Option<&str>,
) -> Result<PullRequestItem> {
    let (org, project, repo) = parse_azure_slug(account, api_base, repo_slug)?;
    let root = azure_org_root(account, api_base, &org);
    let url = format!(
        "{root}/{}/_apis/git/repositories/{}/pullrequests/{pr_number}?api-version=7.1",
        percent_encode(&project),
        percent_encode(&repo)
    );
    let mut map = serde_json::Map::new();
    if let Some(t) = title {
        map.insert("title".to_string(), serde_json::json!(t.trim()));
    }
    if let Some(b) = body {
        map.insert("description".to_string(), serde_json::json!(b));
    }
    if let Some(tb) = target_branch {
        let clean = tb.trim().trim_start_matches("refs/heads/");
        map.insert(
            "targetRefName".to_string(),
            serde_json::json!(format!("refs/heads/{clean}")),
        );
    }
    let pr = azure_request_json("PATCH", &url, token, Some(&serde_json::Value::Object(map)))?;
    Ok(parse_azure_pr(&pr))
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
