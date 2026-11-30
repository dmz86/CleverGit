use crate::app::CleverGitApp;
use crate::icons::{UtilityIconKind, paint_hosting_provider_icon, paint_utility_icon};
use crate::theme::fonts::{measure_text_width, truncate_text_to_width};
use crate::theme::palette::{hover_row_bg, panel_border_color, subtle_pill_bg, to_color32};
use cg_core::{HostingAccount, HostingProviderKind, I18n};
use egui::{
    self, Align, Align2, CornerRadius, FontFamily, FontId, Layout, Pos2, RichText, Sense, Stroke,
    StrokeKind, Vec2,
};

#[derive(Default)]
struct AccountCardEvents {
    remove_idx: Option<usize>,
    edit_idx: Option<usize>,
    verify_action: Option<(usize, HostingAccount)>,
    relogin_idx: Option<usize>,
}

impl CleverGitApp {
    pub(crate) fn render_pref_hosting_providers(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
    ) {
        let tr = self.config.i18n();
        let accent_col = to_color32(self.palette.accent);
        let muted_col = to_color32(self.palette.text_muted);

        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(ui.available_width());
                    let title_w = measure_text_width(
                        ui,
                        FontId::new(14.0, FontFamily::Proportional),
                        tr.prefs_page_hosting,
                    );
                    let add_label = tr.hosting_add_provider_btn;
                    let btn_w = measure_text_width(
                        ui,
                        FontId::new(12.0, FontFamily::Proportional),
                        add_label,
                    ) + 20.0;
                    if ui.available_width() >= title_w + btn_w + 32.0 {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(tr.prefs_page_hosting).strong().size(14.0));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .button(RichText::new(add_label).strong().color(accent_col))
                                    .clicked()
                                {
                                    self.open_hosting_wizard_new(None);
                                }
                            });
                        });
                    } else {
                        ui.label(RichText::new(tr.prefs_page_hosting).strong().size(14.0));
                        ui.add_space(4.0);
                        if ui
                            .button(RichText::new(add_label).strong().color(accent_col))
                            .clicked()
                        {
                            self.open_hosting_wizard_new(None);
                        }
                    }
                    ui.add_space(2.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(
                                "GitHub, GitLab, Bitbucket, Azure DevOps, Gitea / Forgejo, Codeberg",
                            )
                            .size(11.5)
                            .color(muted_col),
                        );
                        if ui.small_button(tr.ssh_mgr_menu_item).clicked() {
                            self.open_ssh_keys_modal(ctx);
                        }
                    });
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);
                    self.render_hosting_provider_pills(ui, tr);
                    if self.hosting_ui.hosting_wizard_open {
                        ui.add_space(10.0);
                        self.render_hosting_wizard_card(ui, ctx);
                    }
                    ui.add_space(10.0);
                    self.render_hosting_accounts_list(ui, ctx, tr);
                });
            });
    }

    fn render_hosting_provider_pills(&mut self, ui: &mut egui::Ui, tr: &'static I18n) {
        let muted_col = to_color32(self.palette.text_muted);
        let accent_col = to_color32(self.palette.accent);
        let border_col = panel_border_color(&self.palette);
        let hover_bg = hover_row_bg(&self.palette);
        let card_bg = subtle_pill_bg(&self.palette);
        let text_col = to_color32(self.palette.text_primary);

        ui.label(
            RichText::new(tr.hosting_start_wizard_lbl)
                .size(11.5)
                .color(muted_col),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for &kind in HostingProviderKind::all() {
                let is_wiz_sel =
                    self.hosting_ui.hosting_wizard_open && self.hosting_ui.hosting_wizard_kind == kind;
                let pill_w = if matches!(
                    kind,
                    HostingProviderKind::SelfHostedGit | HostingProviderKind::GiteaForgejo
                ) {
                    146.0
                } else {
                    116.0
                };
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(pill_w, 28.0), Sense::click());
                let bg = if is_wiz_sel {
                    accent_col.gamma_multiply(0.24)
                } else if resp.hovered() {
                    hover_bg
                } else {
                    card_bg
                };
                ui.painter().rect(
                    rect,
                    CornerRadius::same(4),
                    bg,
                    Stroke::new(1.0, if is_wiz_sel { accent_col } else { border_col }),
                    StrokeKind::Inside,
                );
                paint_hosting_provider_icon(
                    ui.painter(),
                    Pos2::new(rect.left() + 13.0, rect.center().y),
                    kind,
                    &self.palette,
                );
                ui.painter().text(
                    Pos2::new(rect.left() + 26.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    kind.label(),
                    FontId::new(11.5, FontFamily::Proportional),
                    text_col,
                );
                if resp
                    .on_hover_text(format!("{}\n{}", kind.full_title(), tr.hosting_start_wizard_lbl))
                    .clicked()
                {
                    self.open_hosting_wizard_new(Some(kind));
                }
            }
        });
    }

    fn render_hosting_accounts_list(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let card_bg = to_color32(self.palette.bg_secondary);
        let border_col = panel_border_color(&self.palette);
        let muted_col = to_color32(self.palette.text_muted);

        if self.config.hosting_accounts.is_empty() {
            egui::Frame::NONE
                .fill(card_bg)
                .stroke(Stroke::new(1.0, border_col))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(14, 12))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(tr.hosting_no_accounts_title)
                                .strong()
                                .size(12.5),
                        );
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(tr.hosting_no_accounts_desc)
                                .size(11.5)
                                .color(muted_col),
                        );
                    });
                });
            return;
        }

        let mut events = AccountCardEvents::default();
        let hosting_busy = self.jobs.is_hosting_busy();

        if hosting_busy {
            let accent_col = to_color32(self.palette.accent);
            let active_lbl = self
                .jobs
                .active_summary()
                .unwrap_or_else(|| tr.hosting_wiz_verifying.to_string());
            let mut cancel_clicked = false;
            egui::Frame::NONE
                .fill(accent_col.gamma_multiply(0.10))
                .stroke(Stroke::new(1.0, accent_col.gamma_multiply(0.55)))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(egui::Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new(active_lbl).size(11.5).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button(tr.clone_btn_cancel).clicked() {
                                cancel_clicked = true;
                            }
                        });
                    });
                });
            ui.add_space(6.0);
            if cancel_clicked {
                self.cancel_hosting_job();
                return;
            }
        }

        for (idx, acct) in self.config.hosting_accounts.iter().enumerate() {
            self.render_hosting_account_card(ui, idx, acct, hosting_busy, tr, &mut events);
            ui.add_space(6.0);
        }

        if let Some(idx) = events.remove_idx {
            let removed = self.config.hosting_accounts.remove(idx);
            self.report_engine_ok(format!(
                "{}: {} ({})",
                tr.hosting_btn_remove, removed.provider_name, removed.host_url
            ));
            self.sync_layout_to_config();
            self.config_saver
                .delete_secret_and_save_async(removed, self.config.clone());
        }
        if let Some(idx) = events.edit_idx {
            self.open_hosting_wizard_edit(idx);
        }
        if let Some((idx, acct)) = events.verify_action {
            self.spawn_hosting_verify(ctx, Some(idx), acct);
        }
        if let Some(idx) = events.relogin_idx {
            self.spawn_hosting_oauth_relogin(ctx, idx);
        }
    }

    fn render_hosting_account_card(
        &self,
        ui: &mut egui::Ui,
        idx: usize,
        acct: &HostingAccount,
        hosting_busy: bool,
        tr: &'static I18n,
        events: &mut AccountCardEvents,
    ) {
        let card_bg = subtle_pill_bg(&self.palette);
        let border_col = panel_border_color(&self.palette);
        let accent_col = to_color32(self.palette.accent);
        let ok_col = to_color32(self.palette.wt_index_unmodified);
        let warn_col = to_color32(self.palette.wt_index_modified);
        let del_col = to_color32(self.palette.diff_del_fg);
        let muted_col = to_color32(self.palette.text_muted);
        let kind = acct.effective_kind();
        let can_oauth = kind.supports_oauth_sso();

        egui::Frame::NONE
            .fill(card_bg)
            .stroke(Stroke::new(1.0, border_col))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                let card_inner_w = ui.available_width();
                ui.set_min_width(card_inner_w);
                let (single_row_ok, url_budget) =
                    measure_account_card_row_budget(ui, card_inner_w, acct, can_oauth, tr);
                let url_font = FontId::new(11.5, FontFamily::Monospace);
                let url_display = truncate_text_to_width(ui, &acct.host_url, &url_font, url_budget);

                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        let (ic_rect, _) =
                            ui.allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
                        paint_hosting_provider_icon(
                            ui.painter(),
                            ic_rect.center(),
                            kind,
                            &self.palette,
                        );
                        ui.label(RichText::new(&acct.provider_name).strong().size(13.0));
                        ui.label(
                            RichText::new(url_display)
                                .monospace()
                                .size(11.5)
                                .color(accent_col),
                        )
                        .on_hover_text(&acct.host_url);
                        paint_account_verified_badge(ui, acct.verified, tr, ok_col, warn_col, card_bg);
                        if single_row_ok {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                paint_account_card_actions(
                                    ui,
                                    idx,
                                    acct,
                                    can_oauth,
                                    hosting_busy,
                                    tr,
                                    [accent_col, warn_col, del_col],
                                    events,
                                    true,
                                );
                            });
                        }
                    });
                    ui.add_space(5.0);
                    paint_account_card_meta_row(ui, acct, tr, muted_col, warn_col);
                    if !single_row_ok {
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.add_space(22.0);
                            paint_account_card_actions(
                                ui,
                                idx,
                                acct,
                                can_oauth,
                                hosting_busy,
                                tr,
                                [accent_col, warn_col, del_col],
                                events,
                                false,
                            );
                        });
                    }
                });
            });
    }
}

