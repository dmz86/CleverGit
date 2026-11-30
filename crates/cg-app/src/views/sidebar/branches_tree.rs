use cg_git::{BranchInfo, StashEntry, TagInfo};
use eframe::egui::{self, CornerRadius, FontFamily, FontId, Key, Pos2, Rect, RichText, Sense, Vec2};

use crate::app::CleverGitApp;
use crate::icons::{paint_arrow_down, paint_arrow_up, paint_chevron};
use crate::state::caches::SidebarBranchRow;
use crate::state::{PendingConfirmAction, RepoManagerTab};
use crate::theme::fonts::{measure_text_width, truncate_text_to_width};
use crate::theme::to_color32;
use crate::widgets::paint_clipped_text;
use crate::worker::{LocalGitOp, MutationPostHint};

impl CleverGitApp {
    /// Render virtualized `Local Branches`, `Stashes`, `Remotes`, and `Tags` grouped by `/` prefix.
    pub(crate) fn render_hierarchical_branches_tree(
        &mut self,
        ui: &mut egui::Ui,
        max_scroll_h: f32,
    ) {
        let tr = self.config.i18n();
        let snap_gen = self.caches.snapshot_generation;
        self.caches.sidebar_branch_rows.ensure_updated(
            snap_gen,
            &self.snapshot,
            &self.layout_state.collapsed_branch_sections,
            &self.layout_state.branch_filter_query,
            tr,
        );
        let ctx = ui.ctx().clone();
        self.handle_branch_tree_keyboard_nav(&ctx);
        let row_count = self.caches.sidebar_branch_rows.rows.len();

        egui::ScrollArea::vertical()
            .id_salt("branches_or_prs_scroll")
            .max_height(max_scroll_h)
            .auto_shrink([false, false])
            .show_rows(ui, 20.0, row_count, |ui, row_range| {
                for idx in row_range {
                    let row = self.caches.sidebar_branch_rows.rows[idx].clone();
                    let is_cursor = self.layout_state.branch_tree_focused
                        && self.layout_state.branch_tree_cursor == Some(idx);
                    match row {
                        SidebarBranchRow::SectionHeader {
                            section_id,
                            title,
                            is_open,
                        } => self.paint_branch_section_row(
                            ui, &ctx, idx, section_id, &title, is_open, 8.0, is_cursor,
                        ),
                        SidebarBranchRow::GroupHeader {
                            group_key,
                            label,
                            is_open,
                            indent,
                        } => self.paint_branch_section_row(
                            ui, &ctx, idx, group_key, &label, is_open, indent, is_cursor,
                        ),
                        SidebarBranchRow::LocalBranch { branch_idx, short_name, indent } => {
                            if let Some(br) = self.snapshot.branches_local.get(branch_idx).cloned() {
                                ui.horizontal(|ui| {
                                    ui.add_space((indent - 4.0).max(0.0));
                                    self.render_branch_tree_leaf(ui, idx, &br, &short_name, is_cursor);
                                });
                            }
                        }
                        SidebarBranchRow::EmptyHint { text } => {
                            ui.label(
                                RichText::new(text)
                                    .size(11.0)
                                    .color(to_color32(self.palette.text_muted)),
                            );
                        }
                        SidebarBranchRow::Stash { stash_idx } => {
                            if let Some(st) = self.snapshot.stashes.get(stash_idx).cloned() {
                                self.render_stash_tree_row(ui, &ctx, idx, &st, is_cursor);
                            }
                        }
                        SidebarBranchRow::SaveStashButton => {
                            ui.horizontal(|ui| {
                                ui.add_space(10.0);
                                if ui.small_button(tr.btn_save_local_stash).clicked() {
                                    self.layout_state.branch_tree_focused = true;
                                    self.layout_state.branch_tree_cursor = Some(idx);
                                    self.modals.new_stash_message =
                                        cg_providers::AiAssistant::suggest_stash_name(&self.snapshot.files);
                                    self.modals.show_stash_modal = true;
                                }
                            });
                        }
                        SidebarBranchRow::RemoteBranch { branch_idx, short_name } => {
                            if let Some(br) = self.snapshot.branches_remote.get(branch_idx).cloned() {
                                self.render_remote_branch_row(ui, &ctx, idx, &br, &short_name, 12.0, is_cursor);
                            }
                        }
                        SidebarBranchRow::Tag { tag_idx } => {
                            if let Some(tag) = self.snapshot.tags.get(tag_idx).cloned() {
                                self.render_tag_tree_row(ui, &ctx, idx, &tag, is_cursor);
                            }
                        }
                    }
                }
            });
    }

