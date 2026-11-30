use cg_core::{CodingAgentKind, WindowPerspective};
use cg_git::AgentSession;
use eframe::egui::{self, CornerRadius, RichText, Stroke};

use crate::app::CleverGitApp;
use crate::modals::{DetachedDialogSpec, dialog_frame_colors, show_detached_dialog};
use crate::theme::palette::{panel_border_color, to_color32};
use crate::worker::parity_jobs::ParityJobOp;
use crate::worker::{LocalGitOp, MutationPostHint};

impl CleverGitApp {
    /// Coding Agents Worktree Orchestrator (SmartGit 26.2 parity + Antigravity `agy` / Claude / Codex):
    /// spawns coding agents inside isolated Git worktrees & branches, lets you review produced commits
    /// in the Graph, selectively cherry-pick them, or clean up the worktree.
    pub(crate) fn render_coding_agents_modal(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let mut open = self.parity.agents_modal_open;
        let mut pending_parity: Option<(&'static str, ParityJobOp)> = None;
        let mut pending_cherry_pick: Option<String> = None;
        let mut inspect_commit_oid: Option<String> = None;
        let colors = dialog_frame_colors(&self.palette);

        show_detached_dialog(
            ctx,
            colors,
            DetachedDialogSpec {
                id: "cg_coding_agents_modal",
                title: tr.agents_title,
                default_size: [700.0, 520.0],
                min_size: [520.0, 360.0],
                embedded_max_size: None,
                resizable: true,
                show_close_x: true,
            },
            &mut open,
            |vp_ctx, ui| {
                self.render_agents_cli_and_create(ui, vp_ctx, &mut pending_parity);
                ui.add_space(6.0);
                let sessions = self.parity.agent_sessions.clone();
                if self.parity.agent_selected_slug.is_none()
                    && let Some(first) = sessions.first()
                {
                    self.parity.agent_selected_slug = Some(first.slug.clone());
                }
                self.render_agents_sessions_panel(
                    ui,
                    &sessions,
                    &mut pending_parity,
                    &mut inspect_commit_oid,
                    &mut pending_cherry_pick,
                );
                ui.add_space(6.0);
                self.render_agents_prompt_runner(ui, &sessions, &mut pending_parity);
            },
        );

        self.parity.agents_modal_open = open;
        if let Some((lbl, op)) = pending_parity {
            self.dispatch_parity_job(ctx, lbl, op);
        }
        if let Some(oid) = inspect_commit_oid {
            self.parity.agents_modal_open = false;
            self.config.active_perspective = WindowPerspective::LogGraph;
            self.selection.log_scroll_to_selected = true;
            self.request_select_commit(ctx, &oid);
        }
        if let Some(oid) = pending_cherry_pick
            && let Some(repo) = self.config.active_repo_path.clone()
        {
            self.dispatch_local_git_action(
                ctx,
                LocalGitOp::CherryPick {
                    repo,
                    oid: oid.clone(),
                    no_commit: false,
                },
                tr.log_ctx_cherry_pick,
                format!("Cherry-picked agent commit {}", &oid[..oid.len().min(7)]),
                MutationPostHint::None,
            );
        }
    }

    fn render_agents_cli_and_create(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        pending_parity: &mut Option<(&'static str, ParityJobOp)>,
    ) {
        let tr = self.config.i18n();
        ui.horizontal_wrapped(|ui| {
            ui.label("Agent CLI:");
            for &kind in CodingAgentKind::all() {
                if ui
                    .selectable_label(self.config.coding_agent.kind == kind, kind.label())
                    .clicked()
                {
                    self.config.coding_agent.kind = kind;
                    self.mark_config_dirty(ctx);
                }
            }
            if self.config.coding_agent.kind == CodingAgentKind::Custom {
                ui.add(
                    egui::TextEdit::singleline(&mut self.config.coding_agent.custom_command)
                        .hint_text("custom-agent-cli")
                        .desired_width(140.0),
                );
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Task Name:");
            ui.add(
                egui::TextEdit::singleline(&mut self.parity.agent_task_name)
                    .hint_text("refactor-auth")
                    .desired_width(180.0),
            );
            ui.label("Base:");
            ui.add(
                egui::TextEdit::singleline(&mut self.parity.agent_base_ref).desired_width(90.0),
            );
            let can_create = !self.parity.agent_task_name.trim().is_empty();
            if ui
                .add_enabled(can_create, egui::Button::new(tr.agents_new_session))
                .clicked()
                && let Some(repo) = self.config.active_repo_path.clone()
            {
                *pending_parity = Some((
                    tr.agents_new_session,
                    ParityJobOp::AgentCreateSession {
                        repo,
                        branch_prefix: self.config.coding_agent.branch_prefix.clone(),
                        task_name: self.parity.agent_task_name.trim().to_string(),
                        base_ref: self.parity.agent_base_ref.trim().to_string(),
                    },
                ));
                self.parity.agent_task_name.clear();
            }
        });
    }

    fn render_agents_sessions_panel(
        &mut self,
        ui: &mut egui::Ui,
        sessions: &[AgentSession],
        pending_parity: &mut Option<(&'static str, ParityJobOp)>,
        inspect_commit_oid: &mut Option<String>,
        pending_cherry_pick: &mut Option<String>,
    ) {
        let tr = self.config.i18n();
        let border = panel_border_color(&self.palette);
        let accent = to_color32(self.palette.accent);
        let mint = to_color32(self.palette.accent_mint);
        let amber = to_color32(self.palette.accent_amber);
        let muted = to_color32(self.palette.text_muted);

        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_secondary))
            .stroke(Stroke::new(1.0, border))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!("Active Isolated Worktrees ({})", sessions.len()))
                        .strong(),
                );
                if sessions.is_empty() {
                    ui.label(
                        RichText::new(
                            "No active agent worktrees. Create one above to run coding agents safely off your working tree.",
                        )
                        .small()
                        .color(muted),
                    );
                }
                for (i, sess) in sessions.iter().enumerate() {
                    let is_sel =
                        self.parity.agent_selected_slug.as_deref() == Some(sess.slug.as_str());
                    ui.push_id(("agent_sess", i), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .selectable_label(
                                    is_sel,
                                    RichText::new(&sess.branch).monospace().strong(),
                                )
                                .clicked()
                            {
                                self.parity.agent_selected_slug = Some(sess.slug.clone());
                            }
                            ui.label(
                                RichText::new(format!("{} commit(s)", sess.commit_count))
                                    .small()
                                    .color(mint),
                            );
                            if sess.is_dirty {
                                ui.label(RichText::new("[dirty]").small().color(amber));
                            }
                            if ui.small_button(tr.agents_cleanup).clicked()
                                && let Some(repo) = self.config.active_repo_path.clone()
                            {
                                *pending_parity = Some((
                                    tr.agents_cleanup,
                                    ParityJobOp::AgentCleanupSession {
                                        repo,
                                        branch_prefix: self
                                            .config
                                            .coding_agent
                                            .branch_prefix
                                            .clone(),
                                        worktree_path: sess.worktree_path.clone(),
                                        branch: sess.branch.clone(),
                                        delete_branch: true,
                                    },
                                ));
                            }
                        });
                        if is_sel && !sess.commits.is_empty() {
                            for (ci, c) in sess.commits.iter().take(6).enumerate() {
                                ui.push_id(("agent_c", i, ci), |ui| {
                                    ui.horizontal(|ui| {
                                        ui.add_space(16.0);
                                        ui.label(
                                            RichText::new(&c.short_oid)
                                                .monospace()
                                                .small()
                                                .color(accent),
                                        );
                                        ui.label(RichText::new(&c.subject).small());
                                        if ui.small_button("Graph").clicked() {
                                            *inspect_commit_oid = Some(c.oid.clone());
                                        }
                                        if ui.small_button(tr.log_ctx_cherry_pick).clicked() {
                                            *pending_cherry_pick = Some(c.oid.clone());
                                        }
                                    });
                                });
                            }
                        }
                    });
                }
            });
    }

    fn render_agents_prompt_runner(
        &mut self,
        ui: &mut egui::Ui,
        sessions: &[AgentSession],
        pending_parity: &mut Option<(&'static str, ParityJobOp)>,
    ) {
        let tr = self.config.i18n();
        let active_sess = sessions
            .iter()
            .find(|s| self.parity.agent_selected_slug.as_deref() == Some(s.slug.as_str()));
        ui.label(RichText::new("Prompt for Selected Agent Worktree:").strong());
        ui.add(
            egui::TextEdit::multiline(&mut self.parity.agent_prompt)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("e.g. Implement unit tests for parser edge cases and commit cleanly..."),
        );
        ui.horizontal(|ui| {
            let can_run = active_sess.is_some()
                && !self.parity.agent_running
                && !self.parity.agent_prompt.trim().is_empty();
            if ui
                .add_enabled(can_run, egui::Button::new(tr.agents_run_prompt))
                .clicked()
                && let (Some(repo), Some(sess)) =
                    (self.config.active_repo_path.clone(), active_sess)
            {
                let prog = match self.config.coding_agent.kind {
                    CodingAgentKind::Custom => {
                        self.config.coding_agent.custom_command.trim().to_string()
                    }
                    other => other.default_command().to_string(),
                };
                self.parity.agent_running = true;
                *pending_parity = Some((
                    tr.agents_run_prompt,
                    ParityJobOp::AgentRunPrompt {
                        repo,
                        branch_prefix: self.config.coding_agent.branch_prefix.clone(),
                        worktree_path: sess.worktree_path.clone(),
                        program: prog,
                        prompt: self.parity.agent_prompt.trim().to_string(),
                    },
                ));
            }
            if self.parity.agent_running {
                ui.spinner();
                ui.label("Agent running in isolated worktree...");
            }
        });

        if !self.parity.agent_output_log.is_empty() {
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .id_salt("agent_log_scroll")
                .max_height(130.0)
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(&self.parity.agent_output_log)
                            .monospace()
                            .size(11.0),
                    );
                });
        }
    }
}
