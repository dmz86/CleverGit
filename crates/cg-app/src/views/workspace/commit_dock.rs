use cg_core::{AiSettings, I18n};
use eframe::egui::{self, Align, CornerRadius, FontFamily, FontId, Layout, Pos2, RichText, Sense, Stroke, Vec2};

use crate::app::CleverGitApp;
use crate::icons::{UtilityIconKind, paint_utility_icon};
use crate::state::{PreferencePage, WorkspaceTile, can_execute_commit};
use crate::theme::fonts::measure_text_width;
use crate::theme::palette::{dock_header_bg, on_accent, on_dark_badge, panel_border_color};
use crate::theme::to_color32;
use crate::views::workspace::commit_ergonomics::{
    apply_commit_template_if_empty, apply_conventional_prefix, format_full_commit_message,
    is_message_empty_or_untouched_template,
};
use crate::widgets::splitter::{
    measure_button_width, render_tile_header_grip, tile_header_chrome_w,
};
use crate::widgets::{apply_accessible_button, paint_focus_ring};

struct CommitHeaderPlan<'a> {
    ai_label: &'a str,
    title_max: f32,
    wrap_tools_row: bool,
    ai_on_row1: bool,
}

fn compute_commit_header_plan<'a>(
    ui: &egui::Ui,
    dock_w: f32,
    tr: &'a I18n,
    ai_busy: bool,
) -> CommitHeaderPlan<'a> {
    let chrome_w = tile_header_chrome_w(ui);
    let title_font = FontId::new(12.0, FontFamily::Proportional);
    let title_natural_w = measure_text_width(ui, title_font, tr.panel_commit_short) + 8.0;
    let left_natural_w = chrome_w + title_natural_w;

    let hist_w = measure_button_width(ui, tr.commit_history, None);
    let prompt_w = measure_button_width(ui, tr.commit_prompt, None);
    let ai_font = FontId::new(11.0, FontFamily::Proportional);
    let compact_ai = if ai_busy { "AI..." } else { "AI" };
    let full_ai = if ai_busy { "AI..." } else { tr.commit_ai_compose };
    let ai_full_w = 18.0 + measure_text_width(ui, ai_font.clone(), full_ai) + 8.0;
    let ai_short_w = 18.0 + measure_text_width(ui, ai_font, compact_ai) + 8.0;
    let spinner_w = if ai_busy { 24.0 } else { 0.0 };
    let spacing = 4.0;

    let row1_full_w = ai_full_w + spinner_w + spacing + prompt_w + spacing + hist_w;
    let row1_short_w = ai_short_w + spinner_w + spacing + prompt_w + spacing + hist_w;

    if left_natural_w + row1_full_w <= dock_w {
        CommitHeaderPlan {
            ai_label: full_ai,
            title_max: title_natural_w,
            wrap_tools_row: false,
            ai_on_row1: true,
        }
    } else if left_natural_w + row1_short_w <= dock_w {
        let title_max = (dock_w - chrome_w - row1_short_w).clamp(24.0, title_natural_w);
        CommitHeaderPlan {
            ai_label: compact_ai,
            title_max,
            wrap_tools_row: false,
            ai_on_row1: true,
        }
    } else if left_natural_w + ai_short_w + spinner_w <= dock_w {
        let title_max = (dock_w - chrome_w - ai_short_w - spinner_w).clamp(24.0, title_natural_w);
        CommitHeaderPlan {
            ai_label: compact_ai,
            title_max,
            wrap_tools_row: true,
            ai_on_row1: true,
        }
    } else {
        let title_max = (dock_w - chrome_w).clamp(24.0, title_natural_w);
        CommitHeaderPlan {
            ai_label: compact_ai,
            title_max,
            wrap_tools_row: true,
            ai_on_row1: false,
        }
    }
}

