use std::collections::HashMap;

use cg_core::{BugtraqRule, I18n, extract_issue_links, render_ai_prompt_template};
use cg_diff::DiffLineKind;
use cg_git::launch_external_tool;
use eframe::egui::{self, FontId, RichText, Stroke};

use crate::app::CleverGitApp;
use crate::syntax::{SyntaxLanguage, syntax_highlight_line_job_with_matches};
use crate::theme::palette::{panel_border_color, to_color32};
use crate::worker::parity_jobs::{LfsActionKind, ParityJobOp};

/// Split a single source line into wrapped display segments while preserving leading indentation
/// on every continuation line (matching SmartGit 26.1's indent-preserving Word Wrap).
pub(crate) fn wrap_line_preserving_indent(line: &str, max_cols: usize) -> Vec<String> {
    let cols = max_cols.max(24);
    let chars: Vec<char> = line.chars().collect();
    if chars.len() <= cols {
        return vec![line.to_string()];
    }
    let indent_len = chars
        .iter()
        .take_while(|c| **c == ' ' || **c == '\t')
        .count()
        .min(cols / 3);
    let indent: String = chars[..indent_len].iter().collect();
    let cont_budget = (cols.saturating_sub(indent_len)).max(12);

    let mut out = Vec::new();
    let first_end = find_wrap_break(&chars, 0, cols);
    out.push(chars[..first_end].iter().collect());
    let mut pos = first_end;
    while pos < chars.len() {
        let next_end = find_wrap_break(&chars, pos, pos + cont_budget);
        let chunk: String = chars[pos..next_end].iter().collect();
        out.push(format!("{indent}{chunk}"));
        pos = next_end;
    }
    out
}

fn find_wrap_break(chars: &[char], start: usize, limit: usize) -> usize {
    let end = limit.min(chars.len());
    if end == chars.len() {
        return end;
    }
    // Prefer breaking on whitespace or punctuation near the end of the budget
    for idx in (start + 8..end).rev() {
        if matches!(chars[idx], ' ' | ',' | ';' | '(' | ')' | '/' | '.') {
            return idx + 1;
        }
    }
    end
}

impl CleverGitApp {
    /// Combined Bugtraq rules (repository `.git/config` + global Preferences).
    pub(crate) fn effective_bugtraq_rules(&self) -> Vec<BugtraqRule> {
        let mut rules = self.snapshot.bugtraq_rules.clone();
        rules.extend(self.config.bugtraq_rules.iter().cloned());
        rules
    }

