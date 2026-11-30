use std::path::PathBuf;

use cg_core::{HostingAccount, HostingProviderKind};
use cg_git::{CloneAuth, CloneOptions};
use cg_providers::HostingIntegration;
use eframe::egui;

use crate::app::CleverGitApp;
use crate::state::CloneWizardTab;
use crate::worker::{CloneJobOp, DialogTarget, HostingJobOp};

impl CleverGitApp {
    /// Open the 3-step Hosting Provider Token Setup Wizard for a new account.
    pub(crate) fn open_hosting_wizard_new(&mut self, preselect_kind: Option<HostingProviderKind>) {
        let (detected_kind, detected_host) = if let Some(k) = preselect_kind {
            (k, k.default_host_url().to_string())
        } else if let Some(remote) = self.snapshot.remotes.first() {
            let (k, _) = HostingIntegration::detect_from_remote_url(&remote.fetch_url);
            let h = HostingIntegration::detect_host_url_from_remote(&remote.fetch_url)
                .unwrap_or_else(|| k.default_host_url().to_string());
            (k, h)
        } else {
            (
                HostingProviderKind::GitHub,
                HostingProviderKind::GitHub.default_host_url().to_string(),
            )
        };

        self.hosting_ui.hosting_wizard_open = true;
        self.hosting_ui.hosting_wizard_step = 1;
        self.hosting_ui.hosting_wizard_edit_idx = None;
        self.hosting_ui.hosting_wizard_kind = detected_kind;
        self.hosting_ui.hosting_wizard_host_url = detected_host;
        self.hosting_ui.hosting_wizard_username.clear();
        self.hosting_ui.hosting_wizard_token.clear();
        self.hosting_ui.hosting_wizard_refresh_token.clear();
        self.hosting_ui.hosting_wizard_expires_at = None;
        self.hosting_ui.hosting_wizard_show_token = false;
        self.hosting_ui.hosting_wizard_use_https = true;
        self.hosting_ui.hosting_wizard_verified = false;
        self.hosting_ui.hosting_wizard_status_msg.clear();
    }

    /// Open the 3-step Hosting Provider Wizard to edit or regenerate the token of an existing account.
    pub(crate) fn open_hosting_wizard_edit(&mut self, idx: usize) {
        if let Some(acct) = self.config.hosting_accounts.get(idx).cloned() {
            let kind = acct.effective_kind();
            self.hosting_ui.hosting_wizard_open = true;
            self.hosting_ui.hosting_wizard_step = 2;
            self.hosting_ui.hosting_wizard_edit_idx = Some(idx);
            self.hosting_ui.hosting_wizard_kind = kind;
            self.hosting_ui.hosting_wizard_host_url = if acct.host_url.trim().is_empty() {
                kind.default_host_url().to_string()
            } else {
                acct.host_url
            };
            self.hosting_ui.hosting_wizard_username = acct.username;
            self.hosting_ui.hosting_wizard_token = acct.token;
            self.hosting_ui.hosting_wizard_refresh_token = acct.refresh_token;
            self.hosting_ui.hosting_wizard_expires_at = acct.expires_at;
            self.hosting_ui.hosting_wizard_show_token = false;
            self.hosting_ui.hosting_wizard_use_https = acct.use_for_git_https;
            self.hosting_ui.hosting_wizard_verified = acct.verified;
            self.hosting_ui.hosting_wizard_status_msg = acct.last_status;
        }
    }

    pub(crate) fn spawn_hosting_verify(
        &mut self,
        ctx: &egui::Context,
        account_idx: Option<usize>,
        acct: HostingAccount,
    ) {
        if self.jobs.is_hosting_busy() {
            return;
        }
        let tr = self.config.i18n();
        let status_msg = format!(
            "{} {} ({})...",
            tr.hosting_configured_accounts, acct.provider_name, acct.host_url
        );
        if self
            .jobs
            .dispatch_hosting_op(
                ctx,
                HostingJobOp::VerifyAccount { account_idx, acct },
                status_msg.clone(),
            )
            .is_some()
        {
            self.hosting_ui.hosting_wizard_status_msg = status_msg.clone();
            self.modals.status_toast = status_msg;
        }
    }

    pub(crate) fn spawn_hosting_oauth_flow(
        &mut self,
        ctx: &egui::Context,
        kind: HostingProviderKind,
        host_url: String,
    ) {
        self.spawn_hosting_oauth_flow_for_account(ctx, None, kind, host_url, true);
    }

