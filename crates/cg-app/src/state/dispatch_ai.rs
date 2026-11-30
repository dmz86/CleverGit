use cg_diff::ConflictChoice;
use eframe::egui;

use crate::app::CleverGitApp;
use crate::worker::JobOutput;

impl CleverGitApp {
    pub(super) fn handle_remote_and_ai_output(&mut self, ctx: &egui::Context, out: JobOutput) {
        match out {
            JobOutput::RemoteGitCompleted {
                repo,
                mutates_history,
                toast,
                is_error,
                command_records,
                refreshed_account,
            } => {
                self.apply_refreshed_hosting_account(refreshed_account);
                let pull_ran_ok = command_records
                    .iter()
                    .any(|r| r.exit_code == 0 && r.command_line.contains("git pull"));
                if mutates_history && (!is_error || pull_ran_ok) {
                    self.undo_stack.clear_repo(&repo);
                }
                let was_push = !is_error
                    && command_records
                        .iter()
                        .any(|r| r.command_line.contains("git push"));
                self.append_command_records(command_records);
                self.modals.status_toast = toast;
                self.modals.toast_is_error = is_error;
                let is_active = self.config.active_repo_path.as_ref().is_some_and(|a| {
                    crate::state::caches_repo_rows::paths_refer_to_same_repo(a, &repo)
                });
                if is_active && was_push && self.config.jira.is_configured() {
                    let recent_msgs: Vec<String> = self
                        .snapshot
                        .commits
                        .iter()
                        .take(10)
                        .filter(|c| c.is_unpushed || c.is_head)
                        .map(|c| c.subject.clone())
                        .collect();
                    let keys = cg_providers::extract_jira_issue_keys(
                        &recent_msgs,
                        &self.config.jira.project_key,
                    );
                    if !keys.is_empty() {
                        self.parity.jira_resolve_candidates = keys;
                        self.parity.jira_resolve_modal_open = true;
                    }
                }
                if is_active {
                    self.request_refresh_repository(ctx);
                }
            }
            JobOutput::AiCommitMessage {
                result,
                provider_label,
                model,
            } => {
                if self.jobs.is_ai_commit_stale() {
                    return;
                }
                let expected_draft = self.jobs.ai_commit_expected_draft.take();
                match result {
                    Ok(message) => {
                        self.selection.ai_compose_error = None;
                        let can_overwrite = self.selection.commit_message.trim().is_empty()
                            || expected_draft
                                .as_deref()
                                .is_none_or(|d| d == self.selection.commit_message);
                        if can_overwrite {
                            self.selection.commit_message = message;
                        }
                        let tr = self.config.i18n();
                        self.report_engine_ok(format!(
                            "{}: {provider_label} ({model})",
                            tr.commit_ai_compose
                        ));
                    }
                    Err(err) => {
                        self.selection.ai_compose_error = Some(err.clone());
                        let tr = self.config.i18n();
                        self.report_engine_error(
                            &format!("{} ({provider_label})", tr.commit_ai_compose),
                            err,
                        );
                    }
                }
            }
            JobOutput::AiTestConnection {
                result,
                provider_label,
                model,
            } => match result {
                Ok(reply) => {
                    let msg = format!("{provider_label} ({model}) OK: {reply}");
                    self.selection.ai_test_feedback = Some((true, msg.clone()));
                    self.report_engine_ok(msg);
                }
                Err(err) => {
                    let msg = format!("{provider_label} ({model}): {err}");
                    self.selection.ai_test_feedback = Some((false, msg.clone()));
                    let tr = self.config.i18n();
                    self.report_engine_error(
                        &format!("{} ({provider_label})", tr.ai_test_conn_btn),
                        err,
                    );
                }
            },
            JobOutput::AiDiffExplained { .. } | JobOutput::AiCommitExplained { .. } => {
                self.handle_ai_detail_output(out)
            }
            JobOutput::AiConflictRegionResolved { .. }
            | JobOutput::AiConflictDocumentResolved { .. } => self.handle_ai_conflict_output(out),
            _ => {}
        }
    }

