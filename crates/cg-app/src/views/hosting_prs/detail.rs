use cg_core::I18n;
use cg_diff::{DiffHunk, DiffLine, DiffLineKind, FileDiffDocument};
use cg_providers::{CiCheckStatus, MergeStrategy, PrChangedFile, PullRequestState};
use eframe::egui::{self, Align, CornerRadius, FontFamily, FontId, Layout, RichText, Stroke, Vec2};

use crate::app::CleverGitApp;
use crate::state::PrDetailTab;
use crate::theme::fonts::measure_text_width;
use crate::theme::palette::{on_accent, on_dark_badge, panel_border_color};
use crate::theme::to_color32;

use super::list::localized_ci_label;

fn parse_hunk_header_offsets(header: &str) -> Option<(usize, usize, usize, usize)> {
    let rest = header.strip_prefix("@@")?.trim_start();
    let inner = rest.split("@@").next()?.trim();
    let mut old_part = None;
    let mut new_part = None;
    for tok in inner.split_whitespace() {
        if let Some(s) = tok.strip_prefix('-') {
            old_part = Some(s);
        } else if let Some(s) = tok.strip_prefix('+') {
            new_part = Some(s);
        }
    }
    let parse_range = |part: &str| -> Option<(usize, usize)> {
        if let Some((start_s, count_s)) = part.split_once(',') {
            Some((start_s.parse().ok()?, count_s.parse().ok()?))
        } else {
            Some((part.parse().ok()?, 1))
        }
    };
    let (old_start, old_count) = parse_range(old_part?)?;
    let (new_start, new_count) = parse_range(new_part?)?;
    Some((old_start, old_count, new_start, new_count))
}

fn push_pr_diff_hunk(
    hunks: &mut Vec<DiffHunk>,
    header: String,
    old_start: usize,
    parsed_old_count: Option<usize>,
    new_start: usize,
    parsed_new_count: Option<usize>,
    lines: Vec<DiffLine>,
) {
    if lines.is_empty() {
        return;
    }
    let old_count = parsed_old_count.unwrap_or_else(|| {
        lines
            .iter()
            .filter(|l| matches!(l.kind, DiffLineKind::Context | DiffLineKind::Deletion))
            .count()
    });
    let new_count = parsed_new_count.unwrap_or_else(|| {
        lines
            .iter()
            .filter(|l| matches!(l.kind, DiffLineKind::Context | DiffLineKind::Addition))
            .count()
    });
    hunks.push(DiffHunk {
        header,
        old_start,
        old_count,
        new_start,
        new_count,
        hidden_before: 0,
        hidden_old_start: 0,
        hidden_new_start: 0,
        lines,
    });
}

