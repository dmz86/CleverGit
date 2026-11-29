use anyhow::{Result, bail};
use cg_core::{CiConnectorConfig, CiConnectorKind};
use serde::{Deserialize, Serialize};

use crate::CiCheckStatus;
use crate::http::{AuthHeader, base64_encode, map_ureq_error, percent_encode, send_request_raw};

/// A normalized build status returned by Jenkins or TeamCity, mapped onto a branch or commit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalCiBuildStatus {
    pub connector_name: String,
    pub kind: CiConnectorKind,
    pub branch: String,
    pub commit_sha: String,
    pub build_number: String,
    pub status: CiCheckStatus,
    pub summary: String,
    pub web_url: String,
}

fn ci_auth(cfg: &CiConnectorConfig) -> Option<(String, bool)> {
    let tok = cfg.api_token.trim();
    if tok.is_empty() {
        return None;
    }
    let user = cfg.username.trim();
    if user.is_empty() {
        Some((tok.to_string(), true)) // Bearer token (TeamCity / Jenkins token)
    } else {
        Some((base64_encode(format!("{user}:{tok}").as_bytes()), false)) // Basic auth
    }
}

/// Fetch recent build statuses from a Jenkins job or multibranch pipeline (`/api/json`).
pub fn fetch_jenkins_builds(cfg: &CiConnectorConfig) -> Result<Vec<ExternalCiBuildStatus>> {
    let base = cfg.base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        bail!("Jenkins Base URL is empty.");
    }
    let job = cfg.job_or_build_type.trim().trim_matches('/');
    let url = if job.is_empty() {
        format!("{base}/api/json?tree=jobs[name,url,color,lastBuild[number,result,building,url]]")
    } else {
        let job_path = if job.starts_with("job/") {
            job.to_string()
        } else {
            format!("job/{job}")
        };
        format!(
            "{base}/{job_path}/api/json?tree=builds[number,result,building,url,actions[lastBuiltRevision[SHA1,branch[name]]]]{{0,15}}"
        )
    };

    let auth_owned = ci_auth(cfg);
    let auth = match &auth_owned {
        Some((v, true)) => AuthHeader::Bearer(v),
        Some((v, false)) => AuthHeader::Basic(v),
        None => AuthHeader::None,
    };

    let resp = send_request_raw("GET", &url, Some("application/json"), &auth, None, 10)
        .map_err(|e| map_ureq_error("Jenkins", *e, &cfg.api_token))?;
    let json: serde_json::Value = resp
        .into_json()
        .map_err(|e| anyhow::anyhow!("Jenkins JSON parse error: {e}"))?;

    let mut out = Vec::new();
    if let Some(builds) = json.get("builds").and_then(|v| v.as_array()) {
        for b in builds {
            let number = b
                .get("number")
                .and_then(|v| v.as_u64())
                .map(|n| format!("#{n}"))
                .unwrap_or_default();
            let building = b.get("building").and_then(|v| v.as_bool()).unwrap_or(false);
            let result = b.get("result").and_then(|v| v.as_str()).unwrap_or("");
            let status = if building {
                CiCheckStatus::Running
            } else {
                match result {
                    "SUCCESS" => CiCheckStatus::Success,
                    "FAILURE" | "ABORTED" | "UNSTABLE" => CiCheckStatus::Failed,
                    _ => CiCheckStatus::Warning,
                }
            };
            let web_url = b
                .get("url")
                .and_then(|v| v.as_str())
                .unwrap_or(base)
                .to_string();
            let (mut branch, mut sha) = (String::new(), String::new());
            if let Some(actions) = b.get("actions").and_then(|v| v.as_array()) {
                for act in actions {
                    if let Some(rev) = act.get("lastBuiltRevision") {
                        sha = rev
                            .get("SHA1")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        if let Some(br_name) = rev
                            .get("branch")
                            .and_then(|v| v.as_array())
                            .and_then(|a| a.first())
                            .and_then(|br| br.get("name"))
                            .and_then(|v| v.as_str())
                        {
                            branch = br_name
                                .trim_start_matches("refs/remotes/origin/")
                                .trim_start_matches("origin/")
                                .trim_start_matches("refs/heads/")
                                .to_string();
                        }
                    }
                }
            }
            out.push(ExternalCiBuildStatus {
                connector_name: if cfg.name.trim().is_empty() {
                    "Jenkins".to_string()
                } else {
                    cfg.name.clone()
                },
                kind: CiConnectorKind::Jenkins,
                branch,
                commit_sha: sha,
                build_number: number.clone(),
                status,
                summary: if building {
                    format!("{number} running")
                } else if !result.is_empty() {
                    format!("{number} {result}")
                } else {
                    number
                },
                web_url,
            });
        }
    } else if let Some(jobs) = json.get("jobs").and_then(|v| v.as_array()) {
        for j in jobs.iter().take(20) {
            let name = j.get("name").and_then(|v| v.as_str()).unwrap_or_default();
            let color = j.get("color").and_then(|v| v.as_str()).unwrap_or("");
            let status = if color.contains("anime") {
                CiCheckStatus::Running
            } else if color.starts_with("blue") || color.starts_with("green") {
                CiCheckStatus::Success
            } else if color.starts_with("red") || color.starts_with("yellow") {
                CiCheckStatus::Failed
            } else {
                CiCheckStatus::Warning
            };
            let web_url = j
                .get("url")
                .and_then(|v| v.as_str())
                .unwrap_or(base)
                .to_string();
            let num = j
                .get("lastBuild")
                .and_then(|lb| lb.get("number"))
                .and_then(|v| v.as_u64())
                .map(|n| format!("#{n}"))
                .unwrap_or_default();
            out.push(ExternalCiBuildStatus {
                connector_name: if cfg.name.trim().is_empty() {
                    "Jenkins".to_string()
                } else {
                    cfg.name.clone()
                },
                kind: CiConnectorKind::Jenkins,
                branch: name.to_string(),
                commit_sha: String::new(),
                build_number: num.clone(),
                status,
                summary: format!("{name} {num}"),
                web_url,
            });
        }
    }
    Ok(out)
}

