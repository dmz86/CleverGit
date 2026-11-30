use std::sync::mpsc::{self, Receiver, Sender};

use cg_core::I18n;
use cg_git::SshKeyMetadata;
use cg_git::ssh_keys::SUPPORTED_SSH_FORGE_HOSTS;
use cg_providers::HostingIntegration;
use eframe::egui::{self, Align, CornerRadius, FontFamily, FontId, Layout, RichText, Stroke};

use crate::app::CleverGitApp;
use crate::modals::{DetachedDialogSpec, dialog_frame_colors, show_detached_dialog};
use crate::theme::fonts::{measure_text_width, truncate_text_to_width};
use crate::theme::palette::{on_accent, panel_border_color, to_color32};
use crate::worker::ssh_monorepo_jobs::{SshKeyJobOp, SshKeyJobOutput, spawn_ssh_key_job};

pub(crate) struct SshKeysModalState {
    pub(crate) open: bool,
    pub(crate) loading: bool,
    pub(crate) keys: Vec<SshKeyMetadata>,
    pub(crate) selected_key_idx: Option<usize>,
    pub(crate) new_key_name: String,
    pub(crate) new_key_comment: String,
    pub(crate) new_key_passphrase: String,
    pub(crate) show_passphrase: bool,
    pub(crate) test_host_idx: usize,
    pub(crate) test_custom_host: String,
    pub(crate) test_accept_new_host_key: bool,
    pub(crate) test_use_selected_key: bool,
    pub(crate) status: Option<(bool, String)>,
    pub(crate) job_tx: Sender<SshKeyJobOutput>,
    pub(crate) job_rx: Receiver<SshKeyJobOutput>,
}

impl Default for SshKeysModalState {
    fn default() -> Self {
        let (job_tx, job_rx) = mpsc::channel();
        Self {
            open: false,
            loading: false,
            keys: Vec::new(),
            selected_key_idx: None,
            new_key_name: "id_ed25519_clevergit".to_string(),
            new_key_comment: String::new(),
            new_key_passphrase: String::new(),
            show_passphrase: false,
            test_host_idx: 0,
            test_custom_host: String::new(),
            test_accept_new_host_key: true,
            test_use_selected_key: true,
            status: None,
            job_tx,
            job_rx,
        }
    }
}

impl CleverGitApp {
    pub(crate) fn open_ssh_keys_modal(&mut self, ctx: &egui::Context) {
        self.modals.ssh_keys.open = true;
        self.modals.ssh_keys.status = None;
        self.modals.ssh_keys.loading = true;
        spawn_ssh_key_job(
            ctx,
            self.modals.ssh_keys.job_tx.clone(),
            SshKeyJobOp::ListKeys,
        );
    }

