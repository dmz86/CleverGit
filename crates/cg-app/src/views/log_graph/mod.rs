pub(crate) mod context_menu;
pub(crate) mod table;

use cg_core::I18n;
use cg_diff::DiffLineKind;
use cg_git::ResetMode;
use cg_graph::CommitGraphLayout;
use eframe::egui::{self, FontFamily, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};

use crate::app::CleverGitApp;
use crate::icons::{UtilityIconKind, paint_utility_icon};
use crate::state::caches::{UnifiedDiffRow, stable_hash};
use crate::syntax::guides::paint_indent_guides;
use crate::syntax::{SyntaxLanguage, syntax_highlight_line_job_with_matches};
use crate::theme::palette::{panel_border_color, transparent};
use crate::theme::to_color32;
use crate::widgets::binary_preview::render_binary_pair_preview_scoped;
use crate::widgets::diff_search::{
    DiffSearchMatch, find_match_byte_ranges, render_diff_search_bar,
};
use crate::widgets::splitter::interact_and_paint_splitter;
use crate::worker::{LocalGitOp, MutationPostHint};

impl CleverGitApp {
    pub(crate) fn render_log_graph_perspective(&mut self, ui: &mut egui::Ui) {
        let tr = self.config.i18n();
        let ctx = ui.ctx().clone();
        self.render_log_graph_toolbar(ui, &ctx);
        ui.add_space(6.0);

        let avail = ui.available_rect_before_wrap();
        if avail.width() < 40.0 || avail.height() < 40.0 {
            return;
        }
        let splitter_w = 6.0;
        let ratio = self.selection.log_split_ratio.clamp(0.30, 0.72);
        let left_w = ((avail.width() - splitter_w) * ratio).max(240.0);
        let right_w = (avail.width() - left_w - splitter_w).max(200.0);

        let left_rect = Rect::from_min_size(avail.min, Vec2::new(left_w, avail.height()));
        let split_rect = Rect::from_min_size(
            Pos2::new(left_rect.max.x, avail.min.y),
            Vec2::new(splitter_w, avail.height()),
        );
        let right_rect = Rect::from_min_size(
            Pos2::new(split_rect.max.x, avail.min.y),
            Vec2::new(right_w, avail.height()),
        );

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(left_rect), |ui| {
            ui.set_clip_rect(left_rect);
            self.render_commit_graph_table(ui, left_rect.height());
        });

