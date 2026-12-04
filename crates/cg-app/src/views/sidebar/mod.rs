pub(crate) mod branches_tree;
pub(crate) mod repo_groups;

use std::path::PathBuf;

use cg_core::{I18n, WindowPerspective};
use cg_providers::AiAssistant;
use eframe::egui::{self, Align, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2};

use crate::app::CleverGitApp;
use crate::icons::{paint_chevron, paint_folder_icon};
use crate::shell::os_actions::OsQuickAction;
use crate::state::LeftBottomTab;
use crate::theme::palette::{dock_header_bg, panel_border_color};
use crate::theme::to_color32;
use crate::widgets::splitter::{interact_and_paint_splitter, measure_button_width};
use crate::widgets::{apply_accessible_button, paint_clipped_text, paint_focus_ring};
use crate::worker::{LocalGitOp, MutationPostHint};

impl CleverGitApp {
    pub(crate) fn remove_repository_from_workspace(
        &mut self,
        ctx: &egui::Context,
        target: &std::path::Path,
    ) {
        let same = |p: &std::path::Path| {
            crate::state::caches_repo_rows::paths_refer_to_same_repo(p, target)
        };
        self.config.repositories.retain(|r| !same(&r.path));
        self.config.open_repo_tabs.retain(|p| !same(p));
        self.layout_state.expanded_repos.retain(|p| !same(p));
        self.parity.tab_snapshots.retain(|p, _| !same(p));
        let was_active = self.config.active_repo_path.as_deref().is_some_and(same);
        if was_active {
            let next_repo = self
                .config
                .open_repo_tabs
                .first()
                .cloned()
                .or_else(|| self.config.repositories.first().map(|r| r.path.clone()));
            if let Some(next) = next_repo {
                self.switch_active_repo(ctx, next);
            } else {
                self.config.active_repo_path = None;
                self.snapshot.files.clear();
                self.snapshot.commits.clear();
                self.snapshot.branches_local.clear();
                self.snapshot.branches_remote.clear();
                self.snapshot.head_branch.clear();
                self.snapshot.head_oid.clear();
                self.selection.clear_selected_diff();
                self.caches.bump_snapshot();
                self.caches.bump_diff();
            }
        }
        self.caches.bump_snapshot();
        self.save_config_async();
    }

    pub(crate) fn render_left_sidebar_in_rect(&mut self, ui: &mut egui::Ui, sidebar_rect: Rect) {
        let tr = self.config.i18n();
        let splitter_h = 6.0;
        let usable_h = (sidebar_rect.height() - splitter_h).max(160.0);
        self.layout_state.left_sidebar_split_ratio =
            self.layout_state.left_sidebar_split_ratio.clamp(0.15, 0.85);
        let top_h = (usable_h * self.layout_state.left_sidebar_split_ratio).max(80.0);
        let bot_h = (usable_h - top_h).max(80.0);

        let top_rect = Rect::from_min_size(sidebar_rect.min, Vec2::new(sidebar_rect.width(), top_h));
        let split_rect = Rect::from_min_size(
            Pos2::new(sidebar_rect.left(), top_rect.bottom()),
            Vec2::new(sidebar_rect.width(), splitter_h),
        );
        let bot_rect = Rect::from_min_size(
            Pos2::new(sidebar_rect.left(), split_rect.bottom()),
            Vec2::new(sidebar_rect.width(), bot_h),
        );

        let sb_ctx = ui.ctx().clone();
        if CleverGitApp::pointer_pressed_in_rect(&sb_ctx, top_rect) {
            self.clear_all_tile_list_focus();
        } else if CleverGitApp::pointer_pressed_in_rect(&sb_ctx, bot_rect) {
            if self.layout_state.left_bottom_tab == LeftBottomTab::Branches {
                self.focus_branch_tree(&sb_ctx, None);
            } else {
                self.clear_all_tile_list_focus();
            }
        }

        self.render_repositories_pane(ui, top_rect, tr);

        let dy = interact_and_paint_splitter(
            ui,
            split_rect,
            "left_sidebar_h_splitter",
            false,
            &self.palette,
        );
        if dy.abs() > 0.0 {
            self.layout_state.left_sidebar_split_ratio =
                (self.layout_state.left_sidebar_split_ratio + dy / usable_h).clamp(0.15, 0.85);
            self.mark_config_dirty(ui.ctx());
        }

        self.render_sidebar_bottom_pane(ui, bot_rect, bot_h, tr);
    }

