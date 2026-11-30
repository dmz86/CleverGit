use std::path::PathBuf;

use cg_git::GitEngine;

use crate::worker::git_ops::{LocalGitOp, RemoteGitOp};

pub(crate) fn execute_workflow_local_op(
    engine: &mut GitEngine,
    op: &LocalGitOp,
    tr: &'static cg_core::I18n,
) -> (PathBuf, Result<(), String>, Option<PathBuf>) {
    if let Some(res) = execute_batch_and_merge_rebase_op(engine, op) {
        return res;
    }
    if let Some(res) = execute_git_flow_op(engine, op) {
        return res;
    }
    execute_repo_manager_and_drop_op(engine, op, tr)
}

fn execute_batch_and_merge_rebase_op(
    engine: &mut GitEngine,
    op: &LocalGitOp,
) -> Option<(PathBuf, Result<(), String>, Option<PathBuf>)> {
    let out = match op {
        LocalGitOp::StageFiles { repo, paths } => (
            repo.clone(),
            engine.stage_files(repo, paths).map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::UnstageFiles { repo, paths } => (
            repo.clone(),
            engine.unstage_files(repo, paths).map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::DiscardFiles { repo, items } => (
            repo.clone(),
            engine.discard_files(repo, items).map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::MergeWithOptions {
            repo,
            branch,
            options,
        } => (
            repo.clone(),
            engine
                .merge_with_options(repo, branch, options.clone())
                .map(|_| ())
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::RebaseWithOptions {
            repo,
            upstream,
            options,
        } => (
            repo.clone(),
            engine
                .rebase_with_options(repo, upstream, options.clone())
                .map(|_| ())
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::InteractiveRebase { repo, base, items } => (
            repo.clone(),
            engine
                .interactive_rebase(repo, base, items)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::ContinueActiveOperation { repo } => {
            let stack_state_file =
                crate::worker::fs_watcher::resolve_git_dir_for_watch(repo)
                    .join("clevergit-stack-rebase.json");
            let res = if stack_state_file.is_file() {
                engine
                    .cascade_rebase_continue(repo)
                    .map_err(|e| e.to_string())
                    .and_then(|report| match report.status {
                        cg_git::CascadeRebaseStatus::PausedOnConflict => Err(report
                            .conflict_message
                            .unwrap_or_else(|| "Conflict during cascade rebase".to_string())),
                        cg_git::CascadeRebaseStatus::Completed
                        | cg_git::CascadeRebaseStatus::NothingToRebase => Ok(()),
                    })
            } else {
                engine
                    .continue_active_operation(repo)
                    .map_err(|e| e.to_string())
            };
            (repo.clone(), res, None)
        }
        LocalGitOp::SkipActiveOperation { repo } => (
            repo.clone(),
            engine
                .skip_active_operation(repo)
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::AbortActiveOperation { repo } => {
            let stack_state_file =
                crate::worker::fs_watcher::resolve_git_dir_for_watch(repo)
                    .join("clevergit-stack-rebase.json");
            let res = if stack_state_file.is_file() {
                engine
                    .cascade_rebase_abort(repo, true)
                    .map_err(|e| e.to_string())
            } else {
                engine
                    .abort_active_operation(repo)
                    .map_err(|e| e.to_string())
            };
            (repo.clone(), res, None)
        }
        LocalGitOp::BisectMark { repo, good } => (
            repo.clone(),
            engine
                .bisect_mark(repo, *good)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            None,
        ),
        _ => return None,
    };
    Some(out)
}

fn execute_git_flow_op(
    engine: &mut GitEngine,
    op: &LocalGitOp,
) -> Option<(PathBuf, Result<(), String>, Option<PathBuf>)> {
    let out = match op {
        LocalGitOp::GitFlowInit { repo, cfg } => (
            repo.clone(),
            engine.git_flow_init(repo, cfg).map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::GitFlowFinishFeature {
            repo,
            cfg,
            name,
            delete_branch,
            squash,
        } => (
            repo.clone(),
            engine
                .git_flow_finish_feature_with_options(repo, cfg, name, *delete_branch, *squash)
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::GitFlowStartRelease { repo, cfg, version } => (
            repo.clone(),
            engine
                .git_flow_start_release(repo, cfg, version)
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::GitFlowFinishRelease {
            repo,
            cfg,
            version,
            create_tag,
            tag_message,
            delete_branch,
        } => (
            repo.clone(),
            engine
                .git_flow_finish_release_with_options(
                    repo,
                    cfg,
                    version,
                    *create_tag,
                    tag_message.as_deref(),
                    *delete_branch,
                )
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::GitFlowStartHotfix { repo, cfg, version } => (
            repo.clone(),
            engine
                .git_flow_start_hotfix(repo, cfg, version)
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::GitFlowFinishHotfix {
            repo,
            cfg,
            version,
            create_tag,
            tag_message,
            delete_branch,
        } => (
            repo.clone(),
            engine
                .git_flow_finish_hotfix_with_options(
                    repo,
                    cfg,
                    version,
                    *create_tag,
                    tag_message.as_deref(),
                    *delete_branch,
                )
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::GitFlowStartSupport {
            repo,
            cfg,
            name,
            base,
        } => (
            repo.clone(),
            engine
                .git_flow_start_support(repo, cfg, name, base.as_deref())
                .map_err(|e| e.to_string()),
            None,
        ),
        _ => return None,
    };
    Some(out)
}

fn execute_repo_manager_and_drop_op(
    engine: &mut GitEngine,
    op: &LocalGitOp,
    tr: &'static cg_core::I18n,
) -> (PathBuf, Result<(), String>, Option<PathBuf>) {
    match op {
        LocalGitOp::AddRemote { repo, name, url } => (
            repo.clone(),
            engine
                .add_remote(repo, name, url)
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::SetRemoteUrls {
            repo,
            name,
            fetch_url,
            push_url,
        } => (
            repo.clone(),
            engine
                .set_remote_urls(repo, name, fetch_url, push_url.as_deref())
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::RenameRemote {
            repo,
            old_name,
            new_name,
        } => (
            repo.clone(),
            engine
                .rename_remote(repo, old_name, new_name)
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::RemoveRemote { repo, name } => (
            repo.clone(),
            engine.remove_remote(repo, name).map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::AddWorktree {
            repo,
            path,
            branch,
            create_branch,
        } => (
            repo.clone(),
            engine
                .add_worktree(repo, path, branch, *create_branch)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::RemoveWorktree { repo, path, force } => (
            repo.clone(),
            engine
                .remove_worktree(repo, path, *force)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::PruneWorktree { repo } => (
            repo.clone(),
            engine
                .prune_worktree(repo)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::SubmoduleInit { repo, path } => (
            repo.clone(),
            engine
                .submodule_init(repo, path.as_deref())
                .map(|_| ())
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::SubmoduleSync { repo, recursive } => (
            repo.clone(),
            engine
                .submodule_sync(repo, *recursive)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::SubmoduleDeinit { repo, path, force } => (
            repo.clone(),
            engine
                .submodule_deinit(repo, path, *force)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::ResetRefWithMode { repo, target, mode } => (
            repo.clone(),
            engine
                .reset_ref_with_mode(repo, target, *mode)
                .map_err(|e| e.to_string()),
            None,
        ),
        LocalGitOp::OpenDroppedRepo { path } => execute_open_dropped_repo(engine, path, tr),
        _ => (
            PathBuf::new(),
            Err(tr.err_unhandled_local_op.to_string()),
            None,
        ),
    }
}

fn execute_open_dropped_repo(
    engine: &mut GitEngine,
    path: &std::path::Path,
    tr: &'static cg_core::I18n,
) -> (PathBuf, Result<(), String>, Option<PathBuf>) {
    let target_dir = if path.is_file() {
        path.parent().unwrap_or(path).to_path_buf()
    } else {
        path.to_path_buf()
    };
    if !target_dir.is_dir() {
        return (
            target_dir,
            Err(tr.err_drop_not_dir.to_string()),
            None,
        );
    }
    if let Ok(top) = engine.run_git(&target_dir, &["rev-parse", "--show-toplevel"]) {
        let root = PathBuf::from(top.trim());
        if root.is_dir() {
            return (root.clone(), Ok(()), Some(root));
        }
    }
    match resolve_worktree_from_git_dir(engine, &target_dir, tr) {
        Ok(root) => (root.clone(), Ok(()), Some(root)),
        Err(msg) => (target_dir, Err(msg), None),
    }
}

fn resolve_worktree_from_git_dir(
    engine: &mut GitEngine,
    target_dir: &std::path::Path,
    tr: &'static cg_core::I18n,
) -> Result<PathBuf, String> {
    let out = engine
        .run_git(
            target_dir,
            &["rev-parse", "--is-bare-repository", "--absolute-git-dir"],
        )
        .map_err(|_| tr.err_drop_not_git_repo.to_string())?;
    let mut lines = out.lines();
    let bare_line = lines.next().unwrap_or_default().trim();
    let git_dir_line = lines.next().unwrap_or_default().trim();
    if bare_line == "true" {
        return Err(tr.err_drop_bare_repo.to_string());
    }
    if git_dir_line.is_empty() {
        return Err(tr.err_drop_not_git_repo.to_string());
    }
    let git_dir = PathBuf::from(git_dir_line);
    let candidate = if git_dir.file_name().and_then(|n| n.to_str()) == Some(".git") {
        git_dir.parent().map(std::path::Path::to_path_buf)
    } else {
        let gitdir_ptr = git_dir.join("gitdir");
        if gitdir_ptr.is_file() {
            std::fs::read_to_string(&gitdir_ptr)
                .ok()
                .and_then(|raw| {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        None
                    } else {
                        PathBuf::from(trimmed).parent().map(std::path::Path::to_path_buf)
                    }
                })
        } else {
            None
        }
    };
    let Some(candidate_root) = candidate.filter(|p| p.is_dir()) else {
        return Err(tr.err_drop_not_git_repo.to_string());
    };
    let top = engine
        .run_git(&candidate_root, &["rev-parse", "--show-toplevel"])
        .map_err(|_| tr.err_drop_not_git_repo.to_string())?;
    let root = PathBuf::from(top.trim());
    if root.is_dir() {
        Ok(root)
    } else {
        Err(tr.err_drop_not_git_repo.to_string())
    }
}

pub(crate) fn run_git_op_with_account_refresh<F>(
    engine: &mut GitEngine,
    acct: Option<cg_core::HostingAccount>,
    mut op_fn: F,
) -> (anyhow::Result<String>, Option<cg_core::HostingAccount>)
where
    F: FnMut(&mut GitEngine, Option<&cg_git::CloneAuth>) -> anyhow::Result<String>,
{
    let Some(mut a) = acct else {
        return (op_fn(engine, None), None);
    };
    let mut refreshed = matches!(
        cg_providers::HostingIntegration::check_or_refresh_token(&mut a),
        Ok(true)
    )
    .then(|| a.clone());
    let mk_auth = |acc: &cg_core::HostingAccount| cg_git::CloneAuth::StoredToken {
        kind: acc.effective_kind(),
        username: acc.username.clone(),
        token: acc.token.clone(),
    };
    let auth = mk_auth(&a);
    match op_fn(engine, Some(&auth)) {
        Ok(out) => (Ok(out), refreshed),
        Err(err) => {
            if refreshed.is_none()
                && !a.refresh_token.trim().is_empty()
                && cg_providers::HostingIntegration::is_git_auth_error(&err.to_string())
                && cg_providers::HostingIntegration::refresh_oauth_token(&mut a, "", "").is_ok()
            {
                refreshed = Some(a.clone());
                let retry_auth = mk_auth(&a);
                return (op_fn(engine, Some(&retry_auth)), refreshed);
            }
            (Err(err), refreshed)
        }
    }
}

pub(crate) fn execute_remote_op(
    engine: &mut GitEngine,
    op: RemoteGitOp,
    tr: &'static cg_core::I18n,
) -> (String, bool, Option<cg_core::HostingAccount>) {
    match op {
        RemoteGitOp::Pull {
            repo,
            rebase,
            autostash,
            acct,
        } => {
            let (res, refreshed) = run_git_op_with_account_refresh(engine, acct, |eng, auth| {
                eng.pull_with_auth(&repo, rebase, autostash, auth)
            });
            match res {
                Ok(_) => {
                    let msg = if rebase {
                        format!("{} (--rebase)", tr.job_pull_ok)
                    } else {
                        tr.job_pull_ok.to_string()
                    };
                    (msg, false, refreshed)
                }
                Err(e) => (format!("{}: {e}", tr.job_pull_failed), true, refreshed),
            }
        }
        RemoteGitOp::Push {
            repo,
            force_with_lease,
            push_tags,
            acct,
        } => {
            let (res, refreshed) = run_git_op_with_account_refresh(engine, acct, |eng, auth| {
                eng.push_with_auth(&repo, force_with_lease, push_tags, auth)
            });
            match res {
                Ok(_) => {
                    let msg = if force_with_lease {
                        format!("{} (--force-with-lease)", tr.job_push_ok)
                    } else if push_tags {
                        format!("{} (--follow-tags)", tr.job_push_ok)
                    } else {
                        tr.job_push_ok.to_string()
                    };
                    (msg, false, refreshed)
                }
                Err(e) => {
                    let label = if force_with_lease {
                        tr.job_force_push_failed
                    } else if push_tags {
                        tr.job_push_tags_failed
                    } else {
                        tr.job_push_failed
                    };
                    (format!("{label}: {e}"), true, refreshed)
                }
            }
        }
        RemoteGitOp::Sync {
            repo,
            rebase,
            autostash,
            acct,
        } => {
            let (pull_res, mut refreshed) =
                run_git_op_with_account_refresh(engine, acct.clone(), |eng, auth| {
                    eng.pull_with_auth(&repo, rebase, autostash, auth)
                });
            match pull_res {
                Ok(_) => {
                    let next_acct = refreshed.clone().or(acct);
                    let (push_res, push_refreshed) =
                        run_git_op_with_account_refresh(engine, next_acct, |eng, auth| {
                            eng.push_with_auth(&repo, false, false, auth)
                        });
                    if push_refreshed.is_some() {
                        refreshed = push_refreshed;
                    }
                    match push_res {
                        Ok(_) => (tr.job_sync_ok.to_string(), false, refreshed),
                        Err(e) => (format!("{}: {e}", tr.job_sync_push_failed), true, refreshed),
                    }
                }
                Err(e) => (format!("{}: {e}", tr.job_sync_failed), true, refreshed),
            }
        }
        RemoteGitOp::FetchAll { repo, acct } => {
            let (res, refreshed) = run_git_op_with_account_refresh(engine, acct, |eng, auth| {
                eng.fetch_all_with_auth(&repo, auth)
            });
            match res {
                Ok(_) => (tr.job_fetch_ok.to_string(), false, refreshed),
                Err(e) => (format!("{}: {e}", tr.job_fetch_failed), true, refreshed),
            }
        }
        RemoteGitOp::Gc { repo } => match engine.run_garbage_collector(&repo) {
            Ok(_) => (tr.job_gc_ok.to_string(), false, None),
            Err(e) => (format!("{}: {e}", tr.job_gc_failed), true, None),
        },
        RemoteGitOp::PruneRemote { repo, name, acct } => {
            let (res, refreshed) = run_git_op_with_account_refresh(engine, acct, |eng, auth| {
                eng.prune_remote(&repo, &name, auth)
            });
            match res {
                Ok(_) => (format!("{} '{name}'.", tr.job_prune_remote_ok), false, refreshed),
                Err(e) => (
                    format!("{} '{name}': {e}", tr.job_prune_remote_failed),
                    true,
                    refreshed,
                ),
            }
        }
        RemoteGitOp::SubmoduleUpdate {
            repo,
            recursive,
            init,
            acct,
        } => {
            let (res, refreshed) = run_git_op_with_account_refresh(engine, acct, |eng, auth| {
                eng.submodule_update_with_auth(&repo, recursive, init, auth)
            });
            match res {
                Ok(_) => (tr.job_submodule_update_ok.to_string(), false, refreshed),
                Err(e) => (
                    format!("{}: {e}", tr.job_submodule_update_failed),
                    true,
                    refreshed,
                ),
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn load_conflict_document_worker(
    engine: &mut GitEngine,
    repo: &std::path::Path,
    path: &str,
    head_branch_in: &str,
    head_oid_in: &str,
    is_conflicted_in_index: bool,
    local_branches: &[(String, String, bool)],
    tr: &'static cg_core::I18n,
) -> cg_diff::ThreeWayMergeDocument {
    let Ok(rel) = cg_git::normalize_repo_rel_posix(path) else {
        return cg_diff::ThreeWayMergeDocument {
            file_path: path.to_string(),
            ..Default::default()
        };
    };
    let short_name = rel.rsplit('/').next().unwrap_or(&rel);
    let head_branch = if head_branch_in.is_empty() {
        "HEAD".to_string()
    } else {
        head_branch_in.to_string()
    };
    let head_short: String = if head_oid_in.is_empty() {
        "HEAD".to_string()
    } else {
        head_oid_in.chars().take(8).collect()
    };

    let worktree_opt = cg_git::resolve_repo_subpath(repo, &rel)
        .ok()
        .and_then(|safe_path| std::fs::read_to_string(safe_path).ok());
    if let Some(ref wt_content) = worktree_opt
        && wt_content.contains("<<<<<<<")
    {
        let mut doc = cg_diff::ThreeWayMergeDocument::parse_conflicted_text(&rel, wt_content);
        doc.ours_header = format!("{head_branch} (\"{}\", {head_short}) — {short_name}", tr.cs_ours_tag);
        doc.center_header = format!("{} — {short_name}", tr.files_working_tree);
        return doc;
    }

    let head_opt = engine.run_git(repo, &["show", &format!("HEAD:{rel}")]).ok();
    let index_opt = engine.run_git(repo, &["show", &format!(":{rel}")]).ok();

    if is_conflicted_in_index {
        let stage1_opt = engine.run_git(repo, &["show", &format!(":1:{rel}")]).ok();
        let stage2_opt = engine.run_git(repo, &["show", &format!(":2:{rel}")]).ok();
        let stage3_opt = engine.run_git(repo, &["show", &format!(":3:{rel}")]).ok();
        if stage2_opt.is_some() || stage3_opt.is_some() {
            let left_text = stage2_opt.unwrap_or_else(|| head_opt.clone().unwrap_or_default());
            let right_text = stage3_opt.unwrap_or_default();
            let base_text = stage1_opt.unwrap_or_else(|| left_text.clone());
            let center_text = worktree_opt.unwrap_or_else(|| left_text.clone());
            return cg_diff::ThreeWayMergeDocument::from_three_versions(
                &rel,
                &format!("{head_branch} (\"{}\", {head_short}) — {short_name}", tr.cs_ours_tag),
                &format!("{} — {short_name}", tr.files_working_tree),
                &format!("{} — {short_name}", tr.cs_merge_source_theirs),
                &head_branch,
                "incoming",
                &base_text,
                &left_text,
                &center_text,
                &right_text,
                false,
            );
        }
    }

    let head_text = head_opt.unwrap_or_default();
    let index_text = index_opt.unwrap_or_else(|| head_text.clone());
    let wt_text = worktree_opt.unwrap_or_else(|| index_text.clone());
    let (right_text, theirs_header, theirs_label) = resolve_conflict_theirs_fallback(
        engine,
        repo,
        &rel,
        short_name,
        &head_text,
        &index_text,
        &wt_text,
        local_branches,
        tr,
    );

    cg_diff::ThreeWayMergeDocument::from_three_versions(
        &rel,
        &format!("{head_branch} (\"HEAD\", {head_short}) — {short_name}"),
        &format!("{} — {short_name}", tr.files_working_tree),
        &theirs_header,
        &head_branch,
        &theirs_label,
        &head_text,
        &head_text,
        &wt_text,
        &right_text,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
fn resolve_conflict_theirs_fallback(
    engine: &mut GitEngine,
    repo: &std::path::Path,
    path: &str,
    short_name: &str,
    head_text: &str,
    index_text: &str,
    wt_text: &str,
    local_branches: &[(String, String, bool)],
    tr: &'static cg_core::I18n,
) -> (String, String, String) {
    let mut other_branch_version: Option<(String, String, String)> = None;
    for (br_name, br_short_oid, _) in local_branches {
        if let Ok(br_content) = engine.run_git(repo, &["show", &format!("{br_name}:{path}")])
            && br_content != head_text
        {
            other_branch_version = Some((br_name.clone(), br_short_oid.clone(), br_content));
            break;
        }
    }
    if index_text != head_text && index_text != wt_text {
        (
            index_text.to_string(),
            format!("{} — {short_name}", tr.cs_git_index_staged),
            "INDEX".to_string(),
        )
    } else if let Some((br_name, br_oid, br_content)) = other_branch_version {
        let short_br: String = br_oid.chars().take(8).collect();
        (
            br_content,
            format!("{br_name} (\"{}\", {short_br}) — {short_name}", tr.cs_theirs_tag),
            br_name,
        )
    } else if wt_text != head_text {
        (
            wt_text.to_string(),
            format!("{} — {short_name}", tr.cs_wt_modified_theirs),
            "MODIFIED".to_string(),
        )
    } else {
        (
            index_text.to_string(),
            format!("{} — {short_name}", tr.cs_git_index_staged),
            "INDEX".to_string(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn remote_git_op_refreshes_expired_oauth_token_and_retries_once() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        let port = listener.local_addr().unwrap().port();
        let srv = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let body = r#"{"access_token":"fresh_git_tok","refresh_token":"fresh_git_ref","expires_in":3600}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let acct = cg_core::HostingAccount {
            account_id: "git-refresh-test-1".to_string(),
            kind: cg_core::HostingProviderKind::GiteaForgejo,
            provider_name: "Gitea".to_string(),
            host_url: format!("http://127.0.0.1:{port}"),
            username: "dev".to_string(),
            token: "expired_git_tok".to_string(),
            refresh_token: "valid_git_ref".to_string(),
            ..Default::default()
        };
        let mut engine = GitEngine::new();
        let mut attempts = 0usize;
        let (res, refreshed) = run_git_op_with_account_refresh(&mut engine, Some(acct), |_, auth| {
            attempts += 1;
            match auth {
                Some(cg_git::CloneAuth::StoredToken { token, .. }) if token == "fresh_git_tok" => {
                    Ok("fetched".to_string())
                }
                _ => anyhow::bail!("fatal: Authentication failed for 'https://example/repo.git/'"),
            }
        });
        let _ = srv.join();
        assert_eq!(res.expect("retry succeeds"), "fetched");
        assert_eq!(attempts, 2);
        let ref_acct = refreshed.expect("returns refreshed account");
        assert_eq!(ref_acct.token, "fresh_git_tok");
        assert_eq!(ref_acct.refresh_token, "fresh_git_ref");
    }
}
