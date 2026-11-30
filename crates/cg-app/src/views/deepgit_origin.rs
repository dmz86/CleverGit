use cg_core::I18n;
use cg_diff::{DeepGitConfidence, DeepGitMatchKind, DeepGitOriginStep};
use eframe::egui::{
    self, CornerRadius, FontFamily, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2,
};

use super::deepgit::is_synthetic_uncommitted_oid;
use crate::app::CleverGitApp;
use crate::syntax::guides::paint_indent_guides;
use crate::syntax::{SyntaxLanguage, syntax_highlight_layout_job_for_lang};
use crate::theme::palette::{deepgit_heat_color, panel_border_color, transparent};
use crate::theme::to_color32;
use crate::widgets::splitter::interact_and_paint_splitter;
use crate::widgets::{apply_accessible_button, paint_focus_ring};

impl CleverGitApp {
    pub(crate) fn render_deepgit_investigate_mode(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        avail: Rect,
        dg_gen: u64,
        tr: &'static I18n,
    ) {
        let splitter_w = 6.0;
        let left_w = ((avail.width() - splitter_w) * self.selection.deepgit_split_ratio)
            .clamp(220.0, (avail.width() - 260.0).max(220.0));
        let right_w = (avail.width() - left_w - splitter_w).max(180.0);

        let left_rect = Rect::from_min_size(avail.min, Vec2::new(left_w, avail.height()));
        let split_rect = Rect::from_min_size(
            Pos2::new(left_rect.max.x, avail.min.y),
            Vec2::new(splitter_w, avail.height()),
        );
        let right_rect = Rect::from_min_size(
            Pos2::new(split_rect.max.x, avail.min.y),
            Vec2::new(right_w, avail.height()),
        );

        let dx =
            interact_and_paint_splitter(ui, split_rect, "deepgit_v_split", true, &self.palette);
        if dx.abs() > 0.0 {
            self.selection.deepgit_split_ratio =
                ((left_w + dx) / (avail.width() - splitter_w)).clamp(0.25, 0.72);
            self.mark_config_dirty(ctx);
        }

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(left_rect), |ui| {
            ui.set_clip_rect(left_rect);
            self.render_deepgit_investigate_selector(ui, ctx, tr);
        });
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_rect), |ui| {
            ui.set_clip_rect(right_rect);
            self.render_deepgit_origin_chain(ui, ctx, right_rect.width(), dg_gen, tr);
        });
    }

    fn render_deepgit_investigate_selector(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let border_col = panel_border_color(&self.palette);
        let editor_bg = to_color32(self.palette.bg_code);
        let indigo = to_color32(self.palette.accent_indigo);
        let dark = self.config.dark_mode;
        let blame_min_w = self.caches.deepgit_blame_metrics.max_line_width;
        let blame_len = self.selection.blame_entries.len();
        let lang = SyntaxLanguage::from_path(&self.selection.deepgit_file_path);

        egui::Frame::NONE
            .fill(editor_bg)
            .stroke(Stroke::new(1.0, border_col))
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(tr.dg_investigate_chain)
                            .strong()
                            .size(11.5)
                            .color(indigo),
                    );
                    ui.label(
                        RichText::new(format!(
                            "— {} (L{}..L{})",
                            self.selection.deepgit_file_path,
                            self.selection.deepgit_start_line,
                            self.selection.deepgit_end_line
                        ))
                        .size(11.5)
                        .color(to_color32(self.palette.text_primary)),
                    );
                });
                ui.separator();
                let font = FontId::new(12.0, FontFamily::Monospace);
                let mut clicked_event: Option<(usize, bool)> = None;
                egui::ScrollArea::both()
                    .id_salt("deepgit_block_selector_scroll")
                    .auto_shrink([false, false])
                    .show_rows(ui, 20.0, blame_len, |ui, row_range| {
                        ui.set_min_width(blame_min_w);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for idx in row_range {
                            let entry = &self.selection.blame_entries[idx];
                            let in_range = entry.lineno >= self.selection.deepgit_start_line
                                && entry.lineno <= self.selection.deepgit_end_line;
                            let heat_color =
                                deepgit_heat_color(&self.palette, 1.0 - entry.recency_heat);
                            let job_arc = self.caches.syntax_jobs.get_or_build_for_lang(
                                &entry.code,
                                entry.lineno,
                                lang,
                                dark,
                                &font,
                                0,
                                || {
                                    syntax_highlight_layout_job_for_lang(
                                        &entry.code,
                                        lang,
                                        font.clone(),
                                        &self.palette,
                                        None,
                                    )
                                },
                            );
                            ui.horizontal(|ui| {
                                ui.set_min_height(20.0);
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let (rail_r, _) =
                                    ui.allocate_exact_size(Vec2::new(5.0, 20.0), Sense::hover());
                                let rail_col = if in_range { indigo } else { heat_color };
                                ui.painter().rect_filled(rail_r, CornerRadius::ZERO, rail_col);
                                ui.label(
                                    RichText::new(format!("{:>3} {}", entry.lineno, entry.short_oid))
                                        .monospace()
                                        .size(11.0)
                                        .color(to_color32(self.palette.text_muted)),
                                );
                                let resp = ui.selectable_label(in_range, (*job_arc).clone());
                                paint_indent_guides(
                                    ui.painter(),
                                    resp.rect.left() + 4.0,
                                    resp.rect.top(),
                                    resp.rect.bottom(),
                                    &entry.code,
                                    font.size * 0.60,
                                    &self.palette,
                                );
                                if resp
                                    .on_hover_text(format!(
                                        "{}\n{}",
                                        entry.summary, tr.dg_lines_label
                                    ))
                                    .clicked()
                                {
                                    let shift = ui.input(|i| i.modifiers.shift);
                                    clicked_event = Some((entry.lineno, shift));
                                }
                            });
                        }
                    });
                if let Some((ln, shift)) = clicked_event {
                    if shift && let Some(anchor) = self.selection.deepgit_anchor_line {
                        self.selection.deepgit_start_line = anchor.min(ln);
                        self.selection.deepgit_end_line = anchor.max(ln);
                    } else {
                        self.selection.deepgit_anchor_line = Some(ln);
                        self.selection.deepgit_start_line = ln;
                        self.selection.deepgit_end_line = ln;
                    }
                    self.request_refresh_deepgit(ctx);
                }
            });
    }

    fn render_deepgit_origin_chain(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        right_w: f32,
        dg_gen: u64,
        tr: &'static I18n,
    ) {
        let border_col = panel_border_color(&self.palette);
        let editor_bg = to_color32(self.palette.bg_code);
        let step_font = FontId::new(11.5, FontFamily::Monospace);
        let mut open_commit_oid: Option<String> = None;
        let mut explain_commit: Option<(String, String)> = None;

        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_secondary))
            .stroke(Stroke::new(1.0, border_col))
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} — L{}..L{} ({})",
                        tr.dg_origin_chain,
                        self.selection.deepgit_start_line,
                        self.selection.deepgit_end_line,
                        self.selection.origin_steps.len()
                    ))
                    .strong()
                    .size(11.5),
                );
                ui.separator();

                self.caches.deepgit_origin_heights.ensure_updated(
                    &self.selection.origin_steps,
                    dg_gen,
                    (right_w - 64.0).max(120.0),
                );
                let total_steps = self.selection.origin_steps.len();
                let total_h = self.caches.deepgit_origin_heights.total_height;
                let dark = self.config.dark_mode;
                let ai_busy = self.jobs.is_ai_busy();

                egui::ScrollArea::vertical()
                    .id_salt("deepgit_origin_scroll")
                    .auto_shrink([false, false])
                    .show_viewport(ui, |ui, viewport| {
                        let start_idx = self
                            .caches
                            .deepgit_origin_heights
                            .prefix_offsets
                            .partition_point(|&y| y < viewport.min.y)
                            .saturating_sub(1);
                        let end_idx = self
                            .caches
                            .deepgit_origin_heights
                            .prefix_offsets
                            .partition_point(|&y| y <= viewport.max.y)
                            .min(total_steps);

                        if start_idx > 0 {
                            ui.add_space(
                                self.caches.deepgit_origin_heights.prefix_offsets[start_idx],
                            );
                        }
                        for idx in start_idx..end_idx {
                            let Some(step) = self.selection.origin_steps.get(idx).cloned() else {
                                break;
                            };
                            self.paint_origin_chain_card(
                                ui,
                                idx,
                                &step,
                                editor_bg,
                                border_col,
                                dark,
                                ai_busy,
                                &step_font,
                                tr,
                                &mut open_commit_oid,
                                &mut explain_commit,
                            );
                            ui.add_space(6.0);
                        }
                        let end_offset = if end_idx < total_steps {
                            self.caches.deepgit_origin_heights.prefix_offsets[end_idx]
                        } else {
                            total_h
                        };
                        let tail_h = (total_h - end_offset).max(0.0);
                        if tail_h > 0.0 {
                            ui.add_space(tail_h);
                        }
                    });
            });

        if let Some(oid) = open_commit_oid {
            self.jump_to_commit_from_deepgit(ctx, &oid);
        }
        if let Some((oid, subj)) = explain_commit {
            self.spawn_ai_explain_commit(ctx, &oid, &subj);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_origin_chain_card(
        &mut self,
        ui: &mut egui::Ui,
        idx: usize,
        step: &DeepGitOriginStep,
        editor_bg: egui::Color32,
        border_col: egui::Color32,
        dark: bool,
        ai_busy: bool,
        step_font: &FontId,
        tr: &'static I18n,
        open_commit_oid: &mut Option<String>,
        explain_commit: &mut Option<(String, String)>,
    ) {
        let conf_color = match step.confidence {
            DeepGitConfidence::High => to_color32(self.palette.dg_confidence_high),
            DeepGitConfidence::Low => to_color32(self.palette.accent_amber),
            DeepGitConfidence::None => to_color32(self.palette.accent),
        };
        let avail_w = ui.available_width();
        let card_outer_w = (avail_w - 28.0).max(120.0);
        let card_inner_w = (card_outer_w - 20.0).max(100.0);
        let step_lang = SyntaxLanguage::from_path(&step.file_path);

        ui.horizontal_top(|ui| {
            let (rail_r, _) = ui.allocate_exact_size(Vec2::new(16.0, 24.0), Sense::hover());
            let card_resp = ui.allocate_ui_with_layout(
                Vec2::new(card_outer_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_max_width(card_outer_w);
                    egui::Frame::NONE
                        .fill(to_color32(self.palette.bg_elevated))
                        .stroke(Stroke::new(1.0, border_col))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_min_width(card_inner_w);
                                ui.set_max_width(card_inner_w);
                                ui.horizontal_wrapped(|ui| {
                                    let kind_lbl = match step.match_kind {
                                        DeepGitMatchKind::Creation => tr.dg_match_creation,
                                        DeepGitMatchKind::InPlaceModify => tr.dg_match_inplace,
                                        DeepGitMatchKind::MovedOrRenamed => tr.dg_match_moved,
                                    };
                                    ui.label(
                                        RichText::new(kind_lbl)
                                            .strong()
                                            .size(11.0)
                                            .color(conf_color),
                                    );
                                    ui.label(
                                        RichText::new(&step.short_oid)
                                            .monospace()
                                            .strong()
                                            .size(11.5)
                                            .color(to_color32(self.palette.accent)),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "{} • {}",
                                            step.author, step.date_relative
                                        ))
                                        .size(11.0)
                                        .color(to_color32(self.palette.text_muted)),
                                    );
                                });
                                ui.add_space(2.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&step.subject).strong().size(12.0),
                                    )
                                    .wrap(),
                                );
                                ui.add_space(4.0);
                                self.paint_origin_step_diff(
                                    ui,
                                    idx,
                                    &step.diff_excerpt,
                                    step_lang,
                                    editor_bg,
                                    dark,
                                    step_font,
                                    card_inner_w,
                                );
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    let can_open = !is_synthetic_uncommitted_oid(&step.commit_oid);
                                    let open_btn = ui.add_enabled(
                                        can_open,
                                        egui::Button::new(tr.dg_open_in_log).small(),
                                    );
                                    apply_accessible_button(
                                        &open_btn,
                                        tr.dg_open_in_log,
                                        None,
                                        can_open,
                                    );
                                    if can_open && open_btn.has_focus() {
                                        paint_focus_ring(
                                            ui,
                                            open_btn.rect,
                                            CornerRadius::same(4),
                                            &self.palette,
                                        );
                                    }
                                    if open_btn.clicked() {
                                        *open_commit_oid = Some(step.commit_oid.clone());
                                    }
                                    let ai_btn = ui.add_enabled(
                                        !ai_busy,
                                        egui::Button::new(tr.dg_ai_explain).small(),
                                    );
                                    apply_accessible_button(
                                        &ai_btn,
                                        tr.dg_ai_explain,
                                        None,
                                        !ai_busy,
                                    );
                                    if !ai_busy && ai_btn.has_focus() {
                                        paint_focus_ring(
                                            ui,
                                            ai_btn.rect,
                                            CornerRadius::same(4),
                                            &self.palette,
                                        );
                                    }
                                    if ai_btn.clicked() {
                                        *explain_commit =
                                            Some((step.commit_oid.clone(), step.subject.clone()));
                                    }
                                });
                            });
                        });
                },
            );
            let cx = rail_r.center().x;
            let line_bottom = card_resp.response.rect.bottom().max(rail_r.bottom());
            ui.painter().line_segment(
                [Pos2::new(cx, rail_r.top()), Pos2::new(cx, line_bottom + 6.0)],
                Stroke::new(1.5, border_col),
            );
            ui.painter().circle_filled(rail_r.center(), 5.0, conf_color);
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_origin_step_diff(
        &mut self,
        ui: &mut egui::Ui,
        idx: usize,
        diff_excerpt: &str,
        lang: SyntaxLanguage,
        editor_bg: egui::Color32,
        dark: bool,
        step_font: &FontId,
        card_inner_w: f32,
    ) {
        let diff_inner_w = (card_inner_w - 12.0).max(80.0);
        egui::Frame::NONE
            .fill(editor_bg)
            .corner_radius(CornerRadius::same(4))
            .inner_margin(egui::Margin::symmetric(6, 4))
            .show(ui, |ui| {
                ui.set_max_width(diff_inner_w);
                egui::ScrollArea::horizontal()
                    .id_salt(("deepgit_step_diff", idx))
                    .max_width(diff_inner_w)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (l_i, dline) in diff_excerpt.lines().enumerate() {
                            if dline.starts_with("@@") {
                                ui.label(
                                    RichText::new(dline)
                                        .monospace()
                                        .size(11.0)
                                        .color(to_color32(self.palette.accent)),
                                );
                                continue;
                            }
                            let (row_bg, pfx, code_part, pfx_col) =
                                if let Some(rest) = dline.strip_prefix('+') {
                                    (
                                        to_color32(self.palette.diff_add_bg),
                                        "+",
                                        rest,
                                        to_color32(self.palette.diff_add_fg),
                                    )
                                } else if let Some(rest) = dline.strip_prefix('-') {
                                    (
                                        to_color32(self.palette.diff_del_bg),
                                        "-",
                                        rest,
                                        to_color32(self.palette.diff_del_fg),
                                    )
                                } else {
                                    (
                                        transparent(),
                                        " ",
                                        dline.strip_prefix(' ').unwrap_or(dline),
                                        to_color32(self.palette.text_muted),
                                    )
                                };
                            let job_arc = self.caches.syntax_jobs.get_or_build_for_lang(
                                code_part,
                                l_i,
                                lang,
                                dark,
                                step_font,
                                0,
                                || {
                                    syntax_highlight_layout_job_for_lang(
                                        code_part,
                                        lang,
                                        step_font.clone(),
                                        &self.palette,
                                        None,
                                    )
                                },
                            );
                            egui::Frame::NONE.fill(row_bg).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    ui.label(
                                        RichText::new(pfx)
                                            .monospace()
                                            .strong()
                                            .size(11.5)
                                            .color(pfx_col),
                                    );
                                    let code_resp = ui.label((*job_arc).clone());
                                    paint_indent_guides(
                                        &ui.painter_at(code_resp.rect.intersect(ui.clip_rect())),
                                        code_resp.rect.left(),
                                        code_resp.rect.top(),
                                        code_resp.rect.bottom(),
                                        code_part,
                                        step_font.size * 0.60,
                                        &self.palette,
                                    );
                                });
                            });
                        }
                    });
            });
    }
}