    pub(crate) fn spawn_hosting_oauth_relogin(&mut self, ctx: &egui::Context, account_idx: usize) {
        let Some(acct) = self.config.hosting_accounts.get(account_idx).cloned() else {
            return;
        };
        let kind = acct.effective_kind();
        if !kind.supports_oauth_sso() {
            self.open_hosting_wizard_edit(account_idx);
            return;
        }
        let host_url = if acct.host_url.trim().is_empty() {
            kind.default_host_url().to_string()
        } else {
            acct.host_url
        };
        self.spawn_hosting_oauth_flow_for_account(ctx, Some(account_idx), kind, host_url, false);
    }

    pub(crate) fn spawn_hosting_oauth_flow_for_account(
        &mut self,
        ctx: &egui::Context,
        target_account_idx: Option<usize>,
        kind: HostingProviderKind,
        host_url: String,
        use_wizard_custom_oauth: bool,
    ) {
        if self.jobs.is_hosting_busy() {
            return;
        }
        let tr = self.config.i18n();
        let (custom_cid, custom_csec) = if use_wizard_custom_oauth {
            (
                self.hosting_ui
                    .hosting_wizard_oauth_client_id
                    .trim()
                    .to_string(),
                self.hosting_ui
                    .hosting_wizard_oauth_client_secret
                    .trim()
                    .to_string(),
            )
        } else {
            (String::new(), String::new())
        };
        let status_msg = format!(
            "{}: {} (127.0.0.1:60013/clevergit/oauth)...",
            tr.hosting_btn_relogin_oauth,
            kind.label()
        );
        if self
            .jobs
            .dispatch_hosting_op(
                ctx,
                HostingJobOp::OAuthFlow {
                    target_account_idx,
                    kind,
                    host_url,
                    custom_cid,
                    custom_csec,
                },
                status_msg.clone(),
            )
            .is_some()
        {
            self.hosting_ui.hosting_wizard_status_msg = status_msg.clone();
            self.modals.status_toast = status_msg;
            self.modals.toast_is_error = false;
        }
    }

    pub(crate) fn cancel_hosting_job(&mut self) {
        self.jobs.cancel_slot(crate::worker::JobSlot::HostingSync);
        let tr = self.config.i18n();
        let msg = tr.hosting_oauth_cancelled.to_string();
        self.hosting_ui.hosting_wizard_status_msg = msg.clone();
        self.modals.status_toast = msg;
        self.modals.toast_is_error = false;
    }

    pub(crate) fn spawn_hosting_detect_cli_token(
        &mut self,
        ctx: &egui::Context,
        kind: HostingProviderKind,
        host_url: String,
    ) {
        if self.jobs.is_hosting_busy() {
            return;
        }
        let tr = self.config.i18n();
        let label = format!("{}: {}...", tr.hosting_configured_accounts, kind.label());
        if self
            .jobs
            .dispatch_hosting_op(
                ctx,
                HostingJobOp::DetectCliToken { kind, host_url },
                label.clone(),
            )
            .is_some()
        {
            self.hosting_ui.hosting_wizard_status_msg = label.clone();
            self.modals.status_toast = label;
        }
    }

    pub(crate) fn spawn_pick_repo_folder(&mut self, ctx: &egui::Context, init_if_needed: bool) {
        if self.jobs.is_dialog_open() {
            return;
        }
        let fut = rfd::AsyncFileDialog::new().pick_folder();
        self.jobs
            .dispatch_file_dialog(ctx, DialogTarget::RepoFolder { init_if_needed }, fut);
    }

    pub(crate) fn spawn_pick_scan_folder(&mut self, ctx: &egui::Context) {
        if self.jobs.is_dialog_open() {
            return;
        }
        let mut dialog = rfd::AsyncFileDialog::new();
        if let Some(start_dir) = dirs::document_dir().or_else(dirs::home_dir) {
            dialog = dialog.set_directory(start_dir);
        }
        let fut = dialog.pick_folder();
        self.jobs
            .dispatch_file_dialog(ctx, DialogTarget::ScanFolder, fut);
    }

