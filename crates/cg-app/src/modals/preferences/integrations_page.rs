use cg_core::{
    AiPromptTemplate, BugtraqRule, CiConnectorConfig, CiConnectorKind, ExternalCustomTool,
    ExternalToolCommand, ExternalToolScope,
};
use eframe::egui::{self, RichText};

use crate::app::CleverGitApp;
use crate::theme::palette::to_color32;
use crate::worker::parity_jobs::ParityJobOp;

impl CleverGitApp {
    /// Preferences -> Tools & Integrations page:
    /// External Diff/Merge/Custom Tools, Bugtraq Issue-Linking, Atlassian Jira,
    /// Jenkins/TeamCity CI Connectors, Commit Spell Checker, and Custom Ask-AI Templates.
    pub(crate) fn render_pref_tools_and_integrations(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
    ) {
        self.render_pref_external_tools(ui, ctx);
        ui.separator();
        self.render_pref_bugtraq_and_jira(ui, ctx);
        ui.separator();
        self.render_pref_ci_connectors(ui, ctx);
        ui.separator();
        self.render_pref_spell_and_ai_templates(ui, ctx);
    }

    fn render_pref_external_tools(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let muted = to_color32(self.palette.text_muted);

        ui.label(RichText::new(tr.pref_external_tools).strong().size(14.0));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label("External Diff Program:");
            let p_chg = ui
                .add(
                    egui::TextEdit::singleline(&mut self.parity.ext_diff_prog_buf)
                        .hint_text("meld / kdiff3 / code")
                        .desired_width(160.0),
                )
                .changed();
            ui.label("Args:");
            let a_chg = ui
                .add(
                    egui::TextEdit::singleline(&mut self.parity.ext_diff_args_buf)
                        .desired_width(180.0),
                )
                .changed();
            if p_chg || a_chg {
                self.config.external_diff_tool = if self.parity.ext_diff_prog_buf.trim().is_empty() {
                    None
                } else {
                    Some(ExternalToolCommand {
                        program: self.parity.ext_diff_prog_buf.trim().to_string(),
                        args_template: self.parity.ext_diff_args_buf.clone(),
                    })
                };
                self.mark_config_dirty(ctx);
            }
        });
        ui.horizontal(|ui| {
            ui.label("External Merge Program:");
            let p_chg = ui
                .add(
                    egui::TextEdit::singleline(&mut self.parity.ext_merge_prog_buf)
                        .hint_text("meld / kdiff3 / bcompare")
                        .desired_width(160.0),
                )
                .changed();
            ui.label("Args:");
            let a_chg = ui
                .add(
                    egui::TextEdit::singleline(&mut self.parity.ext_merge_args_buf)
                        .desired_width(180.0),
                )
                .changed();
            if p_chg || a_chg {
                self.config.external_merge_tool =
                    if self.parity.ext_merge_prog_buf.trim().is_empty() {
                        None
                    } else {
                        Some(ExternalToolCommand {
                            program: self.parity.ext_merge_prog_buf.trim().to_string(),
                            args_template: self.parity.ext_merge_args_buf.clone(),
                        })
                    };
                self.mark_config_dirty(ctx);
            }
        });

        ui.add_space(4.0);
        let mut del_tool: Option<usize> = None;
        for (i, t) in self.config.external_custom_tools.iter().enumerate() {
            ui.push_id(("pref_ext_tool", i), |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&t.name).strong());
                    ui.label(
                        RichText::new(format!("[{:?}] {} {}", t.scope, t.program, t.args_template))
                            .monospace()
                            .small()
                            .color(muted),
                    );
                    if ui.small_button("Delete").clicked() {
                        del_tool = Some(i);
                    }
                });
            });
        }
        if let Some(i) = del_tool {
            self.config.external_custom_tools.remove(i);
            self.mark_config_dirty(ctx);
        }
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.parity.new_ext_tool_name)
                    .hint_text("Tool Name")
                    .desired_width(110.0),
            );
            egui::ComboBox::from_id_salt("ext_tool_scope_cb")
                .selected_text(format!("{:?}", self.parity.new_ext_tool_scope))
                .show_ui(ui, |ui| {
                    for &sc in ExternalToolScope::all() {
                        ui.selectable_value(
                            &mut self.parity.new_ext_tool_scope,
                            sc,
                            format!("{sc:?}"),
                        );
                    }
                });
            ui.add(
                egui::TextEdit::singleline(&mut self.parity.new_ext_tool_prog)
                    .hint_text("command")
                    .desired_width(110.0),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.parity.new_ext_tool_args)
                    .hint_text("${SHA} ${BRANCH} ${FILE}")
                    .desired_width(150.0),
            );
            if ui.small_button("Add Tool").clicked()
                && !self.parity.new_ext_tool_name.trim().is_empty()
                && !self.parity.new_ext_tool_prog.trim().is_empty()
            {
                self.config.external_custom_tools.push(ExternalCustomTool {
                    name: self.parity.new_ext_tool_name.trim().to_string(),
                    scope: self.parity.new_ext_tool_scope,
                    program: self.parity.new_ext_tool_prog.trim().to_string(),
                    args_template: self.parity.new_ext_tool_args.clone(),
                    confirm_before_run: self.parity.new_ext_tool_confirm,
                });
                self.parity.new_ext_tool_name.clear();
                self.parity.new_ext_tool_prog.clear();
                self.mark_config_dirty(ctx);
            }
        });
    }

    fn render_pref_bugtraq_and_jira(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let muted = to_color32(self.palette.text_muted);

        ui.label(RichText::new(tr.pref_bugtraq_jira).strong().size(14.0));
        let mut del_bug: Option<usize> = None;
        for (i, r) in self.config.bugtraq_rules.iter().enumerate() {
            ui.push_id(("pref_bugtraq", i), |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&r.name).strong());
                    ui.label(
                        RichText::new(format!("{} -> {}", r.pattern, r.url_template))
                            .monospace()
                            .small()
                            .color(muted),
                    );
                    if ui.small_button("Delete").clicked() {
                        del_bug = Some(i);
                    }
                });
            });
        }
        if let Some(i) = del_bug {
            self.config.bugtraq_rules.remove(i);
            self.mark_config_dirty(ctx);
        }
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.parity.new_bugtraq_name)
                    .hint_text("Rule Name")
                    .desired_width(80.0),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.parity.new_bugtraq_pattern)
                    .hint_text(r"([A-Z]+-\d+)")
                    .desired_width(120.0),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.parity.new_bugtraq_url)
                    .hint_text("https://.../browse/%BUGID%")
                    .desired_width(200.0),
            );
            if ui.small_button("Add Rule").clicked()
                && !self.parity.new_bugtraq_pattern.trim().is_empty()
                && !self.parity.new_bugtraq_url.trim().is_empty()
            {
                self.config.bugtraq_rules.push(BugtraqRule {
                    name: self.parity.new_bugtraq_name.trim().to_string(),
                    pattern: self.parity.new_bugtraq_pattern.trim().to_string(),
                    url_template: self.parity.new_bugtraq_url.trim().to_string(),
                    enabled: true,
                });
                self.mark_config_dirty(ctx);
            }
        });

        ui.add_space(6.0);
        if ui
            .checkbox(&mut self.config.jira.enabled, "Enable Atlassian Jira Integration")
            .changed()
        {
            self.mark_config_dirty(ctx);
        }
        if self.config.jira.enabled {
            ui.horizontal_wrapped(|ui| {
                ui.label("Jira URL:");
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.config.jira.base_url)
                            .hint_text("https://your-org.atlassian.net")
                            .desired_width(210.0),
                    )
                    .changed()
                {
                    self.mark_config_dirty(ctx);
                }
                ui.label("Email/User:");
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.config.jira.email_or_username)
                            .desired_width(150.0),
                    )
                    .changed()
                {
                    self.mark_config_dirty(ctx);
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("API Token:");
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.config.jira.api_token)
                            .password(true)
                            .desired_width(180.0),
                    )
                    .changed()
                {
                    self.mark_config_dirty(ctx);
                }
                ui.label("Project:");
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.config.jira.project_key)
                            .hint_text("PROJ")
                            .desired_width(70.0),
                    )
                    .changed()
                {
                    self.mark_config_dirty(ctx);
                }
                ui.label("Resolve Status:");
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.config.jira.resolve_transition_name)
                            .desired_width(80.0),
                    )
                    .changed()
                {
                    self.mark_config_dirty(ctx);
                }
            });
        }
    }

    fn render_pref_ci_connectors(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let muted = to_color32(self.palette.text_muted);

        ui.label(RichText::new(tr.pref_ci_connectors).strong().size(14.0));
        let mut del_ci: Option<usize> = None;
        for (i, c) in self.config.ci_connectors.iter().enumerate() {
            ui.push_id(("pref_ci", i), |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("[{}] {}", c.kind.label(), c.name)).strong());
                    ui.label(RichText::new(&c.base_url).monospace().small().color(muted));
                    if ui.small_button("Delete").clicked() {
                        del_ci = Some(i);
                    }
                });
            });
        }
        if let Some(i) = del_ci {
            self.config.ci_connectors.remove(i);
            self.mark_config_dirty(ctx);
        }
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("ci_kind_cb")
                .selected_text(self.parity.new_ci_kind.label())
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut self.parity.new_ci_kind,
                        CiConnectorKind::Jenkins,
                        "Jenkins",
                    );
                    ui.selectable_value(
                        &mut self.parity.new_ci_kind,
                        CiConnectorKind::TeamCity,
                        "TeamCity",
                    );
                });
            ui.add(
                egui::TextEdit::singleline(&mut self.parity.new_ci_name)
                    .hint_text("Name")
                    .desired_width(80.0),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.parity.new_ci_url)
                    .hint_text("https://ci.example.com")
                    .desired_width(160.0),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.parity.new_ci_job)
                    .hint_text("job / buildTypeId")
                    .desired_width(110.0),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.parity.new_ci_token)
                    .password(true)
                    .hint_text("API Token")
                    .desired_width(100.0),
            );
            if ui.small_button("Add CI").clicked() && !self.parity.new_ci_url.trim().is_empty() {
                self.config.ci_connectors.push(CiConnectorConfig {
                    name: if self.parity.new_ci_name.trim().is_empty() {
                        self.parity.new_ci_kind.label().to_string()
                    } else {
                        self.parity.new_ci_name.trim().to_string()
                    },
                    kind: self.parity.new_ci_kind,
                    base_url: self.parity.new_ci_url.trim().to_string(),
                    username: self.parity.new_ci_user.trim().to_string(),
                    api_token: self.parity.new_ci_token.trim().to_string(),
                    job_or_build_type: self.parity.new_ci_job.trim().to_string(),
                    enabled: true,
                });
                self.parity.new_ci_url.clear();
                self.parity.new_ci_token.clear();
                self.mark_config_dirty(ctx);
            }
            if !self.config.ci_connectors.is_empty() && ui.small_button(tr.std_refresh_ci).clicked()
            {
                let connectors = self.config.ci_connectors.clone();
                self.dispatch_parity_job(
                    ctx,
                    tr.std_refresh_ci,
                    ParityJobOp::RefreshExternalCi { connectors },
                );
            }
        });
    }

    fn render_pref_spell_and_ai_templates(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.render_pref_spell_checker(ui, ctx);
        ui.separator();
        self.render_pref_ai_templates(ui, ctx);
    }

    fn render_pref_spell_checker(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let muted = to_color32(self.palette.text_muted);
        let gui_lang = self.config.language.resolve();

        ui.label(RichText::new(tr.pref_spell_checker).strong().size(14.0));
        ui.horizontal_wrapped(|ui| {
            if ui
                .checkbox(&mut self.config.spell_check.enabled, tr.pref_spell_enable)
                .changed()
            {
                self.parity
                    .refresh_spell_checker(&self.config.spell_check, gui_lang);
                self.mark_config_dirty(ctx);
            }
            ui.label(tr.pref_spell_lang_mode);
            let cur_lbl = spell_lang_mode_label(self.config.spell_check.language_mode, tr);
            egui::ComboBox::from_id_salt("pref_spell_lang_mode_cb")
                .selected_text(cur_lbl)
                .show_ui(ui, |ui| {
                    for &mode in cg_core::SpellCheckLanguageMode::all() {
                        let lbl = spell_lang_mode_label(mode, tr);
                        if ui
                            .selectable_value(
                                &mut self.config.spell_check.language_mode,
                                mode,
                                lbl,
                            )
                            .changed()
                        {
                            self.parity
                                .refresh_spell_checker(&self.config.spell_check, gui_lang);
                            self.mark_config_dirty(ctx);
                        }
                    }
                });
        });

        let resolved_is_ja = self.config.spell_check.language_mode.resolve(gui_lang)
            == Some(cg_core::AppLanguage::Japanese)
            && self.config.spell_check.custom_dic_path.trim().is_empty();
        if self.parity.spell_checker.is_auto_disabled_for_language() || resolved_is_ja {
            ui.label(
                RichText::new(tr.pref_spell_ja_auto_disabled)
                    .small()
                    .color(muted),
            );
        }

        ui.horizontal_wrapped(|ui| {
            ui.label(tr.pref_spell_dic_path);
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.config.spell_check.custom_dic_path)
                        .hint_text("/usr/share/hunspell/en_US.dic")
                        .desired_width(240.0),
                )
                .changed()
            {
                self.parity
                    .refresh_spell_checker(&self.config.spell_check, gui_lang);
                self.mark_config_dirty(ctx);
            }
        });
    }

    fn render_pref_ai_templates(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let muted = to_color32(self.palette.text_muted);

        ui.label(RichText::new(tr.pref_ask_ai_templates).strong().size(14.0));
        ui.label(
            RichText::new("Variables: {{branch}}, {{diff}}, {{commit}}, {{file}}, {{staged}}")
                .small()
                .color(muted),
        );
        let mut del_tpl: Option<usize> = None;
        for (i, tpl) in self.config.ai_prompt_templates.iter().enumerate() {
            ui.push_id(("pref_ai_tpl", i), |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&tpl.name).strong());
                    if ui.small_button("Delete").clicked() {
                        del_tpl = Some(i);
                    }
                });
            });
        }
        if let Some(i) = del_tpl {
            self.config.ai_prompt_templates.remove(i);
            self.mark_config_dirty(ctx);
        }
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.parity.new_ai_tpl_name)
                    .hint_text("Template Name")
                    .desired_width(130.0),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.parity.new_ai_tpl_prompt)
                    .hint_text("Explain {{diff}} on {{branch}}...")
                    .desired_width(280.0),
            );
            if ui.small_button("Add Template").clicked()
                && !self.parity.new_ai_tpl_name.trim().is_empty()
                && !self.parity.new_ai_tpl_prompt.trim().is_empty()
            {
                self.config.ai_prompt_templates.push(AiPromptTemplate {
                    name: self.parity.new_ai_tpl_name.trim().to_string(),
                    prompt: self.parity.new_ai_tpl_prompt.trim().to_string(),
                });
                self.parity.new_ai_tpl_name.clear();
                self.parity.new_ai_tpl_prompt.clear();
                self.mark_config_dirty(ctx);
            }
        });
    }
}

fn spell_lang_mode_label(mode: cg_core::SpellCheckLanguageMode, tr: &cg_core::I18n) -> String {
    match mode {
        cg_core::SpellCheckLanguageMode::FollowGui => tr.pref_spell_lang_follow_gui.to_string(),
        cg_core::SpellCheckLanguageMode::Disabled => tr.pref_spell_lang_disabled.to_string(),
        cg_core::SpellCheckLanguageMode::Specific(lang) => {
            format!(
                "{}: {} ({})",
                tr.pref_spell_lang_specific,
                lang.native_name(),
                lang.code()
            )
        }
    }
}
