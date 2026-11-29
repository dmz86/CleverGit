use cg_core::I18n;
use cg_providers::{CiCheckStatus, PullRequestItem, PullRequestState};
use eframe::egui::{self, CornerRadius, RichText, Stroke};

use crate::app::CleverGitApp;
use crate::state::PrListFilter;
use crate::theme::palette::{on_accent, panel_border_color};
use crate::theme::to_color32;

pub(crate) fn localized_ci_label(status: CiCheckStatus, tr: &'static I18n) -> &'static str {
    match status {
        CiCheckStatus::Success => tr.ci_passed,
        CiCheckStatus::Running => tr.ci_running,
        CiCheckStatus::Warning => tr.ci_warning,
        CiCheckStatus::Failed => tr.ci_failed,
    }
}

impl CleverGitApp {
    pub(crate) fn render_pr_list_pane(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let open_cnt = self
            .hosting_ui
            .pull_requests
            .iter()
            .filter(|p| p.state == PullRequestState::Open)
            .count();
        let draft_cnt = self
            .hosting_ui
            .pull_requests
            .iter()
            .filter(|p| p.state == PullRequestState::Draft)
            .count();
        let merged_cnt = self
            .hosting_ui
            .pull_requests
            .iter()
            .filter(|p| p.state == PullRequestState::Merged)
            .count();

        ui.horizontal(|ui| {
            for (filt, lbl) in [
                (PrListFilter::Open, format!("{} ({open_cnt})", tr.pr_tab_open)),
                (PrListFilter::Draft, format!("{} ({draft_cnt})", tr.pr_tab_draft)),
                (PrListFilter::Merged, format!("{} ({merged_cnt})", tr.pr_tab_merged)),
            ] {
                if ui
                    .selectable_label(self.hosting_ui.pr_list_filter == filt, lbl)
                    .clicked()
                {
                    self.hosting_ui.pr_list_filter = filt;
                }
            }
        });
        ui.add_space(4.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.hosting_ui.pr_search_query)
                .hint_text(tr.pr_filter_hint)
                .desired_width(f32::INFINITY),
        );
        ui.add_space(4.0);

        if self.hosting_ui.show_new_pr_form {
            self.render_new_pr_card(ui, ctx, tr);
            ui.add_space(6.0);
        }

        if self.hosting_ui.pull_requests.is_empty() {
            egui::Frame::NONE
                .fill(to_color32(self.palette.bg_secondary))
                .stroke(Stroke::new(1.0, panel_border_color(&self.palette)))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(10, 10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(tr.pr_empty_sync_msg)
                            .size(12.0)
                            .color(to_color32(self.palette.text_muted)),
                    );
                    ui.add_space(6.0);
                    if ui
                        .add_enabled(
                            !self.jobs.is_hosting_busy(),
                            egui::Button::new(tr.pr_sync_live_btn),
                        )
                        .clicked()
                    {
                        self.spawn_hosting_sync_prs(ctx);
                    }
                });
            return;
        }

        let q = self.hosting_ui.pr_search_query.trim().to_ascii_lowercase();
        let filtered: Vec<usize> = self
            .hosting_ui
            .pull_requests
            .iter()
            .enumerate()
            .filter(|(_, pr)| {
                let state_ok = match self.hosting_ui.pr_list_filter {
                    PrListFilter::Open => pr.state == PullRequestState::Open,
                    PrListFilter::Draft => pr.state == PullRequestState::Draft,
                    PrListFilter::Merged => pr.state == PullRequestState::Merged,
                };
                let q_ok = q.is_empty()
                    || pr.title.to_ascii_lowercase().contains(&q)
                    || pr.source_branch.to_ascii_lowercase().contains(&q)
                    || pr.author.to_ascii_lowercase().contains(&q);
                state_ok && q_ok
            })
            .map(|(i, _)| i)
            .collect();

        let list_h = ui.available_height().max(40.0);
        egui::ScrollArea::vertical()
            .id_salt("hosting_pr_list_scroll")
            .max_height(list_h)
            .auto_shrink([false, false])
            .show_rows(ui, 62.0, filtered.len(), |ui, row_range| {
                for r_i in row_range {
                    let pr = self.hosting_ui.pull_requests[filtered[r_i]].clone();
                    let is_sel = self.hosting_ui.selected_pr_number == Some(pr.number);
                    self.paint_pr_card(ui, ctx, &pr, is_sel, tr);
                    ui.add_space(4.0);
                }
            });
    }

    fn paint_pr_card(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        pr: &PullRequestItem,
        is_sel: bool,
        tr: &'static I18n,
    ) {
        let border = if is_sel {
            to_color32(self.palette.accent)
        } else {
            panel_border_color(&self.palette)
        };
        let fill = if is_sel {
            to_color32(self.palette.bg_elevated)
        } else {
            to_color32(self.palette.bg_secondary)
        };
        let state_color = match pr.state {
            PullRequestState::Open => to_color32(self.palette.accent_mint),
            PullRequestState::Merged => to_color32(self.palette.accent_indigo),
            PullRequestState::Draft => to_color32(self.palette.accent_amber),
            PullRequestState::Closed => to_color32(self.palette.accent_rose),
        };
        egui::Frame::NONE
            .fill(fill)
            .stroke(Stroke::new(1.0, border))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                ui.set_min_height(42.0);
                ui.set_max_height(42.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(pr.state.badge())
                            .monospace()
                            .strong()
                            .size(10.5)
                            .color(state_color),
                    );
                    if ui
                        .selectable_label(
                            is_sel,
                            RichText::new(format!("#{} {}", pr.number, pr.title)).strong(),
                        )
                        .on_hover_text(&pr.title)
                        .clicked()
                    {
                        self.hosting_ui.selected_pr_number = Some(pr.number);
                        self.hosting_ui.pr_details_loaded_for = None;
                        self.hosting_ui.pr_commits.clear();
                        self.hosting_ui.pr_files.clear();
                        self.hosting_ui.pr_ci_checks.clear();
                        self.hosting_ui.pr_ai_explanation = None;
                        self.hosting_ui.pr_ai_error = None;
                        self.spawn_pr_fetch_details(ctx, pr.number);
                    }
                });
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "{} -> {}  •  @{}  •  CI: {}",
                            pr.source_branch,
                            pr.target_branch,
                            pr.author,
                            localized_ci_label(pr.ci_status, tr)
                        ))
                        .size(11.0)
                        .color(to_color32(self.palette.text_muted)),
                    )
                    .truncate(),
                );
            });
    }

    fn render_new_pr_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, tr: &'static I18n) {
        let hosting_busy = self.jobs.is_hosting_busy();
        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_elevated))
            .stroke(Stroke::new(1.0, panel_border_color(&self.palette)))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.label(RichText::new(tr.pr_new_card_title).strong().size(12.0));
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.hosting_ui.new_pr_source)
                            .desired_width(110.0),
                    );
                    ui.label("->");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.hosting_ui.new_pr_target)
                            .desired_width(110.0),
                    );
                });
                ui.add(
                    egui::TextEdit::singleline(&mut self.hosting_ui.new_pr_title)
                        .hint_text(tr.pr_title_hint)
                        .desired_width(f32::INFINITY),
                );
                ui.add(
                    egui::TextEdit::multiline(&mut self.hosting_ui.new_pr_description)
                        .hint_text(tr.pr_desc_hint)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                );
                let can_submit = !hosting_busy && !self.hosting_ui.new_pr_title.trim().is_empty();
                if ui
                    .add_enabled(
                        can_submit,
                        egui::Button::new(
                            RichText::new(tr.pr_submit_btn)
                                .strong()
                                .color(on_accent(&self.palette)),
                        )
                        .fill(to_color32(self.palette.accent)),
                    )
                    .clicked()
                {
                    self.spawn_pr_create(ctx);
                }
            });
    }
}
