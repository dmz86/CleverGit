pub mod ai_result_window;
pub mod clone_wizard;
pub mod coding_agents;
pub mod dialogs;
pub mod file_compare;
pub mod git_dialogs;
pub mod git_flow;
pub mod merge_rebase;
pub mod parity_modals;
pub mod preferences;
pub mod repo_managers;

use crate::app::CleverGitApp;

impl CleverGitApp {
    pub(crate) fn render_modals(&mut self, ctx: &egui::Context) {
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
        self.render_parity_modals(ctx);
        self.render_confirm_dialog(ctx);
    }
}
