use anyhow::{Result, bail};
use cg_core::JiraConfig;
use serde::{Deserialize, Serialize};

use crate::http::{
    AuthHeader, base64_encode, encode_url_path_segment, map_ureq_error, percent_encode,
    send_request_raw,
};

/// An open Jira ticket retrieved for SmartGit-style commit message selection and push resolution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JiraIssue {
    pub key: String,
    pub summary: String,
    pub status: String,
    pub issue_type: String,
    pub url: String,
}

fn jira_auth(cfg: &JiraConfig) -> Result<(String, bool)> {
    let tok = cfg.api_token.trim();
    if tok.is_empty() {
        bail!("Jira API token is empty.");
    }
    let user = cfg.email_or_username.trim();
    if user.is_empty() {
        Ok((tok.to_string(), true)) // Bearer PAT (Jira Data Center / Server)
    } else {
        Ok((base64_encode(format!("{user}:{tok}").as_bytes()), false)) // Basic (Jira Cloud)
    }
}

pub(crate) fn build_jira_project_jql(project_key: &str) -> String {
    let trimmed = project_key.trim();
    if trimmed.is_empty() {
        "statusCategory != Done ORDER BY updated DESC".to_string()
    } else {
        let escaped = trimmed.replace('\\', "\\\\").replace('"', "\\\"");
        format!("project = \"{escaped}\" AND statusCategory != Done ORDER BY updated DESC")
    }
}

pub(crate) fn is_fallback_resolve_transition_name(name: &str) -> bool {
    let normalized = name.trim().replace('’', "'").to_ascii_lowercase();
    if normalized.is_empty() {
        return false;
    }
    for neg_phrase in [
        "do not",
        "don't",
        "dont",
        "won't",
        "wont",
        "cannot",
        "can't",
        "cant",
        "never",
        "not ",
        "re-open",
        "reopen",
    ] {
        if normalized.contains(neg_phrase) {
            return false;
        }
    }
    let words: Vec<&str> = normalized
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .collect();
    if words.iter().any(|w| {
        matches!(
            *w,
            "not"
                | "no"
                | "don't"
                | "dont"
                | "won't"
                | "wont"
                | "cannot"
                | "can't"
                | "cant"
                | "never"
                | "undone"
                | "unresolved"
                | "unclosed"
                | "reopen"
                | "reopened"
        )
    }) {
        return false;
    }
    words
        .iter()
        .any(|w| matches!(*w, "done" | "resolve" | "resolved" | "close" | "closed"))
}

pub(crate) fn build_jira_adf_comment_body(text: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "doc",
        "version": 1,
        "content": [
            {
                "type": "paragraph",
                "content": [
                    {
                        "type": "text",
                        "text": text
                    }
                ]
            }
        ]
    })
}

/// Fetch open Jira issues assigned to the current user (or within the configured project).
pub fn fetch_open_jira_issues(cfg: &JiraConfig) -> Result<Vec<JiraIssue>> {
    let base = cfg.base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        bail!("Jira Base URL is empty.");
    }
    let (auth_val, is_bearer) = jira_auth(cfg)?;
    let auth = if is_bearer {
        AuthHeader::Bearer(&auth_val)
    } else {
        AuthHeader::Basic(&auth_val)
    };

    let jql = build_jira_project_jql(&cfg.project_key);
    let url = format!(
        "{base}/rest/api/3/search/jql?jql={}&maxResults=30&fields=summary,status,issuetype",
        percent_encode(&jql)
    );
    let resp = match send_request_raw("GET", &url, Some("application/json"), &auth, None, 12) {
        Ok(r) => r,
        Err(_) => {
            // Fallback to Jira Server/DC REST API v2
            let v2_url = format!(
                "{base}/rest/api/2/search?jql={}&maxResults=30&fields=summary,status,issuetype",
                percent_encode(&jql)
            );
            send_request_raw("GET", &v2_url, Some("application/json"), &auth, None, 12)
                .map_err(|e| map_ureq_error("Jira", *e, &cfg.api_token))?
        }
    };

    let json: serde_json::Value = resp
        .into_json()
        .map_err(|e| anyhow::anyhow!("Jira JSON parse error: {e}"))?;
    let mut out = Vec::new();
    if let Some(issues) = json.get("issues").and_then(|v| v.as_array()) {
        for item in issues {
            let key = item
                .get("key")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if key.is_empty() {
                continue;
            }
            let fields = item.get("fields");
            let summary = fields
                .and_then(|f| f.get("summary"))
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let status = fields
                .and_then(|f| f.get("status"))
                .and_then(|s| s.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("Open")
                .to_string();
            let issue_type = fields
                .and_then(|f| f.get("issuetype"))
                .and_then(|t| t.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("Task")
                .to_string();
            out.push(JiraIssue {
                url: format!("{base}/browse/{}", encode_url_path_segment(&key)),
                key,
                summary,
                status,
                issue_type,
            });
        }
    }
    Ok(out)
}

/// Transition (resolve) a Jira issue after pushing commits referencing its key.
pub fn resolve_jira_issue(cfg: &JiraConfig, issue_key: &str, comment: Option<&str>) -> Result<()> {
    let base = cfg.base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        bail!("Jira Base URL is empty.");
    }
    let key = issue_key.trim();
    if key.is_empty() {
        bail!("Jira issue key is empty.");
    }
    let (auth_val, is_bearer) = jira_auth(cfg)?;
    let auth = if is_bearer {
        AuthHeader::Bearer(&auth_val)
    } else {
        AuthHeader::Basic(&auth_val)
    };

    // Query available transitions to locate the configured resolve transition (e.g. "Done" / "Resolve")
    let encoded_key = encode_url_path_segment(key);
    let tr_url = format!("{base}/rest/api/3/issue/{encoded_key}/transitions");
    let tr_resp = send_request_raw("GET", &tr_url, Some("application/json"), &auth, None, 12)
        .map_err(|e| map_ureq_error("Jira", *e, &cfg.api_token))?;
    let tr_json: serde_json::Value = tr_resp
        .into_json()
        .map_err(|e| anyhow::anyhow!("Jira transitions parse error: {e}"))?;

    let target_name = cfg.resolve_transition_name.trim().to_ascii_lowercase();
    let transition_id = tr_json
        .get("transitions")
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            let exact = (!target_name.is_empty()).then(|| {
                arr.iter().find(|t| {
                    t.get("name")
                        .and_then(|v| v.as_str())
                        .is_some_and(|n| n.trim().eq_ignore_ascii_case(&target_name))
                })
            });
            exact
                .flatten()
                .or_else(|| {
                    arr.iter().find(|t| {
                        t.get("name")
                            .and_then(|v| v.as_str())
                            .is_some_and(is_fallback_resolve_transition_name)
                    })
                })
                .and_then(|t| t.get("id"))
                .and_then(|v| v.as_str())
                .map(String::from)
        })
        .ok_or_else(|| {
            anyhow::anyhow!(
                "No matching Jira resolve transition ('{}') found for {key}",
                cfg.resolve_transition_name
            )
        })?;

    let mut payload = serde_json::json!({ "transition": { "id": transition_id } });
    if let Some(c) = comment.map(str::trim).filter(|s| !s.is_empty()) {
        payload["update"] = serde_json::json!({
            "comment": [{ "add": { "body": build_jira_adf_comment_body(c) } }]
        });
    }
    send_request_raw(
        "POST",
        &tr_url,
        Some("application/json"),
        &auth,
        Some(&payload),
        12,
    )
    .map_err(|e| map_ureq_error("Jira", *e, &cfg.api_token))?;
    Ok(())
}

