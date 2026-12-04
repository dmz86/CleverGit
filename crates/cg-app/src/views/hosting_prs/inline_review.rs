use std::sync::Arc;

use cg_core::I18n;
use cg_diff::DiffLineKind;
use cg_providers::{PrChangedFile, PrReviewEvent};
use eframe::egui::{self, CornerRadius, RichText, Stroke};

use crate::app::CleverGitApp;
use crate::state::InlineCommentComposer;
use crate::state::caches::stable_hash;
use crate::theme::fonts::truncate_text_to_width;
use crate::theme::palette::{on_accent, panel_border_color};
use crate::theme::to_color32;

pub(crate) use super::diff_model::{
    PrCommentThread, PrDiffLineRow, build_pr_diff_rows, group_pr_comments_into_threads,
    normalize_review_path, pr_changed_file_to_diff_doc,
};

fn thread_matches_diff_row(thread: &PrCommentThread, row: &PrDiffLineRow) -> bool {
    if row.is_hunk_header || thread.line == 0 {
        return false;
    }
    match row.kind {
        DiffLineKind::Deletion => thread.side == "LEFT" && row.old_lineno == Some(thread.line),
        DiffLineKind::Addition => thread.side == "RIGHT" && row.new_lineno == Some(thread.line),
        DiffLineKind::Context => {
            (thread.side == "RIGHT" && row.new_lineno == Some(thread.line))
                || (thread.side == "LEFT" && row.old_lineno == Some(thread.line))
        }
    }
}

fn get_memoized_pr_diff_rows(
    ctx: &egui::Context,
    selected_file: &PrChangedFile,
) -> Arc<Vec<PrDiffLineRow>> {
    let raw_len = selected_file.patch.len();
    let patch_hash = stable_hash(&(&selected_file.filename, raw_len, &selected_file.patch));
    let memo_id = egui::Id::new("cg_pr_diff_rows_memo");
    if let Some((cached_len, cached_hash, rows_arc)) =
        ctx.data_mut(|d| d.get_temp::<(usize, u64, Arc<Vec<PrDiffLineRow>>)>(memo_id))
        && cached_len == raw_len
        && cached_hash == patch_hash
    {
        return rows_arc;
    }
    let built = Arc::new(build_pr_diff_rows(selected_file));
    ctx.data_mut(|d| {
        d.insert_temp(memo_id, (raw_len, patch_hash, Arc::clone(&built)));
    });
    built
}

impl CleverGitApp {
    pub(crate) fn render_pr_files_inline_review(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        pr_num: u64,
        selected_file: &PrChangedFile,
        tr: &'static I18n,
    ) {
        self.render_pr_review_submit_bar(ui, ctx, pr_num, tr);
        ui.add_space(4.0);

        let rows = get_memoized_pr_diff_rows(ui.ctx(), selected_file);
        let norm_file = normalize_review_path(&selected_file.filename);
        let pr_comments = self
            .hosting_ui
            .pull_requests
            .iter()
            .find(|p| p.number == pr_num)
            .map(|p| p.comments.clone())
            .unwrap_or_default();
        let file_threads: Vec<PrCommentThread> = group_pr_comments_into_threads(&pr_comments)
            .into_iter()
            .filter(|t| t.file_path == norm_file)
            .collect();
        let unmatched: Vec<PrCommentThread> = file_threads
            .iter()
            .filter(|t| !rows.iter().any(|r| thread_matches_diff_row(t, r)))
            .cloned()
            .collect();

        let patch_h = ui.available_height().max(48.0);
        let total_v_rows = if rows.is_empty() {
            1 + unmatched.len()
        } else {
            rows.len() + unmatched.len()
        };

        egui::ScrollArea::vertical()
            .id_salt("hosting_pr_patch_scroll")
            .max_height(patch_h)
            .auto_shrink([false, false])
            .show_rows(ui, 20.0, total_v_rows, |ui, row_range| {
                for v_idx in row_range {
                    if rows.is_empty() {
                        if v_idx == 0 {
                            ui.label(
                                RichText::new(tr.pr_inline_click_hint)
                                    .size(11.5)
                                    .color(to_color32(self.palette.text_muted)),
                            );
                        } else if let Some(thread) = unmatched.get(v_idx - 1) {
                            let u_idx = v_idx - 1;
                            ui.push_id(("pr_unmatched_thread", &thread.key, u_idx), |ui| {
                                self.render_inline_thread_card(ui, ctx, pr_num, thread, tr);
                            });
                        }
                    } else if v_idx < rows.len() {
                        ui.push_id(("pr_diff_row", v_idx), |ui| {
                            self.render_pr_diff_row_and_threads(
                                ui,
                                ctx,
                                pr_num,
                                &selected_file.filename,
                                &rows[v_idx],
                                &file_threads,
                                tr,
                            );
                        });
                    } else if let Some(thread) = unmatched.get(v_idx - rows.len()) {
                        let u_idx = v_idx - rows.len();
                        ui.push_id(("pr_unmatched_thread", &thread.key, u_idx), |ui| {
                            self.render_inline_thread_card(ui, ctx, pr_num, thread, tr);
                        });
                    }
                }
            });
    }

