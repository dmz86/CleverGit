use std::collections::HashSet;

use cg_git::CommitQueryOptions;
use cg_graph::CommitGraphLayout;
use eframe::egui::{self, RichText, Sense, Vec2};

use crate::app::CleverGitApp;
use crate::icons::{UtilityIconKind, paint_utility_icon};
use crate::theme::to_color32;
use crate::worker::parity_jobs::ParityJobOp;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum LogPickaxeMode {
    #[default]
    Literal,
    Regex,
}

#[derive(Default)]
pub(crate) struct LogHistoryQueryState {
    pub(crate) pickaxe_query: String,
    pub(crate) pickaxe_mode: LogPickaxeMode,
    pub(crate) since_input: String,
    pub(crate) until_input: String,
    pub(crate) query_error: Option<String>,
    pub(crate) filtered_layout: Option<CommitGraphLayout>,
    pub(crate) filtered_has_more: bool,
    pub(crate) repo_total_commits: Option<usize>,
    pub(crate) loading_more: bool,
    pub(crate) all_commits_loaded: bool,
    pub(crate) filtered_generation: u64,
}

impl LogHistoryQueryState {
    pub(crate) fn reset_for_repo_switch(&mut self) {
        self.query_error = None;
        self.filtered_layout = None;
        self.filtered_has_more = false;
        self.repo_total_commits = None;
        self.loading_more = false;
        self.all_commits_loaded = false;
        self.filtered_generation = self.filtered_generation.wrapping_add(1);
    }

    pub(crate) fn has_active_server_filters(
        &self,
        author: &str,
        path: &str,
        visible_branches: &HashSet<String>,
    ) -> bool {
        !self.pickaxe_query.trim().is_empty()
            || !self.since_input.trim().is_empty()
            || !self.until_input.trim().is_empty()
            || !author.trim().is_empty()
            || !path.trim().is_empty()
            || !visible_branches.is_empty()
    }

    pub(crate) fn build_query_options(
        &self,
        author: &str,
        path: &str,
        visible_branches: &HashSet<String>,
        limit: Option<usize>,
        skip: usize,
    ) -> CommitQueryOptions {
        let pickaxe_trimmed = self.pickaxe_query.trim();
        let (pickaxe_literal, pickaxe_regex) = if pickaxe_trimmed.is_empty() {
            (None, None)
        } else {
            match self.pickaxe_mode {
                LogPickaxeMode::Literal => (Some(pickaxe_trimmed.to_string()), None),
                LogPickaxeMode::Regex => (None, Some(pickaxe_trimmed.to_string())),
            }
        };
        CommitQueryOptions {
            rev_args: visible_branches.iter().cloned().collect(),
            limit,
            skip,
            author: (!author.trim().is_empty()).then(|| author.trim().to_string()),
            file_path: (!path.trim().is_empty()).then(|| path.trim().to_string()),
            pickaxe_literal,
            pickaxe_regex,
            since: (!self.since_input.trim().is_empty())
                .then(|| self.since_input.trim().to_string()),
            until: (!self.until_input.trim().is_empty())
                .then(|| self.until_input.trim().to_string()),
        }
    }
}

