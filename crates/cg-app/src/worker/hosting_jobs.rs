use cg_core::HostingAccount;
use cg_providers::HostingIntegration;

use super::ai_hosting_jobs::HostingJobOp;
use super::scheduler::JobOutput;

fn maybe_refresh_acct(acct: &mut HostingAccount) -> Option<HostingAccount> {
    match HostingIntegration::check_or_refresh_token(acct) {
        Ok(true) => Some(acct.clone()),
        _ => None,
    }
}

pub(super) fn run_hosting_job(op: HostingJobOp, tr: &'static cg_core::I18n) -> JobOutput {
    match op {
        HostingJobOp::VerifyAccount { .. }
        | HostingJobOp::OAuthFlow { .. }
        | HostingJobOp::DetectCliToken { .. } => run_hosting_auth_job(op, tr),
        HostingJobOp::ListUserRepos { .. } | HostingJobOp::SearchProviderRepos { .. } => {
            run_hosting_repo_job(op, tr)
        }
        HostingJobOp::SyncPullRequests { mut acct, slug } => {
            let refreshed = maybe_refresh_acct(&mut acct);
            match HostingIntegration::fetch_pull_requests(&acct, &slug) {
                Ok(prs) => {
                    let count = prs.len();
                    JobOutput::HostingPullRequestsSynced {
                        prs: Some(prs),
                        toast: format!(
                            "{}: {count} — {} ({slug})",
                            tr.job_pr_synced_prefix, acct.provider_name
                        ),
                        is_error: false,
                        refreshed_account: refreshed,
                    }
                }
                Err(e) => JobOutput::HostingPullRequestsSynced {
                    prs: None,
                    toast: format!("{} ({slug}): {e}", tr.job_pr_sync_err),
                    is_error: true,
                    refreshed_account: refreshed,
                },
            }
        }
        HostingJobOp::FetchPrDetails {
            mut acct,
            slug,
            pr_number,
        } => {
            let refreshed = maybe_refresh_acct(&mut acct);
            let commits = HostingIntegration::fetch_pr_commits(&acct, &slug, pr_number)
                .map_err(|e| e.to_string());
            let files = HostingIntegration::fetch_pr_diff(&acct, &slug, pr_number)
                .map_err(|e| e.to_string());
            let comments = HostingIntegration::fetch_pr_comments(&acct, &slug, pr_number)
                .map_err(|e| e.to_string());
            let ci_checks = HostingIntegration::fetch_ci_checks(&acct, &slug, pr_number)
                .map_err(|e| e.to_string());
            JobOutput::HostingPrDetailsLoaded {
                pr_number,
                commits,
                files,
                comments,
                ci_checks,
                refreshed_account: refreshed,
            }
        }
        HostingJobOp::CreatePullRequest { .. }
        | HostingJobOp::ApprovePullRequest { .. }
        | HostingJobOp::RequestChangesPullRequest { .. } => run_hosting_pr_mutation(op, tr),
        HostingJobOp::MergePullRequest { .. }
        | HostingJobOp::ClosePullRequest { .. }
        | HostingJobOp::AddPrComment { .. } => run_hosting_pr_review_or_merge(op, tr),
    }
}

fn run_hosting_auth_job(op: HostingJobOp, tr: &'static cg_core::I18n) -> JobOutput {
    match op {
        HostingJobOp::VerifyAccount { account_idx, acct } => {
            match HostingIntegration::verify_account_connection(&acct) {
                Ok(res) => JobOutput::HostingAccountVerified {
                    account_idx,
                    verified: res.verified,
                    username: res.username,
                    status_message: res.summary_message,
                },
                Err(e) => JobOutput::HostingAccountVerified {
                    account_idx,
                    verified: false,
                    username: String::new(),
                    status_message: format!("{}: {e}", tr.job_verify_failed),
                },
            }
        }
        HostingJobOp::OAuthFlow {
            kind,
            host_url,
            custom_cid,
            custom_csec,
        } => match HostingIntegration::run_oauth_browser_flow_with_tokens(
            kind,
            &host_url,
            &custom_cid,
            &custom_csec,
        ) {
            Ok((bundle, res)) => JobOutput::HostingOAuthCompleted {
                kind,
                host_url,
                token: bundle.access_token,
                refresh_token: bundle.refresh_token.unwrap_or_default(),
                expires_at: bundle.expires_at,
                username: res.username,
                verified: res.verified,
                status_message: format!("{} (OAuth2 / SSO)", res.summary_message),
            },
            Err(e) => JobOutput::HostingOAuthCompleted {
                kind,
                host_url,
                token: String::new(),
                refresh_token: String::new(),
                expires_at: None,
                username: String::new(),
                verified: false,
                status_message: format!("{}: {e}", tr.job_oauth_error),
            },
        },
        HostingJobOp::DetectCliToken { kind, host_url } => {
            let result = HostingIntegration::try_detect_cli_or_env_token(kind, &host_url);
            JobOutput::HostingCliTokenDetected { kind, result }
        }
        _ => unreachable!(),
    }
}