    pub(crate) fn render_ssh_keys_modal(&mut self, ctx: &egui::Context) {
        if !self.modals.ssh_keys.open {
            return;
        }
        let tr = self.config.i18n();
        let mut open = self.modals.ssh_keys.open;
        let mut close_clicked = false;
        let colors = dialog_frame_colors(&self.palette);

        show_detached_dialog(
            ctx,
            colors,
            DetachedDialogSpec {
                id: "cg_ssh_key_manager_modal",
                title: tr.ssh_mgr_title,
                default_size: [640.0, 490.0],
                min_size: [480.0, 340.0],
                embedded_max_size: Some([960.0, 580.0]),
                resizable: true,
                show_close_x: true,
            },
            &mut open,
            |vp_ctx, ui| {
                let body_max_h = (ui.available_height() - 42.0).max(160.0);
                egui::ScrollArea::vertical()
                    .id_salt("ssh_mgr_body_scroll")
                    .max_height(body_max_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        self.render_ssh_keys_list_section(ui, vp_ctx, tr);
                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(6.0);
                        self.render_ssh_key_gen_section(ui, vp_ctx, tr);
                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(6.0);
                        self.render_ssh_test_and_forge_links_section(ui, vp_ctx, tr);
                    });

                ui.add_space(6.0);
                ui.separator();
                ui.horizontal(|ui| {
                    let btn_font = egui::TextStyle::Button.resolve(ui.style());
                    let close_reserve = measure_text_width(ui, btn_font, tr.btn_close)
                        + ui.spacing().button_padding.x * 2.0
                        + 14.0;
                    let status_max = (ui.available_width() - close_reserve).max(0.0);
                    if let Some((is_err, ref msg)) = self.modals.ssh_keys.status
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
                            close_clicked = true;
                        }
                    });
                });
            },
        );

        if close_clicked || !open {
            self.modals.ssh_keys.open = false;
        }
    }

    fn render_ssh_keys_list_section(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let card_bg = to_color32(self.palette.bg_secondary);
        let border = panel_border_color(&self.palette);
        let muted = to_color32(self.palette.text_muted);
        let accent = to_color32(self.palette.accent);

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr.ssh_mgr_keys_list).strong().size(12.5));
            if ui
                .add_enabled(
                    !self.modals.ssh_keys.loading,
                    egui::Button::new(tr.clone_ssh_rescan_btn).small(),
                )
                .clicked()
            {
                self.modals.ssh_keys.loading = true;
                spawn_ssh_key_job(
                    ctx,
                    self.modals.ssh_keys.job_tx.clone(),
                    SshKeyJobOp::ListKeys,
                );
            }
            if self.modals.ssh_keys.loading {
                ui.spinner();
            }
        });
        ui.add_space(4.0);

        let keys = self.modals.ssh_keys.keys.clone();
        egui::Frame::NONE
            .fill(card_bg)
            .stroke(Stroke::new(1.0, border))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                if keys.is_empty() {
                    ui.label(RichText::new(tr.ssh_mgr_no_keys).size(12.0).color(muted));
                    return;
                }
                egui::ScrollArea::vertical()
                    .id_salt("ssh_keys_list_scroll")
                    .max_height(150.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for (idx, key) in keys.iter().enumerate() {
                            let is_sel = self.modals.ssh_keys.selected_key_idx == Some(idx);
                            ui.push_id(("ssh_key_row", idx, &key.name), |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .selectable_label(
                                            is_sel,
                                            RichText::new(&key.name).strong().color(if is_sel {
                                                accent
                                            } else {
                                                to_color32(self.palette.text_primary)
                                            }),
                                        )
                                        .clicked()
                                    {
                                        self.modals.ssh_keys.selected_key_idx = Some(idx);
                                    }
                                    ui.label(
                                        RichText::new(format!("[{}]", key.key_type))
                                            .monospace()
                                            .size(11.0)
                                            .color(accent),
                                    );
                                    if !key.fingerprint.is_empty() {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&key.fingerprint)
                                                    .monospace()
                                                    .size(10.5)
                                                    .color(muted),
                                            )
                                            .truncate(),
                                        );
                                    }
                                    if !key.comment.is_empty() {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&key.comment).size(11.0).color(muted),
                                            )
                                            .truncate(),
                                        );
                                    }
                                    if !key.public_key.is_empty()
                                        && ui.small_button(tr.ssh_mgr_copy_pub).clicked()
                                    {
                                        ctx.copy_text(key.public_key.clone());
                                        self.modals.ssh_keys.status =
                                            Some((false, tr.ssh_mgr_copied_toast.to_string()));
                                        self.modals.status_toast =
                                            tr.ssh_mgr_copied_toast.to_string();
                                        self.modals.toast_is_error = false;
                                    }
                                });
                            });
                        }
                    });
            });
    }

    fn render_ssh_key_gen_section(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        ui.label(RichText::new(tr.ssh_mgr_gen_title).strong().size(12.5));
        ui.add_space(4.0);
        egui::Grid::new("ssh_mgr_gen_grid")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label(tr.ssh_mgr_key_name);
                ui.add(
                    egui::TextEdit::singleline(&mut self.modals.ssh_keys.new_key_name)
                        .desired_width(240.0),
                );
                ui.end_row();

                ui.label(tr.ssh_mgr_key_comment);
                ui.add(
                    egui::TextEdit::singleline(&mut self.modals.ssh_keys.new_key_comment)
                        .desired_width(240.0),
                );
                ui.end_row();

                ui.label(tr.ssh_mgr_passphrase);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.modals.ssh_keys.new_key_passphrase)
                            .password(!self.modals.ssh_keys.show_passphrase)
                            .desired_width(180.0),
                    );
                    let toggle_lbl = if self.modals.ssh_keys.show_passphrase {
                        tr.clone_btn_hide
                    } else {
                        tr.clone_btn_show
                    };
                    if ui.small_button(toggle_lbl).clicked() {
                        self.modals.ssh_keys.show_passphrase =
                            !self.modals.ssh_keys.show_passphrase;
                    }
                });
                ui.end_row();
            });
        ui.add_space(6.0);
        let can_gen = !self.modals.ssh_keys.loading
            && !self.modals.ssh_keys.new_key_name.trim().is_empty();
        if ui
            .add_enabled(
                can_gen,
                egui::Button::new(
                    RichText::new(tr.ssh_mgr_gen_btn)
                        .strong()
                        .color(on_accent(&self.palette)),
                )
                .fill(to_color32(self.palette.accent)),
            )
            .clicked()
        {
            let name = self.modals.ssh_keys.new_key_name.trim().to_string();
            let comment = self.modals.ssh_keys.new_key_comment.trim().to_string();
            let passphrase = std::mem::take(&mut self.modals.ssh_keys.new_key_passphrase);
            self.modals.ssh_keys.loading = true;
            spawn_ssh_key_job(
                ctx,
                self.modals.ssh_keys.job_tx.clone(),
                SshKeyJobOp::GenerateEd25519 {
                    name,
                    comment,
                    passphrase,
                },
            );
        }
    }

    fn render_ssh_test_and_forge_links_section(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        ui.label(RichText::new(tr.ssh_mgr_test_title).strong().size(12.5));
        ui.add_space(4.0);
        let host_idx = self
            .modals
            .ssh_keys
            .test_host_idx
            .min(SUPPORTED_SSH_FORGE_HOSTS.len() - 1);
        let selected_host = SUPPORTED_SSH_FORGE_HOSTS[host_idx];

        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("ssh_mgr_host_combo")
                .selected_text(selected_host)
                .width(150.0)
                .show_ui(ui, |ui| {
                    for (idx, host) in SUPPORTED_SSH_FORGE_HOSTS.iter().enumerate() {
                        if ui
                            .selectable_label(self.modals.ssh_keys.test_host_idx == idx, *host)
                            .clicked()
                        {
                            self.modals.ssh_keys.test_host_idx = idx;
                        }
                    }
                });
            ui.add(
                egui::TextEdit::singleline(&mut self.modals.ssh_keys.test_custom_host)
                    .hint_text(selected_host)
                    .desired_width(170.0),
            );
            ui.checkbox(
                &mut self.modals.ssh_keys.test_accept_new_host_key,
                tr.clone_ssh_accept_new_chk,
            );
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let sel_key = self
                .modals
                .ssh_keys
                .selected_key_idx
                .and_then(|idx| self.modals.ssh_keys.keys.get(idx));
            if let Some(key) = sel_key {
                ui.checkbox(
                    &mut self.modals.ssh_keys.test_use_selected_key,
                    format!("{} ({})", tr.clone_ssh_key_label, key.name),
                );
            }
            if ui
                .add_enabled(
                    !self.modals.ssh_keys.loading,
                    egui::Button::new(tr.ssh_mgr_test_btn),
                )
                .clicked()
            {
                let host_or_url = if self.modals.ssh_keys.test_custom_host.trim().is_empty() {
                    selected_host.to_string()
                } else {
                    self.modals.ssh_keys.test_custom_host.trim().to_string()
                };
                let private_key = if self.modals.ssh_keys.test_use_selected_key {
                    self.modals
                        .ssh_keys
                        .selected_key_idx
                        .and_then(|idx| self.modals.ssh_keys.keys.get(idx))
                        .map(|k| k.private_path.clone())
                } else {
                    None
                };
                self.modals.ssh_keys.loading = true;
                spawn_ssh_key_job(
                    ctx,
                    self.modals.ssh_keys.job_tx.clone(),
                    SshKeyJobOp::TestConnection {
                        host_or_url,
                        private_key,
                        accept_new_host_key: self.modals.ssh_keys.test_accept_new_host_key,
                    },
                );
            }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for (label, url) in [
                ("GitHub SSH", "https://github.com/settings/keys"),
                ("GitLab SSH", "https://gitlab.com/-/user_settings/ssh_keys"),
                ("Bitbucket SSH", "https://bitbucket.org/account/settings/ssh-keys/"),
                ("Codeberg SSH", "https://codeberg.org/user/settings/keys"),
            ] {
                if ui.small_button(label).clicked()
                    && let Err(err) = HostingIntegration::open_url_in_browser(url)
                {
                    self.modals.ssh_keys.status = Some((true, err.to_string()));
                }
            }
        });
    }
}
