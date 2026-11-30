use crate::app::CleverGitApp;
use crate::theme::palette::to_color32;
use cg_core::{HostingAccount, HostingProviderKind, I18n};
use cg_providers::HostingIntegration;
use egui::{self, Align, CornerRadius, Layout, RichText, Stroke};

impl CleverGitApp {
    pub(crate) fn render_hosting_wizard_step2(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
    ) {
        let tr = self.config.i18n();
        let kind = self.hosting_ui.hosting_wizard_kind;
        let accent_col = to_color32(self.palette.accent);
        let ok_col = to_color32(self.palette.wt_index_unmodified);

        ui.label(
            RichText::new(format!("{} — {}", tr.hosting_wiz_step2, kind.label()))
                .strong()
                .size(12.5),
        );
        ui.add_space(6.0);

        if kind.supports_oauth_sso() {
            self.render_hosting_oauth_subcard(ui, ctx, kind, tr);
            ui.add_space(8.0);
        }

        self.render_hosting_pat_url_subcard(ui, kind, tr);
        ui.add_space(8.0);
        self.render_hosting_cli_and_paste_subcard(ui, ctx, kind, tr);

        if !self.hosting_ui.hosting_wizard_status_msg.is_empty() {
            ui.add_space(6.0);
            ui.label(
                RichText::new(&self.hosting_ui.hosting_wizard_status_msg)
                    .size(11.5)
                    .color(if self.hosting_ui.hosting_wizard_verified {
                        ok_col
                    } else {
                        accent_col
                    }),
            );
        }

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui.button(tr.hosting_wiz_back_step1).clicked() {
                self.hosting_ui.hosting_wizard_step = 1;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button(
                        RichText::new(tr.hosting_wiz_next_step3)
                            .strong()
                            .color(accent_col),
                    )
                    .clicked()
                {
                    self.hosting_ui.hosting_wizard_step = 3;
                    if !self.hosting_ui.hosting_wizard_token.trim().is_empty()
                        && !self.hosting_ui.hosting_wizard_verified
                    {
                        let draft = HostingAccount {
                            account_id: String::new(),
                            kind: self.hosting_ui.hosting_wizard_kind,
                            provider_name: self.hosting_ui.hosting_wizard_kind.label().to_string(),
                            host_url: self.hosting_ui.hosting_wizard_host_url.trim().to_string(),
                            username: self.hosting_ui.hosting_wizard_username.trim().to_string(),
                            token: self.hosting_ui.hosting_wizard_token.trim().to_string(),
                            refresh_token: self.hosting_ui.hosting_wizard_refresh_token.clone(),
                            expires_at: self.hosting_ui.hosting_wizard_expires_at,
                            verified: false,
                            last_status: String::new(),
                            use_for_git_https: self.hosting_ui.hosting_wizard_use_https,
                        };
                        self.spawn_hosting_verify(ctx, None, draft);
                    }
                }
            });
        });
    }

    fn render_hosting_oauth_subcard(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        kind: HostingProviderKind,
        tr: &'static I18n,
    ) {
        let ok_col = to_color32(self.palette.wt_index_unmodified);
        let muted_col = to_color32(self.palette.text_muted);

        egui::Frame::NONE
            .fill(ok_col.gamma_multiply(0.10))
            .stroke(Stroke::new(1.2, ok_col.gamma_multiply(0.65)))
            .corner_radius(CornerRadius::same(5))
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new(format!(
                        "{} ({})",
                        tr.hosting_wiz_oauth_recommended,
                        kind.label()
                    ))
                    .strong()
                    .size(12.0)
                    .color(ok_col),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new("OAuth 2.0 (http://127.0.0.1:60013/clevergit/oauth)")
                        .size(11.5)
                        .color(muted_col),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let hosting_busy = self.jobs.is_hosting_busy();
                    if ui
                        .add_enabled(
                            !hosting_busy,
                            egui::Button::new(
                                RichText::new(if hosting_busy {
                                    format!("{} ({})", tr.hosting_wiz_oauth_waiting, kind.label())
                                } else {
                                    format!("{} ({})", tr.hosting_wiz_oauth_start, kind.label())
                                })
                                .strong()
                                .color(ok_col),
                            ),
                        )
                        .clicked()
                    {
                        let host = self.hosting_ui.hosting_wizard_host_url.clone();
                        let edit_idx = self.hosting_ui.hosting_wizard_edit_idx;
                        self.spawn_hosting_oauth_flow_for_account(ctx, edit_idx, kind, host, true);
                    }
                    if hosting_busy {
                        ui.spinner();
                        if ui.small_button(tr.clone_btn_cancel).clicked() {
                            self.cancel_hosting_job();
                        }
                    }
                });
                ui.add_space(6.0);
                egui::CollapsingHeader::new(
                    RichText::new(tr.hosting_wiz_custom_oauth)
                        .size(11.0)
                        .color(muted_col),
                )
                .id_salt("clevergit_custom_oauth_consumer")
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tr.hosting_wiz_client_id_lbl).size(11.5));
                        ui.add(
                            egui::TextEdit::singleline(
                                &mut self.hosting_ui.hosting_wizard_oauth_client_id,
                            )
                            .hint_text(tr.hosting_wiz_client_id_hint)
                            .desired_width(180.0),
                        );
                        ui.label(RichText::new(tr.hosting_wiz_client_secret_lbl).size(11.5));
                        ui.add(
                            egui::TextEdit::singleline(
                                &mut self.hosting_ui.hosting_wizard_oauth_client_secret,
                            )
                            .password(true)
                            .hint_text(tr.hosting_wiz_client_secret_hint)
                            .desired_width(180.0),
                        );
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button(tr.hosting_wiz_copy_callback).clicked() {
                            ui.ctx()
                                .copy_text("http://127.0.0.1:60013/clevergit/oauth".to_string());
                            self.modals.status_toast =
                                "http://127.0.0.1:60013/clevergit/oauth".to_string();
                        }
                        if let Some(reg_url) = kind
                            .oauth_consumer_registration_url(&self.hosting_ui.hosting_wizard_host_url)
                            && ui
                                .small_button(format!(
                                    "{} ({}) >",
                                    tr.hosting_wiz_oauth_consumers,
                                    kind.label()
                                ))
                                .clicked()
                            && let Err(err) = HostingIntegration::open_url_in_browser(&reg_url)
                        {
                            self.report_engine_error(tr.err_open_browser, err);
                        }
                    });
                });
            });
    }

    fn render_hosting_pat_url_subcard(
        &mut self,
        ui: &mut egui::Ui,
        kind: HostingProviderKind,
        tr: &'static I18n,
    ) {
        let accent_col = to_color32(self.palette.accent);
        let ok_col = to_color32(self.palette.wt_index_unmodified);
        let muted_col = to_color32(self.palette.text_muted);
        let token_url = kind.token_creation_url(&self.hosting_ui.hosting_wizard_host_url);

        egui::Frame::NONE
            .fill(accent_col.gamma_multiply(0.08))
            .stroke(Stroke::new(1.0, accent_col.gamma_multiply(0.45)))
            .corner_radius(CornerRadius::same(5))
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(RichText::new(tr.hosting_wiz_pat_option_a).strong().size(12.0));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(
                            RichText::new(format!(
                                "{} ({})",
                                tr.hosting_wiz_open_token_page,
                                kind.label()
                            ))
                            .strong()
                            .color(accent_col),
                        )
                        .clicked()
                    {
                        ui.ctx().copy_text(token_url.clone());
                        match HostingIntegration::open_url_in_browser(&token_url) {
                            Ok(_) => {
                                self.hosting_ui.hosting_wizard_status_msg = token_url.clone();
                                self.modals.status_toast = token_url.clone();
                                self.modals.toast_is_error = false;
                            }
                            Err(err) => {
                                self.hosting_ui.hosting_wizard_status_msg =
                                    format!("{err}: {token_url}");
                                self.report_engine_error(tr.err_open_browser, err);
                            }
                        }
                    }
                    if let Some((raw_sec_lbl, sec_url)) =
                        kind.secondary_token_url(&self.hosting_ui.hosting_wizard_host_url)
                    {
                        let sec_lbl =
                            localized_secondary_token_label(kind, tr).unwrap_or(raw_sec_lbl);
                        if ui.button(format!("{sec_lbl} >")).clicked() {
                            ui.ctx().copy_text(sec_url.clone());
                            match HostingIntegration::open_url_in_browser(&sec_url) {
                                Ok(()) => {
                                    self.modals.status_toast = format!("{sec_lbl}: {sec_url}");
                                    self.modals.toast_is_error = false;
                                }
                                Err(err) => self.report_engine_error(tr.err_open_browser, err),
                            }
                        }
                    }
                    if ui.button(tr.hosting_wiz_copy_url).clicked() {
                        ui.ctx().copy_text(token_url.clone());
                        self.modals.status_toast = token_url.clone();
                    }
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(tr.hosting_wiz_scopes_lbl)
                            .size(11.0)
                            .color(muted_col),
                    );
                    for scope in localized_recommended_scopes(kind, tr) {
                        ui.label(RichText::new(scope).monospace().size(11.0).color(ok_col));
                    }
                });
            });
    }

    fn render_hosting_cli_and_paste_subcard(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        kind: HostingProviderKind,
        tr: &'static I18n,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr.hosting_wiz_cli_option_b).strong().size(12.0));
            if ui
                .add_enabled(
                    !self.jobs.is_hosting_busy(),
                    egui::Button::new(tr.hosting_wiz_detect_cli),
                )
                .clicked()
            {
                self.spawn_hosting_detect_cli_token(
                    ctx,
                    kind,
                    self.hosting_ui.hosting_wizard_host_url.clone(),
                );
            }
        });
        ui.add_space(8.0);
        if kind.requires_username() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr.clone_basic_user_label).strong().size(12.0));
                ui.add(
                    egui::TextEdit::singleline(&mut self.hosting_ui.hosting_wizard_username)
                        .hint_text(if kind == HostingProviderKind::Bitbucket {
                            "email@example.com"
                        } else {
                            tr.hosting_wiz_user_hint
                        })
                        .desired_width(260.0),
                );
            });
            ui.add_space(6.0);
        }
        ui.label(RichText::new(tr.hosting_wiz_paste_option_c).strong().size(12.0));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.hosting_ui.hosting_wizard_token)
                    .password(!self.hosting_ui.hosting_wizard_show_token)
                    .hint_text(localized_token_placeholder(kind, tr))
                    .desired_width(340.0),
            );
            if ui
                .selectable_label(
                    self.hosting_ui.hosting_wizard_show_token,
                    if self.hosting_ui.hosting_wizard_show_token {
                        tr.clone_btn_hide
                    } else {
                        tr.clone_btn_show
                    },
                )
                .clicked()
            {
                self.hosting_ui.hosting_wizard_show_token =
                    !self.hosting_ui.hosting_wizard_show_token;
            }
            if ui.small_button(tr.hosting_wiz_clear).clicked() {
                self.hosting_ui.hosting_wizard_token.clear();
                self.hosting_ui.hosting_wizard_verified = false;
            }
        });
    }
}

