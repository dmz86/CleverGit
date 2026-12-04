use cg_core::WindowPerspective;
use cg_git::CommitNode;
use eframe::egui::{self, Align, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, Sense, Stroke, Vec2};

use crate::app::CleverGitApp;
use crate::state::{PendingConfirmAction, WorkspaceTile};
use crate::theme::fonts::measure_text_width;
use crate::theme::palette::{dock_header_bg, hover_row_bg, panel_border_color, selection_row_bg};
use crate::theme::to_color32;
use crate::widgets::paint_clipped_text;
use crate::widgets::splitter::{
    measure_button_width, render_tile_header_grip, tile_header_chrome_w,
};

impl CleverGitApp {
    pub(crate) fn render_smartgit_journal_dock(&mut self, ui: &mut egui::Ui, height: f32) {
        let tr = self.config.i18n();
        let border_col = panel_border_color(&self.palette);
        let header_bg = dock_header_bg(&self.palette);
        let ctx = ui.ctx().clone();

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
                    let header_h =
                        self.render_journal_dock_header(ui, &ctx, w, header_bg, tr.panel_journal_short);
                    self.handle_journal_keyboard_nav(&ctx);
                    let scroll_h = (height - header_h - 2.0).max(40.0);
                    let select_commit = self.render_journal_commit_rows(ui, scroll_h);
                    if let Some((oid, open_full)) = select_commit {
                        self.focus_journal(&ctx);
                        self.request_select_commit(&ctx, &oid);
                        if open_full {
                            self.config.active_perspective = WindowPerspective::LogGraph;
                            self.mark_config_dirty(&ctx);
                        }
                    }
                });
            });
    }

    fn handle_journal_keyboard_nav(&mut self, ctx: &egui::Context) {
        if self.active_keyboard_owner() != crate::state::actions::ActiveKeyboardOwner::Journal
            || ctx.wants_keyboard_input()
            || ctx.memory(|m| m.any_popup_open())
        {
            return;
        }
        let commits = self
            .parity
            .journal_aux_commits
            .as_deref()
            .unwrap_or(&self.snapshot.commits);
        if commits.is_empty() {
            return;
        }
        let (up, down, enter) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
            )
        });
        if up || down {
            let cur = self
                .selection
                .selected_commit_oid
                .as_deref()
                .and_then(|oid| commits.iter().position(|c| c.oid == oid))
                .unwrap_or(0);
            let next = if down {
                (cur + 1).min(commits.len() - 1)
            } else {
                cur.saturating_sub(1)
            };
            let oid = commits[next].oid.clone();
            self.request_select_commit(ctx, &oid);
        } else if enter {
            self.config.active_perspective = WindowPerspective::LogGraph;
            self.mark_config_dirty(ctx);
        }
    }

    fn render_journal_dock_header(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        dock_w: f32,
        header_bg: egui::Color32,
        title: &str,
    ) -> f32 {
        let tr = self.config.i18n();
        let chrome_w = tile_header_chrome_w(ui);
        let full_log_w = measure_button_width(ui, tr.journal_full_log, None);
        let full_squash_w = measure_button_width(ui, tr.journal_squash_top2, None);
        let aux_w = 155.0;
        let full_right_w = full_log_w + full_squash_w + aux_w + 18.0;
        let compact = dock_w < chrome_w + 52.0 + full_right_w;
        let (log_lbl, squash_lbl) = if compact {
            (tr.journal_short_log, tr.journal_squash_2_short)
        } else {
            (tr.journal_full_log, tr.journal_squash_top2)
        };
        let right_w = if compact {
            measure_button_width(ui, log_lbl, None) + measure_button_width(ui, squash_lbl, None) + 12.0
        } else {
            full_right_w
        };
        let title_max = (dock_w - chrome_w - right_w).max(24.0);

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
                        WorkspaceTile::Journal,
                        title,
                        title_max,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button(log_lbl).clicked() {
                            self.config.active_perspective = WindowPerspective::LogGraph;
                            self.mark_config_dirty(ctx);
                        }
                        if !compact {
                            self.render_journal_aux_selector(ui, ctx, tr);
                        }
                        if ui
                            .add_enabled(
                                self.snapshot.commits.len() >= 2,
                                egui::Button::new(squash_lbl).small(),
                            )
                            .on_hover_text(tr.journal_squash_tip)
                            .clicked()
                            && let Some(repo) = self.config.active_repo_path.clone()
                        {
                            let msg = self
                                .snapshot
                                .commits
                                .iter()
                                .take(2)
                                .map(|c| c.subject.clone())
                                .collect::<Vec<_>>()
                                .join(" + ");
                            self.request_confirmation(PendingConfirmAction::SquashCommits {
                                repo,
                                count: 2,
                                message: msg,
                            });
                        }
                    });
                });
            });
        frame_resp.response.rect.height()
    }

    fn render_journal_commit_rows(&mut self, ui: &mut egui::Ui, scroll_h: f32) -> Option<(String, bool)> {
        let total_commits = self
            .parity
            .journal_aux_commits
            .as_ref()
            .map_or(self.snapshot.commits.len(), Vec::len);
        let row_h = 22.0;
        let mut select_commit: Option<(String, bool)> = None;

        egui::ScrollArea::vertical()
            .id_salt("wt_journal_scroll")
            .max_height(scroll_h)
            .auto_shrink([false, false])
            .show_rows(ui, row_h, total_commits, |ui, row_range| {
                for idx in row_range {
                    let Some(commit) = self
                        .parity
                        .journal_aux_commits
                        .as_deref()
                        .unwrap_or(&self.snapshot.commits)
                        .get(idx)
                        .cloned()
                    else {
                        continue;
                    };
                    let resp = self.paint_journal_commit_row(ui, &commit, idx, total_commits, row_h);
                    if resp.clicked() {
                        select_commit = Some((commit.oid.clone(), false));
                    }
                    if resp.double_clicked() {
                        select_commit = Some((commit.oid.clone(), true));
                    }
                    resp.context_menu(|ui| {
                        self.render_commit_context_menu(ui, &commit, idx);
                    });
                }
            });
        select_commit
    }

    fn paint_journal_commit_row(
        &self,
        ui: &mut egui::Ui,
        commit: &CommitNode,
        idx: usize,
        total_commits: usize,
        row_h: f32,
    ) -> egui::Response {
        let is_sel = self.selection.selected_commit_oid.as_deref() == Some(&commit.oid);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
        if is_sel {
            ui.painter().rect_filled(rect, CornerRadius::ZERO, selection_row_bg(&self.palette));
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::ZERO, hover_row_bg(&self.palette));
        }

        let cy = rect.center().y;
        let lane_x = rect.left() + 14.0;
        let line_col = to_color32(self.palette.text_muted);
        if idx > 0 {
            ui.painter().line_segment([Pos2::new(lane_x, rect.top()), Pos2::new(lane_x, cy)], Stroke::new(1.6, line_col));
        }
        if idx + 1 < total_commits {
            ui.painter().line_segment([Pos2::new(lane_x, cy), Pos2::new(lane_x, rect.bottom())], Stroke::new(1.6, line_col));
        }
        ui.painter().circle_filled(
            Pos2::new(lane_x, cy),
            if commit.is_head { 4.2 } else { 3.2 },
            if commit.is_head {
                to_color32(self.palette.wt_index_unmodified)
            } else {
                line_col
            },
        );

        let mut cursor_x = rect.left() + 28.0;
        if commit.is_head {
            let remote_name_opt = commit
                .refs
                .iter()
                .find(|r| {
                    r.kind == cg_git::RefBadgeKind::RemoteBranch
                        && (self.snapshot.head_branch.is_empty()
                            || r.name
                                .split_once('/')
                                .is_some_and(|(_, br)| br == self.snapshot.head_branch))
                })
                .and_then(|r| r.name.split_once('/').map(|(rem, _)| rem));
            if let Some(rem_name) = remote_name_opt {
                let rem_font = FontId::new(10.5, FontFamily::Proportional);
                let rem_w = (measure_text_width(ui, rem_font.clone(), rem_name) + 12.0).clamp(36.0, 110.0);
                let origin_rect =
                    Rect::from_min_size(Pos2::new(cursor_x, cy - 8.0), Vec2::new(rem_w, 16.0));
                ui.painter().rect_filled(
                    origin_rect,
                    CornerRadius::same(2),
                    to_color32(self.palette.bg_secondary),
                );
                ui.painter().text(
                    origin_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    rem_name,
                    rem_font,
                    to_color32(self.palette.text_muted),
                );
                cursor_x += rem_w + 4.0;
            }

            let br_text = &self.snapshot.head_branch;
            if !br_text.is_empty() {
                let br_font = FontId::new(11.0, FontFamily::Proportional);
                let br_w = (measure_text_width(ui, br_font.clone(), br_text) + 14.0).clamp(48.0, 180.0);
                let br_rect = Rect::from_min_size(Pos2::new(cursor_x, cy - 8.0), Vec2::new(br_w, 16.0));
                ui.painter().rect_filled(
                    br_rect,
                    CornerRadius::same(3),
                    to_color32(self.palette.badge_mint_bg),
                );
                ui.painter().text(
                    br_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    br_text,
                    br_font,
                    to_color32(self.palette.text_primary),
                );
                cursor_x += br_w + 8.0;
            }
        }

        let date_str = commit.formatted_timestamp();
        let date_font = FontId::new(11.0, FontFamily::Proportional);
        let date_w = measure_text_width(ui, date_font.clone(), &date_str) + 12.0;
        let avatar_left = rect.right() - date_w - 22.0;

        let subj_clip = Rect::from_min_max(
            Pos2::new(cursor_x, rect.top()),
            Pos2::new((avatar_left - 8.0).max(cursor_x + 12.0), rect.bottom()),
        );
        paint_clipped_text(
            ui,
            subj_clip,
            Pos2::new(cursor_x, cy),
            egui::Align2::LEFT_CENTER,
            &commit.subject,
            FontId::new(12.0, FontFamily::Proportional),
            to_color32(self.palette.text_primary),
        );

        let initials: String = commit
            .author_name
            .split_whitespace()
            .filter_map(|w| w.chars().next())
            .take(2)
            .collect();
        let av_center = Pos2::new(avatar_left + 8.0, cy);
        ui.painter().circle_filled(av_center, 7.5, to_color32(self.palette.accent).gamma_multiply(0.25));
        ui.painter().text(
            av_center,
            egui::Align2::CENTER_CENTER,
            initials,
            FontId::new(9.0, FontFamily::Proportional),
            to_color32(self.palette.accent),
        );
        ui.painter().text(
            Pos2::new(rect.right() - 8.0, cy),
            egui::Align2::RIGHT_CENTER,
            date_str,
            date_font,
            to_color32(self.palette.text_muted),
        );
        resp
    }
}
