use cg_core::HostingAccount;
use eframe::egui;

use crate::app::CleverGitApp;
use crate::state::CloneWizardTab;
use crate::worker::{DialogTarget, JobOutput, LocalGitOp, MutationPostHint};

impl CleverGitApp {
    pub(crate) fn apply_refreshed_hosting_account(&mut self, refreshed: Option<HostingAccount>) {
        let Some(acct) = refreshed else {
            return;
        };
        if let Some(slot) = self.config.hosting_accounts.iter_mut().find(|a| {
            (!a.account_id.trim().is_empty() && a.account_id == acct.account_id)
                || (a.effective_kind() == acct.effective_kind()
                    && a.host_url.eq_ignore_ascii_case(&acct.host_url)
                    && (a.username.is_empty()
                        || acct.username.is_empty()
                        || a.username.eq_ignore_ascii_case(&acct.username)))
        }) {
            slot.ensure_account_id();
            slot.token = acct.token;
            slot.refresh_token = acct.refresh_token;
            slot.expires_at = acct.expires_at;
            self.save_config_async();
        }
    }

    pub(crate) fn handle_hosting_and_clone_output(
        &mut self,
        ctx: &egui::Context,
        out: JobOutput,
    ) -> bool {
        let mut auto_fetch_clone_repos = false;
        match out {
            JobOutput::HostingAccountVerified {
                account_idx,
                verified,
                username,
                status_message,
                refreshed_account,
            } => {
                if let Some(idx) = account_idx {
                    if let Some(acct) = self.config.hosting_accounts.get_mut(idx) {
                        if let Some(refreshed) = refreshed_account {
                            acct.token = refreshed.token;
                            acct.refresh_token = refreshed.refresh_token;
                            acct.expires_at = refreshed.expires_at;
                        }
                        acct.verified = verified;
                        if !username.is_empty() {
                            acct.username = username;
                        }
                        acct.last_status = status_message.clone();
                    }
                    self.save_config_async();
                } else {
                    if let Some(refreshed) = refreshed_account {
                        self.hosting_ui.hosting_wizard_token = refreshed.token;
                        self.hosting_ui.hosting_wizard_refresh_token = refreshed.refresh_token;
                        self.hosting_ui.hosting_wizard_expires_at = refreshed.expires_at;
                    }
                    self.hosting_ui.hosting_wizard_verified = verified;
                    if !username.is_empty() {
                        self.hosting_ui.hosting_wizard_username = username;
                    }
                    self.hosting_ui.hosting_wizard_status_msg = status_message.clone();
                }
                self.modals.status_toast = status_message;
                self.modals.toast_is_error = !verified;
            }
            JobOutput::HostingOAuthCompleted {
                target_account_idx,
                kind,
                host_url,
                token,
                refresh_token,
                expires_at,
                username,
                verified,
                status_message,
            } => {
                if !token.is_empty() {
                    self.hosting_ui.hosting_wizard_token = token.clone();
                    self.hosting_ui.hosting_wizard_refresh_token = refresh_token.clone();
                    self.hosting_ui.hosting_wizard_expires_at = expires_at;
                    if !username.is_empty() {
                        self.hosting_ui.hosting_wizard_username = username.clone();
                    }
                    self.hosting_ui.hosting_wizard_verified = verified;
                    if self.hosting_ui.hosting_wizard_open {
                        self.hosting_ui.hosting_wizard_step = 3;
                    }
                    let saved_idx = self.upsert_oauth_account(
                        target_account_idx,
                        kind,
                        host_url,
                        username,
                        token,
                        refresh_token,
                        expires_at,
                        verified,
                        &status_message,
                    );
                    if self.hosting_ui.hosting_wizard_open {
                        self.hosting_ui.hosting_wizard_edit_idx = Some(saved_idx);
                    }
                    if self.clone_wizard.show_clone_wizard
                        && self.clone_wizard.clone_wizard_tab == CloneWizardTab::BrowseProviders
                    {
                        auto_fetch_clone_repos = true;
                    }
                } else if let Some(idx) = target_account_idx
                    && let Some(acct) = self.config.hosting_accounts.get_mut(idx)
                {
                    acct.last_status = status_message.clone();
                }
                self.hosting_ui.hosting_wizard_status_msg = status_message.clone();
                self.modals.status_toast = status_message;
                self.modals.toast_is_error = !verified;
            }
            JobOutput::HostingPullRequestsSynced {
                prs,
                toast,
                is_error,
                refreshed_account,
            } => {
                self.apply_refreshed_hosting_account(refreshed_account);
                if let Some(prs) = prs {
                    if let Some(active) = self.config.active_repo_path.clone() {
                        self.auto_fetch.repo_pr_counts.insert(active, prs.len());
                        self.auto_fetch.repo_statuses_gen =
                            self.auto_fetch.repo_statuses_gen.wrapping_add(1);
                    }
                    self.hosting_ui.selected_pr_number = prs.first().map(|p| p.number);
                    self.hosting_ui.pull_requests = prs;
                    self.hosting_ui.pr_details_loaded_for = None;
                    self.hosting_ui.pr_commits.clear();
                    self.hosting_ui.pr_files.clear();
                    self.hosting_ui.pr_ci_checks.clear();
                    self.hosting_ui.pr_selected_file_idx = 0;
                    self.hosting_ui.pr_ai_explanation = None;
                    self.hosting_ui.pr_ai_error = None;
                    self.hosting_ui.clear_inline_review_state();
                }
                self.modals.status_toast = toast;
                self.modals.toast_is_error = is_error;
            }
            _ => self.handle_pr_and_clone_output(ctx, out),
        }
        auto_fetch_clone_repos
    }

