use crate::app::CleverGitApp;
use crate::modals::{DetachedDialogSpec, dialog_frame_colors, show_detached_dialog};
use crate::worker::{LocalGitOp, MutationPostHint};
use egui::{self, Align, FontFamily, FontId, Layout, RichText};

impl CleverGitApp {
    pub(crate) fn render_index_editor_modal(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let mut open = self.modals.show_index_editor_modal;
        let dark = self.config.dark_mode;
        let colors = dialog_frame_colors(&self.palette);
        show_detached_dialog(
            ctx,
            colors,
            DetachedDialogSpec {
                id: "cg_index_editor_modal",
                title: tr.idx_editor_title,
                default_size: [820.0, 500.0],
                min_size: [560.0, 320.0],
                embedded_max_size: None,
                resizable: true,
                show_close_x: true,
            },
            &mut open,
            |vp_ctx, ui| {
                self.render_modal_inline_error_strip(ui);
                let path_title = self
                    .selection
                    .index_editor_path
                    .as_deref()
                    .unwrap_or(tr.idx_editor_no_file)
                    .to_string();
                let mut save_clicked = false;
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} {path_title}", tr.cs_file_label)).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(tr.idx_editor_save).clicked() {
                            save_clicked = true;
                        }
                    });
                });
                if save_clicked
                    && let (Some(repo), Some(path)) = (
                        self.config.active_repo_path.clone(),
                        self.selection.index_editor_path.clone(),
                    )
                {
                    let label = format!("{} '{path}'", tr.idx_editor_save);
                    let ok = format!("{} '{path}'", tr.cs_save_ok_prefix);
                    let staged = self.selection.index_editor_staged_buf.clone();
                    let wt = self.selection.index_editor_worktree_buf.clone();
                    self.dispatch_local_git_action(
                        vp_ctx,
                        LocalGitOp::WriteIndexAndWorktree {
                            repo,
                            path,
                            index_content: staged,
                            worktree_content: Some(wt),
                        },
                        &label,
                        ok,
                        MutationPostHint::None,
                    );
                }
                ui.separator();
                let font = FontId::new(12.0, FontFamily::Monospace);
                let lang = crate::syntax::SyntaxLanguage::from_path(&path_title);
                let palette = &self.palette;
                let caches = &mut self.caches;
                let staged_buf = &mut self.selection.index_editor_staged_buf;
                let worktree_buf = &mut self.selection.index_editor_worktree_buf;
                let mut layouter = |ui: &egui::Ui, text: &str, wrap_width: f32| {
                    caches.syntax_jobs.get_or_build_galley_for_lang(
                        ui,
                        text,
                        wrap_width,
                        lang,
                        dark,
                        &font,
                        || {
                            crate::syntax::syntax_highlight_layout_job_for_lang(
                                text,
                                lang,
                                font.clone(),
                                palette,
                                None,
                            )
                        },
                    )
                };
                ui.columns(2, |cols| {
                    cols[0].vertical(|ui| {
                        ui.label(RichText::new(tr.idx_editor_staged).strong());
                        egui::ScrollArea::vertical()
                            .id_salt("modal_idx_left")
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(staged_buf)
                                        .code_editor()
                                        .layouter(&mut layouter)
                                        .desired_rows(18)
                                        .desired_width(f32::INFINITY),
                                );
                            });
                    });
                    cols[1].vertical(|ui| {
                        ui.label(RichText::new(tr.idx_editor_worktree).strong());
                        egui::ScrollArea::vertical()
                            .id_salt("modal_idx_right")
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(worktree_buf)
                                        .code_editor()
                                        .layouter(&mut layouter)
                                        .desired_rows(18)
                                        .desired_width(f32::INFINITY),
                                );
                            });
                    });
                });
            },
        );
        self.modals.show_index_editor_modal = open;
    }

    pub(crate) fn render_branch_modal(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let mut open = self.modals.show_branch_modal;
        let mut close_clicked = false;
        let colors = dialog_frame_colors(&self.palette);
        show_detached_dialog(
            ctx,
            colors,
            DetachedDialogSpec {
                id: "cg_branch_modal",
                title: tr.dlg_branch_title,
                default_size: [420.0, 210.0],
                min_size: [340.0, 180.0],
                embedded_max_size: None,
                resizable: false,
                show_close_x: true,
            },
            &mut open,
            |vp_ctx, ui| {
                self.render_modal_inline_error_strip(ui);
                ui.label(tr.dlg_branch_name);
                ui.text_edit_singleline(&mut self.modals.new_branch_name);
                ui.horizontal(|ui| {
                    ui.label(tr.dlg_branch_start);
                    ui.text_edit_singleline(&mut self.modals.branch_modal_start_point);
                });
                ui.checkbox(
                    &mut self.modals.new_branch_checkout,
                    tr.dlg_branch_checkout,
                );
                ui.horizontal(|ui| {
                    if ui.button(tr.dlg_branch_title).clicked()
                        && !self.modals.new_branch_name.trim().is_empty()
                        && let Some(repo) = self.config.active_repo_path.clone()
                    {
                        let name = self.modals.new_branch_name.trim().to_string();
                        let start_pt = if self.modals.branch_modal_start_point.trim().is_empty() {
                            "HEAD".to_string()
                        } else {
                            self.modals.branch_modal_start_point.trim().to_string()
                        };
                        let label = format!("{} '{name}'", tr.dlg_branch_title);
                        let ok = format!("{} '{name}' ({start_pt})", tr.dlg_branch_title);
                        let checkout = self.modals.new_branch_checkout;
                        self.dispatch_local_git_action(
                            vp_ctx,
                            LocalGitOp::CreateBranch {
                                repo,
                                name,
                                start_point: start_pt,
                                checkout,
                            },
                            &label,
                            ok,
                            MutationPostHint::CloseBranchModal,
                        );
                    }
                    if ui.button(tr.clone_btn_cancel).clicked() {
                        close_clicked = true;
                    }
                });
            },
        );
        self.modals.show_branch_modal = open && !close_clicked;
    }

    pub(crate) fn render_tag_modal(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let mut open = self.modals.show_tag_modal;
        let mut close_clicked = false;
        let colors = dialog_frame_colors(&self.palette);
        show_detached_dialog(
            ctx,
            colors,
            DetachedDialogSpec {
                id: "cg_tag_modal",
                title: tr.dlg_tag_title,
                default_size: [420.0, 230.0],
                min_size: [340.0, 195.0],
                embedded_max_size: None,
                resizable: false,
                show_close_x: true,
            },
            &mut open,
            |vp_ctx, ui| {
                self.render_modal_inline_error_strip(ui);
                ui.label(tr.dlg_tag_name);
                ui.text_edit_singleline(&mut self.modals.new_tag_name);
                ui.horizontal(|ui| {
                    ui.label(tr.dlg_tag_target);
                    ui.text_edit_singleline(&mut self.modals.tag_modal_target);
                });
                ui.label(tr.dlg_tag_msg_opt);
                ui.text_edit_singleline(&mut self.modals.new_tag_message);
                ui.horizontal(|ui| {
                    if ui.button(tr.dlg_tag_title).clicked()
                        && !self.modals.new_tag_name.trim().is_empty()
                        && let Some(repo) = self.config.active_repo_path.clone()
                    {
                        let name = self.modals.new_tag_name.trim().to_string();
                        let target = if self.modals.tag_modal_target.trim().is_empty() {
                            "HEAD".to_string()
                        } else {
                            self.modals.tag_modal_target.trim().to_string()
                        };
                        let label = format!("{} '{name}'", tr.dlg_tag_title);
                        let ok = format!("{} '{name}' ({target})", tr.dlg_tag_title);
                        let msg = self.modals.new_tag_message.clone();
                        self.dispatch_local_git_action(
                            vp_ctx,
                            LocalGitOp::CreateTag {
                                repo,
                                name,
                                target,
                                message: Some(msg),
                            },
                            &label,
                            ok,
                            MutationPostHint::CloseTagModal,
                        );
                    }
                    if ui.button(tr.clone_btn_cancel).clicked() {
                        close_clicked = true;
                    }
                });
            },
        );
        self.modals.show_tag_modal = open && !close_clicked;
    }

    pub(crate) fn render_reword_head_modal(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let mut open = self.modals.show_reword_head_modal;
        let mut close_clicked = false;
        let colors = dialog_frame_colors(&self.palette);
        show_detached_dialog(
            ctx,
            colors,
            DetachedDialogSpec {
                id: "cg_reword_head_modal",
                title: tr.dlg_reword_title,
                default_size: [460.0, 230.0],
                min_size: [360.0, 190.0],
                embedded_max_size: None,
                resizable: true,
                show_close_x: true,
            },
            &mut open,
            |vp_ctx, ui| {
                self.render_modal_inline_error_strip(ui);
                ui.label(tr.dlg_reword_edit);
                ui.add(
                    egui::TextEdit::multiline(&mut self.modals.reword_head_buf)
                        .desired_rows(4)
                        .desired_width(f32::INFINITY)
                        .font(FontId::monospace(12.0)),
                );
                ui.horizontal(|ui| {
                    if ui.button(tr.dlg_reword_save).clicked()
                        && !self.modals.reword_head_buf.trim().is_empty()
                        && let Some(repo) = self.config.active_repo_path.clone()
                    {
                        let msg = self.modals.reword_head_buf.trim().to_string();
                        self.dispatch_local_git_action(
                            vp_ctx,
                            LocalGitOp::JournalRewordHead { repo, message: msg },
                            tr.dlg_reword_title,
                            tr.dlg_reword_save.to_string(),
                            MutationPostHint::CloseRewordModal,
                        );
                    }
                    if ui.button(tr.clone_btn_cancel).clicked() {
                        close_clicked = true;
                    }
                });
            },
        );
        self.modals.show_reword_head_modal = open && !close_clicked;
    }

    pub(crate) fn render_stash_modal(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let mut open = self.modals.show_stash_modal;
        let mut close_clicked = false;
        let colors = dialog_frame_colors(&self.palette);
        show_detached_dialog(
            ctx,
            colors,
            DetachedDialogSpec {
                id: "cg_stash_modal",
                title: tr.dlg_stash_title,
                default_size: [440.0, 200.0],
                min_size: [350.0, 170.0],
                embedded_max_size: None,
                resizable: false,
                show_close_x: true,
            },
            &mut open,
            |vp_ctx, ui| {
                self.render_modal_inline_error_strip(ui);
                ui.horizontal(|ui| {
                    ui.label(tr.dlg_stash_msg);
                    if ui
                        .add_enabled(
                            !self.parity.stash_ai_loading,
                            egui::Button::new(tr.stash_ai_summary).small(),
                        )
                        .clicked()
                    {
                        self.parity.stash_ai_loading = true;
                        self.dispatch_parity_job(
                            vp_ctx,
                            tr.stash_ai_summary,
                            crate::worker::parity_jobs::ParityJobOp::AiStashSummary {
                                settings: self.ai_settings_for_gui_language(),
                                files: self.snapshot.files.clone(),
                                active_diff: self.selection.current_diff.clone(),
                            },
                        );
                    }
                    if self.parity.stash_ai_loading {
                        ui.spinner();
                    }
                });
                ui.text_edit_singleline(&mut self.modals.new_stash_message);
                ui.checkbox(
                    &mut self.modals.new_stash_untracked,
                    tr.dlg_stash_untracked,
                );
                ui.horizontal(|ui| {
                    if ui.button(tr.dlg_stash_title).clicked()
                        && let Some(repo) = self.config.active_repo_path.clone()
                    {
                        let msg = self.modals.new_stash_message.trim().to_string();
                        let inc = self.modals.new_stash_untracked;
                        self.dispatch_local_git_action(
                            vp_ctx,
                            LocalGitOp::StashSave {
                                repo,
                                message: msg,
                                include_untracked: inc,
                            },
                            tr.tb_save_stash,
                            tr.tb_save_stash.to_string(),
                            MutationPostHint::CloseStashModal,
                        );
                    }
                    if ui.button(tr.clone_btn_cancel).clicked() {
                        close_clicked = true;
                    }
                });
            },
        );
        self.modals.show_stash_modal = open && !close_clicked;
    }
}
