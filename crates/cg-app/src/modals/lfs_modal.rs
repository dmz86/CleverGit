use cg_core::I18n;
use cg_git::LfsRepoStatus;
use eframe::egui::{self, Align, CornerRadius, Layout, RichText, Stroke};

use crate::app::CleverGitApp;
use crate::modals::{DetachedDialogSpec, dialog_frame_colors, show_detached_dialog};
use crate::theme::palette::{on_accent, panel_border_color, to_color32};
use crate::worker::parity_jobs::{LfsActionKind, ParityJobOp};

impl CleverGitApp {
    pub(crate) fn render_lfs_manager_modal(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let mut open = self.parity.lfs_modal_open;
        let status = self
            .parity
            .lfs_remote_status
            .clone()
            .unwrap_or_else(|| self.snapshot.lfs_status.clone());
        let mut pending_kind: Option<(&'static str, LfsActionKind)> = None;
        let mut copy_cmd: Option<String> = None;
        let colors = dialog_frame_colors(&self.palette);

        show_detached_dialog(
            ctx,
            colors,
            DetachedDialogSpec {
                id: "cg_lfs_manager_modal",
                title: tr.lfs_title,
                default_size: [620.0, 460.0],
                min_size: [480.0, 340.0],
                embedded_max_size: None,
                resizable: true,
                show_close_x: true,
            },
            &mut open,
            |_vp_ctx, ui| {
                self.render_lfs_inline_toast_strip(ui, tr);
                self.render_lfs_status_card(
                    ui,
                    tr,
                    &status,
                    &mut pending_kind,
                    &mut copy_cmd,
                );

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);

                ui.horizontal(|ui| {
                    ui.label(tr.lfs_track_pattern_lbl);
                    ui.text_edit_singleline(&mut self.parity.lfs_track_pattern_buf);
                    if ui.button(tr.lfs_track_btn).clicked()
                        && !self.parity.lfs_track_pattern_buf.trim().is_empty()
                    {
                        pending_kind = Some((
                            tr.lfs_track_btn,
                            LfsActionKind::Track(
                                self.parity.lfs_track_pattern_buf.trim().to_string(),
                            ),
                        ));
                    }
                });

                if !status.tracked_patterns.is_empty() {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for pat in &status.tracked_patterns {
                            ui.label(RichText::new(pat).monospace().small());
                            if ui.small_button(tr.lfs_untrack_btn).clicked() {
                                pending_kind = Some((
                                    tr.lfs_untrack_btn,
                                    LfsActionKind::Untrack(pat.clone()),
                                ));
                            }
                        }
                    });
                }

                ui.add_space(4.0);
                ui.separator();
                ui.label(
                    RichText::new(format!(
                        "{} ({})",
                        tr.lfs_tracked_files_hdr,
                        status.tracked_files.len()
                    ))
                    .strong(),
                );
                self.render_lfs_tracked_files_list(ui, tr, &status, &mut pending_kind);

                ui.add_space(4.0);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(tr.lfs_lock_path_lbl);
                    ui.text_edit_singleline(&mut self.parity.lfs_lock_path_buf);
                    let can_lock =
                        status.installed && !self.parity.lfs_lock_path_buf.trim().is_empty();
                    if ui
                        .add_enabled(can_lock, egui::Button::new(tr.lfs_lock_btn))
                        .clicked()
                    {
                        pending_kind = Some((
                            tr.lfs_lock_btn,
                            LfsActionKind::Lock(self.parity.lfs_lock_path_buf.trim().to_string()),
                        ));
                    }
                });
            },
        );

        self.parity.lfs_modal_open = open;
        if let Some(cmd) = copy_cmd {
            ctx.copy_text(cmd.clone());
            self.report_engine_ok(format!("{}: {cmd}", tr.lfs_copy_cmd_btn));
        }
        if let Some((lbl, kind)) = pending_kind
            && let Some(repo) = self.config.active_repo_path.clone()
        {
            let auth = matches!(kind, LfsActionKind::Pull | LfsActionKind::Fetch)
                .then(|| self.resolve_remote_clone_auth())
                .flatten();
            self.dispatch_parity_job(ctx, lbl, ParityJobOp::LfsCommand { repo, kind, auth });
        }
    }

    fn render_lfs_inline_toast_strip(&mut self, ui: &mut egui::Ui, tr: &'static I18n) {
        if let Some(ref busy) = self.parity.busy_label {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(busy).small().strong());
            });
            ui.add_space(4.0);
            return;
        }
        if self.modals.status_toast.is_empty()
            || (!self.modals.toast_is_error && !self.modals.status_toast.contains("LFS"))
        {
            return;
        }
        let fg = if self.modals.toast_is_error {
            to_color32(self.palette.diff_del_fg)
        } else {
            to_color32(self.palette.diff_add_fg)
        };
        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_secondary))
            .stroke(Stroke::new(1.0, fg))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&self.modals.status_toast).small().color(fg));
                    if ui.small_button(tr.status_dismiss).clicked() {
                        self.modals.status_toast.clear();
                        self.modals.toast_is_error = false;
                    }
                });
            });
        ui.add_space(6.0);
    }

    fn render_lfs_status_card(
        &self,
        ui: &mut egui::Ui,
        tr: &'static I18n,
        status: &LfsRepoStatus,
        pending_kind: &mut Option<(&'static str, LfsActionKind)>,
        copy_cmd: &mut Option<String>,
    ) {
        let is_busy = self.parity.busy_label.is_some();
        let border = if !status.installed {
            to_color32(self.palette.accent_amber)
        } else if status.hooks_initialized {
            to_color32(self.palette.diff_add_fg)
        } else {
            panel_border_color(&self.palette)
        };

        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_secondary))
            .stroke(Stroke::new(1.0, border))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                if !status.installed {
                    ui.label(
                        RichText::new(tr.lfs_cli_missing_msg)
                            .strong()
                            .color(to_color32(self.palette.accent_amber)),
                    );
                    let hint = if status.os_install_hint.is_empty() {
                        cg_git::detect_git_lfs_os_install_hint()
                    } else {
                        status.os_install_hint.clone()
                    };
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        let accent = to_color32(self.palette.accent);
                        let install_btn = egui::Button::new(
                            RichText::new(tr.lfs_install_system_btn)
                                .strong()
                                .color(on_accent(&self.palette)),
                        )
                        .fill(accent);
                        if ui.add_enabled(!is_busy, install_btn).clicked() {
                            *pending_kind = Some((
                                tr.lfs_install_system_btn,
                                LfsActionKind::InstallSystemPackage,
                            ));
                        }
                        if ui.small_button(tr.lfs_copy_cmd_btn).clicked() {
                            *copy_cmd = Some(hint.clone());
                        }
                        ui.label(
                            RichText::new(&hint)
                                .monospace()
                                .small()
                                .color(to_color32(self.palette.text_muted)),
                        );
                    });
                } else {
                    ui.horizontal(|ui| {
                        let (msg, col) = if status.hooks_initialized {
                            (
                                format!("{} ({})", tr.lfs_status_ready, status.version),
                                to_color32(self.palette.diff_add_fg),
                            )
                        } else {
                            (
                                format!("{} ({})", tr.lfs_status_hooks_pending, status.version),
                                to_color32(self.palette.accent_amber),
                            )
                        };
                        ui.label(RichText::new(msg).small().strong().color(col));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add_enabled(!is_busy, egui::Button::new(tr.lfs_pull_btn).small())
                                .clicked()
                            {
                                *pending_kind = Some((tr.lfs_pull_btn, LfsActionKind::Pull));
                            }
                            if ui
                                .add_enabled(!is_busy, egui::Button::new(tr.lfs_fetch_btn).small())
                                .clicked()
                            {
                                *pending_kind = Some((tr.lfs_fetch_btn, LfsActionKind::Fetch));
                            }
                            if !status.hooks_initialized
                                && ui
                                    .add_enabled(
                                        !is_busy,
                                        egui::Button::new(tr.lfs_init_hooks_btn).small(),
                                    )
                                    .clicked()
                            {
                                *pending_kind = Some((tr.lfs_init_hooks_btn, LfsActionKind::Install));
                            }
                        });
                    });
                }
            });
    }

    fn render_lfs_tracked_files_list(
        &self,
        ui: &mut egui::Ui,
        tr: &'static I18n,
        status: &LfsRepoStatus,
        pending_kind: &mut Option<(&'static str, LfsActionKind)>,
    ) {
        egui::ScrollArea::vertical()
            .id_salt("lfs_files_scroll")
            .max_height(130.0)
            .show(ui, |ui| {
                if status.tracked_files.is_empty() {
                    ui.label(
                        RichText::new(tr.lfs_no_tracked_files)
                            .small()
                            .color(to_color32(self.palette.text_muted)),
                    );
                }
                for (i, f) in status.tracked_files.iter().enumerate() {
                    ui.push_id(("lfs_f", i), |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(f).monospace().small());
                            if let Some(owner) = status.lock_owner(f) {
                                ui.label(
                                    RichText::new(format!("[{owner}]"))
                                        .small()
                                        .color(to_color32(self.palette.accent_amber)),
                                );
                                if ui.small_button(tr.lfs_unlock_btn).clicked() {
                                    *pending_kind = Some((
                                        tr.lfs_unlock_btn,
                                        LfsActionKind::Unlock(f.clone(), false),
                                    ));
                                }
                            } else if status.installed && ui.small_button(tr.lfs_lock_btn).clicked()
                            {
                                *pending_kind =
                                    Some((tr.lfs_lock_btn, LfsActionKind::Lock(f.clone())));
                            }
                        });
                    });
                }
            });
    }
}
