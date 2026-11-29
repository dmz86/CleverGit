use std::path::PathBuf;

use cg_core::{HostingAccount, HostingProviderKind};
use cg_diff::{FileDiffDocument, MergeSegment};
use cg_git::{CloneAuth, CloneOptions};
use cg_providers::HostingIntegration;
use eframe::egui;

use crate::app::CleverGitApp;
use crate::state::CloneWizardTab;
use crate::worker::{AiJobOp, CloneJobOp, DialogTarget, HostingJobOp};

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
        if self.jobs.is_hosting_busy() {
            return;
        }
        let tr = self.config.i18n();
        let custom_cid = self
            .hosting_ui
            .hosting_wizard_oauth_client_id
            .trim()
            .to_string();
        let custom_csec = self
            .hosting_ui
            .hosting_wizard_oauth_client_secret
            .trim()
            .to_string();
        let status_msg = format!(
            "{}: {} (127.0.0.1:60013/clevergit/oauth)...",
            tr.clone_btn_connect_oauth,
            kind.label()
        );
        if self
            .jobs
            .dispatch_hosting_op(
                ctx,
                HostingJobOp::OAuthFlow {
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
        }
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

    /// Clone AI settings synced to the active GUI language so all AI responses match the UI locale.
    pub(crate) fn ai_settings_for_gui_language(&self) -> cg_core::AiSettings {
        let mut settings = self.config.ai.clone();
        settings.commit_language = self.config.language.resolve().code().to_ascii_lowercase();
        settings
    }

    pub(crate) fn spawn_ai_compose(&mut self, ctx: &egui::Context) {
        if self.jobs.is_ai_busy() {
            return;
        }
        let tr = self.config.i18n();
        self.selection.ai_compose_error = None;
        let settings = self.ai_settings_for_gui_language();
        let files = self.snapshot.files.clone();
        let active_diff = self.selection.current_diff.clone();
        let msg = format!(
            "{}: {} ({})...",
            tr.commit_ai_compose,
            settings.provider.label(),
            settings.model
        );
        if self
            .jobs
            .dispatch_ai_op(
                ctx,
                AiJobOp::ComposeCommit {
                    settings,
                    files,
                    active_diff,
                },
                msg.clone(),
            )
            .is_some()
        {
            self.modals.status_toast = msg;
        }
    }

    pub(crate) fn spawn_ai_reword(&mut self, ctx: &egui::Context) {
        if self.jobs.is_ai_busy() {
            return;
        }
        let tr = self.config.i18n();
        self.selection.ai_compose_error = None;
        let settings = self.ai_settings_for_gui_language();
        let draft = self.selection.commit_message.clone();
        let msg = format!(
            "{}: {} ({})...",
            tr.commit_ai_reword,
            settings.provider.label(),
            settings.model
        );
        if self
            .jobs
            .dispatch_ai_op(ctx, AiJobOp::RewordCommit { settings, draft }, msg.clone())
            .is_some()
        {
            self.modals.status_toast = msg;
        }
    }

    pub(crate) fn spawn_ai_test(&mut self, ctx: &egui::Context) {
        if self.jobs.is_ai_busy() {
            return;
        }
        let tr = self.config.i18n();
        self.selection.ai_test_feedback = None;
        let settings = self.ai_settings_for_gui_language();
        let msg = format!(
            "{}: {} ({})...",
            tr.ai_test_conn_btn,
            settings.provider.label(),
            settings.model
        );
        if self
            .jobs
            .dispatch_ai_op(ctx, AiJobOp::TestConnection { settings }, msg.clone())
            .is_some()
        {
            self.modals.status_toast = msg;
        }
    }

    pub(crate) fn spawn_ai_explain_diff(&mut self, ctx: &egui::Context, diff: FileDiffDocument) {
        if self.jobs.is_ai_busy() {
            return;
        }
        let tr = self.config.i18n();
        self.selection.ai_diff_error = None;
        self.hosting_ui.pr_ai_error = None;
        let settings = self.ai_settings_for_gui_language();
        let msg = format!(
            "{}: {} ({} / {})...",
            tr.dg_ai_explain,
            diff.file_path,
            settings.provider.label(),
            settings.model
        );
        if self
            .jobs
            .dispatch_ai_op(ctx, AiJobOp::ExplainDiff { settings, diff }, msg.clone())
            .is_some()
        {
            self.modals.status_toast = msg;
        }
    }

    pub(crate) fn spawn_ai_resolve_conflict(&mut self, ctx: &egui::Context, conflict_id: usize) {
        if self.jobs.is_ai_busy() {
            return;
        }
        let tr = self.config.i18n();
        self.conflict.ai_error = None;
        let region_opt = self
            .conflict
            .conflict_doc
            .segments
            .iter()
            .find_map(|seg| match seg {
                MergeSegment::Conflict(r) if r.id == conflict_id => Some(r.clone()),
                _ => None,
            });
        let Some(region) = region_opt else {
            self.modals.status_toast = format!("{} #{conflict_id}", tr.persp_conflict_solver);
            return;
        };
        let settings = self.ai_settings_for_gui_language();
        let file_path = self.conflict.conflict_doc.file_path.clone();
        let hint = if self.conflict.conflict_ai_hint.trim().is_empty() {
            None
        } else {
            Some(self.conflict.conflict_ai_hint.clone())
        };
        let msg = format!(
            "{} #{conflict_id}: {file_path} ({} / {})...",
            tr.cs_ai_resolve,
            settings.provider.label(),
            settings.model
        );
        if self
            .jobs
            .dispatch_ai_op(
                ctx,
                AiJobOp::ResolveConflictRegion {
                    settings,
                    file_path,
                    region,
                    hint,
                },
                msg.clone(),
            )
            .is_some()
        {
            self.modals.status_toast = msg;
        }
    }

    pub(crate) fn spawn_ai_resolve_all_conflicts(&mut self, ctx: &egui::Context) {
        if self.jobs.is_ai_busy() {
            return;
        }
        let tr = self.config.i18n();
        self.conflict.ai_error = None;
        let settings = self.ai_settings_for_gui_language();
        let doc = self.conflict.conflict_doc.clone();
        let hint = if self.conflict.conflict_ai_hint.trim().is_empty() {
            None
        } else {
            Some(self.conflict.conflict_ai_hint.clone())
        };
        let msg = format!(
            "{}: {} ({} / {})...",
            tr.cs_ai_resolve_all,
            doc.file_path,
            settings.provider.label(),
            settings.model
        );
        if self
            .jobs
            .dispatch_ai_op(
                ctx,
                AiJobOp::ResolveAllConflicts {
                    settings,
                    doc,
                    hint,
                },
                msg.clone(),
            )
            .is_some()
        {
            self.modals.status_toast = msg;
        }
    }

    pub(crate) fn spawn_ai_explain_commit(&mut self, ctx: &egui::Context, oid: &str, subject: &str) {
        if self.jobs.is_ai_busy() {
            return;
        }
        let tr = self.config.i18n();
        let same_oid = self.selection.selected_commit_oid.as_deref() == Some(oid);
        if !same_oid {
            self.request_select_commit(ctx, oid);
        }
        let settings = self.ai_settings_for_gui_language();
        let body = if same_oid {
            self.selection.selected_commit_body.clone()
        } else {
            String::new()
        };
        let files_summary = if same_oid {
            self.selection
                .selected_commit_files
                .iter()
                .map(|f| format!("[{}] {} (+{} -{})", f.status, f.path, f.additions, f.deletions))
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            String::new()
        };
        let short_oid: String = oid.chars().take(8).collect();
        let msg = format!(
            "{}: {short_oid} ({} / {})...",
            tr.dg_ai_explain,
            settings.provider.label(),
            settings.model
        );
        if self
            .jobs
            .dispatch_ai_op(
                ctx,
                AiJobOp::ExplainCommit {
                    settings,
                    repo: self.config.active_repo_path.clone(),
                    oid: oid.to_string(),
                    subject: subject.to_string(),
                    body,
                    files_summary,
                },
                msg.clone(),
            )
            .is_some()
        {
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
        let auth = self.resolve_remote_clone_auth();
        let label = format!("{} {remote_name}", tr.rem_btn_prune);
        self.modals.status_toast = format!("{} '{remote_name}'...", tr.rem_btn_prune);
        self.modals.toast_is_error = false;
        self.jobs.dispatch_remote_op(
            ctx,
            crate::worker::RemoteGitOp::PruneRemote {
                repo,
                name: remote_name.to_string(),
                auth,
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
        let auth = self.resolve_remote_clone_auth();
        self.modals.status_toast = format!("{}...", tr.sub_btn_update_recursive);
        self.modals.toast_is_error = false;
        self.jobs.dispatch_remote_op(
            ctx,
            crate::worker::RemoteGitOp::SubmoduleUpdate {
                repo,
                recursive,
                init,
                auth,
            },
            tr.sub_btn_update_recursive,
        );
    }

    pub(crate) fn spawn_fetch_agy_models(
        &mut self,
        ctx: &egui::Context,
        force_default_flash: bool,
    ) {
        if self.selection.agy_models_loading {
            return;
        }
        self.selection.agy_models_loading = true;
        self.selection.agy_models_error = None;
        let settings = self.config.ai.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.selection.agy_models_rx = Some(rx);
        let ctx_clone = ctx.clone();
        std::thread::spawn(move || {
            let res = cg_providers::AiAssistant::list_agy_models(&settings)
                .map_err(|e| e.to_string());
            let _ = tx.send((force_default_flash, res));
            ctx_clone.request_repaint();
        });
    }

    pub(crate) fn poll_agy_models(&mut self) {
        let recv = self
            .selection
            .agy_models_rx
            .as_ref()
            .and_then(|rx| match rx.try_recv() {
                Ok(v) => Some(Ok(v)),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err(())),
            });
        let Some(outcome) = recv else {
            return;
        };
        self.selection.agy_models_rx = None;
        self.selection.agy_models_loading = false;
        if let Ok((force_default_flash, res)) = outcome {
            match res {
                Ok(models) => self.apply_discovered_agy_models(models, force_default_flash),
                Err(err) => self.selection.agy_models_error = Some(err),
            }
        }
    }

    pub(crate) fn apply_discovered_agy_models(
        &mut self,
        models: Vec<cg_providers::AgyModelEntry>,
        force_default_flash: bool,
    ) {
        let ordered = cg_providers::AiAssistant::order_agy_models_flash_first(models);
        let default_flash = cg_providers::AiAssistant::pick_default_agy_flash_model(&ordered);
        self.selection.agy_models = ordered;
        self.selection.agy_models_error = None;

        if self.config.ai.provider == cg_core::AiProviderKind::GeminiAgy
            && let Some(flash_id) = default_flash
        {
            let cur = self.config.ai.model.trim();
            let cur_valid = !cur.is_empty()
                && self.selection.agy_models.iter().any(|m| m.id == cur);
            let is_compiled_fallback = cur == cg_core::AiProviderKind::GeminiAgy.default_model();
            if (force_default_flash || !cur_valid || is_compiled_fallback)
                && self.config.ai.model != flash_id
            {
                self.config.ai.model = flash_id;
                self.save_config_async();
            }
        }
    }
}
