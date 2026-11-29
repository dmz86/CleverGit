use cg_core::WindowPerspective;
use eframe::egui::{self, Key};

use crate::app::CleverGitApp;

pub(crate) fn primary_mod_label_for(is_macos: bool) -> &'static str {
    if is_macos { "⌘" } else { "Ctrl+" }
}

pub(crate) fn format_primary_shortcut_for(is_macos: bool, key: &str) -> String {
    format!("{}{}", primary_mod_label_for(is_macos), key)
}

#[allow(dead_code)]
pub(crate) fn primary_mod_label() -> &'static str {
    primary_mod_label_for(cfg!(target_os = "macos"))
}

pub(crate) fn format_primary_shortcut(key: &str) -> String {
    format_primary_shortcut_for(cfg!(target_os = "macos"), key)
}

impl CleverGitApp {
    pub(crate) fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let mut trigger_refresh = false;
        let mut open_conflict = false;
        let mut open_clone = false;
        let mut persp_changed = false;
        let mut save_conflict = false;
        let mut conflict_undo = false;
        let mut conflict_redo = false;
        let mut open_search = false;
        let mut close_search = false;

        let conflict_active = self.config.active_perspective == WindowPerspective::ConflictSolver
            || self.conflict.show_conflict_solver_window;
        let wants_kb = ctx.wants_keyboard_input();
        let inline_editor_focused = self
            .conflict
            .inline_editor_widget_id
            .is_some_and(|id| ctx.memory(|m| m.focused() == Some(id)));

        ctx.input_mut(|i| {
            let primary = i.modifiers.ctrl || i.modifiers.command;
            if primary && i.key_pressed(Key::P) {
                self.modals.show_command_palette = !self.modals.show_command_palette;
                if self.modals.show_command_palette {
                    self.modals.command_palette_selected_idx = 0;
                }
            }
            if !wants_kb && primary && i.modifiers.shift && i.key_pressed(Key::O) {
                open_clone = true;
            }
            if !wants_kb && primary && i.key_pressed(Key::Comma) {
                self.modals.show_settings_modal = true;
            }
            if primary && (!wants_kb || inline_editor_focused) && i.key_pressed(Key::S) && conflict_active {
                save_conflict = true;
            }
            if primary && (!wants_kb || inline_editor_focused) && conflict_active {
                let redo_pressed =
                    i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::Z)
                        || i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, Key::Z)
                        || i.consume_key(egui::Modifiers::COMMAND, Key::Y)
                        || i.consume_key(egui::Modifiers::CTRL, Key::Y);
                if redo_pressed {
                    conflict_redo = true;
                } else if i.consume_key(egui::Modifiers::COMMAND, Key::Z)
                    || i.consume_key(egui::Modifiers::CTRL, Key::Z)
                {
                    conflict_undo = true;
                }
            }
            if primary && i.key_pressed(Key::F) {
                open_search = true;
            }
            if i.key_pressed(Key::Escape)
                && self.modals.confirm_dialog.is_none()
                && !self.modals.show_command_palette
            {
                close_search = true;
            }
            if !wants_kb && (i.key_pressed(Key::F5) || (primary && i.key_pressed(Key::R))) {
                trigger_refresh = true;
            }
            if !wants_kb && i.modifiers.alt {
                if i.key_pressed(Key::Num1) {
                    self.config.active_perspective = WindowPerspective::WorkingTree;
                    persp_changed = true;
                } else if i.key_pressed(Key::Num2) {
                    self.config.active_perspective = WindowPerspective::LogGraph;
                    persp_changed = true;
                } else if i.key_pressed(Key::Num3) {
                    self.config.active_perspective = WindowPerspective::Standard;
                    persp_changed = true;
                } else if i.key_pressed(Key::Num4) {
                    open_conflict = true;
                } else if i.key_pressed(Key::Num5) {
                    self.config.active_perspective = WindowPerspective::DeepGit;
                    persp_changed = true;
                } else if i.key_pressed(Key::Num6) {
                    self.config.active_perspective = WindowPerspective::Hosting;
                    persp_changed = true;
                }
            }
        });

        self.apply_shortcut_side_effects(
            ctx,
            persp_changed,
            open_clone,
            open_conflict,
            save_conflict,
            conflict_undo,
            conflict_redo,
            open_search,
            close_search,
            trigger_refresh,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_shortcut_side_effects(
        &mut self,
        ctx: &egui::Context,
        persp_changed: bool,
        open_clone: bool,
        open_conflict: bool,
        save_conflict: bool,
        conflict_undo: bool,
        conflict_redo: bool,
        open_search: bool,
        close_search: bool,
        trigger_refresh: bool,
    ) {
        if persp_changed {
            self.hydrate_active_perspective(ctx);
            self.mark_config_dirty(ctx);
        }
        if open_clone {
            self.open_clone_wizard(ctx);
        }
        if open_conflict {
            let sel = self.selection.selected_file_path.clone();
            self.open_conflict_solver_window(ctx, sel.as_deref());
        }
        if save_conflict {
            self.save_resolved_conflict_to_repo(ctx);
        }
        if conflict_undo && self.conflict.undo_edit() {
            self.modals.status_toast = self.config.i18n().cs_undo.to_string();
            self.modals.toast_is_error = false;
        }
        if conflict_redo && self.conflict.redo_edit() {
            self.modals.status_toast = self.config.i18n().cs_redo.to_string();
            self.modals.toast_is_error = false;
        }
        if open_search {
            match self.config.active_perspective {
                WindowPerspective::WorkingTree | WindowPerspective::Standard => {
                    self.selection.diff_search.open_and_focus();
                }
                WindowPerspective::LogGraph => {
                    self.selection.commit_diff_search.open_and_focus();
                }
                WindowPerspective::DeepGit => {
                    self.selection.blame_search.open_and_focus();
                }
                _ => {}
            }
        }
        if close_search {
            match self.config.active_perspective {
                WindowPerspective::WorkingTree | WindowPerspective::Standard
                    if self.selection.diff_search.open =>
                {
                    self.selection.diff_search.close();
                }
                WindowPerspective::LogGraph if self.selection.commit_diff_search.open => {
                    self.selection.commit_diff_search.close();
                }
                WindowPerspective::DeepGit if self.selection.blame_search.open => {
                    self.selection.blame_search.close();
                }
                _ => {}
            }
        }
        if trigger_refresh {
            self.request_refresh_repository(ctx);
            self.modals.status_toast = self.config.i18n().status_refreshing_repo.to_string();
        }
    }
}
