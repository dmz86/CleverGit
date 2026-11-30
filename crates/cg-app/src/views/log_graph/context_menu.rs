use cg_git::{CommitNode, RefBadgeKind, ResetMode};
use eframe::egui::{self, RichText};

use crate::app::CleverGitApp;
use crate::state::PendingConfirmAction;
use crate::theme::to_color32;
use crate::worker::{LocalGitOp, MutationPostHint};

impl CleverGitApp {
    /// Comprehensive right-click context menu for any commit in the Commit Graph or Journal.
    pub(crate) fn render_commit_context_menu(
        &mut self,
        ui: &mut egui::Ui,
        commit: &CommitNode,
        idx: usize,
    ) {
        let tr = self.config.i18n();
        let ctx = ui.ctx().clone();
        ui.set_min_width(240.0);
        let subj_short: String = commit.subject.chars().take(42).collect();
        ui.label(
            RichText::new(format!("{} — {}", commit.short_oid, subj_short))
                .strong()
                .size(11.5),
        );
        ui.separator();

        for badge in &commit.refs {
            if matches!(badge.kind, RefBadgeKind::LocalBranch | RefBadgeKind::RemoteBranch) {
                let target_br = if badge.kind == RefBadgeKind::RemoteBranch {
                    self.snapshot
                        .remotes
                        .iter()
                        .find_map(|rem| {
                            badge
                                .name
                                .strip_prefix(&rem.name)
                                .and_then(|rest| rest.strip_prefix('/'))
                        })
                        .or_else(|| badge.name.split_once('/').map(|(_, rest)| rest))
                        .unwrap_or(&badge.name)
                        .to_string()
                } else {
                    badge.name.clone()
                };
                if ui
                    .button(format!("{} '{target_br}'", tr.log_ctx_checkout_branch))
                    .on_hover_text(tr.sb_checkout)
                    .clicked()
                {
                    ui.close_menu();
                    self.checkout_target_with_autostash(&ctx, &target_br);
                }
            }
        }
        if ui
            .button(format!("{} ({})", tr.log_ctx_checkout_detached, commit.short_oid))
            .clicked()
        {
            ui.close_menu();
            self.request_select_commit(&ctx, &commit.oid);
            self.checkout_target_with_autostash(&ctx, &commit.oid);
        }

        ui.separator();
        if ui.button(tr.log_ctx_create_branch).clicked() {
            ui.close_menu();
            self.request_select_commit(&ctx, &commit.oid);
            self.modals.branch_modal_start_point = commit.oid.clone();
            self.modals.show_branch_modal = true;
        }
        if ui.button(tr.log_ctx_create_tag).clicked() {
            ui.close_menu();
            self.request_select_commit(&ctx, &commit.oid);
            self.modals.tag_modal_target = commit.oid.clone();
            self.modals.show_tag_modal = true;
        }

        ui.separator();
        self.render_commit_menu_reset_and_rebase(ui, &ctx, commit);
        ui.separator();
        self.render_commit_menu_rewrite_and_ai(ui, &ctx, commit, idx);
    }

