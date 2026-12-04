use std::time::{SystemTime, UNIX_EPOCH};

use cg_core::{I18n, ThemePalette};
use eframe::egui::{
    self, CornerRadius, FontFamily, FontId, Key, Pos2, Rect, RichText, Sense, Stroke, Vec2,
};

use super::deepgit::is_synthetic_uncommitted_oid;
use crate::app::CleverGitApp;
use crate::state::caches::stable_hash;
use crate::syntax::guides::paint_indent_guides;
use crate::syntax::{SyntaxLanguage, syntax_highlight_line_job_with_matches};
use crate::theme::palette::{deepgit_heat_color, panel_border_color};
use crate::theme::to_color32;
use crate::widgets::diff_search::{
    DiffSearchMatch, find_match_byte_ranges, render_diff_search_bar,
};
use crate::widgets::{apply_accessible_button, paint_focus_ring};

pub(crate) fn format_relative_age(timestamp: i64, now_secs: i64) -> String {
    if timestamp <= 0 {
        return "-".to_string();
    }
    let delta = (now_secs - timestamp).max(0);
    if delta < 60 {
        format!("{delta}s")
    } else if delta < 3600 {
        format!("{}m", delta / 60)
    } else if delta < 86_400 {
        format!("{}h", delta / 3600)
    } else if delta < 30 * 86_400 {
        format!("{}d", delta / 86_400)
    } else if delta < 365 * 86_400 {
        format!("{}mo", delta / (30 * 86_400))
    } else {
        format!("{}y", delta / (365 * 86_400))
    }
}

