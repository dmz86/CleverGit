pub mod ai_result_window;
pub mod clone_wizard;
pub mod coding_agents;
pub mod dialogs;
pub mod file_compare;
pub mod git_dialogs;
pub mod git_flow;
pub mod lfs_modal;
pub mod merge_rebase;
pub mod monorepo_scale;
pub mod parity_modals;
pub mod patch_dialog;
pub mod preferences;
pub mod repo_managers;
pub mod ssh_keys;
pub mod stacks_modal;

use crate::app::CleverGitApp;
use crate::theme::palette::{panel_border_color, to_color32};

pub(crate) struct DetachedDialogSpec<'a> {
    pub(crate) id: &'static str,
    pub(crate) title: &'a str,
    pub(crate) default_size: [f32; 2],
    pub(crate) min_size: [f32; 2],
    pub(crate) embedded_max_size: Option<[f32; 2]>,
    pub(crate) resizable: bool,
    pub(crate) show_close_x: bool,
}

pub(crate) fn dialog_frame_colors(palette: &cg_core::ThemePalette) -> (egui::Color32, egui::Color32) {
    (to_color32(palette.bg_primary), panel_border_color(palette))
}

/// Render a CleverGit dialog inside its own detached native OS window (`show_viewport_immediate`),
/// falling back to an embedded `egui::Window` only under headless `ViewportClass::Embedded` test harnesses.
pub(crate) fn show_detached_dialog<F>(
    ctx: &egui::Context,
    colors: (egui::Color32, egui::Color32),
    spec: DetachedDialogSpec<'_>,
    open: &mut bool,
    mut add_contents: F,
) where
    F: FnMut(&egui::Context, &mut egui::Ui),
{
    let open_seq_id = egui::Id::new(("cg_vp_open_seq", spec.id));
    if !*open {
        ctx.data_mut(|d| d.remove::<u64>(open_seq_id));
        return;
    }
    let frame_seq = ctx
        .data(|d| d.get_temp::<u64>(egui::Id::new("cg_modals_frame_seq")))
        .unwrap_or(0);
    let (bg_col, border_col) = colors;
    let viewport_id = egui::ViewportId::from_hash_of(("cg_detached_dialog_vp", spec.id));
    let os_title = format!("{} - CleverGit", spec.title);
    let builder = egui::ViewportBuilder::default()
        .with_title(os_title)
        .with_app_id("clevergit")
        .with_icon(crate::icons::shared_app_icon())
        .with_inner_size(spec.default_size)
        .with_min_inner_size(spec.min_size)
        .with_resizable(spec.resizable);

    ctx.show_viewport_immediate(viewport_id, builder, |vp_ctx, class| {
        let close_req = vp_ctx.input(|i| i.viewport().close_requested());
        let esc_close = !vp_ctx.memory(|m| m.any_popup_open())
            && vp_ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if close_req || esc_close {
            *open = false;
            vp_ctx.data_mut(|d| d.remove::<u64>(open_seq_id));
            return;
        }
        let prev_seq = vp_ctx.data(|d| d.get_temp::<u64>(open_seq_id));
        let was_open = if frame_seq > 0 {
            prev_seq == Some(frame_seq.wrapping_sub(1))
        } else {
            prev_seq.is_some()
        };
        vp_ctx.data_mut(|d| d.insert_temp(open_seq_id, frame_seq));
        if !was_open {
            vp_ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }

        if class == egui::ViewportClass::Embedded {
            let mut win = egui::Window::new(spec.title)
                .id(egui::Id::new(spec.id))
                .collapsible(false)
                .resizable(spec.resizable)
                .default_size(spec.default_size)
                .min_size(spec.min_size)
                .frame(
                    egui::Frame::window(&vp_ctx.style())
                        .fill(bg_col)
                        .stroke(egui::Stroke::new(1.0, border_col)),
                );
            if let Some(max_s) = spec.embedded_max_size {
                win = win.max_size(max_s);
            }
            let mut is_open = *open;
            if spec.show_close_x {
                win = win.open(&mut is_open);
            }
            win.show(vp_ctx, |ui| {
                add_contents(vp_ctx, ui);
            });
            if spec.show_close_x && !is_open {
                *open = false;
                vp_ctx.data_mut(|d| d.remove::<u64>(open_seq_id));
            }
            return;
        }

        let self_scrolling = matches!(
            spec.id,
            "cg_command_console_modal"
                | "cg_command_palette_modal"
                | "cg_index_editor_modal"
                | "cg_interactive_rebase_modal"
                | "cg_ssh_key_manager_modal"
                | "cg_monorepo_scale_modal"
                | "cg_stacks_modal_window"
        );
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(bg_col)
                    .inner_margin(egui::Margin::symmetric(14, 12)),
            )
            .show(vp_ctx, |ui| {
                if self_scrolling {
                    add_contents(vp_ctx, ui);
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt((spec.id, "vp_scroll"))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            add_contents(vp_ctx, ui);
                        });
                }
            });
    });
}