        let dx = interact_and_paint_splitter(ui, split_rect, "log_graph_v_split", true, &self.palette);
        if dx.abs() > 0.0 {
            self.selection.log_split_ratio =
                ((left_w + dx) / (avail.width() - splitter_w)).clamp(0.30, 0.72);
            self.mark_config_dirty(&ctx);
        }

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_rect), |ui| {
            ui.set_clip_rect(right_rect);
            self.render_log_commit_inspector_pane(ui, &ctx, tr);
        });
        ui.advance_cursor_after_rect(avail);
    }

    fn render_log_graph_toolbar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let avail_w = ui.available_width();
        let search_w = (avail_w * 0.30).clamp(130.0, 260.0);
        let regex_w = (avail_w * 0.30).clamp(130.0, 280.0);
        let bg = to_color32(self.palette.bg_primary);

        ui.horizontal_wrapped(|ui| {
            let (ic_r, _) = ui.allocate_exact_size(Vec2::new(14.0, 16.0), Sense::hover());
            paint_utility_icon(
                ui.painter(),
                ic_r.center(),
                12.0,
                UtilityIconKind::Search,
                to_color32(self.palette.text_muted),
                bg,
            );
            ui.label(RichText::new(tr.log_filter_commits).strong());
            let mut search_te = egui::TextEdit::singleline(&mut self.selection.log_search_query)
                .hint_text(tr.log_search_hint)
                .desired_width(search_w);
            if !self.caches.log_filter.regex_valid {
                search_te = search_te.text_color(to_color32(self.palette.diff_del_fg));
            }
            let search_resp = ui.add(search_te);
            if !self.caches.log_filter.regex_valid {
                search_resp.on_hover_text(tr.files_invalid_regex);
            }
            if !self.selection.log_search_query.is_empty() && ui.small_button(tr.log_clear).clicked() {
                self.selection.log_search_query.clear();
            }

            ui.separator();
            ui.label(
                RichText::new(tr.log_ref_grouping)
                    .size(12.0)
                    .color(to_color32(self.palette.text_muted)),
            );
            let resp = ui.add(egui::TextEdit::singleline(&mut self.config.ref_group_spec).desired_width(regex_w));
            if resp.changed() {
                let rules = self.caches.ref_group_spec.get_or_compile(&self.config.ref_group_spec).to_vec();
                self.graph_layout = CommitGraphLayout::build_with_rules(&self.snapshot.commits, &rules);
                self.mark_config_dirty(ctx);
            }

            // Structured Smart Filters: Author, File Path, Visible Branches (`≡`), Overlap toggle
            let filter_w = (avail_w * 0.14).clamp(80.0, 140.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.parity.log_author_filter)
                    .hint_text(tr.log_filter_author)
                    .desired_width(filter_w),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.parity.log_path_filter)
                    .hint_text(tr.log_filter_path)
                    .desired_width(filter_w),
            );

            // `≡` Visible Branches / Tags filter menu
            let br_count = self.parity.log_visible_branches.len();
            let br_lbl = if br_count == 0 {
                format!("{} (All)", tr.log_visible_branches)
            } else {
                format!("{} ({br_count})", tr.log_visible_branches)
            };
            let mut reload_filtered_branches = false;
            ui.menu_button(br_lbl, |ui| {
                if ui
                    .button("Show All Branches")
                    .clicked()
                {
                    self.parity.log_visible_branches.clear();
                    self.parity.log_filtered_commits = None;
                    ui.close_menu();
                }
                if !self.snapshot.head_branch.is_empty()
                    && ui
                        .button(format!("Current Only ({})", self.snapshot.head_branch))
                        .clicked()
                {
                    self.parity.log_visible_branches.clear();
                    self.parity
                        .log_visible_branches
                        .insert(self.snapshot.head_branch.clone());
                    reload_filtered_branches = true;
                    ui.close_menu();
                }
                ui.separator();
                let local_names: Vec<String> = self
                    .snapshot
                    .branches_local
                    .iter()
                    .take(20)
                    .map(|b| b.name.clone())
                    .collect();
                for name in local_names {
                    let mut checked = self.parity.log_visible_branches.contains(&name);
                    if ui.checkbox(&mut checked, &name).changed() {
                        if checked {
                            self.parity.log_visible_branches.insert(name);
                        } else {
                            self.parity.log_visible_branches.remove(&name);
                        }
                        reload_filtered_branches = true;
                    }
                }
            });
            if reload_filtered_branches {
                if self.parity.log_visible_branches.is_empty() {
                    self.parity.log_filtered_commits = None;
                } else if let Some(repo) = self.config.active_repo_path.clone() {
                    let branches: Vec<String> =
                        self.parity.log_visible_branches.iter().cloned().collect();
                    let author = (!self.parity.log_author_filter.trim().is_empty())
                        .then(|| self.parity.log_author_filter.trim().to_string());
                    let file_path = (!self.parity.log_path_filter.trim().is_empty())
                        .then(|| self.parity.log_path_filter.trim().to_string());
                    self.dispatch_parity_job(
                        ctx,
                        tr.log_visible_branches,
                        crate::worker::parity_jobs::ParityJobOp::LoadFilteredLog {
                            repo,
                            branches,
                            author,
                            file_path,
                            limit: self.selection.log_max_commits,
                        },
                    );
                }
            }

            if ui
                .selectable_label(self.parity.show_overlap_column, tr.log_col_overlap)
                .clicked()
            {
                self.parity.show_overlap_column = !self.parity.show_overlap_column;
            }
        });
    }

    fn render_log_commit_inspector_pane(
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
                            LocalGitOp::CherryPick { repo, oid: oid.to_string(), no_commit: false },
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
                            LocalGitOp::RevertCommit { repo, oid: oid.to_string() },
                            tr.log_ctx_revert,
                            format!("{} ({})", tr.log_ctx_revert, &oid[..oid.len().min(7)]),
                            MutationPostHint::None,
                        );
                    }
                    if ui.small_button(tr.log_ctx_reset_soft_desc).clicked()
                        && let Some(repo) = self.config.active_repo_path.clone()
                    {
                        self.dispatch_local_git_action(
                            ctx,
                            LocalGitOp::ResetToCommit { repo, oid: oid.to_string(), mode: ResetMode::Soft },
                            tr.log_ctx_reset_soft_desc,
                            tr.log_ctx_reset_soft_desc.to_string(),
                            MutationPostHint::None,
                        );
                    }
                    if ui.small_button(tr.log_ctx_reset_mixed_desc).clicked()
                        && let Some(repo) = self.config.active_repo_path.clone()
                    {
                        self.dispatch_local_git_action(
                            ctx,
                            LocalGitOp::ResetToCommit { repo, oid: oid.to_string(), mode: ResetMode::Mixed },
                            tr.log_ctx_reset_mixed_desc,
                            tr.log_ctx_reset_mixed_desc.to_string(),
                            MutationPostHint::None,
                        );
                    }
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
                            self.render_bugtraq_links_row(ui, &self.selection.selected_commit_body);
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

    fn render_log_commit_changed_files(
        &self,
        ui: &mut egui::Ui,
        _oid: &str,
        tr: &'static I18n,
        select_commit_file_path: &mut Option<String>,
        compare_commit_file: &mut Option<(String, Option<String>)>,
    ) {
        let cfiles_len = self.selection.selected_commit_files.len();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{} ({cfiles_len})", tr.log_changed_files))
                    .strong()
                    .size(12.0),
            );
            if let Some(sel_path) = self.selection.selected_commit_file_path.as_ref()
                && ui.small_button(tr.changes_side_by_side).clicked()
            {
                let orig = self
                    .selection
                    .selected_commit_files
                    .iter()
                    .find(|f| &f.path == sel_path)
                    .and_then(|f| f.orig_path.clone());
                *compare_commit_file = Some((sel_path.clone(), orig));
            }
        });

        egui::ScrollArea::vertical()
            .id_salt("commit_changed_files_scroll")
            .max_height(130.0)
            .auto_shrink([false, false])
            .show_rows(ui, 20.0, cfiles_len, |ui, row_range| {
                for idx in row_range {
                    let cf = &self.selection.selected_commit_files[idx];
                    let (badge_col, badge_tip) =
                        commit_file_status_badge_info(&cf.status, &self.palette, tr);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("[{}]", cf.status))
                                .monospace()
                                .color(badge_col),
                        )
                        .on_hover_text(badge_tip);
                        let sel =
                            self.selection.selected_commit_file_path.as_deref() == Some(&cf.path);
                        let resp = ui
                            .selectable_label(sel, RichText::new(&cf.path).monospace())
                            .on_hover_text(tr.changes_side_by_side);
                        if resp.double_clicked() {
                            *compare_commit_file = Some((cf.path.clone(), cf.orig_path.clone()));
                        } else if resp.clicked() {
                            *select_commit_file_path = Some(cf.path.clone());
                        }
                        ui.label(
                            RichText::new(format!("+{} -{}", cf.additions, cf.deletions))
                                .monospace()
                                .size(11.5)
                                .color(to_color32(self.palette.text_muted)),
                        );
                    });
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
        if let Some(meta) = self
            .selection
            .selected_commit_file_meta
            .as_ref()
            .filter(|m| m.any_binary())
            .cloned()
        {
            if let Some(preview) = meta.binary_preview {
                render_binary_pair_preview_scoped(
                    ui,
                    &preview,
                    &mut self.caches.binary_textures,
                    self.caches.commit_diff_generation,
                    true,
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
            return;
        }
        if self.selection.selected_commit_file_diff.is_none() {
            return;
        }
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
                scroll_area.show_rows(ui, 20.0, row_count, |ui, row_range| {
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
                                    ui.label(
                                        RichText::new(header)
                                            .monospace()
                                            .color(to_color32(self.palette.accent)),
                                    );
                                }
                            }
                            UnifiedDiffRow::Line { hunk_idx, line_idx } => {
                                self.paint_commit_diff_line(
                                    ui, r_idx, hunk_idx, line_idx, dark, &font, lang,
                                );
                            }
                        }
                    }
                });
            });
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
                ui.label(
                    RichText::new(lineno)
                        .monospace()
                        .size(11.0)
                        .color(to_color32(self.palette.text_muted)),
                );
                ui.label(
                    RichText::new(pfx.to_string())
                        .monospace()
                        .strong()
                        .size(12.0)
                        .color(pfx_col),
                );
                let code_resp = ui.label((*job_arc).clone());
                paint_indent_guides(
                    &ui.painter_at(code_resp.rect.intersect(ui.clip_rect())),
                    code_resp.rect.left(),
                    code_resp.rect.top(),
                    code_resp.rect.bottom(),
                    &text,
                    font.size * 0.60,
                    &self.palette,
                );
            });
        });
    }
}

