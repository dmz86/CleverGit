use cg_core::WindowPerspective;
use cg_git::{CommitNode, CommitRefBadge, RefBadgeKind};
use cg_providers::AiAssistant;
use eframe::egui::{self, CornerRadius, FontFamily, FontId, Key, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};

use crate::app::CleverGitApp;
use crate::state::WorkspaceTile;
use crate::theme::fonts::{measure_text_width, truncate_text_to_width};
use crate::theme::palette::{dock_header_bg, hover_row_bg, panel_border_color, selection_row_bg};
use crate::theme::to_color32;
use crate::widgets::dag_canvas::paint_dag_row_with_palette;
use crate::widgets::paint_clipped_text;
use crate::widgets::splitter::{render_tile_header_grip, tile_header_chrome_w};
use crate::worker::{LocalGitOp, MutationPostHint};

impl CleverGitApp {
    fn prepare_log_overlaps_and_visible_indices(&mut self) -> (Vec<usize>, bool) {
        let snap_gen = self.caches.snapshot_generation;
        let is_filtered = self.parity.log_filtered_commits.is_some();
        let filter_gen = if is_filtered {
            snap_gen.wrapping_add(self.parity.log_query.filtered_generation.wrapping_mul(1_000_003))
        } else {
            snap_gen
        };
        let active_commits = self
            .parity
            .log_filtered_commits
            .as_deref()
            .unwrap_or(&self.snapshot.commits);

        self.caches.log_filter.ensure_updated(
            active_commits,
            &self.selection.log_search_query,
            filter_gen,
        );

        if self.parity.show_overlap_column
            && (self.parity.last_overlap_snapshot_gen != filter_gen
                || self.parity.last_overlap_anchor != self.selection.selected_commit_oid)
        {
            let oids: Vec<String> = active_commits.iter().map(|c| c.oid.clone()).collect();
            self.parity.commit_overlaps = cg_graph::compute_commit_overlaps(
                &oids,
                &self.snapshot.commit_touched_files,
                self.selection.selected_commit_oid.as_deref(),
            );
            self.parity.last_overlap_snapshot_gen = filter_gen;
            self.parity.last_overlap_anchor = self.selection.selected_commit_oid.clone();
        }

        let author_q = self.parity.log_author_filter.trim().to_ascii_lowercase();
        let path_q = self.parity.log_path_filter.trim().to_ascii_lowercase();
        let visible_indices: Vec<usize> = if is_filtered {
            self.caches.log_filter.filtered_commit_indices.clone()
        } else {
            self.caches
                .log_filter
                .filtered_commit_indices
                .iter()
                .copied()
                .filter(|&ci| {
                    let c = &self.snapshot.commits[ci];
                    if !author_q.is_empty()
                        && !c.author_name.to_ascii_lowercase().contains(&author_q)
                        && !c.author_email.to_ascii_lowercase().contains(&author_q)
                    {
                        return false;
                    }
                    if !path_q.is_empty() {
                        let touched = self.snapshot.commit_touched_files.get(&c.oid);
                        if !touched.is_some_and(|files| {
                            files.iter().any(|f| f.to_ascii_lowercase().contains(&path_q))
                        }) {
                            return false;
                        }
                    }
                    true
                })
                .collect()
        };
        let has_wt_row = (self.snapshot.modified_count() > 0 || self.snapshot.staged_count() > 0)
            && !is_filtered
            && self.selection.log_search_query.trim().is_empty()
            && author_q.is_empty()
            && path_q.is_empty();
        (visible_indices, has_wt_row)
    }

