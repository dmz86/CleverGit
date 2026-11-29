use cg_core::I18n;
use cg_git::ActiveGitOperation;
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontFamily, FontId, Id, LayerId, Layout, Order,
    RichText, Stroke, StrokeKind, Vec2,
};

use crate::app::CleverGitApp;
use crate::state::PendingConfirmAction;
use crate::theme::palette::{on_accent, panel_border_color};
use crate::theme::to_color32;
use crate::widgets::{apply_accessible_button, paint_focus_ring};
use crate::worker::{LocalGitOp, MutationPostHint};

impl CleverGitApp {
    /// Non-intrusive repository state banner rendered only when an active Git operation or detached HEAD exists.
    pub(crate) fn render_repo_state_banner(&mut self, ctx: &egui::Context) {
        let active_op = self
            .snapshot
            .active_operation
            .filter(|op| *op != ActiveGitOperation::None);
        let detached = self.snapshot.is_detached_head;
        if active_op.is_none() && !detached {
            return;
        }

        let tr = self.config.i18n();
        let (badge_label, accent_col) = self.banner_badge_and_accent(active_op, tr);
        let conflict_count = self.snapshot.files.iter().filter(|f| f.is_conflicted).count();
        let detail = self.snapshot.active_operation_detail.clone();
        let head_short: String = self.snapshot.head_oid.chars().take(8).collect();
        let repo_opt = self.config.active_repo_path.clone();

        egui::TopBottomPanel::top("cg_repo_state_banner")
            .min_height(32.0)
            .frame(
                egui::Frame::NONE
                    .fill(to_color32(self.palette.bg_elevated))
                    .stroke(Stroke::new(1.0, accent_col.gamma_multiply(0.55)))
                    .inner_margin(egui::Margin::symmetric(10, 5)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
                    self.render_banner_status(
                        ui, tr, active_op, detached, badge_label, accent_col,
                        detail.as_deref(), &head_short, conflict_count,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        self.render_banner_actions(
                            ui, ctx, tr, active_op, detached, conflict_count, repo_opt.as_ref(),
                        );
                    });
                });
            });
    }

    fn banner_badge_and_accent(
        &self,
        op: Option<ActiveGitOperation>,
        tr: &'static I18n,
    ) -> (&'static str, Color32) {
        if op == Some(ActiveGitOperation::Rebasing) {
            if self.parity.active_split_commit_oid.is_some() {
                return (tr.banner_splitting_commit, to_color32(self.palette.accent));
            }
            if self.parity.active_modify_commit_oid.is_some() {
                return (tr.banner_modifying_commit, to_color32(self.palette.accent_amber));
            }
        }
        match op {
            Some(ActiveGitOperation::Merging) => (tr.banner_merging, to_color32(self.palette.accent_amber)),
            Some(ActiveGitOperation::Rebasing) => (tr.banner_rebasing, to_color32(self.palette.accent_amber)),
            Some(ActiveGitOperation::CherryPicking) => (tr.banner_cherry_picking, to_color32(self.palette.accent_indigo)),
            Some(ActiveGitOperation::Reverting) => (tr.banner_reverting, to_color32(self.palette.accent_rose)),
            Some(ActiveGitOperation::Bisecting) => (tr.banner_bisecting, to_color32(self.palette.accent)),
            None | Some(ActiveGitOperation::None) => (tr.banner_detached_head, to_color32(self.palette.accent_amber)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_banner_status(
        &self,
        ui: &mut egui::Ui,
        tr: &'static I18n,
        active_op: Option<ActiveGitOperation>,
        detached: bool,
        badge_label: &str,
        accent_col: Color32,
        detail: Option<&str>,
        head_short: &str,
        conflict_count: usize,
    ) {
        let pill_fg = on_accent(&self.palette);
        egui::Frame::NONE
            .fill(accent_col)
            .corner_radius(CornerRadius::same(4))
            .inner_margin(egui::Margin::symmetric(7, 2))
            .show(ui, |ui| {
                ui.label(RichText::new(badge_label).strong().size(11.0).color(pill_fg));
            });

        if active_op.is_some() && detached {
            let amber = to_color32(self.palette.accent_amber);
            egui::Frame::NONE
                .fill(amber.gamma_multiply(0.20))
                .stroke(Stroke::new(1.0, amber))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    ui.label(RichText::new(tr.banner_detached_head).strong().size(10.5).color(amber));
                });
        }

        if let Some(d) = detail.filter(|s| !s.trim().is_empty()) {
            ui.label(RichText::new(d).size(11.5).color(to_color32(self.palette.text_primary)));
        } else if detached && !head_short.is_empty() {
            ui.label(RichText::new(format!("@ {head_short}")).monospace().size(11.5).color(to_color32(self.palette.text_muted)));
        }

        if conflict_count > 0 {
            ui.label(
                RichText::new(format!("{}: {conflict_count}", tr.banner_conflicts_label))
                    .strong()
                    .size(11.5)
                    .color(to_color32(self.palette.accent_rose)),
            );
        }
    }

    fn banner_btn(&self, ui: &mut egui::Ui, label: &str, color: Option<Color32>, strong: bool) -> egui::Response {
        let mut rt = RichText::new(label).size(11.5);
        if strong {
            rt = rt.strong();
        }
        if let Some(c) = color {
            rt = rt.color(c);
        }
        let resp = ui.button(rt);
        apply_accessible_button(&resp, label, None, true);
        if resp.has_focus() {
            paint_focus_ring(ui, resp.rect, CornerRadius::same(4), &self.palette);
        }
        resp
    }

    #[allow(clippy::too_many_arguments)]
    fn render_banner_actions(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
        active_op: Option<ActiveGitOperation>,
        detached: bool,
        conflict_count: usize,
        repo_opt: Option<&std::path::PathBuf>,
    ) {
        if let (Some(op), Some(repo)) = (active_op, repo_opt) {
            let op_label = op.label().unwrap_or(tr.banner_operation_fallback).to_string();
            let rose = Some(to_color32(self.palette.accent_rose));
            if self.banner_btn(ui, tr.banner_abort, rose, false).clicked() {
                self.request_confirmation(PendingConfirmAction::AbortActiveOperation {
                    repo: repo.clone(),
                    op_label: op_label.clone(),
                });
            }
            if op != ActiveGitOperation::Merging && self.banner_btn(ui, tr.banner_skip, None, false).clicked() {
                self.dispatch_local_git_action(
                    ctx,
                    LocalGitOp::SkipActiveOperation { repo: repo.clone() },
                    tr.banner_skip_op,
                    format!("{} ({op_label})", tr.banner_skip_op),
                    MutationPostHint::None,
                );
            }
            if op == ActiveGitOperation::Bisecting {
                for (lbl, good) in [
                    (tr.banner_bisect_bad, false),
                    (tr.banner_bisect_good, true),
                ] {
                    if self.banner_btn(ui, lbl, None, false).clicked() {
                        self.dispatch_local_git_action(
                            ctx,
                            LocalGitOp::BisectMark { repo: repo.clone(), good },
                            lbl,
                            lbl.to_string(),
                            MutationPostHint::None,
                        );
                    }
                }
            } else {
                let mint = Some(to_color32(self.palette.accent_mint));
                if self.banner_btn(ui, tr.banner_continue, mint, true).clicked() {
                    self.dispatch_local_git_action(
                        ctx,
                        LocalGitOp::ContinueActiveOperation { repo: repo.clone() },
                        tr.banner_continue_op,
                        format!("{} ({op_label})", tr.banner_continue_op),
                        MutationPostHint::None,
                    );
                }
            }
        }

        if conflict_count > 0 {
            let accent = Some(to_color32(self.palette.accent));
            if self.banner_btn(ui, tr.banner_open_conflict_solver, accent, true).clicked() {
                let target = self.snapshot.files.iter().find(|f| f.is_conflicted).map(|f| f.path.clone());
                self.open_conflict_solver_window(ctx, target.as_deref());
            }
        }

        if detached && self.banner_btn(ui, tr.banner_create_branch, None, false).clicked() {
            self.modals.branch_modal_start_point = "HEAD".to_string();
            self.modals.new_branch_checkout = true;
            self.modals.show_branch_modal = true;
        }
    }

    /// Paint foreground overlay for external folder drag-hover and open dropped Git repo off-thread.
    pub(crate) fn handle_external_repo_drop(&mut self, ctx: &egui::Context) {
        let (hovered_files, dropped_files) =
            ctx.input(|i| (i.raw.hovered_files.clone(), i.raw.dropped_files.clone()));
        if hovered_files.iter().any(|h| h.path.as_ref().is_none_or(|p| p.is_dir())) {
            let tr = self.config.i18n();
            let screen = ctx.screen_rect();
            let accent = to_color32(self.palette.accent);
            let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("cg_external_repo_drop_overlay")));
            painter.rect_filled(screen, CornerRadius::ZERO, accent.gamma_multiply(0.12));
            painter.rect_stroke(screen.shrink(4.0), CornerRadius::same(8), Stroke::new(2.0, accent), StrokeKind::Inside);
            let pill = egui::Rect::from_center_size(screen.center(), Vec2::new(340.0, 44.0));
            painter.rect_filled(pill, CornerRadius::same(8), to_color32(self.palette.bg_elevated));
            painter.rect_stroke(pill, CornerRadius::same(8), Stroke::new(1.5, panel_border_color(&self.palette)), StrokeKind::Inside);
            painter.text(pill.center(), Align2::CENTER_CENTER, tr.dnd_drop_repo_hint, FontId::new(13.5, FontFamily::Proportional), to_color32(self.palette.text_primary));
        }

        if let Some(dropped_path) = dropped_files.into_iter().find_map(|d| d.path) {
            let tr = self.config.i18n();
            let label = format!("{} '{}'", tr.hdr_open_init_repo, dropped_path.display());
            let ok = format!("{} '{}'", tr.dock_repositories, dropped_path.display());
            self.dispatch_local_git_action(
                ctx,
                LocalGitOp::OpenDroppedRepo { path: dropped_path },
                &label,
                ok,
                MutationPostHint::None,
            );
        }
    }
}
