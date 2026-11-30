use anyhow::Result;
use cg_core::{HostingAccount, HostingProviderKind};

use crate::http::{
    AuthHeader, MAX_PAGES, append_or_replace_query_param, base64_encode, encode_url_path_segment,
    encode_url_path_segments, percent_encode, resolve_relative_url, send_with_auth_fallback,
};
use crate::{
    CiCheckRun, CiCheckStatus, HostingVerifyResult, InlineReviewDraft, MergeStrategy,
    PrChangedFile, PrCommitItem, PrReviewEvent, PullRequestItem, PullRequestState, RemoteIssueItem,
    RemoteRepositoryItem, ReviewComment,
};

pub(crate) fn is_datacenter(account: &HostingAccount) -> bool {
    let trimmed = account.host_url.trim();
    !trimmed.is_empty() && !cg_core::is_bitbucket_cloud_url(trimmed)
}

fn bb_auth_pair<'a>(
    account: &'a HostingAccount,
    token: &'a str,
    basic_storage: &'a mut Option<String>,
) -> (AuthHeader<'a>, Option<AuthHeader<'a>>) {
    let user_trimmed = account.username.trim();
    if !user_trimmed.is_empty() && user_trimmed != "x-token-auth" && !token.starts_with("eyJ") {
        *basic_storage = Some(base64_encode(format!("{user_trimmed}:{token}").as_bytes()));
    }
    let secondary = basic_storage.as_deref().map(AuthHeader::Basic);
    if token.is_empty() {
        (AuthHeader::None, None)
    } else {
        (AuthHeader::Bearer(token), secondary)
    }
}

fn call_bb(
    account: &HostingAccount,
    method: &str,
    url: &str,
    token: &str,
    json_body: Option<&serde_json::Value>,
) -> Result<ureq::Response> {
    let mut basic_buf = None;
    let (primary, secondary) = bb_auth_pair(account, token, &mut basic_buf);
    send_with_auth_fallback(
        "Bitbucket",
        method,
        url,
        Some("application/json"),
        primary,
        secondary,
        json_body,
        token,
    )
}

fn split_dc_slug(repo_slug: &str) -> Result<(String, String)> {
    let trimmed = repo_slug.trim().trim_matches('/');
    let (proj, repo) = trimmed
        .split_once('/')
        .filter(|(p, r)| !p.trim().is_empty() && !r.trim().is_empty() && !r.contains('/'))
        .ok_or_else(|| {
            anyhow::anyhow!(
                "Bitbucket Data Center slug must be '<PROJECT>/<repo>', got '{repo_slug}'"
            )
        })?;
    Ok((
        encode_url_path_segment(proj.trim()),
        encode_url_path_segment(repo.trim()),
    ))
}

fn dc_host_root(api_base: &str) -> &str {
    let trimmed = api_base.trim_end_matches('/');
    trimmed.strip_suffix("/rest/api/1.0").unwrap_or(trimmed)
}

