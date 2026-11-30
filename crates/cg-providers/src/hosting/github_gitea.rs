use anyhow::Result;
use cg_core::{HostingAccount, HostingProviderKind};

use crate::http::{
    AuthHeader, MAX_PAGES, encode_url_path_segment, encode_url_path_segments, extract_x_next_page,
    parse_next_link_header, percent_encode, send_with_auth_fallback,
};
use crate::{
    CiCheckRun, CiCheckStatus, HostingVerifyResult, InlineReviewDraft, MergeStrategy,
    PrChangedFile, PrCommitItem, PrReviewEvent, PullRequestItem, PullRequestState, RemoteIssueItem,
    RemoteRepositoryItem, ReviewComment,
};

fn auth_pair(kind: HostingProviderKind, token: &str) -> (AuthHeader<'_>, Option<AuthHeader<'_>>) {
    if kind == HostingProviderKind::GitHub {
        (AuthHeader::Bearer(token), Some(AuthHeader::Token(token)))
    } else {
        (AuthHeader::Token(token), Some(AuthHeader::Bearer(token)))
    }
}

fn accept_header(kind: HostingProviderKind) -> &'static str {
    if kind == HostingProviderKind::GitHub {
        "application/vnd.github+json"
    } else {
        "application/json"
    }
}

fn call_gh_gitea(
    kind: HostingProviderKind,
    method: &str,
    url: &str,
    token: &str,
    json_body: Option<&serde_json::Value>,
) -> Result<ureq::Response> {
    let (primary, secondary) = if token.is_empty() {
        (AuthHeader::None, None)
    } else {
        auth_pair(kind, token)
    };
    send_with_auth_fallback(
        kind.label(),
        method,
        url,
        Some(accept_header(kind)),
        primary,
        secondary,
        json_body,
        token,
    )
}