pub(crate) fn pr_changed_file_to_diff_doc(file: &PrChangedFile) -> FileDiffDocument {
    let mut hunks = Vec::new();
    let mut cur_header = String::from("@@ -1,1 +1,1 @@");
    let mut cur_lines = Vec::new();
    let mut additions = 0usize;
    let mut deletions = 0usize;
    let mut cur_old_start = 1usize;
    let mut cur_new_start = 1usize;
    let mut cur_old_count: Option<usize> = None;
    let mut cur_new_count: Option<usize> = None;
    let mut old_ln = 1usize;
    let mut new_ln = 1usize;

    for raw in file.patch.lines() {
        if raw.starts_with("@@") {
            push_pr_diff_hunk(
                &mut hunks,
                std::mem::replace(&mut cur_header, raw.to_string()),
                cur_old_start,
                cur_old_count.take(),
                cur_new_start,
                cur_new_count.take(),
                std::mem::take(&mut cur_lines),
            );
            if let Some((os, oc, ns, nc)) = parse_hunk_header_offsets(raw) {
                cur_old_start = os;
                cur_new_start = ns;
                cur_old_count = Some(oc);
                cur_new_count = Some(nc);
                old_ln = os;
                new_ln = ns;
            } else {
                cur_old_start = 1;
                cur_new_start = 1;
                old_ln = 1;
                new_ln = 1;
            }
        } else if raw.starts_with("\\ ") {
            continue;
        } else if let Some(added) = raw.strip_prefix('+') {
            additions += 1;
            cur_lines.push(DiffLine {
                kind: DiffLineKind::Addition,
                old_lineno: None,
                new_lineno: Some(new_ln),
                text: added.to_string(),
                eol_suffix: "\n".to_string(),
                moved_group_id: None,
            });
            new_ln += 1;
        } else if let Some(deleted) = raw.strip_prefix('-') {
            deletions += 1;
            cur_lines.push(DiffLine {
                kind: DiffLineKind::Deletion,
                old_lineno: Some(old_ln),
                new_lineno: None,
                text: deleted.to_string(),
                eol_suffix: "\n".to_string(),
                moved_group_id: None,
            });
            old_ln += 1;
        } else {
            let ctx_text = raw.strip_prefix(' ').unwrap_or(raw);
            cur_lines.push(DiffLine {
                kind: DiffLineKind::Context,
                old_lineno: Some(old_ln),
                new_lineno: Some(new_ln),
                text: ctx_text.to_string(),
                eol_suffix: "\n".to_string(),
                moved_group_id: None,
            });
            old_ln += 1;
            new_ln += 1;
        }
    }
    push_pr_diff_hunk(
        &mut hunks,
        cur_header,
        cur_old_start,
        cur_old_count,
        cur_new_start,
        cur_new_count,
        cur_lines,
    );
    FileDiffDocument {
        file_path: file.filename.clone(),
        eol_label: "Unix".to_string(),
        hunks,
        additions: additions.max(file.additions),
        deletions: deletions.max(file.deletions),
        ..Default::default()
    }
}

