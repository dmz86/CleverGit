use cg_core::{KeyChord, ShortcutAction, ShortcutKey, WindowPerspective, WorkspaceConfig};
use eframe::egui::{self, Key, Modifiers};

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

#[allow(dead_code)]
pub(crate) fn format_action_shortcut(cfg: &WorkspaceConfig, action: ShortcutAction) -> String {
    cfg.keybindings.get(action).format_display()
}

pub(crate) fn shortcut_key_to_egui(sk: ShortcutKey) -> Key {
    match sk {
        ShortcutKey::A => Key::A,
        ShortcutKey::B => Key::B,
        ShortcutKey::C => Key::C,
        ShortcutKey::D => Key::D,
        ShortcutKey::E => Key::E,
        ShortcutKey::F => Key::F,
        ShortcutKey::G => Key::G,
        ShortcutKey::H => Key::H,
        ShortcutKey::I => Key::I,
        ShortcutKey::J => Key::J,
        ShortcutKey::K => Key::K,
        ShortcutKey::L => Key::L,
        ShortcutKey::M => Key::M,
        ShortcutKey::N => Key::N,
        ShortcutKey::O => Key::O,
        ShortcutKey::P => Key::P,
        ShortcutKey::Q => Key::Q,
        ShortcutKey::R => Key::R,
        ShortcutKey::S => Key::S,
        ShortcutKey::T => Key::T,
        ShortcutKey::U => Key::U,
        ShortcutKey::V => Key::V,
        ShortcutKey::W => Key::W,
        ShortcutKey::X => Key::X,
        ShortcutKey::Y => Key::Y,
        ShortcutKey::Z => Key::Z,
        ShortcutKey::Num0 => Key::Num0,
        ShortcutKey::Num1 => Key::Num1,
        ShortcutKey::Num2 => Key::Num2,
        ShortcutKey::Num3 => Key::Num3,
        ShortcutKey::Num4 => Key::Num4,
        ShortcutKey::Num5 => Key::Num5,
        ShortcutKey::Num6 => Key::Num6,
        ShortcutKey::Num7 => Key::Num7,
        ShortcutKey::Num8 => Key::Num8,
        ShortcutKey::Num9 => Key::Num9,
        ShortcutKey::F1 => Key::F1,
        ShortcutKey::F2 => Key::F2,
        ShortcutKey::F3 => Key::F3,
        ShortcutKey::F4 => Key::F4,
        ShortcutKey::F5 => Key::F5,
        ShortcutKey::F6 => Key::F6,
        ShortcutKey::F7 => Key::F7,
        ShortcutKey::F8 => Key::F8,
        ShortcutKey::F9 => Key::F9,
        ShortcutKey::F10 => Key::F10,
        ShortcutKey::F11 => Key::F11,
        ShortcutKey::F12 => Key::F12,
        ShortcutKey::Plus => Key::Plus,
        ShortcutKey::Equals => Key::Equals,
        ShortcutKey::Minus => Key::Minus,
        ShortcutKey::Comma => Key::Comma,
        ShortcutKey::Period => Key::Period,
        ShortcutKey::Slash => Key::Slash,
        ShortcutKey::Backslash => Key::Backslash,
        ShortcutKey::Semicolon => Key::Semicolon,
        ShortcutKey::Quote => Key::Quote,
        ShortcutKey::OpenBracket => Key::OpenBracket,
        ShortcutKey::CloseBracket => Key::CloseBracket,
        ShortcutKey::Space => Key::Space,
        ShortcutKey::Enter => Key::Enter,
        ShortcutKey::Tab => Key::Tab,
        ShortcutKey::Backspace => Key::Backspace,
        ShortcutKey::Delete => Key::Delete,
        ShortcutKey::Home => Key::Home,
        ShortcutKey::End => Key::End,
        ShortcutKey::PageUp => Key::PageUp,
        ShortcutKey::PageDown => Key::PageDown,
        ShortcutKey::ArrowUp => Key::ArrowUp,
        ShortcutKey::ArrowDown => Key::ArrowDown,
        ShortcutKey::ArrowLeft => Key::ArrowLeft,
        ShortcutKey::ArrowRight => Key::ArrowRight,
    }
}

