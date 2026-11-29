pub(crate) mod branches_tree;

use std::path::PathBuf;

use cg_core::{I18n, WindowPerspective};
use cg_providers::AiAssistant;
use eframe::egui::{self, Align, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2};

use crate::app::CleverGitApp;
use crate::icons::{UtilityIconKind, paint_chevron, paint_folder_icon, paint_repo_icon, paint_utility_icon};
use crate::shell::shortcuts::format_primary_shortcut;
use crate::state::LeftBottomTab;
use crate::state::caches::SidebarRepoRow;
use crate::theme::fonts::{measure_text_width, truncate_text_to_width};
use crate::theme::palette::{dock_header_bg, panel_border_color};
use crate::theme::to_color32;
use crate::widgets::splitter::{interact_and_paint_splitter, measure_button_width};
use crate::widgets::{apply_accessible_button, paint_clipped_text, paint_focus_ring};
use crate::worker::{LocalGitOp, MutationPostHint};

impl CleverGitApp {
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

        self.render_repositories_pane(ui, top_rect, top_h, tr);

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
        top_h: f32,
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
                    self.render_repo_tree_rows(ui, top_h);
                });
            });
    }

    fn render_repositories_header(
        &mut self,
        ui: &mut egui::Ui,
        pane_w: f32,
        header_bg: egui::Color32,
        tr: &'static I18n,
    ) {
        let clone_font = FontId::new(11.0, FontFamily::Proportional);
        let clone_w = 18.0 + measure_text_width(ui, clone_font, tr.sb_clone_btn) + 8.0;
        let plus_w = measure_button_width(ui, "+", None);
        let right_w = clone_w + plus_w + 12.0;
        let title_font = FontId::new(12.0, FontFamily::Proportional);
        let title_max_w = (pane_w - 16.0 - right_w - 8.0).max(24.0);
        let repo_title = truncate_text_to_width(ui, tr.dock_repositories, &title_font, title_max_w);

        egui::Frame::NONE
            .fill(header_bg)
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let lbl_resp = ui.label(
                        RichText::new(&repo_title)
                            .strong()
                            .size(12.0)
                            .color(to_color32(self.palette.text_primary)),
                    );
                    if repo_title != tr.dock_repositories {
                        lbl_resp.on_hover_text(tr.dock_repositories);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .small_button("+")
                            .on_hover_text(tr.sb_open_add_repo)
                            .clicked()
                        {
                            let c = ui.ctx().clone();
                            self.spawn_pick_repo_folder(&c, false);
                        }
                        let font = FontId::new(11.0, FontFamily::Proportional);
                        let lbl = tr.sb_clone_btn;
                        let btn_w = 18.0 + measure_text_width(ui, font.clone(), lbl) + 8.0;
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(btn_w, 20.0), Sense::click());
                        let bg = if resp.hovered() {
                            to_color32(self.palette.hover_bg)
                        } else {
                            to_color32(self.palette.bg_elevated)
                        };
                        ui.painter().rect_filled(rect, CornerRadius::same(4), bg);
                        paint_utility_icon(
                            ui.painter(),
                            Pos2::new(rect.left() + 9.0, rect.center().y),
                            11.0,
                            UtilityIconKind::Download,
                            to_color32(self.palette.accent),
                            bg,
                        );
                        ui.painter().text(
                            Pos2::new(rect.left() + 18.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            lbl,
                            font,
                            to_color32(self.palette.text_primary),
                        );
                        let clone_tip = format!(
                            "{} ({})",
                            tr.clone_btn_clone_repo,
                            format_primary_shortcut("Shift+O")
                        );
                        apply_accessible_button(&resp, &clone_tip, None, true);
                        if resp.has_focus() {
                            paint_focus_ring(ui, rect, CornerRadius::same(4), &self.palette);
                        }
                        if resp.on_hover_text(clone_tip).clicked() {
                            let c = ui.ctx().clone();
                            self.open_clone_wizard(&c);
                        }
                    });
                });
            });
    }

    fn render_repo_tree_rows(&mut self, ui: &mut egui::Ui, top_h: f32) {
        let snap_gen = self.caches.snapshot_generation;
        self.caches.sidebar_repo_rows.ensure_updated(
            snap_gen,
            &self.config.repositories,
            self.config.active_repo_path.as_ref(),
            &self.snapshot,
            &self.layout_state.expanded_repos,
            &self.layout_state.expanded_dirs,
            self.layout_state.selected_directory.as_deref(),
        );
        let repo_row_count = self.caches.sidebar_repo_rows.rows.len();
        let head_br = if self.snapshot.head_branch.is_empty() {
            "HEAD".to_string()
        } else {
            self.snapshot.head_branch.clone()
        };
        let mut switch_to_repo: Option<PathBuf> = None;

        egui::ScrollArea::vertical()
            .id_salt("repos_and_dirs_scroll")
            .max_height((top_h - 26.0).max(40.0))
            .auto_shrink([false, false])
            .show_rows(ui, 20.0, repo_row_count, |ui, row_range| {
                for idx in row_range {
                    let row = self.caches.sidebar_repo_rows.rows[idx].clone();
                    match row {
                        SidebarRepoRow::ActiveRepoRoot {
                            repo_idx,
                            is_expanded,
                            is_selected,
                        } => self.paint_active_repo_row(ui, repo_idx, is_expanded, is_selected, &head_br),
                        SidebarRepoRow::Directory {
                            rel_path,
                            display_name,
                            depth,
                            is_dirty,
                            has_children,
                            is_expanded,
                            is_selected,
                        } => self.paint_repo_dir_row(
                            ui,
                            rel_path,
                            &display_name,
                            depth,
                            is_dirty,
                            has_children,
                            is_expanded,
                            is_selected,
                        ),
                        SidebarRepoRow::InactiveRepo { repo_idx } => {
                            if let Some(p) = self.paint_inactive_repo_row(ui, repo_idx) {
                                switch_to_repo = Some(p);
                            }
                        }
                    }
                }
            });
        if let Some(next_repo) = switch_to_repo {
            self.switch_active_repo(ui.ctx(), next_repo);
        }
    }

    fn paint_active_repo_row(
        &mut self,
        ui: &mut egui::Ui,
        repo_idx: usize,
        is_expanded: bool,
        is_selected: bool,
        head_br: &str,
    ) {
        let Some(entry) = self.config.repositories.get(repo_idx).cloned() else {
            return;
        };
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::click());
        if is_selected {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(3),
                to_color32(self.palette.accent).gamma_multiply(0.22),
            );
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(3), to_color32(self.palette.hover_bg));
        }
        let cy = rect.center().y;
        paint_chevron(
            ui.painter(),
            Pos2::new(rect.left() + 10.0, cy),
            is_expanded,
            to_color32(self.palette.text_muted),
        );
        paint_repo_icon(
            ui.painter(),
            Pos2::new(rect.left() + 24.0, cy),
            to_color32(self.palette.accent),
        );
        paint_clipped_text(
            ui,
            Rect::from_min_max(Pos2::new(rect.left() + 36.0, rect.top()), rect.max),
            Pos2::new(rect.left() + 36.0, cy),
            egui::Align2::LEFT_CENTER,
            &format!("{} ({})", entry.name, head_br),
            FontId::new(12.0, FontFamily::Proportional),
            to_color32(self.palette.text_primary),
        );

        if resp
            .clone()
            .on_hover_text(entry.path.display().to_string())
            .clicked()
        {
            let clicked_chevron = resp
                .interact_pointer_pos()
                .map(|p| p.x < rect.left() + 20.0)
                .unwrap_or(false);
            if clicked_chevron || is_selected {
                if is_expanded {
                    self.layout_state.expanded_repos.remove(&entry.path);
                } else {
                    self.layout_state.expanded_repos.insert(entry.path.clone());
                }
            }
            self.layout_state.selected_directory = None;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_repo_dir_row(
        &mut self,
        ui: &mut egui::Ui,
        rel_path: String,
        display_name: &str,
        depth: usize,
        is_dirty: bool,
        has_children: bool,
        is_expanded: bool,
        is_selected: bool,
    ) {
        let indent = 18.0 + (depth as f32) * 14.0;
        let (f_rect, f_resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::click());
        if is_selected {
            ui.painter().rect_filled(
                f_rect,
                CornerRadius::same(3),
                to_color32(self.palette.accent).gamma_multiply(0.22),
            );
        } else if f_resp.hovered() {
            ui.painter().rect_filled(f_rect, CornerRadius::same(3), to_color32(self.palette.hover_bg));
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

        if f_resp.clone().on_hover_text(&rel_path).clicked() {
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
    }

    fn paint_inactive_repo_row(&self, ui: &mut egui::Ui, repo_idx: usize) -> Option<PathBuf> {
        let entry = self.config.repositories.get(repo_idx)?;
        let (r_rect, r_resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::click());
        if r_resp.hovered() {
            ui.painter().rect_filled(r_rect, CornerRadius::same(3), to_color32(self.palette.hover_bg));
        }
        let r_cy = r_rect.center().y;
        paint_chevron(
            ui.painter(),
            Pos2::new(r_rect.left() + 10.0, r_cy),
            false,
            to_color32(self.palette.text_muted),
        );
        paint_repo_icon(
            ui.painter(),
            Pos2::new(r_rect.left() + 24.0, r_cy),
            to_color32(self.palette.text_muted),
        );
        paint_clipped_text(
            ui,
            Rect::from_min_max(Pos2::new(r_rect.left() + 36.0, r_rect.top()), r_rect.max),
            Pos2::new(r_rect.left() + 36.0, r_cy),
            egui::Align2::LEFT_CENTER,
            &entry.name,
            FontId::new(12.0, FontFamily::Proportional),
            to_color32(self.palette.text_muted),
        );
        if r_resp.on_hover_text(entry.path.display().to_string()).clicked() {
            Some(entry.path.clone())
        } else {
            None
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
                        self.hosting_ui.selected_pr_number = Some(pr.number);
                        self.hosting_ui.pr_details_loaded_for = None;
                        self.config.active_perspective = WindowPerspective::Hosting;
                    }
                }
            });
    }
}
