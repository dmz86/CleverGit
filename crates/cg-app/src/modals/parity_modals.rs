use cg_core::FeatureFinishMode;
use cg_git::GraphCommitDropAction;
use eframe::egui::{self, Align, CornerRadius, Layout, RichText, Stroke};

use crate::app::CleverGitApp;
use crate::theme::palette::to_color32;
use crate::worker::parity_jobs::{LfsActionKind, ParityJobOp};

impl CleverGitApp {
    /// Render all CleverGit 2.1 SmartGit Parity modals (Feature Flow, Git LFS, Gerrit,
    /// Commit Drag & Drop, Non-HEAD Reword with signed warning, Jira Picker/Resolve, Ask-AI Result).
    pub(crate) fn render_parity_modals(&mut self, ctx: &egui::Context) {
        if self.parity.feature_flow_open {
            self.render_feature_flow_modal(ctx);
        }
        if self.parity.lfs_modal_open {
            self.render_lfs_manager_modal(ctx);
        }
        if self.parity.gerrit_modal_open {
            self.render_gerrit_push_modal(ctx);
        }
        if self.parity.pending_commit_drop.is_some() {
            self.render_commit_dnd_action_modal(ctx);
        }
        if self.parity.reword_modal_open {
            self.render_non_head_reword_modal(ctx);
        }
        if self.parity.jira_picker_open {
            self.render_jira_picker_modal(ctx);
        }
        if self.parity.jira_resolve_modal_open {
            self.render_jira_resolve_modal(ctx);
        }
        if self.parity.custom_ai_result_open {
            self.render_custom_ai_result_modal(ctx);
        }
        if self.parity.agents_modal_open {
            self.render_coding_agents_modal(ctx);
        }
    }

