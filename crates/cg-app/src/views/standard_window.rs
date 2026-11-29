use cg_core::StandardSubView;
use cg_providers::CiCheckStatus;
use eframe::egui::{self, CornerRadius, FontId, RichText, Stroke, Vec2};

use crate::app::CleverGitApp;
use crate::state::RepoManagerTab;
use crate::theme::palette::{on_dark_badge, panel_border_color, to_color32};
use crate::worker::parity_jobs::ParityJobOp;

impl CleverGitApp {
    /// Guided SmartGit-style Standard Window (`Local Files` | `My History` | `History`) with
    /// Smart Pull, Feature Flow, and unified Branch + Ahead/Behind + PR + CI/CD dashboard.
    pub(crate) fn render_standard_window_perspective(&mut self, ui: &mut egui::Ui) {
        let tr = self.config.i18n();
        let ctx = ui.ctx().clone();
        let border = panel_border_color(&self.palette);
        let accent = to_color32(self.palette.accent);
        let bg_sec = to_color32(self.palette.bg_secondary);

        // Top focused Standard Window toolbar
        egui::Frame::NONE
            .fill(bg_sec)
            .stroke(Stroke::new(1.0, border))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(egui::Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (sub, lbl) in [
                        (StandardSubView::LocalFiles, tr.std_tab_local_files),
                        (StandardSubView::MyHistory, tr.std_tab_my_history),
                        (StandardSubView::History, tr.std_tab_full_history),
                    ] {
                        let selected = self.config.standard_sub_view == sub;
                        let btn = egui::Button::new(
                            RichText::new(lbl)
                                .font(FontId::proportional(12.0))
                                .strong()
                                .color(if selected {
                                    on_dark_badge(&self.palette)
                                } else {
                                    to_color32(self.palette.text_primary)
                                }),
                        )
                        .fill(if selected {
                            accent
                        } else {
                            to_color32(self.palette.bg_elevated)
                        })
                        .corner_radius(CornerRadius::same(4));
                        if ui.add(btn).clicked() && !selected {
                            self.config.standard_sub_view = sub;
                            self.mark_config_dirty(&ctx);
                        }
                    }

                    ui.separator();

                    // Smart Pull button
                    if ui
                        .small_button(tr.std_smart_pull)
                        .on_hover_text("Fetch all remotes & auto-update all unchanged local branches")
                        .clicked()
                        && let Some(repo) = self.config.active_repo_path.clone()
                    {
                        let auth = self.resolve_remote_clone_auth();
                        let rebase = self.config.pull_rebase_by_default;
                        let autostash = self.config.auto_stash_on_pull;
                        self.dispatch_parity_job(
                            &ctx,
                            tr.std_smart_pull,
                            ParityJobOp::SmartPull {
                                repo,
                                rebase,
                                autostash,
                                auth,
                            },
                        );
                    }

                    // Feature Flow button
                    if ui.small_button(tr.std_feature_flow).clicked() {
                        self.parity.feature_flow_open = true;
                    }

                    // Git LFS button
                    let lfs_count = self.snapshot.lfs_status.tracked_files.len();
                    let lfs_lbl = if lfs_count > 0 {
                        format!("LFS ({lfs_count})")
                    } else {
                        "LFS".to_string()
                    };
                    if ui.small_button(&lfs_lbl).clicked() {
                        self.parity.lfs_modal_open = true;
                        if let Some(repo) = self.config.active_repo_path.clone() {
                            self.dispatch_parity_job(
                                &ctx,
                                tr.lfs_title,
                                ParityJobOp::LfsRefreshRemote { repo },
                            );
                        }
                    }

                    // Coding Agents Worktree Orchestrator button
                    let agent_count = self.parity.agent_sessions.len();
                    let agent_lbl = if agent_count > 0 {
                        format!("{} ({agent_count})", tr.agents_title)
                    } else {
                        tr.agents_title.to_string()
                    };
                    if ui.small_button(&agent_lbl).clicked() {
                        self.parity.agents_modal_open = true;
                        if let Some(repo) = self.config.active_repo_path.clone() {
                            let prefix = self.config.coding_agent.branch_prefix.clone();
                            self.dispatch_parity_job(
                                &ctx,
                                tr.agents_title,
                                ParityJobOp::AgentListSessions {
                                    repo,
                                    branch_prefix: prefix,
                                },
                            );
                        }
                    }

                    if !self.config.ci_connectors.is_empty()
                        && ui.small_button(tr.std_refresh_ci).clicked()
                    {
                        self.parity.external_ci_loading = true;
                        let connectors = self.config.ci_connectors.clone();
                        self.dispatch_parity_job(
                            &ctx,
                            tr.std_refresh_ci,
                            ParityJobOp::RefreshExternalCi { connectors },
                        );
                    }
                });
            });

        ui.add_space(6.0);

        match self.config.standard_sub_view {
            StandardSubView::LocalFiles => {
                // Focused Working Tree tile grid (Local Files + Changes + Commit)
                self.render_resizable_movable_tile_grid_public(ui, true);
            }
            StandardSubView::MyHistory => {
                self.render_standard_my_history_view(ui, &ctx);
            }
            StandardSubView::History => {
                self.render_log_graph_perspective(ui);
            }
        }
    }

    fn render_standard_my_history_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let border = panel_border_color(&self.palette);
        let bg_panel = to_color32(self.palette.bg_primary);
        let muted = to_color32(self.palette.text_muted);

        let mut checkout_branch: Option<String> = None;
        let mut integrate_branch = false;
        let mut finish_branch: Option<String> = None;

        egui::ScrollArea::vertical()
            .id_salt("cg_std_my_history_scroll")
            .show(ui, |ui| {
                egui::Frame::NONE
                    .fill(bg_panel)
                    .stroke(Stroke::new(1.0, border))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} ({})",
                                tr.std_my_branches,
                                self.snapshot.branches_local.len()
                            ))
                            .strong()
                            .size(13.0),
                        );
                        ui.add_space(6.0);
                        let branches = self.snapshot.branches_local.clone();
                        if branches.is_empty() {
                            ui.label(RichText::new("No local branches loaded.").color(muted));
                        } else {
                            for (idx, br) in branches.iter().enumerate() {
                                self.render_my_history_branch_card(
                                    ui,
                                    idx,
                                    br,
                                    &mut checkout_branch,
                                    &mut integrate_branch,
                                    &mut finish_branch,
                                );
                                ui.add_space(4.0);
                            }
                        }
                    });

                ui.add_space(8.0);
                self.render_my_history_ci_panel(ui);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
                    if ui
                        .button(format!(
                            "{} ({})",
                            tr.tree_stashes,
                            self.snapshot.stashes.len()
                        ))
                        .clicked()
                    {
                        self.modals.show_stash_modal = true;
                    }
                    if ui.button(tr.mgr_tab_reflog).clicked() {
                        self.open_repo_manager_tab(ctx, RepoManagerTab::Reflog);
                    }
                });
            });

        if let Some(br) = checkout_branch {
            self.checkout_target_with_autostash(ctx, &br);
        }
        if integrate_branch && let Some(repo) = self.config.active_repo_path.clone() {
            let trunk = self.parity.ff_selected_trunk.clone();
            let auth = self.resolve_remote_clone_auth();
            self.dispatch_parity_job(
                ctx,
                tr.ff_integrate_btn,
                ParityJobOp::FeatureFlowIntegrate { repo, trunk, auth },
            );
        }
        if let Some(fb) = finish_branch && let Some(repo) = self.config.active_repo_path.clone() {
            let trunk = self.parity.ff_selected_trunk.clone();
            let cfg = self.config.feature_flow.clone();
            let mode = self.parity.ff_finish_mode;
            let auth = self.resolve_remote_clone_auth();
            self.dispatch_parity_job(
                ctx,
                tr.ff_finish_btn,
                ParityJobOp::FeatureFlowFinish {
                    repo,
                    cfg,
                    trunk,
                    feature_branch: fb,
                    mode,
                    auth,
                },
            );
        }
    }

    fn render_my_history_branch_card(
        &self,
        ui: &mut egui::Ui,
        idx: usize,
        br: &cg_git::BranchInfo,
        checkout_branch: &mut Option<String>,
        integrate_branch: &mut bool,
        finish_branch: &mut Option<String>,
    ) {
        let tr = self.config.i18n();
        let border = panel_border_color(&self.palette);
        let bg_panel = to_color32(self.palette.bg_primary);
        let bg_elev = to_color32(self.palette.bg_elevated);
        let accent = to_color32(self.palette.accent);
        let mint = to_color32(self.palette.accent_mint);
        let rose = to_color32(self.palette.accent_rose);
        let amber = to_color32(self.palette.accent_amber);
        let muted = to_color32(self.palette.text_muted);

        ui.push_id(("my_hist_br", idx), |ui| {
            egui::Frame::NONE
                .fill(if br.is_current { bg_elev } else { bg_panel })
                .stroke(Stroke::new(1.0, if br.is_current { accent } else { border }))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if br.is_current {
                            ui.label(RichText::new("HEAD").small().strong().color(accent));
                        }
                        ui.label(RichText::new(&br.name).strong().monospace());
                        if br.ahead > 0 || br.behind > 0 {
                            ui.label(
                                RichText::new(format!("+{} / -{}", br.ahead, br.behind))
                                    .small()
                                    .color(amber),
                            );
                        } else if br.upstream.is_some() {
                            ui.label(RichText::new("up-to-date").small().color(mint));
                        }

                        if let Some(pr) = self
                            .hosting_ui
                            .pull_requests
                            .iter()
                            .find(|p| p.source_branch == br.name)
                        {
                            let pr_col = match pr.ci_status {
                                CiCheckStatus::Success => mint,
                                CiCheckStatus::Failed => rose,
                                CiCheckStatus::Running => accent,
                                CiCheckStatus::Warning => amber,
                            };
                            ui.label(
                                RichText::new(format!("PR #{} [{}]", pr.number, pr.ci_status.label()))
                                    .small()
                                    .strong()
                                    .color(pr_col),
                            );
                        }

                        if let Some(ci) = self.parity.external_ci_builds.iter().find(|b| {
                            b.branch == br.name
                                || (!b.commit_sha.is_empty()
                                    && (br.head_oid.starts_with(&b.commit_sha)
                                        || b.commit_sha.starts_with(&br.head_oid)))
                        }) {
                            let ci_col = match ci.status {
                                CiCheckStatus::Success => mint,
                                CiCheckStatus::Failed => rose,
                                CiCheckStatus::Running => accent,
                                CiCheckStatus::Warning => amber,
                            };
                            if ui
                                .small_button(
                                    RichText::new(format!("{}: {}", ci.kind.label(), ci.summary))
                                        .color(ci_col),
                                )
                                .clicked()
                            {
                                let _ = cg_providers::HostingIntegration::open_url_in_browser(
                                    &ci.web_url,
                                );
                            }
                        }

                        if !br.is_current && ui.small_button(tr.sb_checkout).clicked() {
                            *checkout_branch = Some(br.name.clone());
                        }
                        if br.is_current
                            && br.name.starts_with(&self.config.feature_flow.feature_prefix)
                        {
                            if ui.small_button(tr.ff_integrate_btn).clicked() {
                                *integrate_branch = true;
                            }
                            if ui.small_button(tr.ff_finish_btn).clicked() {
                                *finish_branch = Some(br.name.clone());
                            }
                        }
                    });
                    if !br.last_subject.is_empty() {
                        ui.label(RichText::new(&br.last_subject).small().color(muted));
                    }
                });
        });
    }

    fn render_my_history_ci_panel(&self, ui: &mut egui::Ui) {
        if self.parity.external_ci_builds.is_empty() && self.parity.external_ci_errors.is_empty() {
            return;
        }
        let tr = self.config.i18n();
        let border = panel_border_color(&self.palette);
        let bg_panel = to_color32(self.palette.bg_primary);
        let accent = to_color32(self.palette.accent);
        let mint = to_color32(self.palette.accent_mint);
        let rose = to_color32(self.palette.accent_rose);
        let amber = to_color32(self.palette.accent_amber);

        egui::Frame::NONE
            .fill(bg_panel)
            .stroke(Stroke::new(1.0, border))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.label(RichText::new(tr.std_ci_status).strong().size(13.0));
                ui.add_space(4.0);
                for err in &self.parity.external_ci_errors {
                    ui.label(RichText::new(err).small().color(rose));
                }
                for (i, b) in self.parity.external_ci_builds.iter().take(12).enumerate() {
                    ui.push_id(("ci_build_row", i), |ui| {
                        ui.horizontal(|ui| {
                            let col = match b.status {
                                CiCheckStatus::Success => mint,
                                CiCheckStatus::Failed => rose,
                                CiCheckStatus::Running => accent,
                                CiCheckStatus::Warning => amber,
                            };
                            ui.label(
                                RichText::new(format!("[{}]", b.kind.label()))
                                    .small()
                                    .strong()
                                    .color(col),
                            );
                            ui.label(RichText::new(&b.branch).monospace().small());
                            ui.label(RichText::new(&b.summary).small().color(col));
                            if !b.web_url.is_empty() && ui.small_button("Open").clicked() {
                                let _ = cg_providers::HostingIntegration::open_url_in_browser(
                                    &b.web_url,
                                );
                            }
                        });
                    });
                }
            });
    }
}
