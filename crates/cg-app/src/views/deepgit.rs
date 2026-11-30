use cg_core::I18n;
use eframe::egui::{
    self, CornerRadius, FontFamily, FontId, Key, RichText, Sense, Stroke, StrokeKind, Vec2,
};

use crate::app::CleverGitApp;
use crate::theme::fonts::measure_text_width;
use crate::theme::palette::{on_accent, on_dark_badge, panel_border_color};
use crate::theme::to_color32;
use crate::widgets::{apply_accessible_button, paint_focus_ring};

pub(crate) fn is_synthetic_uncommitted_oid(oid: &str) -> bool {
    oid.is_empty() || oid == "HEAD" || oid.chars().all(|c| c == '0')
}

impl CleverGitApp {
    pub(crate) fn render_deepgit_perspective(&mut self, ui: &mut egui::Ui) {
        let tr = self.config.i18n();
        let ctx = ui.ctx().clone();
        if self.selection.deepgit_file_path.trim().is_empty() {
            let auto_file = self
                .selection
                .selected_file_path
                .clone()
                .filter(|p| {
                    !p.trim().is_empty()
                        && self.snapshot.files.iter().any(|f| {
                            &f.path == p && f.worktree_status != cg_git::FileChangeKind::Untracked
                        })
                })
                .or_else(|| {
                    self.snapshot
                        .files
                        .iter()
                        .find(|f| f.worktree_status != cg_git::FileChangeKind::Untracked)
                        .map(|f| f.path.clone())
                })
                .or_else(|| self.snapshot.files.first().map(|f| f.path.clone()));
            if let Some(first_path) = auto_file {
                self.selection.deepgit_file_path = first_path;
                self.request_refresh_deepgit(&ctx);
            }
        }
        self.render_deepgit_toolbar(ui, &ctx, tr);
        ui.add_space(4.0);

        let avail = ui.available_rect_before_wrap();
        if avail.width() < 40.0 || avail.height() < 40.0 {
            return;
        }
        let dg_gen = self.caches.deepgit_generation;
        self.caches
            .deepgit_blame_metrics
            .ensure_updated(&self.selection.blame_entries, dg_gen);

        if !self.selection.deepgit_investigate_mode {
            self.render_deepgit_blame_mode(ui, &ctx, avail, tr);
        } else {
            self.render_deepgit_investigate_mode(ui, &ctx, avail, dg_gen, tr);
        }
        ui.advance_cursor_after_rect(avail);
    }

    pub(crate) fn jump_to_commit_from_deepgit(&mut self, ctx: &egui::Context, oid: &str) {
        if is_synthetic_uncommitted_oid(oid) {
            self.modals.status_toast = self.config.i18n().dg_uncommitted_head_err.to_string();
            self.modals.toast_is_error = false;
            return;
        }
        self.request_select_commit(ctx, oid);
        self.reveal_commit_in_log(ctx, oid);
    }

