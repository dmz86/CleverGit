use cg_core::{HostingAccount, HostingProviderKind};
use cg_providers::{HostingIntegration, MergeStrategy};
use eframe::egui;

use crate::app::CleverGitApp;
use crate::state::PreferencePage;
use crate::worker::HostingJobOp;

impl CleverGitApp {
    pub(crate) fn resolve_hosting_remote_target(
        &mut self,
        open_wizard_if_missing: bool,
    ) -> Option<(HostingAccount, HostingProviderKind, String)> {
        let tr = self.config.i18n();
        let remote_opt = self
            .snapshot
            .remotes
            .iter()
            .find(|r| r.name == "origin")
            .or_else(|| self.snapshot.remotes.first());
        let Some(remote) = remote_opt else {
            self.report_engine_error(
                tr.persp_pull_requests,
                tr.hdr_no_repo,
            );
            return None;
        };
        let remote_url = remote.fetch_url.clone();
        let (kind, slug) = HostingIntegration::detect_from_remote_url(&remote_url);
        if slug.trim().is_empty() {
            self.report_engine_error(
                tr.persp_pull_requests,
                format!("{}: {remote_url}", tr.status_failed_suffix),
            );
            return None;
        }
        let matching =
            HostingIntegration::find_matching_account(&remote_url, &self.config.hosting_accounts)
                .map(|(_, acct)| acct.clone())
                .filter(|a| !a.token.trim().is_empty());

        let Some(acct) = matching else {
            if open_wizard_if_missing {
                self.modals.show_settings_modal = true;
                self.modals.selected_pref_page = PreferencePage::HostingProviders;
                self.open_hosting_wizard_new(Some(kind));
            }
            self.modals.status_toast = format!(
                "{}: {}",
                tr.hosting_no_accounts_title,
                kind.label()
            );
            self.modals.toast_is_error = true;
            return None;
        };

        Some((acct, kind, slug))
    }

    pub(crate) fn spawn_hosting_sync_prs(&mut self, ctx: &egui::Context) {
        if self.jobs.is_hosting_busy() {
            return;
        }
        let Some((acct, _kind, slug)) = self.resolve_hosting_remote_target(true) else {
            return;
        };
        let tr = self.config.i18n();
        let status_msg = format!(
            "{}: {slug} ({})...",
            tr.pr_sync_live_btn, acct.provider_name
        );
        if self
            .jobs
            .dispatch_hosting_op(
                ctx,
                HostingJobOp::SyncPullRequests { acct, slug },
                status_msg.clone(),
            )
            .is_some()
        {
            self.modals.status_toast = status_msg;
            self.modals.toast_is_error = false;
        }
    }

    pub(crate) fn spawn_pr_fetch_details(&mut self, ctx: &egui::Context, pr_number: u64) {
        if self.jobs.is_hosting_busy() {
            return;
        }
        let Some((acct, _kind, slug)) = self.resolve_hosting_remote_target(false) else {
            return;
        };
        let tr = self.config.i18n();
        self.hosting_ui.pr_details_loading = true;
        self.hosting_ui.pr_details_loaded_for = Some(pr_number);
        let msg = format!("{} #{pr_number} ({})...", tr.log_loading_details, acct.provider_name);
        let _ = self.jobs.dispatch_hosting_op(
            ctx,
            HostingJobOp::FetchPrDetails {
                acct,
                slug,
                pr_number,
            },
            msg,
        );
    }

    pub(crate) fn spawn_pr_create(&mut self, ctx: &egui::Context) {
        if self.jobs.is_hosting_busy() {
            return;
        }
        let title = self.hosting_ui.new_pr_title.trim().to_string();
        if title.is_empty() {
            return;
        }
        let Some((acct, _kind, slug)) = self.resolve_hosting_remote_target(true) else {
            return;
        };
        let tr = self.config.i18n();
        let source_branch = if self.hosting_ui.new_pr_source.trim().is_empty() {
            self.snapshot.head_branch.clone()
        } else {
            self.hosting_ui.new_pr_source.trim().to_string()
        };
        let target_branch = if self.hosting_ui.new_pr_target.trim().is_empty() {
            "main".to_string()
        } else {
            self.hosting_ui.new_pr_target.trim().to_string()
        };
        let description = self.hosting_ui.new_pr_description.clone();
        let msg = format!("{} ({slug})...", tr.pr_new_card_title);
        if self
            .jobs
            .dispatch_hosting_op(
                ctx,
                HostingJobOp::CreatePullRequest {
                    acct,
                    slug,
                    title,
                    source_branch,
                    target_branch,
                    description,
                },
                msg.clone(),
            )
            .is_some()
        {
            self.modals.status_toast = msg;
            self.modals.toast_is_error = false;
        }
    }

    pub(crate) fn spawn_pr_approve(&mut self, ctx: &egui::Context, pr_number: u64) {
        if self.jobs.is_hosting_busy() {
            return;
        }
        let Some((acct, _kind, slug)) = self.resolve_hosting_remote_target(true) else {
            return;
        };
        let tr = self.config.i18n();
        let msg = format!("{} #{pr_number}...", tr.pr_approve);
        if self
            .jobs
            .dispatch_hosting_op(
                ctx,
                HostingJobOp::ApprovePullRequest {
                    acct,
                    slug,
                    pr_number,
                },
                msg.clone(),
            )
            .is_some()
        {
            self.modals.status_toast = msg;
            self.modals.toast_is_error = false;
        }
    }

