use cg_core::I18n;
use cg_git::{InteractiveRebaseAction, MergeOptions, RebaseOptions};
use eframe::egui::{self, Align, Layout, RichText, Vec2};

use crate::app::CleverGitApp;
use crate::modals::{DetachedDialogSpec, dialog_frame_colors, show_detached_dialog};
use crate::theme::to_color32;
use crate::worker::{LocalGitOp, MutationPostHint};

impl CleverGitApp {
    fn collect_workflow_branches(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .snapshot
            .branches_local
            .iter()
            .filter(|b| !b.is_current)
            .map(|b| b.name.clone())
            .collect();
        for rb in &self.snapshot.branches_remote {
            if !out.contains(&rb.name) {
                out.push(rb.name.clone());
            }
        }
        out
    }

    pub(crate) fn render_merge_options_modal(&mut self, ctx: &egui::Context) {
        if !self.modals.workflows.merge.open {
            return;
        }
        let tr = self.config.i18n();
        let branches = self.collect_workflow_branches();
        let mut open = self.modals.workflows.merge.open;
        let mut execute_merge = false;
        let mut cancel_merge = false;
        let colors = dialog_frame_colors(&self.palette);

        show_detached_dialog(
            ctx,
            colors,
            DetachedDialogSpec {
                id: "cg_merge_options_modal",
                title: tr.dlg_merge_title,
                default_size: [460.0, 340.0],
                min_size: [380.0, 280.0],
                embedded_max_size: None,
                resizable: true,
                show_close_x: true,
            },
            &mut open,
            |_vp_ctx, ui| {
                self.render_modal_inline_error_strip(ui);
                let st = &mut self.modals.workflows.merge;
                ui.label(RichText::new(tr.dlg_merge_target).strong());
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("merge_opts_branch_combo")
                        .selected_text(if st.branch.is_empty() {
                            tr.dlg_merge_target
                        } else {
                            st.branch.as_str()
                        })
                        .width(200.0)
                        .show_ui(ui, |ui| {
                            for br in &branches {
                                ui.selectable_value(&mut st.branch, br.clone(), br);
                            }
                        });
                    ui.add(
                        egui::TextEdit::singleline(&mut st.branch)
                            .desired_width(190.0)
                            .hint_text(tr.dlg_merge_target),
                    );
                });
                ui.add_space(8.0);
                if ui.checkbox(&mut st.no_ff, tr.dlg_merge_mode_no_ff).changed() && st.no_ff {
                    st.ff_only = false;
                }
                if ui.checkbox(&mut st.ff_only, tr.dlg_merge_mode_ff_only).changed() && st.ff_only {
                    st.no_ff = false;
                    st.squash = false;
                    st.no_commit = false;
                }
                if ui.checkbox(&mut st.squash, tr.dlg_merge_mode_squash).changed() && st.squash {
                    st.ff_only = false;
                }
                if ui.checkbox(&mut st.no_commit, tr.dlg_merge_no_commit).changed() && st.no_commit {
                    st.ff_only = false;
                }
                ui.add_space(6.0);
                let msg_enabled = !st.ff_only && !st.squash && !st.no_commit;
                ui.label(tr.dlg_merge_custom_msg);
                ui.add_enabled(
                    msg_enabled,
                    egui::TextEdit::multiline(&mut st.custom_message)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(10.0);
                let can_run =
                    !st.branch.trim().is_empty() && self.config.active_repo_path.is_some();
                ui.horizontal(|ui| {
                    if ui.button(tr.clone_btn_cancel).clicked() {
                        cancel_merge = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(can_run, egui::Button::new(RichText::new(tr.btn_merge_execute).strong()))
                            .clicked()
                        {
                            execute_merge = true;
                        }
                    });
                });
            },
        );

        if cancel_merge || !open {
            self.modals.workflows.merge.open = false;
        } else if execute_merge && let Some(repo) = self.config.active_repo_path.clone() {
            let st = &self.modals.workflows.merge;
            let branch = st.branch.trim().to_string();
            let msg = if !st.ff_only
                && !st.squash
                && !st.no_commit
                && !st.custom_message.trim().is_empty()
            {
                Some(st.custom_message.trim().to_string())
            } else {
                None
            };
            let options = MergeOptions {
                no_ff: st.no_ff,
                ff_only: st.ff_only,
                squash: st.squash,
                no_commit: st.no_commit,
                message: msg,
            };
            let label = format!("{} '{branch}'", tr.tb_merge);
            let ok = label.clone();
            self.dispatch_local_git_action(
                ctx,
                LocalGitOp::MergeWithOptions {
                    repo,
                    branch,
                    options,
                },
                &label,
                ok,
                MutationPostHint::CloseMergeModal,
            );
        }
    }

    pub(crate) fn render_rebase_options_modal(&mut self, ctx: &egui::Context) {
        if !self.modals.workflows.rebase.open {
            return;
        }
        let tr = self.config.i18n();
        let branches = self.collect_workflow_branches();
        let mut open = self.modals.workflows.rebase.open;
        let mut execute_rebase = false;
        let mut cancel_rebase = false;
        let colors = dialog_frame_colors(&self.palette);

        show_detached_dialog(
            ctx,
            colors,
            DetachedDialogSpec {
                id: "cg_rebase_options_modal",
                title: tr.dlg_rebase_title,
                default_size: [460.0, 290.0],
                min_size: [380.0, 240.0],
                embedded_max_size: None,
                resizable: true,
                show_close_x: true,
            },
            &mut open,
            |_vp_ctx, ui| {
                self.render_modal_inline_error_strip(ui);
                let st = &mut self.modals.workflows.rebase;
                ui.label(RichText::new(tr.dlg_rebase_onto).strong());
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("rebase_opts_upstream_combo")
                        .selected_text(if st.upstream.is_empty() {
                            tr.dlg_rebase_onto
                        } else {
                            st.upstream.as_str()
                        })
                        .width(200.0)
                        .show_ui(ui, |ui| {
                            for br in &branches {
                                ui.selectable_value(&mut st.upstream, br.clone(), br);
                            }
                        });
                    ui.add(
                        egui::TextEdit::singleline(&mut st.upstream)
                            .desired_width(190.0)
                            .hint_text(tr.dlg_rebase_onto),
                    );
                });
                ui.add_space(8.0);
                ui.checkbox(&mut st.rebase_merges, tr.dlg_rebase_merges);
                ui.checkbox(&mut st.autostash, tr.dlg_rebase_autostash);
                ui.add_space(6.0);
                ui.label(tr.dlg_rebase_custom_onto);
                ui.add(
                    egui::TextEdit::singleline(&mut st.onto_new_base)
                        .desired_width(f32::INFINITY)
                        .hint_text(tr.dlg_rebase_custom_onto),
                );
                ui.add_space(10.0);
                let can_run =
                    !st.upstream.trim().is_empty() && self.config.active_repo_path.is_some();
                ui.horizontal(|ui| {
                    if ui.button(tr.clone_btn_cancel).clicked() {
                        cancel_rebase = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(can_run, egui::Button::new(RichText::new(tr.btn_rebase_execute).strong()))
                            .clicked()
                        {
                            execute_rebase = true;
                        }
                    });
                });
            },
        );

        if cancel_rebase || !open {
            self.modals.workflows.rebase.open = false;
        } else if execute_rebase && let Some(repo) = self.config.active_repo_path.clone() {
            let st = &self.modals.workflows.rebase;
            let upstream = st.upstream.trim().to_string();
            let onto_new_base = if st.onto_new_base.trim().is_empty() {
                None
            } else {
                Some(st.onto_new_base.trim().to_string())
            };
            let options = RebaseOptions {
                rebase_merges: st.rebase_merges,
                autostash: st.autostash,
                onto_new_base,
            };
            let label = format!("{} '{upstream}'", tr.tb_rebase);
            let ok = label.clone();
            self.dispatch_local_git_action(
                ctx,
                LocalGitOp::RebaseWithOptions {
                    repo,
                    upstream,
                    options,
                },
                &label,
                ok,
                MutationPostHint::CloseRebaseModal,
            );
        }
    }

    pub(crate) fn render_interactive_rebase_modal(&mut self, ctx: &egui::Context) {
        if !self.modals.workflows.interactive_rebase.open {
            return;
        }
        let tr = self.config.i18n();
        let mut open = self.modals.workflows.interactive_rebase.open;
        let mut reload_base: Option<String> = None;
        let mut start_rebase = false;
        let mut cancel_rebase = false;
        let colors = dialog_frame_colors(&self.palette);

        show_detached_dialog(
            ctx,
            colors,
            DetachedDialogSpec {
                id: "cg_interactive_rebase_modal",
                title: tr.dlg_irebase_title,
                default_size: [760.0, 500.0],
                min_size: [540.0, 320.0],
                embedded_max_size: None,
                resizable: true,
                show_close_x: true,
            },
            &mut open,
            |_vp_ctx, ui| {
                self.render_modal_inline_error_strip(ui);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr.dlg_irebase_base).strong());
                    ui.add(
                        egui::TextEdit::singleline(
                            &mut self.modals.workflows.interactive_rebase.base_ref,
                        )
                        .desired_width(220.0),
                    );
                    if ui.button(tr.reflog_btn_refresh).clicked() {
                        reload_base = Some(
                            self.modals
                                .workflows
                                .interactive_rebase
                                .base_ref
                                .trim()
                                .to_string(),
                        );
                    }
                });
                ui.separator();
                self.render_interactive_rebase_body(ui, tr);
                ui.separator();
                let st = &self.modals.workflows.interactive_rebase;
                let can_start =
                    !st.loading && !st.rows.is_empty() && self.config.active_repo_path.is_some();
                ui.horizontal(|ui| {
                    if ui.button(tr.clone_btn_cancel).clicked() {
                        cancel_rebase = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(can_start, egui::Button::new(RichText::new(tr.dlg_irebase_start).strong()))
                            .clicked()
                        {
                            start_rebase = true;
                        }
                    });
                });
            },
        );

        if cancel_rebase || !open {
            self.modals.workflows.interactive_rebase.open = false;
        } else if let Some(base) = reload_base.filter(|b| !b.is_empty()) {
            self.request_open_interactive_rebase(ctx, &base);
        } else if start_rebase && let Some(repo) = self.config.active_repo_path.clone() {
            let st = &self.modals.workflows.interactive_rebase;
            let base = st.base_ref.trim().to_string();
            let items = st.to_items();
            let label = format!("{} '{base}'", tr.dlg_irebase_title);
            let ok = label.clone();
            self.dispatch_local_git_action(
                ctx,
                LocalGitOp::InteractiveRebase { repo, base, items },
                &label,
                ok,
                MutationPostHint::CloseInteractiveRebaseModal,
            );
        }
    }

    fn render_interactive_rebase_body(&mut self, ui: &mut egui::Ui, tr: &'static I18n) {
        let st = &mut self.modals.workflows.interactive_rebase;
        if st.loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr.log_loading_details);
            });
            return;
        }
        if let Some(err) = &st.error {
            ui.label(RichText::new(err).color(to_color32(self.palette.accent_rose)));
            return;
        }
        if st.rows.is_empty() {
            ui.label(
                RichText::new(tr.hdr_no_repo)
                    .color(to_color32(self.palette.text_muted)),
            );
            return;
        }

        let total = st.rows.len();
        let mut move_up: Option<usize> = None;
        let mut move_down: Option<usize> = None;
        let body_h = (ui.available_height() - 42.0).max(160.0);

        egui::ScrollArea::vertical()
            .id_salt("irebase_rows_scroll")
            .max_height(body_h)
            .auto_shrink([false, false])
            .show_rows(ui, 28.0, total, |ui, row_range| {
                for idx in row_range {
                    let row = &mut st.rows[idx];
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 2.0);
                        if ui
                            .add_enabled(idx > 0, egui::Button::new(tr.btn_move_up))
                            .clicked()
                        {
                            move_up = Some(idx);
                        }
                        if ui
                            .add_enabled(idx + 1 < total, egui::Button::new(tr.btn_move_down))
                            .clicked()
                        {
                            move_down = Some(idx);
                        }
                        let act_lbl = irebase_action_label(row.action, tr);
                        egui::ComboBox::from_id_salt(("irebase_act", idx))
                            .selected_text(act_lbl)
                            .width(92.0)
                            .show_ui(ui, |ui| {
                                for action in [
                                    InteractiveRebaseAction::Pick,
                                    InteractiveRebaseAction::Reword,
                                    InteractiveRebaseAction::Edit,
                                    InteractiveRebaseAction::Squash,
                                    InteractiveRebaseAction::Fixup,
                                    InteractiveRebaseAction::Drop,
                                ] {
                                    ui.selectable_value(
                                        &mut row.action,
                                        action,
                                        irebase_action_label(action, tr),
                                    );
                                }
                            });
                        ui.label(
                            RichText::new(&row.short_oid)
                                .monospace()
                                .size(11.5)
                                .color(to_color32(self.palette.accent)),
                        );
                        if matches!(
                            row.action,
                            InteractiveRebaseAction::Reword | InteractiveRebaseAction::Squash
                        ) {
                            ui.add(
                                egui::TextEdit::singleline(&mut row.custom_message)
                                    .desired_width((ui.available_width() - 120.0).max(140.0))
                                    .hint_text(tr.hint_commit_message),
                            );
                        } else {
                            ui.label(RichText::new(&row.original_subject).size(12.0));
                        }
                        ui.label(
                            RichText::new(&row.author)
                                .size(11.0)
                                .color(to_color32(self.palette.text_muted)),
                        );
                    });
                }
            });

        if let Some(i) = move_up {
            st.move_row_up(i);
        } else if let Some(i) = move_down {
            st.move_row_down(i);
        }
    }
}

fn irebase_action_label(action: InteractiveRebaseAction, tr: &'static I18n) -> &'static str {
    match action {
        InteractiveRebaseAction::Pick => tr.irebase_pick,
        InteractiveRebaseAction::Reword => tr.irebase_reword,
        InteractiveRebaseAction::Edit => tr.irebase_edit,
        InteractiveRebaseAction::Squash => tr.irebase_squash,
        InteractiveRebaseAction::Fixup => tr.irebase_fixup,
        InteractiveRebaseAction::Drop => tr.irebase_drop,
    }
}
