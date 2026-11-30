use anyhow::Result;
use cg_core::HostingProviderKind;

use crate::http::{
    AuthHeader, MAX_PAGES, extract_x_next_page, parse_next_link_header, percent_encode,
    send_with_auth_fallback,
};
use crate::{
    CiCheckRun, CiCheckStatus, HostingVerifyResult, InlineReviewDraft, MergeStrategy,
    PrChangedFile, PrCommitItem, PrReviewEvent, PullRequestItem, PullRequestState, RemoteIssueItem,
    RemoteRepositoryItem, ReviewComment,
};

fn call_gitlab(
    method: &str,
    url: &str,
    token: &str,
    json_body: Option<&serde_json::Value>,
) -> Result<ureq::Response> {
    let (primary, secondary) = if token.is_empty() {
        (AuthHeader::None, None)
    } else {
        (
            AuthHeader::Bearer(token),
            Some(AuthHeader::PrivateToken(token)),
        )
    };
    send_with_auth_fallback(
        "GitLab",
        method,
        url,
        Some("application/json"),
        primary,
        secondary,
        json_body,
        token,
    )
}

fn parse_mr_item(mr: &serde_json::Value) -> PullRequestItem {
    let number = mr.get("iid").and_then(|v| v.as_u64()).unwrap_or(0);
    let title = mr
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("(untitled)")
        .to_string();
    let author = mr
        .get("author")
        .and_then(|u| u.get("username").or_else(|| u.get("name")))
        .and_then(|v| v.as_str())
        .unwrap_or("author")
        .to_string();
    let source_branch = mr
        .get("source_branch")
        .and_then(|v| v.as_str())
        .unwrap_or("feature")
        .to_string();
    let target_branch = mr
        .get("target_branch")
        .and_then(|v| v.as_str())
        .unwrap_or("main")
        .to_string();
    let is_draft = mr.get("draft").and_then(|v| v.as_bool()).unwrap_or(false)
        || mr
            .get("work_in_progress")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
    let state_str = mr.get("state").and_then(|v| v.as_str()).unwrap_or("opened");
    let state = if state_str == "merged" {
        PullRequestState::Merged
    } else if is_draft {
        PullRequestState::Draft
    } else if state_str == "closed" {
        PullRequestState::Closed
    } else {
        PullRequestState::Open
    };
    let updated_at = mr
        .get("updated_at")
        .and_then(|v| v.as_str())
        .unwrap_or("recently")
        .chars()
        .take(10)
        .collect();
    let description = mr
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

pub(crate) fn verify_connection(api_base: &str, token: &str) -> Result<HostingVerifyResult> {
    let url = format!("{}/user", api_base.trim_end_matches('/'));
    let resp = call_gitlab("GET", &url, token, None)?;
    let json: serde_json::Value = resp.into_json()?;
    let username = json
        .get("username")
        .and_then(|v| v.as_str())
        .unwrap_or("gitlab-user")
        .to_string();
    let name = json
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(&username)
        .to_string();
    Ok(HostingVerifyResult {
        verified: true,
        username: username.clone(),
        display_name: name,
        scopes_or_info: "api, read_user, read_repository, write_repository".to_string(),
        summary_message: format!("Connected to GitLab as @{username}"),
    })
}

pub(crate) fn fetch_pull_requests(
    api_base: &str,
    token: &str,
    repo_slug: &str,
) -> Result<Vec<PullRequestItem>> {
    let encoded_slug = percent_encode(repo_slug.trim_matches('/'));
    let mut next_url = Some(format!(
        "{}/projects/{}/merge_requests?state=all&per_page=30",
        api_base.trim_end_matches('/'),
        encoded_slug
    ));
    let mut items = Vec::new();
    for _page in 0..MAX_PAGES {
        let Some(url) = next_url.take() else {
            break;
        };
        let resp = call_gitlab("GET", &url, token, None)?;
        let header_next = extract_x_next_page(&resp, &url).or_else(|| {
            resp.header("link")
                .and_then(|l| parse_next_link_header(l, &url))
        });
        let arr: Vec<serde_json::Value> = resp.into_json()?;
        let empty = arr.is_empty();
        for mr in arr {
            items.push(parse_mr_item(&mr));
        }
        if empty {
            break;
        }
        next_url = header_next;
    }
    Ok(items)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn create_pull_request(
    api_base: &str,
    token: &str,
    repo_slug: &str,
    title: &str,
    source_branch: &str,
    target_branch: &str,
    description: &str,
) -> Result<PullRequestItem> {
    let encoded_slug = percent_encode(repo_slug.trim_matches('/'));
    let url = format!(
        "{}/projects/{}/merge_requests",
        api_base.trim_end_matches('/'),
        encoded_slug
    );
    let body = serde_json::json!({
        "title": title,
        "source_branch": source_branch,
        "target_branch": target_branch,
        "description": description,
    });
    let resp = call_gitlab("POST", &url, token, Some(&body))?;
    let json: serde_json::Value = resp.into_json()?;
    Ok(parse_mr_item(&json))
}

pub(crate) fn approve_pull_request(
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<()> {
    let encoded_slug = percent_encode(repo_slug.trim_matches('/'));
    let url = format!(
        "{}/projects/{}/merge_requests/{pr_number}/approve",
        api_base.trim_end_matches('/'),
        encoded_slug
    );
    call_gitlab("POST", &url, token, Some(&serde_json::json!({})))?;
    Ok(())
}

pub(crate) fn request_changes_pull_request(
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    body_text: &str,
) -> Result<()> {
    let base = api_base.trim_end_matches('/');
    let encoded_slug = percent_encode(repo_slug.trim_matches('/'));
    let unapprove_url = format!("{base}/projects/{encoded_slug}/merge_requests/{pr_number}/unapprove");
    let _ = call_gitlab("POST", &unapprove_url, token, Some(&serde_json::json!({})));
    let note_body = if body_text.trim().is_empty() {
        "Changes requested via CleverGit".to_string()
    } else {
        format!("Changes requested: {}", body_text.trim())
    };
    add_pr_comment(api_base, token, repo_slug, pr_number, "", 0, &note_body)
}

pub(crate) fn merge_pull_request(
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    strategy: MergeStrategy,
) -> Result<()> {
    let encoded_slug = percent_encode(repo_slug.trim_matches('/'));
    let url = format!(
        "{}/projects/{}/merge_requests/{pr_number}/merge",
        api_base.trim_end_matches('/'),
        encoded_slug
    );
    let body = serde_json::json!({
        "squash": matches!(strategy, MergeStrategy::Squash),
    });
    call_gitlab("PUT", &url, token, Some(&body))?;
    Ok(())
}

pub(crate) fn close_pull_request(
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<()> {
    let encoded_slug = percent_encode(repo_slug.trim_matches('/'));
    let url = format!(
        "{}/projects/{}/merge_requests/{pr_number}",
        api_base.trim_end_matches('/'),
        encoded_slug
    );
    let body = serde_json::json!({ "state_event": "close" });
    call_gitlab("PUT", &url, token, Some(&body))?;
    Ok(())
}

fn fetch_mr_diff_refs(
    base: &str,
    token: &str,
    encoded_slug: &str,
    pr_number: u64,
) -> Result<(String, String, String)> {
    let url = format!("{base}/projects/{encoded_slug}/merge_requests/{pr_number}");
    let json: serde_json::Value = call_gitlab("GET", &url, token, None)?.into_json()?;
    let diff_refs = json.get("diff_refs").ok_or_else(|| {
        anyhow::anyhow!("GitLab merge request !{pr_number} is missing diff_refs")
    })?;
    let base_sha = diff_refs
        .get("base_sha")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let start_sha = diff_refs
        .get("start_sha")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let head_sha = diff_refs
        .get("head_sha")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if base_sha.is_empty() || start_sha.is_empty() || head_sha.is_empty() {
        anyhow::bail!(
            "GitLab merge request !{pr_number} has incomplete diff_refs (base_sha/start_sha/head_sha)"
        );
    }
    Ok((base_sha, start_sha, head_sha))
}

#[allow(clippy::too_many_arguments)]
fn post_inline_discussion(
    base: &str,
    token: &str,
    encoded_slug: &str,
    pr_number: u64,
    diff_refs: &(String, String, String),
    file_path: &str,
    line: usize,
    side: &str,
    body_text: &str,
) -> Result<()> {
    let url = format!("{base}/projects/{encoded_slug}/merge_requests/{pr_number}/discussions");
    let clean_path = file_path.trim().trim_start_matches('/');
    if clean_path.is_empty() {
        anyhow::bail!("Inline review comment file_path cannot be empty");
    }
    let line_num = line.max(1);
    let (base_sha, start_sha, head_sha) = diff_refs;
    let mut pos = serde_json::Map::new();
    pos.insert("position_type".to_string(), serde_json::json!("text"));
    pos.insert("base_sha".to_string(), serde_json::json!(base_sha));
    pos.insert("start_sha".to_string(), serde_json::json!(start_sha));
    pos.insert("head_sha".to_string(), serde_json::json!(head_sha));
    pos.insert("new_path".to_string(), serde_json::json!(clean_path));
    pos.insert("old_path".to_string(), serde_json::json!(clean_path));
    if side.eq_ignore_ascii_case("LEFT") {
        pos.insert("old_line".to_string(), serde_json::json!(line_num));
    } else {
        pos.insert("new_line".to_string(), serde_json::json!(line_num));
    }
    let payload = serde_json::json!({
        "body": body_text,
        "position": serde_json::Value::Object(pos),
    });
    call_gitlab("POST", &url, token, Some(&payload))?;
    Ok(())
}

fn parse_gitlab_note(
    n: &serde_json::Value,
    disc_id: Option<&str>,
    root_note_id: Option<u64>,
) -> ReviewComment {
    let id = n.get("id").and_then(|v| v.as_u64());
    let thread_id = disc_id
        .map(str::to_string)
        .or_else(|| id.map(|v| v.to_string()));
    let in_reply_to = root_note_id.filter(|&root| Some(root) != id);
    let author = n
        .get("author")
        .and_then(|a| a.get("username").or_else(|| a.get("name")))
        .and_then(|v| v.as_str())
        .unwrap_or("reviewer")
        .to_string();
    let pos = n.get("position");
    let file_path = pos
        .and_then(|p| p.get("new_path").or_else(|| p.get("old_path")))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let new_line = pos.and_then(|p| p.get("new_line")).and_then(|v| v.as_u64());
    let old_line = pos.and_then(|p| p.get("old_line")).and_then(|v| v.as_u64());
    let (line, side) = if let Some(nl) = new_line {
        (nl as usize, Some("RIGHT".to_string()))
    } else if let Some(ol) = old_line {
        (ol as usize, Some("LEFT".to_string()))
    } else if !file_path.is_empty() {
        (0, Some("RIGHT".to_string()))
    } else {
        (0, None)
    };
    let body = n
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let created_at = n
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
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<Vec<ReviewComment>> {
    let encoded_slug = percent_encode(repo_slug.trim_matches('/'));
    let mut next_url = Some(format!(
        "{}/projects/{}/merge_requests/{pr_number}/discussions?per_page=50",
        api_base.trim_end_matches('/'),
        encoded_slug
    ));
    let mut out = Vec::new();
    for _page in 0..MAX_PAGES {
        let Some(url) = next_url.take() else {
            break;
        };
        let resp = call_gitlab("GET", &url, token, None)?;
        let header_next = extract_x_next_page(&resp, &url).or_else(|| {
            resp.header("link")
                .and_then(|l| parse_next_link_header(l, &url))
        });
        let arr: Vec<serde_json::Value> = resp.into_json()?;
        let empty = arr.is_empty();
        for disc in arr {
            let disc_id = disc.get("id").and_then(|v| v.as_str());
            let Some(notes) = disc.get("notes").and_then(|v| v.as_array()) else {
                continue;
            };
            let mut root_note_id: Option<u64> = None;
            for n in notes {
                if n.get("system").and_then(|v| v.as_bool()).unwrap_or(false) {
                    continue;
                }
                let comment = parse_gitlab_note(n, disc_id, root_note_id);
                if root_note_id.is_none() {
                    root_note_id = comment.id;
                }
                out.push(comment);
            }
        }
        if empty {
            break;
        }
        next_url = header_next;
    }
    Ok(out)
}

pub(crate) fn add_pr_comment(
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    file_path: &str,
    line: usize,
    body_text: &str,
) -> Result<()> {
    let base = api_base.trim_end_matches('/');
    let encoded_slug = percent_encode(repo_slug.trim_matches('/'));
    if file_path.trim().is_empty() {
        let url = format!("{base}/projects/{encoded_slug}/merge_requests/{pr_number}/notes");
        let payload = serde_json::json!({ "body": body_text });
        call_gitlab("POST", &url, token, Some(&payload))?;
        return Ok(());
    }
    if file_path.trim().trim_start_matches('/').is_empty() {
        anyhow::bail!("Inline review comment file_path cannot be empty");
    }

    let diff_refs = fetch_mr_diff_refs(base, token, &encoded_slug, pr_number)?;
    post_inline_discussion(
        base,
        token,
        &encoded_slug,
        pr_number,
        &diff_refs,
        file_path,
        line,
        "RIGHT",
        body_text,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn submit_pr_review(
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    event: PrReviewEvent,
    body_text: &str,
    inline_comments: &[InlineReviewDraft],
) -> Result<()> {
    let base = api_base.trim_end_matches('/');
    let encoded_slug = percent_encode(repo_slug.trim_matches('/'));
    if !inline_comments.is_empty() {
        let diff_refs = fetch_mr_diff_refs(base, token, &encoded_slug, pr_number)?;
        for draft in inline_comments {
            post_inline_discussion(
                base,
                token,
                &encoded_slug,
                pr_number,
                &diff_refs,
                &draft.file_path,
                draft.line,
                &draft.side,
                &draft.body,
            )?;
        }
    }

    if !body_text.trim().is_empty() {
        let note_body = match event {
            PrReviewEvent::RequestChanges => format!("Changes requested: {}", body_text.trim()),
            _ => body_text.trim().to_string(),
        };
        add_pr_comment(api_base, token, repo_slug, pr_number, "", 0, &note_body)?;
    } else if event == PrReviewEvent::RequestChanges && inline_comments.is_empty() {
        add_pr_comment(
            api_base,
            token,
            repo_slug,
            pr_number,
            "",
            0,
            "Changes requested via CleverGit",
        )?;
    }

    match event {
        PrReviewEvent::Approve => approve_pull_request(api_base, token, repo_slug, pr_number)?,
        PrReviewEvent::RequestChanges => {
            let unapprove_url =
                format!("{base}/projects/{encoded_slug}/merge_requests/{pr_number}/unapprove");
            let _ = call_gitlab("POST", &unapprove_url, token, Some(&serde_json::json!({})));
        }
        PrReviewEvent::Comment => {}
    }
    Ok(())
}

pub(crate) fn reply_to_pr_comment(
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    thread_or_comment_id: &str,
    body_text: &str,
) -> Result<ReviewComment> {
    let cid = thread_or_comment_id.trim();
    if cid.is_empty()
        || cid == "."
        || cid == ".."
        || !cid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        anyhow::bail!("Invalid GitLab discussion ID '{}'", cid);
    }
    let base = api_base.trim_end_matches('/');
    let encoded_slug = percent_encode(repo_slug.trim_matches('/'));
    let encoded_disc = percent_encode(cid);
    let url = format!(
        "{base}/projects/{encoded_slug}/merge_requests/{pr_number}/discussions/{encoded_disc}/notes"
    );
    let payload = serde_json::json!({ "body": body_text });
    let json: serde_json::Value = call_gitlab("POST", &url, token, Some(&payload))?.into_json()?;
    Ok(parse_gitlab_note(&json, Some(cid), None))
}

pub(crate) fn update_pull_request(
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
    title: Option<&str>,
    body: Option<&str>,
    target_branch: Option<&str>,
) -> Result<PullRequestItem> {
    let base = api_base.trim_end_matches('/');
    let encoded_slug = percent_encode(repo_slug.trim_matches('/'));
    let url = format!("{base}/projects/{encoded_slug}/merge_requests/{pr_number}");
    let mut map = serde_json::Map::new();
    if let Some(t) = title {
        map.insert("title".to_string(), serde_json::json!(t.trim()));
    }
    if let Some(b) = body {
        map.insert("description".to_string(), serde_json::json!(b));
    }
    if let Some(tb) = target_branch {
        map.insert("target_branch".to_string(), serde_json::json!(tb.trim()));
    }
    let json: serde_json::Value =
        call_gitlab("PUT", &url, token, Some(&serde_json::Value::Object(map)))?.into_json()?;
    Ok(parse_mr_item(&json))
}

pub(crate) fn fetch_pr_commits(
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<Vec<PrCommitItem>> {
    let encoded_slug = percent_encode(repo_slug.trim_matches('/'));
    let url = format!(
        "{}/projects/{}/merge_requests/{pr_number}/commits",
        api_base.trim_end_matches('/'),
        encoded_slug
    );
    let arr: Vec<serde_json::Value> = call_gitlab("GET", &url, token, None)?.into_json()?;
    Ok(arr
        .into_iter()
        .map(|c| {
            let sha = c
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let short_sha = c
                .get("short_id")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| sha.chars().take(7).collect());
            let message = c
                .get("title")
                .or_else(|| c.get("message"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .lines()
                .next()
                .unwrap_or("")
                .to_string();
            let author = c
                .get("author_name")
                .and_then(|v| v.as_str())
                .unwrap_or("author")
                .to_string();
            let date = c
                .get("created_at")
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
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<Vec<PrChangedFile>> {
    let encoded_slug = percent_encode(repo_slug.trim_matches('/'));
    let url = format!(
        "{}/projects/{}/merge_requests/{pr_number}/changes",
        api_base.trim_end_matches('/'),
        encoded_slug
    );
    let json: serde_json::Value = call_gitlab("GET", &url, token, None)?.into_json()?;
    let changes = json
        .get("changes")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(changes
        .into_iter()
        .map(|c| {
            let filename = c
                .get("new_path")
                .or_else(|| c.get("old_path"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let status = if c.get("new_file").and_then(|v| v.as_bool()).unwrap_or(false) {
                "added"
            } else if c
                .get("deleted_file")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                "deleted"
            } else if c
                .get("renamed_file")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                "renamed"
            } else {
                "modified"
            }
            .to_string();
            let patch = c
                .get("diff")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let additions = patch
                .lines()
                .filter(|l| l.starts_with('+') && !l.starts_with("+++"))
                .count();
            let deletions = patch
                .lines()
                .filter(|l| l.starts_with('-') && !l.starts_with("---"))
                .count();
            PrChangedFile {
                filename,
                status,
                additions,
                deletions,
                patch,
            }
        })
        .collect())
}

pub(crate) fn fetch_ci_checks(
    api_base: &str,
    token: &str,
    repo_slug: &str,
    pr_number: u64,
) -> Result<Vec<CiCheckRun>> {
    let encoded_slug = percent_encode(repo_slug.trim_matches('/'));
    let url = format!(
        "{}/projects/{}/merge_requests/{pr_number}/pipelines",
        api_base.trim_end_matches('/'),
        encoded_slug
    );
    let arr: Vec<serde_json::Value> = call_gitlab("GET", &url, token, None)?.into_json()?;
    Ok(arr
        .into_iter()
        .map(|p| {
            let id = p.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
            let raw_status = p.get("status").and_then(|v| v.as_str()).unwrap_or("pending");
            let status = match raw_status {
                "success" => CiCheckStatus::Success,
                "running" | "pending" | "created" | "waiting_for_resource" | "preparing" => {
                    CiCheckStatus::Running
                }
                "manual" | "skipped" | "canceled" => CiCheckStatus::Warning,
                _ => CiCheckStatus::Failed,
            };
            let details_url = p
                .get("web_url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            CiCheckRun {
                name: format!("Pipeline #{id}"),
                status,
                conclusion: raw_status.to_string(),
                details_url,
            }
        })
        .collect())
}

pub(crate) fn list_issues(
    api_base: &str,
    token: &str,
    repo_slug: &str,
) -> Result<Vec<RemoteIssueItem>> {
    let encoded_slug = percent_encode(repo_slug.trim_matches('/'));
    let url = format!(
        "{}/projects/{}/issues?state=opened&per_page=30",
        api_base.trim_end_matches('/'),
        encoded_slug
    );
    let arr: Vec<serde_json::Value> = call_gitlab("GET", &url, token, None)?.into_json()?;
    Ok(arr
        .into_iter()
        .map(|i| RemoteIssueItem {
            number: i.get("iid").and_then(|v| v.as_u64()).unwrap_or(0),
            title: i
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            state: i
                .get("state")
                .and_then(|v| v.as_str())
                .unwrap_or("opened")
                .to_string(),
            author: i
                .get("author")
                .and_then(|a| a.get("username"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            body: i
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            updated_at: i
                .get("updated_at")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .chars()
                .take(10)
                .collect(),
        })
        .collect())
}

pub(crate) fn create_issue(
    api_base: &str,
    token: &str,
    repo_slug: &str,
    title: &str,
    body_text: &str,
) -> Result<RemoteIssueItem> {
    let encoded_slug = percent_encode(repo_slug.trim_matches('/'));
    let url = format!(
        "{}/projects/{}/issues",
        api_base.trim_end_matches('/'),
        encoded_slug
    );
    let payload = serde_json::json!({ "title": title, "description": body_text });
    let i: serde_json::Value = call_gitlab("POST", &url, token, Some(&payload))?.into_json()?;
    Ok(RemoteIssueItem {
        number: i.get("iid").and_then(|v| v.as_u64()).unwrap_or(0),
        title: i
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or(title)
            .to_string(),
        state: i
            .get("state")
            .and_then(|v| v.as_str())
            .unwrap_or("opened")
            .to_string(),
        author: i
            .get("author")
            .and_then(|a| a.get("username"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        body: i
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or(body_text)
            .to_string(),
        updated_at: i
            .get("updated_at")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .chars()
            .take(10)
            .collect(),
    })
}

pub(crate) fn close_issue(
    api_base: &str,
    token: &str,
    repo_slug: &str,
    issue_number: u64,
) -> Result<()> {
    let encoded_slug = percent_encode(repo_slug.trim_matches('/'));
    let url = format!(
        "{}/projects/{}/issues/{issue_number}",
        api_base.trim_end_matches('/'),
        encoded_slug
    );
    let payload = serde_json::json!({ "state_event": "close" });
    call_gitlab("PUT", &url, token, Some(&payload))?;
    Ok(())
}

pub(crate) fn create_remote_branch(
    api_base: &str,
    token: &str,
    repo_slug: &str,
    branch_name: &str,
    from_ref: &str,
) -> Result<()> {
    let encoded_slug = percent_encode(repo_slug.trim_matches('/'));
    let url = format!(
        "{}/projects/{}/repository/branches",
        api_base.trim_end_matches('/'),
        encoded_slug
    );
    let payload = serde_json::json!({ "branch": branch_name, "ref": from_ref });
    call_gitlab("POST", &url, token, Some(&payload))?;
    Ok(())
}

pub(crate) fn create_remote_repository(
    api_base: &str,
    host_base: &str,
    host_domain: &str,
    token: &str,
    name: &str,
    description: &str,
    private: bool,
) -> Result<RemoteRepositoryItem> {
    let url = format!("{}/projects", api_base.trim_end_matches('/'));
    let payload = serde_json::json!({
        "name": name,
        "description": description,
        "visibility": if private { "private" } else { "public" },
    });
    let json: serde_json::Value = call_gitlab("POST", &url, token, Some(&payload))?.into_json()?;
    let mut items = parse_repos(host_base, host_domain, vec![json]);
    items
        .pop()
        .ok_or_else(|| anyhow::anyhow!("Empty GitLab project creation response"))
}

pub(crate) fn list_user_repositories(
    api_base: &str,
    host_base: &str,
    host_domain: &str,
    token: &str,
) -> Result<Vec<RemoteRepositoryItem>> {
    let mut next_url = Some(format!(
        "{}/projects?membership=true&per_page=100&order_by=last_activity_at",
        api_base.trim_end_matches('/')
    ));
    let mut arr = Vec::new();
    for _page in 0..MAX_PAGES {
        let Some(url) = next_url.take() else {
            break;
        };
        let resp = call_gitlab("GET", &url, token, None)?;
        let header_next = extract_x_next_page(&resp, &url).or_else(|| {
            resp.header("link")
                .and_then(|l| parse_next_link_header(l, &url))
        });
        let page_arr: Vec<serde_json::Value> = resp.into_json()?;
        let empty = page_arr.is_empty();
        arr.extend(page_arr);
        if empty {
            break;
        }
        next_url = header_next;
    }
    Ok(parse_repos(host_base, host_domain, arr))
}

pub(crate) fn search_provider_repositories(
    api_base: &str,
    host_base: &str,
    host_domain: &str,
    token: &str,
    query: &str,
) -> Result<Vec<RemoteRepositoryItem>> {
    let q_src = if query.trim().is_empty() {
        "git"
    } else {
        query.trim()
    };
    let q_enc = percent_encode(q_src);
    let url = format!(
        "{}/projects?search={q_enc}&per_page=50&order_by=last_activity_at",
        api_base.trim_end_matches('/')
    );
    let arr: Vec<serde_json::Value> = call_gitlab("GET", &url, token, None)?.into_json()?;
    Ok(parse_repos(host_base, host_domain, arr))
}

pub(crate) fn parse_repos(
    host_base: &str,
    host_domain: &str,
    arr: Vec<serde_json::Value>,
) -> Vec<RemoteRepositoryItem> {
    let mut repos = Vec::with_capacity(arr.len());
    for r in arr {
        let name = r
            .get("path")
            .or_else(|| r.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("repo")
            .to_string();
        let full_name = r
            .get("path_with_namespace")
            .and_then(|v| v.as_str())
            .unwrap_or(&name)
            .to_string();
        let owner = r
            .get("namespace")
            .and_then(|n| n.get("full_path").or_else(|| n.get("path")))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let description = r
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let vis = r
            .get("visibility")
            .and_then(|v| v.as_str())
            .unwrap_or("private");
        let private = vis != "public";
        let fork = r.get("forked_from_project").is_some();
        let default_branch = r
            .get("default_branch")
            .and_then(|v| v.as_str())
            .unwrap_or("main")
            .to_string();
        let updated_at: String = r
            .get("last_activity_at")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .chars()
            .take(10)
            .collect();
        let clone_url_https = r
            .get("http_url_to_repo")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{host_base}/{full_name}.git"));
        let clone_url_ssh = r
            .get("ssh_url_to_repo")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("git@{host_domain}:{full_name}.git"));
        repos.push(RemoteRepositoryItem {
            provider_kind: HostingProviderKind::GitLab,
            full_name,
            name,
            owner,
            description,
            private,
            fork,
            default_branch,
            language: String::new(),
            updated_at,
            clone_url_https,
            clone_url_ssh,
        });
    }
    repos
}