    fn handle_pr_and_clone_output(&mut self, ctx: &egui::Context, out: JobOutput) {
        match out {
            JobOutput::HostingPrDetailsLoaded {
                pr_number,
                commits,
                files,
                comments,
                ci_checks,
                refreshed_account,
            } => {
                self.apply_refreshed_hosting_account(refreshed_account);
                if self.hosting_ui.selected_pr_number == Some(pr_number) {
                    self.hosting_ui.pr_details_loading = false;
                    self.hosting_ui.pr_details_loaded_for = Some(pr_number);
                    if let Ok(c) = commits {
                        self.hosting_ui.pr_commits = c;
                    }
                    if let Ok(f) = files {
                        self.hosting_ui.pr_files = f;
                        self.hosting_ui.pr_selected_file_idx = 0;
                    }
                    if let Ok(cm) = comments
                        && let Some(pr) = self
                            .hosting_ui
                            .pull_requests
                            .iter_mut()
                            .find(|p| p.number == pr_number)
                    {
                        pr.comments = cm;
                    }
                    if let Ok(ci) = ci_checks {
                        self.hosting_ui.pr_ci_checks = ci;
                    }
                }
            }
            JobOutput::HostingPrActionCompleted {
                pr_number,
                created_pr,
                new_state,
                toast,
                is_error,
                trigger_resync,
                trigger_reload_details,
                refreshed_account,
            } => {
                self.apply_refreshed_hosting_account(refreshed_account);
                if let Some(pr) = created_pr {
                    let num = pr.number;
                    self.hosting_ui.pull_requests.insert(0, pr);
                    self.hosting_ui.select_pr(num);
                    self.hosting_ui.new_pr_title.clear();
                    self.hosting_ui.new_pr_description.clear();
                    self.hosting_ui.show_new_pr_form = false;
                }
                if let (Some(num), Some(st)) = (pr_number, new_state)
                    && let Some(pr) = self
                        .hosting_ui
                        .pull_requests
                        .iter_mut()
                        .find(|p| p.number == num)
                {
                    pr.state = st;
                }
                if !is_error {
                    self.hosting_ui.new_review_comment.clear();
                }
                self.modals.status_toast = toast;
                self.modals.toast_is_error = is_error;
                if trigger_resync {
                    self.spawn_hosting_sync_prs(ctx);
                } else if trigger_reload_details
                    && let Some(num) = pr_number
                {
                    self.spawn_pr_fetch_details(ctx, num);
                }
            }
            JobOutput::HostingCliTokenDetected { kind, result } => {
                let tr = self.config.i18n();
                if let Some((tok, source)) = result {
                    self.hosting_ui.hosting_wizard_token = tok;
                    self.hosting_ui.hosting_wizard_status_msg =
                        format!("{} ({source})", tr.hosting_configured_accounts);
                    self.modals.toast_is_error = false;
                } else {
                    self.hosting_ui.hosting_wizard_status_msg =
                        format!("{} ({})", tr.clone_no_providers_title, kind.label());
                }
                self.modals.status_toast = self.hosting_ui.hosting_wizard_status_msg.clone();
            }
            JobOutput::CloneSshKeysDiscovered { keys } => {
                self.clone_wizard.clone_ssh_keys = keys;
                if self.clone_wizard.clone_ssh_selected_key.is_none() {
                    self.clone_wizard.clone_ssh_selected_key =
                        self.clone_wizard.clone_ssh_keys.first().cloned();
                }
            }
            JobOutput::CloneProviderReposLoaded {
                repos,
                status_message,
                is_error,
                refreshed_account,
            } => {
                self.apply_refreshed_hosting_account(refreshed_account);
                self.clone_wizard.clone_provider_repos = repos;
                self.caches.bump_clone_repos();
                self.clone_wizard.clone_status_msg = status_message.clone();
                self.clone_wizard.clone_status_is_error = Some(is_error);
                self.modals.status_toast = status_message;
                self.modals.toast_is_error = is_error;
            }
            JobOutput::CloneSshTestCompleted { ok, status_message } => {
                self.clone_wizard.clone_ssh_status_msg = status_message.clone();
                self.modals.status_toast = status_message;
                self.modals.toast_is_error = !ok;
            }
            JobOutput::CloneRepositoriesCompleted {
                cloned_paths,
                errors,
                toast,
            } => {
                for path in &cloned_paths {
                    self.select_or_insert_repo_async(path);
                }
                self.clone_wizard.clone_status_msg = toast.clone();
                self.clone_wizard.clone_status_is_error = Some(!errors.is_empty());
                self.modals.status_toast = toast;
                self.modals.toast_is_error = !errors.is_empty();
                if let Some(active) = cloned_paths.last().cloned() {
                    self.switch_active_repo(ctx, active);
                    if errors.is_empty() {
                        self.clone_wizard.show_clone_wizard = false;
                    }
                }
            }
            _ => self.handle_pr_inline_review_output(ctx, out),
        }
    }