fn parse_cloud_pr(pr: &serde_json::Value) -> PullRequestItem {
    let number = pr.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
    let title = pr
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("(untitled)")
        .to_string();
    let author = pr
        .get("author")
        .and_then(|u| u.get("display_name").or_else(|| u.get("nickname")))
        .and_then(|v| v.as_str())
        .unwrap_or("author")
        .to_string();
    let source_branch = pr
        .get("source")
        .and_then(|s| s.get("branch"))
        .and_then(|b| b.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("feature")
        .to_string();
    let target_branch = pr
        .get("destination")
        .and_then(|d| d.get("branch"))
        .and_then(|b| b.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("main")
        .to_string();
    let state_str = pr.get("state").and_then(|v| v.as_str()).unwrap_or("OPEN");
    let state = match state_str {
        "MERGED" => PullRequestState::Merged,
        "DECLINED" | "SUPERSEDED" => PullRequestState::Closed,
        _ => PullRequestState::Open,
    };
    let updated_at = pr
        .get("updated_on")
        .and_then(|v| v.as_str())
        .unwrap_or("recently")
        .chars()
        .take(10)
        .collect();
    let description = pr
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    PullRequestItem {
        number,
        title,
        author,
        source_branch,
        target_branch,
        state,
        ci_status: CiCheckStatus::Success,
        updated_at,
        description,
        comments: Vec::new(),
    }
}

fn parse_dc_pr(pr: &serde_json::Value) -> PullRequestItem {
    let number = pr.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
    let title = pr
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("(untitled)")
        .to_string();
    let author = pr
        .get("author")
        .and_then(|a| a.get("user"))
        .and_then(|u| {
            u.get("displayName")
                .or_else(|| u.get("name"))
                .or_else(|| u.get("slug"))
        })
        .and_then(|v| v.as_str())
        .unwrap_or("author")
        .to_string();
    let source_branch = pr
        .get("fromRef")
        .and_then(|r| r.get("displayId").or_else(|| r.get("id")))
        .and_then(|v| v.as_str())
        .unwrap_or("feature")
        .trim_start_matches("refs/heads/")
        .to_string();
    let target_branch = pr
        .get("toRef")
        .and_then(|r| r.get("displayId").or_else(|| r.get("id")))
        .and_then(|v| v.as_str())
        .unwrap_or("main")
        .trim_start_matches("refs/heads/")
        .to_string();
    let state_str = pr.get("state").and_then(|v| v.as_str()).unwrap_or("OPEN");
    let state = match state_str {
        "MERGED" => PullRequestState::Merged,
        "DECLINED" | "SUPERSEDED" | "CLOSED" => PullRequestState::Closed,
        _ => PullRequestState::Open,
    };
    let updated_at = pr
        .get("updatedDate")
        .and_then(|v| v.as_i64())
        .map(|ms| format!("{}", ms / 1000))
        .unwrap_or_else(|| "recently".to_string());
    let description = pr
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    PullRequestItem {
        number,
        title,
        author,
        source_branch,
        target_branch,
        state,
        ci_status: CiCheckStatus::Success,
        updated_at,
        description,
        comments: Vec::new(),
    }
}

pub(crate) fn verify_connection(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
) -> Result<HostingVerifyResult> {
    let base_api = api_base.trim_end_matches('/');
    let user_trimmed = account.username.trim();
    if is_datacenter(account) {
        if !user_trimmed.is_empty()
            && let Ok(resp) = call_bb(
                account,
                "GET",
                &format!("{base_api}/users/{}", percent_encode(user_trimmed)),
                token,
                None,
            )
            && let Ok(json) = resp.into_json::<serde_json::Value>()
        {
            let uname = json
                .get("slug")
                .or_else(|| json.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or(user_trimmed)
                .to_string();
            let dname = json
                .get("displayName")
                .and_then(|v| v.as_str())
                .unwrap_or(&uname)
                .to_string();
            return Ok(HostingVerifyResult {
                verified: true,
                username: uname.clone(),
                display_name: dname,
                scopes_or_info: "Bitbucket Data Center REST 1.0".to_string(),
                summary_message: format!("Connected to Bitbucket Data Center as @{uname}"),
            });
        }
        let resp = call_bb(account, "GET", &format!("{base_api}/projects?limit=1"), token, None)?;
        let header_user = resp
            .header("x-ausername")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(if user_trimmed.is_empty() {
                "bb-dc-user"
            } else {
                user_trimmed
            })
            .to_string();
        return Ok(HostingVerifyResult {
            verified: true,
            username: header_user.clone(),
            display_name: "Bitbucket Data Center".to_string(),
            scopes_or_info: "Bitbucket Data Center REST 1.0".to_string(),
            summary_message: format!("Connected to Bitbucket Data Center ({header_user})"),
        });
    }

    if let Ok(resp) = call_bb(account, "GET", &format!("{base_api}/user"), token, None) {
        let json: serde_json::Value = resp.into_json()?;
        let username = json
            .get("username")
            .or_else(|| json.get("nickname"))
            .and_then(|v| v.as_str())
            .unwrap_or("bitbucket-user")
            .to_string();
        let name = json
            .get("display_name")
            .and_then(|v| v.as_str())
            .unwrap_or(&username)
            .to_string();
        return Ok(HostingVerifyResult {
            verified: true,
            username: username.clone(),
            display_name: name,
            scopes_or_info: "oauth2 / account / repository / pullrequest".to_string(),
            summary_message: format!("Connected to Bitbucket as @{username}"),
        });
    }

    let mut detected_email = String::new();
    if let Ok(resp) = call_bb(account, "GET", &format!("{base_api}/user/emails"), token, None)
        && let Ok(json) = resp.into_json::<serde_json::Value>()
        && let Some(arr) = json.get("values").and_then(|v| v.as_array())
    {
        for item in arr {
            let is_primary = item
                .get("is_primary")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if let Some(em) = item.get("email").and_then(|v| v.as_str())
                && (is_primary || detected_email.is_empty())
            {
                detected_email = em.to_string();
            }
        }
    }

    let mut detected_workspace = String::new();
    let mut detected_ws_name = String::new();
    if let Ok(resp) = call_bb(
        account,
        "GET",
        &format!("{base_api}/workspaces?pagelen=5"),
        token,
        None,
    ) && let Ok(json) = resp.into_json::<serde_json::Value>()
        && let Some(first) = json
            .get("values")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
    {
        if let Some(slug) = first.get("slug").and_then(|v| v.as_str()) {
            detected_workspace = slug.to_string();
        }
        if let Some(nm) = first.get("name").and_then(|v| v.as_str()) {
            detected_ws_name = nm.to_string();
        }
    }

    if !detected_email.is_empty() || !detected_workspace.is_empty() {
        let username = if !detected_email.is_empty() {
            detected_email
        } else {
            detected_workspace.clone()
        };
        let display_name = if !detected_ws_name.is_empty() {
            detected_ws_name
        } else {
            username.clone()
        };
        let ws_info = if !detected_workspace.is_empty() {
            format!("workspace: {detected_workspace}, repository, pullrequest")
        } else {
            "email, repository, pullrequest".to_string()
        };
        return Ok(HostingVerifyResult {
            verified: true,
            username: username.clone(),
            display_name,
            scopes_or_info: ws_info.clone(),
            summary_message: format!("Connected to Bitbucket as {username} ({ws_info})"),
        });
    }

    call_bb(
        account,
        "GET",
        &format!("{base_api}/repositories?role=member&pagelen=1"),
        token,
        None,
    )?;
    let user = if !user_trimmed.is_empty() {
        user_trimmed.to_string()
    } else {
        "x-token-auth".to_string()
    };
    Ok(HostingVerifyResult {
        verified: true,
        username: user.clone(),
        display_name: "Bitbucket OAuth2".to_string(),
        scopes_or_info: "repository, pullrequest".to_string(),
        summary_message: format!("Connected to Bitbucket ({user} — repository access verified)"),
    })
}

pub(crate) fn fetch_pull_requests(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
) -> Result<Vec<PullRequestItem>> {
    let base_api = api_base.trim_end_matches('/');
    let mut items = Vec::new();
    if is_datacenter(account) {
        let (proj, repo) = split_dc_slug(repo_slug)?;
        let base_url = format!("{base_api}/projects/{proj}/repos/{repo}/pull-requests?state=ALL&limit=25");
        let mut next_url = Some(base_url.clone());
        for _page in 0..MAX_PAGES {
            let Some(url) = next_url.take() else {
                break;
            };
            let json: serde_json::Value = call_bb(account, "GET", &url, token, None)?.into_json()?;
            let arr = json
                .get("values")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            for pr in &arr {
                items.push(parse_dc_pr(pr));
            }
            let is_last = json
                .get("isLastPage")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            if !is_last
                && let Some(start) = json.get("nextPageStart").and_then(|v| v.as_u64())
            {
                next_url = Some(append_or_replace_query_param(
                    &base_url,
                    "start",
                    &start.to_string(),
                ));
            }
        }
        return Ok(items);
    }

    let slug = encode_url_path_segments(repo_slug);
    let mut next_url = Some(format!(
        "{base_api}/repositories/{slug}/pullrequests?state=OPEN&state=MERGED&state=DECLINED&state=SUPERSEDED&pagelen=25"
    ));
    for _page in 0..MAX_PAGES {
        let Some(url) = next_url.take() else {
            break;
        };
        let json: serde_json::Value = call_bb(account, "GET", &url, token, None)?.into_json()?;
        if let Some(arr) = json.get("values").and_then(|v| v.as_array()) {
            for pr in arr {
                items.push(parse_cloud_pr(pr));
            }
        }
        next_url = json
            .get("next")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .and_then(|s| resolve_relative_url(&url, s));
    }
    Ok(items)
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
    let base_api = api_base.trim_end_matches('/');
    if is_datacenter(account) {
        let (proj, repo) = split_dc_slug(repo_slug)?;
        let url = format!("{base_api}/projects/{proj}/repos/{repo}/pull-requests");
        let clean_src = source_branch.trim().trim_start_matches("refs/heads/");
        let clean_dst = target_branch.trim().trim_start_matches("refs/heads/");
        let payload = serde_json::json!({
            "title": title,
            "description": description,
            "fromRef": { "id": format!("refs/heads/{clean_src}") },
            "toRef": { "id": format!("refs/heads/{clean_dst}") },
        });
        let json: serde_json::Value =
            call_bb(account, "POST", &url, token, Some(&payload))?.into_json()?;
        return Ok(parse_dc_pr(&json));
    }

    let url = format!(
        "{base_api}/repositories/{}/pullrequests",
        encode_url_path_segments(repo_slug)
    );
    let payload = serde_json::json!({
        "title": title,
        "description": description,
        "source": { "branch": { "name": source_branch } },
        "destination": { "branch": { "name": target_branch } },
    });
    let json: serde_json::Value =
        call_bb(account, "POST", &url, token, Some(&payload))?.into_json()?;
    Ok(parse_cloud_pr(&json))
}

pub(crate) fn approve_pull_request(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<()> {
    let base_api = api_base.trim_end_matches('/');
    let url = if is_datacenter(account) {
        let (proj, repo) = split_dc_slug(repo_slug)?;
        format!("{base_api}/projects/{proj}/repos/{repo}/pull-requests/{pr_number}/approve")
    } else {
        format!(
            "{base_api}/repositories/{}/pullrequests/{pr_number}/approve",
            encode_url_path_segments(repo_slug)
        )
    };
    call_bb(account, "POST", &url, token, Some(&serde_json::json!({})))?;
    Ok(())
}

pub(crate) fn request_changes_pull_request(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    body_text: &str,
) -> Result<()> {
    let base_api = api_base.trim_end_matches('/');
    if is_datacenter(account) {
        let (proj, repo) = split_dc_slug(repo_slug)?;
        let user = account.username.trim();
        if user.is_empty() {
            anyhow::bail!("Bitbucket Data Center requires a configured username to request changes.");
        }
        let url = format!(
            "{base_api}/projects/{proj}/repos/{repo}/pull-requests/{pr_number}/participants/{}",
            encode_url_path_segment(user)
        );
        let payload = serde_json::json!({ "status": "NEEDS_WORK" });
        call_bb(account, "PUT", &url, token, Some(&payload))?;
        if !body_text.trim().is_empty() {
            add_pr_comment(account, api_base, token, repo_slug, pr_number, "", 0, body_text)?;
        }
        return Ok(());
    }

    let url = format!(
        "{base_api}/repositories/{}/pullrequests/{pr_number}/request-changes",
        encode_url_path_segments(repo_slug)
    );
    call_bb(account, "POST", &url, token, Some(&serde_json::json!({})))?;
    if !body_text.trim().is_empty() {
        let _ = add_pr_comment(account, api_base, token, repo_slug, pr_number, "", 0, body_text);
    }
    Ok(())
}

fn fetch_dc_pr_version(
    account: &HostingAccount,
    base_api: &str,
    token: &str,
    proj: &str,
    repo: &str,
    pr_number: u64,
) -> u64 {
    let url = format!("{base_api}/projects/{proj}/repos/{repo}/pull-requests/{pr_number}");
    call_bb(account, "GET", &url, token, None)
        .ok()
        .and_then(|r| r.into_json::<serde_json::Value>().ok())
        .and_then(|j| j.get("version").and_then(|v| v.as_u64()))
        .unwrap_or(0)
}

pub(crate) fn merge_pull_request(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    strategy: MergeStrategy,
) -> Result<()> {
    let base_api = api_base.trim_end_matches('/');
    if is_datacenter(account) {
        let (proj, repo) = split_dc_slug(repo_slug)?;
        let version = fetch_dc_pr_version(account, base_api, token, &proj, &repo, pr_number);
        let url = format!(
            "{base_api}/projects/{proj}/repos/{repo}/pull-requests/{pr_number}/merge?version={version}"
        );
        call_bb(account, "POST", &url, token, Some(&serde_json::json!({})))?;
        return Ok(());
    }

    let strategy_str = match strategy {
        MergeStrategy::Merge => "merge_commit",
        MergeStrategy::Squash => "squash",
        MergeStrategy::Rebase => "fast_forward",
    };
    let url = format!(
        "{base_api}/repositories/{}/pullrequests/{pr_number}/merge",
        encode_url_path_segments(repo_slug)
    );
    let payload = serde_json::json!({ "merge_strategy": strategy_str });
    call_bb(account, "POST", &url, token, Some(&payload))?;
    Ok(())
}

pub(crate) fn close_pull_request(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<()> {
    let base_api = api_base.trim_end_matches('/');
    if is_datacenter(account) {
        let (proj, repo) = split_dc_slug(repo_slug)?;
        let version = fetch_dc_pr_version(account, base_api, token, &proj, &repo, pr_number);
        let url = format!(
            "{base_api}/projects/{proj}/repos/{repo}/pull-requests/{pr_number}/decline?version={version}"
        );
        call_bb(account, "POST", &url, token, Some(&serde_json::json!({})))?;
        return Ok(());
    }

    let url = format!(
        "{base_api}/repositories/{}/pullrequests/{pr_number}/decline",
        encode_url_path_segments(repo_slug)
    );
    call_bb(account, "POST", &url, token, Some(&serde_json::json!({})))?;
    Ok(())
}

fn collect_dc_comments(
    comment: &serde_json::Value,
    file_path: &str,
    line: usize,
    side: &Option<String>,
    root_id: Option<u64>,
    parent_id: Option<u64>,
    out: &mut Vec<ReviewComment>,
) {
    let cid = comment.get("id").and_then(|v| v.as_u64());
    let eff_root = root_id.or(cid);
    let thread_id = eff_root.map(|v| v.to_string());
    let author = comment
        .get("author")
        .and_then(|a| a.get("displayName").or_else(|| a.get("name")))
        .and_then(|v| v.as_str())
        .unwrap_or("reviewer")
        .to_string();
    let body = comment
        .get("text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let created_at = comment
        .get("createdDate")
        .and_then(|v| v.as_i64())
        .map(|ms| format!("{}", ms / 1000))
        .unwrap_or_default();
    out.push(ReviewComment {
        id: cid,
        thread_id,
        in_reply_to: parent_id,
        side: side.clone(),
        author,
        file_path: file_path.to_string(),
        line,
        body,
        created_at,
    });
    if let Some(replies) = comment.get("comments").and_then(|v| v.as_array()) {
        for reply in replies {
            collect_dc_comments(reply, file_path, line, side, eff_root, cid, out);
        }
    }
}

fn parse_cloud_comment(c: &serde_json::Value) -> ReviewComment {
    let id = c.get("id").and_then(|v| v.as_u64());
    let in_reply_to = c
        .get("parent")
        .and_then(|p| p.get("id"))
        .and_then(|v| v.as_u64());
    let thread_id = in_reply_to.or(id).map(|v| v.to_string());
    let author = c
        .get("user")
        .and_then(|u| u.get("display_name").or_else(|| u.get("nickname")))
        .and_then(|v| v.as_str())
        .unwrap_or("reviewer")
        .to_string();
    let inline = c.get("inline");
    let file_path = inline
        .and_then(|i| i.get("path"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let to_line = inline.and_then(|i| i.get("to")).and_then(|v| v.as_u64());
    let from_line = inline.and_then(|i| i.get("from")).and_then(|v| v.as_u64());
    let (line, side) = if let Some(to) = to_line {
        (to as usize, Some("RIGHT".to_string()))
    } else if let Some(from) = from_line {
        (from as usize, Some("LEFT".to_string()))
    } else if !file_path.is_empty() {
        (0, Some("RIGHT".to_string()))
    } else {
        (0, None)
    };
    let body = c
        .get("content")
        .and_then(|ct| ct.get("raw"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let created_at = c
        .get("created_on")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .chars()
        .take(10)
        .collect();
    ReviewComment {
        id,
        thread_id,
        in_reply_to,
        side,
        author,
        file_path,
        line,
        body,
        created_at,
    }
}

pub(crate) fn fetch_pr_comments(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<Vec<ReviewComment>> {
    let base_api = api_base.trim_end_matches('/');
    let mut out = Vec::new();
    if is_datacenter(account) {
        let (proj, repo) = split_dc_slug(repo_slug)?;
        let url = format!(
            "{base_api}/projects/{proj}/repos/{repo}/pull-requests/{pr_number}/activities?limit=100"
        );
        let json: serde_json::Value = call_bb(account, "GET", &url, token, None)?.into_json()?;
        if let Some(arr) = json.get("values").and_then(|v| v.as_array()) {
            for act in arr {
                if act.get("action").and_then(|v| v.as_str()) != Some("COMMENTED") {
                    continue;
                }
                let Some(c) = act.get("comment") else {
                    continue;
                };
                let anchor = act.get("commentAnchor");
                let file_path = anchor
                    .and_then(|a| a.get("path"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let line = anchor
                    .and_then(|a| a.get("line"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0) as usize;
                let side = anchor
                    .and_then(|a| a.get("fileType"))
                    .and_then(|v| v.as_str())
                    .map(|ft| {
                        if ft.eq_ignore_ascii_case("FROM") {
                            "LEFT".to_string()
                        } else {
                            "RIGHT".to_string()
                        }
                    })
                    .or_else(|| (!file_path.is_empty()).then(|| "RIGHT".to_string()));
                collect_dc_comments(c, &file_path, line, &side, None, None, &mut out);
            }
        }
        return Ok(out);
    }

    let mut next_url = Some(format!(
        "{base_api}/repositories/{}/pullrequests/{pr_number}/comments?pagelen=50",
        encode_url_path_segments(repo_slug)
    ));
    for _page in 0..MAX_PAGES {
        let Some(url) = next_url.take() else {
            break;
        };
        let json: serde_json::Value = call_bb(account, "GET", &url, token, None)?.into_json()?;
        if let Some(arr) = json.get("values").and_then(|v| v.as_array()) {
            for c in arr {
                out.push(parse_cloud_comment(c));
            }
        }
        next_url = json
            .get("next")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .and_then(|s| resolve_relative_url(&url, s));
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn post_inline_comment_with_side(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    file_path: &str,
    line: usize,
    side: &str,
    body_text: &str,
) -> Result<()> {
    let base_api = api_base.trim_end_matches('/');
    if file_path.trim().trim_start_matches('/').is_empty() {
        anyhow::bail!("Inline review comment file_path cannot be empty");
    }
    let is_left = side.eq_ignore_ascii_case("LEFT");
    let line_num = line.max(1);
    if is_datacenter(account) {
        let (proj, repo) = split_dc_slug(repo_slug)?;
        let url = format!("{base_api}/projects/{proj}/repos/{repo}/pull-requests/{pr_number}/comments");
        let payload = serde_json::json!({
            "text": body_text,
            "anchor": {
                "path": file_path.trim(),
                "line": line_num,
                "lineType": if is_left { "REMOVED" } else { "ADDED" },
                "fileType": if is_left { "FROM" } else { "TO" },
            }
        });
        call_bb(account, "POST", &url, token, Some(&payload))?;
        return Ok(());
    }

    let url = format!(
        "{base_api}/repositories/{}/pullrequests/{pr_number}/comments",
        encode_url_path_segments(repo_slug)
    );
    let inline = if is_left {
        serde_json::json!({ "path": file_path.trim(), "from": line_num })
    } else {
        serde_json::json!({ "path": file_path.trim(), "to": line_num })
    };
    let payload = serde_json::json!({
        "content": { "raw": body_text },
        "inline": inline,
    });
    call_bb(account, "POST", &url, token, Some(&payload))?;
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
    body_text: &str,
) -> Result<()> {
    let base_api = api_base.trim_end_matches('/');
    if file_path.trim().is_empty() {
        if is_datacenter(account) {
            let (proj, repo) = split_dc_slug(repo_slug)?;
            let url = format!(
                "{base_api}/projects/{proj}/repos/{repo}/pull-requests/{pr_number}/comments"
            );
            let payload = serde_json::json!({ "text": body_text });
            call_bb(account, "POST", &url, token, Some(&payload))?;
        } else {
            let url = format!(
                "{base_api}/repositories/{}/pullrequests/{pr_number}/comments",
                encode_url_path_segments(repo_slug)
            );
            let payload = serde_json::json!({ "content": { "raw": body_text } });
            call_bb(account, "POST", &url, token, Some(&payload))?;
        }
        return Ok(());
    }
    post_inline_comment_with_side(
        account, api_base, token, repo_slug, pr_number, file_path, line, "RIGHT", body_text,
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
    body_text: &str,
    inline_comments: &[InlineReviewDraft],
) -> Result<()> {
    if event == PrReviewEvent::RequestChanges
        && is_datacenter(account)
        && account.username.trim().is_empty()
    {
        anyhow::bail!("Bitbucket Data Center requires a configured username to request changes.");
    }

    for draft in inline_comments {
        post_inline_comment_with_side(
            account,
            api_base,
            token,
            repo_slug,
            pr_number,
            &draft.file_path,
            draft.line,
            &draft.side,
            &draft.body,
        )?;
    }

    if !body_text.trim().is_empty() {
        add_pr_comment(
            account,
            api_base,
            token,
            repo_slug,
            pr_number,
            "",
            0,
            body_text.trim(),
        )?;
    }

    let base_api = api_base.trim_end_matches('/');
    match event {
        PrReviewEvent::Approve => {
            approve_pull_request(account, api_base, token, repo_slug, pr_number)?;
        }
        PrReviewEvent::RequestChanges => {
            if is_datacenter(account) {
                let (proj, repo) = split_dc_slug(repo_slug)?;
                let user = account.username.trim();
                if user.is_empty() {
                    anyhow::bail!(
                        "Bitbucket Data Center requires a configured username to request changes."
                    );
                }
                let url = format!(
                    "{base_api}/projects/{proj}/repos/{repo}/pull-requests/{pr_number}/participants/{}",
                    encode_url_path_segment(user)
                );
                let payload = serde_json::json!({ "status": "NEEDS_WORK" });
                call_bb(account, "PUT", &url, token, Some(&payload))?;
            } else {
                let url = format!(
                    "{base_api}/repositories/{}/pullrequests/{pr_number}/request-changes",
                    encode_url_path_segments(repo_slug)
                );
                call_bb(account, "POST", &url, token, Some(&serde_json::json!({})))?;
            }
        }
        PrReviewEvent::Comment => {}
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
    body_text: &str,
) -> Result<ReviewComment> {
    let cid: u64 = thread_or_comment_id
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|&id| id > 0)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "Invalid Bitbucket parent comment ID '{}': expected positive integer",
                thread_or_comment_id.trim()
            )
        })?;
    let base_api = api_base.trim_end_matches('/');
    if is_datacenter(account) {
        let (proj, repo) = split_dc_slug(repo_slug)?;
        let url =
            format!("{base_api}/projects/{proj}/repos/{repo}/pull-requests/{pr_number}/comments");
        let payload = serde_json::json!({
            "text": body_text,
            "parent": { "id": cid },
        });
        let c: serde_json::Value =
            call_bb(account, "POST", &url, token, Some(&payload))?.into_json()?;
        let id = c.get("id").and_then(|v| v.as_u64());
        let anchor = c.get("anchor");
        let file_path = anchor
            .and_then(|a| a.get("path"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let line = anchor
            .and_then(|a| a.get("line"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;
        let side = anchor
            .and_then(|a| a.get("fileType"))
            .and_then(|v| v.as_str())
            .map(|ft| {
                if ft.eq_ignore_ascii_case("FROM") {
                    "LEFT".to_string()
                } else {
                    "RIGHT".to_string()
                }
            });
        let author = c
            .get("author")
            .and_then(|a| a.get("displayName").or_else(|| a.get("name")))
            .and_then(|v| v.as_str())
            .unwrap_or("reviewer")
            .to_string();
        let body = c
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or(body_text)
            .to_string();
        let created_at = c
            .get("createdDate")
            .and_then(|v| v.as_i64())
            .map(|ms| format!("{}", ms / 1000))
            .unwrap_or_default();
        return Ok(ReviewComment {
            id,
            thread_id: Some(cid.to_string()),
            in_reply_to: Some(cid),
            side,
            author,
            file_path,
            line,
            body,
            created_at,
        });
    }

    let url = format!(
        "{base_api}/repositories/{}/pullrequests/{pr_number}/comments",
        encode_url_path_segments(repo_slug)
    );
    let payload = serde_json::json!({
        "content": { "raw": body_text },
        "parent": { "id": cid },
    });
    let json: serde_json::Value =
        call_bb(account, "POST", &url, token, Some(&payload))?.into_json()?;
    let mut comment = parse_cloud_comment(&json);
    if comment.in_reply_to.is_none() {
        comment.in_reply_to = Some(cid);
        comment.thread_id = Some(cid.to_string());
    }
    if comment.thread_id.is_none() {
        comment.thread_id = Some(cid.to_string());
    }
    if comment.body.is_empty() {
        comment.body = body_text.to_string();
    }
    Ok(comment)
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
    let base_api = api_base.trim_end_matches('/');
    if is_datacenter(account) {
        let (proj, repo) = split_dc_slug(repo_slug)?;
        let url = format!("{base_api}/projects/{proj}/repos/{repo}/pull-requests/{pr_number}");
        let current: serde_json::Value =
            call_bb(account, "GET", &url, token, None)?.into_json()?;
        let version = current.get("version").and_then(|v| v.as_u64()).unwrap_or(0);
        let eff_title = title
            .map(|t| t.trim().to_string())
            .unwrap_or_else(|| {
                current
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string()
            });
        let mut map = serde_json::Map::new();
        map.insert("version".to_string(), serde_json::json!(version));
        map.insert("title".to_string(), serde_json::json!(eff_title));
        if let Some(b) = body {
            map.insert("description".to_string(), serde_json::json!(b));
        } else if let Some(existing_desc) = current.get("description").and_then(|v| v.as_str()) {
            map.insert("description".to_string(), serde_json::json!(existing_desc));
        }
        if let Some(tb) = target_branch {
            let clean = tb.trim().trim_start_matches("refs/heads/");
            map.insert(
                "toRef".to_string(),
                serde_json::json!({ "id": format!("refs/heads/{clean}") }),
            );
        }
        let updated: serde_json::Value = call_bb(
            account,
            "PUT",
            &url,
            token,
            Some(&serde_json::Value::Object(map)),
        )?
        .into_json()?;
        return Ok(parse_dc_pr(&updated));
    }

    let url = format!(
        "{base_api}/repositories/{}/pullrequests/{pr_number}",
        encode_url_path_segments(repo_slug)
    );
    let mut map = serde_json::Map::new();
    if let Some(t) = title {
        map.insert("title".to_string(), serde_json::json!(t.trim()));
    }
    if let Some(b) = body {
        map.insert("description".to_string(), serde_json::json!(b));
    }
    if let Some(tb) = target_branch {
        map.insert(
            "destination".to_string(),
            serde_json::json!({ "branch": { "name": tb.trim() } }),
        );
    }
    let updated: serde_json::Value = call_bb(
        account,
        "PUT",
        &url,
        token,
        Some(&serde_json::Value::Object(map)),
    )?
    .into_json()?;
    Ok(parse_cloud_pr(&updated))
}

pub(crate) fn fetch_pr_commits(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<Vec<PrCommitItem>> {
    let base_api = api_base.trim_end_matches('/');
    let url = if is_datacenter(account) {
        let (proj, repo) = split_dc_slug(repo_slug)?;
        format!("{base_api}/projects/{proj}/repos/{repo}/pull-requests/{pr_number}/commits?limit=50")
    } else {
        format!(
            "{base_api}/repositories/{}/pullrequests/{pr_number}/commits?pagelen=50",
            encode_url_path_segments(repo_slug)
        )
    };
    let json: serde_json::Value = call_bb(account, "GET", &url, token, None)?.into_json()?;
    let arr = json
        .get("values")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(arr
        .into_iter()
        .map(|c| {
            let sha = c
                .get("id")
                .or_else(|| c.get("hash"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let short_sha: String = sha.chars().take(7).collect();
            let message = c
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .lines()
                .next()
                .unwrap_or("")
                .to_string();
            let author = c
                .get("author")
                .and_then(|a| {
                    a.get("displayName")
                        .or_else(|| a.get("name"))
                        .or_else(|| a.get("raw"))
                })
                .and_then(|v| v.as_str())
                .unwrap_or("author")
                .to_string();
            let date = c
                .get("date")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .chars()
                .take(10)
                .collect();
            PrCommitItem {
                sha,
                short_sha,
                message,
                author,
                date,
            }
        })
        .collect())
}

pub(crate) fn fetch_pr_diff(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<Vec<PrChangedFile>> {
    let base_api = api_base.trim_end_matches('/');
    if is_datacenter(account) {
        let (proj, repo) = split_dc_slug(repo_slug)?;
        let url = format!(
            "{base_api}/projects/{proj}/repos/{repo}/pull-requests/{pr_number}/changes?limit=100"
        );
        let json: serde_json::Value = call_bb(account, "GET", &url, token, None)?.into_json()?;
        let arr = json
            .get("values")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        return Ok(arr
            .into_iter()
            .map(|c| PrChangedFile {
                filename: c
                    .get("path")
                    .and_then(|p| p.get("toString"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                status: c
                    .get("type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("MODIFY")
                    .to_ascii_lowercase(),
                additions: 0,
                deletions: 0,
                patch: String::new(),
            })
            .collect());
    }

    let url = format!(
        "{base_api}/repositories/{}/pullrequests/{pr_number}/diffstat?pagelen=50",
        encode_url_path_segments(repo_slug)
    );
    let json: serde_json::Value = call_bb(account, "GET", &url, token, None)?.into_json()?;
    let arr = json
        .get("values")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(arr
        .into_iter()
        .map(|c| {
            let filename = c
                .get("new")
                .or_else(|| c.get("old"))
                .and_then(|n| n.get("path"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            PrChangedFile {
                filename,
                status: c
                    .get("status")
                    .and_then(|v| v.as_str())
                    .unwrap_or("modified")
                    .to_string(),
                additions: c.get("lines_added").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                deletions: c.get("lines_removed").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                patch: String::new(),
            }
        })
        .collect())
}

pub(crate) fn fetch_ci_checks(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<Vec<CiCheckRun>> {
    let base_api = api_base.trim_end_matches('/');
    if is_datacenter(account) {
        let (proj, repo) = split_dc_slug(repo_slug)?;
        let pr_url = format!("{base_api}/projects/{proj}/repos/{repo}/pull-requests/{pr_number}");
        let pr_json: serde_json::Value = call_bb(account, "GET", &pr_url, token, None)?.into_json()?;
        let commit = pr_json
            .get("fromRef")
            .and_then(|r| r.get("latestCommit"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if commit.is_empty() {
            return Ok(Vec::new());
        }
        let host_root = dc_host_root(base_api);
        let commit_enc = encode_url_path_segment(commit);
        let url = format!("{host_root}/rest/build-status/1.0/commits/{commit_enc}");
        let json: serde_json::Value = call_bb(account, "GET", &url, token, None)?.into_json()?;
        let arr = json
            .get("values")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        return Ok(arr
            .into_iter()
            .map(|s| {
                let st = s.get("state").and_then(|v| v.as_str()).unwrap_or("INPROGRESS");
                let status = match st {
                    "SUCCESSFUL" => CiCheckStatus::Success,
                    "INPROGRESS" => CiCheckStatus::Running,
                    _ => CiCheckStatus::Failed,
                };
                CiCheckRun {
                    name: s
                        .get("name")
                        .or_else(|| s.get("key"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("build")
                        .to_string(),
                    status,
                    conclusion: st.to_string(),
                    details_url: s
                        .get("url")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                }
            })
            .collect());
    }

    let url = format!(
        "{base_api}/repositories/{}/pullrequests/{pr_number}/statuses",
        encode_url_path_segments(repo_slug)
    );
    let json: serde_json::Value = call_bb(account, "GET", &url, token, None)?.into_json()?;
    let arr = json
        .get("values")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(arr
        .into_iter()
        .map(|s| {
            let st = s.get("state").and_then(|v| v.as_str()).unwrap_or("INPROGRESS");
            let status = match st {
                "SUCCESSFUL" => CiCheckStatus::Success,
                "INPROGRESS" => CiCheckStatus::Running,
                "STOPPED" => CiCheckStatus::Warning,
                _ => CiCheckStatus::Failed,
            };
            CiCheckRun {
                name: s
                    .get("name")
                    .or_else(|| s.get("key"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("ci")
                    .to_string(),
                status,
                conclusion: st.to_string(),
                details_url: s
                    .get("url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            }
        })
        .collect())
}

pub(crate) fn list_issues(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
) -> Result<Vec<RemoteIssueItem>> {
    if is_datacenter(account) {
        return Ok(Vec::new());
    }
    let url = format!(
        "{}/repositories/{}/issues?pagelen=30",
        api_base.trim_end_matches('/'),
        encode_url_path_segments(repo_slug)
    );
    let json: serde_json::Value = call_bb(account, "GET", &url, token, None)?.into_json()?;
    let arr = json
        .get("values")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(arr
        .into_iter()
        .map(|i| RemoteIssueItem {
            number: i.get("id").and_then(|v| v.as_u64()).unwrap_or(0),
            title: i
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            state: i
                .get("state")
                .and_then(|v| v.as_str())
                .unwrap_or("new")
                .to_string(),
            author: i
                .get("reporter")
                .and_then(|r| r.get("display_name"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            body: i
                .get("content")
                .and_then(|c| c.get("raw"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            updated_at: i
                .get("updated_on")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .chars()
                .take(10)
                .collect(),
        })
        .collect())
}

pub(crate) fn create_issue(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    title: &str,
    body_text: &str,
) -> Result<RemoteIssueItem> {
    if is_datacenter(account) {
        anyhow::bail!("Bitbucket Data Center does not provide a native issue tracker endpoint");
    }
    let url = format!(
        "{}/repositories/{}/issues",
        api_base.trim_end_matches('/'),
        encode_url_path_segments(repo_slug)
    );
    let payload = serde_json::json!({ "title": title, "content": { "raw": body_text } });
    let i: serde_json::Value =
        call_bb(account, "POST", &url, token, Some(&payload))?.into_json()?;
    Ok(RemoteIssueItem {
        number: i.get("id").and_then(|v| v.as_u64()).unwrap_or(0),
        title: i
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or(title)
            .to_string(),
        state: i
            .get("state")
            .and_then(|v| v.as_str())
            .unwrap_or("new")
            .to_string(),
        author: String::new(),
        body: body_text.to_string(),
        updated_at: String::new(),
    })
}

pub(crate) fn close_issue(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    issue_number: u64,
) -> Result<()> {
    if is_datacenter(account) {
        anyhow::bail!("Bitbucket Data Center does not provide a native issue tracker endpoint");
    }
    let url = format!(
        "{}/repositories/{}/issues/{issue_number}",
        api_base.trim_end_matches('/'),
        encode_url_path_segments(repo_slug)
    );
    let payload = serde_json::json!({ "state": "closed" });
    call_bb(account, "PUT", &url, token, Some(&payload))?;
    Ok(())
}

pub(crate) fn create_remote_branch(
    account: &HostingAccount,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    branch_name: &str,
    from_hash: &str,
) -> Result<()> {
    let base_api = api_base.trim_end_matches('/');
    if is_datacenter(account) {
        let (proj, repo) = split_dc_slug(repo_slug)?;
        let url = format!("{base_api}/projects/{proj}/repos/{repo}/branches");
        let payload = serde_json::json!({ "name": branch_name, "startPoint": from_hash });
        call_bb(account, "POST", &url, token, Some(&payload))?;
        return Ok(());
    }
    let url = format!(
        "{base_api}/repositories/{}/refs/branches",
        encode_url_path_segments(repo_slug)
    );
    let payload = serde_json::json!({ "name": branch_name, "target": { "hash": from_hash } });
    call_bb(account, "POST", &url, token, Some(&payload))?;
    Ok(())
}

pub(crate) fn create_remote_repository(
    account: &HostingAccount,
    api_base: &str,
    host_base: &str,
    token: &str,
    name: &str,
    description: &str,
    private: bool,
) -> Result<RemoteRepositoryItem> {
    let base_api = api_base.trim_end_matches('/');
    if is_datacenter(account) {
        let (proj, repo_name) = if let Some((p, r)) = name.split_once('/') {
            (p, r)
        } else {
            (account.username.trim(), name)
        };
        let proj_enc = encode_url_path_segment(proj.trim());
        let url = format!("{base_api}/projects/{proj_enc}/repos");
        let payload = serde_json::json!({ "name": repo_name, "scmId": "git", "public": !private });
        let json: serde_json::Value =
            call_bb(account, "POST", &url, token, Some(&payload))?.into_json()?;
        let mut items = parse_dc_repos(host_base, vec![json]);
        return items
            .pop()
            .ok_or_else(|| anyhow::anyhow!("Empty Bitbucket DC repo creation response"));
    }

    let raw_slug = if name.contains('/') {
        name.to_string()
    } else {
        let ws = candidate_workspaces(account, base_api, token)
            .into_iter()
            .next()
            .unwrap_or_else(|| account.username.trim().to_string());
        format!("{ws}/{name}")
    };
    let slug = encode_url_path_segments(&raw_slug);
    let url = format!("{base_api}/repositories/{slug}");
    let payload = serde_json::json!({
        "scm": "git",
        "is_private": private,
        "description": description,
    });
    let json: serde_json::Value =
        call_bb(account, "POST", &url, token, Some(&payload))?.into_json()?;
    let mut items = parse_cloud_repos(vec![json]);
    items
        .pop()
        .ok_or_else(|| anyhow::anyhow!("Empty Bitbucket repo creation response"))
}

pub(crate) fn list_user_repositories(
    account: &HostingAccount,
    api_base: &str,
    host_base: &str,
    token: &str,
) -> Result<Vec<RemoteRepositoryItem>> {
    let base_api = api_base.trim_end_matches('/');
    if is_datacenter(account) {
        let base_url = format!("{base_api}/repos?limit=100");
        let mut next_url = Some(base_url.clone());
        let mut arr = Vec::new();
        for _page in 0..MAX_PAGES {
            let Some(url) = next_url.take() else {
                break;
            };
            let json: serde_json::Value = call_bb(account, "GET", &url, token, None)?.into_json()?;
            if let Some(vals) = json.get("values").and_then(|v| v.as_array()) {
                arr.extend(vals.clone());
            }
            let is_last = json
                .get("isLastPage")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            if !is_last
                && let Some(start) = json.get("nextPageStart").and_then(|v| v.as_u64())
            {
                next_url = Some(append_or_replace_query_param(
                    &base_url,
                    "start",
                    &start.to_string(),
                ));
            }
        }
        return Ok(parse_dc_repos(host_base, arr));
    }

    let root_url = format!("{base_api}/repositories?role=member&pagelen=100&sort=-updated_on");
    if let Ok(resp) = call_bb(account, "GET", &root_url, token, None) {
        let json: serde_json::Value = resp.into_json()?;
        let arr = json
            .get("values")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        if !arr.is_empty() {
            return Ok(parse_cloud_repos(arr));
        }
    }

    let candidates = candidate_workspaces(account, base_api, token);
    let mut all_arr: Vec<serde_json::Value> = Vec::new();
    let mut seen_full_names = std::collections::HashSet::new();
    for ws in candidates {
        let ws_enc = encode_url_path_segment(&ws);
        let mut next_url = Some(format!(
            "{base_api}/repositories/{ws_enc}?pagelen=100&sort=-updated_on"
        ));
        for _page in 0..MAX_PAGES {
            let Some(ws_url) = next_url.take() else {
                break;
            };
            let Ok(resp) = call_bb(account, "GET", &ws_url, token, None) else {
                break;
            };
            let Ok(json) = resp.into_json::<serde_json::Value>() else {
                break;
            };
            if let Some(arr) = json.get("values").and_then(|v| v.as_array()) {
                for item in arr {
                    let fnm = item
                        .get("full_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if fnm.is_empty() || seen_full_names.insert(fnm) {
                        all_arr.push(item.clone());
                    }
                }
            }
            next_url = json
                .get("next")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .and_then(|s| resolve_relative_url(&ws_url, s));
        }
    }
    Ok(parse_cloud_repos(all_arr))
}

pub(crate) fn search_provider_repositories(
    account: &HostingAccount,
    api_base: &str,
    host_base: &str,
    token: &str,
    query: &str,
) -> Result<Vec<RemoteRepositoryItem>> {
    let base_api = api_base.trim_end_matches('/');
    let q_raw = query.trim();
    if is_datacenter(account) {
        let q_enc = percent_encode(q_raw);
        let url = if q_raw.is_empty() {
            format!("{base_api}/repos?limit=50")
        } else {
            format!("{base_api}/repos?name={q_enc}&limit=50")
        };
        let json: serde_json::Value = call_bb(account, "GET", &url, token, None)?.into_json()?;
        let arr = json
            .get("values")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        return Ok(parse_dc_repos(host_base, arr));
    }

    if q_raw.is_empty() {
        let repos = list_user_repositories(account, api_base, host_base, token)?;
        if !repos.is_empty() {
            return Ok(repos);
        }
    }

    let mut workspaces_to_search = candidate_workspaces(account, base_api, token);
    let mut repo_term = q_raw.to_string();
    if let Some((ws_part, rest_part)) = q_raw.split_once('/') {
        let ws_clean = ws_part.trim().to_lowercase();
        if !ws_clean.is_empty() {
            workspaces_to_search.insert(0, ws_clean);
        }
        repo_term = rest_part.trim().to_string();
    } else if !q_raw.is_empty() && !q_raw.contains(' ') {
        let ws_clean = q_raw.to_lowercase();
        if !workspaces_to_search.iter().any(|w| w == &ws_clean) {
            workspaces_to_search.push(ws_clean);
        }
    }
    if workspaces_to_search.is_empty() {
        workspaces_to_search.push("atlassian".to_string());
    }

    let mut all_arr: Vec<serde_json::Value> = Vec::new();
    let mut seen_full_names = std::collections::HashSet::new();
    for ws in &workspaces_to_search {
        let ws_enc = encode_url_path_segment(ws);
        let url = if repo_term.is_empty() || ws.eq_ignore_ascii_case(&repo_term) {
            format!("{base_api}/repositories/{ws_enc}?pagelen=50&sort=-updated_on")
        } else {
            let escaped_term = repo_term.replace('\\', "\\\\").replace('"', "\\\"");
            let filter_q = percent_encode(&format!("name ~ \"{escaped_term}\""));
            format!("{base_api}/repositories/{ws_enc}?pagelen=50&sort=-updated_on&q={filter_q}")
        };
        if let Ok(resp) = call_bb(account, "GET", &url, token, None)
            && let Ok(json) = resp.into_json::<serde_json::Value>()
            && let Some(arr) = json.get("values").and_then(|v| v.as_array())
        {
            for item in arr {
                let fnm = item
                    .get("full_name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if fnm.is_empty() || seen_full_names.insert(fnm) {
                    all_arr.push(item.clone());
                }
            }
        }
    }
    Ok(parse_cloud_repos(all_arr))
}

fn extract_workspace_candidates_from_identity(identity: &str) -> Vec<String> {
    let mut out = Vec::new();
    let push_unique = |list: &mut Vec<String>, s: String| {
        let cleaned = s.trim().to_lowercase();
        if !cleaned.is_empty()
            && cleaned != "x-token-auth"
            && !list.iter().any(|x| x == &cleaned)
        {
            list.push(cleaned);
        }
    };
    let trimmed = identity.trim();
    if trimmed.is_empty() {
        return out;
    }
    if let Some((local, domain)) = trimmed.split_once('@') {
        if let Some(org) = domain.split('.').next() {
            let org_low = org.trim().to_lowercase();
            const GENERIC: &[&str] = &[
                "gmail",
                "googlemail",
                "outlook",
                "hotmail",
                "live",
                "msn",
                "yahoo",
                "icloud",
                "me",
                "proton",
                "protonmail",
                "libero",
                "virgilio",
                "alice",
                "tin",
                "tiscali",
                "fastwebnet",
                "aruba",
                "pec",
            ];
            if !org_low.is_empty() && !GENERIC.contains(&org_low.as_str()) {
                push_unique(&mut out, org_low);
            }
        }
        push_unique(&mut out, local.replace('.', "-"));
        push_unique(&mut out, local.replace('.', ""));
        push_unique(&mut out, local.replace('.', "_"));
        push_unique(&mut out, local.to_string());
    } else {
        push_unique(&mut out, trimmed.to_string());
    }
    out
}

fn candidate_workspaces(account: &HostingAccount, api_base: &str, token: &str) -> Vec<String> {
    let mut out = Vec::new();
    let add = |list: &mut Vec<String>, s: &str| {
        let c = s.trim().to_lowercase();
        if !c.is_empty() && c != "x-token-auth" && !list.iter().any(|x| x == &c) {
            list.push(c);
        }
    };
    if let Some(idx) = account.last_status.find("workspace:") {
        let after = &account.last_status[idx + "workspace:".len()..];
        if let Some(slug) = after.split([',', ')', ' ']).find(|s| !s.trim().is_empty()) {
            add(&mut out, slug);
        }
    }
    for cand in extract_workspace_candidates_from_identity(&account.username) {
        add(&mut out, &cand);
    }
    let token = token.trim();
    if !token.is_empty() {
        if let Ok(resp) = call_bb(
            account,
            "GET",
            &format!("{api_base}/workspaces?pagelen=25"),
            token,
            None,
        ) && let Ok(json) = resp.into_json::<serde_json::Value>()
            && let Some(arr) = json.get("values").and_then(|v| v.as_array())
        {
            for item in arr {
                if let Some(slug) = item.get("slug").and_then(|v| v.as_str()) {
                    add(&mut out, slug);
                }
            }
        }
        if out.is_empty()
            && let Ok(resp) = call_bb(account, "GET", &format!("{api_base}/user/emails"), token, None)
            && let Ok(json) = resp.into_json::<serde_json::Value>()
            && let Some(arr) = json.get("values").and_then(|v| v.as_array())
        {
            for item in arr {
                if let Some(em) = item.get("email").and_then(|v| v.as_str()) {
                    for cand in extract_workspace_candidates_from_identity(em) {
                        add(&mut out, &cand);
                    }
                }
            }
        }
    }
    out
}

fn parse_cloud_repos(arr: Vec<serde_json::Value>) -> Vec<RemoteRepositoryItem> {
    let mut repos = Vec::with_capacity(arr.len());
    for r in arr {
        let name = r
            .get("slug")
            .or_else(|| r.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("repo")
            .to_string();
        let full_name = r
            .get("full_name")
            .and_then(|v| v.as_str())
            .unwrap_or(&name)
            .to_string();
        let owner = full_name.split('/').next().unwrap_or("").to_string();
        let description = r
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let private = r.get("is_private").and_then(|v| v.as_bool()).unwrap_or(true);
        let default_branch = r
            .get("mainbranch")
            .and_then(|m| m.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("main")
            .to_string();
        let language = r
            .get("language")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let updated_at: String = r
            .get("updated_on")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .chars()
            .take(10)
            .collect();
        let mut clone_url_https = format!("https://bitbucket.org/{full_name}.git");
        let mut clone_url_ssh = format!("git@bitbucket.org:{full_name}.git");
        if let Some(clones) = r
            .get("links")
            .and_then(|l| l.get("clone"))
            .and_then(|c| c.as_array())
        {
            for c in clones {
                let cname = c.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let chref = c.get("href").and_then(|v| v.as_str()).unwrap_or("");
                if cname == "https" && !chref.is_empty() {
                    if let Some(after_scheme) = chref.strip_prefix("https://") {
                        let clean_rest = after_scheme
                            .split_once('@')
                            .map(|(_, rest)| rest)
                            .unwrap_or(after_scheme);
                        clone_url_https = format!("https://{clean_rest}");
                    } else {
                        clone_url_https = chref.to_string();
                    }
                } else if cname == "ssh" && !chref.is_empty() {
                    clone_url_ssh = chref.to_string();
                }
            }
        }
        repos.push(RemoteRepositoryItem {
            provider_kind: HostingProviderKind::Bitbucket,
            full_name,
            name,
            owner,
            description,
            private,
            fork: r.get("parent").is_some(),
            default_branch,
            language,
            updated_at,
            clone_url_https,
            clone_url_ssh,
        });
    }
    repos
}

fn parse_dc_repos(host_base: &str, arr: Vec<serde_json::Value>) -> Vec<RemoteRepositoryItem> {
    let mut repos = Vec::with_capacity(arr.len());
    for r in arr {
        let slug = r
            .get("slug")
            .or_else(|| r.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("repo")
            .to_string();
        let proj = r
            .get("project")
            .and_then(|p| p.get("key"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let full_name = if proj.is_empty() {
            slug.clone()
        } else {
            format!("{proj}/{slug}")
        };
        let description = r
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let private = !r.get("public").and_then(|v| v.as_bool()).unwrap_or(false);
        let mut clone_url_https = format!("{host_base}/scm/{full_name}.git");
        let mut clone_url_ssh = String::new();
        if let Some(clones) = r
            .get("links")
            .and_then(|l| l.get("clone"))
            .and_then(|c| c.as_array())
        {
            for c in clones {
                let cname = c.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let chref = c.get("href").and_then(|v| v.as_str()).unwrap_or("");
                if cname == "http" || cname == "https" {
                    clone_url_https = chref.to_string();
                } else if cname == "ssh" {
                    clone_url_ssh = chref.to_string();
                }
            }
        }
        repos.push(RemoteRepositoryItem {
            provider_kind: HostingProviderKind::Bitbucket,
            full_name,
            name: slug,
            owner: proj,
            description,
            private,
            fork: r.get("origin").is_some(),
            default_branch: "main".to_string(),
            language: String::new(),
            updated_at: String::new(),
            clone_url_https,
            clone_url_ssh,
        });
    }
    repos
}
