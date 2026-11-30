use cg_core::{I18n, LanguagePreference, WindowPerspective};
use eframe::egui::{self, Align, CornerRadius, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};

use crate::app::CleverGitApp;
use crate::icons::{RailIconKind, UtilityIconKind, paint_rail_icon, paint_utility_icon};
use crate::theme::palette::panel_border_color;
use crate::theme::to_color32;

pub(crate) fn localized_perspective_label(
    persp: WindowPerspective,
    tr: &'static I18n,
) -> &'static str {
    match persp {
        WindowPerspective::WorkingTree => tr.persp_working_tree,
        WindowPerspective::LogGraph => tr.persp_log_window,
        WindowPerspective::Standard => tr.persp_standard_window,
        WindowPerspective::ConflictSolver => tr.persp_conflict_solver,
        WindowPerspective::DeepGit => tr.persp_deepgit_blame,
        WindowPerspective::Hosting => tr.persp_pull_requests,
    }
}

pub(crate) fn localized_language_pref_label(
    pref: LanguagePreference,
    tr: &'static I18n,
) -> String {
    match pref {
        LanguagePreference::SystemDefault => format!(
            "{} ({})",
            tr.pref_lang_system_default,
            cg_core::AppLanguage::detect_system().native_name()
        ),
        _ => pref.label().to_string(),
    }
}

