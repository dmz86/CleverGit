use cg_core::I18n;
use eframe::egui::{self, RichText};

use crate::app::CleverGitApp;
use crate::modals::{DetachedDialogSpec, dialog_frame_colors, show_detached_dialog};
use crate::theme::to_color32;
use crate::worker::DialogTarget;
use crate::worker::parity_jobs::ParityJobOp;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum PatchDialogTab {
    #[default]
    Export,
    Apply,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum PatchExportMode {
    #[default]
    Commit,
    WorkingTreeDiff,
    StagedDiff,
}

#[derive(Default)]
pub(crate) struct PatchDialogState {
    pub(crate) open: bool,
    pub(crate) active_tab: PatchDialogTab,
    pub(crate) export_mode: PatchExportMode,
    pub(crate) export_commit_oid: String,
    pub(crate) export_preview: String,
    pub(crate) apply_text: String,
    pub(crate) apply_three_way: bool,
    pub(crate) apply_check_only: bool,
    pub(crate) apply_as_am: bool,
    pub(crate) paste_requested: bool,
    pub(crate) paste_timeout_frames: u8,
    pub(crate) busy: bool,
    pub(crate) status: Option<(bool, String)>,
}

impl PatchDialogState {
    pub(crate) fn clear_paste_request(&mut self) {
        self.paste_requested = false;
        self.paste_timeout_frames = 0;
    }
}

impl CleverGitApp {
    pub(crate) fn open_patch_dialog_export_commit(&mut self, ctx: &egui::Context, oid: &str) {
        self.modals.patch_dialog.open = true;
        self.modals.patch_dialog.active_tab = PatchDialogTab::Export;
        self.modals.patch_dialog.export_mode = PatchExportMode::Commit;
        self.modals.patch_dialog.export_commit_oid = oid.to_string();
        self.modals.patch_dialog.export_preview.clear();
        self.modals.patch_dialog.clear_paste_request();
        self.modals.patch_dialog.status = None;
        self.trigger_patch_export_preview(ctx);
    }

    pub(crate) fn open_patch_dialog(&mut self, ctx: &egui::Context, tab: PatchDialogTab) {
        self.modals.patch_dialog.open = true;
        self.modals.patch_dialog.active_tab = tab;
        self.modals.patch_dialog.status = None;
        if tab == PatchDialogTab::Export {
            self.modals.patch_dialog.clear_paste_request();
            if self.modals.patch_dialog.export_mode == PatchExportMode::Commit
                && self.modals.patch_dialog.export_commit_oid.trim().is_empty()
            {
                if let Some(oid) = self.selection.selected_commit_oid.clone() {
                    self.modals.patch_dialog.export_commit_oid = oid;
                } else if let Some(head) = self.snapshot.commits.first() {
                    self.modals.patch_dialog.export_commit_oid = head.oid.clone();
                } else {
                    self.modals.patch_dialog.export_mode = PatchExportMode::WorkingTreeDiff;
                }
            }
            self.trigger_patch_export_preview(ctx);
        }
    }

    fn trigger_patch_export_preview(&mut self, ctx: &egui::Context) {
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        let tr = self.config.i18n();
        let mode = self.modals.patch_dialog.export_mode;
        let op = match mode {
            PatchExportMode::Commit => {
                let oid = if !self.modals.patch_dialog.export_commit_oid.trim().is_empty() {
                    self.modals.patch_dialog.export_commit_oid.trim().to_string()
                } else if let Some(sel) = self.selection.selected_commit_oid.clone() {
                    sel
                } else if let Some(head) = self.snapshot.commits.first() {
                    head.oid.clone()
                } else {
                    return;
                };
                self.modals.patch_dialog.export_commit_oid = oid.clone();
                ParityJobOp::ExportCommitPatch { repo, oid }
            }
            PatchExportMode::WorkingTreeDiff => ParityJobOp::ExportDiffPatch {
                repo,
                staged: false,
                paths: Vec::new(),
            },
            PatchExportMode::StagedDiff => ParityJobOp::ExportDiffPatch {
                repo,
                staged: true,
                paths: Vec::new(),
            },
        };
        self.modals.patch_dialog.busy = true;
        self.modals.patch_dialog.status = None;
        self.dispatch_parity_job(ctx, tr.patch_tab_export, op);
    }

    pub(crate) fn render_patch_dialog_modal(&mut self, ctx: &egui::Context) {
        if !self.modals.patch_dialog.open {
            self.modals.patch_dialog.clear_paste_request();
            return;
        }

        let tr = self.config.i18n();
        let mut open = self.modals.patch_dialog.open;
        let mut close_clicked = false;
        let colors = dialog_frame_colors(&self.palette);
        show_detached_dialog(
            ctx,
            colors,
            DetachedDialogSpec {
                id: "cg_patch_dialog_modal",
                title: tr.patch_dialog_title,
                default_size: [660.0, 500.0],
                min_size: [480.0, 340.0],
                embedded_max_size: None,
                resizable: true,
                show_close_x: true,
            },
            &mut open,
            |vp_ctx, ui| {
                if self.modals.patch_dialog.paste_requested {
                    let find_paste = |i: &egui::InputState| {
                        i.events.iter().find_map(|ev| match ev {
                            egui::Event::Paste(txt) => Some(txt.clone()),
                            _ => None,
                        })
                    };
                    let pasted = vp_ctx.input(find_paste).or_else(|| {
                        (vp_ctx.viewport_id() != ctx.viewport_id()).then(|| ctx.input(find_paste))?
                    });
                    if let Some(txt) = pasted {
                        self.modals.patch_dialog.apply_text = txt;
                        self.modals.patch_dialog.clear_paste_request();
                        self.modals.patch_dialog.status = None;
                    } else if self.modals.patch_dialog.paste_timeout_frames > 0 {
                        self.modals.patch_dialog.paste_timeout_frames -= 1;
                        if self.modals.patch_dialog.paste_timeout_frames == 0 {
                            self.modals.patch_dialog.clear_paste_request();
                        } else {
                            vp_ctx.request_repaint();
                        }
                    } else {
                        self.modals.patch_dialog.clear_paste_request();
                    }
                }
                self.render_modal_inline_error_strip(ui);
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(
                            self.modals.patch_dialog.active_tab == PatchDialogTab::Export,
                            tr.patch_tab_export,
                        )
                        .clicked()
                    {
                        self.modals.patch_dialog.active_tab = PatchDialogTab::Export;
                        self.modals.patch_dialog.clear_paste_request();
                        if self.modals.patch_dialog.export_preview.is_empty() {
                            self.trigger_patch_export_preview(vp_ctx);
                        }
                    }
                    if ui
                        .selectable_label(
                            self.modals.patch_dialog.active_tab == PatchDialogTab::Apply,
                            tr.patch_tab_apply,
                        )
                        .clicked()
                    {
                        self.modals.patch_dialog.active_tab = PatchDialogTab::Apply;
                    }
                    if self.modals.patch_dialog.busy {
                        ui.spinner();
                    }
                });
                ui.separator();

                match self.modals.patch_dialog.active_tab {
                    PatchDialogTab::Export => self.render_patch_export_tab(ui, vp_ctx, tr),
                    PatchDialogTab::Apply => self.render_patch_apply_tab(ui, vp_ctx, tr),
                }

                if let Some((is_err, msg)) = self.modals.patch_dialog.status.as_ref() {
                    ui.add_space(4.0);
                    let col = if *is_err {
                        to_color32(self.palette.diff_del_fg)
                    } else {
                        to_color32(self.palette.diff_add_fg)
                    };
                    ui.label(RichText::new(msg).size(11.5).color(col));
                }

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button(tr.btn_close).clicked() {
                        close_clicked = true;
                    }
                });
            },
        );
        self.modals.patch_dialog.open = open && !close_clicked;
        if !self.modals.patch_dialog.open {
            self.modals.patch_dialog.clear_paste_request();
        }
    }

    fn render_patch_export_tab(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let mut refresh_preview = false;
        ui.horizontal_wrapped(|ui| {
            let mode = &mut self.modals.patch_dialog.export_mode;
            if ui
                .selectable_label(*mode == PatchExportMode::Commit, tr.patch_export_commit)
                .clicked()
            {
                *mode = PatchExportMode::Commit;
                refresh_preview = true;
            }
            if ui
                .selectable_label(
                    *mode == PatchExportMode::WorkingTreeDiff,
                    tr.patch_export_wt_diff,
                )
                .clicked()
            {
                *mode = PatchExportMode::WorkingTreeDiff;
                refresh_preview = true;
            }
            if ui
                .selectable_label(
                    *mode == PatchExportMode::StagedDiff,
                    tr.patch_export_staged_diff,
                )
                .clicked()
            {
                *mode = PatchExportMode::StagedDiff;
                refresh_preview = true;
            }
            if self.modals.patch_dialog.export_mode == PatchExportMode::Commit {
                let short = self
                    .modals
                    .patch_dialog
                    .export_commit_oid
                    .chars()
                    .take(10)
                    .collect::<String>();
                if !short.is_empty() {
                    ui.label(
                        RichText::new(short)
                            .monospace()
                            .color(to_color32(self.palette.accent)),
                    );
                }
            }
        });
        if refresh_preview {
            self.trigger_patch_export_preview(ctx);
        }

        ui.add_space(4.0);
        ui.label(
            RichText::new(tr.patch_preview_label)
                .size(11.5)
                .color(to_color32(self.palette.text_muted)),
        );
        egui::ScrollArea::both()
            .id_salt("patch_export_preview_scroll")
            .max_height(280.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let mut preview = self.modals.patch_dialog.export_preview.clone();
                ui.add_enabled(
                    true,
                    egui::TextEdit::multiline(&mut preview)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(f32::INFINITY)
                        .desired_rows(14),
                );
            });

        ui.add_space(6.0);
        let has_preview = !self.modals.patch_dialog.export_preview.trim().is_empty();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(has_preview, egui::Button::new(tr.patch_save_file))
                .clicked()
                && !self.jobs.is_dialog_open()
            {
                let default_name = match self.modals.patch_dialog.export_mode {
                    PatchExportMode::Commit => {
                        let short: String = self
                            .modals
                            .patch_dialog
                            .export_commit_oid
                            .chars()
                            .take(7)
                            .collect();
                        if short.is_empty() {
                            "commit.patch".to_string()
                        } else {
                            format!("{short}.patch")
                        }
                    }
                    PatchExportMode::WorkingTreeDiff => "working-tree.patch".to_string(),
                    PatchExportMode::StagedDiff => "staged.patch".to_string(),
                };
                let fut = rfd::AsyncFileDialog::new()
                    .add_filter("Patch", &["patch", "diff"])
                    .set_file_name(default_name)
                    .save_file();
                self.jobs
                    .dispatch_file_dialog(ctx, DialogTarget::SavePatchFile, fut);
            }
            if ui
                .add_enabled(has_preview, egui::Button::new(tr.patch_copy_clipboard))
                .clicked()
            {
                ctx.copy_text(self.modals.patch_dialog.export_preview.clone());
                self.modals.patch_dialog.status = Some((false, tr.job_patch_exported.to_string()));
                self.report_engine_ok(tr.job_patch_exported);
            }
        });
    }

    fn render_patch_apply_tab(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr.patch_apply_from_file).clicked() && !self.jobs.is_dialog_open() {
                let fut = rfd::AsyncFileDialog::new()
                    .add_filter("Patch", &["patch", "diff", "mbox"])
                    .pick_file();
                self.jobs
                    .dispatch_file_dialog(ctx, DialogTarget::LoadPatchFile, fut);
            }
            if ui.button(tr.patch_apply_from_clipboard).clicked() {
                self.modals.patch_dialog.paste_requested = true;
                self.modals.patch_dialog.paste_timeout_frames = 3;
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            }
        });

        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.modals.patch_dialog.apply_as_am, tr.patch_apply_as_am);
            let as_am = self.modals.patch_dialog.apply_as_am;
            ui.add_enabled(
                !as_am,
                egui::Checkbox::new(
                    &mut self.modals.patch_dialog.apply_three_way,
                    tr.patch_apply_three_way,
                ),
            );
            ui.add_enabled(
                !as_am,
                egui::Checkbox::new(
                    &mut self.modals.patch_dialog.apply_check_only,
                    tr.patch_apply_check_only,
                ),
            );
        });

        ui.add_space(4.0);
        egui::ScrollArea::both()
            .id_salt("patch_apply_editor_scroll")
            .max_height(260.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut self.modals.patch_dialog.apply_text)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(f32::INFINITY)
                        .desired_rows(13),
                );
            });

        ui.add_space(6.0);
        let can_apply =
            !self.modals.patch_dialog.apply_text.trim().is_empty() && !self.modals.patch_dialog.busy;
        if ui
            .add_enabled(can_apply, egui::Button::new(tr.patch_apply_btn))
            .clicked()
            && let Some(repo) = self.config.active_repo_path.clone()
        {
            self.modals.patch_dialog.busy = true;
            self.modals.patch_dialog.status = None;
            let op = ParityJobOp::ApplyPatch {
                repo,
                patch: self.modals.patch_dialog.apply_text.clone(),
                as_mbox: self.modals.patch_dialog.apply_as_am,
                three_way: self.modals.patch_dialog.apply_three_way,
                check_only: self.modals.patch_dialog.apply_check_only,
            };
            self.dispatch_parity_job(ctx, tr.patch_apply_btn, op);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cg_core::WorkspaceConfig;

    #[test]
    fn patch_dialog_paste_event_populates_apply_text_when_requested() {
        let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
        app.modals.patch_dialog.open = true;
        app.modals.patch_dialog.active_tab = PatchDialogTab::Apply;
        app.modals.patch_dialog.paste_requested = true;

        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            events: vec![egui::Event::Paste(
                "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n".to_string(),
            )],
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            app.render_patch_dialog_modal(ctx);
        });

        assert!(!app.modals.patch_dialog.paste_requested);
        assert!(app.modals.patch_dialog.apply_text.contains("diff --git"));
    }

    #[test]
    fn patch_dialog_open_export_commit_sets_tab_mode_and_oid() {
        let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
        let ctx = egui::Context::default();
        app.open_patch_dialog_export_commit(&ctx, "deadbeef1234");
        assert!(app.modals.patch_dialog.open);
        assert_eq!(app.modals.patch_dialog.active_tab, PatchDialogTab::Export);
        assert_eq!(app.modals.patch_dialog.export_mode, PatchExportMode::Commit);
        assert_eq!(app.modals.patch_dialog.export_commit_oid, "deadbeef1234");
    }

    #[test]
    fn patch_dialog_clears_sticky_paste_request_on_timeout_tab_switch_and_close() {
        let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
        let ctx = egui::Context::default();

        // 1. Frame timeout with no Paste event clears paste_requested.
        app.modals.patch_dialog.open = true;
        app.modals.patch_dialog.active_tab = PatchDialogTab::Apply;
        app.modals.patch_dialog.paste_requested = true;
        app.modals.patch_dialog.paste_timeout_frames = 2;
        for _ in 0..2 {
            let _ = ctx.run(Default::default(), |ctx| {
                app.render_patch_dialog_modal(ctx);
            });
        }
        assert!(!app.modals.patch_dialog.paste_requested);
        assert_eq!(app.modals.patch_dialog.paste_timeout_frames, 0);

        // 2. Switching to Export tab clears paste_requested.
        app.modals.patch_dialog.paste_requested = true;
        app.modals.patch_dialog.paste_timeout_frames = 3;
        app.open_patch_dialog(&ctx, PatchDialogTab::Export);
        assert!(!app.modals.patch_dialog.paste_requested);
        assert_eq!(app.modals.patch_dialog.paste_timeout_frames, 0);

        // 3. Closing modal clears paste_requested.
        app.modals.patch_dialog.open = false;
        app.modals.patch_dialog.paste_requested = true;
        app.modals.patch_dialog.paste_timeout_frames = 3;
        let _ = ctx.run(Default::default(), |ctx| {
            app.render_patch_dialog_modal(ctx);
        });
        assert!(!app.modals.patch_dialog.paste_requested);
        assert_eq!(app.modals.patch_dialog.paste_timeout_frames, 0);
    }
}
