use std::path::PathBuf;

use cg_core::{I18n, ThemePalette};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, RichText,
    Sense, Vec2,
};

use crate::app::CleverGitApp;
use crate::icons::{UtilityIconKind, paint_chevron, paint_folder_icon, paint_repo_icon, paint_utility_icon};
use crate::shell::os_actions::OsQuickAction;
use crate::shell::shortcuts::format_primary_shortcut;
use crate::state::caches_repo_rows::{
    RepoBadgeCounts, SidebarRepoRow, paths_refer_to_same_repo, repo_badge_counts,
};
use crate::theme::fonts::{measure_text_width, truncate_text_to_width};
use crate::theme::to_color32;
use crate::widgets::splitter::measure_button_width;
use crate::widgets::{apply_accessible_button, paint_clipped_text, paint_focus_ring};

use super::render_repo_leaf_context_menu;

fn collect_badge_chips(counts: RepoBadgeCounts, palette: &ThemePalette) -> Vec<(String, Color32)> {
    let mut chips = Vec::new();
    if counts.is_missing {
        chips.push(("!".to_string(), to_color32(palette.diff_del_fg)));
    }
    if counts.dirty > 0 {
        chips.push((format!("*{}", counts.dirty), to_color32(palette.accent_amber)));
    }
    if counts.ahead > 0 {
        chips.push((format!("↑{}", counts.ahead), to_color32(palette.ahead_color)));
    }
    if counts.behind > 0 {
        chips.push((format!("↓{}", counts.behind), to_color32(palette.behind_color)));
    }
    if counts.prs > 0 {
        chips.push((format!("PR{}", counts.prs), to_color32(palette.accent_indigo)));
    }
    chips
}

fn measure_badges_width(ui: &egui::Ui, chips: &[(String, Color32)]) -> f32 {
    if chips.is_empty() {
        return 0.0;
    }
    let font = FontId::new(10.0, FontFamily::Proportional);
    chips
        .iter()
        .map(|(lbl, _)| measure_text_width(ui, font.clone(), lbl) + 11.0)
        .sum()
}

fn paint_repo_status_badges(ui: &egui::Ui, row_rect: Rect, chips: &[(String, Color32)]) {
    if chips.is_empty() {
        return;
    }
    let font = FontId::new(10.0, FontFamily::Proportional);
    let mut right_x = row_rect.right() - 4.0;
    let cy = row_rect.center().y;
    for (label, col) in chips.iter().rev() {
        let w = measure_text_width(ui, font.clone(), label) + 8.0;
        let left_x = right_x - w;
        if left_x < row_rect.left() + 60.0 {
            break;
        }
        let pill = Rect::from_min_max(Pos2::new(left_x, cy - 7.0), Pos2::new(right_x, cy + 7.0));
        ui.painter()
            .rect_filled(pill, CornerRadius::same(3), col.gamma_multiply(0.18));
        paint_clipped_text(
            ui,
            pill,
            pill.center(),
            Align2::CENTER_CENTER,
            label,
            font.clone(),
            *col,
        );
        right_x = left_x - 3.0;
    }
}

