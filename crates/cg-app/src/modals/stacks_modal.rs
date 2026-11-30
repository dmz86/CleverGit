use cg_core::{I18n, WindowPerspective};
use cg_git::{BranchInfo, StackTreeNode};
use eframe::egui::{self, Align, CornerRadius, FontFamily, FontId, Layout, RichText, Stroke, Vec2};

use crate::app::CleverGitApp;
use crate::modals::{DetachedDialogSpec, dialog_frame_colors, show_detached_dialog};
use crate::state::stack_state::StackModalState;
use crate::theme::fonts::{measure_text_width, truncate_text_to_width};
use crate::theme::palette::{on_accent, panel_border_color, subtle_pill_bg, to_color32};
use crate::worker::stack_jobs::{StackJobOp, spawn_stack_job};

impl CleverGitApp {
    pub(crate) fn open_stacks_modal(&mut self, ctx: &egui::Context) {
        self.modals.stacks.open = true;
        self.modals.stacks.status = None;
        if self.modals.stacks.new_child_parent.trim().is_empty() {
            if !self.snapshot.is_detached_head && !self.snapshot.head_branch.is_empty() {
                self.modals.stacks.new_child_parent = self.snapshot.head_branch.clone();
            } else if let Some(first) = self.snapshot.branches_local.first() {
                self.modals.stacks.new_child_parent = first.name.clone();
            }
        }
        if self.modals.stacks.selected_branch.is_none()
            && !self.snapshot.is_detached_head
            && !self.snapshot.head_branch.is_empty()
        {
            self.modals
                .stacks
                .select_branch(Some(self.snapshot.head_branch.clone()));
        } else {
            self.modals.stacks.sync_edit_parent_from_selected();
        }
        self.refresh_stacks_modal(ctx);
    }

    pub(crate) fn refresh_stacks_modal(&mut self, ctx: &egui::Context) {
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        self.modals.stacks.generation = self.modals.stacks.generation.wrapping_add(1);
        self.modals.stacks.busy = true;
        let generation = self.modals.stacks.generation;
        let tx = self.modals.stacks.job_tx.clone();
        let tr = self.config.i18n();
        spawn_stack_job(
            ctx,
            tx,
            self.jobs.fs_suppress_handle.clone(),
            StackJobOp::Load { repo, generation },
            tr,
        );
    }

    fn dispatch_stack_op(&mut self, ctx: &egui::Context, op: StackJobOp) {
        self.modals.stacks.busy = true;
        self.modals.stacks.status = None;
        let tx = self.modals.stacks.job_tx.clone();
        let tr = self.config.i18n();
        spawn_stack_job(ctx, tx, self.jobs.fs_suppress_handle.clone(), op, tr);
    }

    pub(crate) fn render_stacks_modal(&mut self, ctx: &egui::Context) {
        if !self.modals.stacks.open {
            return;
        }
        let needs_reload = self.modals.stacks.loaded_repo.as_ref()
            != self.config.active_repo_path.as_ref()
            || (self.modals.stacks.loaded_snapshot_gen != 0
                && self.modals.stacks.loaded_snapshot_gen != self.caches.snapshot_generation);
        if needs_reload && !self.modals.stacks.busy && self.config.active_repo_path.is_some() {
            self.refresh_stacks_modal(ctx);
        }

        let tr = self.config.i18n();
        let mut open = self.modals.stacks.open;
        let mut close_clicked = false;
        let colors = dialog_frame_colors(&self.palette);

        show_detached_dialog(
            ctx,
            colors,
            DetachedDialogSpec {
                id: "cg_stacks_modal_window",
                title: tr.stacks_title,
                default_size: [760.0, 480.0],
                min_size: [560.0, 340.0],
                embedded_max_size: Some([960.0, 580.0]),
                resizable: true,
                show_close_x: true,
            },
            &mut open,
            |vp_ctx, ui| {
                self.render_stacks_action_bar(ui, vp_ctx, tr);
                ui.add_space(6.0);
                if self.modals.stacks.paused_cascade {
                    self.render_stacks_conflict_banner(ui, vp_ctx, tr);
                    ui.add_space(6.0);
                }
                self.render_stacks_split_body(ui, vp_ctx, tr);
                ui.add_space(6.0);
                ui.separator();
                self.render_stacks_status_footer(ui, tr, &mut close_clicked);
            },
        );

        if close_clicked || !open {
            self.modals.stacks.open = false;
        }
    }

