pub mod from_url;
pub mod providers_browser;

use crate::app::CleverGitApp;
use crate::icons::{paint_utility_icon, UtilityIconKind};
use crate::state::{CloneUrlAuthChoice, CloneWizardTab, PreferencePage};
use crate::theme::palette::{
    on_accent, panel_border_color, subtle_pill_bg, to_color32, transparent,
};
use cg_core::{HostingAccount, LanguagePreference};
use cg_git::{CloneAuth, CloneOptions};
use cg_providers::HostingIntegration;
use egui::{self, Align, CornerRadius, FontId, Layout, RichText, Stroke, Vec2};
use std::path::PathBuf;

type CloneJobTuple = (String, PathBuf, CloneAuth, CloneOptions);

impl CleverGitApp {
    pub(crate) fn extract_origin_host_url(url: &str) -> Option<String> {
        let trimmed = url.trim();
        let (scheme, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
            ("https://", r)
        } else if let Some(r) = trimmed.strip_prefix("http://") {
            ("http://", r)
        } else {
            return None;
        };
        let host_part = rest.split('/').next()?;
        let clean_host = host_part.rsplit_once('@').map(|(_, h)| h).unwrap_or(host_part);
        if clean_host.is_empty() {
            None
        } else {
            Some(format!("{scheme}{clean_host}"))
        }
    }

