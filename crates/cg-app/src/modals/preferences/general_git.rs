use crate::app::CleverGitApp;
use crate::icons::{paint_utility_icon, UtilityIconKind};
use crate::state::{DiffViewStyle, PreferencePage};
use crate::theme::palette::to_color32;
use cg_core::{AppLanguage, LanguagePreference, ThemePalette, WindowPerspective};
use cg_diff::ConflictSolverLayout;
use egui::{self, Align, Layout, RichText, Vec2};
use std::path::PathBuf;

impl CleverGitApp {
    pub(crate) fn render_pref_appearance_language(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
    ) {
        let tr = self.config.i18n();
        let muted_col = to_color32(self.palette.text_muted);
        let accent_col = to_color32(self.palette.accent);

        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(RichText::new(tr.prefs_language_label).strong().size(13.5));
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(format!(
                            "{} (OS: {})",
                            tr.prefs_language_desc,
                            AppLanguage::detect_system().native_name()
                        ))
                        .size(11.5)
                        .color(muted_col),
                    );
                    ui.add_space(8.0);
                    for &pref in LanguagePreference::all() {
                        let lbl = crate::shell::activity_rail::localized_language_pref_label(pref, tr);
                        if ui
                            .radio_value(&mut self.config.language, pref, lbl)
                            .changed()
                        {
                            self.parity.refresh_spell_checker(
                                &self.config.spell_check,
                                self.config.language.resolve(),
                            );
                            self.save_config_async();
                        }
                        ui.add_space(2.0);
                    }
                });
            });

        ui.add_space(12.0);
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(RichText::new(tr.prefs_theme_label).strong().size(13.5));
                    ui.add_space(6.0);
                    if ui
                        .checkbox(
                            &mut self.config.dark_mode,
                            format!("{} / {}", tr.btn_theme_dark, tr.btn_theme_light),
                        )
                        .changed()
                    {
                        self.palette = if self.config.dark_mode {
                            ThemePalette::dark()
                        } else {
                            ThemePalette::light()
                        };
                        self.apply_theme(ctx);
                        self.save_config_async();
                    }
                });
            });

        ui.add_space(12.0);
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_width(ui.available_width());
                    let (ir, _) =
                        ui.allocate_exact_size(Vec2::new(16.0, 16.0), egui::Sense::hover());
                    paint_utility_icon(
                        ui.painter(),
                        ir.center(),
                        15.0,
                        UtilityIconKind::Sparkles,
                        accent_col,
                        to_color32(self.palette.bg_primary),
                    );
                    ui.label(
                        RichText::new(format!(
                            "{}: {} [{}]",
                            tr.prefs_cat_ai,
                            self.config.ai.provider.label(),
                            self.config.ai.model
                        ))
                        .strong()
                        .size(13.0),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .button(RichText::new(format!("{} >", tr.prefs_page_ai_provider)).strong())
                            .clicked()
                        {
                            self.modals.selected_pref_page = PreferencePage::AiProviderConnection;
                        }
                    });
                });
            });
    }

    pub(crate) fn render_pref_window_layout(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.config.i18n();
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(tr.prefs_page_window_layout)
                            .strong()
                            .size(13.5),
                    );
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        for &persp in WindowPerspective::all() {
                            if ui
                                .selectable_label(
                                    self.config.active_perspective == persp,
                                    crate::shell::activity_rail::localized_perspective_label(
                                        persp, tr,
                                    ),
                                )
                                .clicked()
                            {
                                self.config.active_perspective = persp;
                                self.hydrate_active_perspective(ctx);
                                self.mark_config_dirty(ctx);
                            }
                        }
                    });
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.label(tr.pref_sidebar_width);
                        if ui
                            .add(egui::Slider::new(
                                &mut self.layout_state.left_sidebar_width,
                                160.0..=520.0,
                            ))
                            .changed()
                        {
                            self.mark_config_dirty(ctx);
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(tr.pref_sidebar_split);
                        if ui
                            .add(egui::Slider::new(
                                &mut self.layout_state.left_sidebar_split_ratio,
                                0.2..=0.8,
                            ))
                            .changed()
                        {
                            self.mark_config_dirty(ctx);
                        }
                    });
                    ui.add_space(10.0);
                    if ui.button(tr.hdr_reset_tile_layout).clicked() {
                        self.layout_state.reset_tiles_requested = true;
                        self.mark_config_dirty(ctx);
                    }
                });
            });
    }

    pub(crate) fn render_pref_branching_stash(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.config.i18n();
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(tr.prefs_page_branching_stash)
                            .strong()
                            .size(13.5),
                    );
                    ui.add_space(8.0);
                    if ui
                        .checkbox(
                            &mut self.config.pull_rebase_by_default,
                            tr.pref_pull_rebase,
                        )
                        .changed()
                    {
                        self.save_config_async();
                    }
                    ui.add_space(4.0);
                    if ui
                        .checkbox(
                            &mut self.config.auto_stash_on_pull,
                            tr.pref_pull_autostash,
                        )
                        .changed()
                    {
                        self.save_config_async();
                    }
                    ui.add_space(4.0);
                    if ui
                        .checkbox(
                            &mut self.config.auto_stash_on_checkout,
                            tr.pref_checkout_autostash,
                        )
                        .changed()
                    {
                        self.save_config_async();
                    }
                });
            });

        ui.add_space(12.0);
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(ui.available_width());
                    if ui
                        .checkbox(&mut self.config.auto_fetch_enabled, tr.pref_auto_fetch_enable)
                        .changed()
                    {
                        self.auto_fetch.reset_timer();
                        self.save_config_async();
                    }
                    ui.add_space(6.0);
                    ui.add_enabled_ui(self.config.auto_fetch_enabled, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(tr.pref_auto_fetch_interval);
                            if ui
                                .add(
                                    egui::DragValue::new(&mut self.config.auto_fetch_interval_mins)
                                        .range(
                                            cg_core::MIN_AUTO_FETCH_INTERVAL_MINS
                                                ..=cg_core::MAX_AUTO_FETCH_INTERVAL_MINS,
                                        )
                                        .suffix(" min"),
                                )
                                .changed()
                            {
                                self.config.auto_fetch_interval_mins = self
                                    .config
                                    .auto_fetch_interval_mins
                                    .clamp(
                                        cg_core::MIN_AUTO_FETCH_INTERVAL_MINS,
                                        cg_core::MAX_AUTO_FETCH_INTERVAL_MINS,
                                    );
                                self.auto_fetch.reset_timer();
                                self.mark_config_dirty(ctx);
                            }
                        });
                    });
                });
            });
    }

    pub(crate) fn render_pref_commit_graph(&mut self, ui: &mut egui::Ui) {
        let tr = self.config.i18n();
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(tr.prefs_page_commit_graph)
                            .strong()
                            .size(13.5),
                    );
                    ui.add_space(8.0);
                    ui.checkbox(&mut self.selection.commit_amend, tr.chk_amend);
                    ui.add_space(4.0);
                    ui.checkbox(
                        &mut self.selection.commit_signoff,
                        tr.pref_commit_signoff,
                    );
                    ui.add_space(4.0);
                    ui.checkbox(
                        &mut self.selection.commit_allow_empty,
                        tr.pref_commit_allow_empty,
                    );
                });
            });
    }

    pub(crate) fn render_pref_git_flow(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.config.i18n();
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(RichText::new(tr.prefs_page_git_flow).strong().size(13.5));
                    ui.add_space(8.0);
                    egui::Grid::new("pref_gitflow_grid")
                        .num_columns(2)
                        .spacing([16.0, 10.0])
                        .show(ui, |ui| {
                            let rows: [(&str, &mut String); 6] = [
                                (tr.pref_gf_main, &mut self.config.git_flow.main_branch),
                                (tr.pref_gf_develop, &mut self.config.git_flow.develop_branch),
                                (tr.pref_gf_feature_prefix, &mut self.config.git_flow.feature_prefix),
                                (tr.pref_gf_release_prefix, &mut self.config.git_flow.release_prefix),
                                (tr.pref_gf_hotfix_prefix, &mut self.config.git_flow.hotfix_prefix),
                                (
                                    tr.pref_gf_tag_prefix,
                                    &mut self.config.git_flow.version_tag_prefix,
                                ),
                            ];
                            let mut changed = false;
                            for (lbl, buf) in rows {
                                ui.label(lbl);
                                if ui.text_edit_singleline(buf).changed() {
                                    changed = true;
                                }
                                ui.end_row();
                            }
                            if changed {
                                self.mark_config_dirty(ctx);
                            }
                        });
                });
            });
    }

    pub(crate) fn render_pref_diff_viewer(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.config.i18n();
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(tr.prefs_page_diff_viewer)
                            .strong()
                            .size(13.5),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(tr.pref_diff_default_mode);
                        for style in [DiffViewStyle::SideBySide, DiffViewStyle::Unified] {
                            let lbl = match style {
                                DiffViewStyle::SideBySide => tr.changes_side_by_side,
                                DiffViewStyle::Unified => tr.changes_unified,
                            };
                            if ui
                                .selectable_label(self.selection.diff_style == style, lbl)
                                .clicked()
                            {
                                self.selection.diff_style = style;
                                self.mark_config_dirty(ctx);
                            }
                        }
                    });
                    ui.add_space(6.0);
                    if ui
                        .checkbox(
                            &mut self.selection.diff_compact,
                            tr.pref_diff_compact,
                        )
                        .changed()
                    {
                        self.selection.rebuild_sbs_cache();
                        self.mark_config_dirty(ctx);
                    }
                    ui.add_space(4.0);
                    if ui
                        .checkbox(
                            &mut self.selection.diff_ignore_ws,
                            tr.pref_diff_ignore_ws,
                        )
                        .changed()
                    {
                        self.mark_config_dirty(ctx);
                        self.request_recompute_active_diffs(ctx);
                    }
                });
            });
    }

    pub(crate) fn render_pref_conflict_solver(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.config.i18n();
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(tr.prefs_page_conflict_solver)
                            .strong()
                            .size(13.5),
                    );
                    ui.add_space(8.0);
                    ui.label(tr.pref_cs_default_layout);
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for &l in ConflictSolverLayout::all() {
                            let lbl = crate::views::conflict_solver::toolbar::localized_cs_layout_label(l, tr);
                            if ui
                                .selectable_label(self.conflict.conflict_layout == l, lbl)
                                .clicked()
                            {
                                self.conflict.conflict_layout = l;
                                self.mark_config_dirty(ctx);
                            }
                        }
                    });
                    ui.add_space(8.0);
                    if ui
                        .checkbox(
                            &mut self.conflict.conflict_show_base_changes,
                            tr.cs_base_changes,
                        )
                        .changed()
                    {
                        self.mark_config_dirty(ctx);
                    }
                });
            });
    }

    pub(crate) fn render_pref_diagnostics_maintenance(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
    ) {
        let tr = self.config.i18n();
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(tr.prefs_page_diagnostics)
                            .strong()
                            .size(13.5),
                    );
                    ui.add_space(8.0);
                    let repos = self.config.repositories.clone();
                    let mut switch_target: Option<PathBuf> = None;
                    for entry in repos {
                        let p_str = format!("{} ({})", entry.name, entry.path.display());
                        ui.horizontal(|ui| {
                            let is_active =
                                self.config.active_repo_path.as_ref() == Some(&entry.path);
                            if ui.selectable_label(is_active, &p_str).clicked() {
                                switch_target = Some(entry.path.clone());
                            }
                        });
                    }
                    if let Some(path) = switch_target {
                        self.switch_active_repo(ctx, path);
                    }
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(tr.pref_open_console).clicked() {
                            self.modals.show_command_console_modal = true;
                        }
                        if ui.button(tr.pref_clear_recent_repos).clicked() {
                            self.config.repositories.clear();
                            self.save_config_async();
                        }
                        if ui.button(tr.mono_menu_item).clicked() {
                            self.open_monorepo_scale_modal(ctx);
                        }
                    });
                });
            });
    }
}