    pub(crate) fn spawn_pick_clone_dest_folder(&mut self, ctx: &egui::Context) {
        if self.jobs.is_dialog_open() {
            return;
        }
        let fut = rfd::AsyncFileDialog::new().pick_folder();
        self.jobs
            .dispatch_file_dialog(ctx, DialogTarget::CloneDestFolder, fut);
    }

    pub(crate) fn spawn_pick_clone_ssh_key(&mut self, ctx: &egui::Context) {
        if self.jobs.is_dialog_open() {
            return;
        }
        let fut = rfd::AsyncFileDialog::new().pick_file();
        self.jobs
            .dispatch_file_dialog(ctx, DialogTarget::CloneSshKeyFile, fut);
    }

    pub(crate) fn open_clone_wizard(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        self.modals.show_settings_modal = false;
        self.modals.kb_capturing_action = None;
        self.clone_wizard.show_clone_wizard = true;
        self.jobs
            .dispatch_clone_op(ctx, CloneJobOp::DiscoverSshKeys, tr.clone_ssh_rescan_btn);
        self.clone_wizard.clone_status_msg.clear();
        self.clone_wizard.clone_status_is_error = None;
        self.clone_wizard.clone_ssh_status_msg.clear();
        if self.clone_wizard.clone_wizard_tab == CloneWizardTab::BrowseProviders
            && self.clone_wizard.clone_provider_repos.is_empty()
            && !self.config.hosting_accounts.is_empty()
        {
            self.spawn_clone_fetch_repos(ctx);
        }
    }

    pub(crate) fn spawn_clone_fetch_repos(&mut self, ctx: &egui::Context) {
        if self.jobs.is_hosting_busy() {
            return;
        }
        let tr = self.config.i18n();
        let Some(acct) = self
            .config
            .hosting_accounts
            .get(self.clone_wizard.clone_provider_account_idx)
            .cloned()
        else {
            self.clone_wizard.clone_status_msg = tr.clone_no_providers_title.to_string();
            self.clone_wizard.clone_status_is_error = None;
            return;
        };
        let msg = format!(
            "{} {} ({})...",
            tr.clone_loading_repos,
            acct.kind.label(),
            acct.host_url
        );
        if self
            .jobs
            .dispatch_hosting_op(ctx, HostingJobOp::ListUserRepos { acct }, msg.clone())
            .is_some()
        {
            self.clone_wizard.clone_status_msg = msg.clone();
            self.clone_wizard.clone_status_is_error = None;
            self.modals.status_toast = msg;
        }
    }

    pub(crate) fn spawn_clone_search_repos(&mut self, ctx: &egui::Context) {
        if self.jobs.is_hosting_busy() || self.config.hosting_accounts.is_empty() {
            return;
        }
        let tr = self.config.i18n();
        let idx = self
            .clone_wizard
            .clone_provider_account_idx
            .min(self.config.hosting_accounts.len().saturating_sub(1));
        let acct = self.config.hosting_accounts[idx].clone();
        let eff_kind = acct.effective_kind();
        let query = self.clone_wizard.clone_provider_search.trim().to_string();
        let msg = format!(
            "{} {} ({})...",
            tr.clone_btn_search_server,
            eff_kind.label(),
            if query.is_empty() {
                tr.clone_vis_public
            } else {
                query.as_str()
            }
        );
        if self
            .jobs
            .dispatch_hosting_op(
                ctx,
                HostingJobOp::SearchProviderRepos { acct, query },
                msg.clone(),
            )
            .is_some()
        {
            self.clone_wizard.clone_status_msg = msg.clone();
            self.clone_wizard.clone_status_is_error = None;
            self.modals.status_toast = msg;
        }
    }

    pub(crate) fn spawn_clone_test_ssh(&mut self, ctx: &egui::Context, url_or_host: &str) {
        if self.jobs.is_clone_busy() {
            return;
        }
        let tr = self.config.i18n();
        let target = url_or_host.trim().to_string();
        if target.is_empty() {
            self.clone_wizard.clone_ssh_status_msg = tr.clone_empty_url_hint.to_string();
            return;
        }
        let key = self.clone_wizard.clone_ssh_selected_key.clone();
        let accept_new = self.clone_wizard.clone_ssh_accept_new_host_key;
        let msg = format!("{}: {target}...", tr.clone_ssh_test_btn);
        if self
            .jobs
            .dispatch_clone_op(
                ctx,
                CloneJobOp::TestSsh {
                    target,
                    key,
                    accept_new,
                },
                msg.clone(),
            )
            .is_some()
        {
            self.clone_wizard.clone_ssh_status_msg = msg;
        }
    }