fn commit_file_status_badge_info(
    status: &str,
    palette: &cg_core::ThemePalette,
    tr: &'static I18n,
) -> (egui::Color32, String) {
    let first = status.chars().next().unwrap_or('M');
    let col = match first {
        'A' => to_color32(palette.diff_add_fg),
        'D' => to_color32(palette.diff_del_fg),
        'R' | 'C' => to_color32(palette.accent),
        _ => to_color32(palette.wt_index_modified),
    };
    let decode = |c: char| -> &'static str {
        match c {
            'A' => tr.file_state_added,
            'D' => tr.file_state_removed,
            'M' => tr.file_state_modified,
            'R' => tr.file_state_renamed,
            'C' => tr.file_state_copied,
            _ => tr.file_state_modified,
        }
    };
    let tip = if status.len() > 1 && status.chars().all(|c| c.is_ascii_alphabetic()) {
        // Multi-parent combined diff code (e.g. MM, MMA, MMM)
        status
            .chars()
            .enumerate()
            .map(|(i, c)| format!("P{}: {}", i + 1, decode(c)))
            .collect::<Vec<_>>()
            .join(" | ")
    } else if first == 'R' || first == 'C' {
        let pct = status.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        if pct.is_empty() {
            decode(first).to_string()
        } else {
            format!("{} ({pct}%)", decode(first))
        }
    } else {
        decode(first).to_string()
    };
    (col, tip)
}
