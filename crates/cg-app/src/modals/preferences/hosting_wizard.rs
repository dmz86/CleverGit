use crate::app::CleverGitApp;
use crate::icons::{UtilityIconKind, paint_hosting_provider_icon, paint_utility_icon};
use crate::theme::palette::to_color32;
use cg_core::{HostingAccount, HostingProviderKind, I18n};
use cg_providers::HostingIntegration;
use egui::{self, Align, Layout, RichText, Sense, Stroke, Vec2};

impl CleverGitApp {
    pub(crate) fn render_hosting_wizard_card(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
    ) {
        let tr = self.config.i18n();
        let accent_col = to_color32(self.palette.accent);
        let muted_col = to_color32(self.palette.text_muted);
        let ok_col = to_color32(self.palette.wt_index_unmodified);
        let bg_col = to_color32(self.palette.bg_primary);

        egui::Frame::group(ui.style())
            .stroke(Stroke::new(1.5, accent_col))
            .inner_margin(egui::Margin::symmetric(16, 14))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (ic_rect, _) =
                            ui.allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
                        paint_hosting_provider_icon(
                            ui.painter(),
                            ic_rect.center(),
                            self.hosting_ui.hosting_wizard_kind,
                            &self.palette,
                        );
                        let wiz_title = format!(
                            "{} — {}",
                            tr.hosting_configure_wizard,
                            self.hosting_ui.hosting_wizard_kind.label()
                        );
                        ui.label(
                            RichText::new(wiz_title)
                                .strong()
                                .size(14.0)
                                .color(accent_col),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button(tr.hosting_wiz_close).clicked() {
                                self.hosting_ui.hosting_wizard_open = false;
                            }
                        });
                    });

                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        for (step_num, step_title) in [
                            (1u8, tr.hosting_wiz_step1),
                            (2u8, tr.hosting_wiz_step2),
                            (3u8, tr.hosting_wiz_step3),
                        ] {
                            let active = self.hosting_ui.hosting_wizard_step == step_num;
                            let done = self.hosting_ui.hosting_wizard_step > step_num;
                            if done {
                                let (ck_r, _) =
                                    ui.allocate_exact_size(Vec2::new(12.0, 12.0), Sense::hover());
                                paint_utility_icon(
                                    ui.painter(),
                                    ck_r.center(),
                                    12.0,
                                    UtilityIconKind::Check,
                                    ok_col,
                                    bg_col,
                                );
                            }
                            if ui
                                .selectable_label(
                                    active,
                                    RichText::new(step_title).strong().size(12.0),
                                )
                                .clicked()
                            {
                                self.hosting_ui.hosting_wizard_step = step_num;
                            }
                            if step_num < 3 {
                                ui.label(RichText::new(">").color(muted_col));
                            }
                        }
                    });

                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(8.0);
                    match self.hosting_ui.hosting_wizard_step {
                        1 => self.render_hosting_wizard_step1(ui, ctx, tr),
                        2 => self.render_hosting_wizard_step2(ui, ctx),
                        _ => self.render_hosting_wizard_step3(ui, ctx, tr),
                    }
                });
            });
    }

    fn render_hosting_wizard_step1(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let accent_col = to_color32(self.palette.accent);
        let muted_col = to_color32(self.palette.text_muted);

        ui.label(RichText::new(tr.hosting_wiz_step1).strong().size(12.5));
        ui.add_space(4.0);
        if ui.small_button(tr.hosting_wiz_detect_remote).clicked()
            && let Some(rem) = self.snapshot.remotes.first()
        {
            let (k, _) = HostingIntegration::detect_from_remote_url(&rem.fetch_url);
            let h = HostingIntegration::detect_host_url_from_remote(&rem.fetch_url)
                .unwrap_or_else(|| k.default_host_url().to_string());
            self.hosting_ui.hosting_wizard_kind = k;
            self.hosting_ui.hosting_wizard_host_url = h;
            self.modals.status_toast = format!(
                "{} ({}) — '{}'",
                k.label(),
                self.hosting_ui.hosting_wizard_host_url,
                rem.name
            );
        }
        ui.add_space(6.0);

        for &kind in HostingProviderKind::all() {
            let is_sel = self.hosting_ui.hosting_wizard_kind == kind;
            ui.horizontal(|ui| {
                let (ic_r, _) = ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::hover());
                paint_hosting_provider_icon(ui.painter(), ic_r.center(), kind, &self.palette);
                if ui
                    .radio(is_sel, RichText::new(kind.full_title()).strong().size(12.0))
                    .clicked()
                {
                    self.hosting_ui.hosting_wizard_kind = kind;
                    self.hosting_ui.hosting_wizard_host_url = kind.default_host_url().to_string();
                    self.hosting_ui.hosting_wizard_verified = false;
                }
            });
            ui.add_space(2.0);
        }

        ui.add_space(8.0);
        egui::Grid::new("hosting_wiz_step1_grid")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                ui.label(tr.hosting_wiz_server_url);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.hosting_ui.hosting_wizard_host_url)
                            .desired_width(280.0),
                    );
                    if ui.small_button(tr.hosting_wiz_reset_btn).clicked() {
                        self.hosting_ui.hosting_wizard_host_url = self
                            .hosting_ui
                            .hosting_wizard_kind
                            .default_host_url()
                            .to_string();
                    }
                });
                ui.end_row();
                ui.label(tr.hosting_wiz_api_endpoint);
                let api_preview = self
                    .hosting_ui
                    .hosting_wizard_kind
                    .default_api_url(&self.hosting_ui.hosting_wizard_host_url);
                ui.label(
                    RichText::new(api_preview)
                        .monospace()
                        .size(11.5)
                        .color(muted_col),
                );
                ui.end_row();
                ui.label(tr.hosting_wiz_username_opt);
                ui.add(
                    egui::TextEdit::singleline(&mut self.hosting_ui.hosting_wizard_username)
                        .desired_width(280.0),
                );
                ui.end_row();
            });

        ui.add_space(6.0);
        ui.checkbox(
            &mut self.hosting_ui.hosting_wizard_use_https,
            tr.hosting_wiz_use_https,
        );
        ui.add_space(10.0);
        let ok_col = to_color32(self.palette.wt_index_unmodified);
        let hosting_busy = self.jobs.is_hosting_busy();
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr.clone_btn_cancel).clicked() {
                self.hosting_ui.hosting_wizard_open = false;
            }
            if self.hosting_ui.hosting_wizard_kind.supports_oauth_sso() {
                let kind = self.hosting_ui.hosting_wizard_kind;
                if ui
                    .add_enabled(
                        !hosting_busy,
                        egui::Button::new(
                            RichText::new(format!("{} ({})", tr.hosting_wiz_oauth_start, kind.label()))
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
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button(
                        RichText::new(tr.hosting_wiz_next_step2)
                            .strong()
                            .color(accent_col),
                    )
                    .clicked()
                {
                    self.hosting_ui.hosting_wizard_step = 2;
                }
            });
        });
    }

    fn render_hosting_wizard_step3(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let ok_col = to_color32(self.palette.wt_index_unmodified);
        let warn_col = to_color32(self.palette.wt_index_modified);
        let muted_col = to_color32(self.palette.text_muted);

        let kind = self.hosting_ui.hosting_wizard_kind;
        let existing_id = self
            .hosting_ui
            .hosting_wizard_edit_idx
            .and_then(|i| self.config.hosting_accounts.get(i))
            .map(|a| a.account_id.clone())
            .unwrap_or_default();
        let mut draft = HostingAccount {
            account_id: existing_id,
            kind,
            provider_name: kind.label().to_string(),
            host_url: self.hosting_ui.hosting_wizard_host_url.trim().to_string(),
            username: self.hosting_ui.hosting_wizard_username.trim().to_string(),
            token: self.hosting_ui.hosting_wizard_token.trim().to_string(),
            refresh_token: self.hosting_ui.hosting_wizard_refresh_token.clone(),
            expires_at: self.hosting_ui.hosting_wizard_expires_at,
            verified: self.hosting_ui.hosting_wizard_verified,
            last_status: self.hosting_ui.hosting_wizard_status_msg.clone(),
            use_for_git_https: self.hosting_ui.hosting_wizard_use_https,
        };
        draft.ensure_account_id();

        ui.label(RichText::new(tr.hosting_wiz_step3).strong().size(12.5));
        ui.add_space(6.0);
        egui::Grid::new("hosting_wiz_step3_summary")
            .num_columns(2)
            .spacing([14.0, 6.0])
            .show(ui, |ui| {
                ui.label(tr.clone_provider_label);
                ui.label(RichText::new(kind.full_title()).strong());
                ui.end_row();
                ui.label(tr.hosting_wiz_server_url);
                ui.label(RichText::new(&draft.host_url).monospace());
                ui.end_row();
                ui.label(tr.hosting_wiz_api_endpoint);
                ui.label(
                    RichText::new(kind.default_api_url(&draft.host_url))
                        .monospace()
                        .color(muted_col),
                );
                ui.end_row();
                ui.label(tr.hosting_token_label);
                ui.label(RichText::new(draft.masked_token()).monospace());
                ui.end_row();
                ui.label(tr.clone_basic_user_label);
                let user_lbl = if draft.username.is_empty() {
                    "-"
                } else {
                    &draft.username
                };
                ui.label(RichText::new(user_lbl).strong());
                ui.end_row();
            });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let hosting_busy = self.jobs.is_hosting_busy();
            if ui
                .add_enabled(
                    !hosting_busy && !draft.token.trim().is_empty(),
                    egui::Button::new(
                        RichText::new(if hosting_busy {
                            tr.hosting_wiz_verifying
                        } else {
                            tr.hosting_wiz_verify_now
                        })
                        .strong(),
                    ),
                )
                .clicked()
            {
                self.spawn_hosting_verify(ctx, None, draft.clone());
            }
            if hosting_busy {
                ui.spinner();
            }
        });

        if !self.hosting_ui.hosting_wizard_status_msg.is_empty() {
            ui.add_space(6.0);
            let status_col = if self.hosting_ui.hosting_wizard_verified {
                ok_col
            } else {
                warn_col
            };
            ui.label(
                RichText::new(&self.hosting_ui.hosting_wizard_status_msg)
                    .strong()
                    .size(12.0)
                    .color(status_col),
            );
        }

        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui.button(tr.hosting_wiz_back_step2).clicked() {
                self.hosting_ui.hosting_wizard_step = 2;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !draft.token.trim().is_empty(),
                        egui::Button::new(
                            RichText::new(tr.hosting_wiz_save_account)
                                .strong()
                                .color(ok_col),
                        ),
                    )
                    .clicked()
                {
                    if let Some(idx) = self.hosting_ui.hosting_wizard_edit_idx {
                        if let Some(slot) = self.config.hosting_accounts.get_mut(idx) {
                            *slot = draft.clone();
                        }
                    } else {
                        self.config.hosting_accounts.push(draft.clone());
                    }
                    self.save_config_async();
                    self.hosting_ui.hosting_wizard_open = false;
                    self.modals.status_toast =
                        format!("{} ({})", draft.provider_name, draft.host_url);
                    self.modals.toast_is_error = false;
                }
            });
        });
    }
}