    fn handle_branch_tree_keyboard_nav(&mut self, ctx: &egui::Context) {
        if !self.layout_state.branch_tree_focused || ctx.wants_keyboard_input() {
            return;
        }
        let rows = &self.caches.sidebar_branch_rows.rows;
        if rows.is_empty() {
            return;
        }
        let (up, down, left, right, enter) = ctx.input(|i| {
            (
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
                i.key_pressed(Key::Enter),
            )
        });
        let cur = self
            .layout_state
            .branch_tree_cursor
            .unwrap_or(0)
            .min(rows.len() - 1);
        if down {
            let mut next = (cur + 1).min(rows.len() - 1);
            while next + 1 < rows.len() && matches!(rows[next], SidebarBranchRow::EmptyHint { .. }) {
                next += 1;
            }
            self.layout_state.branch_tree_cursor = Some(next);
            return;
        }
        if up {
            let mut prev = cur.saturating_sub(1);
            while prev > 0 && matches!(rows[prev], SidebarBranchRow::EmptyHint { .. }) {
                prev -= 1;
            }
            self.layout_state.branch_tree_cursor = Some(prev);
            return;
        }
        let row = rows[cur].clone();
        match row {
            SidebarBranchRow::SectionHeader { section_id, is_open, .. } => {
                if (enter || left) && is_open {
                    self.layout_state.collapsed_branch_sections.insert(section_id);
                } else if (enter || right) && !is_open {
                    self.layout_state.collapsed_branch_sections.remove(&section_id);
                }
            }
            SidebarBranchRow::GroupHeader { group_key, is_open, .. } => {
                if (enter || left) && is_open {
                    self.layout_state.collapsed_branch_sections.insert(group_key);
                } else if (enter || right) && !is_open {
                    self.layout_state.collapsed_branch_sections.remove(&group_key);
                }
            }
            SidebarBranchRow::LocalBranch { branch_idx, .. } if enter => {
                if let Some(br) = self.snapshot.branches_local.get(branch_idx).cloned()
                    && !br.is_current
                {
                    self.checkout_target_with_autostash(ctx, &br.name);
                }
            }
            SidebarBranchRow::RemoteBranch { branch_idx, .. } if enter => {
                if let Some(br) = self.snapshot.branches_remote.get(branch_idx).cloned() {
                    let local = br.name.split_once('/').map(|(_, r)| r).unwrap_or(&br.name);
                    self.checkout_target_with_autostash(ctx, local);
                }
            }
            SidebarBranchRow::Stash { stash_idx } if enter => {
                if let Some(st) = self.snapshot.stashes.get(stash_idx).cloned() {
                    self.request_select_commit(ctx, &st.oid);
                }
            }
            SidebarBranchRow::Tag { tag_idx } if enter => {
                if let Some(tag) = self.snapshot.tags.get(tag_idx).cloned() {
                    self.request_select_commit(ctx, &tag.oid);
                }
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_branch_section_row(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        row_idx: usize,
        key: String,
        title: &str,
        is_open: bool,
        chev_x: f32,
        is_cursor: bool,
    ) {
        let (rect, resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::click());
        if is_cursor {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(3),
                to_color32(self.palette.accent).gamma_multiply(0.14),
            );
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(3), to_color32(self.palette.hover_bg));
        }
        let cy = rect.center().y;
        paint_chevron(
            ui.painter(),
            Pos2::new(rect.left() + chev_x, cy),
            is_open,
            to_color32(self.palette.text_muted),
        );
        paint_clipped_text(
            ui,
            Rect::from_min_max(Pos2::new(rect.left() + chev_x + 10.0, rect.top()), rect.max),
            Pos2::new(rect.left() + chev_x + 10.0, cy),
            egui::Align2::LEFT_CENTER,
            title,
            FontId::new(12.0, FontFamily::Proportional),
            to_color32(self.palette.text_primary),
        );
        if key == "sec_remotes" {
            let manage_lbl = self.config.i18n().sb_manage_remotes;
            resp.context_menu(|ui| {
                if ui.button(manage_lbl).clicked() {
                    ui.close_menu();
                    self.open_repo_manager_tab(ctx, RepoManagerTab::Remotes);
                }
            });
        }
        if resp.clicked() {
            self.layout_state.branch_tree_focused = true;
            self.layout_state.branch_tree_cursor = Some(row_idx);
            if is_open {
                self.layout_state.collapsed_branch_sections.insert(key);
            } else {
                self.layout_state.collapsed_branch_sections.remove(&key);
            }
        }
    }

    fn render_stash_tree_row(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        row_idx: usize,
        st: &StashEntry,
        is_cursor: bool,
    ) {
        let tr = self.config.i18n();
        let is_sel =
            self.selection.selected_commit_oid.as_deref() == Some(st.oid.as_str()) || is_cursor;
        let label = if st.branch.is_empty() {
            format!("• {}: {}", st.selector, st.message)
        } else {
            format!("• {} [{}]: {}", st.selector, st.branch, st.message)
        };
        let resp = ui
            .horizontal(|ui| {
                ui.add_space(10.0);
                ui.selectable_label(
                    is_sel,
                    RichText::new(label)
                        .size(11.5)
                        .color(to_color32(self.palette.text_primary)),
                )
            })
            .inner
            .on_hover_text(format!(
                "{} ({})\n{}\n{}\n{}",
                st.selector, st.message, tr.log_stash_local, tr.sb_pop_stash, tr.sb_drop_stash
            ));
        if resp.clicked() {
            self.layout_state.branch_tree_focused = true;
            self.layout_state.branch_tree_cursor = Some(row_idx);
            self.request_select_commit(ctx, &st.oid);
        }
        if resp.double_clicked()
            && let Some(repo) = self.config.active_repo_path.clone()
        {
            let ok = format!("{} {}", tr.hdr_stash_pop, st.selector);
            self.dispatch_local_git_action(
                ctx,
                LocalGitOp::StashApply {
                    repo,
                    selector: st.selector.clone(),
                    pop: true,
                },
                tr.hdr_stash_pop,
                ok,
                MutationPostHint::None,
            );
        }
        resp.context_menu(|ui| self.render_stash_context_menu(ui, ctx, st));
    }

    fn render_stash_context_menu(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        st: &StashEntry,
    ) {
        let tr = self.config.i18n();
        ui.label(RichText::new(format!("{} — {}", st.selector, st.message)).strong().size(11.5));
        ui.separator();
        if ui.button(tr.sb_pop_stash).clicked() {
            ui.close_menu();
            if let Some(repo) = self.config.active_repo_path.clone() {
                self.dispatch_local_git_action(
                    ctx,
                    LocalGitOp::StashApply {
                        repo,
                        selector: st.selector.clone(),
                        pop: true,
                    },
                    tr.hdr_stash_pop,
                    format!("{} {}", tr.hdr_stash_pop, st.selector),
                    MutationPostHint::None,
                );
            }
        }
        if ui.button(tr.sb_apply_stash).clicked() {
            ui.close_menu();
            if let Some(repo) = self.config.active_repo_path.clone() {
                self.dispatch_local_git_action(
                    ctx,
                    LocalGitOp::StashApply {
                        repo,
                        selector: st.selector.clone(),
                        pop: false,
                    },
                    tr.sb_apply_stash,
                    format!("{} {}", tr.sb_apply_stash, st.selector),
                    MutationPostHint::None,
                );
            }
        }
        if ui.button(tr.sb_branch_from_stash).clicked() {
            ui.close_menu();
            if let Some(repo) = self.config.active_repo_path.clone() {
                let br_name = format!("stash-branch-{}", st.index);
                self.dispatch_local_git_action(
                    ctx,
                    LocalGitOp::StashBranch {
                        repo,
                        branch_name: br_name.clone(),
                        selector: st.selector.clone(),
                    },
                    tr.sb_branch_from_stash,
                    format!("{} '{br_name}' ({})", tr.sb_branch_from_stash, st.selector),
                    MutationPostHint::None,
                );
            }
        }
        ui.separator();
        if ui.button(tr.sb_drop_stash).clicked() {
            ui.close_menu();
            if let Some(repo) = self.config.active_repo_path.clone() {
                self.request_confirmation(PendingConfirmAction::DropStash {
                    repo,
                    selector: st.selector.clone(),
                });
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_remote_branch_row(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        row_idx: usize,
        br: &BranchInfo,
        short_name: &str,
        indent: f32,
        is_cursor: bool,
    ) {
        let tr = self.config.i18n();
        let resp = ui
            .horizontal(|ui| {
                ui.add_space(indent);
                ui.selectable_label(
                    is_cursor,
                    RichText::new(short_name)
                        .size(11.5)
                        .color(to_color32(self.palette.text_muted)),
                )
            })
            .inner
            .on_hover_text(format!("{}\n{}", br.name, tr.sb_checkout));
        if resp.clicked() {
            self.layout_state.branch_tree_focused = true;
            self.layout_state.branch_tree_cursor = Some(row_idx);
        }
        if resp.double_clicked() && br.is_remote {
            let local_target = br.name.split_once('/').map(|(_, r)| r).unwrap_or(&br.name);
            self.checkout_target_with_autostash(ctx, local_target);
        }
        resp.context_menu(|ui| {
            ui.label(RichText::new(&br.name).strong().size(11.5));
            ui.separator();
            if ui.button(format!("{} '{short_name}'", tr.sb_checkout)).clicked() {
                ui.close_menu();
                self.checkout_target_with_autostash(ctx, short_name);
            }
            if ui.button(format!("{} '{}'", tr.sb_merge_into, br.name)).clicked() {
                ui.close_menu();
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.dispatch_local_git_action(
                        ctx,
                        LocalGitOp::MergeBranch {
                            repo,
                            branch: br.name.clone(),
                            no_ff: false,
                            squash: false,
                        },
                        &format!("{} '{}'", tr.tb_merge, br.name),
                        format!("{} '{}'", tr.tb_merge, br.name),
                        MutationPostHint::None,
                    );
                }
            }
            if ui.button(tr.sb_merge_opts).clicked() {
                ui.close_menu();
                self.modals.workflows.merge.open_for(&br.name);
            }
            if ui.button(format!("{} '{}'", tr.sb_rebase_onto, br.name)).clicked() {
                ui.close_menu();
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.dispatch_local_git_action(
                        ctx,
                        LocalGitOp::RebaseOnto {
                            repo,
                            onto: br.name.clone(),
                        },
                        &format!("{} '{}'", tr.tb_rebase, br.name),
                        format!("{} '{}'", tr.tb_rebase, br.name),
                        MutationPostHint::None,
                    );
                }
            }
            if ui.button(tr.sb_rebase_opts).clicked() {
                ui.close_menu();
                self.modals.workflows.rebase.open_for(&br.name);
            }
            ui.separator();
            if ui.button(tr.sb_manage_remotes).clicked() {
                ui.close_menu();
                self.open_repo_manager_tab(ctx, RepoManagerTab::Remotes);
            }
        });
    }

    fn render_tag_tree_row(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        row_idx: usize,
        tag: &TagInfo,
        is_cursor: bool,
    ) {
        let tr = self.config.i18n();
        let is_sel =
            self.selection.selected_commit_oid.as_deref() == Some(tag.oid.as_str()) || is_cursor;
        let resp = ui
            .horizontal(|ui| {
                ui.add_space(10.0);
                ui.selectable_label(
                    is_sel,
                    RichText::new(format!("# {}", tag.name))
                        .size(11.5)
                        .color(to_color32(self.palette.text_muted)),
                )
            })
            .inner;
        if resp.clicked() {
            self.layout_state.branch_tree_focused = true;
            self.layout_state.branch_tree_cursor = Some(row_idx);
            self.request_select_commit(ctx, &tag.oid);
        }
        resp.context_menu(|ui| {
            ui.label(RichText::new(format!("{}: {}", tr.tree_tags, tag.name)).strong());
            ui.separator();
            if ui.button(tr.sb_checkout_tag_detached).clicked() {
                ui.close_menu();
                self.checkout_target_with_autostash(ctx, &tag.name);
            }
            if ui.button(tr.sb_delete_tag).clicked() {
                ui.close_menu();
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.request_confirmation(PendingConfirmAction::DeleteTag {
                        repo,
                        tag_name: tag.name.clone(),
                    });
                }
            }
        });
    }

    pub(crate) fn render_branch_tree_leaf(
        &mut self,
        ui: &mut egui::Ui,
        row_idx: usize,
        br: &BranchInfo,
        display_name: &str,
        is_cursor: bool,
    ) {
        let tr = self.config.i18n();
        let prefix = if br.is_current { "* " } else { "  " };
        let upstream_part = br
            .upstream
            .as_deref()
            .map(|u| format!(" = {u}"))
            .unwrap_or_default();
        let label_str = format!("{prefix}{display_name}{upstream_part}");
        let has_sync = br.ahead > 0 || br.behind > 0;
        let small_font = FontId::new(10.5, FontFamily::Monospace);
        let ahead_txt = format!("{}", br.ahead);
        let behind_txt = format!("{}", br.behind);
        let sync_w = if has_sync {
            14.0 + measure_text_width(ui, small_font.clone(), &ahead_txt)
                + 14.0
                + measure_text_width(ui, small_font.clone(), &behind_txt)
        } else {
            0.0
        };

        let avail_w = ui.available_width().max(40.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(avail_w, 19.0), Sense::click());
        if br.is_current || is_cursor {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(4),
                to_color32(self.palette.accent).gamma_multiply(if br.is_current { 0.18 } else { 0.12 }),
            );
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(4), to_color32(self.palette.hover_bg));
        }

