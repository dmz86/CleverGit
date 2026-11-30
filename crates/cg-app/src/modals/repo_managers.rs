use std::path::PathBuf;

use cg_core::I18n;
use cg_git::ResetMode;
use eframe::egui::{self, Align, Layout, RichText};

use crate::app::CleverGitApp;
use crate::modals::{DetachedDialogSpec, dialog_frame_colors, show_detached_dialog};
use crate::state::{PendingConfirmAction, RepoManagerTab};
use crate::theme::to_color32;
use crate::worker::{LocalGitOp, MutationPostHint};

impl CleverGitApp {
    pub(crate) fn render_repo_managers_modal(&mut self, ctx: &egui::Context) {
        if !self.modals.workflows.repo_managers.open {
            return;
        }
        let tr = self.config.i18n();
        let mut open = self.modals.workflows.repo_managers.open;
        let mut close_now = false;
        let mut load_reflog = false;
        let colors = dialog_frame_colors(&self.palette);

        show_detached_dialog(
            ctx,
            colors,
            DetachedDialogSpec {
                id: "cg_repo_managers_modal",
                title: tr.mgr_title,
                default_size: [740.0, 500.0],
                min_size: [540.0, 340.0],
                embedded_max_size: None,
                resizable: true,
                show_close_x: true,
            },
            &mut open,
            |vp_ctx, ui| {
                self.render_modal_inline_error_strip(ui);
                ui.horizontal(|ui| {
                    let st = &mut self.modals.workflows.repo_managers;
                    for (tab, label) in [
                        (RepoManagerTab::Remotes, tr.mgr_tab_remotes),
                        (RepoManagerTab::Worktrees, tr.mgr_tab_worktrees),
                        (RepoManagerTab::Submodules, tr.mgr_tab_submodules),
                        (RepoManagerTab::Reflog, tr.mgr_tab_reflog),
                    ] {
                        if ui.selectable_label(st.active_tab == tab, label).clicked() {
                            st.active_tab = tab;
                            if tab == RepoManagerTab::Reflog
                                && st.reflog_entries.is_empty()
                                && !st.reflog_loading
                            {
                                load_reflog = true;
                            }
                        }
                    }
                });
                ui.separator();
                match self.modals.workflows.repo_managers.active_tab {
                    RepoManagerTab::Remotes => self.render_remotes_tab(ui, vp_ctx, tr),
                    RepoManagerTab::Worktrees => self.render_worktrees_tab(ui, vp_ctx, tr),
                    RepoManagerTab::Submodules => self.render_submodules_tab(ui, vp_ctx, tr),
                    RepoManagerTab::Reflog => self.render_reflog_tab(ui, vp_ctx, tr),
                }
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
            self.modals.workflows.repo_managers.open = false;
        } else if load_reflog {
            self.request_load_reflog(ctx, 100);
        }
    }

    fn render_remotes_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, tr: &'static I18n) {
        let remotes = self.snapshot.remotes.clone();
        let st = &mut self.modals.workflows.repo_managers;
        let mut selected_now: Option<(String, String, String)> = None;

        egui::ScrollArea::vertical()
            .id_salt("mgr_remotes_scroll")
            .max_height(150.0)
            .auto_shrink([false, true])
            .show_rows(ui, 24.0, remotes.len(), |ui, range| {
                for idx in range {
                    let r = &remotes[idx];
                    let is_sel = st.selected_remote_name.as_deref() == Some(r.name.as_str());
                    let lbl = format!("{}  |  fetch: {}  |  push: {}", r.name, r.fetch_url, r.push_url);
                    if ui.selectable_label(is_sel, lbl).clicked() {
                        selected_now = Some((r.name.clone(), r.fetch_url.clone(), r.push_url.clone()));
                    }
                }
            });

        if let Some((name, fetch_url, push_url)) = selected_now {
            st.selected_remote_name = Some(name.clone());
            st.remote_rename_buf = name;
            st.remote_fetch_url_buf = fetch_url;
            st.remote_push_url_buf = push_url;
        }

        ui.add_space(6.0);
        let sel_name = st.selected_remote_name.clone();
        let mut pending_op: Option<(LocalGitOp, &'static str, String)> = None;
        let mut confirm_remove: Option<String> = None;
        let mut prune_name: Option<String> = None;

        if let Some(name) = sel_name
            && let Some(repo) = self.config.active_repo_path.clone()
        {
            ui.horizontal(|ui| {
                ui.label(tr.rem_fetch_url);
                ui.add(egui::TextEdit::singleline(&mut st.remote_fetch_url_buf).desired_width(240.0));
                ui.label(tr.rem_push_url);
                ui.add(egui::TextEdit::singleline(&mut st.remote_push_url_buf).desired_width(240.0));
            });
            ui.horizontal(|ui| {
                if ui.button(tr.rem_btn_update_urls).clicked()
                    && !st.remote_fetch_url_buf.trim().is_empty()
                {
                    let fetch_u = st.remote_fetch_url_buf.trim().to_string();
                    let push_raw = st.remote_push_url_buf.trim().to_string();
                    let push_opt = (!push_raw.is_empty()).then_some(push_raw);
                    pending_op = Some((
                        LocalGitOp::SetRemoteUrls {
                            repo: repo.clone(),
                            name: name.clone(),
                            fetch_url: fetch_u,
                            push_url: push_opt,
                        },
                        tr.rem_btn_update_urls,
                        format!("{} '{name}'", tr.rem_btn_update_urls),
                    ));
                }
                ui.add(egui::TextEdit::singleline(&mut st.remote_rename_buf).desired_width(130.0));
                if ui.button(tr.rem_btn_rename).clicked()
                    && !st.remote_rename_buf.trim().is_empty()
                {
                    let new_name = st.remote_rename_buf.trim().to_string();
                    pending_op = Some((
                        LocalGitOp::RenameRemote {
                            repo: repo.clone(),
                            old_name: name.clone(),
                            new_name: new_name.clone(),
                        },
                        tr.rem_btn_rename,
                        format!("{} '{name}' -> '{new_name}'", tr.rem_btn_rename),
                    ));
                }
                if ui.button(tr.rem_btn_prune).clicked() {
                    prune_name = Some(name.clone());
                }
                if ui.button(RichText::new(tr.rem_btn_remove).color(to_color32(self.palette.accent_rose))).clicked() {
                    confirm_remove = Some(name);
                }
            });
            ui.separator();
        }

        ui.label(RichText::new(tr.rem_add_title).strong().size(12.0));
        ui.horizontal(|ui| {
            ui.label(tr.rem_name);
            ui.add(egui::TextEdit::singleline(&mut st.remote_name_buf).desired_width(120.0));
            ui.label(tr.rem_fetch_url);
            ui.add(egui::TextEdit::singleline(&mut st.remote_fetch_url_buf).desired_width(260.0));
            if ui.button(tr.rem_btn_add).clicked()
                && !st.remote_name_buf.trim().is_empty()
                && !st.remote_fetch_url_buf.trim().is_empty()
                && let Some(repo) = self.config.active_repo_path.clone()
            {
                let name = st.remote_name_buf.trim().to_string();
                let url = st.remote_fetch_url_buf.trim().to_string();
                pending_op = Some((
                    LocalGitOp::AddRemote {
                        repo,
                        name: name.clone(),
                        url,
                    },
                    tr.rem_btn_add,
                    format!("{} '{name}'", tr.rem_btn_add),
                ));
            }
        });

        if let Some((op, label, ok)) = pending_op {
            self.dispatch_local_git_action(ctx, op, label, ok, MutationPostHint::None);
        } else if let Some(name) = prune_name {
            self.trigger_prune_remote(ctx, &name);
        } else if let Some(name) = confirm_remove
            && let Some(repo) = self.config.active_repo_path.clone()
        {
            self.request_confirmation(PendingConfirmAction::RemoveRemote { repo, name });
        }
    }

    fn render_worktrees_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, tr: &'static I18n) {
        let worktrees = self.snapshot.worktrees.clone();
        let active_root = self.config.active_repo_path.clone();
        let mut switch_path: Option<PathBuf> = None;
        let mut remove_path: Option<PathBuf> = None;
        let mut prune_now = false;
        let mut pick_folder = false;
        let mut add_wt = false;

        ui.horizontal(|ui| {
            ui.label(RichText::new(tr.mgr_tab_worktrees).strong().size(12.5));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(tr.wt_btn_prune).clicked() {
                    prune_now = true;
                }
            });
        });

        egui::ScrollArea::vertical()
            .id_salt("mgr_worktrees_scroll")
            .max_height(190.0)
            .auto_shrink([false, true])
            .show_rows(ui, 26.0, worktrees.len(), |ui, range| {
                for idx in range {
                    let wt = &worktrees[idx];
                    let wt_pb = PathBuf::from(&wt.path);
                    let is_main = active_root.as_ref() == Some(&wt_pb);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&wt.branch).strong().size(11.5));
                        ui.label(RichText::new(&wt.path).monospace().size(11.0));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add_enabled(!is_main, egui::Button::new(tr.wt_btn_remove)).clicked() {
                                remove_path = Some(wt_pb.clone());
                            }
                            if ui.button(tr.wt_btn_open).clicked() {
                                switch_path = Some(wt_pb.clone());
                            }
                        });
                    });
                }
            });

        ui.separator();
        ui.label(RichText::new(tr.wt_add_title).strong().size(12.0));
        let st = &mut self.modals.workflows.repo_managers;
        ui.horizontal(|ui| {
            ui.label(tr.wt_path);
            ui.add(egui::TextEdit::singleline(&mut st.wt_path_buf).desired_width(250.0));
            if ui.button(tr.clone_btn_browse).clicked() {
                pick_folder = true;
            }
        });
        ui.horizontal(|ui| {
            ui.label(tr.wt_branch);
            ui.add(egui::TextEdit::singleline(&mut st.wt_branch_buf).desired_width(180.0));
            ui.checkbox(&mut st.wt_create_branch, tr.wt_new_branch);
            if ui.button(tr.wt_btn_add).clicked()
                && !st.wt_path_buf.trim().is_empty()
                && !st.wt_branch_buf.trim().is_empty()
            {
                add_wt = true;
            }
        });

        if let Some(path) = switch_path {
            self.modals.workflows.repo_managers.open = false;
            self.switch_active_repo(ctx, path);
        } else if let Some(path) = remove_path
            && let Some(repo) = active_root
        {
            self.request_confirmation(PendingConfirmAction::RemoveWorktree {
                repo,
                path,
                force: false,
            });
        } else if prune_now && let Some(repo) = active_root {
            self.dispatch_local_git_action(
                ctx,
                LocalGitOp::PruneWorktree { repo },
                tr.wt_btn_prune,
                tr.wt_btn_prune.to_string(),
                MutationPostHint::None,
            );
        } else if pick_folder {
            self.spawn_pick_worktree_folder(ctx);
        } else if add_wt && let Some(repo) = active_root {
            let path = PathBuf::from(st.wt_path_buf.trim());
            let branch = st.wt_branch_buf.trim().to_string();
            let create_branch = st.wt_create_branch;
            self.dispatch_local_git_action(
                ctx,
                LocalGitOp::AddWorktree {
                    repo,
                    path,
                    branch: branch.clone(),
                    create_branch,
                },
                tr.wt_btn_add,
                format!("{} '{branch}'", tr.wt_btn_add),
                MutationPostHint::None,
            );
        }
    }

    fn render_submodules_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, tr: &'static I18n) {
        let submodules = self.snapshot.submodules.clone();
        let st = &mut self.modals.workflows.repo_managers;
        let mut init_path: Option<Option<String>> = None;
        let mut run_update = false;
        let mut run_sync = false;
        let mut deinit_path: Option<String> = None;

        ui.horizontal(|ui| {
            if ui.button(tr.sub_btn_init).clicked() {
                init_path = Some(None);
            }
            if ui.button(tr.sub_btn_update_recursive).clicked() {
                run_update = true;
            }
            if ui.button(tr.sub_btn_sync).clicked() {
                run_sync = true;
            }
            ui.checkbox(&mut st.sub_recursive, tr.files_subdirs_btn);
            ui.checkbox(&mut st.sub_init_on_update, tr.sub_btn_init);
        });
        ui.separator();

        if submodules.is_empty() {
            ui.label(
                RichText::new("-")
                    .color(to_color32(self.palette.text_muted)),
            );
        } else {
            egui::ScrollArea::vertical()
                .id_salt("mgr_submodules_scroll")
                .max_height(260.0)
                .auto_shrink([false, true])
                .show_rows(ui, 26.0, submodules.len(), |ui, range| {
                    for idx in range {
                        let sub = &submodules[idx];
                        let short_oid: String = sub.oid.chars().take(8).collect();
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("[{}]", sub.status_prefix)).monospace());
                            ui.label(RichText::new(&sub.path).strong().size(11.5));
                            ui.label(
                                RichText::new(format!("{short_oid} {}", sub.describe))
                                    .monospace()
                                    .size(11.0)
                                    .color(to_color32(self.palette.text_muted)),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.button(tr.sub_btn_deinit).clicked() {
                                    deinit_path = Some(sub.path.clone());
                                }
                                if ui.button(tr.sub_btn_init).clicked() {
                                    init_path = Some(Some(sub.path.clone()));
                                }
                            });
                        });
                    }
                });
        }

        let recursive = st.sub_recursive;
        let init_on_upd = st.sub_init_on_update;
        if let Some(path_opt) = init_path
            && let Some(repo) = self.config.active_repo_path.clone()
        {
            self.dispatch_local_git_action(
                ctx,
                LocalGitOp::SubmoduleInit {
                    repo,
                    path: path_opt,
                },
                tr.sub_btn_init,
                tr.sub_btn_init.to_string(),
                MutationPostHint::None,
            );
        } else if run_update {
            self.trigger_submodule_update(ctx, recursive, init_on_upd);
        } else if run_sync && let Some(repo) = self.config.active_repo_path.clone() {
            self.dispatch_local_git_action(
                ctx,
                LocalGitOp::SubmoduleSync { repo, recursive },
                tr.sub_btn_sync,
                tr.sub_btn_sync.to_string(),
                MutationPostHint::None,
            );
        } else if let Some(path) = deinit_path
            && let Some(repo) = self.config.active_repo_path.clone()
        {
            self.request_confirmation(PendingConfirmAction::DeinitSubmodule {
                repo,
                path,
                force: false,
            });
        }
    }

    fn render_reflog_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, tr: &'static I18n) {
        let st = &mut self.modals.workflows.repo_managers;
        let mut refresh_now = false;
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut st.reflog_filter_query)
                    .hint_text(tr.reflog_filter_hint)
                    .desired_width(260.0),
            );
            if ui.button(tr.reflog_btn_refresh).clicked() {
                refresh_now = true;
            }
            if st.reflog_loading {
                ui.spinner();
            }
        });
        ui.separator();

        let q = st.reflog_filter_query.trim().to_lowercase();
        let filtered: Vec<(usize, cg_git::ReflogEntry)> = st
            .reflog_entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                q.is_empty()
                    || e.selector.to_lowercase().contains(&q)
                    || e.short_oid.to_lowercase().contains(&q)
                    || e.action.to_lowercase().contains(&q)
                    || e.author.to_lowercase().contains(&q)
            })
            .map(|(i, e)| (i, e.clone()))
            .collect();

        egui::ScrollArea::vertical()
            .id_salt("mgr_reflog_scroll")
            .max_height(240.0)
            .auto_shrink([false, true])
            .show_rows(ui, 22.0, filtered.len(), |ui, range| {
                for r_i in range {
                    let (orig_idx, entry) = &filtered[r_i];
                    let is_sel = st.reflog_selected_idx == Some(*orig_idx);
                    let row_lbl = format!(
                        "{}  {}  {}  ({} - {})",
                        entry.selector, entry.short_oid, entry.action, entry.date_relative, entry.author
                    );
                    if ui.selectable_label(is_sel, row_lbl).clicked() {
                        st.reflog_selected_idx = Some(*orig_idx);
                    }
                }
            });

        let selected_entry = st
            .reflog_selected_idx
            .and_then(|idx| st.reflog_entries.get(idx))
            .cloned();
        let mut checkout_oid: Option<String> = None;
        let mut cp_oid: Option<String> = None;
        let mut reset_req: Option<(String, String, ResetMode)> = None;

        ui.separator();
        ui.horizontal(|ui| {
            let enabled = selected_entry.is_some();
            if ui.add_enabled(enabled, egui::Button::new(tr.reflog_btn_checkout)).clicked()
                && let Some(e) = &selected_entry
            {
                checkout_oid = Some(e.oid.clone());
            }
            if ui.add_enabled(enabled, egui::Button::new(tr.reflog_btn_cherry_pick)).clicked()
                && let Some(e) = &selected_entry
            {
                cp_oid = Some(e.oid.clone());
            }
            for (lbl, mode) in [
                (tr.reflog_btn_reset_soft, ResetMode::Soft),
                (tr.reflog_btn_reset_mixed, ResetMode::Mixed),
                (tr.reflog_btn_reset_hard, ResetMode::Hard),
            ] {
                if ui.add_enabled(enabled, egui::Button::new(lbl)).clicked()
                    && let Some(e) = &selected_entry
                {
                    reset_req = Some((e.oid.clone(), e.selector.clone(), mode));
                }
            }
        });

        if refresh_now {
            self.request_load_reflog(ctx, 100);
        } else if let Some(oid) = checkout_oid {
            self.checkout_target_with_autostash(ctx, &oid);
        } else if let Some(oid) = cp_oid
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
                format!("{} ({oid})", tr.log_ctx_cherry_pick),
                MutationPostHint::None,
            );
        } else if let Some((target, short_label, mode)) = reset_req
            && let Some(repo) = self.config.active_repo_path.clone()
        {
            self.request_confirmation(PendingConfirmAction::ResetRef {
                repo,
                target,
                short_label,
                mode,
            });
        }
    }
}