fn localized_secondary_token_label(
    kind: HostingProviderKind,
    tr: &'static I18n,
) -> Option<&'static str> {
    match kind {
        HostingProviderKind::GitHub => Some(tr.hosting_sec_github_fine_grained),
        HostingProviderKind::GitLab => Some(tr.hosting_sec_gitlab_legacy),
        HostingProviderKind::Bitbucket => Some(tr.hosting_sec_bitbucket_settings),
        _ => None,
    }
}

fn localized_recommended_scopes(
    kind: HostingProviderKind,
    tr: &'static I18n,
) -> Vec<&'static str> {
    match kind {
        HostingProviderKind::GitHub => vec![
            tr.hosting_scope_github_repo,
            "read:org",
            "workflow",
            "read:user",
        ],
        HostingProviderKind::Bitbucket => vec![
            tr.hosting_scope_bb_atlassian,
            tr.hosting_scope_bb_repo,
        ],
        HostingProviderKind::SelfHostedGit => vec![tr.hosting_scope_generic_repo],
        _ => kind.recommended_scopes().to_vec(),
    }
}

fn localized_token_placeholder(kind: HostingProviderKind, tr: &'static I18n) -> &'static str {
    match kind {
        HostingProviderKind::GitHub => tr.hosting_tok_hint_github,
        HostingProviderKind::GitLab => "glpat-xxxxxxxxxxxxxxxxxxxx",
        HostingProviderKind::Bitbucket => tr.hosting_tok_hint_bitbucket,
        HostingProviderKind::AzureDevOps => "Azure DevOps PAT...",
        HostingProviderKind::GiteaForgejo
        | HostingProviderKind::Codeberg
        | HostingProviderKind::SelfHostedGit => tr.hosting_tok_hint_generic,
    }
}
