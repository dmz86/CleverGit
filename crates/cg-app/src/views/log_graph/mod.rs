pub(crate) mod branch_selector;
pub(crate) mod context_menu;
pub(crate) mod filters;
pub(crate) mod inspector;
pub(crate) mod table;

use cg_core::I18n;
use eframe::egui::{self, Pos2, Rect, RichText, Vec2};

use crate::app::CleverGitApp;
use crate::theme::to_color32;
use crate::widgets::splitter::interact_and_paint_splitter;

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

        if CleverGitApp::pointer_pressed_in_rect(&ctx, left_rect) {
            self.focus_commit_graph(&ctx);
        } else if CleverGitApp::pointer_pressed_in_rect(&ctx, right_rect) {
            self.clear_all_tile_list_focus();
        }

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

    pub(super) fn render_log_commit_changed_files(
        &mut self,
        ui: &mut egui::Ui,
        oid: &str,
        tr: &'static I18n,
        select_commit_file_path: &mut Option<String>,
        compare_commit_file: &mut Option<(String, Option<String>)>,
    ) {
        let cfiles_len = self.selection.selected_commit_files.len();
        let ctx = ui.ctx().clone();
        if self.active_keyboard_owner()
            == crate::state::actions::ActiveKeyboardOwner::CommitChangedFiles
            && !ctx.wants_keyboard_input()
            && !ctx.memory(|m| m.any_popup_open())
            && cfiles_len > 0
        {
            let (up, down, enter) = ctx.input_mut(|i| {
                (
                    i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                    i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                )
            });
            let cur = self
                .selection
                .selected_commit_file_path
                .as_deref()
                .and_then(|p| self.selection.selected_commit_files.iter().position(|f| f.path == p))
                .unwrap_or(0);
            if up || down {
                let next = if down {
                    (cur + 1).min(cfiles_len - 1)
                } else {
                    cur.saturating_sub(1)
                };
                *select_commit_file_path = Some(self.selection.selected_commit_files[next].path.clone());
            } else if enter && let Some(cf) = self.selection.selected_commit_files.get(cur) {
                *compare_commit_file = Some((cf.path.clone(), cf.orig_path.clone()));
            }
        }
        let _ = oid;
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

        let mut clicked_list = false;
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
                            clicked_list = true;
                            *compare_commit_file = Some((cf.path.clone(), cf.orig_path.clone()));
                        } else if resp.clicked() {
                            clicked_list = true;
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
        if clicked_list {
            self.focus_commit_changed_files(&ctx);
        }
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