pub(crate) fn egui_key_to_shortcut_key(k: Key) -> Option<ShortcutKey> {
    ShortcutKey::all()
        .iter()
        .copied()
        .find(|&sk| shortcut_key_to_egui(sk) == k)
}

pub(crate) fn chord_pressed(i: &egui::InputState, chord: KeyChord) -> bool {
    let primary = i.modifiers.ctrl || i.modifiers.command;
    primary == chord.primary
        && i.modifiers.shift == chord.shift
        && i.modifiers.alt == chord.alt
        && i.key_pressed(shortcut_key_to_egui(chord.key))
}

fn consume_chord(i: &mut egui::InputState, chord: KeyChord) -> bool {
    let k = shortcut_key_to_egui(chord.key);
    if chord.primary {
        let m_cmd = Modifiers {
            command: true,
            shift: chord.shift,
            alt: chord.alt,
            ..Default::default()
        };
        let m_ctrl = Modifiers {
            ctrl: true,
            shift: chord.shift,
            alt: chord.alt,
            ..Default::default()
        };
        let m_both = Modifiers {
            ctrl: true,
            command: true,
            shift: chord.shift,
            alt: chord.alt,
            ..Default::default()
        };
        i.consume_key(m_both, k) || i.consume_key(m_cmd, k) || i.consume_key(m_ctrl, k)
    } else {
        let m = Modifiers {
            shift: chord.shift,
            alt: chord.alt,
            ..Default::default()
        };
        i.consume_key(m, k)
    }
}

#[derive(Default)]
struct ShortcutEffects {
    persp_changed: bool,
    open_clone: bool,
    open_conflict: bool,
    save_conflict: bool,
    conflict_undo: bool,
    conflict_redo: bool,
    undo_git: bool,
    open_search: bool,
    close_search: bool,
    trigger_refresh: bool,
    focus_command_palette: bool,
    zoom_delta: Option<f32>,
    zoom_reset: bool,
}

impl CleverGitApp {
    pub(crate) fn has_blocking_modal_for_git_undo(&self) -> bool {
        self.modals.confirm_dialog.is_some()
            || self.modals.show_settings_modal
            || self.clone_wizard.show_clone_wizard
            || self.modals.show_command_palette
            || self.modals.show_branch_modal
            || self.modals.show_tag_modal
            || self.modals.show_reword_head_modal
            || self.modals.show_stash_modal
            || self.modals.show_gitflow_modal
            || self.modals.show_index_editor_modal
            || self.modals.show_command_console_modal
            || self.modals.file_compare.open
            || self.modals.workflows.merge.open
            || self.modals.workflows.rebase.open
            || self.modals.workflows.interactive_rebase.open
            || self.modals.workflows.git_flow.open
            || self.modals.workflows.repo_managers.open
            || self.parity.feature_flow_open
            || self.parity.lfs_modal_open
            || self.parity.gerrit_modal_open
            || self.parity.reword_modal_open
            || self.parity.jira_picker_open
            || self.parity.jira_resolve_modal_open
            || self.parity.custom_ai_result_open
            || self.parity.agents_modal_open
            || self.modals.stacks.open
            || self.modals.ssh_keys.open
            || self.modals.monorepo_scale.open
            || self.modals.patch_dialog.open
            || self.parity.pending_commit_drop.is_some()
    }