/// Fetch recent build statuses from a TeamCity server (`/app/rest/builds`).
pub fn fetch_teamcity_builds(cfg: &CiConnectorConfig) -> Result<Vec<ExternalCiBuildStatus>> {
    let base = cfg.base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        bail!("TeamCity Base URL is empty.");
    }
    let locator = if cfg.job_or_build_type.trim().is_empty() {
        "count:15,branch:default:any".to_string()
    } else {
        format!(
            "buildType:{},count:15,branch:default:any",
            cfg.job_or_build_type.trim()
        )
    };
    let url = format!(
        "{base}/app/rest/builds?locator={}&fields=build(id,number,status,state,branchName,webUrl,revisions(revision(version)))",
        percent_encode(&locator)
    );
    let auth_owned = ci_auth(cfg);
    let auth = match &auth_owned {
        Some((v, true)) => AuthHeader::Bearer(v),
        Some((v, false)) => AuthHeader::Basic(v),
        None => AuthHeader::None,
    };

    let resp = send_request_raw("GET", &url, Some("application/json"), &auth, None, 10)
        .map_err(|e| map_ureq_error("TeamCity", *e, &cfg.api_token))?;
    let json: serde_json::Value = resp
        .into_json()
        .map_err(|e| anyhow::anyhow!("TeamCity JSON parse error: {e}"))?;

    let mut out = Vec::new();
    if let Some(builds) = json.get("build").and_then(|v| v.as_array()) {
        for b in builds {
            let number = b
                .get("number")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let state = b.get("state").and_then(|v| v.as_str()).unwrap_or("");
            let tc_status = b.get("status").and_then(|v| v.as_str()).unwrap_or("");
            let status = if state == "running" || state == "queued" {
                CiCheckStatus::Running
            } else {
                match tc_status {
                    "SUCCESS" => CiCheckStatus::Success,
                    "FAILURE" | "ERROR" => CiCheckStatus::Failed,
                    _ => CiCheckStatus::Warning,
                }
            };
            let branch = b
                .get("branchName")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .trim_start_matches("refs/heads/")
                .to_string();
            let sha = b
                .get("revisions")
                .and_then(|r| r.get("revision"))
                .and_then(|a| a.as_array())
                .and_then(|a| a.first())
                .and_then(|rev| rev.get("version"))
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let web_url = b
                .get("webUrl")
                .and_then(|v| v.as_str())
                .unwrap_or(base)
                .to_string();
            out.push(ExternalCiBuildStatus {
                connector_name: if cfg.name.trim().is_empty() {
                    "TeamCity".to_string()
                } else {
                    cfg.name.clone()
                },
                kind: CiConnectorKind::TeamCity,
                branch,
                commit_sha: sha,
                build_number: number.clone(),
                status,
                summary: format!("#{number} {tc_status}"),
                web_url,
            });
        }
    }
    Ok(out)
}

/// Fetch build statuses across all enabled Jenkins/TeamCity connectors (non-fatal per connector).
pub fn fetch_all_external_ci_statuses(
    connectors: &[CiConnectorConfig],
) -> (Vec<ExternalCiBuildStatus>, Vec<String>) {
    let mut builds = Vec::new();
    let mut errors = Vec::new();
    for c in connectors {
        if !c.enabled || c.base_url.trim().is_empty() {
            continue;
        }
        let res = match c.kind {
            CiConnectorKind::Jenkins => fetch_jenkins_builds(c),
            CiConnectorKind::TeamCity => fetch_teamcity_builds(c),
        };
        match res {
            Ok(mut list) => builds.append(&mut list),
            Err(e) => errors.push(format!("{}: {e}", c.name)),
        }
    }
    (builds, errors)
}
