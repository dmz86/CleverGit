use crate::app::CleverGitApp;
use crate::theme::palette::to_color32;
use cg_core::{AiProviderKind, AiSettings, I18n};
use egui::{self, Align, CornerRadius, FontId, Layout, RichText, Stroke};

impl CleverGitApp {
    pub(crate) fn render_pref_ai_provider_connection(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
    ) {
        let tr = self.config.i18n();
        let muted_col = to_color32(self.palette.text_muted);

        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(RichText::new(tr.pref_ai_header).strong().size(13.5));
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        for &p in AiProviderKind::all() {
                            if ui
                                .selectable_label(self.config.ai.provider == p, p.label())
                                .clicked()
                            {
                                self.config.ai.provider = p;
                                self.config.ai.model = if p == AiProviderKind::GeminiAgy {
                                    cg_providers::AiAssistant::pick_default_agy_flash_model(
                                        &self.selection.agy_models,
                                    )
                                    .unwrap_or_else(|| p.default_model().to_string())
                                } else {
                                    p.default_model().to_string()
                                };
                                self.selection.ai_test_feedback = None;
                                self.save_config_async();
                                if p == AiProviderKind::GeminiAgy
                                    && self.selection.agy_models.is_empty()
                                    && !self.selection.agy_models_loading
                                    && !cfg!(test)
                                {
                                    self.spawn_fetch_agy_models(ctx, true);
                                }
                            }
                        }
                    });
                    ui.add_space(8.0);
                    self.render_pref_ai_provider_fields(ui, ctx, muted_col, tr);
                    ui.add_space(8.0);
                    self.render_pref_ai_common_controls(ui, ctx, tr);
                });
            });

        ui.add_space(12.0);
        self.render_pref_ai_quick_prompts_card(
            ui,
            ctx,
            tr.prefs_page_ai_commit_prompt,
            tr.prefs_page_ai_conflict_prompt,
            tr,
        );
    }

    fn render_pref_ai_provider_fields(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        muted_col: egui::Color32,
        tr: &'static I18n,
    ) {
        if self.config.ai.provider == AiProviderKind::GeminiAgy {
            self.render_pref_agy_model_selector(ui, ctx, muted_col, tr);
            ui.add_space(6.0);
            egui::Grid::new("pref_ai_agy_grid")
                .num_columns(2)
                .spacing([14.0, 8.0])
                .show(ui, |ui| {
                    ui.label(tr.pref_ai_model_id);
                    if ui
                        .add(egui::TextEdit::singleline(&mut self.config.ai.model).desired_width(280.0))
                        .changed()
                    {
                        self.mark_config_dirty(ctx);
                    }
                    ui.end_row();
                    ui.label(tr.pref_ai_agy_bin);
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut self.config.ai.agy_binary)
                                .desired_width(200.0),
                        )
                        .changed()
                    {
                        self.mark_config_dirty(ctx);
                    }
                    ui.end_row();
                });
        } else if self.config.ai.provider == AiProviderKind::Ollama {
            egui::Grid::new("pref_ai_ollama_grid")
                .num_columns(2)
                .spacing([14.0, 8.0])
                .show(ui, |ui| {
                    ui.label(tr.pref_ai_model_id);
                    if ui.text_edit_singleline(&mut self.config.ai.model).changed() {
                        self.mark_config_dirty(ctx);
                    }
                    ui.end_row();
                    ui.label(tr.pref_ai_ollama_url);
                    if ui
                        .text_edit_singleline(&mut self.config.ai.ollama_endpoint)
                        .changed()
                    {
                        self.mark_config_dirty(ctx);
                    }
                    ui.end_row();
                });
        } else {
            let is_gemini_api = self.config.ai.provider == AiProviderKind::GeminiApi;
            egui::Grid::new("pref_ai_cloud_grid")
                .num_columns(2)
                .spacing([14.0, 8.0])
                .show(ui, |ui| {
                    ui.label(tr.pref_ai_model_id);
                    if ui.text_edit_singleline(&mut self.config.ai.model).changed() {
                        self.mark_config_dirty(ctx);
                    }
                    ui.end_row();
                    ui.label(tr.pref_ai_api_key);
                    if ui
                        .add(egui::TextEdit::singleline(&mut self.config.ai.api_key).password(true))
                        .changed()
                    {
                        self.mark_config_dirty(ctx);
                    }
                    ui.end_row();
                    if is_gemini_api {
                        ui.label(tr.pref_ai_gemini_endpoint);
                        if ui
                            .text_edit_singleline(&mut self.config.ai.gemini_endpoint)
                            .changed()
                        {
                            self.mark_config_dirty(ctx);
                        }
                        ui.end_row();
                    }
                });
        }
    }

    fn render_pref_agy_model_selector(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        muted_col: egui::Color32,
        tr: &'static I18n,
    ) {
        ui.label(
            RichText::new(tr.pref_ai_agy_hint)
                .size(11.5)
                .color(muted_col),
        );
        ui.add_space(2.0);
        ui.label(
            RichText::new(tr.pref_ai_agy_tos_note)
                .size(11.0)
                .color(muted_col),
        );
        ui.add_space(6.0);

        let selected_label = self
            .selection
            .agy_models
            .iter()
            .find(|m| m.id == self.config.ai.model)
            .map(|m| m.label.clone())
            .or_else(|| {
                AiProviderKind::gemini_agy_presets()
                    .iter()
                    .find(|&&(id, _)| id == self.config.ai.model)
                    .map(|&(_, lbl)| lbl.to_string())
            })
            .unwrap_or_else(|| self.config.ai.model.clone());

        let default_flash =
            cg_providers::AiAssistant::pick_default_agy_flash_model(&self.selection.agy_models);
        let mut chosen_model: Option<String> = None;
        let mut trigger_refresh = false;

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr.pref_ai_gemini_preset).strong());
            egui::ComboBox::from_id_salt("pref_ai_agy_model_combo")
                .width(260.0)
                .selected_text(selected_label)
                .show_ui(ui, |ui| {
                    if !self.selection.agy_models.is_empty() {
                        for entry in &self.selection.agy_models {
                            let is_sel = self.config.ai.model == entry.id;
                            let is_default = default_flash.as_deref() == Some(entry.id.as_str());
                            let text = if is_default {
                                format!("{}  [default]", entry.label)
                            } else {
                                entry.label.clone()
                            };
                            if ui
                                .selectable_label(is_sel, text)
                                .on_hover_text(&entry.id)
                                .clicked()
                            {
                                chosen_model = Some(entry.id.clone());
                            }
                        }
                    } else {
                        for &(model_id, label) in AiProviderKind::gemini_agy_presets() {
                            if ui
                                .selectable_label(self.config.ai.model == model_id, label)
                                .on_hover_text(model_id)
                                .clicked()
                            {
                                chosen_model = Some(model_id.to_string());
                            }
                        }
                    }
                });

            let refresh_lbl = if self.selection.agy_models_loading {
                "..."
            } else {
                tr.reflog_btn_refresh
            };
            if ui
                .add_enabled(!self.selection.agy_models_loading, egui::Button::new(refresh_lbl))
                .on_hover_text("agy models")
                .clicked()
            {
                trigger_refresh = true;
            }

            if let Some(flash_id) = default_flash
                && self.config.ai.model != flash_id
                && ui
                    .button("Flash")
                    .on_hover_text(&flash_id)
                    .clicked()
            {
                chosen_model = Some(flash_id);
            }
        });

        if let Some(new_model) = chosen_model {
            self.config.ai.model = new_model;
            self.save_config_async();
        }
        if trigger_refresh {
            self.spawn_fetch_agy_models(ctx, false);
        }

        if self.selection.agy_models_loading {
            ui.label(RichText::new("agy models...").size(11.0).color(muted_col));
        } else if let Some(err) = &self.selection.agy_models_error {
            ui.label(
                RichText::new(format!("agy models: {err}"))
                    .size(11.0)
                    .color(to_color32(self.palette.accent_rose)),
            );
        } else if !self.selection.agy_models.is_empty() {
            ui.label(
                RichText::new(format!("agy models ({})", self.selection.agy_models.len()))
                    .size(11.0)
                    .color(muted_col),
            );
        }
    }

    fn render_pref_ai_language_row(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let gui_lang = self.config.language.resolve();
        let accent_col = to_color32(self.palette.accent);
        let muted_col = to_color32(self.palette.text_muted);

        ui.vertical(|ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .checkbox(
                        &mut self.config.ai.follow_gui_language,
                        tr.pref_ai_follow_gui_lang,
                    )
                    .changed()
                {
                    self.save_config_async();
                }
                if self.config.ai.follow_gui_language {
                    let pill_txt = format!("{} [{}]", gui_lang.native_name(), gui_lang.code());
                    egui::Frame::NONE
                        .fill(accent_col.gamma_multiply(0.14))
                        .stroke(Stroke::new(1.0, accent_col.gamma_multiply(0.55)))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(egui::Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            ui.label(RichText::new(pill_txt).size(11.0).strong().color(accent_col));
                        });
                }
            });

            ui.add_space(4.0);
            ui.add_enabled_ui(!self.config.ai.follow_gui_language, |ui| {
                ui.label(
                    RichText::new(tr.pref_ai_manual_lang_override)
                        .size(11.5)
                        .color(muted_col),
                );
                ui.horizontal_wrapped(|ui| {
                    for &(code, lbl) in &[
                        ("en", "EN"),
                        ("it", "IT"),
                        ("es", "ES"),
                        ("fr", "FR"),
                        ("de", "DE"),
                        ("ja", "JA"),
                    ] {
                        if ui
                            .selectable_label(self.config.ai.commit_language == code, lbl)
                            .clicked()
                        {
                            self.config.ai.commit_language = code.to_string();
                            self.save_config_async();
                        }
                    }
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut self.config.ai.commit_language)
                                .desired_width(90.0),
                        )
                        .changed()
                    {
                        self.mark_config_dirty(ctx);
                    }
                });
            });
        });
    }

    fn render_pref_ai_common_controls(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        egui::Grid::new("pref_ai_common_grid")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                ui.label(tr.pref_ai_commit_lang);
                self.render_pref_ai_language_row(ui, ctx, tr);
                ui.end_row();

                ui.label(tr.pref_ai_timeout_ollama);
                if ui
                    .add(
                        egui::DragValue::new(&mut self.config.ai.timeout_ollama_secs)
                            .range(1..=300)
                            .suffix("s"),
                    )
                    .changed()
                {
                    self.mark_config_dirty(ctx);
                }
                ui.end_row();

                ui.label(tr.pref_ai_timeout_cloud);
                if ui
                    .add(
                        egui::DragValue::new(&mut self.config.ai.timeout_cloud_secs)
                            .range(1..=300)
                            .suffix("s"),
                    )
                    .changed()
                {
                    self.mark_config_dirty(ctx);
                }
                ui.end_row();

                ui.label(tr.pref_ai_timeout_agy);
                if ui
                    .add(
                        egui::DragValue::new(&mut self.config.ai.timeout_agy_secs)
                            .range(1..=300)
                            .suffix("s"),
                    )
                    .changed()
                {
                    self.mark_config_dirty(ctx);
                }
                ui.end_row();
            });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let ai_busy = self.jobs.is_ai_busy();
            if ui
                .add_enabled(
                    !ai_busy,
                    egui::Button::new(if ai_busy {
                        tr.pref_ai_testing
                    } else {
                        tr.ai_test_conn_btn
                    }),
                )
                .clicked()
            {
                self.spawn_ai_test(ctx);
            }
            if ai_busy {
                ui.spinner();
            }
        });
        if let Some((ok, msg)) = self.selection.ai_test_feedback.clone() {
            ui.add_space(6.0);
            let col = if ok {
                to_color32(self.palette.accent_mint)
            } else {
                to_color32(self.palette.accent_rose)
            };
            egui::Frame::NONE
                .fill(col.gamma_multiply(0.14))
                .stroke(Stroke::new(1.0, col))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::symmetric(8, 5))
                .show(ui, |ui| {
                    ui.label(RichText::new(msg).size(11.5).color(col));
                });
        }
    }

    fn render_pref_ai_quick_prompts_card(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        commit_title: &str,
        conflict_title: &str,
        tr: &'static I18n,
    ) {
        let muted_col = to_color32(self.palette.text_muted);
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(commit_title).strong().size(13.5));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button(tr.pref_ai_reset_all_prompts).clicked() {
                                self.config.ai.commit_prompt = cg_core::default_commit_prompt();
                                self.config.ai.reword_prompt = cg_core::default_reword_prompt();
                                self.config.ai.conflict_prompt = cg_core::default_conflict_prompt();
                                self.save_config_async();
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tr.pref_ai_templates).size(11.5).color(muted_col));
                        for &(preset_label, preset_text) in AiSettings::commit_prompt_presets() {
                            if ui
                                .selectable_label(
                                    self.config.ai.commit_prompt == preset_text,
                                    preset_label,
                                )
                                .clicked()
                            {
                                self.config.ai.commit_prompt = preset_text.to_string();
                                self.save_config_async();
                            }
                        }
                    });
                    ui.add_space(4.0);
                    if ui
                        .add(
                            egui::TextEdit::multiline(&mut self.config.ai.commit_prompt)
                                .desired_rows(3)
                                .desired_width(f32::INFINITY)
                                .font(FontId::monospace(11.5)),
                        )
                        .changed()
                    {
                        self.mark_config_dirty(ctx);
                    }
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(tr.pref_ai_reword_prompt)
                            .strong()
                            .size(12.5),
                    );
                    if ui
                        .add(
                            egui::TextEdit::multiline(&mut self.config.ai.reword_prompt)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY)
                                .font(FontId::monospace(11.5)),
                        )
                        .changed()
                    {
                        self.mark_config_dirty(ctx);
                    }
                    ui.add_space(8.0);
                    ui.label(RichText::new(conflict_title).strong().size(12.5));
                    if ui
                        .add(
                            egui::TextEdit::multiline(&mut self.config.ai.conflict_prompt)
                                .desired_rows(3)
                                .desired_width(f32::INFINITY)
                                .font(FontId::monospace(11.5)),
                        )
                        .changed()
                    {
                        self.mark_config_dirty(ctx);
                    }
                });
            });
    }

    pub(crate) fn render_pref_ai_commit_prompt(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let muted_col = to_color32(self.palette.text_muted);
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(tr.prefs_page_ai_commit_prompt)
                                .strong()
                                .size(13.5),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button(tr.pref_ai_reset_prompts).clicked() {
                                self.config.ai.commit_prompt = cg_core::default_commit_prompt();
                                self.config.ai.reword_prompt = cg_core::default_reword_prompt();
                                self.save_config_async();
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tr.pref_ai_templates).size(11.5).color(muted_col));
                        for &(preset_label, preset_text) in AiSettings::commit_prompt_presets() {
                            if ui
                                .selectable_label(
                                    self.config.ai.commit_prompt == preset_text,
                                    preset_label,
                                )
                                .clicked()
                            {
                                self.config.ai.commit_prompt = preset_text.to_string();
                                self.save_config_async();
                            }
                        }
                    });
                    ui.add_space(6.0);
                    if ui
                        .add(
                            egui::TextEdit::multiline(&mut self.config.ai.commit_prompt)
                                .desired_rows(5)
                                .desired_width(f32::INFINITY)
                                .font(FontId::monospace(11.5)),
                        )
                        .changed()
                    {
                        self.mark_config_dirty(ctx);
                    }
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(tr.pref_ai_reword_prompt)
                            .strong()
                            .size(13.0),
                    );
                    ui.add_space(4.0);
                    if ui
                        .add(
                            egui::TextEdit::multiline(&mut self.config.ai.reword_prompt)
                                .desired_rows(4)
                                .desired_width(f32::INFINITY)
                                .font(FontId::monospace(11.5)),
                        )
                        .changed()
                    {
                        self.mark_config_dirty(ctx);
                    }
                });
            });
    }

    pub(crate) fn render_pref_ai_conflict_prompt(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
    ) {
        let tr = self.config.i18n();
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(tr.prefs_page_ai_conflict_prompt)
                                .strong()
                                .size(13.5),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button(tr.cs_reset_default_prompt).clicked() {
                                self.config.ai.conflict_prompt = cg_core::default_conflict_prompt();
                                self.save_config_async();
                            }
                        });
                    });
                    ui.add_space(6.0);
                    if ui
                        .add(
                            egui::TextEdit::multiline(&mut self.config.ai.conflict_prompt)
                                .desired_rows(7)
                                .desired_width(f32::INFINITY)
                                .font(FontId::monospace(11.5)),
                        )
                        .changed()
                    {
                        self.mark_config_dirty(ctx);
                    }
                });
            });
    }
}
