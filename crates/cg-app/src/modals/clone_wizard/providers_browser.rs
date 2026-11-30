use crate::app::CleverGitApp;
use crate::icons::{paint_hosting_provider_icon, paint_utility_icon, UtilityIconKind};
use crate::state::caches::stable_hash;
use crate::state::{CloneRepoVisibilityFilter, CloneWizardTab};
use crate::theme::palette::{on_accent, panel_border_color, subtle_pill_bg, to_color32};
use cg_core::HostingProviderKind;
use egui::{self, Align, CornerRadius, Layout, RichText, Stroke, Vec2};
use egui_extras::{Column, TableBuilder};

enum CloneRepoRowAction {
    Select(String, String),
    Deselect(String),
    UseUrl { url: String, name: String },
}

impl CleverGitApp {
    pub(crate) fn render_clone_browse_providers_tab(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
    ) {
        self.render_clone_providers_account_card(ui, ctx);
        ui.add_space(10.0);
        self.render_clone_providers_repo_table(ui, ctx);
    }

    fn render_clone_providers_account_card(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
    ) {
        let tr = self.config.i18n();
        let card_bg = to_color32(self.palette.bg_secondary);
        let border_col = panel_border_color(&self.palette);
        let warn_col = to_color32(self.palette.wt_index_modified);
        let muted_col = to_color32(self.palette.text_muted);

        egui::Frame::NONE
            .fill(card_bg)
            .stroke(Stroke::new(1.0, border_col))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.vertical(|ui| {
                    if self.config.hosting_accounts.is_empty() {
                        ui.label(
                            RichText::new(tr.clone_no_providers_title)
                                .strong()
                                .size(13.0)
                                .color(warn_col),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(tr.clone_no_providers_desc)
                                .size(12.0)
                                .color(muted_col),
                        );
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            for &kind in &[
                                HostingProviderKind::GitHub,
                                HostingProviderKind::GitLab,
                                HostingProviderKind::Bitbucket,
                                HostingProviderKind::Codeberg,
                                HostingProviderKind::GiteaForgejo,
                            ] {
                                if ui
                                    .add_enabled(
                                        !self.jobs.is_hosting_busy(),
                                        egui::Button::new(RichText::new(kind.label()).strong())
                                            .corner_radius(CornerRadius::same(6))
                                            .min_size(Vec2::new(104.0, 28.0)),
                                    )
                                    .clicked()
                                {
                                    let h = kind.default_host_url().to_string();
                                    self.hosting_ui.hosting_wizard_kind = kind;
                                    self.hosting_ui.hosting_wizard_host_url = h.clone();
                                    self.spawn_hosting_oauth_flow(ctx, kind, h);
                                }
                            }
                        });
                        return;
                    }

                    if self.clone_wizard.clone_provider_account_idx
                        >= self.config.hosting_accounts.len()
                    {
                        self.clone_wizard.clone_provider_account_idx = 0;
                    }
                    self.render_clone_account_pills_row(ui, ctx);
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(6.0);
                    self.render_clone_providers_filter_row(ui, ctx);
                });
            });
    }

    fn render_clone_account_pills_row(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let border_col = panel_border_color(&self.palette);
        let accent_col = to_color32(self.palette.accent);
        let pill_bg = subtle_pill_bg(&self.palette);
        let text_col = to_color32(self.palette.text_primary);
        let on_acc = on_accent(&self.palette);

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr.clone_provider_label).strong().size(12.5));
            let mut switched = false;
            for (idx, acct) in self.config.hosting_accounts.iter().enumerate() {
                let kind = acct.effective_kind();
                let is_sel = self.clone_wizard.clone_provider_account_idx == idx;
                let lbl = if acct.username.is_empty() {
                    format!("{} ({})", kind.label(), acct.host_url)
                } else {
                    format!("{} (@{})", kind.label(), acct.username)
                };
                let (icon_r, _) =
                    ui.allocate_exact_size(Vec2::new(16.0, 16.0), egui::Sense::hover());
                paint_hosting_provider_icon(ui.painter(), icon_r.center(), kind, &self.palette);
                let pill = egui::Button::new(
                    RichText::new(lbl)
                        .strong()
                        .size(12.0)
                        .color(if is_sel { on_acc } else { text_col }),
                )
                .fill(if is_sel { accent_col } else { pill_bg })
                .stroke(Stroke::new(1.0, if is_sel { accent_col } else { border_col }))
                .corner_radius(CornerRadius::same(6));
                if ui.add(pill).clicked() && !is_sel {
                    self.clone_wizard.clone_provider_account_idx = idx;
                    switched = true;
                }
            }
            if switched {
                self.clone_wizard.clone_provider_selected_repos.clear();
                self.spawn_clone_fetch_repos(ctx);
            }

            let hosting_busy = self.jobs.is_hosting_busy();
            let selected_idx = self.clone_wizard.clone_provider_account_idx;
            let selected_needs_relogin = self
                .config
                .hosting_accounts
                .get(selected_idx)
                .is_some_and(|a| {
                    a.effective_kind().supports_oauth_sso()
                        && (!a.verified
                            || a.token.trim().is_empty()
                            || self.clone_wizard.clone_status_is_error == Some(true))
                });
            let warn_col = to_color32(self.palette.wt_index_modified);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if hosting_busy {
                    if ui.small_button(tr.clone_btn_cancel).clicked() {
                        self.cancel_hosting_job();
                    }
                    ui.spinner();
                }
                if ui
                    .add_enabled(
                        !hosting_busy,
                        egui::Button::new(tr.clone_btn_refresh_repos)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    self.spawn_clone_fetch_repos(ctx);
                }
                if selected_needs_relogin
                    && ui
                        .add_enabled(
                            !hosting_busy,
                            egui::Button::new(
                                RichText::new(tr.hosting_btn_relogin_oauth)
                                    .strong()
                                    .color(warn_col),
                            )
                            .corner_radius(CornerRadius::same(6)),
                        )
                        .clicked()
                {
                    self.spawn_hosting_oauth_relogin(ctx, selected_idx);
                }
                ui.menu_button(tr.clone_btn_connect_oauth, |ui| {
                    for &kind in &[
                        HostingProviderKind::GitHub,
                        HostingProviderKind::GitLab,
                        HostingProviderKind::Bitbucket,
                        HostingProviderKind::Codeberg,
                        HostingProviderKind::GiteaForgejo,
                    ] {
                        if ui.button(kind.label()).clicked() {
                            ui.close_menu();
                            let h = kind.default_host_url().to_string();
                            self.hosting_ui.hosting_wizard_kind = kind;
                            self.hosting_ui.hosting_wizard_host_url = h.clone();
                            self.spawn_hosting_oauth_flow(ctx, kind, h);
                        }
                    }
                });
            });
        });
    }

    fn render_clone_providers_filter_row(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.config.i18n();
        ui.horizontal_wrapped(|ui| {
            let search_resp = ui.add(
                egui::TextEdit::singleline(&mut self.clone_wizard.clone_provider_search)
                    .hint_text(tr.clone_search_hint)
                    .desired_width(210.0)
                    .margin(egui::Margin::symmetric(8, 5)),
            );
            let enter_hit = search_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if enter_hit
                || ui
                    .add_enabled(
                        !self.jobs.is_hosting_busy(),
                        egui::Button::new(RichText::new(tr.clone_btn_search_server).strong())
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
            {
                self.spawn_clone_search_repos(ctx);
            }
            ui.separator();
            for (vis, lbl) in [
                (CloneRepoVisibilityFilter::All, tr.clone_vis_all),
                (CloneRepoVisibilityFilter::PrivateOnly, tr.clone_vis_private),
                (CloneRepoVisibilityFilter::PublicOnly, tr.clone_vis_public),
            ] {
                if ui
                    .selectable_label(self.clone_wizard.clone_provider_vis_filter == vis, lbl)
                    .clicked()
                {
                    self.clone_wizard.clone_provider_vis_filter = vis;
                }
            }
            ui.separator();
            ui.label(RichText::new(tr.clone_protocol_label).size(12.0));
            if ui
                .selectable_label(
                    !self.clone_wizard.clone_provider_use_ssh,
                    tr.clone_proto_https,
                )
                .clicked()
            {
                self.clone_wizard.clone_provider_use_ssh = false;
            }
            if ui
                .selectable_label(self.clone_wizard.clone_provider_use_ssh, tr.clone_proto_ssh)
                .clicked()
            {
                self.clone_wizard.clone_provider_use_ssh = true;
            }
        });

        if self.clone_wizard.clone_provider_use_ssh {
            ui.add_space(8.0);
            let host_target = self
                .config
                .hosting_accounts
                .get(self.clone_wizard.clone_provider_account_idx)
                .map(|a| a.host_url.clone())
                .unwrap_or_default();
            self.render_clone_ssh_panel(ui, ctx, &host_target);
        }
    }

    fn render_clone_providers_repo_table(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let card_bg = to_color32(self.palette.bg_secondary);
        let border_col = panel_border_color(&self.palette);
        let accent_col = to_color32(self.palette.accent);
        let ok_col = to_color32(self.palette.wt_index_unmodified);
        let warn_col = to_color32(self.palette.wt_index_modified);
        let muted_col = to_color32(self.palette.text_muted);
        let on_acc = on_accent(&self.palette);

        let vis_tag = match self.clone_wizard.clone_provider_vis_filter {
            CloneRepoVisibilityFilter::All => 0,
            CloneRepoVisibilityFilter::PrivateOnly => 1,
            CloneRepoVisibilityFilter::PublicOnly => 2,
        };
        let search_q = self.clone_wizard.clone_provider_search.trim().to_lowercase();
        let repos_len = self.clone_wizard.clone_provider_repos.len();
        let repos_gen = (repos_len as u64)
            ^ stable_hash(
                &self
                    .clone_wizard
                    .clone_provider_repos
                    .first()
                    .map(|r| r.full_name.as_str())
                    .unwrap_or(""),
            );
        self.caches.clone_repo_filter.ensure_updated(
            &self.clone_wizard.clone_provider_repos,
            &search_q,
            vis_tag,
            repos_gen,
        );
        let filtered_count = self.caches.clone_repo_filter.filtered_indices.len();

        egui::Frame::NONE
            .fill(card_bg)
            .stroke(Stroke::new(1.0, border_col))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} ({filtered_count}/{repos_len})",
                            tr.clone_repos_available
                        ))
                        .strong()
                        .size(12.5),
                    );
                    if !self.clone_wizard.clone_provider_selected_repos.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "• {} {}",
                                self.clone_wizard.clone_provider_selected_repos.len(),
                                tr.clone_repos_selected
                            ))
                            .strong()
                            .size(12.0)
                            .color(accent_col),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !self.clone_wizard.clone_provider_selected_repos.is_empty()
                            && ui.small_button(tr.clone_btn_deselect_all).clicked()
                        {
                            self.clone_wizard.clone_provider_selected_repos.clear();
                        }
                    });
                });
                ui.add_space(6.0);

                if filtered_count == 0 {
                    self.render_clone_repos_empty_state(
                        ui, ctx, on_acc, accent_col, warn_col, muted_col,
                    );
                    return;
                }

                let row_action = self.render_clone_repo_table_body(
                    ui,
                    filtered_count,
                    card_bg,
                    accent_col,
                    ok_col,
                    warn_col,
                    muted_col,
                );
                if let Some(action) = row_action {
                    self.apply_clone_repo_row_action(action);
                }
            });
    }

    #[allow(clippy::too_many_arguments)]
    fn render_clone_repo_table_body(
        &self,
        ui: &mut egui::Ui,
        filtered_count: usize,
        card_bg: egui::Color32,
        accent_col: egui::Color32,
        ok_col: egui::Color32,
        warn_col: egui::Color32,
        muted_col: egui::Color32,
    ) -> Option<CloneRepoRowAction> {
        let tr = self.config.i18n();
        let repos = &self.clone_wizard.clone_provider_repos;
        let filtered_indices = &self.caches.clone_repo_filter.filtered_indices;
        let selected = &self.clone_wizard.clone_provider_selected_repos;
        let use_ssh = self.clone_wizard.clone_provider_use_ssh;
        let mut row_action: Option<CloneRepoRowAction> = None;

        TableBuilder::new(ui)
            .id_salt("clone_provider_repos_table")
            .striped(true)
            .max_scroll_height(200.0)
            .column(Column::exact(28.0))
            .column(Column::remainder().at_least(220.0))
            .column(Column::initial(110.0).at_least(80.0))
            .column(Column::initial(78.0).at_least(64.0))
            .column(Column::exact(84.0))
            .header(24.0, |mut header| {
                for title in ["", tr.dock_repositories, tr.tree_local_branches, tr.col_state, tr.clone_btn_clone_repo] {
                    header.col(|ui| {
                        ui.label(RichText::new(title).strong().size(11.0).color(muted_col));
                    });
                }
            })
            .body(|body| {
                body.rows(38.0, filtered_count, |mut row| {
                    let repo = &repos[filtered_indices[row.index()]];
                    let mut is_sel = selected.contains(&repo.full_name);

                    row.col(|ui| {
                        if ui.checkbox(&mut is_sel, "").changed() {
                            row_action = Some(if is_sel {
                                CloneRepoRowAction::Select(
                                    repo.full_name.clone(),
                                    repo.name.clone(),
                                )
                            } else {
                                CloneRepoRowAction::Deselect(repo.full_name.clone())
                            });
                        }
                    });
                    row.col(|ui| {
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                if ui
                                    .selectable_label(
                                        is_sel,
                                        RichText::new(&repo.full_name).strong().size(12.5),
                                    )
                                    .clicked()
                                {
                                    row_action = Some(if is_sel {
                                        CloneRepoRowAction::Deselect(repo.full_name.clone())
                                    } else {
                                        CloneRepoRowAction::Select(
                                            repo.full_name.clone(),
                                            repo.name.clone(),
                                        )
                                    });
                                }
                                if !repo.language.is_empty() {
                                    ui.label(
                                        RichText::new(format!("[{}]", repo.language))
                                            .monospace()
                                            .size(10.5)
                                            .color(accent_col),
                                    );
                                }
                            });
                            if !repo.description.is_empty() {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&repo.description)
                                            .size(11.0)
                                            .color(muted_col),
                                    )
                                    .truncate(),
                                );
                            }
                        });
                    });
                    row.col(|ui| {
                        if !repo.default_branch.is_empty() {
                            ui.horizontal(|ui| {
                                let (br_r, _) = ui.allocate_exact_size(
                                    Vec2::new(12.0, 12.0),
                                    egui::Sense::hover(),
                                );
                                paint_utility_icon(
                                    ui.painter(),
                                    br_r.center(),
                                    11.0,
                                    UtilityIconKind::Branch,
                                    muted_col,
                                    card_bg,
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&repo.default_branch)
                                            .size(11.0)
                                            .color(muted_col),
                                    )
                                    .truncate(),
                                );
                            });
                        }
                    });
                    row.col(|ui| {
                        let (lbl, col) = if repo.private {
                            (tr.clone_badge_private, warn_col)
                        } else {
                            (tr.clone_badge_public, ok_col)
                        };
                        ui.label(RichText::new(lbl).size(11.0).color(col));
                    });
                    row.col(|ui| {
                        if ui.small_button(tr.clone_btn_use_url).clicked() {
                            let chosen_url = if use_ssh && !repo.clone_url_ssh.is_empty() {
                                repo.clone_url_ssh.clone()
                            } else {
                                repo.clone_url_https.clone()
                            };
                            row_action = Some(CloneRepoRowAction::UseUrl {
                                url: chosen_url,
                                name: repo.name.clone(),
                            });
                        }
                    });
                });
            });
        row_action
    }

    fn apply_clone_repo_row_action(&mut self, action: CloneRepoRowAction) {
        match action {
            CloneRepoRowAction::Select(full_name, name) => {
                self.clone_wizard
                    .clone_provider_selected_repos
                    .insert(full_name);
                if self.clone_wizard.clone_provider_selected_repos.len() == 1
                    && !self.clone_wizard.clone_folder_custom_edited
                {
                    self.clone_wizard.clone_folder_name = name;
                }
            }
            CloneRepoRowAction::Deselect(full_name) => {
                self.clone_wizard
                    .clone_provider_selected_repos
                    .remove(&full_name);
            }
            CloneRepoRowAction::UseUrl { url, name } => {
                self.clone_wizard.clone_url_input = url;
                self.clone_wizard.clone_folder_name = name;
                self.clone_wizard.clone_wizard_tab = CloneWizardTab::FromUrl;
            }
        }
    }

    fn render_clone_repos_empty_state(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        on_acc: egui::Color32,
        accent_col: egui::Color32,
        warn_col: egui::Color32,
        muted_col: egui::Color32,
    ) {
        let tr = self.config.i18n();
        let selected_idx = self.clone_wizard.clone_provider_account_idx;
        let current_acct = self.config.hosting_accounts.get(selected_idx).cloned();
        let needs_reauth = current_acct.as_ref().is_some_and(|a| {
            a.effective_kind().supports_oauth_sso()
                && (a.token.trim().is_empty()
                    || !a.verified
                    || self.clone_wizard.clone_status_is_error == Some(true))
        });

        ui.vertical_centered(|ui| {
            ui.add_space(16.0);
            if needs_reauth {
                if let Some(acct) = current_acct {
                    let kind = acct.effective_kind();
                    ui.label(
                        RichText::new(tr.clone_err_401_msg)
                            .strong()
                            .color(warn_col),
                    );
                    ui.add_space(6.0);
                    if ui
                        .add_enabled(
                            !self.jobs.is_hosting_busy(),
                            egui::Button::new(
                                RichText::new(format!(
                                    "{} - {}",
                                    tr.hosting_btn_relogin_oauth,
                                    kind.label()
                                ))
                                .strong()
                                .color(on_acc),
                            )
                            .fill(accent_col)
                            .corner_radius(CornerRadius::same(6))
                            .min_size(Vec2::new(220.0, 30.0)),
                        )
                        .clicked()
                    {
                        self.hosting_ui.hosting_wizard_kind = kind;
                        self.hosting_ui.hosting_wizard_host_url = acct.host_url.clone();
                        self.spawn_hosting_oauth_relogin(ctx, selected_idx);
                    }
                }
            } else if self.clone_wizard.clone_provider_repos.is_empty() {
                ui.label(RichText::new(tr.clone_no_personal_repos).color(muted_col));
                ui.add_space(8.0);
                if let Some(acct) = current_acct {
                    let kind = acct.effective_kind();
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(format!(
                                    "{} ({})",
                                    tr.clone_btn_explore_public,
                                    kind.label()
                                ))
                                .strong(),
                            )
                            .corner_radius(CornerRadius::same(6))
                            .min_size(Vec2::new(210.0, 28.0)),
                        )
                        .clicked()
                    {
                        self.spawn_clone_search_repos(ctx);
                    }
                }
            } else {
                ui.label(RichText::new(tr.clone_no_filter_matches).color(muted_col));
            }
            ui.add_space(16.0);
        });
    }
}