impl CleverGitApp {
    pub(super) fn render_repositories_header(
        &mut self,
        ui: &mut egui::Ui,
        pane_w: f32,
        header_bg: Color32,
        tr: &'static I18n,
    ) {
        let clone_font = FontId::new(11.0, FontFamily::Proportional);
        let clone_w = 18.0 + measure_text_width(ui, clone_font, tr.sb_clone_btn) + 8.0;
        let plus_w = measure_button_width(ui, "+", None);
        let grp_w = measure_button_width(ui, "+G", None);
        let right_w = clone_w + plus_w + grp_w + 18.0;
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
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if ui.small_button("+").on_hover_text(tr.sb_open_add_repo).clicked() {
                            let c = ui.ctx().clone();
                            self.spawn_pick_repo_folder(&c, false);
                        }
                        if ui.small_button("+G").on_hover_text(tr.sb_new_group).clicked() {
                            self.layout_state.creating_repo_group =
                                !self.layout_state.creating_repo_group;
                            self.layout_state.new_repo_group_name.clear();
                        }
                        self.paint_header_clone_button(ui, tr);
                    });
                });
            });
    }

    fn paint_header_clone_button(&mut self, ui: &mut egui::Ui, tr: &'static I18n) {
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
            Align2::LEFT_CENTER,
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
    }

    pub(super) fn render_repo_groups_action_bar(
        &mut self,
        ui: &mut egui::Ui,
        pane_w: f32,
        tr: &'static I18n,
    ) {
        let has_repos = !self.config.repositories.is_empty();
        if !has_repos && !self.layout_state.creating_repo_group {
            return;
        }
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(6, 2))
            .show(ui, |ui| {
                ui.set_min_width((pane_w - 12.0).max(40.0));
                if has_repos {
                    let bulk_busy = self.auto_fetch.is_bulk_fetching();
                    ui.horizontal(|ui| {
                        let btn_font = FontId::new(11.0, FontFamily::Proportional);
                        let max_lbl_w = (pane_w - (if bulk_busy { 48.0 } else { 28.0 })).max(40.0);
                        let short_lbl =
                            truncate_text_to_width(ui, tr.sb_fetch_all_repos, &btn_font, max_lbl_w);
                        if ui
                            .add_enabled(
                                !bulk_busy,
                                egui::Button::new(RichText::new(short_lbl).size(11.0)).small(),
                            )
                            .on_hover_text(tr.sb_fetch_all_repos)
                            .clicked()
                        {
                            let ctx = ui.ctx().clone();
                            self.trigger_bulk_fetch_repos(&ctx, None);
                        }
                        if bulk_busy {
                            ui.spinner();
                        }
                    });
                }
                if self.layout_state.creating_repo_group {
                    ui.horizontal(|ui| {
                        let te_w = (pane_w - 86.0).max(50.0);
                        let te = ui.add(
                            egui::TextEdit::singleline(&mut self.layout_state.new_repo_group_name)
                                .hint_text(tr.sb_group_name_hint)
                                .desired_width(te_w),
                        );
                        let enter_hit =
                            te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        let can_create = !self.layout_state.new_repo_group_name.trim().is_empty();
                        if (enter_hit && can_create)
                            || ui
                                .add_enabled(
                                    can_create,
                                    egui::Button::new(tr.sb_create_group_btn).small(),
                                )
                                .clicked()
                        {
                            let name = self.layout_state.new_repo_group_name.clone();
                            if self.config.ensure_repo_group(&name).is_some() {
                                self.save_config_async();
                            }
                            self.layout_state.new_repo_group_name.clear();
                            self.layout_state.creating_repo_group = false;
                        }
                        if ui.small_button("x").clicked() {
                            self.layout_state.new_repo_group_name.clear();
                            self.layout_state.creating_repo_group = false;
                        }
                    });
                }
            });
    }

    pub(super) fn render_repo_tree_rows(&mut self, ui: &mut egui::Ui, max_h: f32) {
        self.caches.sidebar_repo_rows.ensure_updated(
            self.caches.snapshot_generation,
            self.auto_fetch.repo_statuses_gen,
            &self.config.repositories,
            &self.config.repo_groups,
            self.config.active_repo_path.as_ref(),
            &self.snapshot,
            &self.auto_fetch.repo_statuses,
            &self.auto_fetch.repo_pr_counts,
            self.hosting_ui.pull_requests.len(),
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
        let tr = self.config.i18n();
        let mut switch_to_repo: Option<PathBuf> = None;
        let mut pending_os_action: Option<(PathBuf, Option<String>, OsQuickAction)> = None;
        let mut pending_move: Option<(PathBuf, Option<String>)> = None;
        let mut pending_remove_repo: Option<PathBuf> = None;

        egui::ScrollArea::vertical()
            .id_salt("repos_and_dirs_scroll")
            .max_height(max_h.max(32.0))
            .auto_shrink([false, false])
            .show_rows(ui, 20.0, repo_row_count, |ui, row_range| {
                for idx in row_range {
                    let row = self.caches.sidebar_repo_rows.rows[idx].clone();
                    match row {
                        SidebarRepoRow::GroupHeader {
                            group_name, is_collapsed, repo_count,
                            total_dirty, total_ahead, total_behind, total_prs,
                        } => self.paint_repo_group_row(
                            ui, &group_name, is_collapsed, repo_count,
                            RepoBadgeCounts {
                                dirty: total_dirty, ahead: total_ahead,
                                behind: total_behind, prs: total_prs, is_missing: false,
                            },
                            tr,
                        ),
                        SidebarRepoRow::UngroupedHeader {
                            repo_count, total_dirty, total_ahead, total_behind, total_prs,
                        } => self.paint_ungrouped_header_row(
                            ui, repo_count,
                            RepoBadgeCounts {
                                dirty: total_dirty, ahead: total_ahead,
                                behind: total_behind, prs: total_prs, is_missing: false,
                            },
                            tr,
                        ),
                        SidebarRepoRow::ActiveRepoRoot {
                            repo_idx, indent_level, is_expanded, is_selected,
                        } => self.paint_active_repo_row(
                            ui, repo_idx, indent_level, is_expanded, is_selected, &head_br, tr,
                            &mut pending_os_action, &mut pending_move, &mut pending_remove_repo,
                        ),
                        SidebarRepoRow::Directory {
                            rel_path, display_name, depth, base_indent,
                            is_dirty, has_children, is_expanded, is_selected,
                        } => self.paint_repo_dir_row(
                            ui, rel_path, &display_name, depth, base_indent,
                            is_dirty, has_children, is_expanded, is_selected, tr,
                            &mut pending_os_action,
                        ),
                        SidebarRepoRow::InactiveRepo { repo_idx, indent_level } => {
                            if let Some(p) = self.paint_inactive_repo_row(
                                ui, repo_idx, indent_level, tr,
                                &mut pending_os_action, &mut pending_move, &mut pending_remove_repo,
                            ) {
                                switch_to_repo = Some(p);
                            }
                        }
                    }
                }
            });
        if let Some((repo, group_opt)) = pending_move
            && self.config.set_repo_group(&repo, group_opt.as_deref())
        {
            self.save_config_async();
        }
        if let Some(rem_repo) = pending_remove_repo {
            self.remove_repository_from_workspace(ui.ctx(), &rem_repo);
        }
        if let Some((repo, rel, act)) = pending_os_action {
            self.trigger_os_quick_action(&repo, rel.as_deref(), act);
        }
        if let Some(next_repo) = switch_to_repo {
            self.switch_active_repo(ui.ctx(), next_repo);
        }
    }

    fn paint_repo_group_row(
        &mut self,
        ui: &mut egui::Ui,
        group_name: &str,
        is_collapsed: bool,
        repo_count: usize,
        counts: RepoBadgeCounts,
        tr: &'static I18n,
    ) {
        ui.push_id(("repo_group_hdr", group_name), |ui| {
            if self.layout_state.renaming_repo_group.as_deref() == Some(group_name) {
                ui.horizontal(|ui| {
                    let te = ui.add(
                        egui::TextEdit::singleline(&mut self.layout_state.rename_repo_group_buf)
                            .desired_width((ui.available_width() - 62.0).max(50.0)),
                    );
                    let enter_hit =
                        te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let can_save = !self.layout_state.rename_repo_group_buf.trim().is_empty();
                    let ok_clicked = ui
                        .add_enabled(can_save, egui::Button::new("OK").small())
                        .on_hover_text(tr.btn_apply)
                        .clicked();
                    if (enter_hit && can_save) || ok_clicked {
                        let next_name = self.layout_state.rename_repo_group_buf.clone();
                        if self.config.rename_repo_group(group_name, &next_name) {
                            self.save_config_async();
                        }
                        self.layout_state.renaming_repo_group = None;
                    }
                    if ui.small_button("x").clicked() {
                        self.layout_state.renaming_repo_group = None;
                    }
                });
                return;
            }
            let (rect, resp) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::click());
            if resp.hovered() {
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(3), to_color32(self.palette.hover_bg));
            }
            let cy = rect.center().y;
            paint_chevron(
                ui.painter(), Pos2::new(rect.left() + 10.0, cy), !is_collapsed,
                to_color32(self.palette.text_muted),
            );
            let dirty_group = counts.dirty > 0;
            let folder_col = if dirty_group {
                to_color32(self.palette.accent_amber)
            } else {
                to_color32(self.palette.accent)
            };
            paint_folder_icon(
                ui.painter(), Pos2::new(rect.left() + 24.0, cy), !is_collapsed,
                dirty_group, folder_col, to_color32(self.palette.accent_amber),
            );
            let chips = collect_badge_chips(counts, &self.palette);
            let badges_w = measure_badges_width(ui, &chips);
            paint_repo_status_badges(ui, rect, &chips);

            let text_x = rect.left() + 36.0;
            let max_text_x = (rect.right() - badges_w - 6.0).max(text_x + 12.0);
            let font = FontId::new(11.5, FontFamily::Proportional);
            let full_lbl = format!("{group_name} ({repo_count})");
            let disp_lbl =
                truncate_text_to_width(ui, &full_lbl, &font, (max_text_x - text_x).max(12.0));
            paint_clipped_text(
                ui,
                Rect::from_min_max(Pos2::new(text_x, rect.top()), Pos2::new(max_text_x, rect.bottom())),
                Pos2::new(text_x, cy), Align2::LEFT_CENTER, &disp_lbl, font,
                to_color32(self.palette.text_primary),
            );
            let (mut fetch_group, mut start_rename, mut delete_group) = (false, false, false);
            resp.context_menu(|ui| {
                if ui.button(tr.sb_fetch_group).clicked() {
                    ui.close_menu();
                    fetch_group = true;
                }
                if ui.button(tr.sb_rename_group).clicked() {
                    ui.close_menu();
                    start_rename = true;
                }
                if ui.button(tr.sb_delete_group).clicked() {
                    ui.close_menu();
                    delete_group = true;
                }
            });
            if fetch_group {
                let ctx = ui.ctx().clone();
                self.trigger_bulk_fetch_repos(&ctx, Some(group_name));
            } else if start_rename {
                self.layout_state.renaming_repo_group = Some(group_name.to_string());
                self.layout_state.rename_repo_group_buf = group_name.to_string();
            } else if delete_group && self.config.delete_repo_group(group_name) {
                self.save_config_async();
            } else if resp.clicked() {
                self.config.toggle_repo_group_collapsed(group_name);
                self.save_config_async();
            }
        });
    }

    fn paint_ungrouped_header_row(
        &self,
        ui: &mut egui::Ui,
        repo_count: usize,
        counts: RepoBadgeCounts,
        tr: &'static I18n,
    ) {
        ui.push_id("repo_ungrouped_hdr", |ui| {
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::hover());
            let chips = collect_badge_chips(counts, &self.palette);
            let badges_w = measure_badges_width(ui, &chips);
            paint_repo_status_badges(ui, rect, &chips);

            let text_x = rect.left() + 10.0;
            let max_text_x = (rect.right() - badges_w - 6.0).max(text_x + 12.0);
            let font = FontId::new(11.0, FontFamily::Proportional);
            let full_lbl = format!("{} ({repo_count})", tr.sb_ungrouped_label);
            let disp_lbl =
                truncate_text_to_width(ui, &full_lbl, &font, (max_text_x - text_x).max(12.0));
            paint_clipped_text(
                ui,
                Rect::from_min_max(Pos2::new(text_x, rect.top()), Pos2::new(max_text_x, rect.bottom())),
                Pos2::new(text_x, rect.center().y), Align2::LEFT_CENTER, &disp_lbl, font,
                to_color32(self.palette.text_muted),
            );
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_active_repo_row(
        &mut self,
        ui: &mut egui::Ui,
        repo_idx: usize,
        indent_level: usize,
        is_expanded: bool,
        is_selected: bool,
        head_br: &str,
        tr: &'static I18n,
        pending_os_action: &mut Option<(PathBuf, Option<String>, OsQuickAction)>,
        pending_move: &mut Option<(PathBuf, Option<String>)>,
        pending_remove_repo: &mut Option<PathBuf>,
    ) {
        let Some(entry) = self.config.repositories.get(repo_idx).cloned() else {
            return;
        };
        let counts = repo_badge_counts(
            &entry, self.config.active_repo_path.as_ref(), &self.snapshot,
            &self.auto_fetch.repo_statuses, &self.auto_fetch.repo_pr_counts,
            self.hosting_ui.pull_requests.len(),
        );
        let group_names = self.config.all_repo_group_names();
        let del_col = to_color32(self.palette.diff_del_fg);
        ui.push_id(("sb_repo_row", repo_idx), |ui| {
            let (rect, resp) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::click());
            if is_selected {
                ui.painter().rect_filled(
                    rect, CornerRadius::same(3),
                    to_color32(self.palette.accent).gamma_multiply(0.22),
                );
            } else if resp.hovered() {
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(3), to_color32(self.palette.hover_bg));
            }
            let indent = (indent_level as f32) * 12.0;
            let cy = rect.center().y;
            paint_chevron(
                ui.painter(), Pos2::new(rect.left() + 10.0 + indent, cy), is_expanded,
                to_color32(self.palette.text_muted),
            );
            paint_repo_icon(
                ui.painter(), Pos2::new(rect.left() + 24.0 + indent, cy),
                to_color32(self.palette.accent),
            );
            let chips = collect_badge_chips(counts, &self.palette);
            let badges_w = measure_badges_width(ui, &chips);
            paint_repo_status_badges(ui, rect, &chips);

            let text_x = rect.left() + 36.0 + indent;
            let max_text_x = (rect.right() - badges_w - 6.0).max(text_x + 12.0);
            let font = FontId::new(12.0, FontFamily::Proportional);
            let full_lbl = format!("{} ({})", entry.name, head_br);
            let disp_lbl =
                truncate_text_to_width(ui, &full_lbl, &font, (max_text_x - text_x).max(12.0));
            paint_clipped_text(
                ui,
                Rect::from_min_max(Pos2::new(text_x, rect.top()), Pos2::new(max_text_x, rect.bottom())),
                Pos2::new(text_x, cy), Align2::LEFT_CENTER, &disp_lbl, font,
                to_color32(self.palette.text_primary),
            );
            let resp = resp.on_hover_text(entry.path.display().to_string());
            let mut open_new_group = false;
            resp.context_menu(|ui| {
                render_repo_leaf_context_menu(
                    ui, &entry.path, entry.group.as_deref(), &group_names, del_col,
                    tr, pending_os_action, pending_move, pending_remove_repo, &mut open_new_group,
                );
            });
            if open_new_group {
                self.layout_state.creating_repo_group = true;
            }
            if resp.clicked() {
                let clicked_chevron = resp
                    .interact_pointer_pos()
                    .is_some_and(|p| p.x < rect.left() + 20.0 + indent);
                if clicked_chevron || is_selected {
                    if is_expanded {
                        self.layout_state
                            .expanded_repos
                            .retain(|p| !paths_refer_to_same_repo(p, &entry.path));
                    } else {
                        self.layout_state.expanded_repos.insert(entry.path.clone());
                    }
                }
                self.layout_state.selected_directory = None;
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_inactive_repo_row(
        &mut self,
        ui: &mut egui::Ui,
        repo_idx: usize,
        indent_level: usize,
        tr: &'static I18n,
        pending_os_action: &mut Option<(PathBuf, Option<String>, OsQuickAction)>,
        pending_move: &mut Option<(PathBuf, Option<String>)>,
        pending_remove_repo: &mut Option<PathBuf>,
    ) -> Option<PathBuf> {
        let entry = self.config.repositories.get(repo_idx)?.clone();
        let counts = repo_badge_counts(
            &entry, self.config.active_repo_path.as_ref(), &self.snapshot,
            &self.auto_fetch.repo_statuses, &self.auto_fetch.repo_pr_counts,
            self.hosting_ui.pull_requests.len(),
        );
        let group_names = self.config.all_repo_group_names();
        let del_col = to_color32(self.palette.diff_del_fg);
        let mut clicked_path = None;
        let mut open_new_group = false;
        ui.push_id(("sb_repo_row", repo_idx), |ui| {
            let (r_rect, r_resp) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::click());
            if r_resp.hovered() {
                ui.painter()
                    .rect_filled(r_rect, CornerRadius::same(3), to_color32(self.palette.hover_bg));
            }
            let indent = (indent_level as f32) * 12.0;
            let r_cy = r_rect.center().y;
            paint_chevron(
                ui.painter(), Pos2::new(r_rect.left() + 10.0 + indent, r_cy), false,
                to_color32(self.palette.text_muted),
            );
            let fg_col = if counts.is_missing {
                del_col
            } else {
                to_color32(self.palette.text_muted)
            };
            paint_repo_icon(ui.painter(), Pos2::new(r_rect.left() + 24.0 + indent, r_cy), fg_col);
            let chips = collect_badge_chips(counts, &self.palette);
            let badges_w = measure_badges_width(ui, &chips);
            paint_repo_status_badges(ui, r_rect, &chips);

            let text_x = r_rect.left() + 36.0 + indent;
            let max_text_x = (r_rect.right() - badges_w - 6.0).max(text_x + 12.0);
            let font = FontId::new(12.0, FontFamily::Proportional);
            let disp_lbl =
                truncate_text_to_width(ui, &entry.name, &font, (max_text_x - text_x).max(12.0));
            paint_clipped_text(
                ui,
                Rect::from_min_max(Pos2::new(text_x, r_rect.top()), Pos2::new(max_text_x, r_rect.bottom())),
                Pos2::new(text_x, r_cy), Align2::LEFT_CENTER, &disp_lbl, font, fg_col,
            );
            let r_resp = r_resp.on_hover_text(entry.path.display().to_string());
            r_resp.context_menu(|ui| {
                render_repo_leaf_context_menu(
                    ui, &entry.path, entry.group.as_deref(), &group_names, del_col,
                    tr, pending_os_action, pending_move, pending_remove_repo, &mut open_new_group,
                );
            });
            if r_resp.clicked() {
                clicked_path = Some(entry.path.clone());
            }
        });
        if open_new_group {
            self.layout_state.creating_repo_group = true;
        }
        clicked_path
    }
}

#[cfg(test)]
mod tests {
    use cg_core::{LanguagePreference, RepoGroupMeta, RepositoryEntry, WindowPerspective, WorkspaceConfig};
    use cg_git::RepoQuickStatus;
    use eframe::egui;

    use crate::app::CleverGitApp;

    #[test]
    fn grouped_sidebar_renders_at_1024x640_without_id_clashes() {
        let tmp = tempfile::TempDir::new().expect("tmp");
        let p1 = tmp.path().join("alpha-service");
        let p2 = tmp.path().join("beta-web");
        std::fs::create_dir_all(&p1).expect("p1");
        std::fs::create_dir_all(&p2).expect("p2");

        let cfg = WorkspaceConfig {
            active_perspective: WindowPerspective::Standard,
            language: LanguagePreference::Japanese,
            repositories: vec![
                RepositoryEntry {
                    name: "alpha-service".to_string(),
                    path: p1.clone(),
                    group: Some("Platform".to_string()),
                    favorite: true,
                },
                RepositoryEntry {
                    name: "beta-web".to_string(),
                    path: p2.clone(),
                    group: None,
                    favorite: false,
                },
            ],
            repo_groups: vec![RepoGroupMeta {
                name: "Platform".to_string(),
                collapsed: false,
            }],
            active_repo_path: Some(p1.clone()),
            ..WorkspaceConfig::default()
        };
        let mut app = CleverGitApp::new_for_test(cfg);
        app.auto_fetch.repo_statuses.insert(
            p2,
            RepoQuickStatus {
                head_branch: "main".to_string(),
                dirty_count: 5,
                ahead: 2,
                behind: 1,
                is_missing: false,
            },
        );
        app.auto_fetch.repo_pr_counts.insert(p1, 2);

        let ctx = egui::Context::default();
        ctx.options_mut(|o| o.warn_on_id_clash = true);
        let mut last_shapes = Vec::new();
        for _ in 0..2 {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1024.0, 640.0),
                    )),
                    ..Default::default()
                },
                |c| app.render_obsidian_frame(c),
            );
            last_shapes = out.shapes;
        }
        assert!(!last_shapes.is_empty());
        let mut texts = Vec::new();
        crate::tests::collect_egui_text_shapes(&last_shapes, &mut texts);
        assert!(
            !texts.iter().any(|t| t.contains("First use of") || t.contains("Second use of")),
            "repo_groups ID clash detected: {texts:?}"
        );
        crate::tests::dock_layout_tests::assert_no_text_rect_intersections(
            &last_shapes,
            egui::vec2(1024.0, 640.0),
            &[],
            "repo-groups-ja-1024x640",
        );
    }
}