    fn render_repositories_pane(
        &mut self,
        ui: &mut egui::Ui,
        top_rect: Rect,
        tr: &'static I18n,
    ) {
        let border_col = panel_border_color(&self.palette);
        let header_bg = dock_header_bg(&self.palette);
        let mut top_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(top_rect)
                .layout(Layout::top_down(Align::Min)),
        );
        top_ui.set_clip_rect(top_rect);
        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_primary))
            .stroke(Stroke::new(1.0, border_col))
            .show(&mut top_ui, |ui| {
                ui.set_min_size(top_rect.size());
                ui.set_max_size(top_rect.size());
                ui.vertical(|ui| {
                    self.render_repositories_header(ui, top_rect.width(), header_bg, tr);
                    self.render_repo_groups_action_bar(ui, top_rect.width(), tr);
                    let remain_h = ui.available_height().max(32.0);
                    self.render_repo_tree_rows(ui, remain_h);
                });
            });
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint_repo_dir_row(
        &mut self,
        ui: &mut egui::Ui,
        rel_path: String,
        display_name: &str,
        depth: usize,
        base_indent: f32,
        is_dirty: bool,
        has_children: bool,
        is_expanded: bool,
        is_selected: bool,
        tr: &'static I18n,
        pending_os_action: &mut Option<(PathBuf, Option<String>, OsQuickAction)>,
    ) {
        let dir_id = egui::Id::new(("sb_dir_row", &rel_path));
        ui.push_id(dir_id, |ui| {
            let indent = base_indent + 18.0 + (depth as f32) * 14.0;
            let (f_rect, f_resp) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::click());
            if is_selected {
                ui.painter().rect_filled(
                    f_rect,
                    CornerRadius::same(3),
                    to_color32(self.palette.accent).gamma_multiply(0.22),
                );
            } else if f_resp.hovered() {
                ui.painter().rect_filled(
                    f_rect,
                    CornerRadius::same(3),
                    to_color32(self.palette.hover_bg),
                );
            }

            let f_cy = f_rect.center().y;
            let chev_x = f_rect.left() + indent;
            if has_children {
                paint_chevron(
                    ui.painter(),
                    Pos2::new(chev_x, f_cy),
                    is_expanded,
                    to_color32(self.palette.text_muted),
                );
            }
            let folder_col = if is_dirty {
                to_color32(self.palette.accent_amber)
            } else {
                to_color32(self.palette.text_muted)
            };
            paint_folder_icon(
                ui.painter(),
                Pos2::new(chev_x + 13.0, f_cy),
                is_expanded && has_children,
                is_dirty,
                folder_col,
                to_color32(self.palette.accent_amber),
            );
            let text_x = chev_x + 24.0;
            paint_clipped_text(
                ui,
                Rect::from_min_max(Pos2::new(text_x, f_rect.top()), f_rect.max),
                Pos2::new(text_x, f_cy),
                egui::Align2::LEFT_CENTER,
                display_name,
                FontId::new(12.0, FontFamily::Proportional),
                if is_dirty {
                    to_color32(self.palette.accent_amber)
                } else {
                    to_color32(self.palette.text_primary)
                },
            );

            let f_resp = f_resp.on_hover_text(&rel_path);
            self.handle_repo_dir_context_menu(&f_resp, &rel_path, tr, pending_os_action);
            if f_resp.clicked() {
                let clicked_arrow = f_resp
                    .interact_pointer_pos()
                    .map(|p| p.x < chev_x + 8.0)
                    .unwrap_or(false);
                if has_children && (clicked_arrow || is_selected) {
                    if is_expanded {
                        self.layout_state.expanded_dirs.remove(&rel_path);
                    } else {
                        self.layout_state.expanded_dirs.insert(rel_path.clone());
                    }
                } else if has_children && !is_expanded {
                    self.layout_state.expanded_dirs.insert(rel_path.clone());
                }

                if !clicked_arrow {
                    if is_selected && !has_children {
                        self.layout_state.selected_directory = None;
                    } else {
                        self.layout_state.selected_directory = Some(rel_path);
                    }
                }
            }
        });
    }

    fn handle_repo_dir_context_menu(
        &mut self,
        f_resp: &egui::Response,
        rel_path: &str,
        tr: &'static I18n,
        pending_os_action: &mut Option<(PathBuf, Option<String>, OsQuickAction)>,
    ) {
        let Some(active_repo) = self.config.active_repo_path.clone() else {
            return;
        };
        let rel_ctx = rel_path.to_string();
        let dir_prefix = format!("{}/", rel_ctx.trim_matches('/'));
        let stage_paths: Vec<String> = self
            .snapshot
            .files
            .iter()
            .filter(|f| {
                f.path.starts_with(&dir_prefix)
                    && !f.is_unchanged()
                    && (f.worktree_status != cg_git::FileChangeKind::Clean || f.is_conflicted)
            })
            .map(|f| f.path.clone())
            .collect();
        let unstage_paths: Vec<String> = self
            .snapshot
            .files
            .iter()
            .filter(|f| f.path.starts_with(&dir_prefix) && f.is_staged())
            .map(|f| f.path.clone())
            .collect();
        let mut pending_dir_git: Option<(bool, Vec<String>)> = None;
        f_resp.context_menu(|ui| {
            ui.label(RichText::new(&rel_ctx).strong().size(11.5));
            ui.separator();
            if ui
                .add_enabled(
                    !stage_paths.is_empty(),
                    egui::Button::new(format!("+ {} ({})", tr.tb_stage, stage_paths.len())),
                )
                .clicked()
            {
                ui.close_menu();
                pending_dir_git = Some((true, stage_paths.clone()));
            }
            if ui
                .add_enabled(
                    !unstage_paths.is_empty(),
                    egui::Button::new(format!("- {} ({})", tr.tb_unstage, unstage_paths.len())),
                )
                .clicked()
            {
                ui.close_menu();
                pending_dir_git = Some((false, unstage_paths.clone()));
            }
            ui.separator();
            if let Some(act) = render_os_actions_menu(ui, tr) {
                *pending_os_action = Some((active_repo.clone(), Some(rel_ctx.clone()), act));
            }
        });
        if let Some((is_stage, paths)) = pending_dir_git {
            let ctx = f_resp.ctx.clone();
            let n = paths.len();
            let (op, lbl) = if is_stage {
                (
                    LocalGitOp::StageFiles {
                        repo: active_repo,
                        paths,
                    },
                    tr.tb_stage,
                )
            } else {
                (
                    LocalGitOp::UnstageFiles {
                        repo: active_repo,
                        paths,
                    },
                    tr.tb_unstage,
                )
            };
            self.dispatch_local_git_action(
                &ctx,
                op,
                lbl,
                format!("{lbl} '{rel_path}' ({n})"),
                MutationPostHint::None,
            );
        }
    }

    fn render_sidebar_bottom_pane(
        &mut self,
        ui: &mut egui::Ui,
        bot_rect: Rect,
        bot_h: f32,
        tr: &'static I18n,
    ) {
        let border_col = panel_border_color(&self.palette);
        let header_bg = dock_header_bg(&self.palette);
        let mut bot_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(bot_rect)
                .layout(Layout::top_down(Align::Min)),
        );
        bot_ui.set_clip_rect(bot_rect);
        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_primary))
            .stroke(Stroke::new(1.0, border_col))
            .show(&mut bot_ui, |ui| {
                ui.set_min_size(bot_rect.size());
                ui.set_max_size(bot_rect.size());
                ui.vertical(|ui| {
                    self.render_sidebar_bottom_header(ui, bot_rect.width(), header_bg, tr);
                    let max_scroll_h = (bot_h - 26.0).max(40.0);
                    match self.layout_state.left_bottom_tab {
                        LeftBottomTab::Branches => {
                            self.render_branch_filter_bar(ui, bot_rect.width(), tr);
                            self.render_hierarchical_branches_tree(
                                ui,
                                (max_scroll_h - 26.0).max(32.0),
                            );
                        }
                        LeftBottomTab::PullRequests => self.render_sidebar_prs_list(ui, max_scroll_h, tr),
                    }
                });
            });
    }

    fn render_branch_filter_bar(&mut self, ui: &mut egui::Ui, pane_w: f32, tr: &'static I18n) {
        let has_q = !self.layout_state.branch_filter_query.is_empty();
        let clear_w = if has_q { 22.0 } else { 0.0 };
        let input_w = (pane_w - 16.0 - clear_w).max(60.0);
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(6, 2))
            .show(ui, |ui| {
                ui.set_min_height(22.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let te = ui.add(
                        egui::TextEdit::singleline(&mut self.layout_state.branch_filter_query)
                            .hint_text(tr.hint_branch_filter)
                            .desired_width(input_w),
                    );
                    te.widget_info(|| {
                        let mut info = egui::WidgetInfo::new(egui::WidgetType::TextEdit);
                        info.label = Some(tr.hint_branch_filter.to_string());
                        info.current_text_value =
                            Some(self.layout_state.branch_filter_query.clone());
                        info
                    });
                    if has_q {
                        let clr = ui.small_button("x");
                        apply_accessible_button(&clr, tr.files_clear_dir_filter, None, true);
                        if clr.has_focus() {
                            paint_focus_ring(ui, clr.rect, CornerRadius::same(3), &self.palette);
                        }
                        if clr.clicked() {
                            self.layout_state.branch_filter_query.clear();
                        }
                    }
                });
            });
    }

    fn render_sidebar_bottom_header(
        &mut self,
        ui: &mut egui::Ui,
        pane_w: f32,
        header_bg: egui::Color32,
        tr: &'static I18n,
    ) {
        let left_w = measure_button_width(
            ui,
            tr.dock_branches,
            Some(FontId::new(12.0, FontFamily::Proportional)),
        ) + measure_button_width(
            ui,
            tr.dock_prs,
            Some(FontId::new(11.5, FontFamily::Proportional)),
        ) + 8.0;
        let stash_w = measure_button_width(ui, tr.sb_quick_stash_btn, None);
        let auto_full_w = measure_button_width(
            ui,
            tr.btn_auto_stash,
            Some(FontId::new(10.5, FontFamily::Proportional)),
        );
        let auto_lbl = if 16.0 + left_w + 8.0 + stash_w + 4.0 + auto_full_w > pane_w {
            tr.sb_auto_stash_short
        } else {
            tr.btn_auto_stash
        };

        egui::Frame::NONE
            .fill(header_bg)
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let br_active = self.layout_state.left_bottom_tab == LeftBottomTab::Branches;
                    if ui
                        .selectable_label(br_active, RichText::new(tr.dock_branches).strong().size(12.0))
                        .clicked()
                    {
                        self.layout_state.left_bottom_tab = LeftBottomTab::Branches;
                        self.mark_config_dirty(ui.ctx());
                    }
                    if ui
                        .selectable_label(
                            !br_active,
                            RichText::new(tr.dock_prs)
                                .size(11.5)
                                .color(to_color32(self.palette.accent)),
                        )
                        .on_hover_text(tr.persp_pull_requests)
                        .clicked()
                    {
                        self.layout_state.left_bottom_tab = LeftBottomTab::PullRequests;
                        self.mark_config_dirty(ui.ctx());
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if ui
                            .small_button(tr.sb_quick_stash_btn)
                            .on_hover_text(tr.sb_quick_stash_tip)
                            .clicked()
                            && let Some(repo) = self.config.active_repo_path.clone()
                        {
                            let msg = AiAssistant::suggest_stash_name(&self.snapshot.files);
                            let ok = format!("{}: '{msg}'", tr.dlg_stash_title);
                            self.dispatch_local_git_action(
                                ui.ctx(),
                                LocalGitOp::StashSave {
                                    repo,
                                    message: msg,
                                    include_untracked: true,
                                },
                                tr.dlg_stash_title,
                                ok,
                                MutationPostHint::None,
                            );
                        }
                        if ui
                            .selectable_label(
                                self.config.auto_stash_on_checkout,
                                RichText::new(auto_lbl).size(10.5),
                            )
                            .on_hover_text(tr.sb_auto_stash_tip)
                            .clicked()
                        {
                            self.config.auto_stash_on_checkout =
                                !self.config.auto_stash_on_checkout;
                            self.save_config_async();
                        }
                    });
                });
            });
    }

    fn render_sidebar_prs_list(&mut self, ui: &mut egui::Ui, max_scroll_h: f32, tr: &'static I18n) {
        let pr_count = self.hosting_ui.pull_requests.len();
        if pr_count == 0 {
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(8, 8))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(tr.pr_empty_sync_msg)
                            .size(11.5)
                            .color(to_color32(self.palette.text_muted)),
                    );
                    ui.add_space(4.0);
                    if ui
                        .add_enabled(
                            !self.jobs.is_hosting_busy(),
                            egui::Button::new(tr.pr_sync_live_btn).small(),
                        )
                        .clicked()
                    {
                        let ctx = ui.ctx().clone();
                        self.spawn_hosting_sync_prs(&ctx);
                    }
                });
            return;
        }
        let mut clicked_pr: Option<u64> = None;
        egui::ScrollArea::vertical()
            .id_salt("branches_or_prs_prs_scroll")
            .max_height(max_scroll_h)
            .auto_shrink([false, false])
            .show_rows(ui, 22.0, pr_count, |ui, row_range| {
                for idx in row_range {
                    let pr = &self.hosting_ui.pull_requests[idx];
                    let sel = self.hosting_ui.selected_pr_number == Some(pr.number);
                    if ui
                        .selectable_label(
                            sel,
                            RichText::new(format!("#{} {} ({})", pr.number, pr.title, pr.state.badge()))
                                .size(11.5),
                        )
                        .clicked()
                    {
                        clicked_pr = Some(pr.number);
                    }
                }
            });
        if let Some(pr_num) = clicked_pr {
            self.hosting_ui.select_pr(pr_num);
            self.config.active_perspective = WindowPerspective::Hosting;
        }
    }
}