    fn render_feature_flow_modal(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let mut open = self.parity.feature_flow_open;
        let current_branch = self.snapshot.head_branch.clone();
        let mut pending_op: Option<(&'static str, ParityJobOp)> = None;

        egui::Window::new(tr.ff_title)
            .collapsible(false)
            .resizable(false)
            .default_width(480.0)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("Guided feature workflow: Start -> Integrate (rebase trunk) -> Finish Atomic.")
                        .small()
                        .color(to_color32(self.palette.text_muted)),
                );
                ui.separator();
                self.render_feature_flow_config_and_start(ui, ctx, &mut pending_op);
                ui.separator();
                self.render_feature_flow_integrate_and_finish(
                    ui,
                    ctx,
                    &current_branch,
                    &mut pending_op,
                );
            });

        self.parity.feature_flow_open = open;
        if let Some((lbl, op)) = pending_op {
            self.dispatch_parity_job(ctx, lbl, op);
        }
    }

    fn render_feature_flow_config_and_start(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        pending_op: &mut Option<(&'static str, ParityJobOp)>,
    ) {
        let tr = self.config.i18n();
        ui.horizontal(|ui| {
            ui.label(tr.ff_trunks);
            if ui
                .text_edit_singleline(&mut self.parity.ff_trunks_edit_buf)
                .changed()
            {
                self.config.feature_flow.trunk_branches = self
                    .parity
                    .ff_trunks_edit_buf
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                if self.config.feature_flow.trunk_branches.is_empty() {
                    self.config.feature_flow.trunk_branches.push("main".into());
                }
                self.mark_config_dirty(ctx);
            }
        });
        ui.horizontal(|ui| {
            ui.label(tr.ff_prefix);
            if ui
                .text_edit_singleline(&mut self.config.feature_flow.feature_prefix)
                .changed()
            {
                self.mark_config_dirty(ctx);
            }
        });
        let trunks = self.config.feature_flow.trunk_branches.clone();
        if !trunks.contains(&self.parity.ff_selected_trunk)
            && let Some(first) = trunks.first()
        {
            self.parity.ff_selected_trunk = first.clone();
        }
        ui.horizontal(|ui| {
            ui.label("Active Trunk:");
            egui::ComboBox::from_id_salt("ff_trunk_combo")
                .selected_text(&self.parity.ff_selected_trunk)
                .show_ui(ui, |ui| {
                    for t in &trunks {
                        ui.selectable_value(&mut self.parity.ff_selected_trunk, t.clone(), t);
                    }
                });
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Feature Name:");
            ui.text_edit_singleline(&mut self.parity.ff_new_feature_name);
            let can_start = !self.parity.ff_new_feature_name.trim().is_empty();
            if ui
                .add_enabled(can_start, egui::Button::new(tr.ff_start_btn))
                .clicked()
                && let Some(repo) = self.config.active_repo_path.clone()
            {
                *pending_op = Some((
                    tr.ff_start_btn,
                    ParityJobOp::FeatureFlowStart {
                        repo,
                        cfg: self.config.feature_flow.clone(),
                        trunk: self.parity.ff_selected_trunk.clone(),
                        name: self.parity.ff_new_feature_name.trim().to_string(),
                    },
                ));
                self.parity.ff_new_feature_name.clear();
            }
        });
    }

    fn render_feature_flow_integrate_and_finish(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        current_branch: &str,
        pending_op: &mut Option<(&'static str, ParityJobOp)>,
    ) {
        let tr = self.config.i18n();
        ui.label(
            RichText::new(format!("Current Branch: {current_branch}"))
                .strong()
                .monospace(),
        );
        ui.horizontal(|ui| {
            ui.label(tr.ff_finish_mode);
            for &m in FeatureFinishMode::all() {
                let lbl = match m {
                    FeatureFinishMode::Merge => "Merge",
                    FeatureFinishMode::Rebase => "Rebase",
                    FeatureFinishMode::Squash => "Squash",
                    FeatureFinishMode::SideLoopMerge => "Side-Loop Merge",
                };
                if ui.selectable_label(self.parity.ff_finish_mode == m, lbl).clicked() {
                    self.parity.ff_finish_mode = m;
                    self.config.feature_flow.default_finish_mode = m;
                    self.mark_config_dirty(ctx);
                }
            }
        });
        ui.horizontal(|ui| {
            if ui
                .checkbox(
                    &mut self.config.feature_flow.delete_branch_on_finish,
                    "Delete feature branch after finish",
                )
                .changed()
            {
                self.mark_config_dirty(ctx);
            }
            if ui
                .checkbox(
                    &mut self.config.feature_flow.push_after_finish,
                    "Push trunk after finish",
                )
                .changed()
            {
                self.mark_config_dirty(ctx);
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let on_feature =
                !current_branch.is_empty() && current_branch != self.parity.ff_selected_trunk;
            if ui
                .add_enabled(on_feature, egui::Button::new(tr.ff_integrate_btn))
                .clicked()
                && let Some(repo) = self.config.active_repo_path.clone()
            {
                *pending_op = Some((
                    tr.ff_integrate_btn,
                    ParityJobOp::FeatureFlowIntegrate {
                        repo,
                        trunk: self.parity.ff_selected_trunk.clone(),
                        auth: self.resolve_remote_clone_auth(),
                    },
                ));
            }
            if ui
                .add_enabled(on_feature, egui::Button::new(tr.ff_finish_btn))
                .clicked()
                && let Some(repo) = self.config.active_repo_path.clone()
            {
                *pending_op = Some((
                    tr.ff_finish_btn,
                    ParityJobOp::FeatureFlowFinish {
                        repo,
                        cfg: self.config.feature_flow.clone(),
                        trunk: self.parity.ff_selected_trunk.clone(),
                        feature_branch: current_branch.to_string(),
                        mode: self.parity.ff_finish_mode,
                        auth: self.resolve_remote_clone_auth(),
                    },
                ));
            }
        });
    }

    fn render_lfs_manager_modal(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let mut open = self.parity.lfs_modal_open;
        let status = self
            .parity
            .lfs_remote_status
            .clone()
            .unwrap_or_else(|| self.snapshot.lfs_status.clone());
        let mut pending_kind: Option<(&'static str, LfsActionKind)> = None;

        egui::Window::new(tr.lfs_title)
            .collapsible(false)
            .resizable(true)
            .default_width(540.0)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let ver_txt = if status.installed {
                        format!("Installed: {}", status.version)
                    } else {
                        "git-lfs CLI not detected or not initialized in this repo".to_string()
                    };
                    ui.label(RichText::new(ver_txt).small());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button(tr.lfs_pull_btn).clicked() {
                            pending_kind = Some((tr.lfs_pull_btn, LfsActionKind::Pull));
                        }
                        if ui.small_button("LFS Fetch").clicked() {
                            pending_kind = Some(("LFS Fetch", LfsActionKind::Fetch));
                        }
                        if ui.small_button(tr.lfs_install_btn).clicked() {
                            pending_kind = Some((tr.lfs_install_btn, LfsActionKind::Install));
                        }
                    });
                });

                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Track Pattern (.gitattributes):");
                    ui.text_edit_singleline(&mut self.parity.lfs_track_pattern_buf);
                    if ui.button(tr.lfs_track_btn).clicked()
                        && !self.parity.lfs_track_pattern_buf.trim().is_empty()
                    {
                        pending_kind = Some((
                            tr.lfs_track_btn,
                            LfsActionKind::Track(self.parity.lfs_track_pattern_buf.trim().to_string()),
                        ));
                    }
                });

                if !status.tracked_patterns.is_empty() {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for pat in &status.tracked_patterns {
                            ui.label(RichText::new(pat).monospace().small());
                            if ui.small_button("Untrack").clicked() {
                                pending_kind =
                                    Some(("Untrack", LfsActionKind::Untrack(pat.clone())));
                            }
                        }
                    });
                }

                ui.separator();
                ui.label(
                    RichText::new(format!("Tracked LFS Files ({})", status.tracked_files.len()))
                        .strong(),
                );
                egui::ScrollArea::vertical()
                    .id_salt("lfs_files_scroll")
                    .max_height(130.0)
                    .show(ui, |ui| {
                        if status.tracked_files.is_empty() {
                            ui.label(
                                RichText::new("No LFS files tracked yet.")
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
                                            RichText::new(format!("[Locked by {owner}]"))
                                                .small()
                                                .color(to_color32(self.palette.accent_amber)),
                                        );
                                        if ui.small_button(tr.lfs_unlock_btn).clicked() {
                                            pending_kind = Some((
                                                tr.lfs_unlock_btn,
                                                LfsActionKind::Unlock(f.clone(), false),
                                            ));
                                        }
                                    } else if ui.small_button(tr.lfs_lock_btn).clicked() {
                                        pending_kind = Some((
                                            tr.lfs_lock_btn,
                                            LfsActionKind::Lock(f.clone()),
                                        ));
                                    }
                                });
                            });
                        }
                    });

                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Lock Path:");
                    ui.text_edit_singleline(&mut self.parity.lfs_lock_path_buf);
                    if ui.button(tr.lfs_lock_btn).clicked()
                        && !self.parity.lfs_lock_path_buf.trim().is_empty()
                    {
                        pending_kind = Some((
                            tr.lfs_lock_btn,
                            LfsActionKind::Lock(self.parity.lfs_lock_path_buf.trim().to_string()),
                        ));
                    }
                });
            });

        self.parity.lfs_modal_open = open;
        if let Some((lbl, kind)) = pending_kind
            && let Some(repo) = self.config.active_repo_path.clone()
        {
            self.dispatch_parity_job(ctx, lbl, ParityJobOp::LfsCommand { repo, kind });
        }
    }

    fn render_gerrit_push_modal(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let mut open = self.parity.gerrit_modal_open;
        let mut trigger_push = false;

        egui::Window::new(tr.gerrit_title)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Remote:");
                    ui.text_edit_singleline(&mut self.parity.gerrit_remote);
                });
                ui.horizontal(|ui| {
                    ui.label("Target Branch:");
                    ui.text_edit_singleline(&mut self.parity.gerrit_target_branch);
                });
                ui.horizontal(|ui| {
                    ui.label("Topic (optional):");
                    ui.text_edit_singleline(&mut self.parity.gerrit_topic);
                });
                ui.horizontal(|ui| {
                    ui.label("Reviewers (comma-separated):");
                    ui.text_edit_singleline(&mut self.parity.gerrit_reviewers);
                });
                ui.checkbox(&mut self.parity.gerrit_wip, "Mark change as Work-in-Progress (wip)");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button(tr.gerrit_push_btn).clicked() {
                        trigger_push = true;
                    }
                    if ui.button(tr.clone_btn_cancel).clicked() {
                        self.parity.gerrit_modal_open = false;
                    }
                });
            });

        if !open {
            self.parity.gerrit_modal_open = false;
        }
        if trigger_push && let Some(repo) = self.config.active_repo_path.clone() {
            let reviewers: Vec<String> = self
                .parity
                .gerrit_reviewers
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let topic = (!self.parity.gerrit_topic.trim().is_empty())
                .then(|| self.parity.gerrit_topic.trim().to_string());
            let auth = self.resolve_remote_clone_auth();
            self.dispatch_parity_job(
                ctx,
                tr.gerrit_title,
                ParityJobOp::PushToGerrit {
                    repo,
                    remote: self.parity.gerrit_remote.clone(),
                    target_branch: self.parity.gerrit_target_branch.clone(),
                    topic,
                    reviewers,
                    wip: self.parity.gerrit_wip,
                    auth,
                },
            );
            self.parity.gerrit_modal_open = false;
        }
    }

    fn render_commit_dnd_action_modal(&mut self, ctx: &egui::Context) {
        let Some((src, dst)) = self.parity.pending_commit_drop.clone() else {
            return;
        };
        let tr = self.config.i18n();
        let src_short: String = src.chars().take(7).collect();
        let dst_short: String = dst.chars().take(7).collect();
        let mut chosen: Option<GraphCommitDropAction> = None;
        let mut cancel = false;

        egui::Window::new(tr.log_dnd_title)
            .collapsible(false)
            .resizable(false)
            .default_width(340.0)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(format!("Commit {src_short}  ->  Target {dst_short}"))
                        .monospace()
                        .strong(),
                );
                ui.separator();
                for (act, lbl) in [
                    (GraphCommitDropAction::ReorderBefore, tr.log_dnd_reorder_before),
                    (GraphCommitDropAction::ReorderAfter, tr.log_dnd_reorder_after),
                    (GraphCommitDropAction::SquashInto, tr.log_dnd_squash_into),
                    (GraphCommitDropAction::FixupInto, tr.log_dnd_fixup_into),
                    (GraphCommitDropAction::RebaseOnto, tr.log_dnd_rebase_onto),
                ] {
                    if ui.button(lbl).clicked() {
                        chosen = Some(act);
                    }
                }
                ui.separator();
                if ui.button(tr.clone_btn_cancel).clicked() {
                    cancel = true;
                }
            });

        if cancel {
            self.parity.pending_commit_drop = None;
        } else if let Some(action) = chosen {
            self.parity.pending_commit_drop = None;
            if let Some(repo) = self.config.active_repo_path.clone() {
                self.dispatch_parity_job(
                    ctx,
                    tr.log_dnd_title,
                    ParityJobOp::GraphCommitDrop {
                        repo,
                        source_oid: src,
                        target_oid: dst,
                        action,
                    },
                );
            }
        }
    }

    fn render_non_head_reword_modal(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let mut open = self.parity.reword_modal_open;
        let mut save = false;
        let short_oid: String = self.parity.reword_target_oid.chars().take(8).collect();
        let is_signed = self.parity.reword_target_is_signed;

        egui::Window::new(format!("{} ({short_oid})", tr.log_ctx_reword_commit))
            .collapsible(false)
            .resizable(true)
            .default_width(460.0)
            .open(&mut open)
            .show(ctx, |ui| {
                if is_signed {
                    let amber = to_color32(self.palette.accent_amber);
                    egui::Frame::NONE
                        .fill(amber.gamma_multiply(0.16))
                        .stroke(Stroke::new(1.0, amber))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            ui.label(RichText::new(tr.reword_signed_warning).small().color(amber));
                        });
                    ui.add_space(6.0);
                }

                ui.add(
                    egui::TextEdit::multiline(&mut self.parity.reword_draft)
                        .desired_rows(4)
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let can_save = !self.parity.reword_draft.trim().is_empty();
                    if ui
                        .add_enabled(can_save, egui::Button::new(tr.dlg_reword_save))
                        .clicked()
                    {
                        save = true;
                    }
                    if ui.button(tr.clone_btn_cancel).clicked() {
                        self.parity.reword_modal_open = false;
                    }
                });
            });

        if !open {
            self.parity.reword_modal_open = false;
        }
        if save && let Some(repo) = self.config.active_repo_path.clone() {
            let oid = self.parity.reword_target_oid.clone();
            let message = self.parity.reword_draft.trim().to_string();
            self.parity.reword_modal_open = false;
            self.dispatch_parity_job(
                ctx,
                tr.log_ctx_reword_commit,
                ParityJobOp::RewordNonHeadCommit { repo, oid, message },
            );
        }
    }

    fn render_jira_picker_modal(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let mut open = self.parity.jira_picker_open;
        let mut picked_msg: Option<String> = None;

        egui::Window::new(tr.commit_jira_pick)
            .collapsible(false)
            .resizable(true)
            .default_width(500.0)
            .open(&mut open)
            .show(ctx, |ui| {
                if self.parity.jira_loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Loading open Jira issues...");
                    });
                } else if let Some(err) = &self.parity.jira_error {
                    ui.label(
                        RichText::new(err)
                            .small()
                            .color(to_color32(self.palette.accent_rose)),
                    );
                } else if self.parity.jira_issues.is_empty() {
                    ui.label("No open Jira issues found.");
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("jira_issues_scroll")
                        .max_height(280.0)
                        .show(ui, |ui| {
                            for (i, issue) in self.parity.jira_issues.iter().enumerate() {
                                ui.push_id(("jira_iss", i), |ui| {
                                    ui.horizontal(|ui| {
                                        if ui
                                            .button(format!("{}: {}", issue.key, issue.summary))
                                            .clicked()
                                        {
                                            picked_msg =
                                                Some(format!("{}: {}", issue.key, issue.summary));
                                        }
                                        ui.label(
                                            RichText::new(format!("[{}]", issue.status))
                                                .small()
                                                .color(to_color32(self.palette.text_muted)),
                                        );
                                    });
                                });
                            }
                        });
                }
            });

        self.parity.jira_picker_open = open;
        if let Some(msg) = picked_msg {
            self.selection.commit_message = msg;
            self.parity.jira_picker_open = false;
        }
    }

    fn render_jira_resolve_modal(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let mut open = self.parity.jira_resolve_modal_open;
        let mut trigger_resolve = false;
        let keys = self.parity.jira_resolve_candidates.clone();

        egui::Window::new(tr.jira_resolve_prompt_title)
            .collapsible(false)
            .resizable(false)
            .default_width(400.0)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label("Pushed commits referenced the following Jira issue(s):");
                ui.add_space(4.0);
                ui.label(RichText::new(keys.join(", ")).monospace().strong());
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(tr.jira_resolve_btn).clicked() {
                        trigger_resolve = true;
                    }
                    if ui.button(tr.clone_btn_cancel).clicked() {
                        self.parity.jira_resolve_modal_open = false;
                    }
                });
            });

        if !open {
            self.parity.jira_resolve_modal_open = false;
        }
        if trigger_resolve {
            self.parity.jira_resolve_modal_open = false;
            let cfg = self.config.jira.clone();
            let comment = format!(
                "Resolved via CleverGit push on branch '{}'",
                self.snapshot.head_branch
            );
            self.dispatch_parity_job(
                ctx,
                tr.jira_resolve_btn,
                ParityJobOp::ResolveJiraIssues { cfg, keys, comment },
            );
        }
    }
}