    pub(crate) fn spawn_clone_repositories(
        &mut self,
        ctx: &egui::Context,
        jobs: Vec<(String, PathBuf, CloneAuth, CloneOptions)>,
    ) {
        if self.jobs.is_clone_busy() || jobs.is_empty() {
            return;
        }
        let tr = self.config.i18n();
        let count = jobs.len();
        let msg = if count == 1 {
            format!("{} {}...", tr.clone_btn_clone_repo, jobs[0].0)
        } else {
            format!("{} ({count})...", tr.clone_btn_clone_selected)
        };
        if self
            .jobs
            .dispatch_clone_op(ctx, CloneJobOp::CloneRepositories { jobs }, msg.clone())
            .is_some()
        {
            self.clone_wizard.clone_status_msg = msg.clone();
            self.clone_wizard.clone_status_is_error = None;
            self.modals.status_toast = msg;
        }
    }

    pub(crate) fn spawn_pick_worktree_folder(&mut self, ctx: &egui::Context) {
        if self.jobs.is_dialog_open() {
            return;
        }
        let fut = rfd::AsyncFileDialog::new().pick_folder();
        self.jobs
            .dispatch_file_dialog(ctx, DialogTarget::WorktreeFolder, fut);
    }

    pub(crate) fn request_load_reflog(&mut self, ctx: &egui::Context, limit: usize) {
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        self.modals.workflows.repo_managers.reflog_loading = true;
        self.jobs.dispatch_load_reflog(ctx, repo, limit);
    }

    pub(crate) fn request_open_interactive_rebase(&mut self, ctx: &egui::Context, base_ref: &str) {
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        self.modals
            .workflows
            .interactive_rebase
            .open_loading(base_ref);
        self.jobs
            .dispatch_load_interactive_rebase_commits(ctx, repo, base_ref.to_string());
    }

    pub(crate) fn trigger_prune_remote(&mut self, ctx: &egui::Context, remote_name: &str) {
        if self.jobs.is_remote_busy() {
            return;
        }
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        let tr = self.config.i18n();
        let acct = self.resolve_remote_hosting_account_for(Some(remote_name));
        let label = format!("{} {remote_name}", tr.rem_btn_prune);
        self.modals.status_toast = format!("{} '{remote_name}'...", tr.rem_btn_prune);
        self.modals.toast_is_error = false;
        self.jobs.dispatch_remote_op(
            ctx,
            crate::worker::RemoteGitOp::PruneRemote {
                repo,
                name: remote_name.to_string(),
                acct,
            },
            label,
        );
    }

    pub(crate) fn trigger_submodule_update(
        &mut self,
        ctx: &egui::Context,
        recursive: bool,
        init: bool,
    ) {
        if self.jobs.is_remote_busy() {
            return;
        }
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        let tr = self.config.i18n();
        let acct = self.resolve_remote_hosting_account_for(None);
        self.modals.status_toast = format!("{}...", tr.sub_btn_update_recursive);
        self.modals.toast_is_error = false;
        self.jobs.dispatch_remote_op(
            ctx,
            crate::worker::RemoteGitOp::SubmoduleUpdate {
                repo,
                recursive,
                init,
                acct,
            },
            tr.sub_btn_update_recursive,
        );
    }

    pub(crate) fn dispatch_commit_with_ergonomics(
        &mut self,
        ctx: &egui::Context,
        repo: PathBuf,
        message: String,
    ) {
        let tr = self.config.i18n();
        let opts = cg_git::CommitOptions {
            amend: self.selection.commit_amend,
            signoff: self.selection.commit_signoff,
            allow_empty: self.selection.commit_allow_empty,
            gpg_sign: self.config.sign_commits,
            no_verify: self.selection.commit_no_verify,
        };
        self.dispatch_local_git_action(
            ctx,
            crate::worker::LocalGitOp::Commit {
                repo,
                message,
                amend: opts.amend,
                signoff: opts.signoff,
                allow_empty: opts.allow_empty,
                gpg_sign: opts.gpg_sign,
                no_verify: opts.no_verify,
            },
            tr.btn_commit,
            tr.btn_commit.to_string(),
            crate::worker::MutationPostHint::ClearCommitMessage,
        );
    }
}