    fn render_deepgit_toolbar(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let border_col = panel_border_color(&self.palette);
        let accent = to_color32(self.palette.accent);
        let indigo = to_color32(self.palette.accent_indigo);
        let bg = to_color32(self.palette.bg_secondary);

        egui::Frame::NONE
            .fill(bg)
            .stroke(Stroke::new(1.0, border_col))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                    let blame_active = !self.selection.deepgit_investigate_mode;
                    if self
                        .paint_deepgit_mode_pill(ui, tr.dg_blame_heatmap, blame_active, accent)
                        .clicked()
                    {
                        self.selection.deepgit_investigate_mode = false;
                        self.mark_config_dirty(ctx);
                    }
                    if self
                        .paint_deepgit_mode_pill(
                            ui,
                            tr.dg_investigate_chain,
                            self.selection.deepgit_investigate_mode,
                            accent,
                        )
                        .clicked()
                    {
                        self.selection.deepgit_investigate_mode = true;
                        self.request_refresh_deepgit(ctx);
                        self.mark_config_dirty(ctx);
                    }

                    ui.separator();
                    ui.label(RichText::new(tr.cs_file_label).strong().size(11.5));
                    self.render_deepgit_file_picker(ui, ctx);

                    let max_line = self.selection.blame_entries.len().max(1);
                    if self.selection.deepgit_investigate_mode {
                        ui.separator();
                        ui.label(RichText::new(tr.dg_lines_label).size(11.5));
                        let r1 = ui.add(
                            egui::DragValue::new(&mut self.selection.deepgit_start_line)
                                .range(1..=max_line),
                        );
                        ui.label("-");
                        let r2 = ui.add(
                            egui::DragValue::new(&mut self.selection.deepgit_end_line)
                                .range(1..=max_line),
                        );
                        if (r1.changed() || r2.changed())
                            && self.selection.deepgit_end_line < self.selection.deepgit_start_line
                        {
                            self.selection.deepgit_end_line = self.selection.deepgit_start_line;
                        }
                        let trace_btn = ui.add(
                            egui::Button::new(
                                RichText::new(tr.dg_trace_origin)
                                    .strong()
                                    .color(on_dark_badge(&self.palette)),
                            )
                            .fill(indigo)
                            .corner_radius(CornerRadius::same(5)),
                        );
                        apply_accessible_button(&trace_btn, tr.dg_trace_origin, None, true);
                        if trace_btn.has_focus() {
                            paint_focus_ring(ui, trace_btn.rect, CornerRadius::same(5), &self.palette);
                        }
                        if trace_btn.clicked() {
                            self.request_refresh_deepgit(ctx);
                            self.modals.status_toast = format!(
                                "{} {}:{}..{}",
                                tr.dg_trace_origin,
                                self.selection.deepgit_file_path,
                                self.selection.deepgit_start_line,
                                self.selection.deepgit_end_line
                            );
                        }
                    } else {
                        let trace_lbl = format!(
                            "{} (L{}..L{})",
                            tr.dg_trace_origin,
                            self.selection.deepgit_start_line,
                            self.selection.deepgit_end_line
                        );
                        let trace_btn = ui.add(
                            egui::Button::new(
                                RichText::new(&trace_lbl)
                                    .strong()
                                    .color(on_dark_badge(&self.palette)),
                            )
                            .fill(indigo)
                            .corner_radius(CornerRadius::same(5)),
                        );
                        apply_accessible_button(&trace_btn, &trace_lbl, None, true);
                        if trace_btn.has_focus() {
                            paint_focus_ring(ui, trace_btn.rect, CornerRadius::same(5), &self.palette);
                        }
                        if trace_btn.clicked() {
                            self.selection.deepgit_investigate_mode = true;
                            self.request_refresh_deepgit(ctx);
                            self.mark_config_dirty(ctx);
                        }
                    }
                });
            });
    }

    fn render_deepgit_file_picker(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let file_w = (ui.available_width() * 0.22).clamp(100.0, 185.0);
        let file_resp = ui.add(
            egui::TextEdit::singleline(&mut self.selection.deepgit_file_path)
                .hint_text(tr.dg_path_filter_hint)
                .desired_width(file_w),
        );
        if file_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            self.request_refresh_deepgit(ctx);
        }

        if !self.snapshot.files.is_empty() {
            let candidates =
                deepgit_picker_candidates(&self.snapshot.files, &self.selection.deepgit_file_path);
            let cur_short = self
                .selection
                .deepgit_file_path
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(tr.dg_pick_file);
            let mut chosen: Option<String> = None;
            egui::ComboBox::from_id_salt("deepgit_file_picker_combo")
                .selected_text(if cur_short.is_empty() { tr.dg_pick_file } else { cur_short })
                .width(125.0)
                .height(220.0)
                .show_ui(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("deepgit_file_picker_scroll")
                        .max_height(200.0)
                        .auto_shrink([false, false])
                        .show_rows(ui, 20.0, candidates.len(), |ui, row_range| {
                            for idx in row_range {
                                let p = &candidates[idx];
                                let sel = p == &self.selection.deepgit_file_path;
                                if ui.selectable_label(sel, p).clicked() {
                                    chosen = Some(p.clone());
                                }
                            }
                        });
                });
            if let Some(new_path) = chosen {
                self.selection.deepgit_file_path = new_path;
                self.request_refresh_deepgit(ctx);
            }
        }
    }

    fn paint_deepgit_mode_pill(
        &self,
        ui: &mut egui::Ui,
        label: &str,
        active: bool,
        accent: egui::Color32,
    ) -> egui::Response {
        let font = FontId::new(11.5, FontFamily::Proportional);
        let w = measure_text_width(ui, font.clone(), label) + 20.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::click());
        let fill = if active {
            accent
        } else if resp.hovered() {
            to_color32(self.palette.hover_bg)
        } else {
            to_color32(self.palette.bg_elevated)
        };
        ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
        if !active {
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(6),
                Stroke::new(1.0, panel_border_color(&self.palette)),
                StrokeKind::Inside,
            );
        }
        let fg = if active {
            on_accent(&self.palette)
        } else {
            to_color32(self.palette.text_primary)
        };
        ui.painter()
            .text(rect.center(), egui::Align2::CENTER_CENTER, label, font, fg);
        apply_accessible_button(&resp, label, Some(active), true);
        if resp.has_focus() {
            paint_focus_ring(ui, rect, CornerRadius::same(6), &self.palette);
        }
        resp
    }
}

pub(crate) fn deepgit_picker_candidates(
    files: &[cg_git::FileStatusEntry],
    current_path: &str,
) -> Vec<String> {
    let trimmed = current_path.trim();
    let query = trimmed.to_ascii_lowercase();
    if query.is_empty() || files.iter().any(|f| f.path == trimmed) {
        return files.iter().map(|f| f.path.clone()).collect();
    }
    let matching: Vec<String> = files
        .iter()
        .filter(|f| f.path.to_ascii_lowercase().contains(&query))
        .map(|f| f.path.clone())
        .collect();
    if matching.is_empty() {
        files.iter().map(|f| f.path.clone()).collect()
    } else {
        matching
    }
}