fn parse_pr_item(pr: &serde_json::Value) -> PullRequestItem {
    let number = pr.get("number").and_then(|v| v.as_u64()).unwrap_or(0);
    let title = pr
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("(untitled)")
        .to_string();
    let author = pr
        .get("user")
        .and_then(|u| u.get("login").or_else(|| u.get("username")))
        .and_then(|v| v.as_str())
        .unwrap_or("author")
        .to_string();
    let source_branch = pr
        .get("head")
        .and_then(|h| h.get("ref"))
        .and_then(|v| v.as_str())
        .unwrap_or("feature")
        .to_string();
    let target_branch = pr
        .get("base")
        .and_then(|b| b.get("ref"))
        .and_then(|v| v.as_str())
        .unwrap_or("main")
        .to_string();
    let is_draft = pr.get("draft").and_then(|v| v.as_bool()).unwrap_or(false);
    let is_merged = pr
        .get("merged")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        || pr.get("merged_at").is_some_and(|v| !v.is_null());
    let state_str = pr.get("state").and_then(|v| v.as_str()).unwrap_or("open");
    let state = if is_merged {
        PullRequestState::Merged
    } else if is_draft {
        PullRequestState::Draft
    } else if state_str.eq_ignore_ascii_case("closed") {
        PullRequestState::Closed
    } else {
        PullRequestState::Open
    };
    let updated_at = pr
        .get("updated_at")
        .and_then(|v| v.as_str())
        .unwrap_or("recently")
        .chars()
        .take(10)
        .collect();
    let description = pr
        .get("body")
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
    kind: HostingProviderKind,
    api_base: &str,
    token: &str,
) -> Result<HostingVerifyResult> {
    let url = format!("{}/user", api_base.trim_end_matches('/'));
    let resp = call_gh_gitea(kind, "GET", &url, token, None)?;
    let scopes = resp
        .header("x-oauth-scopes")
        .unwrap_or(if kind == HostingProviderKind::GitHub {
            "fine-grained / standard"
        } else {
            "oauth2 / api/v1"
        })
        .to_string();
    let json: serde_json::Value = resp.into_json()?;
    let login = json
        .get("login")
        .or_else(|| json.get("username"))
        .and_then(|v| v.as_str())
        .unwrap_or("user")
        .to_string();
    let name = json
        .get("name")
        .or_else(|| json.get("full_name"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(&login)
        .to_string();
    Ok(HostingVerifyResult {
        verified: true,
        username: login.clone(),
        display_name: name,
        scopes_or_info: scopes.clone(),
        summary_message: format!("Connected to {} as @{login} (scopes: {scopes})", kind.label()),
    })
}

pub(crate) fn fetch_pull_requests(
    kind: HostingProviderKind,
    api_base: &str,
    token: &str,
    repo_slug: &str,
) -> Result<Vec<PullRequestItem>> {
    let base = api_base.trim_end_matches('/');
    let slug = encode_url_path_segments(repo_slug);
    let initial_url = if matches!(kind, HostingProviderKind::GiteaForgejo | HostingProviderKind::Codeberg) {
        format!("{base}/repos/{slug}/pulls?state=all&limit=25")
    } else {
        format!("{base}/repos/{slug}/pulls?state=all&per_page=30")
    };

    let mut items = Vec::new();
    let mut next_url = Some(initial_url);
    for _page in 0..MAX_PAGES {
        let Some(url) = next_url.take() else {
            break;
        };
        let resp = call_gh_gitea(kind, "GET", &url, token, None)?;
        let link_next = resp
            .header("link")
            .and_then(|l| parse_next_link_header(l, &url))
            .or_else(|| extract_x_next_page(&resp, &url));
        let arr: Vec<serde_json::Value> = resp.into_json()?;
        let empty_page = arr.is_empty();
        for pr in arr {
            items.push(parse_pr_item(&pr));
        }
        if empty_page {
            break;
        }
        next_url = link_next;
    }
    Ok(items)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn create_pull_request(
    kind: HostingProviderKind,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    title: &str,
    source_branch: &str,
    target_branch: &str,
    description: &str,
) -> Result<PullRequestItem> {
    let url = format!(
        "{}/repos/{}/pulls",
        api_base.trim_end_matches('/'),
        encode_url_path_segments(repo_slug)
    );
    let body = serde_json::json!({
        "title": title,
        "head": source_branch,
        "base": target_branch,
        "body": description,
    });
    let resp = call_gh_gitea(kind, "POST", &url, token, Some(&body))?;
    let json: serde_json::Value = resp.into_json()?;
    Ok(parse_pr_item(&json))
}

pub(crate) fn approve_pull_request(
    kind: HostingProviderKind,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<()> {
    let url = format!(
        "{}/repos/{}/pulls/{pr_number}/reviews",
        api_base.trim_end_matches('/'),
        encode_url_path_segments(repo_slug)
    );
    let event = if matches!(kind, HostingProviderKind::GiteaForgejo | HostingProviderKind::Codeberg) {
        "APPROVED"
    } else {
        "APPROVE"
    };
    let body = serde_json::json!({ "event": event });
    match call_gh_gitea(kind, "POST", &url, token, Some(&body)) {
        Ok(_) => Ok(()),
        Err(e) if matches!(kind, HostingProviderKind::GiteaForgejo | HostingProviderKind::Codeberg) => {
            let fallback = serde_json::json!({ "event": "APPROVE" });
            call_gh_gitea(kind, "POST", &url, token, Some(&fallback)).map(|_| ()).map_err(|_| e)
        }
        Err(e) => Err(e),
    }
}

pub(crate) fn request_changes_pull_request(
    kind: HostingProviderKind,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    body_text: &str,
) -> Result<()> {
    let url = format!(
        "{}/repos/{}/pulls/{pr_number}/reviews",
        api_base.trim_end_matches('/'),
        encode_url_path_segments(repo_slug)
    );
    let body = serde_json::json!({
        "event": "REQUEST_CHANGES",
        "body": if body_text.trim().is_empty() { "Changes requested via CleverGit" } else { body_text.trim() },
    });
    call_gh_gitea(kind, "POST", &url, token, Some(&body))?;
    Ok(())
}

pub(crate) fn merge_pull_request(
    kind: HostingProviderKind,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    strategy: MergeStrategy,
) -> Result<()> {
    let url = format!(
        "{}/repos/{}/pulls/{pr_number}/merge",
        api_base.trim_end_matches('/'),
        encode_url_path_segments(repo_slug)
    );
    let method_str = match strategy {
        MergeStrategy::Merge => "merge",
        MergeStrategy::Squash => "squash",
        MergeStrategy::Rebase => "rebase",
    };
    if matches!(kind, HostingProviderKind::GiteaForgejo | HostingProviderKind::Codeberg) {
        let gitea_body = serde_json::json!({ "Do": method_str });
        match call_gh_gitea(kind, "POST", &url, token, Some(&gitea_body)) {
            Ok(_) => Ok(()),
            Err(e) => {
                let gh_body = serde_json::json!({ "merge_method": method_str });
                call_gh_gitea(kind, "PUT", &url, token, Some(&gh_body))
                    .map(|_| ())
                    .map_err(|_| e)
            }
        }
    } else {
        let gh_body = serde_json::json!({ "merge_method": method_str });
        match call_gh_gitea(kind, "PUT", &url, token, Some(&gh_body)) {
            Ok(_) => Ok(()),
            Err(e) if kind == HostingProviderKind::SelfHostedGit => {
                let gitea_body = serde_json::json!({ "Do": method_str });
                call_gh_gitea(kind, "POST", &url, token, Some(&gitea_body))
                    .map(|_| ())
                    .map_err(|_| e)
            }
            Err(e) => Err(e),
        }
    }
}

pub(crate) fn close_pull_request(
    kind: HostingProviderKind,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<()> {
    let url = format!(
        "{}/repos/{}/pulls/{pr_number}",
        api_base.trim_end_matches('/'),
        encode_url_path_segments(repo_slug)
    );
    let body = serde_json::json!({ "state": "closed" });
    call_gh_gitea(kind, "PATCH", &url, token, Some(&body))?;
    Ok(())
}

fn parse_review_comment(c: &serde_json::Value) -> ReviewComment {
    let id = c.get("id").and_then(|v| v.as_u64());
    let in_reply_to = c.get("in_reply_to_id").and_then(|v| v.as_u64());
    let thread_id = in_reply_to.or(id).map(|v| v.to_string());
    let author = c
        .get("user")
        .and_then(|u| u.get("login").or_else(|| u.get("username")))
        .and_then(|v| v.as_str())
        .unwrap_or("reviewer")
        .to_string();
    let file_path = c
        .get("path")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let new_line_num = c.get("new_line_num").and_then(|v| v.as_u64());
    let old_line_num = c.get("old_line_num").and_then(|v| v.as_u64());
    let line = c
        .get("line")
        .or_else(|| c.get("original_line"))
        .and_then(|v| v.as_u64())
        .or(new_line_num)
        .or(old_line_num)
        .unwrap_or(0) as usize;
    let side = c
        .get("side")
        .and_then(|v| v.as_str())
        .map(|s| s.to_ascii_uppercase())
        .or_else(|| new_line_num.filter(|&n| n > 0).map(|_| "RIGHT".to_string()))
        .or_else(|| old_line_num.filter(|&n| n > 0).map(|_| "LEFT".to_string()))
        .or_else(|| (!file_path.is_empty()).then(|| "RIGHT".to_string()));
    let body = c
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let created_at = c
        .get("created_at")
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
    kind: HostingProviderKind,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<Vec<ReviewComment>> {
    let base = api_base.trim_end_matches('/');
    let slug = encode_url_path_segments(repo_slug);
    let mut out = Vec::new();

    for endpoint in [
        format!("{base}/repos/{slug}/pulls/{pr_number}/comments?per_page=50"),
        format!("{base}/repos/{slug}/issues/{pr_number}/comments?per_page=50"),
    ] {
        let mut next_url = Some(endpoint);
        for _page in 0..MAX_PAGES {
            let Some(url) = next_url.take() else {
                break;
            };
            let resp = call_gh_gitea(kind, "GET", &url, token, None)?;
            let link_next = resp
                .header("link")
                .and_then(|l| parse_next_link_header(l, &url));
            let arr: Vec<serde_json::Value> = resp.into_json()?;
            let empty_page = arr.is_empty();
            for c in arr {
                out.push(parse_review_comment(&c));
            }
            if empty_page {
                break;
            }
            next_url = link_next;
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn add_pr_comment(
    kind: HostingProviderKind,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    file_path: &str,
    line: usize,
    body_text: &str,
) -> Result<()> {
    let base = api_base.trim_end_matches('/');
    let slug = encode_url_path_segments(repo_slug);
    if file_path.trim().is_empty() {
        let url = format!("{base}/repos/{slug}/issues/{pr_number}/comments");
        let body = serde_json::json!({ "body": body_text });
        call_gh_gitea(kind, "POST", &url, token, Some(&body))?;
        return Ok(());
    }

    let pr_url = format!("{base}/repos/{slug}/pulls/{pr_number}");
    let head_sha = call_gh_gitea(kind, "GET", &pr_url, token, None)
        .ok()
        .and_then(|r| r.into_json::<serde_json::Value>().ok())
        .and_then(|v| {
            v.get("head")
                .and_then(|h| h.get("sha"))
                .and_then(|s| s.as_str())
                .map(str::to_string)
        });

    let url = format!("{base}/repos/{slug}/pulls/{pr_number}/comments");
    let mut payload = serde_json::json!({
        "body": body_text,
        "path": file_path,
        "line": line.max(1),
        "side": "RIGHT",
    });
    if let Some(sha) = head_sha
        && let Some(obj) = payload.as_object_mut()
    {
        obj.insert("commit_id".to_string(), serde_json::Value::String(sha));
    }
    call_gh_gitea(kind, "POST", &url, token, Some(&payload))?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn submit_pr_review(
    kind: HostingProviderKind,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    event: PrReviewEvent,
    body_text: &str,
    inline_comments: &[InlineReviewDraft],
) -> Result<()> {
    let base = api_base.trim_end_matches('/');
    let slug = encode_url_path_segments(repo_slug);
    let url = format!("{base}/repos/{slug}/pulls/{pr_number}/reviews");
    let is_gitea = matches!(
        kind,
        HostingProviderKind::GiteaForgejo | HostingProviderKind::Codeberg
    );
    let event_str = match event {
        PrReviewEvent::Approve => {
            if is_gitea {
                "APPROVED"
            } else {
                "APPROVE"
            }
        }
        PrReviewEvent::RequestChanges => "REQUEST_CHANGES",
        PrReviewEvent::Comment => "COMMENT",
    };
    let effective_body = if body_text.trim().is_empty()
        && event == PrReviewEvent::RequestChanges
        && inline_comments.is_empty()
    {
        "Changes requested via CleverGit"
    } else {
        body_text.trim()
    };
    let comments_json: Vec<serde_json::Value> = inline_comments
        .iter()
        .map(|draft| {
            let line_num = draft.line.max(1);
            let is_left = draft.side.eq_ignore_ascii_case("LEFT");
            if is_gitea {
                serde_json::json!({
                    "path": draft.file_path.trim(),
                    "body": draft.body,
                    "new_position": if is_left { 0 } else { line_num },
                    "old_position": if is_left { line_num } else { 0 },
                })
            } else {
                serde_json::json!({
                    "path": draft.file_path.trim(),
                    "line": line_num,
                    "side": if is_left { "LEFT" } else { "RIGHT" },
                    "body": draft.body,
                })
            }
        })
        .collect();
    let payload = serde_json::json!({
        "event": event_str,
        "body": effective_body,
        "comments": comments_json,
    });
    call_gh_gitea(kind, "POST", &url, token, Some(&payload))?;
    Ok(())
}

pub(crate) fn reply_to_pr_comment(
    kind: HostingProviderKind,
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
                "Invalid comment ID '{}': expected positive integer",
                thread_or_comment_id.trim()
            )
        })?;
    let base = api_base.trim_end_matches('/');
    let slug = encode_url_path_segments(repo_slug);
    let url = format!("{base}/repos/{slug}/pulls/{pr_number}/comments/{cid}/replies");
    let payload = serde_json::json!({ "body": body_text });
    let resp = match call_gh_gitea(kind, "POST", &url, token, Some(&payload)) {
        Ok(r) => r,
        Err(err)
            if matches!(
                kind,
                HostingProviderKind::GiteaForgejo | HostingProviderKind::Codeberg
            ) && (err.to_string().starts_with("404 Not Found")
                || err.to_string().contains("HTTP 405")) =>
        {
            let fallback_url = format!("{base}/repos/{slug}/issues/{pr_number}/comments");
            call_gh_gitea(kind, "POST", &fallback_url, token, Some(&payload))?
        }
        Err(err) => return Err(err),
    };
    let json: serde_json::Value = resp.into_json()?;
    let mut comment = parse_review_comment(&json);
    if comment.in_reply_to.is_none() {
        comment.in_reply_to = Some(cid);
        comment.thread_id = Some(cid.to_string());
    }
    if comment.thread_id.is_none() {
        comment.thread_id = Some(cid.to_string());
    }
    Ok(comment)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update_pull_request(
    kind: HostingProviderKind,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    title: Option<&str>,
    body: Option<&str>,
    target_branch: Option<&str>,
) -> Result<PullRequestItem> {
    let base = api_base.trim_end_matches('/');
    let slug = encode_url_path_segments(repo_slug);
    let url = format!("{base}/repos/{slug}/pulls/{pr_number}");
    let mut map = serde_json::Map::new();
    if let Some(t) = title {
        map.insert("title".to_string(), serde_json::json!(t.trim()));
    }
    if let Some(b) = body {
        map.insert("body".to_string(), serde_json::json!(b));
    }
    if let Some(tb) = target_branch {
        map.insert("base".to_string(), serde_json::json!(tb.trim()));
    }
    let resp = call_gh_gitea(
        kind,
        "PATCH",
        &url,
        token,
        Some(&serde_json::Value::Object(map)),
    )?;
    let json: serde_json::Value = resp.into_json()?;
    Ok(parse_pr_item(&json))
}

pub(crate) fn fetch_pr_commits(
    kind: HostingProviderKind,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<Vec<PrCommitItem>> {
    let base = api_base.trim_end_matches('/');
    let slug = encode_url_path_segments(repo_slug);
    let mut next_url = Some(format!("{base}/repos/{slug}/pulls/{pr_number}/commits?per_page=50"));
    let mut items = Vec::new();
    for _page in 0..MAX_PAGES {
        let Some(url) = next_url.take() else {
            break;
        };
        let resp = call_gh_gitea(kind, "GET", &url, token, None)?;
        let link_next = resp
            .header("link")
            .and_then(|l| parse_next_link_header(l, &url));
        let arr: Vec<serde_json::Value> = resp.into_json()?;
        let empty = arr.is_empty();
        for c in arr {
            let sha = c
                .get("sha")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let short_sha: String = sha.chars().take(7).collect();
            let message = c
                .get("commit")
                .and_then(|cm| cm.get("message"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .lines()
                .next()
                .unwrap_or("")
                .to_string();
            let author = c
                .get("commit")
                .and_then(|cm| cm.get("author"))
                .and_then(|a| a.get("name"))
                .and_then(|v| v.as_str())
                .or_else(|| {
                    c.get("author")
                        .and_then(|a| a.get("login"))
                        .and_then(|v| v.as_str())
                })
                .unwrap_or("author")
                .to_string();
            let date = c
                .get("commit")
                .and_then(|cm| cm.get("author"))
                .and_then(|a| a.get("date"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .chars()
                .take(10)
                .collect();
            items.push(PrCommitItem {
                sha,
                short_sha,
                message,
                author,
                date,
            });
        }
        if empty {
            break;
        }
        next_url = link_next;
    }
    Ok(items)
}

pub(crate) fn fetch_pr_diff(
    kind: HostingProviderKind,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<Vec<PrChangedFile>> {
    let base = api_base.trim_end_matches('/');
    let slug = encode_url_path_segments(repo_slug);
    let mut next_url = Some(format!("{base}/repos/{slug}/pulls/{pr_number}/files?per_page=50"));
    let mut files = Vec::new();
    for _page in 0..MAX_PAGES {
        let Some(url) = next_url.take() else {
            break;
        };
        let resp = call_gh_gitea(kind, "GET", &url, token, None)?;
        let link_next = resp
            .header("link")
            .and_then(|l| parse_next_link_header(l, &url));
        let arr: Vec<serde_json::Value> = resp.into_json()?;
        let empty = arr.is_empty();
        for f in arr {
            files.push(PrChangedFile {
                filename: f
                    .get("filename")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                status: f
                    .get("status")
                    .and_then(|v| v.as_str())
                    .unwrap_or("modified")
                    .to_string(),
                additions: f.get("additions").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                deletions: f.get("deletions").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                patch: f
                    .get("patch")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            });
        }
        if empty {
            break;
        }
        next_url = link_next;
    }
    Ok(files)
}

pub(crate) fn fetch_ci_checks(
    kind: HostingProviderKind,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<Vec<CiCheckRun>> {
    let base = api_base.trim_end_matches('/');
    let slug = encode_url_path_segments(repo_slug);
    let pr_url = format!("{base}/repos/{slug}/pulls/{pr_number}");
    let pr_json: serde_json::Value = call_gh_gitea(kind, "GET", &pr_url, token, None)?.into_json()?;
    let sha = pr_json
        .get("head")
        .and_then(|h| h.get("sha"))
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .trim();
    if sha.is_empty() {
        return Ok(Vec::new());
    }
    let sha_enc = encode_url_path_segment(sha);

    let check_runs_url = format!("{base}/repos/{slug}/commits/{sha_enc}/check-runs");
    if let Ok(resp) = call_gh_gitea(kind, "GET", &check_runs_url, token, None)
        && let Ok(json) = resp.into_json::<serde_json::Value>()
        && let Some(runs) = json.get("check_runs").and_then(|v| v.as_array())
        && !runs.is_empty()
    {
        return Ok(runs
            .iter()
            .map(|r| {
                let name = r
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("check")
                    .to_string();
                let raw_status = r.get("status").and_then(|v| v.as_str()).unwrap_or("");
                let conclusion = r
                    .get("conclusion")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let status = if raw_status != "completed" {
                    CiCheckStatus::Running
                } else {
                    match conclusion.as_str() {
                        "success" | "neutral" | "skipped" => CiCheckStatus::Success,
                        "action_required" | "stale" => CiCheckStatus::Warning,
                        _ => CiCheckStatus::Failed,
                    }
                };
                let details_url = r
                    .get("html_url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                CiCheckRun {
                    name,
                    status,
                    conclusion,
                    details_url,
                }
            })
            .collect());
    }

    let status_url = format!("{base}/repos/{slug}/commits/{sha_enc}/status");
    let status_json: serde_json::Value =
        call_gh_gitea(kind, "GET", &status_url, token, None)?.into_json()?;
    let mut out = Vec::new();
    if let Some(statuses) = status_json.get("statuses").and_then(|v| v.as_array()) {
        for st in statuses {
            let state = st.get("state").and_then(|v| v.as_str()).unwrap_or("pending");
            let status = match state {
                "success" => CiCheckStatus::Success,
                "pending" => CiCheckStatus::Running,
                _ => CiCheckStatus::Failed,
            };
            out.push(CiCheckRun {
                name: st
                    .get("context")
                    .and_then(|v| v.as_str())
                    .unwrap_or("ci")
                    .to_string(),
                status,
                conclusion: state.to_string(),
                details_url: st
                    .get("target_url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            });
        }
    }
    Ok(out)
}

pub(crate) fn list_issues(
    kind: HostingProviderKind,
    api_base: &str,
    token: &str,
    repo_slug: &str,
) -> Result<Vec<RemoteIssueItem>> {
    let base = api_base.trim_end_matches('/');
    let slug = encode_url_path_segments(repo_slug);
    let mut next_url = Some(format!("{base}/repos/{slug}/issues?state=open&per_page=30"));
    let mut out = Vec::new();
    for _page in 0..MAX_PAGES {
        let Some(url) = next_url.take() else {
            break;
        };
        let resp = call_gh_gitea(kind, "GET", &url, token, None)?;
        let link_next = resp
            .header("link")
            .and_then(|l| parse_next_link_header(l, &url));
        let arr: Vec<serde_json::Value> = resp.into_json()?;
        let empty = arr.is_empty();
        for item in arr {
            if item.get("pull_request").is_some() {
                continue;
            }
            out.push(RemoteIssueItem {
                number: item.get("number").and_then(|v| v.as_u64()).unwrap_or(0),
                title: item
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                state: item
                    .get("state")
                    .and_then(|v| v.as_str())
                    .unwrap_or("open")
                    .to_string(),
                author: item
                    .get("user")
                    .and_then(|u| u.get("login"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                body: item
                    .get("body")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                updated_at: item
                    .get("updated_at")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .chars()
                    .take(10)
                    .collect(),
            });
        }
        if empty {
            break;
        }
        next_url = link_next;
    }
    Ok(out)
}

pub(crate) fn create_issue(
    kind: HostingProviderKind,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    title: &str,
    body_text: &str,
) -> Result<RemoteIssueItem> {
    let url = format!(
        "{}/repos/{}/issues",
        api_base.trim_end_matches('/'),
        encode_url_path_segments(repo_slug)
    );
    let payload = serde_json::json!({ "title": title, "body": body_text });
    let item: serde_json::Value =
        call_gh_gitea(kind, "POST", &url, token, Some(&payload))?.into_json()?;
    Ok(RemoteIssueItem {
        number: item.get("number").and_then(|v| v.as_u64()).unwrap_or(0),
        title: item
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or(title)
            .to_string(),
        state: item
            .get("state")
            .and_then(|v| v.as_str())
            .unwrap_or("open")
            .to_string(),
        author: item
            .get("user")
            .and_then(|u| u.get("login"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        body: item
            .get("body")
            .and_then(|v| v.as_str())
            .unwrap_or(body_text)
            .to_string(),
        updated_at: item
            .get("updated_at")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .chars()
            .take(10)
            .collect(),
    })
}

pub(crate) fn close_issue(
    kind: HostingProviderKind,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    issue_number: u64,
) -> Result<()> {
    let url = format!(
        "{}/repos/{}/issues/{issue_number}",
        api_base.trim_end_matches('/'),
        encode_url_path_segments(repo_slug)
    );
    let payload = serde_json::json!({ "state": "closed" });
    call_gh_gitea(kind, "PATCH", &url, token, Some(&payload))?;
    Ok(())
}

pub(crate) fn create_remote_branch(
    kind: HostingProviderKind,
    api_base: &str,
    token: &str,
    repo_slug: &str,
    branch_name: &str,
    from_sha: &str,
) -> Result<()> {
    let base = api_base.trim_end_matches('/');
    let slug = encode_url_path_segments(repo_slug);
    let clean_branch = branch_name.trim().trim_start_matches("refs/heads/");
    if matches!(kind, HostingProviderKind::GiteaForgejo | HostingProviderKind::Codeberg) {
        let url = format!("{base}/repos/{slug}/branches");
        let payload = serde_json::json!({
            "new_branch_name": clean_branch,
            "old_ref_name": from_sha,
        });
        call_gh_gitea(kind, "POST", &url, token, Some(&payload))?;
    } else {
        let url = format!("{base}/repos/{slug}/git/refs");
        let payload = serde_json::json!({
            "ref": format!("refs/heads/{clean_branch}"),
            "sha": from_sha,
        });
        call_gh_gitea(kind, "POST", &url, token, Some(&payload))?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn create_remote_repository(
    kind: HostingProviderKind,
    api_base: &str,
    host_base: &str,
    host_domain: &str,
    token: &str,
    name: &str,
    description: &str,
    private: bool,
) -> Result<RemoteRepositoryItem> {
    let url = format!("{}/user/repos", api_base.trim_end_matches('/'));
    let payload = serde_json::json!({
        "name": name,
        "description": description,
        "private": private,
    });
    let json: serde_json::Value =
        call_gh_gitea(kind, "POST", &url, token, Some(&payload))?.into_json()?;
    let mut items = parse_repos(kind, host_base, host_domain, vec![json]);
    items
        .pop()
        .ok_or_else(|| anyhow::anyhow!("Empty repository creation response"))
}

pub(crate) fn list_user_repositories(
    kind: HostingProviderKind,
    api_base: &str,
    host_base: &str,
    host_domain: &str,
    token: &str,
) -> Result<Vec<RemoteRepositoryItem>> {
    let base = api_base.trim_end_matches('/');
    let initial_url = if kind == HostingProviderKind::GitHub {
        format!(
            "{base}/user/repos?per_page=100&sort=updated&affiliation=owner,collaborator,organization_member"
        )
    } else {
        format!("{base}/user/repos?limit=100")
    };
    let mut arr = Vec::new();
    let mut next_url = Some(initial_url);
    for _page in 0..MAX_PAGES {
        let Some(url) = next_url.take() else {
            break;
        };
        let resp = call_gh_gitea(kind, "GET", &url, token, None)?;
        let link_next = resp
            .header("link")
            .and_then(|l| parse_next_link_header(l, &url));
        let page_arr: Vec<serde_json::Value> = resp.into_json()?;
        let empty = page_arr.is_empty();
        arr.extend(page_arr);
        if empty {
            break;
        }
        next_url = link_next;
    }

    if arr.is_empty()
        && matches!(
            kind,
            HostingProviderKind::Codeberg
                | HostingProviderKind::GiteaForgejo
                | HostingProviderKind::SelfHostedGit
        )
        && let Ok(starred_resp) =
            call_gh_gitea(kind, "GET", &format!("{base}/user/starred?limit=50"), token, None)
        && let Ok(starred_arr) = starred_resp.into_json::<Vec<serde_json::Value>>()
    {
        arr.extend(starred_arr);
    }

    Ok(parse_repos(kind, host_base, host_domain, arr))
}

pub(crate) fn search_provider_repositories(
    kind: HostingProviderKind,
    api_base: &str,
    host_base: &str,
    host_domain: &str,
    token: &str,
    query: &str,
) -> Result<Vec<RemoteRepositoryItem>> {
    let base = api_base.trim_end_matches('/');
    let q_raw = query.trim();
    let q_src = if q_raw.is_empty() { "git" } else { q_raw };
    let q_enc = percent_encode(q_src);

    if kind == HostingProviderKind::GitHub {
        let url =
            format!("{base}/search/repositories?q={q_enc}&sort=stars&order=desc&per_page=50");
        let resp = call_gh_gitea(kind, "GET", &url, token, None)?;
        let json: serde_json::Value = resp.into_json()?;
        let arr = json
            .get("items")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(parse_repos(kind, host_base, host_domain, arr))
    } else {
        let url = if q_raw.is_empty() {
            format!("{base}/repos/search?limit=50&sort=updated&order=desc")
        } else {
            format!("{base}/repos/search?q={q_enc}&limit=50&sort=updated&order=desc")
        };
        let resp = call_gh_gitea(kind, "GET", &url, token, None)?;
        let json: serde_json::Value = resp.into_json()?;
        let arr = if let Some(data) = json.get("data").and_then(|v| v.as_array()) {
            data.clone()
        } else if let Some(a) = json.as_array() {
            a.clone()
        } else {
            Vec::new()
        };
        Ok(parse_repos(kind, host_base, host_domain, arr))
    }
}

pub(crate) fn parse_repos(
    kind: HostingProviderKind,
    host_base: &str,
    host_domain: &str,
    arr: Vec<serde_json::Value>,
) -> Vec<RemoteRepositoryItem> {
    let mut repos = Vec::with_capacity(arr.len());
    for r in arr {
        let name = r
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("repo")
            .to_string();
        let owner = r
            .get("owner")
            .and_then(|o| o.get("login").or_else(|| o.get("username")))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let full_name = r
            .get("full_name")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{owner}/{name}"));
        let description = r
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let private = r.get("private").and_then(|v| v.as_bool()).unwrap_or(false);
        let fork = r.get("fork").and_then(|v| v.as_bool()).unwrap_or(false);
        let default_branch = r
            .get("default_branch")
            .and_then(|v| v.as_str())
            .unwrap_or("main")
            .to_string();
        let language = r
            .get("language")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let updated_at: String = r
            .get("updated_at")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .chars()
            .take(10)
            .collect();
        let clone_url_https = r
            .get("clone_url")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{host_base}/{full_name}.git"));
        let clone_url_ssh = r
            .get("ssh_url")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("git@{host_domain}:{full_name}.git"));
        repos.push(RemoteRepositoryItem {
            provider_kind: kind,
            full_name,
            name,
            owner,
            description,
            private,
            fork,
            default_branch,
            language,
            updated_at,
            clone_url_https,
            clone_url_ssh,
        });
    }
    repos
}

#[allow(dead_code)]
fn _unused_hosting_account_check(_: &HostingAccount) {}