fn measure_account_card_row_budget(
    ui: &egui::Ui,
    card_inner_w: f32,
    acct: &HostingAccount,
    can_oauth: bool,
    tr: &'static I18n,
) -> (bool, f32) {
    let title_font = FontId::new(13.0, FontFamily::Proportional);
    let badge_font = FontId::new(11.0, FontFamily::Proportional);
    let btn_font = FontId::new(11.5, FontFamily::Proportional);
    let badge_text = if acct.verified {
        tr.hosting_badge_verified
    } else {
        tr.hosting_badge_unverified
    };
    let badge_w =
        measure_text_width(ui, badge_font, badge_text) + if acct.verified { 18.0 } else { 0.0 };
    let provider_w = measure_text_width(ui, title_font, &acct.provider_name);
    let relogin_w = if can_oauth {
        measure_text_width(ui, btn_font.clone(), tr.hosting_btn_relogin_oauth) + 22.0
    } else {
        0.0
    };
    let actions_w = measure_text_width(ui, btn_font.clone(), tr.hosting_btn_remove)
        + 16.0
        + measure_text_width(ui, btn_font.clone(), tr.hosting_btn_edit_token)
        + 16.0
        + measure_text_width(ui, btn_font, tr.hosting_btn_verify_api)
        + 16.0
        + relogin_w
        + 22.0;
    let left_fixed_w = 18.0 + 6.0 + provider_w + 8.0 + badge_w + 20.0;
    let remaining_url_w = card_inner_w - left_fixed_w - actions_w;
    let single_row_ok = card_inner_w >= 580.0 && remaining_url_w >= 110.0;
    let url_budget = if single_row_ok {
        remaining_url_w
    } else {
        (card_inner_w - left_fixed_w).max(60.0)
    };
    (single_row_ok, url_budget)
}