/// Extract unique Jira issue keys (e.g. `PROJ-123`) referenced in commit messages.
pub fn extract_jira_issue_keys(messages: &[String], project_key_filter: &str) -> Vec<String> {
    let proj_upper = project_key_filter.trim().to_ascii_uppercase();
    let mut keys = Vec::new();
    for msg in messages {
        for raw_tok in msg.split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_') {
            let tok = raw_tok.trim_matches('-');
            if let Some((proj, num)) = tok.split_once('-')
                && proj.len() >= 2
                && proj.len() <= 16
                && proj.as_bytes()[0].is_ascii_uppercase()
                && proj
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                && !num.is_empty()
                && num.bytes().all(|b| b.is_ascii_digit())
            {
                if !proj_upper.is_empty() && proj != proj_upper {
                    continue;
                }
                let key = tok.to_string();
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
        }
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_jira_issue_keys() {
        let msgs = vec![
            "PROJ-42: fix login race".to_string(),
            "Also closes OPS-9 and PROJ-42".to_string(),
        ];
        assert_eq!(
            extract_jira_issue_keys(&msgs, ""),
            vec!["PROJ-42".to_string(), "OPS-9".to_string()]
        );
        assert_eq!(
            extract_jira_issue_keys(&msgs, "proj"),
            vec!["PROJ-42".to_string()]
        );
    }

    #[test]
    fn test_jira_jql_quoting_transition_negations_and_adf_comment() {
        assert_eq!(
            build_jira_project_jql(""),
            "statusCategory != Done ORDER BY updated DESC"
        );
        assert_eq!(
            build_jira_project_jql("END"),
            "project = \"END\" AND statusCategory != Done ORDER BY updated DESC"
        );
        assert_eq!(
            build_jira_project_jql("A\\\"B"),
            "project = \"A\\\\\\\"B\" AND statusCategory != Done ORDER BY updated DESC"
        );

        for bad in [
            "Do Not Close",
            "Won't Close",
            "Won’t Close",
            "Don't Resolve",
            "Cannot Resolve",
            "Not Done",
            "Undone",
            "Unresolved",
            "Reopen Issue",
        ] {
            assert!(
                !is_fallback_resolve_transition_name(bad),
                "must NOT match negated/reopen transition '{bad}'"
            );
        }
        for good in ["Done", "Mark as Done", "Resolve Issue", "Resolved", "Close", "Closed"] {
            assert!(
                is_fallback_resolve_transition_name(good),
                "expected match for positive transition '{good}'"
            );
        }

        let adf = build_jira_adf_comment_body("Resolved in commit abc1234");
        assert_eq!(
            adf,
            serde_json::json!({
                "type": "doc",
                "version": 1,
                "content": [
                    {
                        "type": "paragraph",
                        "content": [
                            {
                                "type": "text",
                                "text": "Resolved in commit abc1234"
                            }
                        ]
                    }
                ]
            })
        );
    }
}
