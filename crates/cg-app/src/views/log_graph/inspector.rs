use cg_core::I18n;
use cg_diff::DiffLineKind;
use cg_git::ResetMode;
use eframe::egui::{self, FontFamily, FontId, RichText, Stroke};

use crate::app::CleverGitApp;
use crate::state::PendingConfirmAction;
use crate::state::caches::{DiffPairMeta, UnifiedDiffRow, stable_hash};
use crate::syntax::guides::paint_indent_guides;
use crate::syntax::{SyntaxLanguage, syntax_highlight_line_job_with_matches};
use crate::theme::palette::{panel_border_color, transparent};
use crate::theme::to_color32;
use crate::widgets::binary_preview::{BinaryPreviewScope, render_binary_pair_preview_scoped};
use crate::widgets::diff_search::{
    DiffSearchMatch, find_match_byte_ranges, render_diff_search_bar,
};
use crate::worker::{LocalGitOp, MutationPostHint};

impl CleverGitApp {
    pub(crate) fn render_log_commit_inspector_pane(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        if let Some(oid) = self.selection.selected_commit_oid.clone() {
            self.render_log_commit_header_and_files(ui, ctx, &oid);
            ui.add_space(6.0);
        }
        if self.selection.selected_commit_file_path.is_some() {
            self.render_log_commit_file_diff(ui, tr);
        }
    }