    fn handle_ai_detail_output(&mut self, out: JobOutput) {
        let tr = self.config.i18n();
        match out {
            JobOutput::AiDiffExplained {
                file_path,
                for_hosting_pr,
                result,
                provider_label,
                model,
            } => {
                if !for_hosting_pr
                    && self
                        .selection
                        .selected_file_path
                        .as_deref()
                        .is_some_and(|sel| sel != file_path.as_str())
                {
                    return;
                }
                match result {
                    Ok(explanation) => {
                        if for_hosting_pr {
                            self.hosting_ui.pr_ai_error = None;
                            self.hosting_ui.pr_ai_explanation = Some(explanation);
                        } else {
                            self.selection.ai_diff_error = None;
                            self.selection.ai_diff_explanation =
                                Some((file_path.clone(), explanation));
                        }
                        self.report_engine_ok(format!(
                            "{}: {file_path} ({provider_label} / {model})",
                            tr.dg_ai_explain
                        ));
                    }
                    Err(err) => {
                        if for_hosting_pr {
                            self.hosting_ui.pr_ai_error = Some(err.clone());
                        } else {
                            self.selection.ai_diff_error = Some(err.clone());
                        }
                        self.report_engine_error(
                            &format!("{} ({provider_label})", tr.dg_ai_explain),
                            err,
                        );
                    }
                }
            }
            JobOutput::AiCommitExplained { oid, result } => match result {
                Ok(explanation) => {
                    let short_oid: String = oid.chars().take(8).collect();
                    self.parity.custom_ai_result_title =
                        format!("{} — {short_oid}", tr.dg_ai_explain);
                    self.parity.custom_ai_result_body = explanation;
                    self.parity.custom_ai_result_raw_mode = false;
                    self.parity.custom_ai_result_allow_commit_use = false;
                    self.parity.custom_ai_result_open = true;
                    self.report_engine_ok(format!("{}: {short_oid}", tr.dg_ai_explain));
                }
                Err(err) => self.report_engine_error(tr.dg_ai_explain, err),
            },
            _ => {}
        }
    }

    fn handle_ai_conflict_output(&mut self, out: JobOutput) {
        let tr = self.config.i18n();
        match out {
            JobOutput::AiConflictRegionResolved {
                conflict_id,
                result,
                provider_label,
                model,
            } => {
                if self
                    .jobs
                    .is_ai_conflict_stale(&self.conflict.conflict_doc.file_path)
                {
                    return;
                }
                match result {
                    Ok(resolved_text) => {
                        if self
                            .conflict
                            .conflict_doc
                            .conflict_region(conflict_id)
                            .is_none()
                        {
                            return;
                        }
                        self.conflict.ai_error = None;
                        if self.conflict.conflict_ai_popover_open {
                            self.conflict.ai_pending_suggestion =
                                Some((conflict_id, resolved_text));
                            self.conflict.active_conflict_id = conflict_id;
                        } else {
                            self.conflict.apply_choice_with_history(
                                conflict_id,
                                ConflictChoice::Custom(resolved_text),
                            );
                        }
                        self.report_engine_ok(format!(
                            "{} #{conflict_id} ({provider_label} / {model})",
                            tr.cs_ai_resolve
                        ));
                    }
                    Err(err) => {
                        self.conflict.ai_error = Some(err.clone());
                        self.conflict.conflict_ai_popover_open = true;
                        self.report_engine_error(
                            &format!("{} ({provider_label})", tr.cs_ai_resolve),
                            err,
                        );
                    }
                }
            }
            JobOutput::AiConflictDocumentResolved {
                result,
                provider_label,
                model,
            } => match result {
                Ok((doc, count)) => {
                    if (!self.conflict.conflict_doc.file_path.is_empty()
                        && self.conflict.conflict_doc.file_path != doc.file_path)
                        || self.jobs.is_ai_conflict_stale(&doc.file_path)
                    {
                        return;
                    }
                    self.conflict.ai_error = None;
                    let file_path = doc.file_path.clone();
                    self.conflict.history.record_before_mutation(
                        &self.conflict.conflict_doc,
                        self.conflict.active_conflict_id,
                    );
                    self.conflict.conflict_doc = doc;
                    if let Some(cid) = self.conflict.editing_conflict_id {
                        self.conflict.sync_custom_buf_from_doc(cid);
                    }
                    self.conflict.save_guard_error = None;
                    self.report_engine_ok(format!(
                        "{} ({count}): {file_path} ({provider_label} / {model})",
                        tr.cs_ai_resolve_all
                    ));
                }
                Err(err) => {
                    if self
                        .jobs
                        .is_ai_conflict_stale(&self.conflict.conflict_doc.file_path)
                    {
                        return;
                    }
                    self.conflict.ai_error = Some(err.clone());
                    self.conflict.conflict_ai_popover_open = true;
                    self.report_engine_error(
                        &format!("{} ({provider_label})", tr.cs_ai_resolve_all),
                        err,
                    );
                }
            },
            _ => {}
        }
    }
}
