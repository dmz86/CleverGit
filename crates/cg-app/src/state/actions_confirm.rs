use cg_core::I18n;
use cg_git::ResetMode;

use crate::state::PendingConfirmAction;
use crate::worker::LocalGitOp;

fn repo_badge_prefix(repo: &std::path::Path) -> Option<String> {
    repo.file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .or_else(|| {
            let disp = repo.display().to_string();
            (!disp.trim().is_empty()).then_some(disp)
        })
}

pub(crate) fn confirm_action_dialog_copy(
    action: &PendingConfirmAction,
    tr: &'static I18n,
) -> (String, String, String) {
    let (base_title, base_msg, confirm_label) = confirm_action_dialog_raw_copy(action, tr);
    if let Some(repo_name) = repo_badge_prefix(action.repo_path())
        && !base_title.is_empty()
    {
        (
            format!("[{repo_name}] {base_title}"),
            format!("[{repo_name}] {base_msg}"),
            confirm_label,
        )
    } else {
        (base_title, base_msg, confirm_label)
    }
}

fn confirm_action_dialog_raw_copy(
    action: &PendingConfirmAction,
    tr: &'static I18n,
) -> (String, String, String) {
    match action {
        PendingConfirmAction::DiscardFile {
            path, untracked, ..
        } => {
            if *untracked {
                (
                    tr.confirm_discard_title.to_string(),
                    format!("{} ({path})", tr.confirm_discard_untracked_msg),
                    tr.confirm_btn_discard.to_string(),
                )
            } else {
                (
                    tr.confirm_discard_title.to_string(),
                    format!("{} ({path})", tr.confirm_discard_file_msg),
                    tr.confirm_btn_discard.to_string(),
                )
            }
        }
        PendingConfirmAction::DiscardPatch { path, .. } => (
            tr.confirm_discard_hunk_title.to_string(),
            format!("{} '{path}'?", tr.tb_discard),
            tr.confirm_btn_discard.to_string(),
        ),
        PendingConfirmAction::ResetHard { short_oid, .. } => (
            tr.confirm_reset_hard_title.to_string(),
            format!("{} ({short_oid})", tr.confirm_reset_hard_title),
            tr.confirm_btn_reset_hard.to_string(),
        ),
        PendingConfirmAction::DeleteBranch {
            branch_name, ..
        } => (
            tr.sb_delete_branch.to_string(),
            format!("{} '{branch_name}'?", tr.sb_delete_branch),
            tr.sb_delete_branch.to_string(),
        ),
        PendingConfirmAction::DeleteTag { tag_name, .. } => (
            tr.sb_delete_tag.to_string(),
            format!("{} '{tag_name}'?", tr.sb_delete_tag),
            tr.sb_delete_tag.to_string(),
        ),
        PendingConfirmAction::DropStash { selector, .. } => (
            tr.sb_drop_stash.to_string(),
            format!("{} '{selector}'?", tr.sb_drop_stash),
            tr.sb_drop_stash.to_string(),
        ),
        PendingConfirmAction::SquashCommits { count, .. } => (
            tr.log_ctx_squash_down.to_string(),
            format!("{} ({count})", tr.log_ctx_squash_down),
            tr.log_ctx_squash_down.to_string(),
        ),
        PendingConfirmAction::UndoLastCommit { .. } => (
            tr.hdr_undo_last_commit.to_string(),
            format!("{} (HEAD~1)?", tr.hdr_undo_last_commit),
            tr.hdr_undo_last_commit.to_string(),
        ),
        PendingConfirmAction::ForcePushWithLease { branch_name, .. } => (
            tr.hdr_push_force_lease.to_string(),
            format!("{} '{branch_name}' (--force-with-lease)?", tr.hdr_push_force_lease),
            tr.hdr_push_force_lease.to_string(),
        ),
        other => confirm_workflow_dialog_copy(other, tr),
    }
}

