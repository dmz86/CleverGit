use eframe::egui::{self, RichText};

use crate::app::CleverGitApp;
use crate::state::LogBranchScope;
use crate::theme::to_color32;

impl CleverGitApp {
    pub(super) fn current_head_display_and_rev(&self) -> (&str, &str) {
        if self.snapshot.is_detached_head
            || self.snapshot.head_branch.is_empty()
            || self.snapshot.head_branch == "(detached)"
        {
            ("HEAD", "HEAD")
        } else {
            let br = self.snapshot.head_branch.as_str();
            (br, br)
        }
    }

    pub(crate) fn log_branch_selector_button_label(&self) -> String {
        let tr = self.config.i18n();
        let (cur_label, _) = self.current_head_display_and_rev();
        match self.parity.log_branch_scope {
            LogBranchScope::CurrentBranch => {
                format!("{}: {cur_label}", tr.log_visible_branches)
            }
            LogBranchScope::AllBranches => {
                format!("{}: {}", tr.log_visible_branches, tr.log_branch_all)
            }
            LogBranchScope::SelectedBranches => {
                let count = self.parity.log_visible_branches.len();
                if count == 0 {
                    format!("{}: {cur_label}", tr.log_visible_branches)
                } else if count == 1 {
                    let only = self
                        .parity
                        .log_visible_branches
                        .iter()
                        .next()
                        .map(String::as_str)
                        .unwrap_or(cur_label);
                    format!("{}: {only}", tr.log_visible_branches)
                } else {
                    format!("{} ({count})", tr.log_visible_branches)
                }
            }
        }
    }

    pub(super) fn render_log_toolbar_branch_menu(
        &mut self,
        ui: &mut egui::Ui,
        trigger_apply: &mut bool,
        trigger_clear_branches: &mut bool,
    ) {
        let tr = self.config.i18n();
        let btn_lbl = self.log_branch_selector_button_label();
        let (cur_label, _) = self.current_head_display_and_rev();
        let cur_label_owned = cur_label.to_string();

        ui.menu_button(btn_lbl, |ui| {
            ui.set_min_width(240.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.parity.log_branch_menu_filter)
                        .hint_text(tr.log_branch_filter_hint)
                        .desired_width(190.0),
                );
                if !self.parity.log_branch_menu_filter.is_empty()
                    && ui.small_button(tr.log_clear).clicked()
                {
                    self.parity.log_branch_menu_filter.clear();
                }
            });
            ui.add_space(2.0);

            let is_current = self.parity.log_branch_scope == LogBranchScope::CurrentBranch;
            let current_item_lbl = format!("{} ({cur_label_owned})", tr.log_branch_current);
            if ui.selectable_label(is_current, current_item_lbl).clicked() {
                self.parity.log_branch_scope = LogBranchScope::CurrentBranch;
                self.parity.log_visible_branches.clear();
                *trigger_clear_branches = true;
                ui.close_menu();
            }

            let is_all = self.parity.log_branch_scope == LogBranchScope::AllBranches;
            if ui.selectable_label(is_all, tr.log_branch_all).clicked() {
                self.parity.log_branch_scope = LogBranchScope::AllBranches;
                self.parity.log_visible_branches.clear();
                *trigger_apply = true;
                ui.close_menu();
            }