        let text_font = FontId::new(12.0, FontFamily::Proportional);
        let text_max_w = (avail_w - sync_w - 10.0).max(24.0);
        let clipped_lbl = truncate_text_to_width(ui, &label_str, &text_font, text_max_w);
        let text_col = if br.is_current {
            to_color32(self.palette.text_primary)
        } else {
            to_color32(self.palette.text_muted)
        };
        ui.painter().text(
            Pos2::new(rect.left() + 4.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            clipped_lbl,
            text_font,
            text_col,
        );

        if has_sync {
            let mut sx = rect.right() - sync_w - 4.0;
            let cy = rect.center().y;
            let ahead_col = to_color32(self.palette.ahead_color);
            paint_arrow_up(ui.painter(), Pos2::new(sx + 5.0, cy), 8.5, ahead_col);
            sx += 11.0;
            ui.painter().text(
                Pos2::new(sx, cy),
                egui::Align2::LEFT_CENTER,
                &ahead_txt,
                small_font.clone(),
                ahead_col,
            );
            sx += measure_text_width(ui, small_font.clone(), &ahead_txt) + 5.0;
            let behind_col = to_color32(self.palette.behind_color);
            paint_arrow_down(ui.painter(), Pos2::new(sx + 5.0, cy), 8.5, behind_col);
            sx += 11.0;
            ui.painter().text(
                Pos2::new(sx, cy),
                egui::Align2::LEFT_CENTER,
                &behind_txt,
                small_font,
                behind_col,
            );
        }

        let ctx = ui.ctx().clone();
        let resp = resp.on_hover_text(format!("{} ({})\n{}", br.name, br.last_subject, tr.sb_checkout));
        if resp.clicked() {
            self.layout_state.branch_tree_focused = true;
            self.layout_state.branch_tree_cursor = Some(row_idx);
            if !br.is_current {
                self.checkout_target_with_autostash(&ctx, &br.name);
            }
        }
        resp.context_menu(|ui| self.render_branch_leaf_context_menu(ui, &ctx, br));
    }