impl CleverGitApp {
    pub(crate) fn render_log_graph_toolbar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.vertical(|ui| {
            self.render_log_toolbar_primary_row(ui, ctx);
            ui.add_space(4.0);
            self.render_log_toolbar_pickaxe_date_row(ui, ctx);
        });
    }

    fn render_log_toolbar_primary_row(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let avail_w = ui.available_width();
        let search_w = (avail_w * 0.24).clamp(110.0, 220.0);
        let regex_w = (avail_w * 0.20).clamp(100.0, 220.0);
        let filter_w = (avail_w * 0.13).clamp(76.0, 130.0);
        let bg = to_color32(self.palette.bg_primary);
        let mut trigger_apply = false;
        let mut trigger_clear_branches = false;

        ui.horizontal_wrapped(|ui| {
            let (ic_r, _) = ui.allocate_exact_size(Vec2::new(14.0, 16.0), Sense::hover());
            paint_utility_icon(
                ui.painter(),
                ic_r.center(),
                12.0,
                UtilityIconKind::Search,
                to_color32(self.palette.text_muted),
                bg,
            );
            ui.label(RichText::new(tr.log_filter_commits).strong());
            let mut search_te = egui::TextEdit::singleline(&mut self.selection.log_search_query)
                .hint_text(tr.log_search_hint)
                .desired_width(search_w);
            if !self.caches.log_filter.regex_valid {
                search_te = search_te.text_color(to_color32(self.palette.diff_del_fg));
            }
            let search_resp = ui.add(search_te);
            if !self.caches.log_filter.regex_valid {
                search_resp.on_hover_text(tr.files_invalid_regex);
            }
            if !self.selection.log_search_query.is_empty() && ui.small_button(tr.log_clear).clicked()
            {
                self.selection.log_search_query.clear();
            }

            ui.separator();
            ui.label(
                RichText::new(tr.log_ref_grouping)
                    .size(12.0)
                    .color(to_color32(self.palette.text_muted)),
            );
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.config.ref_group_spec).desired_width(regex_w),
            );
            if resp.changed() {
                let rules = self
                    .caches
                    .ref_group_spec
                    .get_or_compile(&self.config.ref_group_spec)
                    .to_vec();
                self.graph_layout =
                    CommitGraphLayout::build_with_rules(&self.snapshot.commits, &rules);
                if let Some(filtered) = self.parity.log_filtered_commits.as_ref() {
                    self.parity.log_query.filtered_layout =
                        Some(CommitGraphLayout::build_with_rules(filtered, &rules));
                }
                self.mark_config_dirty(ctx);
            }

            let author_resp = ui.add(
                egui::TextEdit::singleline(&mut self.parity.log_author_filter)
                    .hint_text(tr.log_filter_author)
                    .desired_width(filter_w),
            );
            let path_resp = ui.add(
                egui::TextEdit::singleline(&mut self.parity.log_path_filter)
                    .hint_text(tr.log_filter_path)
                    .desired_width(filter_w),
            );
            if (author_resp.has_focus()
                || author_resp.lost_focus()
                || path_resp.has_focus()
                || path_resp.lost_focus())
                && ui.input(|i| i.key_pressed(egui::Key::Enter))
            {
                trigger_apply = true;
            }

            self.render_log_toolbar_branch_menu(ui, &mut trigger_apply, &mut trigger_clear_branches);

            if ui
                .selectable_label(self.parity.show_overlap_column, tr.log_col_overlap)
                .clicked()
            {
                self.parity.show_overlap_column = !self.parity.show_overlap_column;
            }
        });

        if trigger_clear_branches {
            if self.parity.log_query.has_active_server_filters(
                &self.parity.log_author_filter,
                &self.parity.log_path_filter,
                &self.parity.log_visible_branches,
            ) {
                self.apply_log_history_filters(ctx);
            } else {
                self.parity.log_filtered_commits = None;
                self.parity.log_query.filtered_layout = None;
                self.parity.log_query.filtered_has_more = false;
                self.parity.log_query.loading_more = false;
                self.parity.log_query.query_error = None;
                self.parity.log_query.filtered_generation =
                    self.parity.log_query.filtered_generation.wrapping_add(1);
                self.caches.bump_snapshot();
            }
        } else if trigger_apply {
            self.apply_log_history_filters(ctx);
        }
    }

    fn render_log_toolbar_branch_menu(
        &mut self,
        ui: &mut egui::Ui,
        trigger_apply: &mut bool,
        trigger_clear_branches: &mut bool,
    ) {
        let tr = self.config.i18n();
        let br_count = self.parity.log_visible_branches.len();
        let br_lbl = if br_count == 0 {
            format!("{} (All)", tr.log_visible_branches)
        } else {
            format!("{} ({br_count})", tr.log_visible_branches)
        };
        ui.menu_button(br_lbl, |ui| {
            if ui.button("Show All Branches").clicked() {
                self.parity.log_visible_branches.clear();
                *trigger_clear_branches = true;
                ui.close_menu();
            }
            let current_target = if self.snapshot.is_detached_head {
                Some(("HEAD", "HEAD"))
            } else if !self.snapshot.head_branch.is_empty() {
                Some((
                    self.snapshot.head_branch.as_str(),
                    self.snapshot.head_branch.as_str(),
                ))
            } else {
                None
            };
            if let Some((label_ref, git_ref)) = current_target
                && ui.button(format!("Current Only ({label_ref})")).clicked()
            {
                self.parity.log_visible_branches.clear();
                self.parity
                    .log_visible_branches
                    .insert(git_ref.to_string());
                *trigger_apply = true;
                ui.close_menu();
            }
            ui.separator();
            let local_names: Vec<String> = self
                .snapshot
                .branches_local
                .iter()
                .take(20)
                .map(|b| b.name.clone())
                .collect();
            for name in local_names {
                let mut checked = self.parity.log_visible_branches.contains(&name);
                if ui.checkbox(&mut checked, &name).changed() {
                    if checked {
                        self.parity.log_visible_branches.insert(name);
                    } else {
                        self.parity.log_visible_branches.remove(&name);
                    }
                    *trigger_apply = true;
                }
            }
        });
    }

    fn render_log_toolbar_pickaxe_date_row(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let avail_w = ui.available_width();
        let pickaxe_w = (avail_w * 0.22).clamp(110.0, 240.0);
        let date_w = (avail_w * 0.13).clamp(90.0, 138.0);
        let mut do_apply = false;
        let mut do_clear = false;

        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(tr.log_pickaxe_label)
                    .size(12.0)
                    .color(to_color32(self.palette.text_muted)),
            );
            let mode_lit = self.parity.log_query.pickaxe_mode == LogPickaxeMode::Literal;
            if ui
                .selectable_label(mode_lit, tr.log_pickaxe_mode_literal)
                .clicked()
            {
                self.parity.log_query.pickaxe_mode = LogPickaxeMode::Literal;
            }
            if ui
                .selectable_label(!mode_lit, tr.log_pickaxe_mode_regex)
                .clicked()
            {
                self.parity.log_query.pickaxe_mode = LogPickaxeMode::Regex;
            }

            let mut pick_te =
                egui::TextEdit::singleline(&mut self.parity.log_query.pickaxe_query)
                    .hint_text(tr.log_pickaxe_hint)
                    .desired_width(pickaxe_w);
            if self.parity.log_query.query_error.is_some() {
                pick_te = pick_te.text_color(to_color32(self.palette.diff_del_fg));
            }
            let pick_resp = ui.add(pick_te);
            let since_resp = ui.add(
                egui::TextEdit::singleline(&mut self.parity.log_query.since_input)
                    .hint_text(tr.log_date_since_hint)
                    .desired_width(date_w),
            );
            let until_resp = ui.add(
                egui::TextEdit::singleline(&mut self.parity.log_query.until_input)
                    .hint_text(tr.log_date_until_hint)
                    .desired_width(date_w),
            );
            if (pick_resp.lost_focus() || since_resp.lost_focus() || until_resp.lost_focus())
                && ui.input(|i| i.key_pressed(egui::Key::Enter))
            {
                do_apply = true;
            }

            if ui.button(tr.log_apply_filters).clicked() {
                do_apply = true;
            }
            let any_active = self.parity.log_filtered_commits.is_some()
                || self.parity.log_query.has_active_server_filters(
                    &self.parity.log_author_filter,
                    &self.parity.log_path_filter,
                    &self.parity.log_visible_branches,
                );
            if any_active && ui.small_button(tr.log_clear).clicked() {
                do_clear = true;
            }
            if let Some(err) = self.parity.log_query.query_error.as_ref() {
                ui.label(
                    RichText::new(err)
                        .size(11.5)
                        .color(to_color32(self.palette.diff_del_fg)),
                );
            }
        });

        if do_clear {
            self.clear_log_history_filters();
        } else if do_apply {
            self.apply_log_history_filters(ctx);
        }
    }

    pub(crate) fn apply_log_history_filters(&mut self, ctx: &egui::Context) {
        if !self.parity.log_query.has_active_server_filters(
            &self.parity.log_author_filter,
            &self.parity.log_path_filter,
            &self.parity.log_visible_branches,
        ) {
            self.parity.log_filtered_commits = None;
            self.parity.log_query.filtered_layout = None;
            self.parity.log_query.filtered_has_more = false;
            self.parity.log_query.loading_more = false;
            self.parity.log_query.query_error = None;
            self.parity.log_query.filtered_generation =
                self.parity.log_query.filtered_generation.wrapping_add(1);
            self.caches.bump_snapshot();
            return;
        }
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        let opts = self.parity.log_query.build_query_options(
            &self.parity.log_author_filter,
            &self.parity.log_path_filter,
            &self.parity.log_visible_branches,
            Some(300),
            0,
        );
        self.parity.log_query.filtered_generation =
            self.parity.log_query.filtered_generation.wrapping_add(1);
        let generation = self.parity.log_query.filtered_generation;
        self.parity.log_query.loading_more = true;
        self.parity.log_query.query_error = None;
        let label = self.config.i18n().log_apply_filters;
        self.dispatch_parity_job(
            ctx,
            label,
            ParityJobOp::LoadQueryLog {
                repo,
                opts,
                append: false,
                for_filtered: true,
                generation,
            },
        );
    }

    pub(crate) fn clear_log_history_filters(&mut self) {
        self.parity.log_author_filter.clear();
        self.parity.log_path_filter.clear();
        self.parity.log_visible_branches.clear();
        self.parity.log_filtered_commits = None;
        self.parity.log_query.pickaxe_query.clear();
        self.parity.log_query.since_input.clear();
        self.parity.log_query.until_input.clear();
        self.parity.log_query.query_error = None;
        self.parity.log_query.filtered_layout = None;
        self.parity.log_query.filtered_has_more = false;
        self.parity.log_query.loading_more = false;
        self.parity.log_query.filtered_generation =
            self.parity.log_query.filtered_generation.wrapping_add(1);
        self.caches.bump_snapshot();
    }

    pub(crate) fn load_more_log_commits(&mut self, ctx: &egui::Context, load_all: bool) {
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        if self.parity.log_query.loading_more {
            return;
        }
        let limit = if load_all { None } else { Some(500) };
        let is_filtered = self.parity.log_filtered_commits.is_some();
        let skip = if let Some(filtered) = self.parity.log_filtered_commits.as_ref() {
            filtered.len()
        } else {
            self.snapshot.commits.len()
        };
        let opts = if is_filtered {
            self.parity.log_query.build_query_options(
                &self.parity.log_author_filter,
                &self.parity.log_path_filter,
                &self.parity.log_visible_branches,
                limit,
                skip,
            )
        } else {
            CommitQueryOptions {
                limit,
                skip,
                ..Default::default()
            }
        };
        if !is_filtered && !load_all {
            self.selection.log_max_commits = self.snapshot.commits.len().saturating_add(500);
        }
        let generation = if is_filtered {
            self.parity.log_query.filtered_generation =
                self.parity.log_query.filtered_generation.wrapping_add(1);
            self.parity.log_query.filtered_generation
        } else {
            0
        };
        self.parity.log_query.loading_more = true;
        let tr = self.config.i18n();
        let label = if load_all {
            tr.log_load_all
        } else {
            tr.log_load_more_500
        };
        self.dispatch_parity_job(
            ctx,
            label,
            ParityJobOp::LoadQueryLog {
                repo,
                opts,
                append: true,
                for_filtered: is_filtered,
                generation,
            },
        );
    }

    pub(crate) fn render_log_pagination_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.config.i18n();
        let is_filtered = self.parity.log_filtered_commits.is_some();
        let loaded = self
            .parity
            .log_filtered_commits
            .as_ref()
            .map_or(self.snapshot.commits.len(), Vec::len);
        let has_more = if is_filtered {
            self.parity.log_query.filtered_has_more
        } else if self.parity.log_query.all_commits_loaded {
            false
        } else if let Some(total) = self.parity.log_query.repo_total_commits {
            loaded < total
        } else {
            loaded >= self.selection.log_max_commits
        };
        let count_text = if !is_filtered
            && let Some(total) = self.parity.log_query.repo_total_commits
        {
            format!("{} {loaded} / {total}", tr.log_loaded_count)
        } else {
            format!("{} {loaded}", tr.log_loaded_count)
        };
        let loading = self.parity.log_query.loading_more;

        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(
                RichText::new(count_text)
                    .size(11.5)
                    .color(to_color32(self.palette.text_muted)),
            );
            if has_more {
                if ui
                    .add_enabled(!loading, egui::Button::new(tr.log_load_more_500).small())
                    .clicked()
                {
                    self.load_more_log_commits(ctx, false);
                }
                if ui
                    .add_enabled(!loading, egui::Button::new(tr.log_load_all).small())
                    .clicked()
                {
                    self.load_more_log_commits(ctx, true);
                }
                if loading {
                    ui.spinner();
                }
            } else if loaded > 0 {
                ui.label(
                    RichText::new(tr.log_all_loaded)
                        .size(11.5)
                        .color(to_color32(self.palette.text_muted)),
                );
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_query_options_switches_literal_vs_regex_and_trims_dates() {
        let mut st = LogHistoryQueryState {
            pickaxe_query: "  MAGIC_TOKEN  ".to_string(),
            pickaxe_mode: LogPickaxeMode::Literal,
            since_input: " 2025-01-01 ".to_string(),
            until_input: " 2025-12-31 ".to_string(),
            ..Default::default()
        };
        let mut branches = HashSet::new();
        branches.insert("main".to_string());

        let lit = st.build_query_options(" Alice ", " src/lib.rs ", &branches, Some(300), 0);
        assert_eq!(lit.pickaxe_literal.as_deref(), Some("MAGIC_TOKEN"));
        assert_eq!(lit.pickaxe_regex, None);
        assert_eq!(lit.since.as_deref(), Some("2025-01-01"));
        assert_eq!(lit.until.as_deref(), Some("2025-12-31"));
        assert_eq!(lit.author.as_deref(), Some("Alice"));
        assert_eq!(lit.file_path.as_deref(), Some("src/lib.rs"));
        assert_eq!(lit.rev_args, vec!["main".to_string()]);
        assert_eq!(lit.limit, Some(300));
        assert_eq!(lit.skip, 0);

        st.pickaxe_mode = LogPickaxeMode::Regex;
        let rx = st.build_query_options("", "", &HashSet::new(), None, 300);
        assert_eq!(rx.pickaxe_literal, None);
        assert_eq!(rx.pickaxe_regex.as_deref(), Some("MAGIC_TOKEN"));
        assert_eq!(rx.limit, None);
        assert_eq!(rx.skip, 300);
    }

    #[test]
    fn has_active_server_filters_and_reset_work() {
        let mut st = LogHistoryQueryState::default();
        let empty = HashSet::new();
        assert!(!st.has_active_server_filters("", "", &empty));

        st.since_input = "2025-01-01".to_string();
        assert!(st.has_active_server_filters("", "", &empty));

        st.since_input.clear();
        st.pickaxe_query = "needle".to_string();
        assert!(st.has_active_server_filters("", "", &empty));

        st.query_error = Some("bad regex".to_string());
        st.repo_total_commits = Some(650);
        st.all_commits_loaded = true;
        st.loading_more = true;
        st.reset_for_repo_switch();
        assert!(st.query_error.is_none());
        assert_eq!(st.repo_total_commits, None);
        assert!(!st.all_commits_loaded);
        assert!(!st.loading_more);
    }

    #[test]
    fn stale_query_log_loaded_response_is_dropped_by_generation() {
        use crate::worker::parity_jobs::ParityJobOutput;
        use std::path::PathBuf;

        let repo = PathBuf::from("/tmp/cg-stale-query-gen");
        let cfg = cg_core::WorkspaceConfig {
            active_repo_path: Some(repo.clone()),
            ..Default::default()
        };
        let mut app = CleverGitApp::new_for_test(cfg);
        app.parity.log_query.filtered_generation = 2;
        app.parity.log_query.loading_more = true;

        let mk_commit = |oid: &str, subject: &str| cg_git::CommitNode {
            oid: oid.to_string(),
            short_oid: oid[..7].to_string(),
            parents: Vec::new(),
            author_name: "Dev".to_string(),
            author_email: "dev@example.com".to_string(),
            timestamp: 1_700_000_000,
            date_relative: "now".to_string(),
            subject: subject.to_string(),
            body: String::new(),
            refs: Vec::new(),
            is_head: false,
            is_unpushed: false,
            is_signed: false,
        };

        // Stale response (generation 1 != 2) must be dropped without touching filtered commits or clearing loading_more.
        app.handle_parity_history_output(ParityJobOutput::QueryLogLoaded {
            repo: repo.clone(),
            opts_limit: Some(300),
            append: false,
            for_filtered: true,
            generation: 1,
            result: Ok(vec![mk_commit(
                "1111111111111111111111111111111111111111",
                "stale",
            )]),
        });
        assert!(app.parity.log_filtered_commits.is_none());
        assert!(app.parity.log_query.filtered_layout.is_none());
        assert!(app.parity.log_query.loading_more);

        // Current generation (2) populates log_filtered_commits and clears loading_more.
        app.handle_parity_history_output(ParityJobOutput::QueryLogLoaded {
            repo,
            opts_limit: Some(300),
            append: false,
            for_filtered: true,
            generation: 2,
            result: Ok(vec![mk_commit(
                "2222222222222222222222222222222222222222",
                "fresh",
            )]),
        });
        let filtered = app
            .parity
            .log_filtered_commits
            .as_ref()
            .expect("fresh filtered commits");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].subject, "fresh");
        assert!(app.parity.log_query.filtered_layout.is_some());
        assert!(!app.parity.log_query.loading_more);
    }

    #[test]
    fn detached_head_branch_menu_never_inserts_detached_sentinel() {
        let mut app = CleverGitApp::new_for_test(cg_core::WorkspaceConfig::default());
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
        assert!(!trigger_apply && !trigger_clear);

        // Open the branch filter menu and click "Current Only (HEAD)"
        let mut btn_center = None;
        let expected_lbl = format!("{} (All)", app.config.i18n().log_visible_branches);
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
        let mut item_center = None;
        let mut saw_detached = false;
        for cs in &menu_out.shapes {
            if let egui::epaint::Shape::Text(ts) = &cs.shape {
                let txt = ts.galley.text();
                if txt.contains("(detached)") {
                    saw_detached = true;
                }
                if txt == "Current Only (HEAD)" {
                    item_center = Some(ts.pos + ts.galley.rect.center().to_vec2());
                }
            }
        }
        assert!(!saw_detached, "menu must never render (detached)");
        let item_pos = item_center.expect("Current Only (HEAD) button must be rendered");
        let _ = ctx.run(click_in(item_pos, true), |c| {
            egui::CentralPanel::default().show(c, |ui| {
                app.render_log_toolbar_branch_menu(ui, &mut trigger_apply, &mut trigger_clear);
            });
        });
        let _ = ctx.run(click_in(item_pos, false), |c| {
            egui::CentralPanel::default().show(c, |ui| {
                app.render_log_toolbar_branch_menu(ui, &mut trigger_apply, &mut trigger_clear);
            });
        });
        assert!(trigger_apply);
        assert!(app.parity.log_visible_branches.contains("HEAD"));
        assert!(!app.parity.log_visible_branches.contains("(detached)"));
    }
}
