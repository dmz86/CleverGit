use cg_core::I18n;
use eframe::egui::{self, Align, Layout, RichText};

use crate::app::CleverGitApp;
use crate::modals::{DetachedDialogSpec, dialog_frame_colors, show_detached_dialog};
use crate::state::GitFlowTab;
use crate::theme::to_color32;
use crate::worker::{LocalGitOp, MutationPostHint};

enum GitFlowAction {
    Init,
    Start(GitFlowTab),
    Finish(GitFlowTab),
}

impl CleverGitApp {
    pub(crate) fn render_git_flow_modal(&mut self, ctx: &egui::Context) {
        if !self.modals.workflows.git_flow.open {
            return;
        }
        let tr = self.config.i18n();
        let mut open = self.modals.workflows.git_flow.open;
        let mut close_now = false;
        let mut pending: Option<GitFlowAction> = None;
        let gf_cfg = self.config.git_flow.clone();
        let active_branches = self.collect_git_flow_branches();
        let colors = dialog_frame_colors(&self.palette);

        show_detached_dialog(
            ctx,
            colors,
            DetachedDialogSpec {
                id: "cg_git_flow_modal",
                title: tr.gf_title,
                default_size: [540.0, 420.0],
                min_size: [440.0, 320.0],
                embedded_max_size: None,
                resizable: true,
                show_close_x: true,
            },
            &mut open,
            |vp_ctx, ui| {
                self.render_modal_inline_error_strip(ui);
                ui.horizontal(|ui| {
                    for (m, lbl) in [
                        (cg_core::GitFlowMode::Classic, tr.gf_mode_classic),
                        (cg_core::GitFlowMode::Light, tr.gf_mode_light),
                    ] {
                        if ui
                            .selectable_label(self.config.git_flow.mode == m, lbl)
                            .clicked()
                        {
                            self.config.git_flow.mode = m;
                            if m == cg_core::GitFlowMode::Light {
                                self.modals.workflows.git_flow.tab = GitFlowTab::Feature;
                            }
                            self.mark_config_dirty(vp_ctx);
                        }
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let info_txt = if self.config.git_flow.mode == cg_core::GitFlowMode::Light {
                        format!("Trunk '{}'", gf_cfg.main_branch)
                    } else {
                        format!(
                            "{} '{}'  |  {} '{}'",
                            tr.pref_gf_main, gf_cfg.main_branch, tr.pref_gf_develop, gf_cfg.develop_branch
                        )
                    };
                    ui.label(
                        RichText::new(info_txt)
                            .size(11.5)
                            .color(to_color32(self.palette.text_muted)),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(tr.gf_init_btn).clicked() {
                            pending = Some(GitFlowAction::Init);
                        }
                    });
                });
                ui.separator();
                self.render_git_flow_tabs(ui, tr);
                ui.add_space(6.0);
                self.render_git_flow_tab_body(ui, tr, &active_branches, &mut pending);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(tr.cs_dismiss).clicked() {
                            close_now = true;
                        }
                    });
                });
            },
        );

        if close_now || !open {
            self.modals.workflows.git_flow.open = false;
        } else if let Some(action) = pending {
            self.dispatch_git_flow_action(ctx, action);
        }
    }

    fn collect_git_flow_branches(&self) -> Vec<String> {
        let gf = &self.config.git_flow;
        let prefix = match self.modals.workflows.git_flow.tab {
            GitFlowTab::Feature => gf.feature_prefix.as_str(),
            GitFlowTab::Release => gf.release_prefix.as_str(),
            GitFlowTab::Hotfix => gf.hotfix_prefix.as_str(),
            GitFlowTab::Support => gf.support_prefix.as_str(),
        };
        self.snapshot
            .branches_local
            .iter()
            .filter(|b| b.name.starts_with(prefix))
            .map(|b| b.name.clone())
            .collect()
    }

    fn render_git_flow_tabs(&mut self, ui: &mut egui::Ui, tr: &'static I18n) {
        let st = &mut self.modals.workflows.git_flow;
        ui.horizontal(|ui| {
            for (tab, label) in [
                (GitFlowTab::Feature, tr.gf_tab_feature),
                (GitFlowTab::Release, tr.gf_tab_release),
                (GitFlowTab::Hotfix, tr.gf_tab_hotfix),
                (GitFlowTab::Support, tr.gf_tab_support),
            ] {
                if ui.selectable_label(st.tab == tab, label).clicked() {
                    st.tab = tab;
                    st.finish_target.clear();
                }
            }
        });
    }

    fn render_git_flow_tab_body(
        &mut self,
        ui: &mut egui::Ui,
        tr: &'static I18n,
        active_branches: &[String],
        pending: &mut Option<GitFlowAction>,
    ) {
        let st = &mut self.modals.workflows.git_flow;
        let tab = st.tab;
        let has_repo = self.config.active_repo_path.is_some();

        ui.label(RichText::new(tr.gf_active_branches).strong().size(12.0));
        if active_branches.is_empty() {
            ui.label(
                RichText::new("-")
                    .size(11.5)
                    .color(to_color32(self.palette.text_muted)),
            );
        } else {
            ui.horizontal_wrapped(|ui| {
                for br in active_branches {
                    let selected = st.finish_target == *br;
                    if ui.selectable_label(selected, br).clicked() {
                        st.finish_target = br.clone();
                    }
                }
            });
        }
        ui.add_space(8.0);

        let name_lbl = match tab {
            GitFlowTab::Feature | GitFlowTab::Support => tr.gf_name_label,
            GitFlowTab::Release | GitFlowTab::Hotfix => tr.gf_version_label,
        };
        ui.horizontal(|ui| {
            ui.label(name_lbl);
            ui.add(egui::TextEdit::singleline(&mut st.name_or_version).desired_width(210.0));
            let can_start = has_repo && !st.name_or_version.trim().is_empty();
            if ui
                .add_enabled(can_start, egui::Button::new(tr.gf_start_btn))
                .clicked()
            {
                *pending = Some(GitFlowAction::Start(tab));
            }
        });
        if tab == GitFlowTab::Support {
            ui.horizontal(|ui| {
                ui.label(tr.gf_base_label);
                ui.add(egui::TextEdit::singleline(&mut st.support_base).desired_width(210.0));
            });
        }

        if tab != GitFlowTab::Support {
            ui.add_space(10.0);
            ui.separator();
            ui.label(RichText::new(tr.gf_finish_btn).strong().size(12.0));
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("gf_finish_target_combo")
                    .selected_text(if st.finish_target.is_empty() {
                        tr.gf_active_branches
                    } else {
                        st.finish_target.as_str()
                    })
                    .width(200.0)
                    .show_ui(ui, |ui| {
                        for br in active_branches {
                            ui.selectable_value(&mut st.finish_target, br.clone(), br);
                        }
                    });
                ui.add(
                    egui::TextEdit::singleline(&mut st.finish_target)
                        .desired_width(180.0)
                        .hint_text(tr.gf_name_label),
                );
            });
            ui.checkbox(&mut st.delete_branch, tr.gf_chk_delete_branch);
            if tab == GitFlowTab::Feature {
                ui.checkbox(&mut st.squash_feature, tr.dlg_merge_mode_squash);
            } else {
                ui.checkbox(&mut st.create_tag, tr.gf_chk_create_tag);
                if st.create_tag {
                    ui.horizontal(|ui| {
                        ui.label(tr.gf_tag_message_label);
                        ui.add(egui::TextEdit::singleline(&mut st.tag_message).desired_width(240.0));
                    });
                }
            }
            let can_finish = has_repo && !st.finish_target.trim().is_empty();
            if ui
                .add_enabled(can_finish, egui::Button::new(RichText::new(tr.gf_finish_btn).strong()))
                .clicked()
            {
                *pending = Some(GitFlowAction::Finish(tab));
            }
        }
    }

    fn dispatch_git_flow_action(&mut self, ctx: &egui::Context, action: GitFlowAction) {
        let tr = self.config.i18n();
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        let cfg = self.config.git_flow.clone();
        let st = &self.modals.workflows.git_flow;
        match action {
            GitFlowAction::Init => self.dispatch_local_git_action(
                ctx,
                LocalGitOp::GitFlowInit { repo, cfg },
                tr.gf_init_btn,
                tr.gf_init_btn.to_string(),
                MutationPostHint::None,
            ),
            GitFlowAction::Start(tab) => {
                let name = st.name_or_version.trim().to_string();
                let (op, tab_lbl) = match tab {
                    GitFlowTab::Feature => (
                        LocalGitOp::GitFlowStartFeature {
                            repo,
                            cfg,
                            name: name.clone(),
                        },
                        tr.gf_tab_feature,
                    ),
                    GitFlowTab::Release => (
                        LocalGitOp::GitFlowStartRelease {
                            repo,
                            cfg,
                            version: name.clone(),
                        },
                        tr.gf_tab_release,
                    ),
                    GitFlowTab::Hotfix => (
                        LocalGitOp::GitFlowStartHotfix {
                            repo,
                            cfg,
                            version: name.clone(),
                        },
                        tr.gf_tab_hotfix,
                    ),
                    GitFlowTab::Support => {
                        let base = if st.support_base.trim().is_empty() {
                            None
                        } else {
                            Some(st.support_base.trim().to_string())
                        };
                        (
                            LocalGitOp::GitFlowStartSupport {
                                repo,
                                cfg,
                                name: name.clone(),
                                base,
                            },
                            tr.gf_tab_support,
                        )
                    }
                };
                let label = format!("{} {tab_lbl} '{name}'", tr.gf_start_btn);
                let ok = label.clone();
                self.dispatch_local_git_action(
                    ctx,
                    op,
                    &label,
                    ok,
                    MutationPostHint::CloseGitFlowModal,
                );
            }
            GitFlowAction::Finish(tab) => {
                let target = st.finish_target.trim().to_string();
                let delete_branch = st.delete_branch;
                let tag_message = if st.tag_message.trim().is_empty() {
                    None
                } else {
                    Some(st.tag_message.trim().to_string())
                };
                let (op, tab_lbl) = match tab {
                    GitFlowTab::Feature => (
                        LocalGitOp::GitFlowFinishFeature {
                            repo,
                            cfg,
                            name: target.clone(),
                            delete_branch,
                            squash: st.squash_feature,
                        },
                        tr.gf_tab_feature,
                    ),
                    GitFlowTab::Release => (
                        LocalGitOp::GitFlowFinishRelease {
                            repo,
                            cfg,
                            version: target.clone(),
                            create_tag: st.create_tag,
                            tag_message,
                            delete_branch,
                        },
                        tr.gf_tab_release,
                    ),
                    GitFlowTab::Hotfix => (
                        LocalGitOp::GitFlowFinishHotfix {
                            repo,
                            cfg,
                            version: target.clone(),
                            create_tag: st.create_tag,
                            tag_message,
                            delete_branch,
                        },
                        tr.gf_tab_hotfix,
                    ),
                    GitFlowTab::Support => return,
                };
                let label = format!("{} {tab_lbl} '{target}'", tr.gf_finish_btn);
                let ok = label.clone();
                self.dispatch_local_git_action(
                    ctx,
                    op,
                    &label,
                    ok,
                    MutationPostHint::CloseGitFlowModal,
                );
            }
        }
    }
}
