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
            a.effective_kind() == acct.effective_kind()
                && a.host_url.eq_ignore_ascii_case(&acct.host_url)
                && (a.username.is_empty() || acct.username.is_empty() || a.username == acct.username)
        }) {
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
            } => {
                if let Some(idx) = account_idx {
                    if let Some(acct) = self.config.hosting_accounts.get_mut(idx) {
                        acct.verified = verified;
                        if !username.is_empty() {
                            acct.username = username;
                        }
                        acct.last_status = status_message.clone();
                    }
                    self.save_config_async();
                } else {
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
                    self.hosting_ui.hosting_wizard_step = 3;
                    if self.clone_wizard.show_clone_wizard {
                        self.upsert_clone_oauth_account(
                            kind,
                            host_url,
                            username,
                            token,
                            refresh_token,
                            expires_at,
                            verified,
                            &status_message,
                        );
                        if self.clone_wizard.clone_wizard_tab == CloneWizardTab::BrowseProviders {
                            auto_fetch_clone_repos = true;
                        }
                    }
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
                    self.hosting_ui.selected_pr_number = prs.first().map(|p| p.number);
                    self.hosting_ui.pull_requests = prs;
                    self.hosting_ui.pr_details_loaded_for = None;
                    self.hosting_ui.pr_commits.clear();
                    self.hosting_ui.pr_files.clear();
                    self.hosting_ui.pr_ci_checks.clear();
                    self.hosting_ui.pr_selected_file_idx = 0;
                    self.hosting_ui.pr_ai_explanation = None;
                    self.hosting_ui.pr_ai_error = None;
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
                    self.hosting_ui.selected_pr_number = Some(num);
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
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn upsert_clone_oauth_account(
        &mut self,
        kind: cg_core::HostingProviderKind,
        host_url: String,
        username: String,
        token: String,
        refresh_token: String,
        expires_at: Option<i64>,
        verified: bool,
        status_message: &str,
    ) {
        let new_acct = HostingAccount {
            kind,
            provider_name: kind.label().to_string(),
            host_url: host_url.clone(),
            username,
            token,
            refresh_token,
            expires_at,
            verified,
            last_status: status_message.to_string(),
            use_for_git_https: true,
        };
        if let Some(existing_idx) = self
            .config
            .hosting_accounts
            .iter()
            .position(|a| a.effective_kind() == kind && a.host_url == host_url)
        {
            self.config.hosting_accounts[existing_idx] = new_acct;
            self.clone_wizard.clone_provider_account_idx = existing_idx;
        } else {
            self.config.hosting_accounts.push(new_acct);
            self.clone_wizard.clone_provider_account_idx =
                self.config.hosting_accounts.len().saturating_sub(1);
        }
        self.save_config_async();
        self.clone_wizard.clone_status_msg = status_message.to_string();
        self.clone_wizard.clone_status_is_error = Some(!verified);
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
            },
            JobOutput::SlotTimedOut {
                slot,
                label,
                elapsed,
            } => {
                self.report_engine_error(
                    &label,
                    format!("[{slot:?}] {}s", elapsed.as_secs()),
                );
            }
            _ => {}
        }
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
                if self.config.active_repo_path.as_ref() == Some(&repo) {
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
                if self.config.active_repo_path.as_ref() == Some(&repo)
                    && self.modals.workflows.interactive_rebase.base_ref == base_ref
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
