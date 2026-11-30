use crate::app::CleverGitApp;
use crate::state::CloneWizardTab;
use crate::theme::palette::{panel_border_color, to_color32};
use egui::{self, CornerRadius, FontId, RichText, Stroke};

impl CleverGitApp {
    pub(crate) fn render_clone_destination_card(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
    ) {
        let tr = self.config.i18n();
        let card_bg = to_color32(self.palette.bg_secondary);
        let border_col = panel_border_color(&self.palette);
        let accent_col = to_color32(self.palette.accent);

        egui::Frame::NONE
            .fill(card_bg)
            .stroke(Stroke::new(1.0, border_col))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(tr.clone_dest_section_title)
                            .strong()
                            .size(12.5),
                    );
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(tr.clone_parent_dir_label)
                                .strong()
                                .size(12.0),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.clone_wizard.clone_parent_dir)
                                .desired_width(320.0)
                                .font(FontId::monospace(12.0))
                                .margin(egui::Margin::symmetric(8, 5)),
                        );
                        if ui
                            .add(
                                egui::Button::new(tr.clone_btn_browse)
                                    .corner_radius(CornerRadius::same(6)),
                            )
                            .clicked()
                        {
                            self.spawn_pick_clone_dest_folder(ctx);
                        }
                        let multi_count =
                            if self.clone_wizard.clone_wizard_tab == CloneWizardTab::BrowseProviders
                            {
                                self.clone_wizard.clone_provider_selected_repos.len()
                            } else {
                                1
                            };
                        if multi_count <= 1 {
                            ui.separator();
                            ui.label(
                                RichText::new(tr.clone_folder_name_label)
                                    .strong()
                                    .size(12.0),
                            );
                            if ui
                                .add(
                                    egui::TextEdit::singleline(
                                        &mut self.clone_wizard.clone_folder_name,
                                    )
                                    .hint_text(tr.clone_folder_name_label)
                                    .desired_width(150.0)
                                    .font(FontId::monospace(12.0))
                                    .margin(egui::Margin::symmetric(8, 5)),
                                )
                                .changed()
                            {
                                self.clone_wizard.clone_folder_custom_edited =
                                    !self.clone_wizard.clone_folder_name.trim().is_empty();
                            }
                        } else {
                            ui.label(
                                RichText::new(format!("({multi_count} {})", tr.clone_auto_subfolders))
                                    .size(11.5)
                                    .color(accent_col),
                            );
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(
                            &mut self.clone_wizard.clone_recurse_submodules,
                            tr.clone_chk_submodules,
                        );
                        ui.separator();
                        ui.label(RichText::new(tr.clone_branch_label).size(12.0));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.clone_wizard.clone_branch)
                                .hint_text(tr.clone_branch_label)
                                .desired_width(105.0)
                                .margin(egui::Margin::symmetric(6, 4)),
                        );
                        ui.separator();
                        ui.checkbox(
                            &mut self.clone_wizard.clone_shallow,
                            tr.clone_chk_shallow,
                        );
                        if self.clone_wizard.clone_shallow {
                            ui.add(
                                egui::DragValue::new(&mut self.clone_wizard.clone_shallow_depth)
                                    .range(1..=1000),
                            );
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(
                            &mut self.clone_wizard.clone_partial_blobless,
                            tr.clone_chk_partial_blobless,
                        );
                        ui.separator();
                        ui.checkbox(
                            &mut self.clone_wizard.clone_sparse_cone,
                            tr.clone_chk_sparse_cone,
                        );
                    });
                });
            });
    }
}