impl CleverGitApp {
    pub(crate) fn render_deepgit_blame_mode(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        avail: Rect,
        tr: &'static I18n,
    ) {
        let inspector_h = 132.0_f32.min(avail.height() * 0.34);
        let top_h = (avail.height() - inspector_h - 6.0).max(60.0);
        let top_rect = Rect::from_min_size(avail.min, Vec2::new(avail.width(), top_h));
        let bot_rect = Rect::from_min_size(
            Pos2::new(avail.min.x, top_rect.max.y + 6.0),
            Vec2::new(avail.width(), inspector_h),
        );

        if CleverGitApp::pointer_pressed_in_rect(ctx, top_rect) {
            self.focus_deepgit_blame(ctx);
        } else if CleverGitApp::pointer_pressed_in_rect(ctx, bot_rect) {
            self.clear_all_tile_list_focus();
        }

        self.handle_deepgit_blame_keyboard_nav(ctx);

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(top_rect), |ui| {
            ui.set_clip_rect(top_rect);
            self.render_deepgit_blame_table(ui, ctx, tr);
        });

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(bot_rect), |ui| {
            ui.set_clip_rect(bot_rect);
            self.render_deepgit_blame_inspector(ui, ctx, tr);
        });
    }

    fn handle_deepgit_blame_keyboard_nav(&mut self, ctx: &egui::Context) {
        let blame_len = self.selection.blame_entries.len();
        if self.active_keyboard_owner() != crate::state::actions::ActiveKeyboardOwner::DeepGitBlame
            || blame_len == 0
            || ctx.wants_keyboard_input()
            || ctx.memory(|m| m.any_popup_open())
        {
            return;
        }
        let (up, down, enter) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, Key::Enter),
            )
        });
        if up {
            self.selection.deepgit_start_line =
                self.selection.deepgit_start_line.saturating_sub(1).max(1);
            self.selection.deepgit_end_line = self.selection.deepgit_start_line;
        } else if down {
            self.selection.deepgit_start_line =
                (self.selection.deepgit_start_line + 1).min(blame_len);
            self.selection.deepgit_end_line = self.selection.deepgit_start_line;
        } else if enter {
            self.selection.deepgit_investigate_mode = true;
            self.request_refresh_deepgit(ctx);
            self.mark_config_dirty(ctx);
        }
    }

    fn sync_blame_search_matches(&mut self) {
        if !self.selection.blame_search.open {
            return;
        }
        let key = stable_hash(&(
            self.caches.deepgit_generation,
            &self.selection.blame_search.query,
            self.selection.blame_search.case_sensitive,
        ));
        if self.selection.blame_search.last_key == key {
            return;
        }
        let query = self.selection.blame_search.query.as_str();
        let cs = self.selection.blame_search.case_sensitive;
        let mut matches = Vec::new();
        if !query.is_empty() {
            for (r_idx, entry) in self.selection.blame_entries.iter().enumerate() {
                for (s, e) in find_match_byte_ranges(&entry.code, query, cs) {
                    matches.push(DiffSearchMatch {
                        row_idx: r_idx,
                        side: 0,
                        byte_start: s,
                        byte_end: e,
                    });
                }
            }
        }
        self.selection.blame_search.set_matches(key, matches);
    }

    fn render_deepgit_blame_table(
        &mut self,
        ui: &mut egui::Ui,
        _ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let border_col = panel_border_color(&self.palette);
        let editor_bg = to_color32(self.palette.bg_code);
        let dark = self.config.dark_mode;
        let blame_min_w = self.caches.deepgit_blame_metrics.max_line_width;
        let blame_len = self.selection.blame_entries.len();
        let lang = SyntaxLanguage::from_path(&self.selection.deepgit_file_path);
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(1_700_000_200);

        egui::Frame::NONE
            .fill(editor_bg)
            .stroke(Stroke::new(1.0, border_col))
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} — {} ({} {blame_len})",
                            tr.dg_blame_heatmap, self.selection.deepgit_file_path, tr.dg_lines_label
                        ))
                        .strong()
                        .size(12.0),
                    );
                    if blame_len >= 50_000 {
                        ui.label(
                            RichText::new(tr.dg_truncated_50k)
                                .size(11.0)
                                .color(to_color32(self.palette.accent_amber)),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        render_heatmap_legend(ui, &self.palette, tr.dg_heatmap_legend);
                    });
                });
                if self.selection.blame_search.open {
                    let _ = render_diff_search_bar(
                        ui,
                        &mut self.selection.blame_search,
                        &self.palette,
                        tr,
                    );
                    self.sync_blame_search_matches();
                }
                ui.separator();

                let font = FontId::new(12.0, FontFamily::Monospace);
                let mut clicked_lineno: Option<usize> = None;
                let avail_h = ui.available_height().max(40.0);
                let mut scroll_area = egui::ScrollArea::both()
                    .id_salt("blame_full_scroll")
                    .auto_shrink([false, false]);
                if self.selection.blame_search.scroll_to_active {
                    self.selection.blame_search.scroll_to_active = false;
                    if let Some(m) = self.selection.blame_search.active_match() {
                        let target_y = ((m.row_idx as f32) * 20.0 - avail_h * 0.35).max(0.0);
                        scroll_area = scroll_area.vertical_scroll_offset(target_y);
                    }
                }

                scroll_area.show_rows(ui, 20.0, blame_len, |ui, row_range| {
                    ui.set_min_width(blame_min_w);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for idx in row_range {
                        let entry = &self.selection.blame_entries[idx];
                        let selected = entry.lineno == self.selection.deepgit_start_line;
                        let heat_color =
                            deepgit_heat_color(&self.palette, 1.0 - entry.recency_heat);
                        let age_str = format_relative_age(entry.timestamp, now_secs);
                        let author_col: String = entry.author.chars().take(12).collect();
                        let summary_col: String = entry.summary.chars().take(24).collect();
                        let search_matches = if self.selection.blame_search.open {
                            self.selection.blame_search.matches_for_row(idx, 0)
                        } else {
                            Vec::new()
                        };
                        let emphasis_hash = stable_hash(&search_matches);
                        let job_arc = self.caches.syntax_jobs.get_or_build_for_lang(
                            &entry.code,
                            entry.lineno,
                            lang,
                            dark,
                            &font,
                            emphasis_hash,
                            || {
                                syntax_highlight_line_job_with_matches(
                                    &entry.code,
                                    lang,
                                    font.clone(),
                                    &self.palette,
                                    None,
                                    &search_matches,
                                )
                            },
                        );
                        ui.horizontal(|ui| {
                            ui.set_min_height(20.0);
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let (heat_r, _) =
                                ui.allocate_exact_size(Vec2::new(6.0, 20.0), Sense::hover());
                            ui.painter().rect_filled(heat_r, CornerRadius::ZERO, heat_color);
                            let meta_resp = ui.label(
                                RichText::new(format!(
                                    "{:>4}  {}  {:>4}  {:<12}  {:<24}",
                                    entry.lineno, entry.short_oid, age_str, author_col, summary_col
                                ))
                                .monospace()
                                .size(11.5)
                                .color(to_color32(self.palette.text_muted)),
                            );
                            ui.painter().rect_filled(
                                meta_resp.rect,
                                CornerRadius::ZERO,
                                heat_color.gamma_multiply(0.06),
                            );
                            let resp = ui.selectable_label(selected, (*job_arc).clone());
                            paint_indent_guides(
                                ui.painter(),
                                resp.rect.left() + 4.0,
                                resp.rect.top(),
                                resp.rect.bottom(),
                                &entry.code,
                                font.size * 0.60,
                                &self.palette,
                            );
                            if resp.on_hover_text(&entry.summary).clicked() {
                                clicked_lineno = Some(entry.lineno);
                            }
                        });
                    }
                });
                if let Some(ln) = clicked_lineno {
                    self.selection.deepgit_anchor_line = Some(ln);
                    self.selection.deepgit_start_line = ln;
                    self.selection.deepgit_end_line = (ln + 6).min(blame_len.max(1));
                }
            });
    }

    fn render_deepgit_blame_inspector(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let blame_len = self.selection.blame_entries.len();
        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_secondary))
            .stroke(Stroke::new(1.0, panel_border_color(&self.palette)))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                let active_entry = self
                    .selection
                    .blame_entries
                    .iter()
                    .find(|e| e.lineno == self.selection.deepgit_start_line)
                    .or_else(|| self.selection.blame_entries.first())
                    .cloned();
                let Some(entry) = active_entry else {
                    ui.label(
                        RichText::new(tr.dg_no_blame_sel)
                            .color(to_color32(self.palette.text_muted)),
                    );
                    return;
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!("{} #{}", tr.dg_line_num, entry.lineno))
                            .strong()
                            .color(to_color32(self.palette.accent)),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new(format!("{}: {}", tr.tb_log, entry.commit_oid))
                            .monospace()
                            .size(11.5),
                    );
                    ui.separator();
                    ui.label(RichText::new(format!("{}: {}", tr.dg_author, entry.author)).size(11.5));
                    ui.separator();
                    ui.label(
                        RichText::new(format!("{}: {}", tr.dg_origin_path, entry.orig_path))
                            .monospace()
                            .size(11.0)
                            .color(to_color32(self.palette.text_muted)),
                    );
                });
                ui.add_space(4.0);
                ui.label(RichText::new(&entry.summary).strong().size(12.0));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let inv_lbl = format!(
                        "{} (L{}..L{})",
                        tr.dg_investigate_chain,
                        entry.lineno,
                        (entry.lineno + 6).min(blame_len.max(1))
                    );
                    let inv_btn = ui.button(&inv_lbl);
                    apply_accessible_button(&inv_btn, &inv_lbl, None, true);
                    if inv_btn.has_focus() {
                        paint_focus_ring(ui, inv_btn.rect, CornerRadius::same(4), &self.palette);
                    }
                    if inv_btn.clicked() {
                        self.selection.deepgit_anchor_line = Some(entry.lineno);
                        self.selection.deepgit_start_line = entry.lineno;
                        self.selection.deepgit_end_line =
                            (entry.lineno + 6).min(blame_len.max(1));
                        self.selection.deepgit_investigate_mode = true;
                        self.request_refresh_deepgit(ctx);
                        self.mark_config_dirty(ctx);
                    }
                    let can_open = !is_synthetic_uncommitted_oid(&entry.commit_oid);
                    let open_btn =
                        ui.add_enabled(can_open, egui::Button::new(tr.dg_open_in_log));
                    apply_accessible_button(&open_btn, tr.dg_open_in_log, None, can_open);
                    if can_open && open_btn.has_focus() {
                        paint_focus_ring(ui, open_btn.rect, CornerRadius::same(4), &self.palette);
                    }
                    if open_btn.clicked() {
                        self.jump_to_commit_from_deepgit(ctx, &entry.commit_oid);
                    }
                });
            });
    }
}

fn render_heatmap_legend(ui: &mut egui::Ui, palette: &ThemePalette, legend_lbl: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        let (bar_r, _) = ui.allocate_exact_size(Vec2::new(66.0, 10.0), Sense::hover());
        let steps = 11usize;
        let step_w = bar_r.width() / (steps as f32);
        for i in 0..steps {
            let t = 1.0 - (i as f32) / ((steps - 1) as f32);
            let r = Rect::from_min_size(
                Pos2::new(bar_r.left() + (i as f32) * step_w, bar_r.top()),
                Vec2::new(step_w + 0.5, bar_r.height()),
            );
            ui.painter()
                .rect_filled(r, CornerRadius::ZERO, deepgit_heat_color(palette, t));
        }
        ui.label(
            RichText::new(legend_lbl)
                .size(10.5)
                .color(to_color32(palette.text_muted)),
        );
    });
}