fn paint_account_verified_badge(
    ui: &mut egui::Ui,
    verified: bool,
    tr: &'static I18n,
    ok_col: egui::Color32,
    warn_col: egui::Color32,
    card_bg: egui::Color32,
) {
    if verified {
        let (ck_r, _) = ui.allocate_exact_size(Vec2::new(12.0, 12.0), Sense::hover());
        paint_utility_icon(
            ui.painter(),
            ck_r.center(),
            12.0,
            UtilityIconKind::Check,
            ok_col,
            card_bg,
        );
        ui.label(
            RichText::new(tr.hosting_badge_verified)
                .strong()
                .size(11.0)
                .color(ok_col),
        );
    } else {
        ui.label(
            RichText::new(tr.hosting_badge_unverified)
                .size(11.0)
                .color(warn_col),
        );
    }
}

fn paint_account_card_meta_row(
    ui: &mut egui::Ui,
    acct: &HostingAccount,
    tr: &'static I18n,
    muted_col: egui::Color32,
    warn_col: egui::Color32,
) {
    ui.horizontal_wrapped(|ui| {
        ui.add_space(22.0);
        if !acct.username.trim().is_empty() {
            ui.label(RichText::new(format!("@{}", acct.username)).strong().size(11.5));
            ui.label(RichText::new("•").color(muted_col));
        }
        ui.label(
            RichText::new(format!("{} {}", tr.hosting_token_label, acct.masked_token()))
                .monospace()
                .size(11.0)
                .color(muted_col),
        );
        if !acct.last_status.is_empty() {
            ui.label(RichText::new("•").color(muted_col));
            let is_401 = acct.last_status.contains("401 Unauthorized")
                || acct.last_status.contains("HTTP 401")
                || acct.last_status.contains("token expired");
            let (shown_status, status_col) = if is_401 {
                (tr.hosting_status_session_expired, warn_col)
            } else {
                (acct.last_status.as_str(), muted_col)
            };
            ui.label(RichText::new(shown_status).size(11.0).color(status_col))
                .on_hover_text(&acct.last_status);
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn paint_account_card_actions(
    ui: &mut egui::Ui,
    idx: usize,
    acct: &HostingAccount,
    can_oauth: bool,
    hosting_busy: bool,
    tr: &'static I18n,
    colors: [egui::Color32; 3],
    events: &mut AccountCardEvents,
    rtl: bool,
) {
    let [accent_col, warn_col, del_col] = colors;
    let relogin_col = if acct.verified { accent_col } else { warn_col };
    let make_relogin_btn = || {
        let mut btn = egui::Button::new(
            RichText::new(tr.hosting_btn_relogin_oauth)
                .strong()
                .color(relogin_col),
        )
        .small();
        if !acct.verified {
            btn = btn
                .fill(warn_col.gamma_multiply(0.16))
                .stroke(Stroke::new(1.0, warn_col));
        }
        btn
    };
    if rtl {
        if ui
            .small_button(RichText::new(tr.hosting_btn_remove).color(del_col))
            .clicked()
        {
            events.remove_idx = Some(idx);
        }
        if ui.small_button(tr.hosting_btn_edit_token).clicked() {
            events.edit_idx = Some(idx);
        }
        if ui
            .add_enabled(!hosting_busy, egui::Button::new(tr.hosting_btn_verify_api).small())
            .clicked()
        {
            events.verify_action = Some((idx, acct.clone()));
        }
        if can_oauth && ui.add_enabled(!hosting_busy, make_relogin_btn()).clicked() {
            events.relogin_idx = Some(idx);
        }
    } else {
        if can_oauth && ui.add_enabled(!hosting_busy, make_relogin_btn()).clicked() {
            events.relogin_idx = Some(idx);
        }
        if ui
            .add_enabled(!hosting_busy, egui::Button::new(tr.hosting_btn_verify_api).small())
            .clicked()
        {
            events.verify_action = Some((idx, acct.clone()));
        }
        if ui.small_button(tr.hosting_btn_edit_token).clicked() {
            events.edit_idx = Some(idx);
        }
        if ui
            .small_button(RichText::new(tr.hosting_btn_remove).color(del_col))
            .clicked()
        {
            events.remove_idx = Some(idx);
        }
    }
}