    fn render_commit_menu_reset_and_rebase(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        commit: &CommitNode,
    ) {
        let tr = self.config.i18n();
        let head_lbl = if self.snapshot.head_branch.is_empty() {
            "HEAD"
        } else {
            &self.snapshot.head_branch
        };
        ui.menu_button(format!("{} ({head_lbl})", tr.log_ctx_reset_to_here), |ui| {
            if ui.button(tr.log_ctx_reset_soft_desc).clicked() {
                ui.close_menu();
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.dispatch_local_git_action(
                        ctx,
                        LocalGitOp::ResetToCommit {
                            repo,
                            oid: commit.oid.clone(),
                            mode: ResetMode::Soft,
                        },
                        tr.log_ctx_reset_soft_desc,
                        format!("{} ({})", tr.log_ctx_reset_soft_desc, commit.short_oid),
                        MutationPostHint::None,
                    );
                }
            }
            if ui.button(tr.log_ctx_reset_mixed_desc).clicked() {
                ui.close_menu();
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.dispatch_local_git_action(
                        ctx,
                        LocalGitOp::ResetToCommit {
                            repo,
                            oid: commit.oid.clone(),
                            mode: ResetMode::Mixed,
                        },
                        tr.log_ctx_reset_mixed_desc,
                        format!("{} ({})", tr.log_ctx_reset_mixed_desc, commit.short_oid),
                        MutationPostHint::None,
                    );
                }
            }
            if ui
                .button(
                    RichText::new(tr.log_ctx_reset_hard_desc)
                        .color(to_color32(self.palette.diff_del_fg)),
                )
                .clicked()
            {
                ui.close_menu();
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.request_confirmation(PendingConfirmAction::ResetHard {
                        repo,
                        oid: commit.oid.clone(),
                        short_oid: commit.short_oid.clone(),
                    });
                }
            }
        });

        if ui.button(tr.log_ctx_cherry_pick).clicked() {
            ui.close_menu();
            if let Some(repo) = self.config.active_repo_path.clone() {
                self.dispatch_local_git_action(
                    ctx,
                    LocalGitOp::CherryPick { repo, oid: commit.oid.clone(), no_commit: false },
                    tr.log_ctx_cherry_pick,
                    format!("{} ({})", tr.log_ctx_cherry_pick, commit.short_oid),
                    MutationPostHint::None,
                );
            }
        }
        if ui.button(tr.log_ctx_cherry_pick_nocommit).clicked() {
            ui.close_menu();
            if let Some(repo) = self.config.active_repo_path.clone() {
                self.dispatch_local_git_action(
                    ctx,
                    LocalGitOp::CherryPick { repo, oid: commit.oid.clone(), no_commit: true },
                    tr.log_ctx_cherry_pick_nocommit,
                    format!("{} ({})", tr.log_ctx_cherry_pick_nocommit, commit.short_oid),
                    MutationPostHint::None,
                );
            }
        }
        if ui.button(tr.log_ctx_revert).clicked() {
            ui.close_menu();
            if let Some(repo) = self.config.active_repo_path.clone() {
                self.dispatch_local_git_action(
                    ctx,
                    LocalGitOp::RevertCommit { repo, oid: commit.oid.clone() },
                    tr.log_ctx_revert,
                    format!("{} ({})", tr.log_ctx_revert, commit.short_oid),
                    MutationPostHint::None,
                );
            }
        }
        if !commit.is_head {
            if ui.button(tr.log_ctx_merge_into).clicked() {
                ui.close_menu();
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.dispatch_local_git_action(
                        ctx,
                        LocalGitOp::MergeBranch {
                            repo,
                            branch: commit.oid.clone(),
                            no_ff: false,
                            squash: false,
                        },
                        tr.tb_merge,
                        format!("{} ({})", tr.tb_merge, commit.short_oid),
                        MutationPostHint::None,
                    );
                }
            }
            if ui.button(tr.log_ctx_rebase_onto).clicked() {
                ui.close_menu();
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.dispatch_local_git_action(
                        ctx,
                        LocalGitOp::RebaseOnto { repo, onto: commit.oid.clone() },
                        tr.tb_rebase,
                        format!("{} ({})", tr.tb_rebase, commit.short_oid),
                        MutationPostHint::None,
                    );
                }
            }
            if ui.button(tr.log_ctx_irebase_here).clicked() {
                ui.close_menu();
                self.request_open_interactive_rebase(ctx, &commit.oid);
            }
        }
    }

    fn render_commit_menu_rewrite_and_ai(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        commit: &CommitNode,
        idx: usize,
    ) {
        let tr = self.config.i18n();
        let is_filtered = self.parity.log_filtered_commits.is_some();
        let reword_lbl = if commit.is_head || (!is_filtered && idx == 0) {
            tr.log_ctx_reword_head
        } else {
            tr.log_ctx_reword_commit
        };
        if ui.button(reword_lbl).clicked() {
            ui.close_menu();
            self.parity.reword_target_oid = commit.oid.clone();
            self.parity.reword_draft =
                crate::views::workspace::commit_ergonomics::format_full_commit_message(commit);
            self.parity.reword_target_is_signed = commit.is_signed;
            self.parity.reword_modal_open = true;
        }
        if ui.button(tr.log_ctx_modify_commit).clicked() {
            ui.close_menu();
            if let Some(repo) = self.config.active_repo_path.clone() {
                self.dispatch_parity_job(
                    ctx,
                    tr.log_ctx_modify_commit,
                    crate::worker::parity_jobs::ParityJobOp::ModifyNonHeadCommitStart {
                        repo,
                        oid: commit.oid.clone(),
                    },
                );
            }
        }
        if ui.button(tr.log_ctx_split_commit).clicked() {
            ui.close_menu();
            if let Some(repo) = self.config.active_repo_path.clone() {
                self.dispatch_parity_job(
                    ctx,
                    tr.log_ctx_split_commit,
                    crate::worker::parity_jobs::ParityJobOp::SplitCommitStart {
                        repo,
                        oid: commit.oid.clone(),
                    },
                );
            }
        }
        if !is_filtered && idx >= 1 {
            let count = idx + 1;
            if ui
                .button(format!("{} ({count})", tr.log_ctx_squash_down))
                .clicked()
            {
                ui.close_menu();
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.request_confirmation(PendingConfirmAction::SquashCommits {
                        repo,
                        count,
                        message: commit.subject.clone(),
                    });
                }
            }
        }
        if ui
            .add_enabled(!self.jobs.is_ai_busy(), egui::Button::new(tr.log_ctx_explain_ai))
            .clicked()
        {
            ui.close_menu();
            self.spawn_ai_explain_commit(ctx, &commit.oid, &commit.subject);
        }

        ui.separator();
        self.render_commit_menu_copy_and_patch(ui, ctx, commit);
    }

    fn render_commit_menu_copy_and_patch(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        commit: &CommitNode,
    ) {
        let tr = self.config.i18n();
        if ui.button(tr.patch_export_commit).clicked() {
            ui.close_menu();
            self.open_patch_dialog_export_commit(ctx, &commit.oid);
        }
        if ui
            .button(format!("{} ({})", tr.log_ctx_copy_short_sha, commit.short_oid))
            .clicked()
        {
            ui.ctx().copy_text(commit.short_oid.clone());
            self.modals.status_toast =
                format!("{}: {}", tr.log_ctx_copy_short_sha, commit.short_oid);
            ui.close_menu();
        }
        if ui.button(tr.log_ctx_copy_full_sha).clicked() {
            ui.ctx().copy_text(commit.oid.clone());
            self.modals.status_toast = format!("{}: {}", tr.log_ctx_copy_full_sha, commit.oid);
            ui.close_menu();
        }
        if ui.button(tr.log_ctx_copy_subject).clicked() {
            ui.ctx().copy_text(commit.subject.clone());
            self.modals.status_toast = tr.log_ctx_copy_subject.to_string();
            ui.close_menu();
        }
        if ui.button(tr.log_ctx_copy_smartlink).clicked() {
            let remote_url = self.snapshot.remotes.first().map(|r| r.fetch_url.as_str());
            let link = cg_core::build_smart_link(remote_url, &commit.oid, None, None);
            ui.ctx().copy_text(link.clone());
            self.modals.status_toast = format!("{}: {link}", tr.log_ctx_copy_smartlink);
            ui.close_menu();
        }

        // User-configured External Custom Tools scoped to Commit
        let commit_tools: Vec<cg_core::ExternalCustomTool> = self
            .config
            .external_custom_tools
            .iter()
            .filter(|t| t.scope == cg_core::ExternalToolScope::Commit && !t.program.trim().is_empty())
            .cloned()
            .collect();
        if !commit_tools.is_empty() {
            ui.separator();
            ui.menu_button(tr.log_ctx_external_tools, |ui| {
                for tool in &commit_tools {
                    if ui.button(&tool.name).clicked() {
                        ui.close_menu();
                        if let Some(repo) = self.config.active_repo_path.clone() {
                            let mut vars = std::collections::HashMap::new();
                            vars.insert("${SHA}", commit.oid.clone());
                            vars.insert("${SHORT_SHA}", commit.short_oid.clone());
                            vars.insert("${SUBJECT}", commit.subject.clone());
                            vars.insert("${BRANCH}", self.snapshot.head_branch.clone());
                            vars.insert("${REPO}", repo.to_string_lossy().to_string());
                            match cg_git::launch_external_tool(
                                &tool.program,
                                &tool.args_template,
                                &vars,
                                &repo,
                            ) {
                                Ok(msg) => self.report_engine_ok(msg),
                                Err(e) => self.report_engine_error(&tool.name, e),
                            }
                        }
                    }
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cg_core::WorkspaceConfig;

    #[test]
    fn context_menu_guards_head_label_and_squash_when_filtered() {
        let non_head = CommitNode {
            oid: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".to_string(),
            short_oid: "bbbbbbb".to_string(),
            parents: Vec::new(),
            author_name: "Dev".to_string(),
            author_email: "dev@example.com".to_string(),
            timestamp: 1_700_000_000,
            date_relative: "1h".to_string(),
            subject: "Second commit".to_string(),
            body: String::new(),
            refs: Vec::new(),
            is_head: false,
            is_unpushed: false,
            is_signed: false,
        };
        let render_menu = |app: &mut CleverGitApp, idx: usize| -> Vec<String> {
            let ctx = egui::Context::default();
            let out = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_commit_context_menu(ui, &non_head, idx);
                });
            });
            let mut texts = Vec::new();
            crate::tests::collect_egui_text_shapes(&out.shapes, &mut texts);
            texts
        };

        let mut app_filtered = CleverGitApp::new_for_test(WorkspaceConfig::default());
        let tr = app_filtered.config.i18n();
        app_filtered.parity.log_filtered_commits = Some(vec![non_head.clone()]);
        let filtered_texts = render_menu(&mut app_filtered, 0);
        assert!(
            !filtered_texts.iter().any(|t| t == tr.log_ctx_reword_head),
            "Reword (HEAD) must be absent when filtered for non-HEAD commit: {filtered_texts:?}"
        );
        assert!(
            filtered_texts.iter().any(|t| t == tr.log_ctx_reword_commit),
            "expected generic reword label when filtered: {filtered_texts:?}"
        );
        let filtered_idx1_texts = render_menu(&mut app_filtered, 1);
        assert!(
            !filtered_idx1_texts
                .iter()
                .any(|t| t.contains(tr.log_ctx_squash_down)),
            "Squash down must be absent when filtered: {filtered_idx1_texts:?}"
        );

        let mut app_unfiltered = CleverGitApp::new_for_test(WorkspaceConfig::default());
        let unfiltered_texts = render_menu(&mut app_unfiltered, 1);
        assert!(
            unfiltered_texts
                .iter()
                .any(|t| t == &format!("{} (2)", tr.log_ctx_squash_down)),
            "expected Squash down (2) when unfiltered at idx=1: {unfiltered_texts:?}"
        );
    }
}
