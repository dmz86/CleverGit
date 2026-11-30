use eframe::egui;

use crate::app::CleverGitApp;
use crate::theme::palette::panel_border_color;
use crate::theme::to_color32;

impl CleverGitApp {
    pub(crate) fn render_custom_ai_result_modal(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let title = if self.parity.custom_ai_result_title.is_empty() {
            format!("{} - CleverGit", tr.dg_ai_explain)
        } else {
            format!("{} - CleverGit", self.parity.custom_ai_result_title)
        };
        let open_seq_id = egui::Id::new(("cg_vp_open_seq", "cg_ai_markdown_result_window"));
        let frame_seq = ctx
            .data(|d| d.get_temp::<u64>(egui::Id::new("cg_modals_frame_seq")))
            .unwrap_or(0);
        let viewport_id = egui::ViewportId::from_hash_of("clevergit_ai_markdown_result_window");
        let builder = egui::ViewportBuilder::default()
            .with_title(title.clone())
            .with_app_id("clevergit")
            .with_icon(crate::icons::shared_app_icon())
            .with_inner_size([680.0, 480.0])
            .with_min_inner_size([420.0, 260.0]);

        ctx.show_viewport_immediate(viewport_id, builder, |vp_ctx, class| {
            let close_req = vp_ctx.input(|i| i.viewport().close_requested());
            let esc_close = !vp_ctx.memory(|m| m.any_popup_open())
                && vp_ctx.input(|i| i.key_pressed(egui::Key::Escape));
            if close_req || esc_close {
                self.parity.custom_ai_result_open = false;
                vp_ctx.data_mut(|d| d.remove::<u64>(open_seq_id));
                return;
            }
            let prev_seq = vp_ctx.data(|d| d.get_temp::<u64>(open_seq_id));
            let was_open = if frame_seq > 0 {
                prev_seq == Some(frame_seq.wrapping_sub(1))
            } else {
                prev_seq.is_some()
            };
            vp_ctx.data_mut(|d| d.insert_temp(open_seq_id, frame_seq));
            if !was_open {
                vp_ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            if class == egui::ViewportClass::Embedded {
                let mut open = self.parity.custom_ai_result_open;
                egui::Window::new(title.clone())
                    .id(egui::Id::new("cg_ai_markdown_result_embedded"))
                    .collapsible(false)
                    .resizable(true)
                    .default_size(egui::Vec2::new(640.0, 440.0))
                    .open(&mut open)
                    .show(vp_ctx, |ui| {
                        self.render_ai_result_body_and_footer(ui, vp_ctx, tr);
                    });
                self.parity.custom_ai_result_open = open;
                return;
            }

            let border_col = panel_border_color(&self.palette);
            let mut close_now = false;
            egui::TopBottomPanel::bottom("ai_md_result_bottom_bar")
                .exact_height(40.0)
                .frame(
                    egui::Frame::NONE
                        .fill(to_color32(self.palette.bg_secondary))
                        .stroke(egui::Stroke::new(1.0, border_col))
                        .inner_margin(egui::Margin::symmetric(14, 8)),
                )
                .show(vp_ctx, |ui| {
                    close_now = self.render_ai_result_footer_row(ui, vp_ctx, tr);
                });

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::NONE
                        .fill(to_color32(self.palette.bg_primary))
                        .inner_margin(egui::Margin::symmetric(16, 14)),
                )
                .show(vp_ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("custom_ai_result_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            self.render_ai_result_content(ui);
                        });
                });

            if close_now {
                self.parity.custom_ai_result_open = false;
            }
        });
    }

    fn render_ai_result_body_and_footer(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static cg_core::I18n,
    ) {
        egui::ScrollArea::vertical()
            .id_salt("custom_ai_result_scroll_emb")
            .max_height(360.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.render_ai_result_content(ui);
            });
        ui.add_space(8.0);
        if self.render_ai_result_footer_row(ui, ctx, tr) {
            self.parity.custom_ai_result_open = false;
        }
    }

    fn render_ai_result_content(&mut self, ui: &mut egui::Ui) {
        if self.parity.custom_ai_result_raw_mode {
            ui.add(
                egui::TextEdit::multiline(&mut self.parity.custom_ai_result_body)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(f32::INFINITY)
                    .desired_rows(18),
            );
        } else {
            crate::widgets::markdown::render_markdown(
                ui,
                &self.parity.custom_ai_result_body,
                13.0,
                &self.palette,
            );
        }
    }

    fn render_ai_result_footer_row(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static cg_core::I18n,
    ) -> bool {
        let mut close_now = false;
        ui.horizontal(|ui| {
            if ui
                .selectable_label(!self.parity.custom_ai_result_raw_mode, "Markdown")
                .clicked()
            {
                self.parity.custom_ai_result_raw_mode = false;
            }
            if ui
                .selectable_label(self.parity.custom_ai_result_raw_mode, "Raw")
                .clicked()
            {
                self.parity.custom_ai_result_raw_mode = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tr.btn_close).clicked() {
                    close_now = true;
                }
                if self.parity.custom_ai_result_allow_commit_use
                    && ui.button(tr.btn_commit).clicked()
                {
                    self.selection.commit_message = self.parity.custom_ai_result_body.clone();
                    close_now = true;
                }
                if ui.button("Copy").clicked() {
                    ctx.copy_text(self.parity.custom_ai_result_body.clone());
                    self.report_engine_ok(format!("{}: OK", tr.dg_ai_explain));
                }
            });
        });
        close_now
    }
}