impl CleverGitApp {
    /// Render the Obsidian Studio `Commit` dock tile (responsive down to ~245px width).
    pub(crate) fn render_smartgit_commit_dock(&mut self, ui: &mut egui::Ui, height: f32) {
        self.maybe_request_commit_ergonomics(ui.ctx());
        if let Some(ref tpl) = self.selection.commit_template_text {
            ui.ctx().data_mut(|d| {
                d.insert_temp(egui::Id::new("cg_untouched_commit_tpl"), tpl.clone());
            });
        }
        let msg_snapshot = self.selection.commit_message.clone();
        self.parity.ensure_spell_checked(
            &msg_snapshot,
            &self.config.spell_check,
            self.config.language.resolve(),
        );
        let tr = self.config.i18n();
        let border_col = panel_border_color(&self.palette);
        let header_bg = dock_header_bg(&self.palette);

        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_primary))
            .stroke(Stroke::new(1.0, border_col))
            .show(ui, |ui| {
                let w = ui.available_width();
                ui.set_min_width(w);
                ui.set_max_width(w);
                ui.set_min_height(height);
                ui.set_max_height(height);

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let header_h = self.render_commit_dock_header(ui, w, header_bg, tr);
                    let err_h = self.render_commit_ai_error_banner(ui, tr);
                    let footer_h = self.render_commit_dock_footer_height_hint(w);
                    let chips_h = if height >= (header_h + err_h + footer_h + 95.0).max(175.0) {
                        self.render_commit_conventional_chips(ui);
                        26.0
                    } else {
                        0.0
                    };
                    let min_editor_h = if height < 210.0 { 18.0 } else { 24.0 };
                    let editor_h =
                        (height - header_h - err_h - chips_h - footer_h - 14.0).max(min_editor_h);
                    self.render_commit_dock_editor(ui, editor_h, tr);
                    self.render_commit_dock_footer(ui, w, header_bg, tr);
                });
            });
    }

    fn render_commit_ai_error_banner(&mut self, ui: &mut egui::Ui, tr: &'static I18n) -> f32 {
        let Some(err) = self.selection.ai_compose_error.clone() else {
            return 0.0;
        };
        let rose = to_color32(self.palette.accent_rose);
        let mut dismiss = false;
        let resp = egui::Frame::NONE
            .fill(rose.gamma_multiply(0.15))
            .stroke(Stroke::new(1.0, rose))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(egui::Margin::symmetric(8, 3))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(RichText::new(&err).size(11.0).color(rose)).truncate())
                        .on_hover_text(&err);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button(tr.status_dismiss).clicked() {
                            dismiss = true;
                        }
                    });
                });
            });
        if dismiss {
            self.selection.ai_compose_error = None;
        }
        resp.response.rect.height() + 2.0
    }

    fn render_commit_dock_header(
        &mut self,
        ui: &mut egui::Ui,
        dock_w: f32,
        header_bg: egui::Color32,
        tr: &'static I18n,
    ) -> f32 {
        let ai_busy = self.jobs.is_ai_busy();
        let plan = compute_commit_header_plan(ui, dock_w, tr, ai_busy);
        let frame_resp = egui::Frame::NONE
            .fill(header_bg)
            .inner_margin(egui::Margin::symmetric(8, 3))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    render_tile_header_grip(
                        ui,
                        &mut self.layout_state,
                        &self.palette,
                        self.config.active_perspective,
                        WorkspaceTile::Commit,
                        tr.panel_commit_short,
                        plan.title_max,
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if !plan.wrap_tools_row {
                            self.render_commit_history_menu(ui, tr);
                            self.render_commit_prompt_menu(ui, tr);
                        }
                        if plan.ai_on_row1 {
                            self.render_commit_ai_button(ui, plan.ai_label, ai_busy, tr);
                            if ai_busy {
                                ui.spinner();
                            }
                        }
                    });
                });

                if plan.wrap_tools_row {
                    ui.add_space(2.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if !plan.ai_on_row1 {
                            self.render_commit_ai_button(ui, plan.ai_label, ai_busy, tr);
                            if ai_busy {
                                ui.spinner();
                            }
                        }
                        self.render_commit_prompt_menu(ui, tr);
                        self.render_commit_history_menu(ui, tr);
                    });
                }
            });
        frame_resp.response.rect.height()
    }

    fn render_commit_ai_button(
        &mut self,
        ui: &mut egui::Ui,
        label: &str,
        ai_busy: bool,
        tr: &'static I18n,
    ) {
        let font = FontId::new(11.0, FontFamily::Proportional);
        let btn_w = 18.0 + measure_text_width(ui, font.clone(), label) + 8.0;
        let resp = ui
            .add_enabled_ui(!ai_busy, |ui| {
                ui.allocate_exact_size(Vec2::new(btn_w, 20.0), Sense::click()).1
            })
            .inner;
        let rect = resp.rect;
        let fill = if ai_busy {
            to_color32(self.palette.bg_elevated)
        } else {
            to_color32(self.palette.accent_indigo)
        };
        ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
        let fg = on_dark_badge(&self.palette);
        paint_utility_icon(
            ui.painter(),
            Pos2::new(rect.left() + 9.0, rect.center().y),
            11.0,
            UtilityIconKind::Sparkles,
            fg,
            fill,
        );
        ui.painter().text(
            Pos2::new(rect.left() + 18.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            font,
            fg,
        );
        let acc_label = format!(
            "{} ({})",
            tr.commit_ai_compose,
            self.config.ai.provider.label()
        );
        apply_accessible_button(&resp, &acc_label, None, !ai_busy);
        if !ai_busy && resp.has_focus() {
            paint_focus_ring(ui, rect, CornerRadius::same(4), &self.palette);
        }
        let tip = format!(
            "{}: {} [{}]",
            tr.commit_ai_compose,
            self.config.ai.provider.label(),
            self.config.ai.model
        );
        if resp.on_hover_text(tip).clicked() && !ai_busy {
            let ctx = ui.ctx().clone();
            self.spawn_ai_compose(&ctx);
        }
    }

    fn render_commit_history_menu(&mut self, ui: &mut egui::Ui, tr: &'static I18n) {
        let ai_busy = self.jobs.is_ai_busy();
        ui.menu_button(tr.commit_history, |ui| {
            ui.label(RichText::new(tr.commit_recent_msgs).strong().size(11.5));
            for c in self.snapshot.commits.iter().take(6) {
                if ui.button(&c.subject).clicked() {
                    self.selection.commit_message = format_full_commit_message(c);
                    ui.close_menu();
                }
            }
            ui.separator();
            if ui
                .add_enabled(!ai_busy, egui::Button::new(tr.commit_ai_reword))
                .clicked()
            {
                let ctx = ui.ctx().clone();
                ui.close_menu();
                self.spawn_ai_reword(&ctx);
            }
            if ui.button(tr.commit_ai_settings).clicked() {
                ui.close_menu();
                self.modals.selected_pref_page = PreferencePage::AiProviderConnection;
                self.modals.show_settings_modal = true;
            }
        });
    }

    fn render_commit_prompt_menu(&mut self, ui: &mut egui::Ui, tr: &'static I18n) {
        ui.menu_button(tr.commit_prompt, |ui| {
            ui.set_min_width(340.0);
            ui.label(RichText::new(tr.commit_ai_custom_prompt).strong().size(11.5));
            ui.horizontal_wrapped(|ui| {
                for &(preset_label, preset_text) in AiSettings::commit_prompt_presets() {
                    if ui
                        .selectable_label(self.config.ai.commit_prompt == preset_text, preset_label)
                        .clicked()
                    {
                        self.config.ai.commit_prompt = preset_text.to_string();
                        self.save_config_async();
                    }
                }
            });
            if ui
                .add(
                    egui::TextEdit::multiline(&mut self.config.ai.commit_prompt)
                        .desired_rows(3)
                        .desired_width(330.0)
                        .font(FontId::monospace(11.0)),
                )
                .changed()
            {
                self.mark_config_dirty(ui.ctx());
            }
            ui.horizontal(|ui| {
                if ui.small_button(tr.commit_generate_now).clicked() {
                    self.save_config_async();
                    let ctx = ui.ctx().clone();
                    ui.close_menu();
                    self.spawn_ai_compose(&ctx);
                }
                if ui.small_button(tr.commit_full_ai_settings).clicked() {
                    ui.close_menu();
                    self.modals.selected_pref_page = PreferencePage::AiProviderConnection;
                    self.modals.show_settings_modal = true;
                }
            });
        });
    }

    fn render_commit_conventional_chips(&mut self, ui: &mut egui::Ui) {
        let subj_len = self
            .selection
            .commit_message
            .lines()
            .next()
            .map_or(0, |l| l.chars().count());
        let (pill_txt, pill_col) = if subj_len > 72 {
            (
                format!(">72 ({subj_len})"),
                to_color32(self.palette.accent_amber),
            )
        } else if subj_len > 50 {
            (
                format!("{subj_len}/72"),
                to_color32(self.palette.wt_index_modified),
            )
        } else {
            (
                format!("{subj_len}/50"),
                to_color32(self.palette.text_muted),
            )
        };
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(6, 2))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for prefix in ["feat:", "fix:", "refactor:"] {
                        let active = self
                            .selection
                            .commit_message
                            .trim_start_matches([' ', '\t'])
                            .starts_with(prefix);
                        let resp = ui.selectable_label(
                            active,
                            RichText::new(prefix)
                                .monospace()
                                .size(10.5)
                                .color(to_color32(self.palette.text_muted)),
                        );
                        apply_accessible_button(&resp, prefix, Some(active), true);
                        if resp.has_focus() {
                            paint_focus_ring(ui, resp.rect, CornerRadius::same(4), &self.palette);
                        }
                        if resp.clicked() && !active {
                            self.selection.commit_message =
                                apply_conventional_prefix(&self.selection.commit_message, prefix);
                        }
                    }
                    if ui.available_width() >= 54.0 {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            egui::Frame::NONE
                                .fill(pill_col.gamma_multiply(0.14))
                                .corner_radius(CornerRadius::same(3))
                                .inner_margin(egui::Margin::symmetric(5, 1))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(pill_txt)
                                            .monospace()
                                            .size(10.0)
                                            .color(pill_col),
                                    );
                                });
                        });
                    }
                });
            });
    }

    fn render_commit_dock_editor(&mut self, ui: &mut egui::Ui, editor_h: f32, tr: &'static I18n) {
        let font = FontId::new(12.0, FontFamily::Monospace);
        let text_col = to_color32(self.palette.text_primary);
        let err_col = to_color32(self.palette.accent_rose);
        let spell_active = self.config.spell_check.enabled && self.parity.spell_checker.is_active();
        let misspelled = if spell_active && !self.parity.misspelled_words.is_empty() {
            self.parity.misspelled_words.clone()
        } else {
            Vec::new()
        };
        let mut layouter = |ui: &egui::Ui, text: &str, wrap_width: f32| {
            let job = build_commit_spell_layout_job(
                text,
                font.clone(),
                text_col,
                err_col,
                &misspelled,
                wrap_width,
            );
            ui.fonts(|f| f.layout_job(job))
        };

        let mut submit_ctrl_enter = false;
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(6, 3))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("wt_commit_msg_scroll")
                    .max_height(editor_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let editor_id = ui.make_persistent_id("wt_commit_msg_editor");
                        if ui.memory(|m| m.has_focus(editor_id))
                            && ui.input_mut(|i| {
                                i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter)
                                    || i.consume_key(egui::Modifiers::CTRL, egui::Key::Enter)
                            })
                        {
                            submit_ctrl_enter = true;
                        }
                        let te_resp = ui.add_sized(
                            Vec2::new(ui.available_width(), (editor_h - 4.0).max(16.0)),
                            egui::TextEdit::multiline(&mut self.selection.commit_message)
                                .id(editor_id)
                                .font(FontId::new(12.0, FontFamily::Monospace))
                                .layouter(&mut layouter)
                                .frame(false)
                                .hint_text(tr.hint_commit_message),
                        );
                        if !submit_ctrl_enter
                            && te_resp.has_focus()
                            && ui.input_mut(|i| {
                                i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter)
                                    || i.consume_key(egui::Modifiers::CTRL, egui::Key::Enter)
                            })
                        {
                            submit_ctrl_enter = true;
                        }
                        te_resp.widget_info(|| {
                            let mut info = egui::WidgetInfo::new(egui::WidgetType::TextEdit);
                            info.label = Some(tr.dock_commit.to_string());
                            info.current_text_value = Some(self.selection.commit_message.clone());
                            info
                        });
                    });
            });

        if submit_ctrl_enter
            && can_execute_commit(
                self.config.active_repo_path.is_some(),
                self.snapshot.staged_count(),
                self.selection.commit_amend,
                self.selection.commit_allow_empty,
                &self.selection.commit_message,
            )
            && let Some(repo) = self.config.active_repo_path.clone()
        {
            let msg = self.selection.commit_message.trim().to_string();
            let ctx = ui.ctx().clone();
            ctx.data_mut(|d| d.remove_temp::<String>(egui::Id::new("cg_amend_autoloaded_msg")));
            self.dispatch_commit_with_ergonomics(&ctx, repo, msg);
        }
    }

    fn render_commit_dock_footer_height_hint(&self, dock_w: f32) -> f32 {
        let nothing_staged = self.snapshot.staged_count() == 0
            && !self.selection.commit_amend
            && !self.selection.commit_allow_empty;
        let empty_msg = self.selection.commit_message.trim().is_empty();
        let base = if dock_w < 460.0 && (nothing_staged || empty_msg) {
            50.0
        } else {
            32.0
        };
        let extras_h = if dock_w - 16.0 < 310.0 || dock_w >= 450.0 {
            24.0
        } else {
            44.0
        };
        let spell_h = if self.config.spell_check.enabled
            && self.parity.spell_checker.is_active()
            && !self.parity.misspelled_words.is_empty()
        {
            22.0
        } else {
            0.0
        };
        base + extras_h + spell_h
    }

    fn handle_amend_toggle_message(&mut self, ctx: &egui::Context) {
        let amend_id = egui::Id::new("cg_amend_autoloaded_msg");
        if self.selection.commit_amend {
            if is_message_empty_or_untouched_template(
                ctx,
                &self.selection.commit_message,
                self.selection.commit_template_text.as_deref(),
            ) && let Some(head) = self.snapshot.commits.first()
            {
                let full_msg = format_full_commit_message(head);
                ctx.data_mut(|d| d.insert_temp(amend_id, full_msg.clone()));
                self.selection.commit_message = full_msg;
            }
        } else {
            let autoloaded: Option<String> = ctx.data_mut(|d| d.remove_temp::<String>(amend_id));
            if autoloaded.is_some_and(|auto_msg| self.selection.commit_message == auto_msg) {
                self.selection.commit_message.clear();
                if let Some(ref tpl) = self.selection.commit_template_text {
                    apply_commit_template_if_empty(&mut self.selection.commit_message, false, tpl);
                }
            }
        }
    }

    fn render_commit_dock_footer(
        &mut self,
        ui: &mut egui::Ui,
        dock_w: f32,
        header_bg: egui::Color32,
        tr: &'static I18n,
    ) {
        let has_repo = self.config.active_repo_path.is_some();
        let staged_count = self.snapshot.staged_count();
        let nothing_staged =
            staged_count == 0 && !self.selection.commit_amend && !self.selection.commit_allow_empty;
        let empty_message = self.selection.commit_message.trim().is_empty();
        let can_commit = can_execute_commit(
            has_repo,
            staged_count,
            self.selection.commit_amend,
            self.selection.commit_allow_empty,
            &self.selection.commit_message,
        );

        egui::Frame::NONE
            .fill(header_bg)
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                if dock_w < 460.0 && (nothing_staged || empty_message) {
                    let (warn_txt, warn_col) = if nothing_staged {
                        (tr.commit_warn_nothing_staged, to_color32(self.palette.accent_amber))
                    } else {
                        (tr.commit_warn_empty_message, to_color32(self.palette.text_muted))
                    };
                    ui.add(egui::Label::new(RichText::new(warn_txt).size(10.5).color(warn_col)).truncate());
                }

                let ctx = ui.ctx().clone();
                self.render_commit_parity_extras(ui, &ctx, tr);
                ui.horizontal(|ui| {
                    if ui
                        .checkbox(&mut self.selection.commit_amend, tr.chk_amend)
                        .on_hover_text(tr.chk_amend)
                        .changed()
                    {
                        self.handle_amend_toggle_message(&ctx);
                    }

                    if dock_w >= 460.0 && (nothing_staged || empty_message) {
                        let reserve_cta_w = 104.0f32;
                        let hint_max_w = (ui.available_width() - reserve_cta_w).max(32.0);
                        let (warn_txt, warn_col) = if nothing_staged {
                            (tr.commit_warn_nothing_staged, to_color32(self.palette.accent_amber))
                        } else {
                            (tr.commit_warn_empty_message, to_color32(self.palette.text_muted))
                        };
                        ui.allocate_ui_with_layout(
                            Vec2::new(hint_max_w, 18.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(warn_txt).size(10.5).color(warn_col),
                                    )
                                    .truncate(),
                                );
                            },
                        );
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let cta_label = if staged_count > 0 && dock_w >= 260.0 {
                            format!("{} ({staged_count})", tr.btn_commit)
                        } else {
                            tr.btn_commit.to_string()
                        };
                        let cta_text = RichText::new(cta_label)
                            .strong()
                            .size(11.5)
                            .color(if can_commit {
                                on_accent(&self.palette)
                            } else {
                                to_color32(self.palette.text_muted)
                            });
                        let mut btn = egui::Button::new(cta_text).corner_radius(CornerRadius::same(5));
                        if can_commit {
                            btn = btn.fill(to_color32(self.palette.accent));
                        }
                        let commit_btn = ui.add_enabled(can_commit, btn).on_disabled_hover_text(
                            if nothing_staged {
                                tr.commit_warn_nothing_staged
                            } else {
                                tr.commit_warn_empty_message
                            },
                        );
                        let acc_cta = format!("{} ({staged_count})", tr.btn_commit);
                        apply_accessible_button(&commit_btn, &acc_cta, None, can_commit);
                        if can_commit && commit_btn.has_focus() {
                            paint_focus_ring(ui, commit_btn.rect, CornerRadius::same(5), &self.palette);
                        }
                        if commit_btn.clicked()
                            && let Some(repo) = self.config.active_repo_path.clone()
                        {
                            let msg = self.selection.commit_message.trim().to_string();
                            let ctx = ui.ctx().clone();
                            ctx.data_mut(|d| {
                                d.remove_temp::<String>(egui::Id::new("cg_amend_autoloaded_msg"));
                            });
                            self.dispatch_commit_with_ergonomics(&ctx, repo, msg);
                        }
                    });
                });
            });
    }
}