impl CleverGitApp {
    pub(crate) fn render_modal_inline_error_strip(&mut self, ui: &mut egui::Ui) {
        if !self.modals.toast_is_error || self.modals.status_toast.is_empty() {
            return;
        }
        let tr = self.config.i18n();
        let err_col = to_color32(self.palette.diff_del_fg);
        let mut dismiss = false;
        egui::Frame::NONE
            .fill(err_col.gamma_multiply(0.12))
            .stroke(egui::Stroke::new(1.0, err_col.gamma_multiply(0.55)))
            .corner_radius(egui::CornerRadius::same(5))
            .inner_margin(egui::Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(&self.modals.status_toast).size(11.5).color(err_col));
                    if ui.small_button(tr.cs_dismiss).clicked() {
                        dismiss = true;
                    }
                });
            });
        ui.add_space(4.0);
        if dismiss {
            self.modals.status_toast.clear();
            self.modals.toast_is_error = false;
        }
    }

    pub(crate) fn render_modals(&mut self, ctx: &egui::Context) {
        ctx.data_mut(|d| {
            let seq = d
                .get_temp::<u64>(egui::Id::new("cg_modals_frame_seq"))
                .unwrap_or(0)
                .wrapping_add(1);
            d.insert_temp(egui::Id::new("cg_modals_frame_seq"), seq);
        });
        if self.modals.show_index_editor_modal {
            self.render_index_editor_modal(ctx);
        }
        if self.modals.show_command_console_modal {
            self.render_command_console_modal(ctx);
        }
        if self.modals.show_command_palette {
            self.render_command_palette_modal(ctx);
        } else {
            ctx.data_mut(|d| {
                d.insert_temp(egui::Id::new("cg_cmd_palette_was_open"), false);
                d.insert_temp(egui::Id::new("cg_cmd_palette_req_focus"), false);
            });
        }
        if self.modals.show_branch_modal {
            self.render_branch_modal(ctx);
        }
        if self.modals.show_tag_modal {
            self.render_tag_modal(ctx);
        }
        if self.modals.show_reword_head_modal {
            self.render_reword_head_modal(ctx);
        }
        if self.modals.show_stash_modal {
            self.render_stash_modal(ctx);
        }
        if self.modals.workflows.merge.open {
            self.render_merge_options_modal(ctx);
        }
        if self.modals.workflows.rebase.open {
            self.render_rebase_options_modal(ctx);
        }
        if self.modals.workflows.interactive_rebase.open {
            self.render_interactive_rebase_modal(ctx);
        }
        if self.modals.workflows.git_flow.open {
            self.render_git_flow_modal(ctx);
        }
        if self.modals.workflows.repo_managers.open {
            self.render_repo_managers_modal(ctx);
        }
        if self.modals.show_settings_modal {
            self.render_preferences_window(ctx);
        }
        if self.clone_wizard.show_clone_wizard {
            self.render_clone_wizard_window(ctx);
        }
        self.render_file_compare_modal(ctx);
        self.render_patch_dialog_modal(ctx);
        self.render_parity_modals(ctx);
        self.render_stacks_modal(ctx);
        self.render_ssh_keys_modal(ctx);
        self.render_monorepo_scale_modal(ctx);
        self.render_confirm_dialog(ctx);
    }
}