    fn render_log_commit_header_and_files(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        oid: &str,
    ) {
        let tr = self.config.i18n();
        let mut select_commit_file_path: Option<String> = None;
        let mut compare_commit_file: Option<(String, Option<String>)> = None;
        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_secondary))
            .stroke(Stroke::new(1.0, panel_border_color(&self.palette)))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(oid.chars().take(10).collect::<String>())
                            .monospace()
                            .strong()
                            .color(to_color32(self.palette.accent)),
                    );
                    if ui.small_button(tr.log_ctx_cherry_pick).clicked()
                        && let Some(repo) = self.config.active_repo_path.clone()
                    {
                        self.dispatch_local_git_action(
                            ctx,
                            LocalGitOp::CherryPick {
                                repo,
                                oid: oid.to_string(),
                                no_commit: false,
                            },
                            tr.log_ctx_cherry_pick,
                            format!("{} ({})", tr.log_ctx_cherry_pick, &oid[..oid.len().min(7)]),
                            MutationPostHint::None,
                        );
                    }
                    if ui.small_button(tr.log_ctx_revert).clicked()
                        && let Some(repo) = self.config.active_repo_path.clone()
                    {
                        self.dispatch_local_git_action(
                            ctx,
                            LocalGitOp::RevertCommit {
                                repo,
                                oid: oid.to_string(),
                            },
                            tr.log_ctx_revert,
                            format!("{} ({})", tr.log_ctx_revert, &oid[..oid.len().min(7)]),
                            MutationPostHint::None,
                        );
                    }
                    self.render_log_commit_reset_menu(ui, ctx, oid, tr);
                });

                ui.add_space(4.0);
                if self.selection.commit_details_loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            RichText::new(tr.log_loading_details)
                                .size(11.5)
                                .color(to_color32(self.palette.text_muted)),
                        );
                    });
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("commit_body_scroll")
                        .max_height(88.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(&self.selection.selected_commit_body)
                                    .monospace()
                                    .size(12.0),
                            );
                            self.render_bugtraq_links_row(
                                ui,
                                &self.selection.selected_commit_body,
                            );
                        });
                }
                ui.add_space(6.0);
                ui.separator();
                self.render_log_commit_changed_files(
                    ui,
                    oid,
                    tr,
                    &mut select_commit_file_path,
                    &mut compare_commit_file,
                );
            });
        if let Some(cf_path) = select_commit_file_path {
            self.request_select_commit_file(ctx, oid, &cf_path);
        }
        if let Some((cf_path, orig_path)) = compare_commit_file {
            self.request_select_commit_file(ctx, oid, &cf_path);
            self.open_file_compare_modal(
                ctx,
                crate::modals::file_compare::FileCompareSource::Commit {
                    oid: oid.to_string(),
                    path: cf_path,
                    orig_path,
                },
            );
        }
    }

    fn render_log_commit_reset_menu(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        oid: &str,
        tr: &'static I18n,
    ) {
        let short_oid: String = oid.chars().take(7).collect();
        ui.menu_button(tr.log_ctx_reset_to_here, |ui| {
            if ui.button(tr.log_ctx_reset_soft_desc).clicked() {
                ui.close_menu();
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.dispatch_local_git_action(
                        ctx,
                        LocalGitOp::ResetToCommit {
                            repo,
                            oid: oid.to_string(),
                            mode: ResetMode::Soft,
                        },
                        tr.log_ctx_reset_soft_desc,
                        format!("{} ({short_oid})", tr.log_ctx_reset_soft_desc),
                        MutationPostHint::None,
                    );
                }
            }
            if ui.button(tr.log_ctx_reset_mixed_desc).clicked() {
                ui.close_menu();
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.dispatch_local_git_action(
                        ctx,
                        LocalGitOp::ResetToCommit {
                            repo,
                            oid: oid.to_string(),
                            mode: ResetMode::Mixed,
                        },
                        tr.log_ctx_reset_mixed_desc,
                        format!("{} ({short_oid})", tr.log_ctx_reset_mixed_desc),
                        MutationPostHint::None,
                    );
                }
            }
            if ui
                .button(
                    RichText::new(tr.log_ctx_reset_hard_desc)
                        .color(to_color32(self.palette.diff_del_fg)),
                )
                .clicked()
            {
                ui.close_menu();
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.request_confirmation(PendingConfirmAction::ResetHard {
                        repo,
                        oid: oid.to_string(),
                        short_oid: short_oid.clone(),
                    });
                }
            }
        });
    }

    fn sync_commit_diff_search_matches(&mut self) {
        if !self.selection.commit_diff_search.open {
            return;
        }
        let cdiff_gen = self.caches.commit_diff_generation;
        self.caches
            .commit_diff_rows
            .ensure_updated(self.selection.selected_commit_file_diff.as_ref(), cdiff_gen);
        let key = stable_hash(&(
            cdiff_gen,
            &self.selection.commit_diff_search.query,
            self.selection.commit_diff_search.case_sensitive,
        ));
        if self.selection.commit_diff_search.last_key == key {
            return;
        }
        let query = self.selection.commit_diff_search.query.as_str();
        let cs = self.selection.commit_diff_search.case_sensitive;
        let mut matches = Vec::new();
        if !query.is_empty()
            && let Some(doc) = self.selection.selected_commit_file_diff.as_ref()
        {
            for (r_idx, row) in self.caches.commit_diff_rows.rows.iter().enumerate() {
                if let UnifiedDiffRow::Line { hunk_idx, line_idx } = *row
                    && let Some(line) = doc.hunks.get(hunk_idx).and_then(|h| h.lines.get(line_idx))
                {
                    for (s, e) in find_match_byte_ranges(&line.text, query, cs) {
                        matches.push(DiffSearchMatch {
                            row_idx: r_idx,
                            side: 0,
                            byte_start: s,
                            byte_end: e,
                        });
                    }
                }
            }
        }
        self.selection.commit_diff_search.set_matches(key, matches);
    }

    fn render_log_commit_file_diff(&mut self, ui: &mut egui::Ui, tr: &'static I18n) {
        if let Some(meta) = self.selection.selected_commit_file_meta.clone() {
            if meta.any_binary() {
                self.render_log_commit_binary_diff(ui, &meta, tr);
                return;
            }
            if crate::widgets::binary_preview::render_svg_preview_or_fallthrough(
                ui,
                &meta,
                &mut self.caches.binary_textures,
                self.caches.commit_diff_generation,
                BinaryPreviewScope::CommitDiff,
                "commit_svg_text_toggle",
                &self.palette,
                tr,
            ) {
                return;
            }
        }
        if self.selection.selected_commit_file_diff.is_none() {
            return;
        }
        self.render_log_commit_text_diff(ui, tr);
    }

    fn render_log_commit_binary_diff(
        &mut self,
        ui: &mut egui::Ui,
        meta: &DiffPairMeta,
        tr: &'static I18n,
    ) {
        if let Some(preview) = meta.binary_preview.as_ref() {
            render_binary_pair_preview_scoped(
                ui,
                preview,
                &mut self.caches.binary_textures,
                self.caches.commit_diff_generation,
                BinaryPreviewScope::CommitDiff,
                &self.palette,
                tr,
            );
            return;
        }
        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_secondary))
            .stroke(Stroke::new(1.0, panel_border_color(&self.palette)))
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(tr.diff_binary_title).strong().size(13.0));
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "{}: {} B -> {} B",
                            tr.diff_binary_sizes, meta.old_byte_len, meta.new_byte_len
                        ))
                        .monospace()
                        .size(11.5)
                        .color(to_color32(self.palette.text_muted)),
                    );
                    ui.label(
                        RichText::new(tr.diff_no_preview_available)
                            .size(11.5)
                            .color(to_color32(self.palette.text_muted)),
                    );
                });
            });
    }

    fn render_log_commit_text_diff(&mut self, ui: &mut egui::Ui, tr: &'static I18n) {
        if self
            .selection
            .selected_commit_file_meta
            .as_ref()
            .is_some_and(|m| m.any_truncated())
        {
            egui::Frame::NONE
                .fill(to_color32(self.palette.wt_index_modified).gamma_multiply(0.18))
                .inner_margin(egui::Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(tr.diff_truncated_notice)
                            .size(11.0)
                            .color(to_color32(self.palette.wt_index_modified)),
                    );
                });
            ui.add_space(4.0);
        }

        if self.selection.commit_diff_search.open {
            let _ = render_diff_search_bar(
                ui,
                &mut self.selection.commit_diff_search,
                &self.palette,
                tr,
            );
            self.sync_commit_diff_search_matches();
        }

        let cdiff_gen = self.caches.commit_diff_generation;
        self.caches
            .commit_diff_rows
            .ensure_updated(self.selection.selected_commit_file_diff.as_ref(), cdiff_gen);
        let row_count = self.caches.commit_diff_rows.rows.len();
        let max_line_w = self.caches.commit_diff_rows.max_line_w;
        let dark = self.config.dark_mode;
        let editor_bg = to_color32(self.palette.bg_code);
        let font = FontId::new(12.0, FontFamily::Monospace);
        let lang = self
            .selection
            .selected_commit_file_path
            .as_deref()
            .map(SyntaxLanguage::from_path)
            .unwrap_or(SyntaxLanguage::Auto);

        let avail_h = ui.available_height().max(80.0);
        let mut scroll_area = egui::ScrollArea::both()
            .id_salt("commit_diff_scroll")
            .auto_shrink([false, false]);
        if self.selection.commit_diff_search.scroll_to_active {
            self.selection.commit_diff_search.scroll_to_active = false;
            if let Some(m) = self.selection.commit_diff_search.active_match() {
                let target_y = ((m.row_idx as f32) * 20.0 - avail_h * 0.35).max(0.0);
                scroll_area = scroll_area.vertical_scroll_offset(target_y);
            }
        }

        egui::Frame::NONE
            .fill(editor_bg)
            .stroke(Stroke::new(1.0, panel_border_color(&self.palette)))
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                let inner_w = ui.available_width().max(120.0);
                let inner_h = ui.available_height().max(80.0);
                let markers = crate::widgets::diff_overview_bar::build_unified_overview_markers(
                    &self.caches.commit_diff_rows.rows,
                    self.selection.selected_commit_file_diff.as_ref(),
                );
                let palette_copy = self.palette.clone();
                crate::widgets::diff_overview_bar::with_diff_overview_bar(
                    ui,
                    "commit_diff_ov",
                    scroll_area,
                    inner_w,
                    inner_h,
                    20.0,
                    row_count,
                    &markers,
                    &palette_copy,
                    |ui, sa| {
                        let out = sa.show_rows(ui, 20.0, row_count, |ui, row_range| {
                            ui.set_min_width(max_line_w);
                            ui.spacing_mut().item_spacing.y = 0.0;
                            for r_idx in row_range {
                                match self.caches.commit_diff_rows.rows[r_idx] {
                                    UnifiedDiffRow::HunkHeader { hunk_idx } => {
                                        if let Some(header) = self
                                            .selection
                                            .selected_commit_file_diff
                                            .as_ref()
                                            .and_then(|d| d.hunks.get(hunk_idx))
                                            .map(|h| h.header.as_str())
                                        {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(header)
                                                        .monospace()
                                                        .color(to_color32(self.palette.accent)),
                                                )
                                                .selectable(false),
                                            );
                                        }
                                    }
                                    UnifiedDiffRow::Line { hunk_idx, line_idx } => {
                                        self.paint_commit_diff_line(
                                            ui, r_idx, hunk_idx, line_idx, dark, &font, lang, tr,
                                        );
                                    }
                                }
                            }
                        });
                        crate::widgets::diff_overview_bar::DiffScrollMetrics::from_output(&out)
                    },
                );
            });
        let commit_ctx = ui.ctx().clone();
        let pane_id = egui::Id::new("commit_diff_sel");
        let rows_ref = &self.caches.commit_diff_rows.rows;
        let diff_ref = self.selection.selected_commit_file_diff.as_ref();
        crate::widgets::diff_text_selection::finalize_pane_selection_shortcuts(
            &commit_ctx,
            pane_id,
            row_count,
            |idx| match *rows_ref.get(idx)? {
                UnifiedDiffRow::Line { hunk_idx, line_idx } => diff_ref?
                    .hunks
                    .get(hunk_idx)?
                    .lines
                    .get(line_idx)
                    .map(|l| l.text.as_str()),
                UnifiedDiffRow::HunkHeader { hunk_idx } => {
                    diff_ref?.hunks.get(hunk_idx).map(|h| h.header.as_str())
                }
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_commit_diff_line(
        &mut self,
        ui: &mut egui::Ui,
        r_idx: usize,
        hunk_idx: usize,
        line_idx: usize,
        dark: bool,
        font: &FontId,
        lang: SyntaxLanguage,
        tr: &'static I18n,
    ) {
        let Some(line) = self
            .selection
            .selected_commit_file_diff
            .as_ref()
            .and_then(|d| d.hunks.get(hunk_idx))
            .and_then(|h| h.lines.get(line_idx))
        else {
            return;
        };
        let (old_lineno, new_lineno, kind, text) =
            (line.old_lineno, line.new_lineno, line.kind, line.text.clone());
        let (row_bg, pfx_col, pfx) = match kind {
            DiffLineKind::Context => (transparent(), to_color32(self.palette.text_muted), ' '),
            DiffLineKind::Addition => (
                to_color32(self.palette.diff_add_bg),
                to_color32(self.palette.diff_add_fg),
                '+',
            ),
            DiffLineKind::Deletion => (
                to_color32(self.palette.diff_del_bg),
                to_color32(self.palette.diff_del_fg),
                '-',
            ),
        };
        let search_matches = if self.selection.commit_diff_search.open {
            self.selection.commit_diff_search.matches_for_row(r_idx, 0)
        } else {
            Vec::new()
        };
        let emphasis_hash = stable_hash(&search_matches);
        let job_arc = self.caches.syntax_jobs.get_or_build_for_lang(
            &text,
            new_lineno.or(old_lineno).unwrap_or(r_idx),
            lang,
            dark,
            font,
            emphasis_hash,
            || {
                syntax_highlight_line_job_with_matches(
                    &text,
                    lang,
                    font.clone(),
                    &self.palette,
                    None,
                    &search_matches,
                )
            },
        );
        egui::Frame::NONE.fill(row_bg).show(ui, |ui| {
            ui.set_min_height(20.0);
            ui.horizontal(|ui| {
                let lineno = new_lineno
                    .or(old_lineno)
                    .map(|n| format!("{n:>4}"))
                    .unwrap_or_else(|| "    ".to_string());
                ui.add(
                    egui::Label::new(
                        RichText::new(lineno)
                            .monospace()
                            .size(11.0)
                            .color(to_color32(self.palette.text_muted)),
                    )
                    .selectable(false),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(pfx.to_string())
                            .monospace()
                            .strong()
                            .size(12.0)
                            .color(pfx_col),
                    )
                    .selectable(false),
                );
                let galley = ui.fonts(|f| f.layout_job((*job_arc).clone()));
                let code_w = galley.size().x.max(ui.available_width().max(24.0));
                let (code_rect, _) =
                    ui.allocate_exact_size(egui::Vec2::new(code_w, 20.0), egui::Sense::hover());
                let galley_pos = egui::Pos2::new(
                    code_rect.left(),
                    code_rect.center().y - galley.size().y * 0.5,
                );
                let pane_id = egui::Id::new("commit_diff_sel");
                let (cell_resp, _) =
                    crate::widgets::diff_text_selection::interact_and_paint_cell_selection(
                        ui,
                        &self.palette,
                        pane_id,
                        r_idx,
                        code_rect,
                        galley_pos,
                        &galley,
                        &text,
                    );
                let safe_clip = code_rect.intersect(ui.clip_rect());
                let code_painter = ui.painter_at(safe_clip);
                paint_indent_guides(
                    &code_painter,
                    code_rect.left(),
                    code_rect.top(),
                    code_rect.bottom(),
                    &text,
                    font.size * 0.60,
                    &self.palette,
                );
                code_painter.galley(galley_pos, galley, to_color32(self.palette.text_primary));
                cell_resp.context_menu(|ui| {
                    crate::widgets::diff_text_selection::render_pane_copy_menu_items(
                        ui, pane_id, &text, tr,
                    );
                });
            });
        });
    }
}
