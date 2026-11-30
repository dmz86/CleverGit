use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use cg_core::I18n;
use cg_git::{GitUndoRecord, UndoOpKind};
use eframe::egui;

use crate::app::CleverGitApp;
use crate::worker::{JobSlot, LocalGitOp, MutationPostHint};

pub(crate) const MAX_UNDO_RECORDS: usize = 20;

#[derive(Default)]
pub(crate) struct GitUndoStack {
    repo_path: Option<PathBuf>,
    records: VecDeque<GitUndoRecord>,
    in_flight: Option<(PathBuf, GitUndoRecord)>,
}

impl GitUndoStack {
    pub(crate) fn push(&mut self, repo: PathBuf, record: GitUndoRecord) {
        if self.repo_path.as_ref() != Some(&repo) {
            self.records.clear();
            self.repo_path = Some(repo);
        }
        self.records.push_back(record);
        while self.records.len() > MAX_UNDO_RECORDS {
            self.records.pop_front();
        }
    }

    pub(crate) fn clear(&mut self) {
        self.repo_path = None;
        self.records.clear();
        self.in_flight = None;
    }

    pub(crate) fn clear_repo(&mut self, repo: &Path) {
        if self
            .repo_path
            .as_deref()
            .is_some_and(|r| crate::state::caches_repo_rows::paths_refer_to_same_repo(r, repo))
        {
            self.records.clear();
            self.repo_path = None;
        }
        if self
            .in_flight
            .as_ref()
            .is_some_and(|(r, _)| crate::state::caches_repo_rows::paths_refer_to_same_repo(r, repo))
        {
            self.in_flight = None;
        }
    }