fn confirm_workflow_dialog_copy(
    action: &PendingConfirmAction,
    tr: &'static I18n,
) -> (String, String, String) {
    match action {
        PendingConfirmAction::AbortActiveOperation { op_label, .. } => (
            format!("{} {op_label}", tr.banner_abort),
            format!("{} '{op_label}'?", tr.banner_abort),
            tr.banner_abort.to_string(),
        ),
        PendingConfirmAction::RemoveRemote { name, .. } => (
            tr.rem_btn_remove.to_string(),
            format!("{} '{name}'?", tr.rem_btn_remove),
            tr.rem_btn_remove.to_string(),
        ),
        PendingConfirmAction::RemoveWorktree { path, force, .. } => (
            tr.confirm_remove_worktree_title.to_string(),
            format!(
                "{}{}",
                path.display(),
                if *force { " (--force)" } else { "" }
            ),
            tr.rem_btn_remove.to_string(),
        ),
        PendingConfirmAction::DeinitSubmodule { path, force, .. } => (
            tr.sub_btn_deinit.to_string(),
            format!(
                "{} '{path}'{}?",
                tr.sub_btn_deinit,
                if *force { " (--force)" } else { "" }
            ),
            tr.sub_btn_deinit.to_string(),
        ),
        PendingConfirmAction::ResetRef {
            short_label, mode, ..
        } => {
            let m_lbl = reset_mode_i18n(*mode, tr);
            (
                m_lbl.to_string(),
                format!("{m_lbl} -> {short_label}?"),
                m_lbl.to_string(),
            )
        }
        PendingConfirmAction::DiscardFiles { items, .. } => {
            let preview: Vec<&str> = items.iter().take(3).map(|(p, _)| p.as_str()).collect();
            let extra = items.len().saturating_sub(3);
            let suffix = if extra > 0 { format!(" (+{extra})") } else { String::new() };
            (
                format!("{} ({})", tr.tb_discard, items.len()),
                format!("{} {}{suffix}?", tr.tb_discard, preview.join(", ")),
                tr.tb_discard.to_string(),
            )
        }
        _ => (String::new(), String::new(), String::new()),
    }
}

fn reset_mode_label(mode: ResetMode) -> &'static str {
    match mode {
        ResetMode::Soft => "soft",
        ResetMode::Mixed => "mixed",
        ResetMode::Hard => "hard",
    }
}