fn build_commit_spell_layout_job(
    text: &str,
    font: FontId,
    text_col: egui::Color32,
    err_col: egui::Color32,
    misspelled: &[cg_core::MisspelledWord],
    wrap_width: f32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let normal_fmt = egui::TextFormat {
        font_id: font.clone(),
        color: text_col,
        ..Default::default()
    };
    let err_fmt = egui::TextFormat {
        font_id: font,
        color: text_col,
        background: err_col.gamma_multiply(0.14),
        underline: Stroke::new(1.5, err_col),
        ..Default::default()
    };

    let mut cursor = 0usize;
    for miss in misspelled {
        if miss.start < cursor
            || miss.end > text.len()
            || !text.is_char_boundary(miss.start)
            || !text.is_char_boundary(miss.end)
        {
            continue;
        }
        if miss.start > cursor {
            job.append(&text[cursor..miss.start], 0.0, normal_fmt.clone());
        }
        if miss.end > miss.start {
            job.append(&text[miss.start..miss.end], 0.0, err_fmt.clone());
        }
        cursor = miss.end;
    }
    if cursor < text.len() {
        job.append(&text[cursor..], 0.0, normal_fmt);
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn footer_height_hint_aligns_with_inner_310_threshold() {
        let app = CleverGitApp::new_for_test(cg_core::WorkspaceConfig::default());
        let h_315 = app.render_commit_dock_footer_height_hint(315.0);
        let h_330 = app.render_commit_dock_footer_height_hint(330.0);
        assert!(
            h_315 < h_330 && (h_330 - h_315 - 20.0).abs() < 0.01,
            "expected single-row 24.0 vs wrapped 44.0 extras (delta 20.0), got h_315={h_315}, h_330={h_330}"
        );
    }
}