            ui.separator();
            self.render_log_branch_menu_lists(ui, trigger_apply, trigger_clear_branches);
        });
    }

    fn render_log_branch_menu_lists(
        &mut self,
        ui: &mut egui::Ui,
        trigger_apply: &mut bool,
        trigger_clear_branches: &mut bool,
    ) {
        let tr = self.config.i18n();
        let needle = self.parity.log_branch_menu_filter.trim().to_ascii_lowercase();
        let local_names: Vec<(String, bool)> = self
            .snapshot
            .branches_local
            .iter()
            .filter(|b| needle.is_empty() || b.name.to_ascii_lowercase().contains(&needle))
            .map(|b| (b.name.clone(), b.is_current))
            .collect();
        let remote_names: Vec<String> = self
            .snapshot
            .branches_remote
            .iter()
            .filter(|b| needle.is_empty() || b.name.to_ascii_lowercase().contains(&needle))
            .map(|b| b.name.clone())
            .collect();

        let muted = to_color32(self.palette.text_muted);
        egui::ScrollArea::vertical()
            .id_salt("log_branch_selector_scroll")
            .max_height(280.0)
            .show(ui, |ui| {
                if !local_names.is_empty() {
                    ui.label(RichText::new(tr.tree_local_branches).size(11.0).color(muted));
                    for (name, is_head) in local_names {
                        self.render_log_branch_menu_row(
                            ui,
                            &name,
                            is_head,
                            trigger_apply,
                            trigger_clear_branches,
                        );
                    }
                }
                if !remote_names.is_empty() {
                    if !self.snapshot.branches_local.is_empty() {
                        ui.separator();
                    }
                    ui.label(RichText::new(tr.sb_manage_remotes).size(11.0).color(muted));
                    for name in remote_names {
                        self.render_log_branch_menu_row(
                            ui,
                            &name,
                            false,
                            trigger_apply,
                            trigger_clear_branches,
                        );
                    }
                }
            });
    }

    fn render_log_branch_menu_row(
        &mut self,
        ui: &mut egui::Ui,
        name: &str,
        is_head: bool,
        trigger_apply: &mut bool,
        trigger_clear_branches: &mut bool,
    ) {
        let is_selected_single = self.parity.log_branch_scope == LogBranchScope::SelectedBranches
            && self.parity.log_visible_branches.len() == 1
            && self.parity.log_visible_branches.contains(name);
        let mut checked = self.parity.log_branch_scope == LogBranchScope::SelectedBranches
            && self.parity.log_visible_branches.contains(name);

        ui.horizontal(|ui| {
            if ui.checkbox(&mut checked, "").changed() {
                if checked {
                    self.parity.log_branch_scope = LogBranchScope::SelectedBranches;
                    self.parity.log_visible_branches.insert(name.to_string());
                    *trigger_apply = true;
                } else {
                    self.parity.log_visible_branches.remove(name);
                    if self.parity.log_visible_branches.is_empty() {
                        self.parity.log_branch_scope = LogBranchScope::CurrentBranch;
                        *trigger_clear_branches = true;
                    } else {
                        *trigger_apply = true;
                    }
                }
            }
            let display = if is_head {
                format!("* {name}")
            } else {
                name.to_string()
            };
            let active_lbl = is_selected_single
                || (is_head && self.parity.log_branch_scope == LogBranchScope::CurrentBranch);
            if ui.selectable_label(active_lbl, display).clicked() {
                if is_head {
                    self.parity.log_branch_scope = LogBranchScope::CurrentBranch;
                    self.parity.log_visible_branches.clear();
                    *trigger_clear_branches = true;
                } else {
                    self.parity.log_branch_scope = LogBranchScope::SelectedBranches;
                    self.parity.log_visible_branches.clear();
                    self.parity.log_visible_branches.insert(name.to_string());
                    *trigger_apply = true;
                }
                ui.close_menu();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cg_git::BranchInfo;
    use std::collections::HashSet;

    #[test]
    fn default_scope_is_current_branch_and_detached_head_never_renders_sentinel() {
        let mut app = CleverGitApp::new_for_test(cg_core::WorkspaceConfig::default());
        assert_eq!(app.parity.log_branch_scope, LogBranchScope::CurrentBranch);

        app.snapshot.is_detached_head = true;
        app.snapshot.head_branch = "(detached)".to_string();
        let ctx = egui::Context::default();
        let mut trigger_apply = false;
        let mut trigger_clear = false;
        let out = ctx.run(Default::default(), |c| {
            egui::CentralPanel::default().show(c, |ui| {
                app.render_log_toolbar_branch_menu(ui, &mut trigger_apply, &mut trigger_clear);
            });
        });
        assert!(!app.parity.log_visible_branches.contains("(detached)"));
        let expected_lbl = format!("{}: HEAD", app.config.i18n().log_visible_branches);
        assert_eq!(app.log_branch_selector_button_label(), expected_lbl);

        let mut btn_center = None;
        for cs in &out.shapes {
            if let egui::epaint::Shape::Text(ts) = &cs.shape
                && ts.galley.text() == expected_lbl
            {
                btn_center = Some(ts.pos + ts.galley.rect.center().to_vec2());
            }
        }
        let btn_pos = btn_center.expect("branch menu button must be rendered");
        let click_in = |p: egui::Pos2, pressed: bool| egui::RawInput {
            events: vec![
                egui::Event::PointerMoved(p),
                egui::Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        let _ = ctx.run(click_in(btn_pos, true), |c| {
            egui::CentralPanel::default().show(c, |ui| {
                app.render_log_toolbar_branch_menu(ui, &mut trigger_apply, &mut trigger_clear);
            });
        });
        let _ = ctx.run(click_in(btn_pos, false), |c| {
            egui::CentralPanel::default().show(c, |ui| {
                app.render_log_toolbar_branch_menu(ui, &mut trigger_apply, &mut trigger_clear);
            });
        });
        let menu_out = ctx.run(Default::default(), |c| {
            egui::CentralPanel::default().show(c, |ui| {
                app.render_log_toolbar_branch_menu(ui, &mut trigger_apply, &mut trigger_clear);
            });
        });

        let all_lbl = app.config.i18n().log_branch_all;
        let mut all_center = None;
        for cs in &menu_out.shapes {
            if let egui::epaint::Shape::Text(ts) = &cs.shape {
                let txt = ts.galley.text();
                assert!(!txt.contains("(detached)"), "menu must never render (detached)");
                if txt == all_lbl {
                    all_center = Some(ts.pos + ts.galley.rect.center().to_vec2());
                }
            }
        }
        let all_pos = all_center.expect("All Branches (--all) option must be rendered");
        let _ = ctx.run(click_in(all_pos, true), |c| {
            egui::CentralPanel::default().show(c, |ui| {
                app.render_log_toolbar_branch_menu(ui, &mut trigger_apply, &mut trigger_clear);
            });
        });
        let _ = ctx.run(click_in(all_pos, false), |c| {
            egui::CentralPanel::default().show(c, |ui| {
                app.render_log_toolbar_branch_menu(ui, &mut trigger_apply, &mut trigger_clear);
            });
        });
        assert!(trigger_apply);
        assert_eq!(app.parity.log_branch_scope, LogBranchScope::AllBranches);
    }

    #[test]
    fn switching_to_another_branch_sets_selected_scope_without_20_branch_cap() {
        let mut app = CleverGitApp::new_for_test(cg_core::WorkspaceConfig::default());
        app.snapshot.head_branch = "main".to_string();
        for idx in 0..30 {
            app.snapshot.branches_local.push(BranchInfo {
                name: format!("feature/br-{idx:02}"),
                full_ref: format!("refs/heads/feature/br-{idx:02}"),
                is_current: false,
                is_remote: false,
                upstream: None,
                ahead: 0,
                behind: 0,
                head_oid: "12345678".to_string(),
                last_subject: "work".to_string(),
            });
        }
        let prefix = app.config.i18n().log_visible_branches;
        assert_eq!(
            app.log_branch_selector_button_label(),
            format!("{prefix}: main")
        );

        app.parity.log_branch_scope = LogBranchScope::SelectedBranches;
        let mut set = HashSet::new();
        set.insert("feature/br-28".to_string());
        app.parity.log_visible_branches = set;
        assert_eq!(
            app.log_branch_selector_button_label(),
            format!("{prefix}: feature/br-28")
        );

        let opts = app.parity.log_query.build_query_options(
            "",
            "",
            app.parity.log_branch_scope,
            &app.parity.log_visible_branches,
            Some(300),
            0,
        );
        assert_eq!(opts.rev_args, vec!["feature/br-28".to_string()]);
    }
}
