pub(crate) mod detail;
pub(crate) mod diff_model;
pub(crate) mod inline_review;
pub(crate) mod inline_review_threads;
pub(crate) mod list;

use cg_core::{HostingProviderKind, I18n};
use cg_providers::HostingIntegration;
use eframe::egui::{self, Align, CornerRadius, FontFamily, FontId, Layout, RichText, Sense, Stroke, Vec2};

use crate::app::CleverGitApp;
use crate::icons::paint_hosting_provider_icon;
use crate::state::PreferencePage;
use crate::theme::fonts::{measure_text_width, truncate_text_to_width};
use crate::theme::palette::{on_accent, panel_border_color};
use crate::theme::to_color32;

impl CleverGitApp {
    pub(crate) fn render_hosting_perspective(&mut self, ui: &mut egui::Ui) {
        let tr = self.config.i18n();
        let remote_url_opt = self
            .snapshot
            .remotes
            .iter()
            .find(|r| r.name == "origin")
            .or_else(|| self.snapshot.remotes.first())
            .map(|r| r.fetch_url.clone());

        let (provider_kind, slug) = if let Some(ref url) = remote_url_opt {
            HostingIntegration::detect_from_remote_url(url)
        } else {
            (HostingProviderKind::GitHub, tr.hdr_no_repo.to_string())
        };
        let ctx = ui.ctx().clone();

        if let Some(pr_num) = self.hosting_ui.selected_pr_number
            && self.hosting_ui.pr_details_loaded_for != Some(pr_num)
            && !self.hosting_ui.pr_details_loading
            && !self.jobs.is_hosting_busy()
            && let Some(ref url) = remote_url_opt
            && HostingIntegration::find_matching_account(url, &self.config.hosting_accounts)
                .is_some_and(|(_, a)| !a.token.trim().is_empty())
        {
            self.spawn_pr_fetch_details(&ctx, pr_num);
        }

        let relogin_account_idx = remote_url_opt.as_deref().and_then(|url| {
            HostingIntegration::find_matching_account(url, &self.config.hosting_accounts)
                .filter(|(_, a)| !a.verified && a.effective_kind().supports_oauth_sso())
                .map(|(idx, _)| idx)
        });
        self.render_hosting_header(ui, &ctx, provider_kind, &slug, relogin_account_idx, tr);
        ui.add_space(6.0);

        let avail = ui.available_rect_before_wrap();
        if avail.width() < 40.0 || avail.height() < 40.0 {
            return;
        }
        let left_w = (avail.width() * 0.38).clamp(240.0, 420.0);
        let right_w = (avail.width() - left_w - 8.0).max(240.0);
        let left_rect = egui::Rect::from_min_size(avail.min, Vec2::new(left_w, avail.height()));
        let right_rect = egui::Rect::from_min_size(
            egui::Pos2::new(left_rect.max.x + 8.0, avail.min.y),
            Vec2::new(right_w, avail.height()),
        );

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(left_rect), |ui| {
            ui.set_clip_rect(left_rect);
            self.render_pr_list_pane(ui, &ctx, tr);
        });
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_rect), |ui| {
            ui.set_clip_rect(right_rect);
            self.render_pr_detail_pane(ui, &ctx, tr);
        });
        ui.advance_cursor_after_rect(avail);
    }

    fn render_hosting_header(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        provider_kind: HostingProviderKind,
        slug: &str,
        relogin_account_idx: Option<usize>,
        tr: &'static I18n,
    ) {
        let hosting_busy = self.jobs.is_hosting_busy();
        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_secondary))
            .stroke(Stroke::new(1.0, panel_border_color(&self.palette)))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                let inner_w = ui.available_width();
                let btn_font = FontId::new(12.0, FontFamily::Proportional);
                let title_font = FontId::new(12.5, FontFamily::Proportional);
                let acct_font = FontId::new(11.5, FontFamily::Proportional);

                let raw_slug_label = format!("{} • {slug}", provider_kind.label());
                let acct_text = format!(
                    "{}: {}",
                    tr.hosting_configured_accounts,
                    self.config.hosting_accounts.len()
                );
                let relogin_w = if relogin_account_idx.is_some() {
                    measure_text_width(ui, btn_font.clone(), tr.hosting_btn_relogin_oauth) + 22.0
                } else {
                    0.0
                };
                let busy_w = if hosting_busy {
                    24.0 + measure_text_width(ui, btn_font.clone(), tr.clone_btn_cancel) + 18.0
                } else {
                    0.0
                };
                let right_w = measure_text_width(ui, btn_font.clone(), tr.pr_new) + 22.0
                    + measure_text_width(ui, btn_font.clone(), tr.hosting_sync_live) + 22.0
                    + measure_text_width(ui, btn_font.clone(), tr.stacks_menu_item) + 22.0
                    + measure_text_width(ui, btn_font, tr.hosting_configure_wizard) + 22.0
                    + relogin_w
                    + busy_w
                    + 24.0;
                let fixed_left_w = 16.0 + 8.0 + measure_text_width(ui, acct_font, &acct_text) + 20.0;
                let slug_budget = inner_w - right_w - fixed_left_w - 12.0;

                if slug_budget >= 110.0 {
                    let disp_slug =
                        truncate_text_to_width(ui, &raw_slug_label, &title_font, slug_budget);
                    ui.horizontal(|ui| {
                        let (icon_rect, _) =
                            ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::hover());
                        paint_hosting_provider_icon(
                            ui.painter(),
                            icon_rect.center(),
                            provider_kind,
                            &self.palette,
                        );
                        ui.label(RichText::new(disp_slug).strong())
                            .on_hover_text(&raw_slug_label);
                        ui.separator();
                        ui.label(
                            RichText::new(acct_text)
                                .size(11.5)
                                .color(to_color32(self.palette.text_muted)),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            self.paint_hosting_header_buttons(
                                ui,
                                ctx,
                                provider_kind,
                                relogin_account_idx,
                                hosting_busy,
                                tr,
                            );
                        });
                    });
                } else {
                    ui.vertical(|ui| {
                        let row1_budget = (inner_w - fixed_left_w).max(60.0);
                        let disp_slug =
                            truncate_text_to_width(ui, &raw_slug_label, &title_font, row1_budget);
                        ui.horizontal(|ui| {
                            let (icon_rect, _) =
                                ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::hover());
                            paint_hosting_provider_icon(
                                ui.painter(),
                                icon_rect.center(),
                                provider_kind,
                                &self.palette,
                            );
                            ui.label(RichText::new(disp_slug).strong())
                                .on_hover_text(&raw_slug_label);
                            ui.separator();
                            ui.label(
                                RichText::new(acct_text)
                                    .size(11.5)
                                    .color(to_color32(self.palette.text_muted)),
                            );
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            self.paint_hosting_header_buttons(
                                ui,
                                ctx,
                                provider_kind,
                                relogin_account_idx,
                                hosting_busy,
                                tr,
                            );
                        });
                    });
                }
            });
    }

    fn paint_hosting_header_buttons(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        provider_kind: HostingProviderKind,
        relogin_account_idx: Option<usize>,
        hosting_busy: bool,
        tr: &'static I18n,
    ) {
        ui.spacing_mut().item_spacing.x = 6.0;
        if ui
            .add(
                egui::Button::new(
                    RichText::new(tr.pr_new)
                        .strong()
                        .color(on_accent(&self.palette)),
                )
                .fill(to_color32(self.palette.accent))
                .corner_radius(CornerRadius::same(5)),
            )
            .clicked()
        {
            self.hosting_ui.show_new_pr_form = !self.hosting_ui.show_new_pr_form;
            if self.hosting_ui.show_new_pr_form {
                self.prefill_new_pr_branches();
            }
        }
        if ui
            .add_enabled(!hosting_busy, egui::Button::new(tr.hosting_sync_live))
            .clicked()
        {
            self.spawn_hosting_sync_prs(ctx);
        }
        if let Some(idx) = relogin_account_idx {
            let warn_col = to_color32(self.palette.wt_index_modified);
            if ui
                .add_enabled(
                    !hosting_busy,
                    egui::Button::new(
                        RichText::new(tr.hosting_btn_relogin_oauth)
                            .strong()
                            .color(warn_col),
                    ),
                )
                .clicked()
            {
                self.spawn_hosting_oauth_relogin(ctx, idx);
            }
        }
        if ui.button(tr.stacks_menu_item).clicked() {
            self.open_stacks_modal(ctx);
        }
        if ui.button(tr.hosting_configure_wizard).clicked() {
            self.modals.show_settings_modal = true;
            self.modals.selected_pref_page = PreferencePage::HostingProviders;
            if self.config.hosting_accounts.is_empty() {
                self.open_hosting_wizard_new(Some(provider_kind));
            }
        }
        if hosting_busy {
            ui.spinner();
            if ui.small_button(tr.clone_btn_cancel).clicked() {
                self.cancel_hosting_job();
            }
        }
    }
}
