use cg_core::I18n;
use eframe::egui::{
    self, Align, Align2, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, Vec2,
};

use crate::app::CleverGitApp;
use crate::icons::{
    UtilityIconKind, paint_brand_monogram, paint_folder_icon, paint_repo_icon, paint_utility_icon,
};
use crate::state::PreferencePage;
use crate::theme::fonts::truncate_text_to_width;
use crate::theme::palette::{hover_row_bg, panel_border_color};
use crate::theme::to_color32;
use crate::widgets::{apply_accessible_button, paint_focus_ring};

#[derive(Clone, Copy)]
enum WelcomeCardIcon {
    Folder,
    Utility(UtilityIconKind),
}

impl CleverGitApp {
    pub(crate) fn render_welcome_screen(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let tr = self.config.i18n();
        let ctx = ui.ctx().clone();
        let mut child_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min)),
        );
        child_ui.set_clip_rect(rect);

        egui::ScrollArea::vertical()
            .id_salt("cg_welcome_scroll")
            .auto_shrink([false, false])
            .show(&mut child_ui, |ui| {
                let avail_w = ui.available_width().max(320.0);
                let content_w = (avail_w - 48.0).clamp(300.0, 680.0);
                let side_pad = ((avail_w - content_w) * 0.5).max(16.0);

                ui.add_space(28.0);
                ui.horizontal(|ui| {
                    ui.add_space(side_pad);
                    ui.vertical(|ui| {
                        ui.set_width(content_w);
                        self.render_welcome_hero(ui, content_w, tr);
                        ui.add_space(20.0);
                        self.render_welcome_action_cards(ui, &ctx, content_w, tr);
                        if !self.config.repositories.is_empty() {
                            ui.add_space(22.0);
                            self.render_welcome_recent_repos(ui, &ctx, content_w, tr);
                        }
                        ui.add_space(24.0);
                    });
                });
            });
    }

    fn render_welcome_hero(&self, ui: &mut egui::Ui, content_w: f32, tr: &'static I18n) {
        let accent = to_color32(self.palette.accent);
        let text_primary = to_color32(self.palette.text_primary);
        let text_muted = to_color32(self.palette.text_muted);

        ui.horizontal(|ui| {
            let (mono_rect, _) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::hover());
            paint_brand_monogram(ui.painter(), mono_rect.center(), 44.0, &self.palette);
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.set_max_width((content_w - 64.0).max(200.0));
                ui.label(
                    RichText::new(tr.welcome_title)
                        .strong()
                        .size(22.0)
                        .color(text_primary),
                );
                ui.label(
                    RichText::new(tr.welcome_subtitle)
                        .size(13.5)
                        .color(accent),
                );
            });
        });
        ui.add_space(10.0);
        ui.add(
            egui::Label::new(
                RichText::new(tr.welcome_desc)
                    .size(12.5)
                    .color(text_muted),
            )
            .wrap(),
        );
    }

    fn render_welcome_action_cards(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        content_w: f32,
        tr: &'static I18n,
    ) {
        let cards = [
            (0usize, WelcomeCardIcon::Utility(UtilityIconKind::Download), tr.welcome_btn_clone),
            (1usize, WelcomeCardIcon::Folder, tr.welcome_btn_open),
            (2usize, WelcomeCardIcon::Utility(UtilityIconKind::Branch), tr.welcome_btn_init),
            (3usize, WelcomeCardIcon::Utility(UtilityIconKind::Cloud), tr.welcome_btn_hosting),
        ];

        let mut clicked_idx: Option<usize> = None;
        if content_w >= 520.0 {
            let gap = 12.0;
            let card_w = ((content_w - gap) * 0.5).max(200.0);
            for row in cards.chunks(2) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for &(idx, icon, label) in row {
                        if self.paint_welcome_action_card(ui, idx, icon, label, card_w) {
                            clicked_idx = Some(idx);
                        }
                    }
                });
                ui.add_space(gap);
            }
        } else {
            for &(idx, icon, label) in &cards {
                if self.paint_welcome_action_card(ui, idx, icon, label, content_w) {
                    clicked_idx = Some(idx);
                }
                ui.add_space(8.0);
            }
        }

        match clicked_idx {
            Some(0) => self.open_clone_wizard(ctx),
            Some(1) => self.spawn_pick_repo_folder(ctx, false),
            Some(2) => self.spawn_pick_repo_folder(ctx, true),
            Some(3) => {
                self.modals.show_settings_modal = true;
                self.modals.selected_pref_page = PreferencePage::HostingProviders;
                self.open_hosting_wizard_new(None);
            }
            _ => {}
        }
    }

    fn paint_welcome_action_card(
        &self,
        ui: &mut egui::Ui,
        idx: usize,
        icon: WelcomeCardIcon,
        label: &str,
        card_w: f32,
    ) -> bool {
        let card_h = 56.0;
        let bg = to_color32(self.palette.bg_elevated);
        let hover = to_color32(self.palette.hover_bg);
        let border = panel_border_color(&self.palette);
        let accent = to_color32(self.palette.accent);
        let text_primary = to_color32(self.palette.text_primary);

        ui.push_id(("welcome_action", idx), |ui| {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::click());
            let fill = if resp.hovered() { hover } else { bg };
            let stroke_col = if resp.hovered() { accent } else { border };
            ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(8),
                Stroke::new(1.0, stroke_col),
                StrokeKind::Inside,
            );
            let icon_center = Pos2::new(rect.left() + 24.0, rect.center().y);
            match icon {
                WelcomeCardIcon::Folder => {
                    paint_folder_icon(ui.painter(), icon_center, true, false, accent, accent);
                }
                WelcomeCardIcon::Utility(kind) => {
                    paint_utility_icon(ui.painter(), icon_center, 18.0, kind, accent, fill);
                }
            }
            let font = FontId::new(13.0, FontFamily::Proportional);
            let text_max = (card_w - 56.0).max(80.0);
            let clipped = truncate_text_to_width(ui, label, &font, text_max);
            ui.painter().text(
                Pos2::new(rect.left() + 44.0, rect.center().y),
                Align2::LEFT_CENTER,
                clipped,
                font,
                text_primary,
            );
            apply_accessible_button(&resp, label, None, true);
            if resp.has_focus() {
                paint_focus_ring(ui, rect, CornerRadius::same(8), &self.palette);
            }
            resp.clicked()
        })
        .inner
    }

    fn render_welcome_recent_repos(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        content_w: f32,
        tr: &'static I18n,
    ) {
        let border = panel_border_color(&self.palette);
        let bg = to_color32(self.palette.bg_primary);
        let hover = hover_row_bg(&self.palette);
        let accent = to_color32(self.palette.accent);
        let text_primary = to_color32(self.palette.text_primary);
        let text_muted = to_color32(self.palette.text_muted);

        ui.label(
            RichText::new(tr.welcome_recent_title)
                .strong()
                .size(13.0)
                .color(text_primary),
        );
        ui.add_space(6.0);

        let entries: Vec<_> = self.config.repositories.iter().take(6).cloned().collect();
        let mut open_target = None;
        egui::Frame::NONE
            .fill(bg)
            .stroke(Stroke::new(1.0, border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.set_min_width((content_w - 16.0).max(260.0));
                for (idx, entry) in entries.iter().enumerate() {
                    let clicked = ui
                        .push_id(("welcome_recent", idx), |ui| {
                            let row_w = ui.available_width().max(220.0);
                            let (row_r, resp) =
                                ui.allocate_exact_size(Vec2::new(row_w, 30.0), Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(row_r, CornerRadius::same(5), hover);
                            }
                            paint_repo_icon(
                                ui.painter(),
                                Pos2::new(row_r.left() + 14.0, row_r.center().y),
                                accent,
                            );
                            let name_font = FontId::new(12.5, FontFamily::Proportional);
                            let path_font = FontId::new(11.0, FontFamily::Monospace);
                            let name_w = (row_w * 0.34).clamp(70.0, 180.0);
                            let name_txt =
                                truncate_text_to_width(ui, &entry.name, &name_font, name_w);
                            ui.painter().text(
                                Pos2::new(row_r.left() + 28.0, row_r.center().y),
                                Align2::LEFT_CENTER,
                                name_txt,
                                name_font,
                                text_primary,
                            );
                            let path_str = entry.path.display().to_string();
                            let path_x = row_r.left() + 36.0 + name_w;
                            let path_max = (row_r.right() - path_x - 8.0).max(40.0);
                            let path_txt =
                                truncate_text_to_width(ui, &path_str, &path_font, path_max);
                            ui.painter().text(
                                Pos2::new(path_x, row_r.center().y),
                                Align2::LEFT_CENTER,
                                path_txt,
                                path_font,
                                text_muted,
                            );
                            apply_accessible_button(&resp, &entry.name, None, true);
                            if resp.has_focus() {
                                paint_focus_ring(ui, row_r, CornerRadius::same(5), &self.palette);
                            }
                            resp.on_hover_text(path_str).clicked()
                        })
                        .inner;
                    if clicked {
                        open_target = Some(entry.path.clone());
                    }
                }
            });

        if let Some(repo) = open_target {
            if repo.is_dir() {
                self.switch_active_repo(ctx, repo);
            } else {
                self.report_engine_error(tr.err_repo_load, repo.display());
            }
        }
    }
}