    fn render_branch_leaf_context_menu(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        br: &BranchInfo,
    ) {
        let tr = self.config.i18n();
        ui.label(RichText::new(format!("{}: {}", tr.tree_local_branches, br.name)).strong());
        ui.separator();
        if !br.is_current {
            let lbl = if self.config.auto_stash_on_checkout {
                format!("{} '{}' ({})", tr.sb_checkout, br.name, tr.pref_checkout_autostash)
            } else {
                format!("{} '{}'", tr.sb_checkout, br.name)
            };
            if ui.button(lbl).clicked() {
                ui.close_menu();
                self.checkout_target_with_autostash(ctx, &br.name);
            }
            if ui.button(format!("{} '{}' ({})", tr.sb_merge_into, br.name, self.snapshot.head_branch)).clicked() {
                ui.close_menu();
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.dispatch_local_git_action(
                        ctx,
                        LocalGitOp::MergeBranch {
                            repo,
                            branch: br.name.clone(),
                            no_ff: false,
                            squash: false,
                        },
                        tr.tb_merge,
                        format!("{} '{}'", tr.tb_merge, br.name),
                        MutationPostHint::None,
                    );
                }
            }
            if ui.button(tr.sb_merge_opts).clicked() {
                ui.close_menu();
                self.modals.workflows.merge.open_for(&br.name);
            }
            if ui.button(format!("{} '{}' -> '{}'", tr.sb_rebase_onto, self.snapshot.head_branch, br.name)).clicked() {
                ui.close_menu();
                if let Some(repo) = self.config.active_repo_path.clone() {
                    self.dispatch_local_git_action(
                        ctx,
                        LocalGitOp::RebaseOnto { repo, onto: br.name.clone() },
                        tr.tb_rebase,
                        format!("{} '{}'", tr.tb_rebase, br.name),
                        MutationPostHint::None,
                    );
                }
            }
            if ui.button(tr.sb_rebase_opts).clicked() {
                ui.close_menu();
                self.modals.workflows.rebase.open_for(&br.name);
            }
            ui.separator();
        }
        if ui.button(tr.sb_create_branch_here).clicked() {
            ui.close_menu();
            self.modals.branch_modal_start_point = br.name.clone();
            self.modals.show_branch_modal = true;
        }
        if !br.is_current && ui.button(tr.sb_delete_branch).clicked() {
            ui.close_menu();
            if let Some(repo) = self.config.active_repo_path.clone() {
                self.request_confirmation(PendingConfirmAction::DeleteBranch {
                    repo,
                    branch_name: br.name.clone(),
                    force: false,
                });
            }
        }
        self.render_branch_stack_context_items(ui, ctx, br, tr);
    }
}
