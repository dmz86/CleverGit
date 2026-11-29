use crate::app::CleverGitApp;
use crate::icons::{UtilityIconKind, paint_hosting_provider_icon, paint_utility_icon};
use crate::theme::fonts::{measure_text_width, truncate_text_to_width};
use crate::theme::palette::{hover_row_bg, panel_border_color, subtle_pill_bg, to_color32};
use cg_core::{HostingAccount, HostingProviderKind, I18n};
use egui::{
    self, Align, Align2, CornerRadius, FontFamily, FontId, Layout, Pos2, RichText, Sense, Stroke,
    StrokeKind, Vec2,
};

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
                    ui.label(
                        RichText::new(
                            "GitHub, GitLab, Bitbucket, Azure DevOps, Gitea / Forgejo, Codeberg",
                        )
                        .size(11.5)
                        .color(muted_col),
                    );
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);
                    self.render_hosting_provider_pills(ui, tr);
                    ui.add_space(10.0);
                    self.render_hosting_accounts_list(ui, ctx, tr);
                });
            });

        if self.hosting_ui.hosting_wizard_open {
            ui.add_space(12.0);
            self.render_hosting_wizard_card(ui, ctx);
        }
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

        let mut remove_idx: Option<usize> = None;
        let mut edit_idx: Option<usize> = None;
        let mut verify_action: Option<(usize, HostingAccount)> = None;
        let hosting_busy = self.jobs.is_hosting_busy();

        for (idx, acct) in self.config.hosting_accounts.iter().enumerate() {
            self.render_hosting_account_card(
                ui,
                idx,
                acct,
                hosting_busy,
                tr,
                &mut remove_idx,
                &mut edit_idx,
                &mut verify_action,
            );
            ui.add_space(6.0);
        }

        if let Some(idx) = remove_idx {
            let removed = self.config.hosting_accounts.remove(idx);
            self.report_engine_ok(format!(
                "{}: {} ({})",
                tr.hosting_btn_remove, removed.provider_name, removed.host_url
            ));
            self.config_saver
                .delete_secret_and_save_async(removed, self.config.clone());
        }
        if let Some(idx) = edit_idx {
            self.open_hosting_wizard_edit(idx);
        }
        if let Some((idx, acct)) = verify_action {
            self.spawn_hosting_verify(ctx, Some(idx), acct);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_hosting_account_card(
        &self,
        ui: &mut egui::Ui,
        idx: usize,
        acct: &HostingAccount,
        hosting_busy: bool,
        tr: &'static I18n,
        remove_idx: &mut Option<usize>,
        edit_idx: &mut Option<usize>,
        verify_action: &mut Option<(usize, HostingAccount)>,
    ) {
        let card_bg = subtle_pill_bg(&self.palette);
        let border_col = panel_border_color(&self.palette);
        let accent_col = to_color32(self.palette.accent);
        let ok_col = to_color32(self.palette.wt_index_unmodified);
        let warn_col = to_color32(self.palette.wt_index_modified);
        let del_col = to_color32(self.palette.diff_del_fg);
        let muted_col = to_color32(self.palette.text_muted);
        let kind = acct.effective_kind();

        egui::Frame::NONE
            .fill(card_bg)
            .stroke(Stroke::new(1.0, border_col))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                let card_inner_w = ui.available_width();
                ui.set_min_width(card_inner_w);

                let title_font = FontId::new(13.0, FontFamily::Proportional);
                let url_font = FontId::new(11.5, FontFamily::Monospace);
                let badge_font = FontId::new(11.0, FontFamily::Proportional);
                let btn_font = FontId::new(11.5, FontFamily::Proportional);

                let badge_text = if acct.verified {
                    tr.hosting_badge_verified
                } else {
                    tr.hosting_badge_unverified
                };
                let badge_w = measure_text_width(ui, badge_font, badge_text)
                    + if acct.verified { 18.0 } else { 0.0 };
                let provider_w = measure_text_width(ui, title_font, &acct.provider_name);
                let actions_w = measure_text_width(ui, btn_font.clone(), tr.hosting_btn_remove) + 16.0
                    + measure_text_width(ui, btn_font.clone(), tr.hosting_btn_edit_token) + 16.0
                    + measure_text_width(ui, btn_font, tr.hosting_btn_verify_api) + 16.0
                    + 18.0;
                let left_fixed_w = 18.0 + 6.0 + provider_w + 8.0 + badge_w + 20.0;
                let remaining_url_w = card_inner_w - left_fixed_w - actions_w;
                let single_row_ok = card_inner_w >= 520.0 && remaining_url_w >= 120.0;

                ui.vertical(|ui| {
                    let url_budget = if single_row_ok {
                        remaining_url_w
                    } else {
                        (card_inner_w - left_fixed_w).max(60.0)
                    };
                    let url_display = truncate_text_to_width(ui, &acct.host_url, &url_font, url_budget);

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
                        if acct.verified {
                            let (ck_r, _) =
                                ui.allocate_exact_size(Vec2::new(12.0, 12.0), Sense::hover());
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
                        if single_row_ok {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                paint_account_card_actions(
                                    ui, idx, acct, hosting_busy, tr, del_col, remove_idx, edit_idx,
                                    verify_action, true,
                                );
                            });
                        }
                    });
                    ui.add_space(5.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(22.0);
                        if !acct.username.trim().is_empty() {
                            ui.label(
                                RichText::new(format!("@{}", acct.username))
                                    .strong()
                                    .size(11.5),
                            );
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
                            ui.label(
                                RichText::new(&acct.last_status)
                                    .size(11.0)
                                    .color(muted_col),
                            );
                        }
                    });
                    if !single_row_ok {
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.add_space(22.0);
                            paint_account_card_actions(
                                ui, idx, acct, hosting_busy, tr, del_col, remove_idx, edit_idx,
                                verify_action, false,
                            );
                        });
                    }
                });
            });
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_account_card_actions(
    ui: &mut egui::Ui,
    idx: usize,
    acct: &HostingAccount,
    hosting_busy: bool,
    tr: &'static I18n,
    del_col: egui::Color32,
    remove_idx: &mut Option<usize>,
    edit_idx: &mut Option<usize>,
    verify_action: &mut Option<(usize, HostingAccount)>,
    rtl: bool,
) {
    if rtl {
        if ui
            .small_button(RichText::new(tr.hosting_btn_remove).color(del_col))
            .clicked()
        {
            *remove_idx = Some(idx);
        }
        if ui.small_button(tr.hosting_btn_edit_token).clicked() {
            *edit_idx = Some(idx);
        }
        if ui
            .add_enabled(!hosting_busy, egui::Button::new(tr.hosting_btn_verify_api).small())
            .clicked()
        {
            *verify_action = Some((idx, acct.clone()));
        }
    } else {
        if ui
            .add_enabled(!hosting_busy, egui::Button::new(tr.hosting_btn_verify_api).small())
            .clicked()
        {
            *verify_action = Some((idx, acct.clone()));
        }
        if ui.small_button(tr.hosting_btn_edit_token).clicked() {
            *edit_idx = Some(idx);
        }
        if ui
            .small_button(RichText::new(tr.hosting_btn_remove).color(del_col))
            .clicked()
        {
            *remove_idx = Some(idx);
        }
    }
}