fn run_hosting_repo_job(op: HostingJobOp, tr: &'static cg_core::I18n) -> JobOutput {
    match op {
        HostingJobOp::ListUserRepos { mut acct } => {
            let refreshed = maybe_refresh_acct(&mut acct);
            let eff_kind = acct.effective_kind();
            match HostingIntegration::list_user_repositories(&acct) {
                Ok(repos) => {
                    let who = if acct.username.is_empty() {
                        acct.host_url.as_str()
                    } else {
                        acct.username.as_str()
                    };
                    let msg = format!(
                        "{}: {} — {} ({who})",
                        tr.job_repos_loaded,
                        repos.len(),
                        eff_kind.label()
                    );
                    JobOutput::CloneProviderReposLoaded {
                        repos,
                        status_message: msg,
                        is_error: false,
                        refreshed_account: refreshed,
                    }
                }
                Err(e) => JobOutput::CloneProviderReposLoaded {
                    repos: Vec::new(),
                    status_message: format!("{}: {e}", tr.job_repos_load_err),
                    is_error: true,
                    refreshed_account: refreshed,
                },
            }
        }
        HostingJobOp::SearchProviderRepos { mut acct, query } => {
            let refreshed = maybe_refresh_acct(&mut acct);
            let eff_kind = acct.effective_kind();
            match HostingIntegration::search_provider_repositories(&acct, &query) {
                Ok(repos) => {
                    let scope_txt = if query.is_empty() {
                        tr.job_public_explore.to_string()
                    } else {
                        format!("{}: '{query}'", tr.job_search_prefix)
                    };
                    let msg = format!(
                        "{}: {} — {} ({scope_txt})",
                        tr.job_repos_found,
                        repos.len(),
                        eff_kind.label()
                    );
                    JobOutput::CloneProviderReposLoaded {
                        repos,
                        status_message: msg,
                        is_error: false,
                        refreshed_account: refreshed,
                    }
                }
                Err(e) => JobOutput::CloneProviderReposLoaded {
                    repos: Vec::new(),
                    status_message: format!("{}: {e}", tr.job_repos_search_err),
                    is_error: true,
                    refreshed_account: refreshed,
                },
            }
        }
        _ => unreachable!(),
    }
}

fn run_hosting_pr_mutation(op: HostingJobOp, tr: &'static cg_core::I18n) -> JobOutput {
    match op {
        HostingJobOp::CreatePullRequest {
            mut acct,
            slug,
            title,
            source_branch,
            target_branch,
            description,
        } => {
            let refreshed = maybe_refresh_acct(&mut acct);
            match HostingIntegration::create_pull_request(
                &acct,
                &slug,
                &title,
                &source_branch,
                &target_branch,
                &description,
            ) {
                Ok(pr) => {
                    let num = pr.number;
                    JobOutput::HostingPrActionCompleted {
                        pr_number: Some(num),
                        created_pr: Some(pr),
                        new_state: None,
                        toast: format!("{} #{num}", tr.job_pr_created),
                        is_error: false,
                        trigger_resync: true,
                        trigger_reload_details: false,
                        refreshed_account: refreshed,
                    }
                }
                Err(e) => JobOutput::HostingPrActionCompleted {
                    pr_number: None,
                    created_pr: None,
                    new_state: None,
                    toast: format!("{}: {e}", tr.job_pr_create_failed),
                    is_error: true,
                    trigger_resync: false,
                    trigger_reload_details: false,
                    refreshed_account: refreshed,
                },
            }
        }
        HostingJobOp::ApprovePullRequest {
            mut acct,
            slug,
            pr_number,
        } => {
            let refreshed = maybe_refresh_acct(&mut acct);
            match HostingIntegration::approve_pull_request(&acct, &slug, pr_number) {
                Ok(()) => JobOutput::HostingPrActionCompleted {
                    pr_number: Some(pr_number),
                    created_pr: None,
                    new_state: None,
                    toast: format!("{} #{pr_number}", tr.job_pr_approved),
                    is_error: false,
                    trigger_resync: false,
                    trigger_reload_details: false,
                    refreshed_account: refreshed,
                },
                Err(e) => JobOutput::HostingPrActionCompleted {
                    pr_number: Some(pr_number),
                    created_pr: None,
                    new_state: None,
                    toast: format!("{} #{pr_number}: {e}", tr.job_pr_approve_failed),
                    is_error: true,
                    trigger_resync: false,
                    trigger_reload_details: false,
                    refreshed_account: refreshed,
                },
            }
        }
        HostingJobOp::RequestChangesPullRequest {
            mut acct,
            slug,
            pr_number,
            body,
        } => {
            let refreshed = maybe_refresh_acct(&mut acct);
            match HostingIntegration::request_changes_pull_request(&acct, &slug, pr_number, &body) {
                Ok(()) => JobOutput::HostingPrActionCompleted {
                    pr_number: Some(pr_number),
                    created_pr: None,
                    new_state: None,
                    toast: format!("{} #{pr_number}", tr.job_pr_changes_requested),
                    is_error: false,
                    trigger_resync: false,
                    trigger_reload_details: true,
                    refreshed_account: refreshed,
                },
                Err(e) => JobOutput::HostingPrActionCompleted {
                    pr_number: Some(pr_number),
                    created_pr: None,
                    new_state: None,
                    toast: format!("{} #{pr_number}: {e}", tr.job_pr_changes_failed),
                    is_error: true,
                    trigger_resync: false,
                    trigger_reload_details: false,
                    refreshed_account: refreshed,
                },
            }
        }
        _ => unreachable!(),
    }
}

