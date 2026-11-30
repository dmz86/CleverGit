use cg_core::{I18n, KeyChord, ShortcutAction};
use eframe::egui::{self, Align, CornerRadius, Event, Key, Layout, RichText, Stroke};

use crate::app::CleverGitApp;
use crate::shell::shortcuts::egui_key_to_shortcut_key;
use crate::theme::to_color32;

impl CleverGitApp {
    pub(crate) fn render_pref_keybindings_and_zoom(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
    ) {
        let tr = self.config.i18n();
        self.render_pref_ui_zoom_card(ui, ctx, tr);
        ui.add_space(12.0);
        self.render_pref_keybindings_card(ui, ctx, tr);
    }

    fn render_pref_ui_zoom_card(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(RichText::new(tr.pref_ui_zoom_label).strong().size(13.5));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let mut zoom_val = self
                            .config
                            .ui_zoom
                            .clamp(cg_core::MIN_UI_ZOOM, cg_core::MAX_UI_ZOOM);
                        let slider = egui::Slider::new(
                            &mut zoom_val,
                            cg_core::MIN_UI_ZOOM..=cg_core::MAX_UI_ZOOM,
                        )
                        .step_by(0.05)
                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0));
                        if ui.add(slider).changed() {
                            self.set_ui_zoom(ctx, zoom_val);
                        }
                        if ui.button(tr.pref_ui_zoom_reset).clicked() {
                            self.set_ui_zoom(ctx, cg_core::DEFAULT_UI_ZOOM);
                            self.save_config_async();
                        }
                    });
                });
            });
    }

    fn poll_keybinding_capture(&mut self, ctx: &egui::Context) {
        let Some(target) = self.modals.kb_capturing_action else {
            return;
        };
        let captured = ctx.input(|i| {
            if i.key_pressed(Key::Escape) {
                return Some(None);
            }
            for ev in &i.events {
                if let Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = ev
                    && let Some(sk) = egui_key_to_shortcut_key(*key)
                {
                    return Some(Some(KeyChord {
                        primary: modifiers.ctrl || modifiers.command,
                        shift: modifiers.shift,
                        alt: modifiers.alt,
                        key: sk,
                    }));
                }
            }
            None
        });
        if let Some(maybe_chord) = captured {
            if let Some(chord) = maybe_chord {
                self.config.keybindings.set(target, chord);
                self.save_config_async();
            }
            self.modals.kb_capturing_action = None;
        }
    }

    fn render_pref_keybindings_card(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let muted_col = to_color32(self.palette.text_muted);
        let warn_col = to_color32(self.palette.accent_amber);

        self.poll_keybinding_capture(ctx);

        let conflicts = self.config.keybindings.find_conflicts();
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(tr.pref_kb_title).strong().size(13.5));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button(tr.pref_kb_reset_defaults).clicked() {
                                self.config.keybindings.reset_to_defaults();
                                self.modals.kb_capturing_action = None;
                                self.save_config_async();
                            }
                        });
                    });
                    ui.add_space(2.0);
                    ui.label(RichText::new(tr.pref_kb_desc).size(11.5).color(muted_col));

                    if !conflicts.is_empty() {
                        ui.add_space(6.0);
                        egui::Frame::NONE
                            .fill(warn_col.gamma_multiply(0.14))
                            .stroke(Stroke::new(1.0, warn_col))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(egui::Margin::symmetric(8, 5))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} ({})",
                                        tr.pref_kb_conflict_warn,
                                        conflicts.len()
                                    ))
                                    .size(11.5)
                                    .color(warn_col),
                                );
                            });
                    }

                    ui.add_space(8.0);
                    egui::Grid::new("pref_kb_grid")
                        .num_columns(3)
                        .spacing([14.0, 6.0])
                        .show(ui, |ui| {
                            for &action in ShortcutAction::all() {
                                let action_conflicts =
                                    self.config.keybindings.conflicts_for(action);
                                ui.horizontal(|ui| {
                                    ui.label(action.localized_label(tr));
                                    if !action_conflicts.is_empty() {
                                        let names: Vec<&str> = action_conflicts
                                            .iter()
                                            .map(|a| a.localized_label(tr))
                                            .collect();
                                        ui.label(
                                            RichText::new("!")
                                                .strong()
                                                .color(warn_col),
                                        )
                                        .on_hover_text(format!(
                                            "{}: {}",
                                            tr.pref_kb_conflict_warn,
                                            names.join(", ")
                                        ));
                                    }
                                });

                                let is_capturing = self.modals.kb_capturing_action == Some(action);
                                let chord_txt = if is_capturing {
                                    tr.pref_kb_press_key.to_string()
                                } else {
                                    self.config.keybindings.get(action).format_display()
                                };
                                if ui.selectable_label(is_capturing, chord_txt).clicked() {
                                    if is_capturing {
                                        self.modals.kb_capturing_action = None;
                                    } else {
                                        self.modals.kb_capturing_action = Some(action);
                                        ctx.memory_mut(|m| {
                                            if let Some(focused) = m.focused() {
                                                m.surrender_focus(focused);
                                            }
                                        });
                                    }
                                }

                                let customized = self.config.keybindings.is_customized(action);
                                if ui
                                    .add_enabled(
                                        customized,
                                        egui::Button::new(tr.pref_ui_zoom_reset).small(),
                                    )
                                    .clicked()
                                {
                                    self.config.keybindings.reset_action(action);
                                    if self.modals.kb_capturing_action == Some(action) {
                                        self.modals.kb_capturing_action = None;
                                    }
                                    self.save_config_async();
                                }
                                ui.end_row();
                            }
                        });
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::PreferencePage;
    use cg_core::WorkspaceConfig;
    use egui::{PointerButton, Pos2, RawInput, Rect};

    fn find_text_rect_center(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<Pos2> {
        fn walk(shape: &egui::epaint::Shape, needle: &str) -> Option<Rect> {
            match shape {
                egui::epaint::Shape::Text(text) => {
                    if text.galley.text().contains(needle) {
                        Some(Rect::from_min_size(text.pos, text.galley.size()))
                    } else {
                        None
                    }
                }
                egui::epaint::Shape::Vec(children) => {
                    children.iter().find_map(|ch| walk(ch, needle))
                }
                _ => None,
            }
        }
        shapes
            .iter()
            .find_map(|cs| walk(&cs.shape, needle))
            .map(|r| r.center())
    }

    fn render_prefs_panels(c: &egui::Context, app: &mut CleverGitApp) {
        let mut a = false;
        let mut s = false;
        let mut j = false;
        egui::TopBottomPanel::bottom("test_prefs_bottom").show(c, |ui| {
            app.render_prefs_bottom_bar(ui, &mut a, &mut s, &mut j);
        });
        egui::SidePanel::left("test_prefs_side")
            .default_width(240.0)
            .show(c, |ui| {
                app.render_prefs_sidebar_tree(ui);
            });
        egui::CentralPanel::default().show(c, |ui| {
            app.render_pref_keybindings_and_zoom(ui, c);
        });
    }

    fn click_point(ctx: &egui::Context, app: &mut CleverGitApp, pos: Pos2) {
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900.0, 580.0))),
                events: vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |c| render_prefs_panels(c, app),
        );
    }

    #[test]
    fn entering_capture_surrenders_focus_and_page_switch_clears_capture() {
        let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
        app.modals.show_settings_modal = true;
        app.modals.selected_pref_page = PreferencePage::Keybindings;
        let ctx = egui::Context::default();

        let out1 = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900.0, 580.0))),
                ..Default::default()
            },
            |c| render_prefs_panels(c, &mut app),
        );
        let search_pos =
            find_text_rect_center(&out1.shapes, app.config.i18n().prefs_search_hint)
                .expect("search input visible");
        let first_action = ShortcutAction::all()[0];
        let slot_label = app.config.keybindings.get(first_action).format_display();
        let slot_pos =
            find_text_rect_center(&out1.shapes, &slot_label).expect("keybinding slot visible");

        // Focus search TextEdit
        click_point(&ctx, &mut app, search_pos);
        assert!(ctx.memory(|m| m.focused()).is_some());

        // Click keybinding slot -> enters capture and surrenders focus
        click_point(&ctx, &mut app, slot_pos);
        assert_eq!(app.modals.kb_capturing_action, Some(first_action));
        assert!(ctx.memory(|m| m.focused()).is_none());

        // Press F while capturing -> must NOT leak into pref_search_query
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900.0, 580.0))),
                events: vec![
                    Event::Text("f".to_string()),
                    Event::Key {
                        key: Key::F,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |c| render_prefs_panels(c, &mut app),
        );
        assert!(app.modals.pref_search_query.is_empty());
        assert!(app.modals.kb_capturing_action.is_none());

        // Re-arm capture and switch away via bottom-bar AI quick-jump -> clears capture
        app.modals.kb_capturing_action = Some(first_action);
        let out_bar = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900.0, 580.0))),
                ..Default::default()
            },
            |c| render_prefs_panels(c, &mut app),
        );
        let ai_btn_pos = find_text_rect_center(&out_bar.shapes, app.config.i18n().prefs_cat_ai)
            .expect("bottom bar AI button visible");
        click_point(&ctx, &mut app, ai_btn_pos);
        assert_eq!(
            app.modals.selected_pref_page,
            PreferencePage::AiProviderConnection
        );
        assert!(app.modals.kb_capturing_action.is_none());
    }
}