fn reset_mode_i18n(mode: ResetMode, tr: &'static I18n) -> &'static str {
    match mode {
        ResetMode::Soft => tr.reflog_btn_reset_soft,
        ResetMode::Mixed => tr.reflog_btn_reset_mixed,
        ResetMode::Hard => tr.reflog_btn_reset_hard,
    }
}

pub(crate) fn confirm_action_to_local_op(
    action: PendingConfirmAction,
    tr: &'static I18n,
) -> Option<(String, LocalGitOp, &'static str, String)> {
    let tuple = match action {
        PendingConfirmAction::DiscardFile {
            repo,
            path,
            untracked,
        } => (
            format!("{} {path}...", tr.tb_discard),
            LocalGitOp::DiscardFile {
                repo,
                path: path.clone(),
                untracked,
            },
            tr.tb_discard,
            format!("{} {path}", tr.tb_discard),
        ),
        PendingConfirmAction::DiscardPatch { repo, path, patch } => (
            format!("{} {path}...", tr.tb_discard),
            LocalGitOp::DiscardPatch { repo, patch },
            tr.tb_discard,
            format!("{} {path}", tr.tb_discard),
        ),
        PendingConfirmAction::ResetHard {
            repo,
            oid,
            short_oid,
        } => (
            format!("{} {short_oid}...", tr.confirm_reset_hard_title),
            LocalGitOp::ResetToCommit {
                repo,
                oid,
                mode: ResetMode::Hard,
            },
            tr.confirm_btn_reset_hard,
            format!("{} {short_oid}", tr.confirm_reset_hard_title),
        ),
        PendingConfirmAction::DeleteBranch {
            repo,
            branch_name,
            force,
        } => (
            format!("{} {branch_name}...", tr.sb_delete_branch),
            LocalGitOp::DeleteBranch {
                repo,
                name: branch_name.clone(),
                force,
            },
            tr.sb_delete_branch,
            format!("{} {branch_name}", tr.sb_delete_branch),
        ),
        PendingConfirmAction::DeleteTag { repo, tag_name } => (
            format!("{} {tag_name}...", tr.sb_delete_tag),
            LocalGitOp::DeleteTag {
                repo,
                name: tag_name.clone(),
            },
            tr.sb_delete_tag,
            format!("{} {tag_name}", tr.sb_delete_tag),
        ),
        PendingConfirmAction::DropStash { repo, selector } => (
            format!("{} {selector}...", tr.sb_drop_stash),
            LocalGitOp::StashDrop {
                repo,
                selector: selector.clone(),
            },
            tr.sb_drop_stash,
            format!("{} {selector}", tr.sb_drop_stash),
        ),
        PendingConfirmAction::SquashCommits {
            repo,
            count,
            message,
        } => (
            format!("{} ({count})...", tr.log_ctx_squash_down),
            LocalGitOp::JournalSquashTopCommits {
                repo,
                count,
                message,
            },
            tr.log_ctx_squash_down,
            format!("{} ({count})", tr.log_ctx_squash_down),
        ),
        PendingConfirmAction::UndoLastCommit { repo } => (
            format!("{}...", tr.hdr_undo_last_commit),
            LocalGitOp::UndoLastCommit { repo },
            tr.hdr_undo_last_commit,
            tr.hdr_undo_last_commit.to_string(),
        ),
        PendingConfirmAction::ForcePushWithLease { .. } => return None,
        other => return confirm_workflow_to_local_op(other, tr),
    };
    Some(tuple)
}

fn confirm_workflow_to_local_op(
    action: PendingConfirmAction,
    tr: &'static I18n,
) -> Option<(String, LocalGitOp, &'static str, String)> {
    let tuple = match action {
        PendingConfirmAction::AbortActiveOperation { repo, op_label } => (
            format!("{} {op_label}...", tr.banner_abort),
            LocalGitOp::AbortActiveOperation { repo },
            tr.banner_abort,
            format!("{} {op_label}", tr.banner_abort),
        ),
        PendingConfirmAction::RemoveRemote { repo, name } => (
            format!("{} {name}...", tr.rem_btn_remove),
            LocalGitOp::RemoveRemote {
                repo,
                name: name.clone(),
            },
            tr.rem_btn_remove,
            format!("{} {name}", tr.rem_btn_remove),
        ),
        PendingConfirmAction::RemoveWorktree { repo, path, force } => (
            format!("{} {}...", tr.rem_btn_remove, path.display()),
            LocalGitOp::RemoveWorktree {
                repo,
                path: path.clone(),
                force,
            },
            tr.rem_btn_remove,
            format!("{} {}", tr.rem_btn_remove, path.display()),
        ),
        PendingConfirmAction::DeinitSubmodule { repo, path, force } => (
            format!("{} {path}...", tr.sub_btn_deinit),
            LocalGitOp::SubmoduleDeinit {
                repo,
                path: path.clone(),
                force,
            },
            tr.sub_btn_deinit,
            format!("{} {path}", tr.sub_btn_deinit),
        ),
        PendingConfirmAction::ResetRef {
            repo,
            target,
            short_label,
            mode,
        } => {
            let m = reset_mode_label(mode);
            let m_lbl = reset_mode_i18n(mode, tr);
            (
                format!("{m_lbl} (--{m}) -> {short_label}..."),
                LocalGitOp::ResetRefWithMode { repo, target, mode },
                m_lbl,
                format!("{m_lbl} (--{m}) -> {short_label}"),
            )
        }
        PendingConfirmAction::DiscardFiles { repo, items } => {
            let count = items.len();
            (
                format!("{} ({count})...", tr.tb_discard),
                LocalGitOp::DiscardFiles { repo, items },
                tr.tb_discard,
                format!("{} ({count})", tr.tb_discard),
            )
        }
        _ => return None,
    };
    Some(tuple)
}