#[cfg(test)]
mod detached_dialog_tests {
    use super::*;

    #[test]
    fn show_detached_dialog_renders_and_closes_on_escape() {
        let ctx = egui::Context::default();
        let colors = dialog_frame_colors(&cg_core::ThemePalette::dark());
        let mut open = false;
        let mut rendered = false;

        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            show_detached_dialog(
                ctx,
                colors,
                DetachedDialogSpec {
                    id: "test_detached_dialog",
                    title: "Detached Test",
                    default_size: [420.0, 240.0],
                    min_size: [320.0, 180.0],
                    embedded_max_size: None,
                    resizable: true,
                    show_close_x: true,
                },
                &mut open,
                |_vp_ctx, ui| {
                    rendered = true;
                    ui.label("Dialog body");
                },
            );
        });
        assert!(!rendered, "closed dialog must not invoke body");

        open = true;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            show_detached_dialog(
                ctx,
                colors,
                DetachedDialogSpec {
                    id: "test_detached_dialog",
                    title: "Detached Test",
                    default_size: [420.0, 240.0],
                    min_size: [320.0, 180.0],
                    embedded_max_size: None,
                    resizable: true,
                    show_close_x: true,
                },
                &mut open,
                |_vp_ctx, ui| {
                    rendered = true;
                    ui.label("Dialog body");
                },
            );
        });
        assert!(rendered, "open dialog must render body");
        assert!(open);

        let esc_input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let _ = ctx.run(esc_input, |ctx| {
            show_detached_dialog(
                ctx,
                colors,
                DetachedDialogSpec {
                    id: "test_detached_dialog",
                    title: "Detached Test",
                    default_size: [420.0, 240.0],
                    min_size: [320.0, 180.0],
                    embedded_max_size: None,
                    resizable: true,
                    show_close_x: true,
                },
                &mut open,
                |_vp_ctx, ui| {
                    ui.label("Dialog body");
                },
            );
        });
        assert!(!open, "Escape key must close detached dialog");
    }

    #[test]
    fn show_detached_dialog_ignores_escape_while_popup_open() {
        let ctx = egui::Context::default();
        let colors = dialog_frame_colors(&cg_core::ThemePalette::dark());
        let popup_id = egui::Id::new("test_combo_popup");
        let mut open = true;

        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            ctx.memory_mut(|m| m.open_popup(popup_id));
            show_detached_dialog(
                ctx,
                colors,
                DetachedDialogSpec {
                    id: "test_popup_guard_dialog",
                    title: "Popup Guard",
                    default_size: [420.0, 240.0],
                    min_size: [320.0, 180.0],
                    embedded_max_size: None,
                    resizable: true,
                    show_close_x: true,
                },
                &mut open,
                |_vp_ctx, ui| {
                    ui.label("Body");
                },
            );
        });
        assert!(open);

        let esc_input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let _ = ctx.run(esc_input.clone(), |ctx| {
            show_detached_dialog(
                ctx,
                colors,
                DetachedDialogSpec {
                    id: "test_popup_guard_dialog",
                    title: "Popup Guard",
                    default_size: [420.0, 240.0],
                    min_size: [320.0, 180.0],
                    embedded_max_size: None,
                    resizable: true,
                    show_close_x: true,
                },
                &mut open,
                |_vp_ctx, ui| {
                    ui.label("Body");
                },
            );
        });
        assert!(open, "Escape must not close dialog while a popup is open");

        let _ = ctx.run(esc_input, |ctx| {
            ctx.memory_mut(|m| m.close_popup());
            show_detached_dialog(
                ctx,
                colors,
                DetachedDialogSpec {
                    id: "test_popup_guard_dialog",
                    title: "Popup Guard",
                    default_size: [420.0, 240.0],
                    min_size: [320.0, 180.0],
                    embedded_max_size: None,
                    resizable: true,
                    show_close_x: true,
                },
                &mut open,
                |_vp_ctx, ui| {
                    ui.label("Body");
                },
            );
        });
        assert!(!open, "Escape must close dialog once popup is closed");
    }
}