    fn render_pr_review_submit_bar(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        pr_num: u64,
        tr: &'static I18n,
    ) {
        let hosting_busy = self.jobs.is_hosting_busy();
        let drafts_len = self.hosting_ui.pr_inline_drafts.len();
        let mut remove_idx: Option<usize> = None;

        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_secondary))
            .stroke(Stroke::new(1.0, panel_border_color(&self.palette)))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(egui::Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(tr.pr_inline_click_hint)
                            .size(11.0)
                            .color(to_color32(self.palette.text_muted)),
                    );
                    if drafts_len > 0 {
                        ui.label(
                            RichText::new(format!("{} {drafts_len}", tr.pr_inline_pending_count))
                                .strong()
                                .size(11.0)
                                .color(to_color32(self.palette.accent_amber)),
                        );
                        if ui.small_button(tr.hosting_wiz_clear).clicked() {
                            self.hosting_ui.pr_inline_drafts.clear();
                        }
                    }
                });

                if drafts_len > 0 {
                    let avail_w = ui.available_width().max(160.0);
                    let font = egui::FontId::proportional(11.0);
                    for (idx, draft) in self.hosting_ui.pr_inline_drafts.iter().take(3).enumerate() {
                        ui.push_id(("pr_draft_item", idx), |ui| {
                            ui.horizontal(|ui| {
                                let preview = format!(
                                    "{}:{} [{}] {}",
                                    draft.file_path,
                                    draft.line,
                                    draft.side,
                                    draft.body.replace('\n', " ")
                                );
                                let short = truncate_text_to_width(
                                    ui,
                                    &preview,
                                    &font,
                                    (avail_w - 86.0).max(60.0),
                                );
                                ui.label(
                                    RichText::new(short)
                                        .size(11.0)
                                        .color(to_color32(self.palette.text_primary)),
                                )
                                .on_hover_text(&draft.body);
                                if ui.small_button(tr.hosting_btn_remove).clicked() {
                                    remove_idx = Some(idx);
                                }
                            });
                        });
                    }
                }

                ui.add_space(2.0);
                let event_lbl = match self.hosting_ui.pr_review_event {
                    PrReviewEvent::Comment => tr.pr_review_event_comment,
                    PrReviewEvent::Approve => tr.pr_review_event_approve,
                    PrReviewEvent::RequestChanges => tr.pr_review_event_changes,
                };
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_id_salt("pr_review_event_combo")
                        .width(120.0)
                        .selected_text(event_lbl)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.hosting_ui.pr_review_event,
                                PrReviewEvent::Comment,
                                tr.pr_review_event_comment,
                            );
                            ui.selectable_value(
                                &mut self.hosting_ui.pr_review_event,
                                PrReviewEvent::Approve,
                                tr.pr_review_event_approve,
                            );
                            ui.selectable_value(
                                &mut self.hosting_ui.pr_review_event,
                                PrReviewEvent::RequestChanges,
                                tr.pr_review_event_changes,
                            );
                        });
                    let summary_w = (ui.available_width() - 135.0).max(90.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.hosting_ui.pr_review_summary)
                            .hint_text(tr.pr_review_summary_hint)
                            .desired_width(summary_w),
                    );
                    let can_submit = !hosting_busy
                        && (self.hosting_ui.pr_review_event != PrReviewEvent::Comment
                            || !self.hosting_ui.pr_review_summary.trim().is_empty()
                            || drafts_len > 0);
                    if ui
                        .add_enabled(
                            can_submit,
                            egui::Button::new(
                                RichText::new(tr.pr_review_submit_btn)
                                    .strong()
                                    .color(on_accent(&self.palette)),
                            )
                            .fill(to_color32(self.palette.accent))
                            .small(),
                        )
                        .clicked()
                    {
                        self.spawn_pr_submit_review(ctx, pr_num);
                    }
                });
            });

        if let Some(idx) = remove_idx
            && idx < self.hosting_ui.pr_inline_drafts.len()
        {
            self.hosting_ui.pr_inline_drafts.remove(idx);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_pr_diff_row_and_threads(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        pr_num: u64,
        file_path: &str,
        row: &PrDiffLineRow,
        file_threads: &[PrCommentThread],
        tr: &'static I18n,
    ) {
        if row.is_hunk_header {
            ui.add(
                egui::Label::new(
                    RichText::new(&row.text)
                        .monospace()
                        .size(11.5)
                        .color(to_color32(self.palette.accent)),
                )
                .truncate(),
            );
            return;
        }

        let (target_line, target_side) = if row.kind == DiffLineKind::Deletion {
            (row.old_lineno.unwrap_or(0), "LEFT")
        } else {
            (row.new_lineno.unwrap_or(0), "RIGHT")
        };

        let norm_file = normalize_review_path(file_path);
        let composer_active = self.hosting_ui.pr_inline_composer.as_ref().is_some_and(|c| {
            normalize_review_path(&c.file_path) == norm_file
                && c.line == target_line
                && c.side == target_side
        });
        let has_draft = self.hosting_ui.pr_inline_drafts.iter().any(|d| {
            normalize_review_path(&d.file_path) == norm_file
                && d.line == target_line
                && d.side.eq_ignore_ascii_case(target_side)
        });

        let (prefix, text_col, bg_opt) = match row.kind {
            DiffLineKind::Addition => (
                "+",
                to_color32(self.palette.diff_add_fg),
                Some(to_color32(self.palette.diff_add_bg)),
            ),
            DiffLineKind::Deletion => (
                "-",
                to_color32(self.palette.diff_del_fg),
                Some(to_color32(self.palette.diff_del_bg)),
            ),
            DiffLineKind::Context => (" ", to_color32(self.palette.text_primary), None),
        };
        let row_fill = if composer_active || has_draft {
            to_color32(self.palette.accent).gamma_multiply(0.16)
        } else {
            bg_opt.unwrap_or(egui::Color32::TRANSPARENT)
        };

        egui::Frame::NONE.fill(row_fill).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let old_s = row
                    .old_lineno
                    .map(|n| format!("{n:>4}"))
                    .unwrap_or_else(|| "    ".to_string());
                let new_s = row
                    .new_lineno
                    .map(|n| format!("{n:>4}"))
                    .unwrap_or_else(|| "    ".to_string());
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("{old_s} {new_s}"))
                            .monospace()
                            .size(11.0)
                            .color(to_color32(self.palette.text_muted)),
                    )
                    .selectable(false),
                );
                if target_line > 0 {
                    if ui
                        .small_button("+")
                        .on_hover_text(tr.pr_inline_add_comment)
                        .clicked()
                    {
                        self.hosting_ui.pr_inline_composer = Some(InlineCommentComposer {
                            file_path: file_path.to_string(),
                            line: target_line,
                            side: target_side.to_string(),
                            body: String::new(),
                        });
                        self.hosting_ui.pr_inline_scroll_to_composer = true;
                    }
                } else {
                    ui.add_space(18.0);
                }
                ui.add(
                    egui::Label::new(
                        RichText::new(prefix)
                            .monospace()
                            .size(11.5)
                            .color(text_col),
                    )
                    .selectable(false),
                );
                let code_resp = ui.add(
                    egui::Label::new(
                        RichText::new(&row.text)
                            .monospace()
                            .size(11.5)
                            .color(text_col),
                    )
                    .selectable(true)
                    .truncate(),
                );
                code_resp.context_menu(|ui| {
                    if ui.button(tr.diff_ctx_copy_line).clicked() {
                        ui.ctx().copy_text(row.text.clone());
                        ui.close_menu();
                    }
                });
            });
        });

        if composer_active {
            ui.push_id(("pr_inline_composer", target_line, target_side), |ui| {
                self.render_inline_composer_card(ui, tr);
            });
        }

        for (t_idx, thread) in file_threads
            .iter()
            .filter(|t| thread_matches_diff_row(t, row))
            .enumerate()
        {
            ui.push_id(("pr_inline_thread", &thread.key, t_idx), |ui| {
                self.render_inline_thread_card(ui, ctx, pr_num, thread, tr);
            });
        }
    }
}
