use std::path::{Path, PathBuf};

use cg_core::WindowPerspective;
use eframe::egui::{self, CornerRadius, FontId, RichText, Stroke, Vec2};

use crate::app::CleverGitApp;
use crate::theme::palette::{panel_border_color, to_color32};

impl CleverGitApp {
    /// Multi-Tab Repository Strip (SmartGit Standard Window style, available across perspectives when >=2 repos open).
    pub(crate) fn render_repo_tabs_bar(&mut self, ctx: &egui::Context) {
        let show_tabs = self.config.open_repo_tabs.len() > 1
            || (self.config.active_perspective == WindowPerspective::Standard
                && !self.config.open_repo_tabs.is_empty());
        if !show_tabs {
            return;
        }

        let tr = self.config.i18n();
        let bg = to_color32(self.palette.bg_primary);
        let border = panel_border_color(&self.palette);
        let accent = to_color32(self.palette.accent);
        let mut switch_to: Option<PathBuf> = None;
        let mut close_tab: Option<PathBuf> = None;

        egui::TopBottomPanel::top("cg_repo_tabs_bar")
            .exact_height(28.0)
            .frame(
                egui::Frame::NONE
                    .fill(bg)
                    .stroke(Stroke::new(1.0, border))
                    .inner_margin(egui::Margin::symmetric(8, 2)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::horizontal()
                    .id_salt("cg_repo_tabs_scroll")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let tabs = self.config.open_repo_tabs.clone();
                            let active_path = self.config.active_repo_path.clone();

                            for (idx, repo_path) in tabs.iter().enumerate() {
                                let is_active = active_path.as_ref() == Some(repo_path);
                                self.render_single_repo_tab(
                                    ui,
                                    idx,
                                    repo_path,
                                    is_active,
                                    tabs.len() > 1,
                                    &mut switch_to,
                                    &mut close_tab,
                                );
                            }

                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("+")
                                            .font(FontId::proportional(12.5))
                                            .strong()
                                            .color(accent),
                                    )
                                    .min_size(Vec2::new(22.0, 20.0)),
                                )
                                .on_hover_text(tr.tab_new_repo)
                                .clicked()
                            {
                                self.spawn_pick_repo_folder(ctx, true);
                            }
                        });
                    });
            });

        if let Some(target) = switch_to {
            self.switch_active_repo(ctx, target);
        }
        if let Some(closing) = close_tab {
            self.config.open_repo_tabs.retain(|p| p != &closing);
            self.parity.tab_snapshots.remove(&closing);
            if self.config.active_repo_path.as_ref() == Some(&closing)
                && let Some(next) = self.config.open_repo_tabs.first().cloned()
            {
                self.switch_active_repo(ctx, next);
            } else {
                self.mark_config_dirty(ctx);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_single_repo_tab(
        &self,
        ui: &mut egui::Ui,
        idx: usize,
        repo_path: &Path,
        is_active: bool,
        can_close: bool,
        switch_to: &mut Option<PathBuf>,
        close_tab: &mut Option<PathBuf>,
    ) {
        let tr = self.config.i18n();
        let bg = to_color32(self.palette.bg_primary);
        let active_bg = to_color32(self.palette.bg_elevated);
        let border = panel_border_color(&self.palette);
        let accent = to_color32(self.palette.accent);
        let text_primary = to_color32(self.palette.text_primary);
        let text_muted = to_color32(self.palette.text_muted);

        let repo_name = repo_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("repo");
        let dirty_count = if is_active {
            self.snapshot.modified_count()
                + self.snapshot.staged_count()
                + self.snapshot.untracked_count()
        } else {
            self.parity
                .tab_snapshots
                .get(repo_path)
                .map(|(s, _)| s.modified_count() + s.staged_count() + s.untracked_count())
                .unwrap_or(0)
        };
        let label_txt = if dirty_count > 0 {
            format!("{repo_name} ({dirty_count})")
        } else {
            repo_name.to_string()
        };

        ui.push_id(("repo_tab_item", idx), |ui| {
            let frame = egui::Frame::NONE
                .fill(if is_active { active_bg } else { bg })
                .stroke(Stroke::new(1.0, if is_active { accent } else { border }))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::symmetric(8, 2));

            let frame_resp = frame.show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    let btn = ui.add(
                        egui::Button::new(
                            RichText::new(&label_txt)
                                .font(FontId::proportional(11.5))
                                .strong()
                                .color(if is_active { text_primary } else { text_muted }),
                        )
                        .frame(false),
                    );
                    if btn.clicked() && !is_active {
                        *switch_to = Some(repo_path.to_path_buf());
                    }
                    if can_close && btn.middle_clicked() {
                        *close_tab = Some(repo_path.to_path_buf());
                    }
                    if can_close {
                        let close_btn = ui
                            .add(
                                egui::Button::new(
                                    RichText::new("x")
                                        .font(FontId::proportional(10.5))
                                        .color(text_muted),
                                )
                                .frame(false)
                                .min_size(Vec2::new(14.0, 14.0)),
                            )
                            .on_hover_text(tr.tab_close);
                        if close_btn.clicked() || close_btn.middle_clicked() {
                            *close_tab = Some(repo_path.to_path_buf());
                        }
                    }
                });
            });
            if can_close
                && close_tab.is_none()
                && ui.rect_contains_pointer(frame_resp.response.rect)
                && ui.input(|i| i.pointer.button_clicked(egui::PointerButton::Middle))
            {
                *close_tab = Some(repo_path.to_path_buf());
            }
        });
    }
}