    pub(crate) fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.modals.kb_capturing_action.is_some() {
            if self.modals.show_settings_modal
                && self.modals.selected_pref_page == crate::state::PreferencePage::Keybindings
            {
                return;
            }
            self.modals.kb_capturing_action = None;
        }
        let mut fx = ShortcutEffects::default();
        let conflict_active = self.config.active_perspective == WindowPerspective::ConflictSolver;
        let wants_kb = ctx.wants_keyboard_input();
        let inline_editor_focused = self
            .conflict
            .inline_editor_widget_id
            .is_some_and(|id| ctx.memory(|m| m.focused() == Some(id)));
        let palette_detached = ctx
            .data(|d| d.get_temp::<bool>(egui::Id::new("cg_cmd_palette_detached")))
            .unwrap_or(false);
        let palette_te_id =
            ctx.data(|d| d.get_temp::<egui::Id>(egui::Id::new("cg_cmd_palette_te_id")));
        let palette_focused = !palette_detached
            && palette_te_id.is_some_and(|id| ctx.memory(|m| m.focused() == Some(id)));
        let kb = self.config.keybindings.clone();

        ctx.input_mut(|i| {
            let primary = i.modifiers.ctrl || i.modifiers.command;
            if chord_pressed(i, kb.get(ShortcutAction::CommandPalette)) {
                if !self.modals.show_command_palette {
                    self.modals.show_command_palette = true;
                    self.modals.command_palette_query.clear();
                    self.modals.command_palette_selected_idx = 0;
                } else if !palette_focused {
                    fx.focus_command_palette = true;
                } else {
                    self.modals.show_command_palette = false;
                    self.modals.command_palette_query.clear();
                }
            }
            if !wants_kb && chord_pressed(i, kb.get(ShortcutAction::OpenCloneWizard)) {
                fx.open_clone = true;
            }
            if !wants_kb && chord_pressed(i, kb.get(ShortcutAction::OpenPreferences)) {
                self.modals.show_settings_modal = true;
            }
            if (!wants_kb || inline_editor_focused)
                && conflict_active
                && chord_pressed(i, kb.get(ShortcutAction::SaveConflict))
            {
                fx.save_conflict = true;
            }
            if (!wants_kb || inline_editor_focused) && conflict_active {
                let redo_chord = kb.get(ShortcutAction::ConflictRedo);
                let redo_fallback = redo_chord == ShortcutAction::ConflictRedo.default_chord()
                    && (i.consume_key(Modifiers::COMMAND, Key::Y)
                        || i.consume_key(Modifiers::CTRL, Key::Y));
                if consume_chord(i, redo_chord) || redo_fallback {
                    fx.conflict_redo = true;
                } else if consume_chord(i, kb.get(ShortcutAction::ConflictUndo)) {
                    fx.conflict_undo = true;
                }
            } else if !conflict_active
                && !wants_kb
                && !self.has_blocking_modal_for_git_undo()
                && consume_chord(i, kb.get(ShortcutAction::UndoGit))
            {
                fx.undo_git = true;
            }

            if chord_pressed(i, kb.get(ShortcutAction::FindInDiff)) {
                fx.open_search = true;
            }
            if i.key_pressed(Key::Escape)
                && self.modals.confirm_dialog.is_none()
                && !self.modals.show_command_palette
            {
                fx.close_search = true;
            }
            let refresh_chord = kb.get(ShortcutAction::RefreshRepo);
            if !wants_kb
                && (chord_pressed(i, refresh_chord)
                    || (refresh_chord == ShortcutAction::RefreshRepo.default_chord()
                        && primary
                        && i.key_pressed(Key::R)))
            {
                fx.trigger_refresh = true;
            }

            self.handle_perspective_and_zoom_inputs(i, wants_kb, &kb, &mut fx);
        });