    pub(crate) fn render_clone_wizard_window(&mut self, ctx: &egui::Context) {
        if !self.clone_wizard.show_clone_wizard {
            return;
        }

        let tr = self.config.i18n();
        let title = format!("{} - CleverGit", tr.clone_window_title);
        let viewport_id = egui::ViewportId::from_hash_of("clevergit_clone_wizard_os_window");
        let builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([860.0, 560.0])
            .with_min_inner_size([680.0, 480.0]);

        ctx.show_viewport_immediate(viewport_id, builder, |ctx, _class| {
            if ctx.input(|i| i.viewport().close_requested()) {
                self.clone_wizard.show_clone_wizard = false;
            }

            let win_bg = to_color32(self.palette.bg_primary);
            let mut close_requested = false;
            let mut trigger_clone_jobs: Option<Vec<CloneJobTuple>> = None;

            self.render_clone_wizard_header(ctx);
            self.render_clone_wizard_footer(ctx, &mut close_requested, &mut trigger_clone_jobs);

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::NONE
                        .fill(win_bg)
                        .inner_margin(egui::Margin::symmetric(16, 12)),
                )
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("clone_wizard_central_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            match self.clone_wizard.clone_wizard_tab {
                                CloneWizardTab::FromUrl => {
                                    self.render_clone_from_url_tab(ui, ctx);
                                }
                                CloneWizardTab::BrowseProviders => {
                                    self.render_clone_browse_providers_tab(ui, ctx);
                                }
                            }
                            ui.add_space(10.0);
                            self.render_clone_destination_card(ui, ctx);
                        });
                });

            if close_requested {
                self.clone_wizard.show_clone_wizard = false;
            }
            if let Some(jobs) = trigger_clone_jobs {
                self.spawn_clone_repositories(ctx, jobs);
            }
        });
    }

    fn render_clone_wizard_header(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let header_bg = to_color32(self.palette.bg_secondary);
        let border_col = panel_border_color(&self.palette);
        let pill_bg = subtle_pill_bg(&self.palette);
        let accent_col = to_color32(self.palette.accent);
        let text_col = to_color32(self.palette.text_primary);
        let muted_col = to_color32(self.palette.text_muted);
        let on_acc = on_accent(&self.palette);

        egui::TopBottomPanel::top("clone_wizard_os_top_header")
            .frame(
                egui::Frame::NONE
                    .fill(header_bg)
                    .stroke(Stroke::new(1.0, border_col))
                    .inner_margin(egui::Margin::symmetric(16, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (icon_rect, _) =
                        ui.allocate_exact_size(Vec2::new(22.0, 22.0), egui::Sense::hover());
                    paint_utility_icon(
                        ui.painter(),
                        icon_rect.center(),
                        18.0,
                        UtilityIconKind::Download,
                        accent_col,
                        header_bg,
                    );
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(tr.clone_window_title)
                                .strong()
                                .size(15.5)
                                .color(text_col),
                        );
                        ui.label(
                            RichText::new(tr.clone_header_subtitle)
                                .size(11.5)
                                .color(muted_col),
                        );
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(tr.clone_btn_manage_providers)
                                        .strong()
                                        .size(11.5),
                                )
                                .min_size(Vec2::new(132.0, 26.0)),
                            )
                            .clicked()
                        {
                            self.clone_wizard.show_clone_wizard = false;
                            self.modals.show_settings_modal = true;
                            self.modals.selected_pref_page = PreferencePage::HostingProviders;
                        }
                    });
                });

                ui.add_space(8.0);
                egui::Frame::NONE
                    .fill(pill_bg)
                    .stroke(Stroke::new(1.0, border_col))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(5, 4))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.columns(2, |cols| {
                            let tab1_sel =
                                self.clone_wizard.clone_wizard_tab == CloneWizardTab::FromUrl;
                            cols[0].vertical_centered_justified(|ui| {
                                let btn = egui::Button::new(
                                    RichText::new(tr.clone_tab_from_url)
                                        .strong()
                                        .size(12.5)
                                        .color(if tab1_sel { on_acc } else { text_col }),
                                )
                                .fill(if tab1_sel {
                                    accent_col
                                } else {
                                    transparent()
                                })
                                .stroke(if tab1_sel {
                                    Stroke::new(1.0, accent_col)
                                } else {
                                    Stroke::NONE
                                })
                                .corner_radius(CornerRadius::same(6))
                                .min_size(Vec2::new(0.0, 28.0));
                                if ui.add(btn).clicked() {
                                    self.clone_wizard.clone_wizard_tab = CloneWizardTab::FromUrl;
                                }
                            });

                            let acct_count = self.config.hosting_accounts.len();
                            let tab2_sel = self.clone_wizard.clone_wizard_tab
                                == CloneWizardTab::BrowseProviders;
                            cols[1].vertical_centered_justified(|ui| {
                                let btn = egui::Button::new(
                                    RichText::new(format!(
                                        "{} ({acct_count})",
                                        tr.clone_tab_browse_providers
                                    ))
                                    .strong()
                                    .size(12.5)
                                    .color(if tab2_sel { on_acc } else { text_col }),
                                )
                                .fill(if tab2_sel {
                                    accent_col
                                } else {
                                    transparent()
                                })
                                .stroke(if tab2_sel {
                                    Stroke::new(1.0, accent_col)
                                } else {
                                    Stroke::NONE
                                })
                                .corner_radius(CornerRadius::same(6))
                                .min_size(Vec2::new(0.0, 28.0));
                                if ui.add(btn).clicked() {
                                    self.clone_wizard.clone_wizard_tab =
                                        CloneWizardTab::BrowseProviders;
                                    if self.clone_wizard.clone_provider_repos.is_empty()
                                        && !self.config.hosting_accounts.is_empty()
                                    {
                                        self.spawn_clone_fetch_repos(ctx);
                                    }
                                }
                            });
                        });
                    });
            });
    }

    fn render_clone_wizard_footer(
        &mut self,
        ctx: &egui::Context,
        close_requested: &mut bool,
        trigger_clone_jobs: &mut Option<Vec<CloneJobTuple>>,
    ) {
        let tr = self.config.i18n();
        let footer_bg = to_color32(self.palette.bg_secondary);
        let border_col = panel_border_color(&self.palette);
        let muted_col = to_color32(self.palette.text_muted);

        egui::TopBottomPanel::bottom("clone_wizard_os_bottom_footer")
            .frame(
                egui::Frame::NONE
                    .fill(footer_bg)
                    .stroke(Stroke::new(1.0, border_col))
                    .inner_margin(egui::Margin::symmetric(16, 10)),
            )
            .show(ctx, |ui| {
                self.render_clone_status_banner(ui);
                ui.horizontal(|ui| {
                    self.render_clone_keyring_badge(ui, footer_bg);
                    let active_lang = self.config.language.resolve();
                    ui.menu_button(
                        RichText::new(active_lang.native_name())
                            .size(11.5)
                            .color(muted_col),
                        |ui| {
                            ui.label(RichText::new(tr.prefs_language_label).strong().size(11.5));
                            ui.separator();
                            for &lang_pref in LanguagePreference::all() {
                                if ui
                                    .selectable_label(
                                        self.config.language == lang_pref,
                                        lang_pref.label(),
                                    )
                                    .clicked()
                                {
                                    self.config.language = lang_pref;
                                    self.mark_config_dirty(ctx);
                                    ui.close_menu();
                                }
                            }
                        },
                    );
                    self.render_clone_footer_cta(ui, close_requested, trigger_clone_jobs);
                });
            });
    }

    fn render_clone_status_banner(&self, ui: &mut egui::Ui) {
        let accent_col = to_color32(self.palette.accent);
        let ok_col = to_color32(self.palette.wt_index_unmodified);
        let del_col = to_color32(self.palette.diff_del_fg);
        let busy = self.jobs.is_clone_busy() || self.jobs.is_hosting_busy();
        if !busy && self.clone_wizard.clone_status_msg.is_empty() {
            return;
        }
        let msg = &self.clone_wizard.clone_status_msg;
        let is_err = self.clone_wizard.clone_status_is_error == Some(true);
        let is_ok = self.clone_wizard.clone_status_is_error == Some(false);
        let status_col = if is_err {
            del_col
        } else if is_ok {
            ok_col
        } else {
            accent_col
        };
        egui::Frame::NONE
            .fill(status_col.gamma_multiply(0.10))
            .stroke(Stroke::new(1.0, status_col.gamma_multiply(0.45)))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    if busy {
                        ui.spinner();
                    }
                    if !msg.is_empty() {
                        ui.label(
                            RichText::new(msg)
                                .strong()
                                .size(11.5)
                                .color(status_col),
                        );
                    }
                });
            });
        ui.add_space(8.0);
    }

    fn render_clone_keyring_badge(&self, ui: &mut egui::Ui, footer_bg: egui::Color32) {
        let tr = self.config.i18n();
        let ok_col = to_color32(self.palette.wt_index_unmodified);
        let has_keyring_auth = match self.clone_wizard.clone_wizard_tab {
            CloneWizardTab::BrowseProviders => !self.config.hosting_accounts.is_empty(),
            CloneWizardTab::FromUrl => {
                let u = self.clone_wizard.clone_url_input.trim();
                !u.is_empty()
                    && HostingIntegration::find_matching_account(u, &self.config.hosting_accounts)
                        .is_some()
            }
        };
        if !has_keyring_auth {
            return;
        }
        egui::Frame::NONE
            .fill(ok_col.gamma_multiply(0.14))
            .stroke(Stroke::new(1.0, ok_col.gamma_multiply(0.45)))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(egui::Margin::symmetric(8, 3))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (ir, _) =
                        ui.allocate_exact_size(Vec2::new(12.0, 12.0), egui::Sense::hover());
                    paint_utility_icon(
                        ui.painter(),
                        ir.center(),
                        12.0,
                        UtilityIconKind::Check,
                        ok_col,
                        footer_bg,
                    );
                    ui.label(
                        RichText::new(tr.clone_keyring_authenticated)
                            .size(11.0)
                            .strong()
                            .color(ok_col),
                    );
                });
            });
    }

    fn render_clone_footer_cta(
        &mut self,
        ui: &mut egui::Ui,
        close_requested: &mut bool,
        trigger_clone_jobs: &mut Option<Vec<CloneJobTuple>>,
    ) {
        let tr = self.config.i18n();
        let accent_col = to_color32(self.palette.accent);
        let muted_col = to_color32(self.palette.text_muted);
        let on_acc = on_accent(&self.palette);

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add(
                    egui::Button::new(RichText::new(tr.clone_btn_cancel).size(12.5))
                        .corner_radius(CornerRadius::same(6))
                        .min_size(Vec2::new(96.0, 30.0)),
                )
                .clicked()
            {
                *close_requested = true;
            }
            ui.add_space(6.0);
            match self.clone_wizard.clone_wizard_tab {
                CloneWizardTab::FromUrl => {
                    let url_raw = self.clone_wizard.clone_url_input.trim().to_string();
                    let can_clone = !self.jobs.is_clone_busy()
                        && !url_raw.is_empty()
                        && !self.clone_wizard.clone_parent_dir.trim().is_empty();
                    let mut cta_btn = egui::Button::new(
                        RichText::new(tr.clone_btn_clone_repo)
                            .strong()
                            .size(13.0)
                            .color(if can_clone { on_acc } else { muted_col }),
                    )
                    .corner_radius(CornerRadius::same(6))
                    .min_size(Vec2::new(160.0, 30.0));
                    if can_clone {
                        cta_btn = cta_btn
                            .fill(accent_col)
                            .stroke(Stroke::new(1.0, accent_col));
                    }
                    if ui.add_enabled(can_clone, cta_btn).clicked() {
                        *trigger_clone_jobs = Some(self.build_clone_from_url_jobs(url_raw));
                    }
                }
                CloneWizardTab::BrowseProviders => {
                    let sel_count = self.clone_wizard.clone_provider_selected_repos.len();
                    let can_clone = !self.jobs.is_clone_busy()
                        && sel_count > 0
                        && !self.clone_wizard.clone_parent_dir.trim().is_empty();
                    let btn_lbl = if sel_count <= 1 {
                        tr.clone_btn_clone_selected.to_string()
                    } else {
                        format!("{} ({sel_count})", tr.clone_btn_clone_selected)
                    };
                    let mut cta_btn = egui::Button::new(
                        RichText::new(btn_lbl)
                            .strong()
                            .size(13.0)
                            .color(if can_clone { on_acc } else { muted_col }),
                    )
                    .corner_radius(CornerRadius::same(6))
                    .min_size(Vec2::new(190.0, 30.0));
                    if can_clone {
                        cta_btn = cta_btn
                            .fill(accent_col)
                            .stroke(Stroke::new(1.0, accent_col));
                    }
                    if ui.add_enabled(can_clone, cta_btn).clicked() {
                        *trigger_clone_jobs = Some(self.build_clone_provider_jobs(sel_count));
                    }
                }
            }
        });
    }

    fn build_clone_from_url_jobs(&mut self, url_raw: String) -> Vec<CloneJobTuple> {
        let folder = if self.clone_wizard.clone_folder_name.trim().is_empty() {
            HostingIntegration::extract_repo_name_from_url(&url_raw)
        } else {
            self.clone_wizard.clone_folder_name.trim().to_string()
        };
        let dest = PathBuf::from(self.clone_wizard.clone_parent_dir.trim()).join(folder);
        let mut final_url = url_raw;
        let auth = if HostingIntegration::is_ssh_url(&final_url)
            || self.clone_wizard.clone_url_auth_choice == CloneUrlAuthChoice::Ssh
        {
            if !HostingIntegration::is_ssh_url(&final_url) {
                final_url = HostingIntegration::convert_url_https_ssh(&final_url, true);
            }
            CloneAuth::Ssh {
                private_key_path: self.clone_wizard.clone_ssh_selected_key.clone(),
                accept_new_host_key: self.clone_wizard.clone_ssh_accept_new_host_key,
            }
        } else if self.clone_wizard.clone_url_auth_choice == CloneUrlAuthChoice::UsernamePassword {
            self.maybe_save_basic_auth_account(&final_url);
            CloneAuth::UsernamePassword {
                username: self.clone_wizard.clone_basic_username.trim().to_string(),
                password: self.clone_wizard.clone_basic_password.trim().to_string(),
            }
        } else if self.clone_wizard.clone_url_auth_choice == CloneUrlAuthChoice::AutoStoredOrOAuth
        {
            if let Some((_, acct)) = HostingIntegration::find_matching_account(
                &final_url,
                &self.config.hosting_accounts,
            ) {
                CloneAuth::StoredToken {
                    kind: acct.effective_kind(),
                    username: acct.username.clone(),
                    token: acct.token.clone(),
                }
            } else {
                CloneAuth::Anonymous
            }
        } else {
            CloneAuth::Anonymous
        };
        vec![(final_url, dest, auth, self.current_clone_options())]
    }

    fn maybe_save_basic_auth_account(&mut self, final_url: &str) {
        if !self.clone_wizard.clone_basic_save_account
            || self.clone_wizard.clone_basic_password.trim().is_empty()
        {
            return;
        }
        let kind = HostingIntegration::detect_from_remote_url(final_url).0;
        let host_url = Self::extract_origin_host_url(final_url)
            .unwrap_or_else(|| kind.default_host_url().to_string());
        let new_acct = HostingAccount {
            kind,
            provider_name: kind.label().to_string(),
            host_url: host_url.clone(),
            username: self.clone_wizard.clone_basic_username.trim().to_string(),
            token: self.clone_wizard.clone_basic_password.trim().to_string(),
            verified: true,
            last_status: self.config.i18n().clone_window_title.to_string(),
            use_for_git_https: true,
            ..Default::default()
        };
        if let Some(pos) = self
            .config
            .hosting_accounts
            .iter()
            .position(|a| a.host_url == host_url)
        {
            self.config.hosting_accounts[pos] = new_acct;
        } else {
            self.config.hosting_accounts.push(new_acct);
        }
        self.save_config_async();
    }

    fn build_clone_provider_jobs(&self, sel_count: usize) -> Vec<CloneJobTuple> {
        let acct_opt = self
            .config
            .hosting_accounts
            .get(self.clone_wizard.clone_provider_account_idx)
            .cloned();
        let opts = self.current_clone_options();
        let mut jobs = Vec::new();
        for repo in &self.clone_wizard.clone_provider_repos {
            if !self
                .clone_wizard
                .clone_provider_selected_repos
                .contains(&repo.full_name)
            {
                continue;
            }
            let folder_name =
                if sel_count == 1 && !self.clone_wizard.clone_folder_name.trim().is_empty() {
                    self.clone_wizard.clone_folder_name.trim().to_string()
                } else {
                    repo.name.clone()
                };
            let dest = PathBuf::from(self.clone_wizard.clone_parent_dir.trim()).join(folder_name);
            let (url, auth) = if self.clone_wizard.clone_provider_use_ssh {
                let ssh_u = if !repo.clone_url_ssh.is_empty() {
                    repo.clone_url_ssh.clone()
                } else {
                    HostingIntegration::convert_url_https_ssh(&repo.clone_url_https, true)
                };
                (
                    ssh_u,
                    CloneAuth::Ssh {
                        private_key_path: self.clone_wizard.clone_ssh_selected_key.clone(),
                        accept_new_host_key: self.clone_wizard.clone_ssh_accept_new_host_key,
                    },
                )
            } else if let Some(ref acct) = acct_opt {
                (
                    repo.clone_url_https.clone(),
                    CloneAuth::StoredToken {
                        kind: acct.effective_kind(),
                        username: acct.username.clone(),
                        token: acct.token.clone(),
                    },
                )
            } else {
                (repo.clone_url_https.clone(), CloneAuth::Anonymous)
            };
            jobs.push((url, dest, auth, opts.clone()));
        }
        jobs
    }

    fn current_clone_options(&self) -> CloneOptions {
        CloneOptions {
            recurse_submodules: self.clone_wizard.clone_recurse_submodules,
            branch: if self.clone_wizard.clone_branch.trim().is_empty() {
                None
            } else {
                Some(self.clone_wizard.clone_branch.trim().to_string())
            },
            shallow_depth: if self.clone_wizard.clone_shallow {
                Some(self.clone_wizard.clone_shallow_depth)
            } else {
                None
            },
        }
    }

    fn render_clone_destination_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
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
                });
            });
    }
}