impl CleverGitApp {
    pub(crate) fn render_pr_detail_pane(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let Some(pr_idx) = self
            .hosting_ui
            .selected_pr_number
            .and_then(|num| self.hosting_ui.pull_requests.iter().position(|p| p.number == num))
            .or_else(|| (!self.hosting_ui.pull_requests.is_empty()).then_some(0))
        else {
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new(tr.pr_none_selected).color(to_color32(self.palette.text_muted)),
                );
            });
            return;
        };

        let avail = ui.available_rect_before_wrap();
        let btn_font = FontId::new(12.0, FontFamily::Proportional);
        let active_merge_lbl = localized_merge_strategy_label(self.hosting_ui.pr_merge_strategy, tr);
        let footer_btns_w = measure_text_width(ui, btn_font.clone(), tr.pr_checkout_local) + 20.0
            + measure_text_width(ui, btn_font.clone(), tr.pr_request_changes) + 20.0
            + measure_text_width(ui, btn_font.clone(), tr.pr_close_btn) + 20.0
            + measure_text_width(ui, btn_font.clone(), tr.pr_approve) + 20.0
            + measure_text_width(ui, btn_font, active_merge_lbl) + 20.0
            + 90.0;
        let two_row_footer = footer_btns_w > (avail.width() - 20.0);
        let footer_h = if two_row_footer { 68.0 } else { 38.0 };
        let gap = 6.0;
        let body_h = (avail.height() - footer_h - gap).max(80.0);

        let body_rect = egui::Rect::from_min_size(avail.min, Vec2::new(avail.width(), body_h));
        let footer_rect = egui::Rect::from_min_size(
            egui::Pos2::new(avail.min.x, body_rect.max.y + gap),
            Vec2::new(avail.width(), footer_h),
        );

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(body_rect), |ui| {
            ui.set_clip_rect(body_rect);
            egui::Frame::NONE
                .fill(to_color32(self.palette.bg_elevated))
                .stroke(Stroke::new(1.0, panel_border_color(&self.palette)))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    let inner_h = (body_h - 20.0).max(40.0);
                    let inner_w = (body_rect.width() - 24.0).max(120.0);
                    ui.set_min_width(inner_w);
                    ui.set_min_height(inner_h);
                    ui.set_max_height(inner_h);
                    self.render_pr_detail_body(ui, ctx, pr_idx, tr);
                });
        });

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(footer_rect), |ui| {
            ui.set_clip_rect(footer_rect);
            self.render_pr_sticky_footer(ui, ctx, pr_idx, two_row_footer, tr);
        });
        ui.advance_cursor_after_rect(avail);
    }

    fn render_pr_detail_body(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        pr_idx: usize,
        tr: &'static I18n,
    ) {
        let pr = &self.hosting_ui.pull_requests[pr_idx];
        let pr_num = pr.number;
        ui.label(RichText::new(format!("#{} {}", pr.number, pr.title)).strong().size(15.0));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!("{} -> {}", pr.source_branch, pr.target_branch))
                    .monospace()
                    .size(11.5)
                    .color(to_color32(self.palette.accent)),
            );
            let ci_col = match pr.ci_status {
                CiCheckStatus::Success => to_color32(self.palette.accent_mint),
                CiCheckStatus::Failed => to_color32(self.palette.accent_rose),
                CiCheckStatus::Running | CiCheckStatus::Warning => {
                    to_color32(self.palette.accent_amber)
                }
            };
            ui.label(
                RichText::new(format!("CI: {}", localized_ci_label(pr.ci_status, tr)))
                    .strong()
                    .size(11.5)
                    .color(ci_col),
            );
            if self.hosting_ui.pr_details_loading {
                ui.spinner();
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            for (tab, lbl) in [
                (PrDetailTab::Overview, tr.pr_tab_overview),
                (
                    PrDetailTab::Commits,
                    tr.pr_tab_commits,
                ),
                (
                    PrDetailTab::FilesChanged,
                    tr.pr_tab_files,
                ),
                (
                    PrDetailTab::CiChecks,
                    tr.pr_tab_ci,
                ),
            ] {
                if ui
                    .selectable_label(self.hosting_ui.pr_detail_tab == tab, lbl)
                    .clicked()
                {
                    self.hosting_ui.pr_detail_tab = tab;
                }
            }
        });
        ui.separator();

        match self.hosting_ui.pr_detail_tab {
            PrDetailTab::Overview => self.render_pr_overview_tab(ui, ctx, pr_idx, pr_num, tr),
            PrDetailTab::Commits => self.render_pr_commits_tab(ui, tr),
            PrDetailTab::FilesChanged => self.render_pr_files_tab(ui, ctx, tr),
            PrDetailTab::CiChecks => self.render_pr_ci_tab(ui, tr),
        }
    }

    fn render_pr_overview_tab(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        pr_idx: usize,
        pr_num: u64,
        tr: &'static I18n,
    ) {
        let comments = self.hosting_ui.pull_requests[pr_idx].comments.clone();
        let desc = self.hosting_ui.pull_requests[pr_idx].description.clone();
        ui.label(RichText::new(&desc).size(12.5));
        ui.add_space(6.0);
        ui.label(RichText::new(format!("{} ({})", tr.pr_review_comments, comments.len())).strong());

        let scroll_h = (ui.available_height() - 62.0).max(48.0);
        egui::ScrollArea::vertical()
            .id_salt("hosting_pr_comments_scroll")
            .max_height(scroll_h)
            .auto_shrink([false, false])
            .show_rows(ui, 44.0, comments.len(), |ui, row_range| {
                for idx in row_range {
                    let c = &comments[idx];
                    ui.vertical(|ui| {
                        ui.set_min_height(40.0);
                        ui.set_max_height(40.0);
                        let loc = if c.file_path.is_empty() {
                            format!("@{} ({})", c.author, c.created_at)
                        } else {
                            format!("@{} {}:{} ({})", c.author, c.file_path, c.line, c.created_at)
                        };
                        ui.add(
                            egui::Label::new(
                                RichText::new(loc)
                                    .size(11.5)
                                    .color(to_color32(self.palette.accent)),
                            )
                            .truncate(),
                        );
                        ui.add(egui::Label::new(c.body.replace('\n', " ")).truncate())
                            .on_hover_text(&c.body);
                    });
                }
            });

        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.hosting_ui.pr_comment_file)
                    .hint_text(tr.cs_file_label)
                    .desired_width(120.0),
            );
            ui.add(
                egui::DragValue::new(&mut self.hosting_ui.pr_comment_line)
                    .range(0..=100_000)
                    .prefix("#"),
            );
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.hosting_ui.new_review_comment)
                    .hint_text(tr.pr_comment_hint)
                    .desired_width((ui.available_width() - 95.0).max(80.0)),
            );
            let hosting_busy = self.jobs.is_hosting_busy();
            let can_post =
                !hosting_busy && !self.hosting_ui.new_review_comment.trim().is_empty();
            if ui
                .add_enabled(can_post, egui::Button::new(tr.pr_comment_btn))
                .clicked()
            {
                self.spawn_pr_add_comment(ctx, pr_num);
            }
        });
    }

    fn render_pr_commits_tab(&self, ui: &mut egui::Ui, tr: &'static I18n) {
        let count = self.hosting_ui.pr_commits.len();
        if count == 0 {
            ui.label(
                RichText::new(tr.hosting_sync_live)
                    .size(12.0)
                    .color(to_color32(self.palette.text_muted)),
            );
            return;
        }
        let h = ui.available_height().max(48.0);
        egui::ScrollArea::vertical()
            .id_salt("hosting_pr_commits_scroll")
            .max_height(h)
            .auto_shrink([false, false])
            .show_rows(ui, 38.0, count, |ui, row_range| {
                for idx in row_range {
                    let c = &self.hosting_ui.pr_commits[idx];
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(&c.short_sha)
                                .monospace()
                                .size(11.5)
                                .color(to_color32(self.palette.accent)),
                        );
                        ui.add(egui::Label::new(c.message.lines().next().unwrap_or("")).truncate())
                            .on_hover_text(&c.message);
                    });
                    ui.label(
                        RichText::new(format!("{}  •  {}", c.author, c.date))
                            .size(10.5)
                            .color(to_color32(self.palette.text_muted)),
                    );
                }
            });
    }

    fn render_pr_files_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, tr: &'static I18n) {
        let count = self.hosting_ui.pr_files.len();
        if count == 0 {
            ui.label(
                RichText::new(tr.hosting_sync_live)
                    .size(12.0)
                    .color(to_color32(self.palette.text_muted)),
            );
            return;
        }
        if self.hosting_ui.pr_selected_file_idx >= count {
            self.hosting_ui.pr_selected_file_idx = 0;
        }
        let sel_idx = self.hosting_ui.pr_selected_file_idx;
        let selected_file = self.hosting_ui.pr_files[sel_idx].clone();
        let ai_busy = self.jobs.is_ai_busy();

        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !ai_busy,
                    egui::Button::new(
                        RichText::new(tr.pr_ai_explain_diff)
                            .strong()
                            .color(on_dark_badge(&self.palette)),
                    )
                    .fill(to_color32(self.palette.accent_indigo))
                    .small(),
                )
                .clicked()
            {
                let doc = pr_changed_file_to_diff_doc(&selected_file);
                self.spawn_ai_explain_diff(ctx, doc);
            }
            if ai_busy {
                ui.spinner();
            }
        });
        if let Some(err) = self.hosting_ui.pr_ai_error.clone() {
            let rose = to_color32(self.palette.accent_rose);
            ui.horizontal(|ui| {
                ui.label(RichText::new(err).size(11.5).color(rose));
                if ui.small_button(tr.status_dismiss).clicked() {
                    self.hosting_ui.pr_ai_error = None;
                }
            });
        }
        if let Some(expl) = self.hosting_ui.pr_ai_explanation.clone() {
            let indigo = to_color32(self.palette.accent_indigo);
            egui::Frame::NONE
                .fill(indigo.gamma_multiply(0.12))
                .stroke(Stroke::new(1.0, indigo))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(tr.ai_diff_explain_title)
                                .strong()
                                .size(11.5)
                                .color(indigo),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button(tr.status_dismiss).clicked() {
                                self.hosting_ui.pr_ai_explanation = None;
                            }
                        });
                    });
                    ui.label(RichText::new(expl).size(11.5));
                });
        }

        let files_h = (ui.available_height() * 0.34).clamp(48.0, 120.0);
        egui::ScrollArea::vertical()
            .id_salt("hosting_pr_files_scroll")
            .max_height(files_h)
            .auto_shrink([false, false])
            .show_rows(ui, 20.0, count, |ui, row_range| {
                for idx in row_range {
                    let f = &self.hosting_ui.pr_files[idx];
                    let lbl = format!("{} (+{} -{})", f.filename, f.additions, f.deletions);
                    if ui
                        .selectable_label(self.hosting_ui.pr_selected_file_idx == idx, lbl)
                        .clicked()
                    {
                        self.hosting_ui.pr_selected_file_idx = idx;
                        self.hosting_ui.pr_comment_file = f.filename.clone();
                    }
                }
            });
        ui.separator();

        let patch_lines: Vec<&str> = selected_file.patch.lines().collect();
        let patch_h = ui.available_height().max(48.0);
        egui::ScrollArea::both()
            .id_salt("hosting_pr_patch_scroll")
            .max_height(patch_h)
            .auto_shrink([false, false])
            .show_rows(ui, 18.0, patch_lines.len().max(1), |ui, row_range| {
                for idx in row_range {
                    let line = patch_lines.get(idx).copied().unwrap_or("");
                    let col = if line.starts_with('+') {
                        to_color32(self.palette.accent_mint)
                    } else if line.starts_with('-') {
                        to_color32(self.palette.accent_rose)
                    } else if line.starts_with("@@") {
                        to_color32(self.palette.accent)
                    } else {
                        to_color32(self.palette.text_primary)
                    };
                    ui.label(RichText::new(line).monospace().size(11.5).color(col));
                }
            });
    }

    fn render_pr_ci_tab(&self, ui: &mut egui::Ui, tr: &'static I18n) {
        let count = self.hosting_ui.pr_ci_checks.len();
        if count == 0 {
            ui.label(
                RichText::new(tr.hosting_sync_live)
                    .size(12.0)
                    .color(to_color32(self.palette.text_muted)),
            );
            return;
        }
        let h = ui.available_height().max(48.0);
        egui::ScrollArea::vertical()
            .id_salt("hosting_pr_ci_scroll")
            .max_height(h)
            .auto_shrink([false, false])
            .show_rows(ui, 26.0, count, |ui, row_range| {
                for idx in row_range {
                    let run = &self.hosting_ui.pr_ci_checks[idx];
                    let col = match run.status {
                        CiCheckStatus::Success => to_color32(self.palette.accent_mint),
                        CiCheckStatus::Failed => to_color32(self.palette.accent_rose),
                        CiCheckStatus::Running | CiCheckStatus::Warning => {
                            to_color32(self.palette.accent_amber)
                        }
                    };
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(localized_ci_label(run.status, tr))
                                .strong()
                                .size(11.0)
                                .color(col),
                        );
                        ui.label(RichText::new(&run.name).size(12.0));
                        if !run.conclusion.is_empty() {
                            ui.label(
                                RichText::new(&run.conclusion)
                                    .size(11.0)
                                    .color(to_color32(self.palette.text_muted)),
                            );
                        }
                    });
                }
            });
    }

    fn render_pr_sticky_footer(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        pr_idx: usize,
        two_row_footer: bool,
        tr: &'static I18n,
    ) {
        let pr = &self.hosting_ui.pull_requests[pr_idx];
        let source_br = pr.source_branch.clone();
        let pr_num = pr.number;
        let is_open = matches!(pr.state, PullRequestState::Open | PullRequestState::Draft);
        let hosting_busy = self.jobs.is_hosting_busy();

        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_secondary))
            .stroke(Stroke::new(1.0, panel_border_color(&self.palette)))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width().max(80.0));
                if two_row_footer {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            self.paint_pr_footer_left_actions(
                                ui, ctx, &source_br, pr_num, is_open, hosting_busy, tr,
                            );
                        });
                        ui.add_space(4.0);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            self.paint_pr_footer_approve_merge(
                                ui, ctx, pr_num, is_open, hosting_busy, tr,
                            );
                        });
                    });
                } else {
                    ui.horizontal(|ui| {
                        self.paint_pr_footer_left_actions(
                            ui, ctx, &source_br, pr_num, is_open, hosting_busy, tr,
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            self.paint_pr_footer_approve_merge(
                                ui, ctx, pr_num, is_open, hosting_busy, tr,
                            );
                        });
                    });
                }
            });
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_pr_footer_left_actions(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        source_br: &str,
        pr_num: u64,
        is_open: bool,
        hosting_busy: bool,
        tr: &'static I18n,
    ) {
        if ui.button(tr.pr_checkout_local).clicked() {
            self.checkout_target_with_autostash(ctx, source_br);
        }
        if ui
            .add_enabled(!hosting_busy && is_open, egui::Button::new(tr.pr_request_changes))
            .clicked()
        {
            let body = self.hosting_ui.new_review_comment.clone();
            self.spawn_pr_request_changes(ctx, pr_num, body);
        }
        if ui
            .add_enabled(!hosting_busy && is_open, egui::Button::new(tr.pr_close_btn))
            .clicked()
        {
            self.spawn_pr_close(ctx, pr_num);
        }
    }

    fn paint_pr_footer_approve_merge(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        pr_num: u64,
        is_open: bool,
        hosting_busy: bool,
        tr: &'static I18n,
    ) {
        let merge_lbl = localized_merge_strategy_label(self.hosting_ui.pr_merge_strategy, tr);
        if ui
            .add_enabled(
                !hosting_busy && is_open,
                egui::Button::new(
                    RichText::new(merge_lbl)
                        .strong()
                        .color(on_dark_badge(&self.palette)),
                )
                .fill(to_color32(self.palette.accent_indigo))
                .corner_radius(CornerRadius::same(5)),
            )
            .clicked()
        {
            self.spawn_pr_merge(ctx, pr_num, self.hosting_ui.pr_merge_strategy);
        }
        egui::ComboBox::from_id_salt("pr_merge_strategy_combo")
            .width(78.0)
            .selected_text(match self.hosting_ui.pr_merge_strategy {
                MergeStrategy::Squash => tr.pr_strategy_squash_short,
                MergeStrategy::Merge => tr.pr_strategy_merge_short,
                MergeStrategy::Rebase => tr.pr_strategy_rebase_short,
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut self.hosting_ui.pr_merge_strategy,
                    MergeStrategy::Squash,
                    tr.pr_strategy_squash_short,
                );
                ui.selectable_value(
                    &mut self.hosting_ui.pr_merge_strategy,
                    MergeStrategy::Merge,
                    tr.pr_strategy_merge_short,
                );
                ui.selectable_value(
                    &mut self.hosting_ui.pr_merge_strategy,
                    MergeStrategy::Rebase,
                    tr.pr_strategy_rebase_short,
                );
            });
        if ui
            .add_enabled(
                !hosting_busy && is_open,
                egui::Button::new(
                    RichText::new(tr.pr_approve)
                        .strong()
                        .color(on_accent(&self.palette)),
                )
                .fill(to_color32(self.palette.accent_mint))
                .corner_radius(CornerRadius::same(5)),
            )
            .clicked()
        {
            self.spawn_pr_approve(ctx, pr_num);
        }
    }
}

fn localized_merge_strategy_label(strategy: MergeStrategy, tr: &'static I18n) -> &'static str {
    match strategy {
        MergeStrategy::Squash => tr.pr_squash_merge,
        MergeStrategy::Merge => tr.pr_strategy_merge,
        MergeStrategy::Rebase => tr.pr_strategy_rebase_merge,
    }
}