        self.apply_shortcut_side_effects(ctx, fx);
    }

    fn handle_perspective_and_zoom_inputs(
        &mut self,
        i: &egui::InputState,
        wants_kb: bool,
        kb: &cg_core::KeybindingsConfig,
        fx: &mut ShortcutEffects,
    ) {
        if !wants_kb {
            if chord_pressed(i, kb.get(ShortcutAction::PerspectiveWorkingTree)) {
                self.config.active_perspective = WindowPerspective::WorkingTree;
                fx.persp_changed = true;
            } else if chord_pressed(i, kb.get(ShortcutAction::PerspectiveLogGraph)) {
                self.config.active_perspective = WindowPerspective::LogGraph;
                fx.persp_changed = true;
            } else if chord_pressed(i, kb.get(ShortcutAction::PerspectiveStandard)) {
                self.config.active_perspective = WindowPerspective::Standard;
                fx.persp_changed = true;
            } else if chord_pressed(i, kb.get(ShortcutAction::PerspectiveConflictSolver)) {
                fx.open_conflict = true;
            } else if chord_pressed(i, kb.get(ShortcutAction::PerspectiveDeepGit)) {
                self.config.active_perspective = WindowPerspective::DeepGit;
                fx.persp_changed = true;
            } else if chord_pressed(i, kb.get(ShortcutAction::PerspectiveHosting)) {
                self.config.active_perspective = WindowPerspective::Hosting;
                fx.persp_changed = true;
            }
        }

        let primary = i.modifiers.ctrl || i.modifiers.command;
        let zoom_in_chord = kb.get(ShortcutAction::ZoomIn);
        let zoom_out_chord = kb.get(ShortcutAction::ZoomOut);
        let zoom_reset_chord = kb.get(ShortcutAction::ZoomReset);

        if (!wants_kb || zoom_in_chord.primary || zoom_in_chord.alt)
            && (chord_pressed(i, zoom_in_chord)
                || (zoom_in_chord == ShortcutAction::ZoomIn.default_chord()
                    && primary
                    && !i.modifiers.alt
                    && (i.key_pressed(Key::Plus)
                        || (i.modifiers.shift && i.key_pressed(Key::Equals)))))
        {
            fx.zoom_delta = Some(0.1);
        } else if (!wants_kb || zoom_out_chord.primary || zoom_out_chord.alt)
            && chord_pressed(i, zoom_out_chord)
        {
            fx.zoom_delta = Some(-0.1);
        } else if (!wants_kb || zoom_reset_chord.primary || zoom_reset_chord.alt)
            && chord_pressed(i, zoom_reset_chord)
        {
            fx.zoom_reset = true;
        }
    }

    fn apply_shortcut_side_effects(&mut self, ctx: &egui::Context, fx: ShortcutEffects) {
        if fx.persp_changed {
            self.hydrate_active_perspective(ctx);
            self.mark_config_dirty(ctx);
        }
        if fx.focus_command_palette {
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("cg_cmd_palette_req_focus"), true));
        }
        if fx.open_clone {
            self.open_clone_wizard(ctx);
        }
        if fx.open_conflict {
            let sel = self.selection.selected_file_path.clone();
            self.open_conflict_solver_window(ctx, sel.as_deref());
        }
        if fx.save_conflict {
            self.save_resolved_conflict_to_repo(ctx);
        }
        if fx.conflict_undo && self.conflict.undo_edit() {
            self.modals.status_toast = self.config.i18n().cs_undo.to_string();
            self.modals.toast_is_error = false;
        }
        if fx.conflict_redo && self.conflict.redo_edit() {
            self.modals.status_toast = self.config.i18n().cs_redo.to_string();
            self.modals.toast_is_error = false;
        }
        if fx.undo_git {
            self.trigger_undo_git_shortcut(ctx);
        }
        if fx.open_search {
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
                WindowPerspective::ConflictSolver => {
                    self.conflict.search.open_and_focus();
                }
                _ => {}
            }
        }
        if fx.close_search {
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
                WindowPerspective::ConflictSolver if self.conflict.search.open => {
                    self.conflict.search.close();
                }
                _ => {}
            }
        }
        if fx.trigger_refresh {
            self.request_refresh_repository(ctx);
            self.modals.status_toast = self.config.i18n().status_refreshing_repo.to_string();
        }
        if fx.zoom_reset {
            self.set_ui_zoom(ctx, cg_core::DEFAULT_UI_ZOOM);
        } else if let Some(delta) = fx.zoom_delta {
            self.set_ui_zoom(ctx, self.config.ui_zoom + delta);
        }
    }

    pub(crate) fn trigger_undo_git_shortcut(&mut self, ctx: &egui::Context) {
        self.trigger_git_undo(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_key_to_egui_roundtrips_all_variants() {
        for &sk in ShortcutKey::all() {
            let ek = shortcut_key_to_egui(sk);
            assert_eq!(egui_key_to_shortcut_key(ek), Some(sk));
        }
    }

    #[test]
    fn zoom_shortcut_triggers_and_clamps_ui_zoom() {
        let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
        let ctx = egui::Context::default();
        let ctrl = Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        let _ = ctx.run(
            egui::RawInput {
                modifiers: ctrl,
                events: vec![egui::Event::Key {
                    key: Key::Plus,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: ctrl,
                }],
                ..Default::default()
            },
            |c| app.handle_shortcuts(c),
        );
        assert!((app.config.ui_zoom - 1.1).abs() < 0.01);

        let _ = ctx.run(
            egui::RawInput {
                modifiers: ctrl,
                events: vec![egui::Event::Key {
                    key: Key::Num0,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: ctrl,
                }],
                ..Default::default()
            },
            |c| app.handle_shortcuts(c),
        );
        assert!((app.config.ui_zoom - 1.0).abs() < 0.01);
    }

    #[test]
    fn ctrl_z_defers_to_text_edit_and_triggers_global_undo_when_unfocused() {
        let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
        let ctx = egui::Context::default();
        let ctrl = Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };

        let mut text = String::from("hello");
        let _ = ctx.run(
            egui::RawInput {
                modifiers: ctrl,
                events: vec![egui::Event::Key {
                    key: Key::Z,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: ctrl,
                }],
                ..Default::default()
            },
            |c| {
                egui::CentralPanel::default().show(c, |ui| {
                    let resp = ui.text_edit_singleline(&mut text);
                    resp.request_focus();
                });
                app.handle_shortcuts(c);
            },
        );
        assert_ne!(
            app.modals.status_toast,
            app.config.i18n().undo_nothing_to_undo
        );

        let _ = ctx.run(
            egui::RawInput {
                modifiers: ctrl,
                events: vec![egui::Event::Key {
                    key: Key::Z,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: ctrl,
                }],
                ..Default::default()
            },
            |c| {
                c.memory_mut(|m| {
                    if let Some(f) = m.focused() {
                        m.surrender_focus(f);
                    }
                });
                app.handle_shortcuts(c);
            },
        );
        assert_eq!(
            app.modals.status_toast,
            app.config.i18n().undo_nothing_to_undo
        );
    }

    #[test]
    fn kb_capture_guard_resets_when_prefs_closed_or_page_switched() {
        let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
        let ctx = egui::Context::default();
        let ctrl = Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };

        // Suppressed while Preferences is open on the Keybindings page
        app.modals.kb_capturing_action = Some(ShortcutAction::OpenPreferences);
        app.modals.show_settings_modal = true;
        app.modals.selected_pref_page = crate::state::PreferencePage::Keybindings;
        let _ = ctx.run(
            egui::RawInput {
                modifiers: ctrl,
                events: vec![egui::Event::Key {
                    key: Key::Plus,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: ctrl,
                }],
                ..Default::default()
            },
            |c| app.handle_shortcuts(c),
        );
        assert_eq!(
            app.modals.kb_capturing_action,
            Some(ShortcutAction::OpenPreferences)
        );
        assert!((app.config.ui_zoom - 1.0).abs() < 0.01);

        // Switching away from Keybindings resets capture and allows Ctrl++
        app.modals.selected_pref_page = crate::state::PreferencePage::AppearanceLanguage;
        let _ = ctx.run(
            egui::RawInput {
                modifiers: ctrl,
                events: vec![egui::Event::Key {
                    key: Key::Plus,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: ctrl,
                }],
                ..Default::default()
            },
            |c| app.handle_shortcuts(c),
        );
        assert!(app.modals.kb_capturing_action.is_none());
        assert!((app.config.ui_zoom - 1.1).abs() < 0.01);

        // Re-arm with Preferences closed: Ctrl+, resets capture and reopens Preferences
        app.modals.kb_capturing_action = Some(ShortcutAction::OpenPreferences);
        app.modals.show_settings_modal = false;
        let _ = ctx.run(
            egui::RawInput {
                modifiers: ctrl,
                events: vec![egui::Event::Key {
                    key: Key::Comma,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: ctrl,
                }],
                ..Default::default()
            },
            |c| app.handle_shortcuts(c),
        );
        assert!(app.modals.kb_capturing_action.is_none());
        assert!(app.modals.show_settings_modal);
    }

    #[test]
    fn undo_git_blocked_when_settings_or_clone_modal_open() {
        let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
        let ctx = egui::Context::default();
        let ctrl = Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        app.modals.status_toast = "initial".to_string();

        app.modals.show_settings_modal = true;
        let _ = ctx.run(
            egui::RawInput {
                modifiers: ctrl,
                events: vec![egui::Event::Key {
                    key: Key::Z,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: ctrl,
                }],
                ..Default::default()
            },
            |c| app.handle_shortcuts(c),
        );
        assert_eq!(app.modals.status_toast, "initial");

        app.modals.show_settings_modal = false;
        app.clone_wizard.show_clone_wizard = true;
        let _ = ctx.run(
            egui::RawInput {
                modifiers: ctrl,
                events: vec![egui::Event::Key {
                    key: Key::Z,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: ctrl,
                }],
                ..Default::default()
            },
            |c| app.handle_shortcuts(c),
        );
        assert_eq!(app.modals.status_toast, "initial");

        app.clone_wizard.show_clone_wizard = false;
        let _ = ctx.run(
            egui::RawInput {
                modifiers: ctrl,
                events: vec![egui::Event::Key {
                    key: Key::Z,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: ctrl,
                }],
                ..Default::default()
            },
            |c| app.handle_shortcuts(c),
        );
        assert_eq!(
            app.modals.status_toast,
            app.config.i18n().undo_nothing_to_undo
        );
    }

    #[test]
    fn undo_git_blocked_when_patch_dialog_open() {
        let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
        let ctx = egui::Context::default();
        let ctrl = Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        app.modals.status_toast = "initial".to_string();
        app.modals.patch_dialog.open = true;

        let _ = ctx.run(
            egui::RawInput {
                modifiers: ctrl,
                events: vec![egui::Event::Key {
                    key: Key::Z,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: ctrl,
                }],
                ..Default::default()
            },
            |c| app.handle_shortcuts(c),
        );
        assert_eq!(app.modals.status_toast, "initial");
    }

    #[test]
    fn sticky_conflict_solver_flag_does_not_hijack_ctrl_z_outside_conflict_perspective() {
        let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
        app.config.active_perspective = WindowPerspective::WorkingTree;
        app.conflict.show_conflict_solver_window = true;
        let ctx = egui::Context::default();
        let ctrl = Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        let _ = ctx.run(
            egui::RawInput {
                modifiers: ctrl,
                events: vec![egui::Event::Key {
                    key: Key::Z,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: ctrl,
                }],
                ..Default::default()
            },
            |c| app.handle_shortcuts(c),
        );
        assert_eq!(
            app.modals.status_toast,
            app.config.i18n().undo_nothing_to_undo
        );
    }
}