impl CleverGitApp {
    /// 48px Obsidian Studio Left Activity Rail: 4 primary views at top, Language/Theme/Preferences at bottom.
    pub(crate) fn render_activity_rail(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let border_col = panel_border_color(&self.palette);
        let rail_bg = to_color32(self.palette.bg_rail);

        egui::SidePanel::left("cg_activity_rail")
            .exact_width(48.0)
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(rail_bg)
                    .stroke(Stroke::new(1.0, border_col))
                    .inner_margin(egui::Margin::symmetric(4, 8)),
            )
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    self.render_rail_view_buttons(ui, ctx, tr);
                });

                ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    self.render_rail_bottom_controls(ui, ctx, tr);
                });
            });
    }

    fn render_rail_view_buttons(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let cur = self.config.active_perspective;
        let items = [
            (
                WindowPerspective::WorkingTree,
                RailIconKind::Workspace,
                format!("{} (Alt+1)", tr.rail_workspace),
                cur == WindowPerspective::WorkingTree || cur == WindowPerspective::Standard,
            ),
            (
                WindowPerspective::LogGraph,
                RailIconKind::CommitGraph,
                format!("{} (Alt+2)", tr.rail_log_graph),
                cur == WindowPerspective::LogGraph,
            ),
            (
                WindowPerspective::DeepGit,
                RailIconKind::DeepGit,
                format!("{} (Alt+5)", tr.rail_deepgit),
                cur == WindowPerspective::DeepGit,
            ),
            (
                WindowPerspective::Hosting,
                RailIconKind::HostingPrs,
                format!("{} (Alt+6)", tr.rail_hosting_prs),
                cur == WindowPerspective::Hosting,
            ),
        ];

        for (persp, icon, tooltip, active) in items {
            if self
                .paint_rail_icon_button(
                    ui,
                    ("rail_view", persp as u8),
                    Some(active),
                    &tooltip,
                    |p, c, col| {
                        paint_rail_icon(p, c, 20.0, icon, col);
                    },
                )
                .clicked()
            {
                self.activate_rail_perspective(ctx, persp);
            }
        }
    }

    fn activate_rail_perspective(&mut self, ctx: &egui::Context, persp: WindowPerspective) {
        self.config.active_perspective = persp;
        self.hydrate_active_perspective(ctx);
        self.save_config_async();
    }

    fn render_rail_bottom_controls(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let rail_bg = to_color32(self.palette.bg_rail);

        // Bottom-most: Preferences gear
        if self
            .paint_rail_icon_button(
                ui,
                "rail_prefs_btn",
                Some(self.modals.show_settings_modal),
                tr.rail_preferences,
                |p, c, col| {
                    paint_utility_icon(p, c, 18.0, UtilityIconKind::Gear, col, rail_bg);
                },
            )
            .clicked()
        {
            self.modals.show_settings_modal = true;
        }

        // Theme Dark/Light toggle
        let theme_icon = if self.config.dark_mode {
            UtilityIconKind::Sun
        } else {
            UtilityIconKind::Moon
        };
        if self
            .paint_rail_icon_button(ui, "rail_theme_btn", None, tr.rail_theme, |p, c, col| {
                paint_utility_icon(p, c, 18.0, theme_icon, col, rail_bg);
            })
            .clicked()
        {
            self.config.dark_mode = !self.config.dark_mode;
            self.apply_theme(ctx);
            self.save_config_async();
        }

        // Language selector popup
        let active_lang = self.config.language.resolve();
        let lang_tip = format!("{}: {}", tr.rail_language, active_lang.native_name());
        let lang_resp =
            self.paint_rail_icon_button(ui, "rail_lang_btn", None, &lang_tip, |p, c, col| {
                paint_utility_icon(p, c, 18.0, UtilityIconKind::Globe, col, rail_bg);
            });
        let lang_popup_id = ui.make_persistent_id("rail_language_popup");
        if lang_resp.clicked() {
            ui.memory_mut(|m| m.toggle_popup(lang_popup_id));
        }
        egui::popup_above_or_below_widget(
            ui,
            lang_popup_id,
            &lang_resp,
            egui::AboveOrBelow::Above,
            egui::PopupCloseBehavior::CloseOnClick,
            |ui| {
                ui.set_min_width(210.0);
                ui.label(RichText::new(tr.prefs_language_label).strong().size(11.5));
                ui.separator();
                for &lang_pref in LanguagePreference::all() {
                    let selected = self.config.language == lang_pref;
                    let lbl = localized_language_pref_label(lang_pref, tr);
                    if ui.selectable_label(selected, lbl).clicked() {
                        self.config.language = lang_pref;
                        let resolved = self.config.language.resolve();
                        self.parity
                            .refresh_spell_checker(&self.config.spell_check, resolved);
                        self.save_config_async();
                        self.modals.status_toast = format!(
                            "{}: {} [{}]",
                            tr.rail_language,
                            resolved.native_name(),
                            resolved.code()
                        );
                    }
                }
            },
        );

        ui.separator();
    }

    fn paint_rail_icon_button(
        &self,
        ui: &mut egui::Ui,
        id_salt: impl std::hash::Hash,
        selected: Option<bool>,
        tooltip: &str,
        draw_icon: impl FnOnce(&egui::Painter, Pos2, egui::Color32),
    ) -> egui::Response {
        ui.push_id(id_salt, |ui| {
            let active = selected.unwrap_or(false);
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(36.0, 36.0), Sense::click());
            let accent = to_color32(self.palette.accent);
            let p = ui.painter();

            if active {
                p.rect_filled(rect, CornerRadius::same(7), accent.gamma_multiply(0.16));
                p.rect_stroke(
                    rect,
                    CornerRadius::same(7),
                    Stroke::new(1.0, accent.gamma_multiply(0.42)),
                    StrokeKind::Inside,
                );
                let bar = Rect::from_min_size(
                    Pos2::new(rect.left() - 3.0, rect.center().y - 10.0),
                    Vec2::new(3.0, 20.0),
                );
                p.rect_filled(bar, CornerRadius::same(2), accent);
            } else if resp.hovered() {
                p.rect_filled(
                    rect,
                    CornerRadius::same(7),
                    to_color32(self.palette.hover_bg),
                );
            }

            let icon_col = if active {
                accent
            } else if resp.hovered() {
                to_color32(self.palette.text_primary)
            } else {
                to_color32(self.palette.text_muted)
            };
            draw_icon(p, rect.center(), icon_col);
            crate::widgets::apply_accessible_button(&resp, tooltip, selected, true);
            if resp.has_focus() {
                crate::widgets::paint_focus_ring(ui, rect, CornerRadius::same(7), &self.palette);
            }
            resp.on_hover_text(tooltip)
        })
        .inner
    }
}