    pub(crate) fn spawn_pr_request_changes(
        &mut self,
        ctx: &egui::Context,
        pr_number: u64,
        body: String,
    ) {
        if self.jobs.is_hosting_busy() {
            return;
        }
        let Some((acct, _kind, slug)) = self.resolve_hosting_remote_target(true) else {
            return;
        };
        let tr = self.config.i18n();
        let review_body = if body.trim().is_empty() {
            tr.pr_request_changes.to_string()
        } else {
            body.trim().to_string()
        };
        let msg = format!("{} #{pr_number}...", tr.pr_request_changes);
        if self
            .jobs
            .dispatch_hosting_op(
                ctx,
                HostingJobOp::RequestChangesPullRequest {
                    acct,
                    slug,
                    pr_number,
                    body: review_body,
                },
                msg.clone(),
            )
            .is_some()
        {
            self.modals.status_toast = msg;
            self.modals.toast_is_error = false;
        }
    }

    pub(crate) fn spawn_pr_merge(
        &mut self,
        ctx: &egui::Context,
        pr_number: u64,
        strategy: MergeStrategy,
    ) {
        if self.jobs.is_hosting_busy() {
            return;
        }
        let Some((acct, _kind, slug)) = self.resolve_hosting_remote_target(true) else {
            return;
        };
        let tr = self.config.i18n();
        let msg = format!("{} #{pr_number}...", tr.tb_merge);
        if self
            .jobs
            .dispatch_hosting_op(
                ctx,
                HostingJobOp::MergePullRequest {
                    acct,
                    slug,
                    pr_number,
                    strategy,
                },
                msg.clone(),
            )
            .is_some()
        {
            self.modals.status_toast = msg;
            self.modals.toast_is_error = false;
        }
    }

    pub(crate) fn spawn_pr_close(&mut self, ctx: &egui::Context, pr_number: u64) {
        if self.jobs.is_hosting_busy() {
            return;
        }
        let Some((acct, _kind, slug)) = self.resolve_hosting_remote_target(true) else {
            return;
        };
        let tr = self.config.i18n();
        let msg = format!("{} #{pr_number}...", tr.pr_close_btn);
        if self
            .jobs
            .dispatch_hosting_op(
                ctx,
                HostingJobOp::ClosePullRequest {
                    acct,
                    slug,
                    pr_number,
                },
                msg.clone(),
            )
            .is_some()
        {
            self.modals.status_toast = msg;
            self.modals.toast_is_error = false;
        }
    }

    pub(crate) fn spawn_pr_add_comment(&mut self, ctx: &egui::Context, pr_number: u64) {
        if self.jobs.is_hosting_busy() {
            return;
        }
        let body = self.hosting_ui.new_review_comment.trim().to_string();
        if body.is_empty() {
            return;
        }
        let Some((acct, _kind, slug)) = self.resolve_hosting_remote_target(true) else {
            return;
        };
        let tr = self.config.i18n();
        let file_path = self.hosting_ui.pr_comment_file.trim().to_string();
        let line = if file_path.is_empty() {
            0
        } else {
            self.hosting_ui.pr_comment_line.max(1)
        };
        let msg = format!("{} #{pr_number}...", tr.pr_comment_btn);
        if self
            .jobs
            .dispatch_hosting_op(
                ctx,
                HostingJobOp::AddPrComment {
                    acct,
                    slug,
                    pr_number,
                    file_path,
                    line,
                    body,
                },
                msg.clone(),
            )
            .is_some()
        {
            self.modals.status_toast = msg;
            self.modals.toast_is_error = false;
        }
    }

    pub(crate) fn spawn_pr_submit_review(&mut self, ctx: &egui::Context, pr_number: u64) {
        if self.jobs.is_hosting_busy() {
            return;
        }
        let event = self.hosting_ui.pr_review_event;
        let body = self.hosting_ui.pr_review_summary.trim().to_string();
        let inline_comments = self.hosting_ui.pr_inline_drafts.clone();
        if event == cg_providers::PrReviewEvent::Comment
            && body.is_empty()
            && inline_comments.is_empty()
        {
            return;
        }
        let Some((acct, _kind, slug)) = self.resolve_hosting_remote_target(true) else {
            return;
        };
        let tr = self.config.i18n();
        let msg = format!("{} #{pr_number}...", tr.pr_review_submit_btn);
        if self
            .jobs
            .dispatch_hosting_op(
                ctx,
                HostingJobOp::SubmitPrReview {
                    acct,
                    slug,
                    pr_number,
                    event,
                    body,
                    inline_comments,
                },
                msg.clone(),
            )
            .is_some()
        {
            self.modals.status_toast = msg;
            self.modals.toast_is_error = false;
        }
    }

    pub(crate) fn spawn_pr_reply_comment(
        &mut self,
        ctx: &egui::Context,
        pr_number: u64,
        thread_or_comment_id: String,
        body: String,
    ) {
        if self.jobs.is_hosting_busy() {
            return;
        }
        let tid = thread_or_comment_id.trim().to_string();
        let reply_body = body.trim().to_string();
        if tid.is_empty() || reply_body.is_empty() {
            return;
        }
        let Some((acct, _kind, slug)) = self.resolve_hosting_remote_target(true) else {
            return;
        };
        let tr = self.config.i18n();
        let msg = format!("{} #{pr_number}...", tr.pr_inline_post_reply);
        if self
            .jobs
            .dispatch_hosting_op(
                ctx,
                HostingJobOp::ReplyToPrComment {
                    acct,
                    slug,
                    pr_number,
                    thread_or_comment_id: tid,
                    body: reply_body,
                },
                msg.clone(),
            )
            .is_some()
        {
            self.modals.status_toast = msg;
            self.modals.toast_is_error = false;
        }
    }
}