    /// Render the virtualized 16-Color Commit DAG Graph table using `egui::Painter` Cubic Bezier curves.
    pub(crate) fn render_commit_graph_table(&mut self, ui: &mut egui::Ui, max_height: f32) {
        let ctx = ui.ctx().clone();
        let (visible_indices, has_wt_row) = self.prepare_log_overlaps_and_visible_indices();
        self.handle_commit_graph_keyboard_nav(&ctx, &visible_indices);

        let lane_width = 16.0f32;
        let active_max_lanes = if self.parity.log_filtered_commits.is_some() {
            self.parity
                .log_query
                .filtered_layout
                .as_ref()
                .map_or(self.graph_layout.max_lanes, |l| l.max_lanes)
        } else {
            self.graph_layout.max_lanes
        };
        let graph_col_width =
            ((active_max_lanes.max(2) as f32) * lane_width + 24.0).clamp(64.0, 220.0);
        let row_height = 26.0f32;
        let is_std = self.config.active_perspective == WindowPerspective::Standard;
        let total_rows = usize::from(has_wt_row) + visible_indices.len();

        let mut pending_select_oid: Option<String> = None;
        let mut pending_wt_action: Option<u8> = None;

        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_primary))
            .stroke(Stroke::new(1.0, panel_border_color(&self.palette)))
            .show(ui, |ui| {
                let w = ui.available_width();
                ui.set_min_width(w);
                ui.set_max_width(w);
                ui.set_min_height(max_height);
                ui.set_max_height(max_height);
                ui.vertical(|ui| {
                    if is_std {
                        self.render_std_commit_graph_header(ui, w);
                    }
                    let header_h = if is_std { 28.0 } else { 0.0 };
                    let footer_h = 28.0;
                    let scroll_h = (max_height - header_h - footer_h).max(40.0);
                    let mut scroll_area = egui::ScrollArea::vertical()
                        .id_salt(("dag_graph_scroll", self.config.active_repo_path.as_ref()))
                        .max_height(scroll_h)
                        .auto_shrink([false, false]);
                    if self.selection.log_scroll_to_selected
                        && let Some(sel_oid) = self.selection.selected_commit_oid.as_deref()
                    {
                        let active_commits = self
                            .parity
                            .log_filtered_commits
                            .as_deref()
                            .unwrap_or(&self.snapshot.commits);
                        if let Some(vis_idx) = visible_indices
                            .iter()
                            .position(|&ci| active_commits.get(ci).is_some_and(|c| c.oid == sel_oid))
                        {
                            let r_idx = usize::from(has_wt_row) + vis_idx;
                            let target_y =
                                ((r_idx as f32) * row_height - scroll_h * 0.35).max(0.0);
                            scroll_area = scroll_area.vertical_scroll_offset(target_y);
                            self.selection.log_scroll_to_selected = false;
                            self.selection.selected_commit_from_deepgit = false;
                        }
                    }
                    scroll_area.show_rows(ui, row_height, total_rows, |ui, row_range| {
                        for r_idx in row_range {
                            if has_wt_row && r_idx == 0 {
                                self.render_dag_working_tree_row(
                                    ui,
                                    row_height,
                                    graph_col_width,
                                    &mut pending_wt_action,
                                );
                                continue;
                            }
                            let idx = visible_indices[r_idx - usize::from(has_wt_row)];
                            let commit = self
                                .parity
                                .log_filtered_commits
                                .as_deref()
                                .unwrap_or(&self.snapshot.commits)[idx]
                                .clone();
                            if self.render_commit_graph_row(
                                ui,
                                &commit,
                                idx,
                                row_height,
                                lane_width,
                                graph_col_width,
                            ) {
                                pending_select_oid = Some(commit.oid);
                            }
                        }
                    });
                    self.render_log_pagination_bar(ui, &ctx);
                });
            });

        if self.parity.dragging_commit_oid.is_some()
            && !ctx.input(|i| i.pointer.primary_down())
        {
            self.parity.dragging_commit_oid = None;
        }
        if let Some(oid) = pending_select_oid {
            self.selection.commit_graph_focused = true;
            self.selection.files_focus_staged = None;
            self.request_select_commit(&ctx, &oid);
        }
        if let Some(wt_act) = pending_wt_action {
            self.execute_dag_wt_quick_action(&ctx, wt_act);
        }
    }

    fn handle_commit_graph_keyboard_nav(&mut self, ctx: &egui::Context, visible_indices: &[usize]) {
        if !self.selection.commit_graph_focused
            || ctx.wants_keyboard_input()
            || (self.config.active_perspective == WindowPerspective::Standard
                && self.selection.files_focus_staged.is_some())
        {
            return;
        }
        let active_commits = self
            .parity
            .log_filtered_commits
            .as_deref()
            .unwrap_or(&self.snapshot.commits);
        if visible_indices.is_empty() {
            return;
        }
        let (up, down, enter) = ctx.input(|i| {
            (
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::Enter),
            )
        });
        if up || down {
            let cur_vis = self
                .selection
                .selected_commit_oid
                .as_deref()
                .and_then(|oid| {
                    visible_indices
                        .iter()
                        .position(|&ci| active_commits.get(ci).is_some_and(|c| c.oid == oid))
                })
                .unwrap_or(0);
            let next_vis = if down {
                (cur_vis + 1).min(visible_indices.len() - 1)
            } else {
                cur_vis.saturating_sub(1)
            };
            if let Some(commit) = active_commits.get(visible_indices[next_vis]) {
                let oid = commit.oid.clone();
                self.selection.log_scroll_to_selected = true;
                self.request_select_commit(ctx, &oid);
            }
        } else if enter && self.config.active_perspective == WindowPerspective::Standard {
            self.config.active_perspective = WindowPerspective::LogGraph;
            self.mark_config_dirty(ctx);
        }
    }

    fn render_std_commit_graph_header(&mut self, ui: &mut egui::Ui, dock_w: f32) {
        let tr = self.config.i18n();
        let header_bg = dock_header_bg(&self.palette);
        let chrome_w = tile_header_chrome_w(ui);
        let title_font = FontId::new(12.0, FontFamily::Proportional);
        let title_w = measure_text_width(ui, title_font, tr.dock_commit_graph) + 8.0;
        let title_max = title_w.min((dock_w - chrome_w - 72.0).max(24.0));
        let search_w = (dock_w - chrome_w - title_max - 10.0).clamp(48.0, 200.0);

        egui::Frame::NONE
            .fill(header_bg)
            .inner_margin(egui::Margin::symmetric(8, 3))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    render_tile_header_grip(
                        ui,
                        &mut self.layout_state,
                        &self.palette,
                        self.config.active_perspective,
                        WorkspaceTile::CommitGraph,
                        tr.dock_commit_graph,
                        title_max,
                    );
                    ui.add_space(6.0);
                    let mut te = egui::TextEdit::singleline(&mut self.selection.log_search_query)
                        .hint_text(tr.log_search_short_hint)
                        .desired_width(search_w);
                    if !self.caches.log_filter.regex_valid {
                        te = te.text_color(to_color32(self.palette.diff_del_fg));
                    }
                    ui.add(te);
                });
            });
    }

    fn render_dag_working_tree_row(
        &mut self,
        ui: &mut egui::Ui,
        row_height: f32,
        graph_col_width: f32,
        pending_wt_action: &mut Option<u8>,
    ) {
        let tr = self.config.i18n();
        let (rect, resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), row_height), Sense::click());
        let painter = ui.painter_at(rect);
        let x0 = rect.left() + 14.0;
        let cy = rect.center().y;
        let wt_color = to_color32(self.palette.wt_index_modified);
        painter.line_segment([Pos2::new(x0, cy), Pos2::new(x0, rect.bottom())], Stroke::new(2.2, wt_color));
        painter.circle_filled(Pos2::new(x0, cy), 5.0, wt_color);
        let text_pos = Pos2::new(rect.left() + graph_col_width, cy - 7.0);
        painter.text(
            text_pos,
            egui::Align2::LEFT_TOP,
            format!(
                "{} ({} {}, {} {})",
                tr.persp_working_tree,
                self.snapshot.modified_count(),
                tr.status_modified_lbl,
                self.snapshot.staged_count(),
                tr.status_staged_lbl
            ),
            FontId::new(12.0, FontFamily::Proportional),
            wt_color,
        );
        if resp.clicked() {
            self.config.active_perspective = WindowPerspective::WorkingTree;
            self.mark_config_dirty(ui.ctx());
        }
        resp.context_menu(|ui| {
            ui.label(RichText::new(tr.log_wt_changes).strong());
            ui.separator();
            if ui.button(tr.log_stash_local).clicked() {
                ui.close_menu();
                *pending_wt_action = Some(1);
            }
            if ui.button(tr.hdr_stage_all).clicked() {
                ui.close_menu();
                *pending_wt_action = Some(2);
            }
            if ui.button(tr.hdr_unstage_all).clicked() {
                ui.close_menu();
                *pending_wt_action = Some(3);
            }
        });
    }

    fn render_commit_graph_row(
        &mut self,
        ui: &mut egui::Ui,
        commit: &CommitNode,
        idx: usize,
        row_height: f32,
        lane_width: f32,
        graph_col_width: f32,
    ) -> bool {
        let is_selected = self.selection.selected_commit_oid.as_deref() == Some(&commit.oid);
        let (rect, resp) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), row_height),
            Sense::click_and_drag(),
        );

        // Handle Drag & Drop commit editing directly on the Graph canvas (SmartGit Visual History parity)
        if resp.drag_started() {
            self.parity.dragging_commit_oid = Some(commit.oid.clone());
        }
        let is_drag_target = self
            .parity
            .dragging_commit_oid
            .as_deref()
            .is_some_and(|src| src != commit.oid.as_str())
            && ui.rect_contains_pointer(rect);
        if is_drag_target && ui.input(|i| i.pointer.any_released()) {
            if let Some(src) = self.parity.dragging_commit_oid.take() {
                self.parity.pending_commit_drop = Some((src, commit.oid.clone()));
            }
        } else if self.parity.dragging_commit_oid.is_some()
            && !ui.input(|i| i.pointer.primary_down())
            && !is_drag_target
        {
            // Will be cleared cleanly if released outside any commit row
        }

        if is_selected {
            ui.painter().rect_filled(rect, CornerRadius::same(3), selection_row_bg(&self.palette));
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(3), hover_row_bg(&self.palette));
        }
        if is_drag_target {
            ui.painter().rect_stroke(
                rect.shrink(1.0),
                CornerRadius::same(3),
                Stroke::new(1.5, to_color32(self.palette.accent)),
                StrokeKind::Inside,
            );
        }

        let graph_row_opt = if self.parity.log_filtered_commits.is_some() {
            self.parity
                .log_query
                .filtered_layout
                .as_ref()
                .and_then(|l| l.rows.get(idx))
        } else {
            self.graph_layout.rows.get(idx)
        };
        if let Some(graph_row) = graph_row_opt {
            paint_dag_row_with_palette(&self.palette, ui, rect, graph_row, commit, lane_width);
        }

        let mut cursor_x = rect.left() + graph_col_width;
        let cy = rect.center().y;

        // SmartGit Commit Overlap column indicator
        if self.parity.show_overlap_column
            && self.config.active_perspective == WindowPerspective::LogGraph
        {
            let ov_w = 36.0f32;
            let ov_rect = Rect::from_min_size(Pos2::new(cursor_x, rect.top() + 4.0), Vec2::new(ov_w - 4.0, row_height - 8.0));
            if let Some(ov) = self.parity.commit_overlaps.get(&commit.oid) {
                if ov.is_anchor {
                    let accent = to_color32(self.palette.accent);
                    ui.painter().rect_filled(ov_rect, CornerRadius::same(3), accent.gamma_multiply(0.20));
                    ui.painter().text(
                        ov_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "SEL",
                        FontId::new(9.5, FontFamily::Monospace),
                        accent,
                    );
                } else if ov.shared_with_anchor > 0 {
                    let amber = to_color32(self.palette.accent_amber);
                    ui.painter().rect_filled(ov_rect, CornerRadius::same(3), amber.gamma_multiply(0.24));
                    ui.painter().rect_stroke(ov_rect, CornerRadius::same(3), Stroke::new(1.0, amber), StrokeKind::Inside);
                    ui.painter().text(
                        ov_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        format!("~{}", ov.shared_with_anchor),
                        FontId::new(10.0, FontFamily::Monospace),
                        amber,
                    );
                    if ui.rect_contains_pointer(ov_rect) {
                        let tip = format!(
                            "Overlaps {} file(s) with selected commit:\n{}",
                            ov.shared_with_anchor,
                            ov.shared_files.join("\n")
                        );
                        egui::show_tooltip_text(ui.ctx(), ui.layer_id(), ui.id().with(("ov_tip", idx)), tip);
                    }
                } else if ov.overlapping_peer_commits > 0 {
                    let muted = to_color32(self.palette.text_muted);
                    ui.painter().circle_filled(ov_rect.center(), 2.5, muted.gamma_multiply(0.55));
                }
            }
            cursor_x += ov_w;
        }

        cursor_x = self.render_commit_ref_badges(ui, &commit.refs, idx, rect, cursor_x, cy);

        let meta = format!("{}  •  {}", commit.author_name, commit.formatted_timestamp());
        let meta_font = FontId::new(11.0, FontFamily::Proportional);
        let max_meta_w = ((rect.right() - cursor_x) * 0.42).max(52.0);
        let meta_trunc = truncate_text_to_width(ui, &meta, &meta_font, (max_meta_w - 14.0).max(24.0));
        let meta_w = measure_text_width(ui, meta_font.clone(), &meta_trunc) + 16.0;
        let subj_clip = Rect::from_min_max(
            Pos2::new(cursor_x, rect.top()),
            Pos2::new((rect.right() - meta_w).max(cursor_x + 12.0), rect.bottom()),
        );
        paint_clipped_text(
            ui,
            subj_clip,
            Pos2::new(cursor_x, cy),
            egui::Align2::LEFT_CENTER,
            &commit.subject,
            FontId::new(12.5, FontFamily::Proportional),
            to_color32(self.palette.text_primary),
        );
        ui.painter().text(
            Pos2::new(rect.right() - 8.0, cy),
            egui::Align2::RIGHT_CENTER,
            meta_trunc,
            meta_font,
            to_color32(self.palette.text_muted),
        );

        let clicked = resp.clicked();
        resp.context_menu(|ui| self.render_commit_context_menu(ui, commit, idx));
        clicked
    }

    fn render_commit_ref_badges(
        &self,
        ui: &egui::Ui,
        refs: &[CommitRefBadge],
        row_idx: usize,
        row_rect: Rect,
        mut cursor_x: f32,
        cy: f32,
    ) -> f32 {
        if refs.is_empty() {
            return cursor_x;
        }
        let badge_font = FontId::new(10.5, FontFamily::Monospace);
        let avail_after_graph = (row_rect.right() - cursor_x - 110.0).max(52.0);
        let budget_w = (row_rect.width() * 0.42).max(140.0).min(avail_after_graph);
        let start_x = cursor_x;
        let max_badges = 3usize;
        let mut shown = 0usize;

        for (b_idx, badge) in refs.iter().enumerate() {
            if shown >= max_badges {
                break;
            }
            let has_more_after = b_idx + 1 < refs.len();
            let more_reserve = if has_more_after { 34.0 } else { 0.0 };
            let used_w = cursor_x - start_x;
            let rem_budget = budget_w - used_w - more_reserve;
            if shown > 0 && rem_budget < 36.0 {
                break;
            }
            let badge_color = match badge.kind {
                RefBadgeKind::HeadBranch => to_color32(self.palette.wt_index_unmodified),
                RefBadgeKind::LocalBranch => to_color32(self.palette.accent),
                RefBadgeKind::RemoteBranch => to_color32(self.palette.lane_color(9)),
                RefBadgeKind::Tag => to_color32(self.palette.wt_index_modified),
                RefBadgeKind::Stash => to_color32(self.palette.lane_color(12)),
            };
            let max_txt_w = (rem_budget - 12.0).max(24.0);
            let disp_name = truncate_text_to_width(ui, &badge.name, &badge_font, max_txt_w);
            let pill_w = (measure_text_width(ui, badge_font.clone(), &disp_name) + 12.0).max(32.0);
            if shown > 0 && used_w + pill_w + more_reserve > budget_w {
                break;
            }
            let pill_rect =
                Rect::from_min_size(Pos2::new(cursor_x, cy - 8.0), Vec2::new(pill_w, 16.0));
            ui.painter().rect_filled(
                pill_rect,
                CornerRadius::same(3),
                badge_color.gamma_multiply(0.18),
            );
            ui.painter().rect_stroke(
                pill_rect,
                CornerRadius::same(3),
                Stroke::new(1.0, badge_color),
                StrokeKind::Inside,
            );
            ui.painter().text(
                pill_rect.center(),
                egui::Align2::CENTER_CENTER,
                &disp_name,
                badge_font.clone(),
                badge_color,
            );
            if disp_name != badge.name && ui.rect_contains_pointer(pill_rect) {
                egui::show_tooltip_text(
                    ui.ctx(),
                    ui.layer_id(),
                    ui.id().with(("ref_badge_tip", row_idx, b_idx)),
                    &badge.name,
                );
            }
            cursor_x += pill_w + 5.0;
            shown += 1;
        }

        if shown < refs.len() {
            let overflow = refs.len() - shown;
            let more_lbl = format!("+{overflow}");
            let more_col = to_color32(self.palette.text_muted);
            let more_w = (measure_text_width(ui, badge_font.clone(), &more_lbl) + 10.0).max(26.0);
            let more_rect =
                Rect::from_min_size(Pos2::new(cursor_x, cy - 8.0), Vec2::new(more_w, 16.0));
            ui.painter().rect_filled(
                more_rect,
                CornerRadius::same(3),
                to_color32(self.palette.bg_elevated),
            );
            ui.painter().rect_stroke(
                more_rect,
                CornerRadius::same(3),
                Stroke::new(1.0, more_col.gamma_multiply(0.6)),
                StrokeKind::Inside,
            );
            ui.painter().text(
                more_rect.center(),
                egui::Align2::CENTER_CENTER,
                &more_lbl,
                badge_font,
                more_col,
            );
            if ui.rect_contains_pointer(more_rect) {
                let all_refs = refs
                    .iter()
                    .map(|r| r.name.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                egui::show_tooltip_text(
                    ui.ctx(),
                    ui.layer_id(),
                    ui.id().with(("ref_overflow_tip", row_idx)),
                    all_refs,
                );
            }
            cursor_x += more_w + 5.0;
        }
        cursor_x
    }

    fn execute_dag_wt_quick_action(&mut self, ctx: &egui::Context, wt_act: u8) {
        let tr = self.config.i18n();
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        match wt_act {
            1 => {
                let msg = AiAssistant::suggest_stash_name(&self.snapshot.files);
                let ok = format!("{}: '{msg}'", tr.tb_save_stash);
                self.dispatch_local_git_action(
                    ctx,
                    LocalGitOp::StashSave { repo, message: msg, include_untracked: true },
                    tr.tb_save_stash,
                    ok,
                    MutationPostHint::None,
                );
            }
            2 => {
                self.dispatch_local_git_action(
                    ctx,
                    LocalGitOp::StageAll { repo },
                    tr.hdr_stage_all,
                    tr.hdr_stage_all.to_string(),
                    MutationPostHint::None,
                );
            }
            3 => {
                self.dispatch_local_git_action(
                    ctx,
                    LocalGitOp::UnstageAll { repo },
                    tr.hdr_unstage_all,
                    tr.hdr_unstage_all.to_string(),
                    MutationPostHint::None,
                );
            }
            _ => {}
        }
    }
}