    /// Render clickable Bugtraq issue-link chips for any commit message / subject.
    pub(crate) fn render_bugtraq_links_row(&self, ui: &mut egui::Ui, text: &str) {
        let rules = self.effective_bugtraq_rules();
        if rules.is_empty() {
            return;
        }
        let links = extract_issue_links(text, &rules);
        if links.is_empty() {
            return;
        }
        let accent = to_color32(self.palette.accent);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for link in &links {
                if ui
                    .small_button(RichText::new(&link.display_text).color(accent).strong())
                    .on_hover_text(&link.url)
                    .clicked()
                {
                    let _ = cg_providers::HostingIntegration::open_url_in_browser(&link.url);
                }
            }
        });
    }

    /// Compact toolbar strip inside Changes Dock for Word Wrap, In-file Move indicator, and External Diff Tool.
    pub(crate) fn render_changes_parity_strip(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) -> f32 {
        let moved_count = self
            .selection
            .current_diff
            .as_ref()
            .map(|d| d.moved_blocks.len())
            .unwrap_or(0);
        let has_ext_diff = self
            .config
            .external_diff_tool
            .as_ref()
            .is_some_and(|t| t.is_configured());
        let has_file = self.selection.selected_file_path.is_some();

        let resp = egui::Frame::NONE
            .fill(to_color32(self.palette.bg_secondary))
            .inner_margin(egui::Margin::symmetric(8, 2))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let wrap_btn =
                        ui.selectable_label(self.config.diff.diff_word_wrap, tr.diff_word_wrap);
                    if wrap_btn.clicked() {
                        self.config.diff.diff_word_wrap = !self.config.diff.diff_word_wrap;
                        self.mark_config_dirty(ctx);
                    }

                    let move_lbl = if moved_count > 0 {
                        format!("{} ({moved_count})", tr.diff_moved_blocks)
                    } else {
                        tr.diff_moved_blocks.to_string()
                    };
                    let move_btn =
                        ui.selectable_label(self.config.diff.diff_detect_moves, move_lbl);
                    if move_btn.clicked() {
                        self.config.diff.diff_detect_moves = !self.config.diff.diff_detect_moves;
                        self.mark_config_dirty(ctx);
                    }

                    if has_file && has_ext_diff && ui.small_button(tr.diff_external_tool).clicked()
                    {
                        self.launch_external_diff_for_selected();
                    }
                });
            });
        resp.response.rect.height()
    }

    /// Indent-preserving wrapped diff renderer used when `config.diff.diff_word_wrap` is active.
    pub(crate) fn render_wrapped_diff_pane(&mut self, ui: &mut egui::Ui, height: f32) {
        let Some(file_path) = self
            .selection
            .current_diff
            .as_ref()
            .map(|d| d.file_path.clone())
        else {
            return;
        };
        let ctx = ui.ctx().clone();
        let lang = SyntaxLanguage::from_path(&file_path);
        let avail_w = ui.available_width();
        let max_cols = ((avail_w - 86.0) / 7.2).floor().max(28.0) as usize;
        let show_moves = self.config.diff.diff_detect_moves;

        let del_bg = to_color32(self.palette.diff_del_bg);
        let add_bg = to_color32(self.palette.diff_add_bg);
        let move_col = to_color32(self.palette.accent_indigo);
        let muted = to_color32(self.palette.text_muted);
        let mut pending_patch: Option<(String, bool, bool)> = None;

        egui::ScrollArea::vertical()
            .id_salt("cg_wrapped_diff_scroll")
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let Some(diff) = self.selection.current_diff.as_ref() else {
                    return;
                };
                for (hunk_idx, hunk) in diff.hunks.iter().enumerate() {
                    ui.push_id(("wrapped_hunk_hdr", hunk_idx), |ui| {
                        self.paint_unified_hunk_header(ui, hunk_idx, &mut pending_patch);
                    });
                    for line in &hunk.lines {
                        let is_moved = show_moves && line.moved_group_id.is_some();
                        let bg = if is_moved {
                            move_col.gamma_multiply(0.16)
                        } else {
                            match line.kind {
                                DiffLineKind::Addition => add_bg,
                                DiffLineKind::Deletion => del_bg,
                                DiffLineKind::Context => to_color32(self.palette.bg_primary),
                            }
                        };
                        let prefix = match (line.kind, is_moved) {
                            (DiffLineKind::Addition, true) => ">",
                            (DiffLineKind::Deletion, true) => "<",
                            (DiffLineKind::Addition, false) => "+",
                            (DiffLineKind::Deletion, false) => "-",
                            (DiffLineKind::Context, _) => " ",
                        };
                        let ln_txt = format!(
                            "{:>4} {:>4} {prefix}",
                            line.old_lineno.map(|n| n.to_string()).unwrap_or_default(),
                            line.new_lineno.map(|n| n.to_string()).unwrap_or_default(),
                        );
                        let wrapped = wrap_line_preserving_indent(&line.text, max_cols);
                        for (w_idx, seg) in wrapped.iter().enumerate() {
                            egui::Frame::NONE
                                .fill(bg)
                                .inner_margin(egui::Margin::symmetric(4, 0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let tr_row = self.config.i18n();
                                        let gutter = if w_idx == 0 {
                                            ln_txt.as_str()
                                        } else {
                                            "          ."
                                        };
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(gutter)
                                                    .font(FontId::monospace(11.5))
                                                    .color(if is_moved { move_col } else { muted }),
                                            )
                                            .selectable(false),
                                        );
                                        let job = syntax_highlight_line_job_with_matches(
                                            seg,
                                            lang,
                                            FontId::monospace(12.0),
                                            &self.palette,
                                            None,
                                            &[],
                                        );
                                        let code_resp = ui.add(egui::Label::new(job).selectable(true));
                                        code_resp.context_menu(|ui| {
                                            if ui.button(tr_row.diff_ctx_copy_line).clicked() {
                                                ui.ctx().copy_text(line.text.clone());
                                                ui.close_menu();
                                            }
                                        });
                                    });
                                });
                        }
                    }
                }
            });

        self.apply_unified_patch_action(&ctx, pending_patch);
    }

    /// Launch configured external diff tool with temporary left/right files for the selected file diff.
    pub(crate) fn launch_external_diff_for_selected(&mut self) {
        let Some(tool) = self.config.external_diff_tool.clone() else {
            return;
        };
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        let Some(diff) = &self.selection.current_diff else {
            return;
        };
        let tmp_dir = std::env::temp_dir().join("clevergit_ext_diff");
        let _ = std::fs::create_dir_all(&tmp_dir);
        let safe_name = diff.file_path.replace(['/', '\\'], "_");
        let left_path = tmp_dir.join(format!("old_{safe_name}"));
        let right_path = tmp_dir.join(format!("new_{safe_name}"));
        let _ = std::fs::write(&left_path, diff.old_lines_full.join("\n"));
        let _ = std::fs::write(&right_path, diff.new_lines_full.join("\n"));

        let mut vars = HashMap::new();
        vars.insert("${LOCAL}", left_path.to_string_lossy().to_string());
        vars.insert("${REMOTE}", right_path.to_string_lossy().to_string());
        vars.insert("${FILE}", repo.join(&diff.file_path).to_string_lossy().to_string());
        vars.insert("${REPO}", repo.to_string_lossy().to_string());

        match launch_external_tool(&tool.program, &tool.args_template, &vars, &repo) {
            Ok(msg) => self.report_engine_ok(msg),
            Err(e) => self.report_engine_error("External Diff", e),
        }
    }

    /// Launch configured external 3-way merge tool from the Conflict Solver.
    pub(crate) fn launch_external_merge_for_conflict(&mut self) {
        let Some(tool) = self.config.external_merge_tool.clone() else {
            self.report_engine_error(
                "External Merge",
                "Configure an External Merge Tool in Preferences -> Tools & Integrations.",
            );
            return;
        };
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        let doc = &self.conflict.conflict_doc;
        if doc.file_path.is_empty() {
            return;
        }
        let tmp_dir = std::env::temp_dir().join("clevergit_ext_merge");
        let _ = std::fs::create_dir_all(&tmp_dir);
        let safe_name = doc.file_path.replace(['/', '\\'], "_");
        let ours_path = tmp_dir.join(format!("ours_{safe_name}"));
        let theirs_path = tmp_dir.join(format!("theirs_{safe_name}"));
        let base_path = tmp_dir.join(format!("base_{safe_name}"));
        let merged_path = repo.join(&doc.file_path);

        let mut ours_lines = Vec::new();
        let mut theirs_lines = Vec::new();
        let mut base_lines = Vec::new();
        for seg in &doc.segments {
            match seg {
                cg_diff::MergeSegment::Clean(lines) => {
                    ours_lines.extend(lines.iter().cloned());
                    theirs_lines.extend(lines.iter().cloned());
                    base_lines.extend(lines.iter().cloned());
                }
                cg_diff::MergeSegment::Conflict(c) => {
                    ours_lines.extend(c.ours_lines.iter().cloned());
                    theirs_lines.extend(c.theirs_lines.iter().cloned());
                    base_lines.extend(c.base_lines.iter().cloned());
                }
            }
        }
        let _ = std::fs::write(&ours_path, ours_lines.join("\n"));
        let _ = std::fs::write(&theirs_path, theirs_lines.join("\n"));
        let _ = std::fs::write(&base_path, base_lines.join("\n"));

        let mut vars = HashMap::new();
        vars.insert("${LOCAL}", ours_path.to_string_lossy().to_string());
        vars.insert("${REMOTE}", theirs_path.to_string_lossy().to_string());
        vars.insert("${BASE}", base_path.to_string_lossy().to_string());
        vars.insert("${MERGED}", merged_path.to_string_lossy().to_string());
        vars.insert("${FILE}", merged_path.to_string_lossy().to_string());

        match launch_external_tool(&tool.program, &tool.args_template, &vars, &repo) {
            Ok(msg) => self.report_engine_ok(msg),
            Err(e) => self.report_engine_error("External Merge", e),
        }
    }

    /// Commit Dock parity controls: GPG/SSH Sign (`-S`), W1.7 ergonomics, Jira Ticket Picker,
    /// Custom Ask-AI Templates, Spell Check quick toggle, and live red-underline suggestion chips.
    pub(crate) fn render_commit_parity_extras(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let msg_snapshot = self.selection.commit_message.clone();
        self.parity.ensure_spell_checked(
            &msg_snapshot,
            &self.config.spell_check,
            self.config.language.resolve(),
        );

        if ui.available_width() < 310.0 {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                self.render_co_authors_menu(ui, tr);
                ui.menu_button(tr.changes_options, |ui| {
                    if ui
                        .checkbox(&mut self.config.sign_commits, tr.commit_gpg_sign)
                        .changed()
                    {
                        self.mark_config_dirty(ctx);
                    }
                    self.render_commit_no_verify_and_template(ui, tr);
                    self.render_commit_spell_toggle(ui, ctx, tr);
                    if self.config.jira.is_configured()
                        && ui.small_button(tr.commit_jira_pick).clicked()
                    {
                        self.parity.jira_picker_open = true;
                        self.parity.jira_loading = true;
                        let cfg = self.config.jira.clone();
                        self.dispatch_parity_job(
                            ctx,
                            tr.commit_jira_pick,
                            ParityJobOp::FetchJiraIssues { cfg },
                        );
                        ui.close_menu();
                    }
                    self.render_commit_ask_ai_menu(ui, ctx, tr);
                });
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;

                if ui
                    .checkbox(&mut self.config.sign_commits, tr.commit_gpg_sign)
                    .changed()
                {
                    self.mark_config_dirty(ctx);
                }

                self.render_commit_ergonomics_controls(ui, tr);

                if self.config.jira.is_configured()
                    && ui.small_button(tr.commit_jira_pick).clicked()
                {
                    self.parity.jira_picker_open = true;
                    self.parity.jira_loading = true;
                    let cfg = self.config.jira.clone();
                    self.dispatch_parity_job(
                        ctx,
                        tr.commit_jira_pick,
                        ParityJobOp::FetchJiraIssues { cfg },
                    );
                }

                self.render_commit_ask_ai_menu(ui, ctx, tr);
                self.render_commit_spell_toggle(ui, ctx, tr);
            });
        }

        self.render_commit_spell_checker_bar(ui, ctx, tr);
    }

    fn render_commit_ask_ai_menu(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        if self.config.ai_prompt_templates.is_empty() {
            return;
        }
        let templates = self.config.ai_prompt_templates.clone();
        ui.menu_button(tr.commit_ask_ai, |ui| {
            for tpl in &templates {
                if ui.button(&tpl.name).clicked() {
                    let branch = self.snapshot.head_branch.clone();
                    let diff_txt = self
                        .selection
                        .current_diff
                        .as_ref()
                        .map(|d| {
                            d.hunks
                                .iter()
                                .flat_map(|h| h.lines.iter().map(|l| l.text.as_str()))
                                .take(120)
                                .collect::<Vec<_>>()
                                .join("\n")
                        })
                        .unwrap_or_default();
                    let commit_sha = self.snapshot.head_oid.clone();
                    let file_p = self
                        .selection
                        .selected_file_path
                        .clone()
                        .unwrap_or_default();
                    let staged_list = self
                        .snapshot
                        .files
                        .iter()
                        .filter(|f| f.is_staged())
                        .map(|f| f.path.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    let rendered = render_ai_prompt_template(
                        &tpl.prompt,
                        &branch,
                        &diff_txt,
                        &commit_sha,
                        &file_p,
                        &staged_list,
                    );
                    let settings = self.ai_settings_for_gui_language();
                    self.dispatch_parity_job(
                        ctx,
                        tpl.name.clone(),
                        ParityJobOp::AiCustomPrompt {
                            settings,
                            title: tpl.name.clone(),
                            rendered_prompt: rendered,
                        },
                    );
                    ui.close_menu();
                }
            }
        });
    }

    fn render_commit_spell_toggle(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let gui_lang = self.config.language.resolve();
        let active = self.config.spell_check.enabled && self.parity.spell_checker.is_active();
        let tag = if self.parity.spell_checker.is_auto_disabled_for_language() {
            "JA".to_string()
        } else if let Some(lang) = self.parity.spell_checker.effective_language() {
            lang.code().to_string()
        } else {
            tr.pref_spell_lang_disabled.to_string()
        };
        let short_hdr = if ui.max_rect().width() < 340.0 {
            "Spell"
        } else {
            tr.commit_spell_issues
        };
        let label = format!("{short_hdr} [{tag}]");
        let tip = if self.parity.spell_checker.is_auto_disabled_for_language() {
            format!(
                "{}: {}\n{}",
                tr.commit_spell_issues, tr.commit_spell_toggle_tip, tr.pref_spell_ja_auto_disabled
            )
        } else {
            format!("{}: {}", tr.commit_spell_issues, tr.commit_spell_toggle_tip)
        };
        if ui
            .selectable_label(active, RichText::new(label).small())
            .on_hover_text(tip)
            .clicked()
        {
            self.config.spell_check.enabled = !self.config.spell_check.enabled;
            self.parity
                .refresh_spell_checker(&self.config.spell_check, gui_lang);
            self.mark_config_dirty(ctx);
        }
    }

    fn render_commit_spell_checker_bar(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        if !self.config.spell_check.enabled
            || !self.parity.spell_checker.is_active()
            || self.parity.misspelled_words.is_empty()
        {
            return;
        }
        let red = to_color32(self.palette.accent_rose);
        let red_bg = red.gamma_multiply(0.14);
        let issues = self.parity.misspelled_words.clone();
        let mut replace_span: Option<(usize, usize, String)> = None;
        let mut ignore_word: Option<String> = None;

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(
                RichText::new(format!("{}:", tr.commit_spell_issues))
                    .small()
                    .strong()
                    .color(red),
            );
            for (i, miss) in issues.iter().take(4).enumerate() {
                ui.push_id(("spell_miss", i), |ui| {
                    ui.menu_button(
                        RichText::new(&miss.word)
                            .small()
                            .color(red)
                            .underline()
                            .background_color(red_bg),
                        |ui| {
                            for sug in &miss.suggestions {
                                if ui.button(sug).clicked() {
                                    replace_span = Some((miss.start, miss.end, sug.clone()));
                                    ui.close_menu();
                                }
                            }
                            if !miss.suggestions.is_empty() {
                                ui.separator();
                            }
                            if ui
                                .button(format!("{} '{}'", tr.spell_ignore_word, miss.word))
                                .clicked()
                            {
                                ignore_word = Some(miss.word.clone());
                                ui.close_menu();
                            }
                        },
                    );
                });
            }
        });

        if let Some((s, e, replacement)) = replace_span
            && e <= self.selection.commit_message.len()
            && self.selection.commit_message.is_char_boundary(s)
            && self.selection.commit_message.is_char_boundary(e)
        {
            self.selection
                .commit_message
                .replace_range(s..e, &replacement);
        }
        if let Some(word) = ignore_word {
            self.config.spell_check.user_words.push(word);
            self.parity.refresh_spell_checker(
                &self.config.spell_check,
                self.config.language.resolve(),
            );
            self.mark_config_dirty(ctx);
        }
    }

    /// Recursive Submodule Files + Git LFS indicator strip inside Files Dock (shown when relevant).
    pub(crate) fn render_files_parity_footer(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let has_subs = !self.snapshot.submodules.is_empty();
        let lfs_files_count = self.snapshot.lfs_status.tracked_files.len();
        let lfs_locks_count = self.snapshot.lfs_status.locks.len();
        if !has_subs && lfs_files_count == 0 && self.snapshot.lfs_status.tracked_patterns.is_empty()
        {
            return;
        }
        let border = panel_border_color(&self.palette);
        let accent = to_color32(self.palette.accent);
        let amber = to_color32(self.palette.accent_amber);

        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_secondary))
            .stroke(Stroke::new(1.0, border))
            .inner_margin(egui::Margin::symmetric(8, 3))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if has_subs {
                        let sub_n = self.snapshot.submodule_files.len();
                        let lbl = format!("{} ({sub_n})", tr.files_recursive_submodules);
                        if ui
                            .selectable_label(self.config.show_submodule_files_recursive, lbl)
                            .clicked()
                        {
                            self.config.show_submodule_files_recursive =
                                !self.config.show_submodule_files_recursive;
                            self.mark_config_dirty(ctx);
                        }
                    }

                    if lfs_files_count > 0 || !self.snapshot.lfs_status.tracked_patterns.is_empty()
                    {
                        let lfs_txt = if lfs_locks_count > 0 {
                            format!("LFS: {lfs_files_count} files · {lfs_locks_count} locked")
                        } else {
                            format!("LFS: {lfs_files_count} files")
                        };
                        if ui
                            .small_button(RichText::new(lfs_txt).color(accent))
                            .clicked()
                        {
                            self.parity.lfs_modal_open = true;
                            if let Some(repo) = self.config.active_repo_path.clone() {
                                self.dispatch_parity_job(
                                    ctx,
                                    tr.lfs_title,
                                    ParityJobOp::LfsRefreshRemote { repo },
                                );
                            }
                        }
                        if let Some(sel) = self.selection.selected_file_path.clone()
                            && self.snapshot.lfs_status.is_lfs_file(&sel)
                            && let Some(repo) = self.config.active_repo_path.clone()
                        {
                            if let Some(owner) = self.snapshot.lfs_status.lock_owner(&sel) {
                                ui.label(
                                    RichText::new(format!("Locked by {owner}"))
                                        .small()
                                        .color(amber),
                                );
                                if ui.small_button(tr.lfs_unlock_btn).clicked() {
                                    self.dispatch_parity_job(
                                        ctx,
                                        tr.lfs_unlock_btn,
                                        ParityJobOp::LfsCommand {
                                            repo,
                                            kind: LfsActionKind::Unlock(sel, false),
                                            auth: None,
                                        },
                                    );
                                }
                            } else if ui.small_button(tr.lfs_lock_btn).clicked() {
                                self.dispatch_parity_job(
                                    ctx,
                                    tr.lfs_lock_btn,
                                    ParityJobOp::LfsCommand {
                                        repo,
                                        kind: LfsActionKind::Lock(sel),
                                        auth: None,
                                    },
                                );
                            }
                        }
                    }
                });

                // Unified recursive submodule files list (SmartGit Working Tree style)
                if self.config.show_submodule_files_recursive
                    && !self.snapshot.submodule_files.is_empty()
                {
                    ui.add_space(3.0);
                    for (idx, sf) in self.snapshot.submodule_files.iter().take(12).enumerate() {
                        ui.push_id(("submod_file_row", idx), |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("[{}]", sf.submodule_path))
                                        .small()
                                        .strong()
                                        .color(accent),
                                );
                                ui.label(
                                    RichText::new(sf.entry.worktree_status.badge())
                                        .small()
                                        .monospace()
                                        .color(amber),
                                );
                                ui.label(RichText::new(&sf.entry.path).small().monospace());
                            });
                        });
                    }
                }
            });
    }

    /// Journal Dock Auxiliary Comparison Branch dropdown (current + upstream + 1 optional auxiliary branch).
    pub(crate) fn render_journal_aux_selector(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &'static I18n,
    ) {
        let cur_aux = self
            .config
            .journal_aux_branch
            .as_deref()
            .unwrap_or(tr.journal_aux_none)
            .to_string();
        let mut selected_new: Option<Option<String>> = None;
        ui.menu_button(
            RichText::new(format!("{}: {cur_aux}", tr.journal_aux_branch)).size(10.5),
            |ui| {
                if ui
                    .radio(self.config.journal_aux_branch.is_none(), tr.journal_aux_none)
                    .clicked()
                {
                    selected_new = Some(None);
                    ui.close_menu();
                }
                for br in self.snapshot.branches_local.iter().take(16) {
                    if br.is_current {
                        continue;
                    }
                    let is_sel = self.config.journal_aux_branch.as_deref() == Some(br.name.as_str());
                    if ui.radio(is_sel, &br.name).clicked() {
                        selected_new = Some(Some(br.name.clone()));
                        ui.close_menu();
                    }
                }
            },
        );
        if let Some(new_aux) = selected_new {
            self.config.journal_aux_branch = new_aux.clone();
            self.mark_config_dirty(ctx);
            if new_aux.is_none() {
                self.parity.journal_aux_commits = None;
            } else if let Some(repo) = self.config.active_repo_path.clone() {
                self.dispatch_parity_job(
                    ctx,
                    tr.journal_aux_branch,
                    ParityJobOp::LoadJournalAux {
                        repo,
                        aux_branch: new_aux,
                        limit: 40,
                    },
                );
            }
        }
    }
}