fn run_hosting_pr_review_or_merge(op: HostingJobOp, tr: &'static cg_core::I18n) -> JobOutput {
    match op {
        HostingJobOp::MergePullRequest {
            mut acct,
            slug,
            pr_number,
            strategy,
        } => {
            let refreshed = maybe_refresh_acct(&mut acct);
            match HostingIntegration::merge_pull_request_with_strategy(
                &acct, &slug, pr_number, strategy,
            ) {
                Ok(()) => JobOutput::HostingPrActionCompleted {
                    pr_number: Some(pr_number),
                    created_pr: None,
                    new_state: Some(cg_providers::PullRequestState::Merged),
                    toast: format!("{} #{pr_number}", tr.job_pr_merged),
                    is_error: false,
                    trigger_resync: true,
                    trigger_reload_details: false,
                    refreshed_account: refreshed,
                },
                Err(e) => JobOutput::HostingPrActionCompleted {
                    pr_number: Some(pr_number),
                    created_pr: None,
                    new_state: None,
                    toast: format!("{} #{pr_number}: {e}", tr.job_pr_merge_failed),
                    is_error: true,
                    trigger_resync: false,
                    trigger_reload_details: false,
                    refreshed_account: refreshed,
                },
            }
        }
        HostingJobOp::ClosePullRequest {
            mut acct,
            slug,
            pr_number,
        } => {
            let refreshed = maybe_refresh_acct(&mut acct);
            match HostingIntegration::close_pull_request(&acct, &slug, pr_number) {
                Ok(()) => JobOutput::HostingPrActionCompleted {
                    pr_number: Some(pr_number),
                    created_pr: None,
                    new_state: Some(cg_providers::PullRequestState::Closed),
                    toast: format!("{} #{pr_number}", tr.job_pr_closed),
                    is_error: false,
                    trigger_resync: true,
                    trigger_reload_details: false,
                    refreshed_account: refreshed,
                },
                Err(e) => JobOutput::HostingPrActionCompleted {
                    pr_number: Some(pr_number),
                    created_pr: None,
                    new_state: None,
                    toast: format!("{} #{pr_number}: {e}", tr.job_pr_close_failed),
                    is_error: true,
                    trigger_resync: false,
                    trigger_reload_details: false,
                    refreshed_account: refreshed,
                },
            }
        }
        HostingJobOp::AddPrComment {
            mut acct,
            slug,
            pr_number,
            file_path,
            line,
            body,
        } => {
            let refreshed = maybe_refresh_acct(&mut acct);
            match HostingIntegration::add_pr_comment(
                &acct, &slug, pr_number, &file_path, line, &body,
            ) {
                Ok(()) => JobOutput::HostingPrActionCompleted {
                    pr_number: Some(pr_number),
                    created_pr: None,
                    new_state: None,
                    toast: format!("{} #{pr_number}", tr.job_pr_commented),
                    is_error: false,
                    trigger_resync: false,
                    trigger_reload_details: true,
                    refreshed_account: refreshed,
                },
                Err(e) => JobOutput::HostingPrActionCompleted {
                    pr_number: Some(pr_number),
                    created_pr: None,
                    new_state: None,
                    toast: format!("{} #{pr_number}: {e}", tr.job_pr_comment_failed),
                    is_error: true,
                    trigger_resync: false,
                    trigger_reload_details: false,
                    refreshed_account: refreshed,
                },
            }
        }
        _ => unreachable!(),
    }
}
