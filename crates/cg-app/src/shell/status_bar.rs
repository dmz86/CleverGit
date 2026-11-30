use eframe::egui::{self, Align, FontFamily, FontId, Layout, Pos2, RichText, Sense, Stroke, Vec2};

use crate::app::CleverGitApp;
use crate::icons::{UtilityIconKind, paint_arrow_down, paint_arrow_up, paint_utility_icon};
use crate::theme::fonts::{measure_text_width, truncate_text_to_width};
use crate::theme::palette::panel_border_color;
use crate::theme::to_color32;
use crate::worker::JobSlot;

impl CleverGitApp {
    /// 24px Obsidian Studio Status Bar: status dot, active job progress, AI cancel, toast, branch + vector up/down badges, AI pill, Git Console.
    pub(crate) fn render_status_bar(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let border_col = panel_border_color(&self.palette);
        let bg = to_color32(self.palette.bg_secondary);

        egui::TopBottomPanel::bottom("cg_status_bar")
            .exact_height(24.0)
            .frame(
                egui::Frame::NONE
                    .fill(bg)
                    .stroke(Stroke::new(1.0, border_col))
                    .inner_margin(egui::Margin::symmetric(10, 2)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let dot_col = if self.modals.toast_is_error {
                        to_color32(self.palette.accent_rose)
                    } else {
                        to_color32(self.palette.accent_mint)
                    };
                    let (dot_r, _) = ui.allocate_exact_size(Vec2::new(10.0, 14.0), Sense::hover());
                    ui.painter().circle_filled(dot_r.center(), 4.0, dot_col);

                    let ai_lbl = format!("AI: {}", self.config.ai.provider.label());
                    let console_lbl = format!(
                        "{} ({})",
                        tr.status_git_console,
                        self.engine.command_log.len()
                    );
                    let fetch_lbl = if self.auto_fetch.is_fetching() {
                        tr.status_auto_fetch_fetching.to_string()
                    } else if self.config.auto_fetch_enabled {
                        format!(
                            "{} ({}m)",
                            tr.status_auto_fetch_active, self.config.auto_fetch_interval_mins
                        )
                    } else {
                        tr.status_auto_fetch_paused.to_string()
                    };
                    let expired_auth_count = self
                        .config
                        .hosting_accounts
                        .iter()
                        .filter(|a| !a.verified)
                        .count();
                    let auth_warn_lbl = (expired_auth_count > 0).then(|| {
                        format!("{} ({expired_auth_count})", tr.status_accounts_need_reauth)
                    });
                    let small_font = FontId::new(11.0, FontFamily::Proportional);
                    let auth_warn_reserve = auth_warn_lbl
                        .as_deref()
                        .map(|s| measure_text_width(ui, small_font.clone(), s) + 20.0)
                        .unwrap_or(0.0);
                    let right_reserve = measure_text_width(ui, small_font.clone(), &ai_lbl)
                        + measure_text_width(ui, small_font.clone(), &console_lbl)
                        + measure_text_width(ui, small_font.clone(), &fetch_lbl)
                        + auth_warn_reserve
                        + 84.0;

                    self.render_status_bar_active_job(ui, &small_font, right_reserve, tr);

                    let branch_reserve =
                        self.compute_status_bar_branch_reserve(ui, &small_font, tr);
                    let dismiss_reserve = if self.modals.toast_is_error {
                        measure_text_width(ui, small_font.clone(), tr.status_dismiss)
                            + ui.spacing().button_padding.x * 2.0
                            + 10.0
                    } else {
                        0.0
                    };
                    let toast_max = (ui.available_width()
                        - right_reserve
                        - branch_reserve
                        - dismiss_reserve
                        - 14.0)
                        .max(0.0);
                    self.render_status_bar_toast_item(ui, ctx, toast_max, tr);

                    ui.separator();
                    let branch_avail = (ui.available_width() - right_reserve - 6.0).max(0.0);
                    self.render_status_bar_branch_summary(ui, bg, &small_font, branch_avail, tr);

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        self.render_status_bar_right_controls(
                            ui,
                            ctx,
                            bg,
                            &small_font,
                            &console_lbl,
                            &ai_lbl,
                            &fetch_lbl,
                            auth_warn_lbl.as_deref(),
                            tr,
                        );
                    });
                });
            });
        self.render_status_toast_detail_popup(ctx, tr);
    }

    fn render_status_bar_toast_item(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        toast_max: f32,
        tr: &'static cg_core::I18n,
    ) {
        let toast_col = if self.modals.toast_is_error {
            to_color32(self.palette.diff_del_fg)
        } else {
            to_color32(self.palette.text_primary)
        };
        if toast_max >= 16.0 {
            let single_line_toast = if self.modals.status_toast.contains('\n') {
                self.modals
                    .status_toast
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" — ")
            } else {
                self.modals.status_toast.clone()
            };
            let toast_txt = truncate_text_to_width(
                ui,
                &single_line_toast,
                &FontId::new(11.5, FontFamily::Proportional),
                toast_max,
            );
            if !toast_txt.is_empty() {
                let is_expandable = self.modals.toast_is_error
                    || self.modals.status_toast.contains('\n')
                    || toast_txt != single_line_toast;
                let mut toast_rt = RichText::new(&toast_txt).size(11.5).color(toast_col);
                if self.modals.toast_is_error {
                    toast_rt = toast_rt.strong();
                }
                let toast_resp = ui
                    .add(egui::Label::new(toast_rt).sense(Sense::click()))
                    .on_hover_text(&self.modals.status_toast);
                if is_expandable && toast_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if toast_resp.clicked() && !self.modals.status_toast.trim().is_empty() {
                    ctx.data_mut(|d| {
                        d.insert_temp(egui::Id::new("cg_status_toast_popup_open"), true);
                    });
                }
            }
        }
        if self.modals.toast_is_error && ui.small_button(tr.status_dismiss).clicked() {
            self.modals.toast_is_error = false;
            self.modals.status_toast = tr.status_ready.to_string();
        }
    }

    fn render_status_toast_detail_popup(
        &mut self,
        ctx: &egui::Context,
        tr: &'static cg_core::I18n,
    ) {
        let popup_id = egui::Id::new("cg_status_toast_popup_open");
        let mut open: bool = ctx.data(|d| d.get_temp(popup_id)).unwrap_or(false);
        if !open {
            return;
        }
        let mut close_now = false;
        egui::Window::new(tr.status_git_console)
            .id(egui::Id::new("cg_status_toast_detail_win"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(520.0)
            .show(ctx, |ui| {
                let col = if self.modals.toast_is_error {
                    to_color32(self.palette.diff_del_fg)
                } else {
                    to_color32(self.palette.text_primary)
                };
                egui::ScrollArea::vertical()
                    .id_salt("cg_status_toast_detail_scroll")
                    .max_height(240.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&self.modals.status_toast)
                                    .monospace()
                                    .size(11.5)
                                    .color(col),
                            )
                            .wrap(),
                        );
                    });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button(tr.status_git_console).clicked() {
                        self.modals.show_command_console_modal = true;
                        close_now = true;
                    }
                    if ui.button("Copy").clicked() {
                        ui.ctx().copy_text(self.modals.status_toast.clone());
                    }
                    if ui.button(tr.status_dismiss).clicked() {
                        close_now = true;
                    }
                });
            });
        if close_now {
            open = false;
        }
        ctx.data_mut(|d| d.insert_temp(popup_id, open));
    }

    fn render_status_bar_active_job(
        &mut self,
        ui: &mut egui::Ui,
        small_font: &FontId,
        right_reserve: f32,
        tr: &'static cg_core::I18n,
    ) {
        let ai_busy = self.jobs.is_ai_busy();
        let Some(summary) = self.jobs.active_summary() else {
            return;
        };
        let cancel_w = if ai_busy {
            measure_text_width(ui, small_font.clone(), tr.ai_cancel_btn)
                + ui.spacing().button_padding.x * 2.0
                + 12.0
        } else {
            0.0
        };
        let max_summary_w =
            (ui.available_width() - right_reserve - cancel_w - 48.0).clamp(0.0, 180.0);
        ui.spinner();
        if max_summary_w >= 16.0 {
            let shown = truncate_text_to_width(ui, &summary, small_font, max_summary_w);
            if !shown.is_empty() {
                ui.add(
                    egui::Label::new(
                        RichText::new(shown)
                            .size(11.0)
                            .color(to_color32(self.palette.accent)),
                    )
                    .extend(),
                )
                .on_hover_text(&summary);
            }
        }
        if ai_busy && ui.small_button(tr.ai_cancel_btn).clicked() {
            self.jobs.cancel_slot(JobSlot::AiOp);
            self.modals.status_toast = tr.status_ready.to_string();
            self.modals.toast_is_error = false;
        }
        ui.separator();
    }

    #[allow(clippy::too_many_arguments)]
    fn render_status_bar_right_controls(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        bg: egui::Color32,
        small_font: &FontId,
        console_lbl: &str,
        ai_lbl: &str,
        fetch_lbl: &str,
        auth_warn_lbl: Option<&str>,
        tr: &'static cg_core::I18n,
    ) {
        let (icon_r, btn_resp) = ui.allocate_exact_size(
            Vec2::new(
                measure_text_width(ui, small_font.clone(), console_lbl) + 22.0,
                18.0,
            ),
            Sense::click(),
        );
        if btn_resp.hovered() {
            ui.painter().rect_filled(
                icon_r,
                egui::CornerRadius::same(4),
                to_color32(self.palette.hover_bg),
            );
        }
        paint_utility_icon(
            ui.painter(),
            Pos2::new(icon_r.left() + 8.0, icon_r.center().y),
            11.0,
            UtilityIconKind::Terminal,
            to_color32(self.palette.text_muted),
            bg,
        );
        ui.painter().text(
            Pos2::new(icon_r.left() + 18.0, icon_r.center().y),
            egui::Align2::LEFT_CENTER,
            console_lbl,
            small_font.clone(),
            to_color32(self.palette.text_primary),
        );
        crate::widgets::apply_accessible_button(
            &btn_resp,
            console_lbl,
            Some(self.modals.show_command_console_modal),
            true,
        );
        if btn_resp.has_focus() {
            crate::widgets::paint_focus_ring(
                ui,
                icon_r,
                egui::CornerRadius::same(4),
                &self.palette,
            );
        }
        if btn_resp.clicked() {
            self.modals.show_command_console_modal = !self.modals.show_command_console_modal;
        }
        ui.separator();
        ui.label(
            RichText::new(ai_lbl)
                .size(11.0)
                .color(to_color32(self.palette.accent_indigo)),
        );
        ui.separator();
        let fetch_col = if self.auto_fetch.is_fetching() {
            to_color32(self.palette.accent)
        } else {
            to_color32(self.palette.text_muted)
        };
        let mut tip = format!(
            "{}: {}",
            tr.status_auto_fetch_last,
            self.auto_fetch.last_success_label().unwrap_or("--")
        );
        if let Some(err) = self.auto_fetch.last_error() {
            tip.push_str(&format!("\n{err}"));
        }
        let fetch_resp = ui
            .add(
                egui::Label::new(RichText::new(fetch_lbl).size(11.0).color(fetch_col))
                    .sense(Sense::click()),
            )
            .on_hover_text(tip);
        if fetch_resp.clicked() {
            if self.config.auto_fetch_enabled {
                self.trigger_auto_fetch_now(ctx);
            } else {
                self.modals.selected_pref_page = crate::state::PreferencePage::BranchingAndStash;
                self.modals.show_settings_modal = true;
            }
        }
        if let Some(warn_lbl) = auth_warn_lbl {
            ui.separator();
            let warn_col = to_color32(self.palette.wt_index_modified);
            let providers_tip: String = self
                .config
                .hosting_accounts
                .iter()
                .filter(|a| !a.verified)
                .map(|a| format!("{} ({})", a.provider_name, a.host_url))
                .collect::<Vec<_>>()
                .join(", ");
            let resp = ui
                .add(
                    egui::Label::new(
                        RichText::new(warn_lbl)
                            .size(11.0)
                            .strong()
                            .color(warn_col),
                    )
                    .sense(Sense::click()),
                )
                .on_hover_text(format!(
                    "{}: {providers_tip}",
                    tr.hosting_status_session_expired
                ));
            if resp.clicked() {
                self.modals.selected_pref_page = crate::state::PreferencePage::HostingProviders;
                self.modals.show_settings_modal = true;
            }
        }
    }

    fn branch_summary_fixed_width(
        &self,
        ui: &egui::Ui,
        font: &FontId,
        tr: &'static cg_core::I18n,
    ) -> f32 {
        let prefix_w = if self.snapshot.is_detached_head {
            measure_text_width(
                ui,
                FontId::new(10.5, FontFamily::Proportional),
                tr.banner_detached_head,
            ) + 6.0
        } else {
            18.0
        };
        let counts_probe = format!(
            "•  {}: {}  •  {}: {}  •  {}: {}",
            tr.status_modified_lbl,
            self.snapshot.modified_count(),
            tr.status_staged_lbl,
            self.snapshot.staged_count(),
            tr.status_unchanged_lbl,
            self.snapshot.unchanged_count(),
        );
        let ab_extra = if self.snapshot.ahead > 0 || self.snapshot.behind > 0 {
            let a_str = format!("{}", self.snapshot.ahead);
            let b_str = format!("{}", self.snapshot.behind);
            measure_text_width(ui, font.clone(), &a_str)
                + measure_text_width(ui, font.clone(), &b_str)
                + 44.0
        } else {
            0.0
        };
        prefix_w + measure_text_width(ui, font.clone(), &counts_probe) + ab_extra + 30.0
    }

    fn compute_status_bar_branch_reserve(
        &self,
        ui: &egui::Ui,
        font: &FontId,
        tr: &'static cg_core::I18n,
    ) -> f32 {
        let branch_name = if self.snapshot.head_branch.is_empty() {
            tr.status_detached
        } else {
            self.snapshot.head_branch.as_str()
        };
        let name_w = measure_text_width(ui, font.clone(), branch_name).min(180.0);
        self.branch_summary_fixed_width(ui, font, tr) + name_w
    }

    fn pick_branch_counts_text(
        ui: &egui::Ui,
        font: &FontId,
        avail_after_prefix_ab: f32,
        counts_full: &str,
        counts_compact: &str,
    ) -> Option<(String, f32)> {
        let full_w = measure_text_width(ui, font.clone(), counts_full);
        if full_w + 24.0 <= avail_after_prefix_ab {
            return Some((counts_full.to_string(), full_w));
        }
        let compact_w = measure_text_width(ui, font.clone(), counts_compact);
        if compact_w + 24.0 <= avail_after_prefix_ab {
            return Some((counts_compact.to_string(), compact_w));
        }
        None
    }

    fn render_status_bar_ahead_behind(&self, ui: &mut egui::Ui) {
        let (up_r, _) = ui.allocate_exact_size(Vec2::new(10.0, 14.0), Sense::hover());
        paint_arrow_up(
            ui.painter(),
            up_r.center(),
            9.0,
            to_color32(self.palette.ahead_color),
        );
        ui.add(
            egui::Label::new(
                RichText::new(format!("{}", self.snapshot.ahead))
                    .size(11.0)
                    .color(to_color32(self.palette.ahead_color)),
            )
            .extend(),
        );
        let (dn_r, _) = ui.allocate_exact_size(Vec2::new(10.0, 14.0), Sense::hover());
        paint_arrow_down(
            ui.painter(),
            dn_r.center(),
            9.0,
            to_color32(self.palette.behind_color),
        );
        ui.add(
            egui::Label::new(
                RichText::new(format!("{}", self.snapshot.behind))
                    .size(11.0)
                    .color(to_color32(self.palette.behind_color)),
            )
            .extend(),
        );
    }

    fn render_status_bar_branch_summary(
        &self,
        ui: &mut egui::Ui,
        bg: egui::Color32,
        font: &FontId,
        branch_avail: f32,
        tr: &'static cg_core::I18n,
    ) {
        if branch_avail < 12.0 {
            return;
        }
        let detached_font = FontId::new(10.5, FontFamily::Proportional);
        let prefix_w = if self.snapshot.is_detached_head {
            measure_text_width(ui, detached_font.clone(), tr.banner_detached_head) + 6.0
        } else {
            18.0
        };
        let has_ab = self.snapshot.ahead > 0 || self.snapshot.behind > 0;
        let ab_w = if has_ab {
            let a_str = format!("{}", self.snapshot.ahead);
            let b_str = format!("{}", self.snapshot.behind);
            measure_text_width(ui, font.clone(), &a_str)
                + measure_text_width(ui, font.clone(), &b_str)
                + 44.0
        } else {
            0.0
        };
        let counts_full = format!(
            "•  {}: {}  •  {}: {}  •  {}: {}",
            tr.status_modified_lbl,
            self.snapshot.modified_count(),
            tr.status_staged_lbl,
            self.snapshot.staged_count(),
            tr.status_unchanged_lbl,
            self.snapshot.unchanged_count(),
        );
        let counts_compact = format!(
            "•  {}: {}  •  {}: {}",
            tr.status_modified_lbl,
            self.snapshot.modified_count(),
            tr.status_staged_lbl,
            self.snapshot.staged_count(),
        );
        let branch_name = if self.snapshot.head_branch.is_empty() {
            tr.status_detached
        } else {
            self.snapshot.head_branch.as_str()
        };

        ui.allocate_ui_with_layout(
            Vec2::new(branch_avail, 18.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));

                if self.snapshot.is_detached_head {
                    if prefix_w > branch_avail {
                        let shown = truncate_text_to_width(
                            ui,
                            tr.banner_detached_head,
                            &detached_font,
                            (branch_avail - 2.0).max(0.0),
                        );
                        if !shown.is_empty() {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(shown)
                                        .size(10.5)
                                        .strong()
                                        .color(to_color32(self.palette.wt_index_modified)),
                                )
                                .extend(),
                            )
                            .on_hover_text(&counts_full);
                        }
                        return;
                    }
                    ui.add(
                        egui::Label::new(
                            RichText::new(tr.banner_detached_head)
                                .size(10.5)
                                .strong()
                                .color(to_color32(self.palette.wt_index_modified)),
                        )
                        .extend(),
                    )
                    .on_hover_text(&counts_full);
                } else {
                    let (ic_r, ic_resp) =
                        ui.allocate_exact_size(Vec2::new(12.0, 14.0), Sense::hover());
                    paint_utility_icon(
                        ui.painter(),
                        ic_r.center(),
                        11.0,
                        UtilityIconKind::Branch,
                        to_color32(self.palette.text_muted),
                        bg,
                    );
                    ic_resp.on_hover_text(&counts_full);
                }

                let show_ab = has_ab && (prefix_w + ab_w <= branch_avail);
                let actual_ab_w = if show_ab { ab_w } else { 0.0 };
                let rem_for_counts = (branch_avail - prefix_w - actual_ab_w).max(0.0);
                let chosen_counts = Self::pick_branch_counts_text(
                    ui,
                    font,
                    rem_for_counts,
                    &counts_full,
                    &counts_compact,
                );
                let counts_used_w = chosen_counts.as_ref().map_or(0.0, |(_, w)| *w + 6.0);
                let max_name_w = (branch_avail - prefix_w - actual_ab_w - counts_used_w).max(0.0);
                if max_name_w >= 18.0 {
                    let display_branch = truncate_text_to_width(ui, branch_name, font, max_name_w);
                    if !display_branch.is_empty() {
                        let resp = ui.add(
                            egui::Label::new(
                                RichText::new(&display_branch)
                                    .size(11.0)
                                    .color(to_color32(self.palette.text_muted)),
                            )
                            .extend(),
                        );
                        if display_branch != branch_name || chosen_counts.is_none() {
                            resp.on_hover_text(format!("{branch_name}\n{counts_full}"));
                        }
                    }
                }
                if show_ab {
                    self.render_status_bar_ahead_behind(ui);
                }
                if let Some((counts_text, _)) = chosen_counts {
                    let resp = ui.add(
                        egui::Label::new(
                            RichText::new(&counts_text)
                                .size(11.0)
                                .color(to_color32(self.palette.text_muted)),
                        )
                        .extend(),
                    );
                    if counts_text != counts_full {
                        resp.on_hover_text(&counts_full);
                    }
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cg_core::{LanguagePreference, WorkspaceConfig};

    #[test]
    fn status_bar_error_toast_reserves_dismiss_width_without_overlap_at_1024x640() {
        let ctx = egui::Context::default();
        for lang in [LanguagePreference::English, LanguagePreference::Italian] {
            let cfg = WorkspaceConfig {
                language: lang,
                ..Default::default()
            };
            let mut app = CleverGitApp::new_for_test(cfg);
            app.snapshot.is_detached_head = true;
            app.snapshot.head_branch = "HEAD".to_string();
            app.snapshot.ahead = 12;
            app.snapshot.behind = 9;
            app.modals.toast_is_error = true;
            app.modals.status_toast =
                "Filter failed: regex parse error: unclosed group '[unclosed('".to_string();

            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(1024.0, 640.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    app.render_status_bar(ctx);
                },
            );
            let mut rects = Vec::new();
            for clipped in &out.shapes {
                if let egui::epaint::Shape::Text(ts) = &clipped.shape {
                    let vis = clipped
                        .shape
                        .visual_bounding_rect()
                        .intersect(clipped.clip_rect);
                    if vis.width() > 0.5 && vis.height() > 0.5 {
                        rects.push((ts.galley.text().to_string(), vis));
                    }
                }
            }
            for i in 0..rects.len() {
                for j in (i + 1)..rects.len() {
                    let inter = rects[i].1.intersect(rects[j].1);
                    assert!(
                        !(inter.width() > 0.5 && inter.height() > 0.5),
                        "status bar overlap ({lang:?}): {:?} vs {:?}, inter={inter:?}",
                        rects[i].0,
                        rects[j].0
                    );
                }
            }
        }
    }
}
