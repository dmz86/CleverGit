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

                    let ai_busy = self.jobs.is_ai_busy();
                    if let Some(summary) = self.jobs.active_summary() {
                        ui.spinner();
                        ui.label(
                            RichText::new(summary)
                                .size(11.0)
                                .color(to_color32(self.palette.accent)),
                        );
                        if ai_busy && ui.small_button(tr.ai_cancel_btn).clicked() {
                            self.jobs.cancel_slot(JobSlot::AiOp);
                            self.modals.status_toast = tr.status_ready.to_string();
                            self.modals.toast_is_error = false;
                        }
                        ui.separator();
                    }

                    let ai_lbl = format!("AI: {}", self.config.ai.provider.label());
                    let console_lbl = format!("{} ({})", tr.status_git_console, self.engine.command_log.len());
                    let small_font = FontId::new(11.0, FontFamily::Proportional);
                    let right_reserve = measure_text_width(ui, small_font.clone(), &ai_lbl)
                        + measure_text_width(ui, small_font.clone(), &console_lbl)
                        + 52.0;
                    let branch_reserve =
                        self.compute_status_bar_branch_reserve(ui, &small_font, tr);
                    let toast_max = (ui.available_width() - right_reserve - branch_reserve).max(70.0);

                    let toast_col = if self.modals.toast_is_error {
                        to_color32(self.palette.diff_del_fg)
                    } else {
                        to_color32(self.palette.text_primary)
                    };
                    let toast_txt = truncate_text_to_width(
                        ui,
                        &self.modals.status_toast,
                        &FontId::new(11.5, FontFamily::Proportional),
                        toast_max,
                    );
                    let mut toast_rt = RichText::new(toast_txt).size(11.5).color(toast_col);
                    if self.modals.toast_is_error {
                        toast_rt = toast_rt.strong();
                    }
                    ui.label(toast_rt).on_hover_text(&self.modals.status_toast);
                    if self.modals.toast_is_error && ui.small_button(tr.status_dismiss).clicked() {
                        self.modals.toast_is_error = false;
                        self.modals.status_toast = tr.status_ready.to_string();
                    }

                    ui.separator();
                    self.render_status_bar_branch_summary(ui, bg, tr);

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (icon_r, btn_resp) = ui.allocate_exact_size(
                            Vec2::new(measure_text_width(ui, small_font.clone(), &console_lbl) + 22.0, 18.0),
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
                            &console_lbl,
                            small_font.clone(),
                            to_color32(self.palette.text_primary),
                        );
                        crate::widgets::apply_accessible_button(
                            &btn_resp,
                            &console_lbl,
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
                            self.modals.show_command_console_modal =
                                !self.modals.show_command_console_modal;
                        }
                        ui.separator();
                        ui.label(
                            RichText::new(ai_lbl)
                                .size(11.0)
                                .color(to_color32(self.palette.accent_indigo)),
                        );
                    });
                });
            });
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
            54.0
        } else {
            0.0
        };
        measure_text_width(ui, font.clone(), branch_name)
            + measure_text_width(ui, font.clone(), &counts_probe)
            + ab_extra
            + 42.0
    }

    fn render_status_bar_branch_summary(
        &self,
        ui: &mut egui::Ui,
        bg: egui::Color32,
        tr: &'static cg_core::I18n,
    ) {
        if self.snapshot.is_detached_head {
            ui.label(
                RichText::new(tr.banner_detached_head)
                    .size(10.5)
                    .strong()
                    .color(to_color32(self.palette.wt_index_modified)),
            );
        } else {
            let (ic_r, _) = ui.allocate_exact_size(Vec2::new(12.0, 14.0), Sense::hover());
            paint_utility_icon(
                ui.painter(),
                ic_r.center(),
                11.0,
                UtilityIconKind::Branch,
                to_color32(self.palette.text_muted),
                bg,
            );
        }
        let branch_name = if self.snapshot.head_branch.is_empty() {
            tr.status_detached
        } else {
            self.snapshot.head_branch.as_str()
        };
        ui.label(
            RichText::new(branch_name)
                .size(11.0)
                .color(to_color32(self.palette.text_muted)),
        );
        if self.snapshot.ahead > 0 || self.snapshot.behind > 0 {
            let (up_r, _) = ui.allocate_exact_size(Vec2::new(10.0, 14.0), Sense::hover());
            paint_arrow_up(
                ui.painter(),
                up_r.center(),
                9.0,
                to_color32(self.palette.ahead_color),
            );
            ui.label(
                RichText::new(format!("{}", self.snapshot.ahead))
                    .size(11.0)
                    .color(to_color32(self.palette.ahead_color)),
            );
            let (dn_r, _) = ui.allocate_exact_size(Vec2::new(10.0, 14.0), Sense::hover());
            paint_arrow_down(
                ui.painter(),
                dn_r.center(),
                9.0,
                to_color32(self.palette.behind_color),
            );
            ui.label(
                RichText::new(format!("{}", self.snapshot.behind))
                    .size(11.0)
                    .color(to_color32(self.palette.behind_color)),
            );
        }
        ui.label(
            RichText::new(format!(
                "•  {}: {}  •  {}: {}  •  {}: {}",
                tr.status_modified_lbl,
                self.snapshot.modified_count(),
                tr.status_staged_lbl,
                self.snapshot.staged_count(),
                tr.status_unchanged_lbl,
                self.snapshot.unchanged_count(),
            ))
            .size(11.0)
            .color(to_color32(self.palette.text_muted)),
        );
    }
}