    pub(crate) fn handle_pr_inline_review_output(&mut self, ctx: &egui::Context, out: JobOutput) {
        match out {
            JobOutput::HostingPrReviewSubmitted {
                pr_number,
                ok,
                toast,
                refreshed_account,
            } => {
                self.apply_refreshed_hosting_account(refreshed_account);
                self.modals.status_toast = toast;
                self.modals.toast_is_error = !ok;
                if ok {
                    self.hosting_ui.pr_inline_drafts.clear();
                    self.hosting_ui.pr_inline_composer = None;
                    self.hosting_ui.pr_review_summary.clear();
                    if !self.snapshot.remotes.is_empty() {
                        self.spawn_pr_fetch_details(ctx, pr_number);
                    }
                }
            }
            JobOutput::HostingPrCommentReplied {
                pr_number,
                reply,
                toast,
                refreshed_account,
            } => {
                self.apply_refreshed_hosting_account(refreshed_account);
                self.modals.status_toast = toast;
                match reply {
                    Ok(comment) => {
                        if let Some(pr) = self
                            .hosting_ui
                            .pull_requests
                            .iter_mut()
                            .find(|p| p.number == pr_number)
                        {
                            pr.comments.push(comment);
                        }
                        self.hosting_ui.pr_reply_target_id = None;
                        self.hosting_ui.pr_reply_draft.clear();
                        self.modals.toast_is_error = false;
                        if !self.snapshot.remotes.is_empty() {
                            self.spawn_pr_fetch_details(ctx, pr_number);
                        }
                    }
                    Err(_) => {
                        self.modals.toast_is_error = true;
                    }
                }
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn upsert_oauth_account(
        &mut self,
        target_account_idx: Option<usize>,
        kind: cg_core::HostingProviderKind,
        host_url: String,
        username: String,
        token: String,
        refresh_token: String,
        expires_at: Option<i64>,
        verified: bool,
        status_message: &str,
    ) -> usize {
        let resolved_idx = target_account_idx
            .filter(|&i| i < self.config.hosting_accounts.len())
            .or_else(|| {
                self.hosting_ui
                    .hosting_wizard_open
                    .then_some(self.hosting_ui.hosting_wizard_edit_idx)
                    .flatten()
                    .filter(|&i| i < self.config.hosting_accounts.len())
            })
            .or_else(|| {
                self.config.hosting_accounts.iter().position(|a| {
                    a.effective_kind() == kind
                        && a.host_url.eq_ignore_ascii_case(&host_url)
                        && (a.username.trim().is_empty()
                            || username.trim().is_empty()
                            || a.username.eq_ignore_ascii_case(&username))
                })
            });

        let existing_account_id = resolved_idx
            .and_then(|i| self.config.hosting_accounts.get(i))
            .map(|a| a.account_id.clone())
            .unwrap_or_default();
        let use_for_git_https = resolved_idx
            .and_then(|i| self.config.hosting_accounts.get(i))
            .map(|a| a.use_for_git_https)
            .unwrap_or(true);
        let final_username = if username.trim().is_empty() {
            resolved_idx
                .and_then(|i| self.config.hosting_accounts.get(i))
                .map(|a| a.username.clone())
                .unwrap_or_default()
        } else {
            username
        };

        let mut new_acct = HostingAccount {
            account_id: existing_account_id,
            kind,
            provider_name: kind.label().to_string(),
            host_url,
            username: final_username,
            token,
            refresh_token,
            expires_at,
            verified,
            last_status: status_message.to_string(),
            use_for_git_https,
        };
        new_acct.ensure_account_id();
        let saved_idx = if let Some(existing_idx) = resolved_idx {
            self.config.hosting_accounts[existing_idx] = new_acct;
            existing_idx
        } else {
            self.config.hosting_accounts.push(new_acct);
            self.config.hosting_accounts.len().saturating_sub(1)
        };
        if self.clone_wizard.show_clone_wizard {
            self.clone_wizard.clone_provider_account_idx = saved_idx;
            self.clone_wizard.clone_status_msg = status_message.to_string();
            self.clone_wizard.clone_status_is_error = Some(!verified);
        }
        self.save_config_async();
        saved_idx
    }

    pub(crate) fn handle_dialog_and_timeout_output(
        &mut self,
        ctx: &egui::Context,
        out: JobOutput,
    ) {
        match out {
            JobOutput::FileDialogCompleted { target, path } => match target {
                DialogTarget::RepoFolder { init_if_needed } => {
                    if let Some(folder) = path {
                        self.dispatch_local_git_action(
                            ctx,
                            LocalGitOp::InitAndOpenRepo {
                                folder: folder.clone(),
                                init_if_needed,
                            },
                            self.config.i18n().hdr_open_init_repo,
                            format!("{}: {}", self.config.i18n().hdr_open_init_repo, folder.display()),
                            MutationPostHint::None,
                        );
                    }
                }
                DialogTarget::ScanFolder => {
                    if let Some(parent) = path {
                        self.report_engine_ok(format!(
                            "{}: {}...",
                            self.config.i18n().dock_repositories,
                            parent.display()
                        ));
                        self.jobs.dispatch_scan_folder(ctx, parent);
                    }
                }
                DialogTarget::CloneDestFolder => {
                    if let Some(folder) = path {
                        self.clone_wizard.clone_parent_dir = folder.display().to_string();
                    }
                }
                DialogTarget::CloneSshKeyFile => {
                    if let Some(file) = path {
                        if !self.clone_wizard.clone_ssh_keys.contains(&file) {
                            self.clone_wizard.clone_ssh_keys.push(file.clone());
                        }
                        self.clone_wizard.clone_ssh_selected_key = Some(file);
                    }
                }
                DialogTarget::WorktreeFolder => {
                    if let Some(folder) = path {
                        self.modals.workflows.repo_managers.wt_path_buf =
                            folder.display().to_string();
                    }
                }
                DialogTarget::SparseCheckoutFolder => {
                    if let Some(folder) = path
                        && let Some(repo) = self.config.active_repo_path.as_ref()
                    {
                        let tr = self.config.i18n();
                        let canon_repo = std::fs::canonicalize(repo).ok();
                        let canon_folder = std::fs::canonicalize(&folder).ok();
                        if let (Some(r), Some(f)) = (canon_repo, canon_folder)
                            && let Ok(rel) = f.strip_prefix(&r)
                        {
                            let rel_posix = rel
                                .components()
                                .filter_map(|c| match c {
                                    std::path::Component::Normal(s) => s.to_str(),
                                    _ => None,
                                })
                                .collect::<Vec<_>>()
                                .join("/");
                            if !rel_posix.is_empty() {
                                crate::modals::monorepo_scale::append_dir_to_sparse_input(
                                    &mut self.modals.monorepo_scale.sparse_paths_input,
                                    &rel_posix,
                                );
                            }
                        } else {
                            let msg = format!("{}: {}", tr.job_mono_failed, folder.display());
                            self.modals.monorepo_scale.status = Some((true, msg.clone()));
                            self.modals.status_toast = msg;
                            self.modals.toast_is_error = true;
                        }
                    }
                }
                DialogTarget::SavePatchFile => {
                    if let Some(file_path) = path {
                        let tr = self.config.i18n();
                        match std::fs::write(&file_path, &self.modals.patch_dialog.export_preview) {
                            Ok(()) => {
                                let msg = format!(
                                    "{} ({})",
                                    tr.job_patch_exported,
                                    file_path.display()
                                );
                                self.modals.patch_dialog.status = Some((false, msg.clone()));
                                self.report_engine_ok(msg);
                            }
                            Err(err) => {
                                let msg = format!("{}: {err}", tr.job_patch_failed);
                                self.modals.patch_dialog.status = Some((true, msg.clone()));
                                self.report_engine_error(tr.job_patch_failed, err);
                            }
                        }
                    }
                }
                DialogTarget::LoadPatchFile => {
                    if let Some(file_path) = path {
                        let tr = self.config.i18n();
                        match std::fs::read_to_string(&file_path) {
                            Ok(text) => {
                                self.modals.patch_dialog.apply_text = text;
                                self.modals.patch_dialog.active_tab =
                                    crate::modals::patch_dialog::PatchDialogTab::Apply;
                                self.modals.patch_dialog.status = None;
                            }
                            Err(err) => {
                                let msg = format!("{}: {err}", tr.job_patch_failed);
                                self.modals.patch_dialog.status = Some((true, msg));
                                self.report_engine_error(tr.job_patch_failed, err);
                            }
                        }
                    }
                }
            },
            JobOutput::SlotTimedOut {
                slot,
                label,
                elapsed,
            } => {
                self.handle_slot_timed_out(slot, &label, elapsed);
            }
            _ => {}
        }
    }

    fn handle_slot_timed_out(
        &mut self,
        slot: crate::worker::JobSlot,
        label: &str,
        elapsed: std::time::Duration,
    ) {
        log::warn!(
            "Background job slot {slot:?} ('{label}') timed out after {}s",
            elapsed.as_secs()
        );
        match slot {
            crate::worker::JobSlot::RepoRefresh => {
                self.undo_stack.complete_restore_err();
            }
            crate::worker::JobSlot::CommitDetails => {
                self.selection.commit_details_loading = false;
            }
            crate::worker::JobSlot::HostingSync => {
                self.hosting_ui.pr_details_loading = false;
            }
            crate::worker::JobSlot::Reflog => {
                self.modals.workflows.repo_managers.reflog_loading = false;
            }
            crate::worker::JobSlot::InteractiveRebasePrep => {
                self.modals.workflows.interactive_rebase.loading = false;
            }
            _ => {}
        }
        self.report_engine_error(label, format!("[{slot:?}] {}s", elapsed.as_secs()));
    }

    pub(crate) fn handle_workflow_query_output(&mut self, out: JobOutput) {
        let tr = self.config.i18n();
        match out {
            JobOutput::ReflogLoaded {
                repo,
                result,
                command_records,
            } => {
                self.append_command_records(command_records);
                if self.config.active_repo_path.as_ref().is_some_and(|a| {
                    crate::state::caches_repo_rows::paths_refer_to_same_repo(a, &repo)
                }) {
                    self.modals.workflows.repo_managers.reflog_loading = false;
                    match result {
                        Ok(entries) => {
                            self.modals.workflows.repo_managers.reflog_entries = entries;
                        }
                        Err(err) => {
                            self.report_engine_error(tr.mgr_tab_reflog, err);
                        }
                    }
                }
            }
            JobOutput::InteractiveRebaseCommitsLoaded {
                repo,
                base_ref,
                result,
                command_records,
            } => {
                self.append_command_records(command_records);
                if self.config.active_repo_path.as_ref().is_some_and(|a| {
                    crate::state::caches_repo_rows::paths_refer_to_same_repo(a, &repo)
                }) && self.modals.workflows.interactive_rebase.base_ref == base_ref
                {
                    match result {
                        Ok(commits) => {
                            self.modals
                                .workflows
                                .interactive_rebase
                                .set_loaded_commits(commits);
                        }
                        Err(err) => {
                            self.modals.workflows.interactive_rebase.loading = false;
                            self.modals.workflows.interactive_rebase.error = Some(err.clone());
                            self.report_engine_error(tr.dlg_irebase_title, err);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