    fn selected_stack_root_and_scope(&self) -> Option<(String, bool)> {
        let target = self
            .modals
            .stacks
            .selected_branch
            .clone()
            .or_else(|| self.modals.stacks.trees.first().map(|n| n.branch.clone()))?;
        let include_root = StackModalState::find_node(&self.modals.stacks.trees, &target)
            .map(|n| n.parent.is_some())
            .unwrap_or_else(|| self.modals.stacks.find_entry(&target).is_some());
        Some((target, include_root))
    }

    fn render_stacks_action_bar(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let busy = self.modals.stacks.busy;
        let paused = self.modals.stacks.paused_cascade;
        let has_repo = self.config.active_repo_path.is_some();
        let target_scope = self.selected_stack_root_and_scope();
        let can_mutate = has_repo && !busy && !paused && target_scope.is_some();

        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(has_repo && !busy, egui::Button::new(tr.hdr_refresh_f5))
                .clicked()
            {
                self.refresh_stacks_modal(ctx);
            }
            if ui
                .add_enabled(can_mutate, egui::Button::new(tr.stacks_cascade_rebase))
                .clicked()
                && let (Some(repo), Some((root_branch, include_root))) =
                    (self.config.active_repo_path.clone(), target_scope.clone())
            {
                self.dispatch_stack_op(
                    ctx,
                    StackJobOp::CascadeRebase {
                        repo,
                        root_branch,
                        include_root,
                    },
                );
            }
            if ui
                .add_enabled(can_mutate, egui::Button::new(tr.stacks_push_stack))
                .clicked()
                && let (Some(repo), Some((root_branch, include_root))) =
                    (self.config.active_repo_path.clone(), target_scope.clone())
            {
                let auth = self.resolve_remote_clone_auth();
                let remote = self.snapshot.remotes.first().map(|r| r.name.clone());
                self.dispatch_stack_op(
                    ctx,
                    StackJobOp::PushStack {
                        repo,
                        root_branch,
                        remote,
                        include_root,
                        auth,
                    },
                );
            }
            if ui
                .add_enabled(
                    has_repo && !busy && target_scope.is_some(),
                    egui::Button::new(
                        RichText::new(tr.stacks_publish_prs)
                            .strong()
                            .color(on_accent(&self.palette)),
                    )
                    .fill(to_color32(self.palette.accent)),
                )
                .clicked()
                && let (Some(repo), Some((root_branch, include_root))) =
                    (self.config.active_repo_path.clone(), target_scope)
            {
                if let Some((acct, _kind, slug)) = self.resolve_hosting_remote_target(true) {
                    self.dispatch_stack_op(
                        ctx,
                        StackJobOp::PublishAndUpdatePrs {
                            repo,
                            root_branch,
                            include_root,
                            acct,
                            slug,
                        },
                    );
                } else {
                    self.modals.stacks.status = Some((true, self.modals.status_toast.clone()));
                }
            }
            if busy {
                ui.spinner();
            }
        });
    }

    fn render_stacks_conflict_banner(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let amber = to_color32(self.palette.accent_amber);
        let rose = to_color32(self.palette.accent_rose);
        let report_opt = self.modals.stacks.last_cascade_report.clone();
        egui::Frame::NONE
            .fill(amber.gamma_multiply(0.14))
            .stroke(Stroke::new(1.0, amber))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                if let Some(rep) = report_opt {
                    let br_raw = rep.conflicted_branch.as_deref().unwrap_or("-");
                    let total = rep.rebased_branches.len() + rep.remaining_branches.len() + 1;
                    let prefix_sample = format!(
                        "{}:  ({}/{total})",
                        tr.job_stack_rebase_failed,
                        rep.rebased_branches.len()
                    );
                    let font = egui::TextStyle::Body.resolve(ui.style());
                    let prefix_w = measure_text_width(ui, font.clone(), &prefix_sample);
                    let br_max = (ui.available_width() - prefix_w - 16.0).max(80.0);
                    let br_disp = truncate_text_to_width(ui, br_raw, &font, br_max);
                    ui.label(
                        RichText::new(format!(
                            "{}: {br_disp} ({}/{total})",
                            tr.job_stack_rebase_failed,
                            rep.rebased_branches.len(),
                        ))
                        .strong()
                        .color(rose),
                    )
                    .on_hover_text(br_raw);
                } else {
                    ui.label(
                        RichText::new(tr.job_stack_rebase_failed)
                            .strong()
                            .color(rose),
                    );
                }
                ui.add_space(4.0);
                let busy = self.modals.stacks.busy;
                ui.horizontal_wrapped(|ui| {
                    if ui.button(tr.banner_open_conflict_solver).clicked() {
                        let first_conflict = self
                            .snapshot
                            .files
                            .iter()
                            .find(|f| f.is_conflicted)
                            .map(|f| f.path.clone())
                            .or_else(|| self.selection.selected_file_path.clone());
                        self.open_conflict_solver_window(ctx, first_conflict.as_deref());
                    }
                    if ui
                        .add_enabled(!busy, egui::Button::new(tr.banner_continue))
                        .clicked()
                        && let Some(repo) = self.config.active_repo_path.clone()
                    {
                        self.dispatch_stack_op(ctx, StackJobOp::CascadeRebaseContinue { repo });
                    }
                    if ui
                        .add_enabled(!busy, egui::Button::new(tr.banner_abort))
                        .clicked()
                        && let Some(repo) = self.config.active_repo_path.clone()
                    {
                        self.dispatch_stack_op(
                            ctx,
                            StackJobOp::CascadeRebaseAbort {
                                repo,
                                rollback: true,
                            },
                        );
                    }
                });
            });
    }

    fn render_stacks_split_body(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let total_h = (ui.available_height() - 40.0).max(110.0);
        let avail_w = ui.available_width().clamp(320.0, 940.0);
        let left_w = (avail_w * 0.54).max(160.0);
        let right_w = (avail_w - left_w - 8.0).max(140.0);
        let top_left = ui.cursor().min;
        let left_rect = egui::Rect::from_min_size(top_left, Vec2::new(left_w, total_h));
        let right_rect = egui::Rect::from_min_size(
            egui::Pos2::new(left_rect.max.x + 8.0, top_left.y),
            Vec2::new(right_w, total_h),
        );

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(left_rect), |ui| {
            ui.set_clip_rect(left_rect);
            self.render_stacks_tree_pane(ui, ctx, tr, total_h);
        });
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_rect), |ui| {
            ui.set_clip_rect(right_rect);
            self.render_stacks_editor_pane(ui, ctx, tr, total_h);
        });
        ui.advance_cursor_after_rect(egui::Rect::from_min_size(
            top_left,
            Vec2::new(avail_w, total_h),
        ));
    }

    fn render_stacks_tree_pane(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
        height: f32,
    ) {
        let card_bg = to_color32(self.palette.bg_secondary);
        let border = panel_border_color(&self.palette);
        let muted = to_color32(self.palette.text_muted);

        egui::Frame::NONE
            .fill(card_bg)
            .stroke(Stroke::new(1.0, border))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.set_min_size(Vec2::new(ui.available_width(), (height - 16.0).max(80.0)));
                let trees = self.modals.stacks.trees.clone();
                if trees.is_empty() {
                    ui.label(RichText::new(tr.stacks_empty_hint).size(12.0).color(muted));
                    return;
                }
                let mut clicked_branch: Option<String> = None;
                let mut dbl_clicked_branch: Option<String> = None;
                egui::ScrollArea::vertical()
                    .id_salt("stacks_tree_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for node in &trees {
                            self.render_stack_tree_node(
                                ui,
                                node,
                                0,
                                tr,
                                &mut clicked_branch,
                                &mut dbl_clicked_branch,
                            );
                        }
                    });
                if let Some(br) = clicked_branch {
                    self.modals.stacks.select_branch(Some(br.clone()));
                    self.modals.stacks.new_child_parent = br;
                }
                if let Some(br) = dbl_clicked_branch {
                    self.checkout_target_with_autostash(ctx, &br);
                }
            });
    }

    fn render_stack_tree_node(
        &self,
        ui: &mut egui::Ui,
        node: &StackTreeNode,
        depth: usize,
        tr: &'static I18n,
        clicked_branch: &mut Option<String>,
        dbl_clicked_branch: &mut Option<String>,
    ) {
        let is_sel = self.modals.stacks.selected_branch.as_deref() == Some(node.branch.as_str());
        let is_head = self.snapshot.head_branch == node.branch;
        let accent = to_color32(self.palette.accent);
        let amber = to_color32(self.palette.accent_amber);
        let mint = to_color32(self.palette.accent_mint);
        let muted = to_color32(self.palette.text_muted);
        let sel_bg = subtle_pill_bg(&self.palette);

        ui.push_id(("stack_tree_node", &node.branch), |ui| {
            let _ = ui.horizontal(|ui| {
                ui.add_space(depth as f32 * 14.0);
                if depth > 0 {
                    ui.label(RichText::new("|-").monospace().color(muted));
                }
                let counts_str = if node.ahead_of_parent > 0 || node.behind_parent > 0 {
                    format!("+{} -{}", node.ahead_of_parent, node.behind_parent)
                } else {
                    String::new()
                };
                let counts_font = FontId::new(10.5, FontFamily::Monospace);
                let counts_w = if counts_str.is_empty() {
                    0.0
                } else {
                    measure_text_width(ui, counts_font, &counts_str) + 8.0
                };
                let bang_w = if node.needs_rebase { 14.0 } else { 0.0 };
                let avail_after_badges = (ui.available_width() - counts_w - bang_w - 12.0).max(72.0);
                let (branch_max_w, pr_max_w) = if node.pr_number.is_some() {
                    let b_w = (avail_after_badges * 0.54).max(64.0);
                    let p_w = (avail_after_badges - b_w - 6.0).max(56.0);
                    (b_w, p_w)
                } else {
                    (avail_after_badges, 0.0)
                };
                let head_marker = if is_head { "* " } else { "" };
                let branch_raw = format!("{head_marker}{}", node.branch);
                let branch_font = egui::TextStyle::Body.resolve(ui.style());
                let branch_text_max =
                    (branch_max_w - ui.spacing().button_padding.x * 2.0 - 4.0).max(40.0);
                let branch_disp = truncate_text_to_width(ui, &branch_raw, &branch_font, branch_text_max);
                let text = RichText::new(branch_disp).strong().color(if is_sel {
                    accent
                } else {
                    to_color32(self.palette.text_primary)
                });
                let mut lbl_resp = ui.selectable_label(is_sel, text);
                if is_sel {
                    ui.painter().rect_stroke(
                        lbl_resp.rect,
                        CornerRadius::same(4),
                        Stroke::new(1.0, sel_bg),
                        egui::StrokeKind::Inside,
                    );
                }
                let mut hover_info = format!("{} ({})", node.branch, node.head_oid);
                if let Some(pr_num) = node.pr_number {
                    let parent_lbl = node.parent.as_deref().unwrap_or("");
                    let pr_raw = format!("#{pr_num} ({} {parent_lbl})", tr.stacks_pr_target_label);
                    let pr_font = FontId::new(11.0, FontFamily::Monospace);
                    let pr_disp = truncate_text_to_width(ui, &pr_raw, &pr_font, pr_max_w);
                    ui.label(RichText::new(pr_disp).monospace().size(11.0).color(mint))
                        .on_hover_text(&pr_raw);
                    hover_info = format!("{hover_info}\n{pr_raw}");
                }
                if !counts_str.is_empty() {
                    ui.label(RichText::new(counts_str).monospace().size(10.5).color(muted));
                }
                if node.needs_rebase {
                    ui.label(RichText::new("!").strong().color(amber));
                }
                if lbl_resp.clicked() {
                    *clicked_branch = Some(node.branch.clone());
                }
                if lbl_resp.double_clicked() {
                    *dbl_clicked_branch = Some(node.branch.clone());
                }
                lbl_resp = lbl_resp.on_hover_text(hover_info);
                let _ = lbl_resp;
            });
        });

        for child in &node.children {
            self.render_stack_tree_node(
                ui,
                child,
                depth + 1,
                tr,
                clicked_branch,
                dbl_clicked_branch,
            );
        }
    }

    fn render_stacks_editor_pane(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
        height: f32,
    ) {
        let card_bg = to_color32(self.palette.bg_secondary);
        let border = panel_border_color(&self.palette);
        let local_branches: Vec<String> = self
            .snapshot
            .branches_local
            .iter()
            .map(|b| b.name.clone())
            .collect();

        egui::Frame::NONE
            .fill(card_bg)
            .stroke(Stroke::new(1.0, border))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.set_min_size(Vec2::new(ui.available_width(), (height - 16.0).max(80.0)));
                egui::ScrollArea::vertical()
                    .id_salt("stacks_editor_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.render_stacks_create_child_section(ui, ctx, &local_branches, tr);
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(8.0);
                        self.render_stacks_selected_section(ui, ctx, &local_branches, tr);
                    });
            });
    }

    fn render_stacks_create_child_section(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        local_branches: &[String],
        tr: &'static I18n,
    ) {
        ui.label(RichText::new(tr.stacks_create_child).strong().size(12.5));
        ui.add_space(4.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.modals.stacks.new_child_name)
                .hint_text(tr.dlg_branch_name)
                .desired_width(f32::INFINITY),
        );
        ui.add_space(4.0);
        if self.modals.stacks.new_child_parent.trim().is_empty()
            && let Some(first) = local_branches.first()
        {
            self.modals.stacks.new_child_parent = first.clone();
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(tr.stacks_set_parent);
            let sel_parent = self.modals.stacks.new_child_parent.clone();
            let combo_w = 170.0_f32.min((ui.available_width() - 80.0).max(100.0));
            let combo_font = egui::TextStyle::Button.resolve(ui.style());
            let sel_disp =
                truncate_text_to_width(ui, &sel_parent, &combo_font, (combo_w - 28.0).max(56.0));
            let cb_resp = egui::ComboBox::from_id_salt("stack_create_parent_combo")
                .selected_text(sel_disp)
                .width(combo_w)
                .show_ui(ui, |ui| {
                    for br in local_branches {
                        let item_disp = truncate_text_to_width(ui, br, &combo_font, 260.0);
                        if ui
                            .selectable_label(self.modals.stacks.new_child_parent == *br, item_disp)
                            .on_hover_text(br)
                            .clicked()
                        {
                            self.modals.stacks.new_child_parent = br.clone();
                        }
                    }
                });
            if !sel_parent.is_empty() {
                cb_resp.response.on_hover_text(sel_parent);
            }
        });
        ui.checkbox(&mut self.modals.stacks.new_child_checkout, tr.dlg_branch_checkout);
        let name = self.modals.stacks.new_child_name.trim().to_string();
        let parent = self.modals.stacks.new_child_parent.trim().to_string();
        let can_create = !self.modals.stacks.busy
            && !name.is_empty()
            && !parent.is_empty()
            && self.config.active_repo_path.is_some();
        if ui
            .add_enabled(can_create, egui::Button::new(tr.dlg_branch_title))
            .clicked()
            && let Some(repo) = self.config.active_repo_path.clone()
        {
            let checkout = self.modals.stacks.new_child_checkout;
            self.modals.stacks.selected_branch = Some(name.clone());
            self.modals.stacks.edit_parent_branch = parent.clone();
            self.modals.stacks.new_child_name.clear();
            self.dispatch_stack_op(
                ctx,
                StackJobOp::CreateStackedBranch {
                    repo,
                    name,
                    parent,
                    checkout,
                },
            );
        }
    }

    fn render_stacks_selected_section(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        local_branches: &[String],
        tr: &'static I18n,
    ) {
        let Some(selected) = self.modals.stacks.selected_branch.clone() else {
            return;
        };
        let entry_opt = self.modals.stacks.find_entry(&selected).cloned();
        let heading_font = FontId::new(13.0, FontFamily::Proportional);
        let heading_disp = truncate_text_to_width(
            ui,
            &selected,
            &heading_font,
            (ui.available_width() - 8.0).max(80.0),
        );
        ui.label(
            RichText::new(heading_disp)
                .strong()
                .size(13.0)
                .color(to_color32(self.palette.accent)),
        )
        .on_hover_text(&selected);
        ui.add_space(4.0);
        if self.modals.stacks.edit_parent_branch.is_empty()
            && let Some(ref e) = entry_opt
        {
            self.modals.stacks.edit_parent_branch = e.parent.clone();
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(tr.stacks_set_parent);
            let cur_edit = self.modals.stacks.edit_parent_branch.clone();
            let combo_w = 170.0_f32.min((ui.available_width() - 80.0).max(100.0));
            let combo_font = egui::TextStyle::Button.resolve(ui.style());
            let cur_disp =
                truncate_text_to_width(ui, &cur_edit, &combo_font, (combo_w - 28.0).max(56.0));
            let cb_resp = egui::ComboBox::from_id_salt("stack_reparent_combo")
                .selected_text(cur_disp)
                .width(combo_w)
                .show_ui(ui, |ui| {
                    for br in local_branches {
                        if *br == selected {
                            continue;
                        }
                        let item_disp = truncate_text_to_width(ui, br, &combo_font, 260.0);
                        if ui
                            .selectable_label(self.modals.stacks.edit_parent_branch == *br, item_disp)
                            .on_hover_text(br)
                            .clicked()
                        {
                            self.modals.stacks.edit_parent_branch = br.clone();
                        }
                    }
                });
            if !cur_edit.is_empty() {
                cb_resp.response.on_hover_text(cur_edit);
            }
            let can_apply = !self.modals.stacks.busy
                && !self.modals.stacks.edit_parent_branch.trim().is_empty()
                && self.modals.stacks.edit_parent_branch.trim() != selected;
            if ui
                .add_enabled(can_apply, egui::Button::new(tr.btn_apply))
                .clicked()
                && let Some(repo) = self.config.active_repo_path.clone()
            {
                let parent = self.modals.stacks.edit_parent_branch.trim().to_string();
                let pr_num = entry_opt.as_ref().and_then(|e| e.pr_number);
                self.dispatch_stack_op(
                    ctx,
                    StackJobOp::SetParent {
                        repo,
                        branch: selected.clone(),
                        parent,
                        pr_number: pr_num,
                    },
                );
            }
        });

        if let Some(ref entry) = entry_opt {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if let Some(pr_num) = entry.pr_number
                    && ui.button(format!("PR #{pr_num}")).clicked()
                {
                    self.hosting_ui.select_pr(pr_num);
                    self.config.active_perspective = WindowPerspective::Hosting;
                    self.hydrate_active_perspective(ctx);
                    self.modals.stacks.open = false;
                }
                if ui
                    .add_enabled(
                        !self.modals.stacks.busy,
                        egui::Button::new(tr.stacks_remove_from_stack),
                    )
                    .clicked()
                    && let Some(repo) = self.config.active_repo_path.clone()
                {
                    self.dispatch_stack_op(
                        ctx,
                        StackJobOp::RemoveFromStack {
                            repo,
                            branch: selected,
                        },
                    );
                }
            });
        }
    }

    fn render_stacks_status_footer(
        &self,
        ui: &mut egui::Ui,
        tr: &'static I18n,
        close_clicked: &mut bool,
    ) {
        ui.horizontal(|ui| {
            let btn_font = egui::TextStyle::Button.resolve(ui.style());
            let close_reserve = measure_text_width(ui, btn_font, tr.btn_close)
                + ui.spacing().button_padding.x * 2.0
                + 14.0;
            let status_max = (ui.available_width() - close_reserve).max(0.0);
            if let Some((is_err, ref msg)) = self.modals.stacks.status
                && status_max >= 24.0
            {
                let col = if is_err {
                    to_color32(self.palette.diff_del_fg)
                } else {
                    to_color32(self.palette.diff_add_fg)
                };
                let status_font = FontId::new(11.5, FontFamily::Proportional);
                let clipped = truncate_text_to_width(ui, msg, &status_font, status_max);
                if !clipped.is_empty() {
                    ui.label(RichText::new(clipped).size(11.5).color(col))
                        .on_hover_text(msg);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(tr.btn_close).clicked() {
                    *close_clicked = true;
                }
            });
        });
    }

    pub(crate) fn render_branch_stack_context_items(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        br: &BranchInfo,
        tr: &'static I18n,
    ) {
        ui.separator();
        if ui.button(tr.stacks_create_child).clicked() {
            ui.close_menu();
            self.modals.stacks.new_child_parent = br.name.clone();
            self.modals.stacks.select_branch(Some(br.name.clone()));
            self.open_stacks_modal(ctx);
        }
        if ui.button(tr.stacks_menu_item).clicked() {
            ui.close_menu();
            self.modals.stacks.select_branch(Some(br.name.clone()));
            self.open_stacks_modal(ctx);
        }
    }
}