pub(super) fn render_os_actions_menu(ui: &mut egui::Ui, tr: &'static I18n) -> Option<OsQuickAction> {
    let mut chosen = None;
    if ui.button(tr.os_open_terminal).clicked() {
        ui.close_menu();
        chosen = Some(OsQuickAction::OpenInTerminal);
    }
    if ui.button(tr.os_reveal_file_manager).clicked() {
        ui.close_menu();
        chosen = Some(OsQuickAction::RevealInFileManager);
    }
    if ui.button(tr.os_open_default_editor).clicked() {
        ui.close_menu();
        chosen = Some(OsQuickAction::OpenInDefaultEditor);
    }
    chosen
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_repo_leaf_context_menu(
    ui: &mut egui::Ui,
    repo_path: &std::path::Path,
    current_group: Option<&str>,
    group_names: &[String],
    del_col: egui::Color32,
    tr: &'static I18n,
    pending_os_action: &mut Option<(PathBuf, Option<String>, OsQuickAction)>,
    pending_move: &mut Option<(PathBuf, Option<String>)>,
    pending_remove_repo: &mut Option<PathBuf>,
    open_new_group: &mut bool,
) {
    if let Some(act) = render_os_actions_menu(ui, tr) {
        *pending_os_action = Some((repo_path.to_path_buf(), None, act));
    }
    ui.separator();
    ui.menu_button(tr.sb_move_to_group, |ui| {
        let norm_cur = crate::state::caches_repo_rows::normalized_group_name(current_group);
        if ui.radio(norm_cur.is_none(), tr.sb_ungrouped_label).clicked() {
            ui.close_menu();
            *pending_move = Some((repo_path.to_path_buf(), None));
        }
        for g in group_names {
            if ui.radio(norm_cur.as_deref() == Some(g.as_str()), g).clicked() {
                ui.close_menu();
                *pending_move = Some((repo_path.to_path_buf(), Some(g.clone())));
            }
        }
        ui.separator();
        if ui.button(tr.sb_new_group).clicked() {
            ui.close_menu();
            *open_new_group = true;
        }
    });
    ui.separator();
    if ui
        .button(RichText::new(tr.hosting_btn_remove).color(del_col))
        .clicked()
    {
        ui.close_menu();
        *pending_remove_repo = Some(repo_path.to_path_buf());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cg_core::WorkspaceConfig;
    use cg_providers::{
        CiCheckStatus, InlineReviewDraft, PrChangedFile, PrReviewEvent, PullRequestItem,
        PullRequestState,
    };

    #[test]
    fn clicking_different_pr_in_sidebar_resets_inline_review_drafts() {
        let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
        app.hosting_ui.pull_requests = vec![
            PullRequestItem {
                number: 11,
                title: "First PR".to_string(),
                source_branch: "feat/one".to_string(),
                target_branch: "main".to_string(),
                author: "alice".to_string(),
                state: PullRequestState::Open,
                ci_status: CiCheckStatus::Success,
                updated_at: "2026-11-29T12:00:00Z".to_string(),
                description: String::new(),
                comments: Vec::new(),
            },
            PullRequestItem {
                number: 22,
                title: "Second PR".to_string(),
                source_branch: "feat/two".to_string(),
                target_branch: "main".to_string(),
                author: "bob".to_string(),
                state: PullRequestState::Open,
                ci_status: CiCheckStatus::Success,
                updated_at: "2026-11-29T12:00:00Z".to_string(),
                description: String::new(),
                comments: Vec::new(),
            },
        ];
        app.hosting_ui.selected_pr_number = Some(11);
        app.hosting_ui.pr_details_loaded_for = Some(11);
        app.hosting_ui.pr_files.push(PrChangedFile {
            filename: "a.rs".to_string(),
            status: "modified".to_string(),
            additions: 1,
            deletions: 0,
            patch: String::new(),
        });
        app.hosting_ui.pr_inline_drafts.push(InlineReviewDraft {
            file_path: "a.rs".to_string(),
            line: 1,
            side: "RIGHT".to_string(),
            body: "draft".to_string(),
        });
        app.hosting_ui.pr_review_event = PrReviewEvent::Approve;
        app.hosting_ui.pr_review_summary = "LGTM".to_string();
        app.hosting_ui.pr_reply_draft = "reply".to_string();

        let ctx = egui::Context::default();
        let tr = app.config.i18n();
        let mut pr2_rect = None;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(260.0, 240.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_sidebar_prs_list(ui, 200.0, tr);
                });
            },
        );
        // Find PR #22 text position from rendered output or click its row.
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(260.0, 240.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_sidebar_prs_list(ui, 200.0, tr);
                });
            },
        );
        for clipped in &out.shapes {
            if let egui::epaint::Shape::Text(ts) = &clipped.shape
                && ts.galley.text().contains("#22")
            {
                pr2_rect = Some(clipped.shape.visual_bounding_rect());
            }
        }
        let pos = pr2_rect.expect("PR #22 row rendered").center();
        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(260.0, 240.0),
                    )),
                    events: vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.render_sidebar_prs_list(ui, 200.0, tr);
                    });
                },
            );
        }

        assert_eq!(app.hosting_ui.selected_pr_number, Some(22));
        assert_eq!(app.config.active_perspective, WindowPerspective::Hosting);
        assert!(app.hosting_ui.pr_details_loaded_for.is_none());
        assert!(app.hosting_ui.pr_files.is_empty());
        assert!(app.hosting_ui.pr_inline_drafts.is_empty());
        assert_eq!(app.hosting_ui.pr_review_event, PrReviewEvent::Comment);
        assert!(app.hosting_ui.pr_review_summary.is_empty());
        assert!(app.hosting_ui.pr_reply_draft.is_empty());
    }
}
