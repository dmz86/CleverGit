use crate::app::CleverGitApp;
use crate::state::CloneUrlAuthChoice;
use crate::theme::palette::{on_accent, panel_border_color, to_color32};
use crate::worker::CloneJobOp;
use cg_core::HostingProviderKind;
use cg_providers::HostingIntegration;
use egui::{self, Align, CornerRadius, FontId, Layout, Pos2, RichText, Stroke};

impl CleverGitApp {
    pub(crate) fn render_clone_from_url_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let card_bg = to_color32(self.palette.bg_secondary);
        let border_col = panel_border_color(&self.palette);
        let muted_col = to_color32(self.palette.text_muted);

        egui::Frame::NONE
            .fill(card_bg)
            .stroke(Stroke::new(1.0, border_col))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(tr.clone_url_label).strong().size(12.5));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if !self.clone_wizard.clone_url_input.trim().is_empty() {
                                let is_ssh = HostingIntegration::is_ssh_url(
                                    &self.clone_wizard.clone_url_input,
                                );
                                let converted = HostingIntegration::convert_url_https_ssh(
                                    &self.clone_wizard.clone_url_input,
                                    !is_ssh,
                                );
                                let btn_lbl = if is_ssh {
                                    tr.clone_btn_to_https
                                } else {
                                    tr.clone_btn_to_ssh
                                };
                                if ui.small_button(btn_lbl).on_hover_text(&converted).clicked() {
                                    self.clone_wizard.clone_url_input = converted;
                                    self.clone_wizard.clone_url_auth_choice = if HostingIntegration::is_ssh_url(
                                        &self.clone_wizard.clone_url_input,
                                    ) {
                                        CloneUrlAuthChoice::Ssh
                                    } else {
                                        CloneUrlAuthChoice::AutoStoredOrOAuth
                                    };
                                }
                            }
                        });
                    });
                    ui.add_space(6.0);
                    let url_resp = ui.add(
                        egui::TextEdit::singleline(&mut self.clone_wizard.clone_url_input)
                            .hint_text(tr.clone_url_hint)
                            .desired_width(f32::INFINITY)
                            .font(FontId::monospace(12.5))
                            .margin(egui::Margin::symmetric(8, 6)),
                    );
                    if url_resp.changed() && !self.clone_wizard.clone_folder_custom_edited {
                        let repo_name = HostingIntegration::extract_repo_name_from_url(
                            &self.clone_wizard.clone_url_input,
                        );
                        if !repo_name.is_empty() {
                            self.clone_wizard.clone_folder_name = repo_name;
                        }
                    }
                });
            });

        ui.add_space(10.0);
        let url_trimmed = self.clone_wizard.clone_url_input.trim().to_string();
        if url_trimmed.is_empty() {
            egui::Frame::NONE
                .fill(card_bg)
                .stroke(Stroke::new(1.0, border_col))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(tr.clone_empty_url_hint)
                            .size(12.0)
                            .color(muted_col),
                    );
                });
        } else {
            self.render_clone_url_auth_card(ui, ctx, &url_trimmed);
        }
    }

    fn render_clone_url_auth_card(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        url_trimmed: &str,
    ) {
        let tr = self.config.i18n();
        let accent_col = to_color32(self.palette.accent);
        let muted_col = to_color32(self.palette.text_muted);

        let is_ssh = HostingIntegration::is_ssh_url(url_trimmed);
        let matched_acct =
            HostingIntegration::find_matching_account(url_trimmed, &self.config.hosting_accounts)
                .map(|(_, a)| a.clone());
        let detected_kind = HostingIntegration::detect_from_remote_url(url_trimmed).0;

        if is_ssh {
            egui::Frame::NONE
                .fill(accent_col.gamma_multiply(0.12))
                .stroke(Stroke::new(1.0, accent_col))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(tr.clone_ssh_detected)
                                .strong()
                                .color(accent_col),
                        );
                        ui.label(
                            RichText::new(format!("({})", detected_kind.label()))
                                .size(12.0)
                                .color(muted_col),
                        );
                    });
                });
            ui.add_space(8.0);
            self.render_clone_ssh_panel(ui, ctx, url_trimmed);
            return;
        }

        if let Some(acct) = matched_acct {
            self.render_clone_url_matched_account_card(ui, &acct);
        } else {
            self.render_clone_url_unmatched_card(ui, ctx, url_trimmed, detected_kind);
        }

        if self.clone_wizard.clone_url_auth_choice == CloneUrlAuthChoice::UsernamePassword {
            ui.add_space(8.0);
            self.render_clone_basic_auth_panel(ui);
        } else if self.clone_wizard.clone_url_auth_choice == CloneUrlAuthChoice::Ssh {
            ui.add_space(8.0);
            self.render_clone_ssh_panel(ui, ctx, url_trimmed);
        }
    }

    fn render_clone_url_matched_account_card(
        &mut self,
        ui: &mut egui::Ui,
        acct: &cg_core::HostingAccount,
    ) {
        let tr = self.config.i18n();
        let ok_col = to_color32(self.palette.wt_index_unmodified);
        let kind = acct.effective_kind();

        egui::Frame::NONE
            .fill(ok_col.gamma_multiply(0.11))
            .stroke(Stroke::new(1.0, ok_col))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        crate::icons::paint_hosting_provider_icon(
                            ui.painter(),
                            Pos2::new(ui.cursor().min.x + 8.0, ui.cursor().min.y + 9.0),
                            kind,
                            &self.palette,
                        );
                        ui.add_space(20.0);
                        let user_part = if acct.username.is_empty() {
                            String::new()
                        } else {
                            format!("@{} / ", acct.username)
                        };
                        ui.label(
                            RichText::new(format!(
                                "{}: {} - {} ({}{})",
                                tr.clone_provider_matched,
                                kind.label(),
                                tr.clone_stored_creds_found,
                                user_part,
                                acct.host_url
                            ))
                            .strong()
                            .color(ok_col),
                        );
                    });
                    ui.add_space(6.0);
                    let stored_lbl = if acct.username.is_empty() {
                        kind.label().to_string()
                    } else {
                        format!("@{}", acct.username)
                    };
                    self.render_clone_auth_choice_radios(
                        ui,
                        Some(format!("{} ({stored_lbl})", tr.clone_auth_use_stored)),
                    );
                });
            });
    }

    fn render_clone_url_unmatched_card(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        url_trimmed: &str,
        detected_kind: HostingProviderKind,
    ) {
        let tr = self.config.i18n();
        let card_bg = to_color32(self.palette.bg_secondary);
        let border_col = panel_border_color(&self.palette);
        let accent_col = to_color32(self.palette.accent);
        let warn_col = to_color32(self.palette.wt_index_modified);
        let muted_col = to_color32(self.palette.text_muted);
        let on_acc = on_accent(&self.palette);
        let is_known_oauth = detected_kind != HostingProviderKind::SelfHostedGit;

        egui::Frame::NONE
            .fill(if is_known_oauth {
                warn_col.gamma_multiply(0.11)
            } else {
                card_bg
            })
            .stroke(Stroke::new(
                1.0,
                if is_known_oauth { warn_col } else { border_col },
            ))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        crate::icons::paint_hosting_provider_icon(
                            ui.painter(),
                            Pos2::new(ui.cursor().min.x + 8.0, ui.cursor().min.y + 9.0),
                            detected_kind,
                            &self.palette,
                        );
                        ui.add_space(20.0);
                        if is_known_oauth {
                            ui.label(
                                RichText::new(format!(
                                    "{} ({})",
                                    tr.clone_known_host_no_creds,
                                    detected_kind.full_title()
                                ))
                                .strong()
                                .color(warn_col),
                            );
                        } else {
                            ui.label(RichText::new(tr.clone_custom_host_choose_auth).strong());
                        }
                    });
                    ui.add_space(6.0);
                    let oauth_lbl = is_known_oauth.then(|| {
                        format!("{} ({})", tr.clone_connect_oauth, detected_kind.label())
                    });
                    self.render_clone_auth_choice_radios(ui, oauth_lbl);

                    if is_known_oauth
                        && self.clone_wizard.clone_url_auth_choice
                            == CloneUrlAuthChoice::AutoStoredOrOAuth
                    {
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            let host_for_oauth = Self::extract_origin_host_url(url_trimmed)
                                .unwrap_or_else(|| detected_kind.default_host_url().to_string());
                            if ui
                                .add_enabled(
                                    !self.jobs.is_hosting_busy(),
                                    egui::Button::new(
                                        RichText::new(format!(
                                            "{} - {} ({host_for_oauth})",
                                            tr.clone_start_oauth_btn,
                                            detected_kind.label()
                                        ))
                                        .strong()
                                        .color(on_acc),
                                    )
                                    .fill(accent_col)
                                    .corner_radius(CornerRadius::same(6))
                                    .min_size(egui::vec2(0.0, 28.0)),
                                )
                                .clicked()
                            {
                                self.hosting_ui.hosting_wizard_kind = detected_kind;
                                self.hosting_ui.hosting_wizard_host_url = host_for_oauth.clone();
                                self.spawn_hosting_oauth_flow(ctx, detected_kind, host_for_oauth);
                            }
                            ui.label(
                                RichText::new(tr.clone_oauth_auto_hint)
                                    .size(11.5)
                                    .color(muted_col),
                            );
                        });
                    }
                });
            });
    }

    fn render_clone_auth_choice_radios(
        &mut self,
        ui: &mut egui::Ui,
        auto_label: Option<String>,
    ) {
        let tr = self.config.i18n();
        ui.horizontal_wrapped(|ui| {
            if let Some(lbl) = auto_label {
                ui.radio_value(
                    &mut self.clone_wizard.clone_url_auth_choice,
                    CloneUrlAuthChoice::AutoStoredOrOAuth,
                    lbl,
                );
            }
            ui.radio_value(
                &mut self.clone_wizard.clone_url_auth_choice,
                CloneUrlAuthChoice::UsernamePassword,
                tr.clone_auth_user_pass,
            );
            ui.radio_value(
                &mut self.clone_wizard.clone_url_auth_choice,
                CloneUrlAuthChoice::Ssh,
                tr.clone_auth_ssh,
            );
            ui.radio_value(
                &mut self.clone_wizard.clone_url_auth_choice,
                CloneUrlAuthChoice::Anonymous,
                tr.clone_auth_anon,
            );
        });
    }

    pub(crate) fn render_clone_ssh_panel(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        target_url_or_host: &str,
    ) {
        let tr = self.config.i18n();
        let muted_col = to_color32(self.palette.text_muted);
        let ok_col = to_color32(self.palette.wt_index_unmodified);
        let del_col = to_color32(self.palette.diff_del_fg);
        let accent_col = to_color32(self.palette.accent);
        let sub_card_bg = to_color32(self.palette.bg_secondary);
        let sub_border = panel_border_color(&self.palette);

        egui::Frame::NONE
            .fill(sub_card_bg)
            .stroke(Stroke::new(1.0, sub_border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(tr.clone_ssh_title)
                                .strong()
                                .size(12.5)
                                .color(accent_col),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add_enabled(
                                    !self.jobs.is_clone_busy(),
                                    egui::Button::new(tr.clone_ssh_rescan_btn).small(),
                                )
                                .clicked()
                            {
                                self.jobs.dispatch_clone_op(
                                    ctx,
                                    CloneJobOp::DiscoverSshKeys,
                                    tr.clone_ssh_rescan_btn,
                                );
                            }
                            if ui.small_button(tr.ssh_mgr_title).clicked() {
                                self.open_ssh_keys_modal(ctx);
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tr.clone_ssh_key_label).strong().size(12.0));
                        let selected_label = self
                            .clone_wizard
                            .clone_ssh_selected_key
                            .as_ref()
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|| tr.clone_ssh_default_agent.to_string());
                        egui::ComboBox::from_id_salt("clone_ssh_key_combo")
                            .selected_text(selected_label)
                            .width(300.0)
                            .show_ui(ui, |ui| {
                                if ui
                                    .selectable_label(
                                        self.clone_wizard.clone_ssh_selected_key.is_none(),
                                        tr.clone_ssh_default_agent,
                                    )
                                    .clicked()
                                {
                                    self.clone_wizard.clone_ssh_selected_key = None;
                                }
                                for key_path in self.clone_wizard.clone_ssh_keys.clone() {
                                    let is_sel = self.clone_wizard.clone_ssh_selected_key.as_ref()
                                        == Some(&key_path);
                                    let disp = key_path.display().to_string();
                                    if ui.selectable_label(is_sel, disp).clicked() {
                                        self.clone_wizard.clone_ssh_selected_key = Some(key_path);
                                    }
                                }
                            });
                        if ui.button(tr.clone_ssh_browse_key).clicked() {
                            self.spawn_pick_clone_ssh_key(ctx);
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(
                            &mut self.clone_wizard.clone_ssh_accept_new_host_key,
                            tr.clone_ssh_accept_new_chk,
                        );
                        if ui
                            .add_enabled(
                                !self.jobs.is_clone_busy()
                                    && !target_url_or_host.trim().is_empty(),
                                egui::Button::new(
                                    RichText::new(tr.clone_ssh_test_btn).strong(),
                                ),
                            )
                            .clicked()
                        {
                            self.spawn_clone_test_ssh(ctx, target_url_or_host);
                        }
                    });
                    if !self.clone_wizard.clone_ssh_status_msg.is_empty() {
                        ui.add_space(4.0);
                        let is_err = self.clone_wizard.clone_ssh_status_msg.starts_with('\u{2716}')
                            || self.clone_wizard.clone_ssh_status_msg.contains("failed");
                        ui.label(
                            RichText::new(&self.clone_wizard.clone_ssh_status_msg)
                                .size(11.5)
                                .color(if is_err { del_col } else { ok_col }),
                        );
                    } else if self.clone_wizard.clone_ssh_keys.is_empty() {
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(tr.clone_ssh_no_keys_hint)
                                .size(11.0)
                                .color(muted_col),
                        );
                    }
                });
            });
    }

    pub(crate) fn render_clone_basic_auth_panel(&mut self, ui: &mut egui::Ui) {
        let tr = self.config.i18n();
        let accent_col = to_color32(self.palette.accent);
        let sub_card_bg = to_color32(self.palette.bg_secondary);
        let sub_border = panel_border_color(&self.palette);

        egui::Frame::NONE
            .fill(sub_card_bg)
            .stroke(Stroke::new(1.0, sub_border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(tr.clone_basic_title)
                            .strong()
                            .size(12.5)
                            .color(accent_col),
                    );
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tr.clone_basic_user_label).strong().size(12.0));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.clone_wizard.clone_basic_username)
                                .hint_text(tr.clone_basic_user_label)
                                .desired_width(175.0)
                                .margin(egui::Margin::symmetric(8, 5)),
                        );
                        ui.separator();
                        ui.label(RichText::new(tr.clone_basic_pass_label).strong().size(12.0));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.clone_wizard.clone_basic_password)
                                .password(!self.clone_wizard.clone_basic_show_password)
                                .hint_text(tr.clone_basic_pass_label)
                                .desired_width(210.0)
                                .margin(egui::Margin::symmetric(8, 5)),
                        );
                        if ui
                            .small_button(if self.clone_wizard.clone_basic_show_password {
                                tr.clone_btn_hide
                            } else {
                                tr.clone_btn_show
                            })
                            .clicked()
                        {
                            self.clone_wizard.clone_basic_show_password =
                                !self.clone_wizard.clone_basic_show_password;
                        }
                    });
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut self.clone_wizard.clone_basic_save_account,
                        tr.clone_basic_save_chk,
                    );
                });
            });
    }
}