    #[allow(dead_code)]
    pub(crate) fn clear_in_flight(&mut self) {
        self.in_flight = None;
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn len(&self) -> usize {
        self.records.len()
    }

    pub(crate) fn can_undo(&self, repo: Option<&PathBuf>) -> bool {
        self.in_flight.is_none()
            && repo.is_some()
            && self.repo_path.as_ref() == repo
            && !self.records.is_empty()
    }

    pub(crate) fn peek(&self, repo: Option<&PathBuf>) -> Option<&GitUndoRecord> {
        let repo = repo?;
        if self.repo_path.as_ref() != Some(repo) {
            return None;
        }
        self.records.back()
    }

    pub(crate) fn begin_undo(&mut self, repo: &Path) -> Option<GitUndoRecord> {
        if self.in_flight.is_some() || self.repo_path.as_deref() != Some(repo) {
            return None;
        }
        let rec = self.records.pop_back()?;
        self.in_flight = Some((repo.to_path_buf(), rec.clone()));
        Some(rec)
    }

    pub(crate) fn complete_restore_ok(&mut self) -> Option<GitUndoRecord> {
        self.in_flight.take().map(|(_, rec)| rec)
    }

    pub(crate) fn complete_restore_err(&mut self) {
        if let Some((repo, rec)) = self.in_flight.take()
            && (self.repo_path.as_ref() == Some(&repo) || self.repo_path.is_none())
        {
            self.push(repo, rec);
        }
    }
}

pub(crate) fn undo_op_label(kind: UndoOpKind, tr: &'static I18n) -> &'static str {
    match kind {
        UndoOpKind::Commit => tr.undo_op_commit,
        UndoOpKind::Amend => tr.undo_op_amend,
        UndoOpKind::Checkout => tr.undo_op_checkout,
        UndoOpKind::Stage => tr.undo_op_stage,
        UndoOpKind::Unstage => tr.undo_op_unstage,
        UndoOpKind::BranchDelete => tr.undo_op_branch_delete,
        UndoOpKind::Merge => tr.undo_op_merge,
        UndoOpKind::Reset => tr.undo_op_reset,
    }
}

impl CleverGitApp {
    pub(crate) fn trigger_git_undo(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        if self.jobs.is_slot_busy(JobSlot::RepoRefresh) {
            return;
        }
        let Some(repo) = self.config.active_repo_path.clone() else {
            self.modals.status_toast = tr.undo_nothing_to_undo.to_string();
            self.modals.toast_is_error = false;
            return;
        };
        let Some(record) = self.undo_stack.begin_undo(&repo) else {
            self.modals.status_toast = tr.undo_nothing_to_undo.to_string();
            self.modals.toast_is_error = false;
            return;
        };
        let op_lbl = undo_op_label(record.kind, tr);
        let ok_toast = if record.description.trim().is_empty() {
            format!("{} {}", tr.undo_applied_prefix, op_lbl)
        } else {
            format!(
                "{} {} — {}",
                tr.undo_applied_prefix, op_lbl, record.description
            )
        };
        self.dispatch_local_git_action(
            ctx,
            LocalGitOp::RestoreUndo { repo, record },
            tr.hdr_undo_git_action,
            ok_toast,
            MutationPostHint::None,
        );
    }

    pub(crate) fn handle_mutation_undo_outcome(
        &mut self,
        repo: &Path,
        is_undo_restore: bool,
        op_ok: bool,
        undo_record: Option<GitUndoRecord>,
        clear_undo_stack: bool,
    ) {
        if is_undo_restore {
            if op_ok {
                if let Some(rec) = self.undo_stack.complete_restore_ok()
                    && rec.kind == UndoOpKind::Commit
                    && self.selection.commit_message.trim().is_empty()
                    && let Some(msg) = rec.message_backup
                {
                    self.selection.commit_message = msg;
                }
            } else {
                self.undo_stack.complete_restore_err();
            }
        } else if let Some(rec) = undo_record {
            if self
                .config
                .active_repo_path
                .as_deref()
                .is_some_and(|a| crate::state::caches_repo_rows::paths_refer_to_same_repo(a, repo))
            {
                self.undo_stack.push(repo.to_path_buf(), rec);
            }
        } else if op_ok && clear_undo_stack {
            self.undo_stack.clear_repo(repo);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cg_core::WorkspaceConfig;
    use cg_git::GitUndoSnapshot;

    fn sample_record(kind: UndoOpKind, desc: &str) -> GitUndoRecord {
        GitUndoRecord::new(
            kind,
            desc,
            GitUndoSnapshot {
                head_oid: Some("0123456789abcdef".to_string()),
                head_branch: Some("main".to_string()),
                is_detached: false,
            },
        )
    }

    #[test]
    fn undo_stack_is_bounded_at_max_undo_records_and_lifo() {
        let mut stack = GitUndoStack::default();
        let repo = PathBuf::from("/tmp/cg-undo-bound-test");
        for i in 0..(MAX_UNDO_RECORDS + 5) {
            stack.push(repo.clone(), sample_record(UndoOpKind::Commit, &format!("op-{i}")));
        }
        assert_eq!(stack.len(), MAX_UNDO_RECORDS);
        assert!(stack.can_undo(Some(&repo)));

        let mut popped = Vec::new();
        while let Some(rec) = stack.begin_undo(&repo) {
            popped.push(rec.description.clone());
            let _ = stack.complete_restore_ok();
        }
        assert_eq!(popped.len(), MAX_UNDO_RECORDS);
        assert_eq!(popped.first().map(String::as_str), Some("op-24"));
        assert_eq!(popped.last().map(String::as_str), Some("op-5"));
        assert!(!stack.can_undo(Some(&repo)));
    }

    #[test]
    fn undo_stack_clears_on_repo_switch_and_prevents_cross_repo_replay() {
        let mut stack = GitUndoStack::default();
        let repo_a = PathBuf::from("/tmp/cg-undo-repo-a");
        let repo_b = PathBuf::from("/tmp/cg-undo-repo-b");

        stack.push(repo_a.clone(), sample_record(UndoOpKind::Stage, "a.rs"));
        assert!(!stack.can_undo(Some(&repo_b)));
        assert!(stack.begin_undo(&repo_b).is_none());

        stack.clear();
        assert_eq!(stack.len(), 0);
        assert!(!stack.can_undo(Some(&repo_a)));
    }

    #[test]
    fn undo_stack_repushes_on_restore_error_and_blocks_concurrent_undo() {
        let mut stack = GitUndoStack::default();
        let repo = PathBuf::from("/tmp/cg-undo-retry");
        stack.push(repo.clone(), sample_record(UndoOpKind::Checkout, "feat"));
        stack.push(repo.clone(), sample_record(UndoOpKind::Reset, "HEAD~1"));

        let first = stack.begin_undo(&repo).expect("begin first undo");
        assert_eq!(first.kind, UndoOpKind::Reset);
        assert!(stack.begin_undo(&repo).is_none(), "in-flight guard blocks second undo");

        stack.complete_restore_err();
        assert_eq!(stack.len(), 2);
        let retry = stack.begin_undo(&repo).expect("retry after err");
        assert_eq!(retry.kind, UndoOpKind::Reset);
        let _ = stack.complete_restore_ok();
        assert_eq!(stack.len(), 1);
    }

    #[test]
    fn trigger_git_undo_on_empty_stack_sets_localized_toast() {
        let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
        app.config.active_repo_path = Some(PathBuf::from("/tmp/cg-empty-undo-test"));
        let ctx = egui::Context::default();
        app.trigger_git_undo(&ctx);
        assert_eq!(
            app.modals.status_toast,
            app.config.i18n().undo_nothing_to_undo
        );
        assert!(!app.modals.toast_is_error);
    }

    #[test]
    fn handle_mutation_undo_outcome_restores_commit_message_backup_when_empty() {
        let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
        let repo = PathBuf::from("/tmp/cg-undo-msg-backup");
        app.config.active_repo_path = Some(repo.clone());

        let mut rec = sample_record(UndoOpKind::Commit, "feat: add undo");
        rec.message_backup = Some("feat: add undo\n\nBody".to_string());
        app.handle_mutation_undo_outcome(&repo, false, true, Some(rec), false);
        assert_eq!(app.undo_stack.len(), 1);

        let _ = app.undo_stack.begin_undo(&repo).expect("begin undo");
        app.handle_mutation_undo_outcome(&repo, true, true, None, false);
        assert_eq!(app.selection.commit_message, "feat: add undo\n\nBody");

        app.handle_mutation_undo_outcome(
            &repo,
            false,
            true,
            Some(sample_record(UndoOpKind::Commit, "feat: second")),
            false,
        );
        assert_eq!(app.undo_stack.len(), 1);
        app.handle_mutation_undo_outcome(&repo, false, true, None, true);
        assert_eq!(app.undo_stack.len(), 0);
    }
}
