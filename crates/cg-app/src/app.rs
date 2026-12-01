use std::path::PathBuf;

use cg_core::{ThemePalette, WindowPerspective, WorkspaceConfig};
use cg_git::{GitEngine, RepositorySnapshot};
use cg_graph::CommitGraphLayout;
use eframe::egui::{self, Align, Layout, Pos2, Rect, Sense, Vec2};

use crate::state::caches::CgUiCaches;
use crate::state::selection::SelectionState;
use crate::state::{
    CloneWizardState, ConflictSolverState, GitUndoStack, HostingPrState, ModalState,
    ParityExtensionsState, TileRow, WorkspaceLayoutState,
};
use crate::theme::palette::to_color32;
use crate::worker::{AutoFetchManager, ConfigSaveManager, FsWatcher, JobScheduler};

pub(crate) fn left_sidebar_visible_for_perspective(perspective: WindowPerspective) -> bool {
    matches!(
        perspective,
        WindowPerspective::WorkingTree | WindowPerspective::Standard | WindowPerspective::LogGraph
    )
}

pub struct CleverGitApp {
    pub config: WorkspaceConfig,
    pub palette: ThemePalette,
    pub engine: GitEngine,
    pub snapshot: RepositorySnapshot,
    pub graph_layout: CommitGraphLayout,

    pub(crate) jobs: JobScheduler,
    pub(crate) auto_fetch: AutoFetchManager,
    pub(crate) fs_watcher: Option<FsWatcher>,
    pub(crate) config_saver: ConfigSaveManager,
    pub(crate) caches: CgUiCaches,

    pub(crate) selection: SelectionState,
    pub(crate) layout_state: WorkspaceLayoutState,
    pub(crate) conflict: ConflictSolverState,
    pub(crate) hosting_ui: HostingPrState,
    pub(crate) clone_wizard: CloneWizardState,
    pub(crate) modals: ModalState,
    pub(crate) parity: ParityExtensionsState,
    pub(crate) undo_stack: GitUndoStack,
}

impl CleverGitApp {
    #[allow(dead_code)]
    pub fn default_wt_tile_rows() -> Vec<TileRow> {
        WorkspaceLayoutState::default_wt_tile_rows()
    }

    #[allow(dead_code)]
    pub fn default_std_tile_rows() -> Vec<TileRow> {
        WorkspaceLayoutState::default_std_tile_rows()
    }

    #[allow(dead_code)]
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self::new_with_config(cc, WorkspaceConfig::load())
    }

    pub fn new_with_config(cc: &eframe::CreationContext<'_>, config: WorkspaceConfig) -> Self {
        Self::new_with_config_and_cli(cc, config, None)
    }

    pub fn new_with_config_and_cli(
        cc: &eframe::CreationContext<'_>,
        mut config: WorkspaceConfig,
        cli_invalid_path: Option<PathBuf>,
    ) -> Self {
        crate::theme::fonts::setup_cjk_fonts(&cc.egui_ctx);
        egui_extras::install_image_loaders(&cc.egui_ctx);
        cc.egui_ctx
            .options_mut(|o| o.zoom_with_keyboard = false);

        if let Some(ref active) = config.active_repo_path
            && !active.is_dir()
        {
            config.active_repo_path = config
                .repositories
                .iter()
                .find(|r| r.path.is_dir())
                .map(|r| r.path.clone());
        } else if !config.repositories.is_empty() && config.active_repo_path.is_none() {
            config.active_repo_path = config
                .repositories
                .iter()
                .find(|r| r.path.is_dir())
                .map(|r| r.path.clone());
        }

        let resolved_lang = config.language.resolve();
        let tr = config.i18n();
        let (initial_toast, initial_toast_is_error) = if let Some(bad_path) = cli_invalid_path {
            (
                format!("{}: {}", tr.err_cli_invalid_repo, bad_path.display()),
                true,
            )
        } else {
            (
                format!(
                    "{} {} [{}]",
                    tr.status_ready_lang,
                    resolved_lang.native_name(),
                    resolved_lang.code()
                ),
                false,
            )
        };

        let mut app = Self::build_initial_state(
            config,
            initial_toast,
            initial_toast_is_error,
            Some(cc.egui_ctx.clone()),
            ConfigSaveManager::new(),
        );
        app.apply_theme(&cc.egui_ctx);
        crate::theme::apply_ui_zoom(&cc.egui_ctx, app.config.ui_zoom);

        if app.config.repositories.is_empty() {
            #[cfg(feature = "demo")]
            {
                let candidate_roots: Vec<PathBuf> = [
                    dirs::document_dir().map(|d| d.join("Projects")),
                    dirs::home_dir().map(|h| h.join("Projects")),
                ]
                .into_iter()
                .flatten()
                .collect();
                let demo_sample_repo = Some(
                    dirs::data_local_dir()
                        .unwrap_or_else(std::env::temp_dir)
                        .join("clevergit")
                        .join("sample-repo"),
                );
                app.jobs.dispatch_startup_discover(
                    &cc.egui_ctx,
                    candidate_roots,
                    demo_sample_repo,
                );
            }
        } else {
            if let Some(repo) = app.config.active_repo_path.clone() {
                if let Some(cached) = crate::state::snapshot_cache::load_cached_snapshot(&repo) {
                    let rules = app.compiled_ref_rules();
                    let layout = CommitGraphLayout::build_with_rules(&cached.commits, &rules);
                    app.snapshot = cached;
                    app.graph_layout = layout;
                    app.caches.bump_snapshot();
                }
                app.watch_active_repo(&repo);
            }
            app.request_refresh_repository(&cc.egui_ctx);
        }
        if app.config.ai.provider == cg_core::AiProviderKind::GeminiAgy {
            app.spawn_fetch_agy_models(&cc.egui_ctx, false);
        }
        app
    }

    #[cfg(test)]
    pub(crate) fn new_for_test(config: WorkspaceConfig) -> Self {
        let test_cfg_path = std::env::temp_dir().join(format!(
            "clevergit_test_cfg_{}_{}.json",
            std::process::id(),
            crate::state::caches::stable_hash(&std::time::Instant::now())
        ));
        Self::build_initial_state(
            config,
            String::new(),
            false,
            None,
            ConfigSaveManager::new_for_test(test_cfg_path, std::time::Duration::from_millis(400)),
        )
    }

    fn build_initial_state(
        config: WorkspaceConfig,
        initial_toast: String,
        initial_toast_is_error: bool,
        egui_ctx_for_watcher: Option<egui::Context>,
        config_saver: ConfigSaveManager,
    ) -> Self {
        let palette = if config.dark_mode {
            ThemePalette::dark()
        } else {
            ThemePalette::light()
        };

        let fs_watcher = egui_ctx_for_watcher.and_then(|ctx| FsWatcher::new(ctx).ok());
        let suppress_handle = fs_watcher
            .as_ref()
            .map(FsWatcher::suppress_handle)
            .unwrap_or_else(|| std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)));
        let mut jobs = JobScheduler::new(suppress_handle);
        jobs.lang = config.language.resolve();

        let selection = SelectionState::from_config(&config);
        let layout_state = WorkspaceLayoutState::from_config(&config);
        let conflict = ConflictSolverState::from_config(&config);
        let hosting_ui = HostingPrState::default();
        let clone_wizard = CloneWizardState::default();
        let modals = ModalState::new(initial_toast, initial_toast_is_error);
        let parity = ParityExtensionsState::from_config(&config);

        Self {
            config,
            palette,
            engine: GitEngine::new(),
            snapshot: RepositorySnapshot::default(),
            graph_layout: CommitGraphLayout::default(),
            jobs,
            auto_fetch: AutoFetchManager::new(),
            fs_watcher,
            config_saver,
            caches: CgUiCaches::default(),
            selection,
            layout_state,
            conflict,
            hosting_ui,
            clone_wizard,
            modals,
            parity,
            undo_stack: GitUndoStack::default(),
        }
    }

    pub(crate) fn report_engine_ok(&mut self, msg: impl Into<String>) {
        self.modals.status_toast = msg.into();
        self.modals.toast_is_error = false;
    }

    pub(crate) fn report_engine_error(&mut self, action: &str, err: impl std::fmt::Display) {
        let tr = self.config.i18n();
        self.modals.status_toast = format!("{action} {}: {err}", tr.status_failed_suffix);
        self.modals.toast_is_error = true;
    }

    pub(crate) fn mark_config_dirty(&mut self, ctx: &egui::Context) {
        self.config_saver.mark_dirty(ctx);
    }

    pub(crate) fn save_config_async(&mut self) {
        self.sync_layout_to_config();
        self.config_saver.save_now_async(self.config.clone());
    }

    pub(crate) fn select_or_insert_repo_async(&mut self, path: &std::path::Path) {
        let canonical = self.config.select_or_insert_repository_in_memory(path);
        self.layout_state.expanded_repos.insert(canonical);
        self.save_config_async();
    }

    pub(crate) fn watch_active_repo(&mut self, repo: &std::path::Path) {
        if let Some(watcher) = &self.fs_watcher
            && let Err(err) = watcher.watch_repo(repo)
        {
            let tr = self.config.i18n();
            self.report_engine_error(tr.err_file_watcher, err);
        }
    }

    pub(crate) fn switch_active_repo(&mut self, ctx: &egui::Context, repo: PathBuf) {
        if let Some(prev) = self.config.active_repo_path.clone() {
            self.selection.save_commit_draft(&prev);
            // Cache outgoing tab snapshot for 0ms multi-tab switching
            if !self.snapshot.root_path.as_os_str().is_empty() {
                self.parity
                    .tab_snapshots
                    .insert(prev, (self.snapshot.clone(), self.graph_layout.clone()));
            }
        }
        if !self.config.open_repo_tabs.contains(&repo) {
            self.config.open_repo_tabs.push(repo.clone());
        }
        self.config.active_repo_path = Some(repo.clone());
        self.save_config_async();
        self.layout_state.selected_directory = None;
        self.selection.reset_for_repo_switch();
        self.selection.restore_commit_draft(&repo);
        self.conflict.reset_for_repo_switch();
        self.hosting_ui.reset_for_repo_switch();
        self.modals.reset_for_repo_switch();
        self.parity.reset_for_repo_switch();
        self.undo_stack.clear();
        if let Some((cached_snap, cached_layout)) = self.parity.tab_snapshots.get(&repo).cloned() {
            self.snapshot = cached_snap;
            self.graph_layout = cached_layout;
        } else if let Some(cached) = crate::state::snapshot_cache::load_cached_snapshot(&repo) {
            let rules = self.compiled_ref_rules();
            let layout = CommitGraphLayout::build_with_rules(&cached.commits, &rules);
            self.snapshot = cached;
            self.graph_layout = layout;
        }
        self.caches.bump_snapshot();
        self.caches.bump_diff();
        self.caches.bump_commit_diff();
        self.caches.bump_deepgit();
        self.jobs.advance_repo_generation();
        self.auto_fetch.reset_timer();
        self.watch_active_repo(&repo);
        self.request_refresh_repository(ctx);
    }

    pub(crate) fn set_ui_zoom(&mut self, ctx: &egui::Context, zoom: f32) {
        let clamped = if zoom.is_finite() {
            ((zoom.clamp(cg_core::MIN_UI_ZOOM, cg_core::MAX_UI_ZOOM)) * 100.0).round() / 100.0
        } else {
            cg_core::DEFAULT_UI_ZOOM
        };
        if (self.config.ui_zoom - clamped).abs() > 0.001 {
            self.config.ui_zoom = clamped;
            self.mark_config_dirty(ctx);
        }
        crate::theme::apply_ui_zoom(ctx, clamped);
    }

    pub(crate) fn is_welcome_screen_active(&self) -> bool {
        self.config.active_repo_path.is_none()
            && self.snapshot.root_path.as_os_str().is_empty()
            && self.snapshot.files.is_empty()
            && self.snapshot.commits.is_empty()
            && self.snapshot.remotes.is_empty()
            && self.selection.blame_entries.is_empty()
            && self.hosting_ui.pull_requests.is_empty()
            && self.conflict.conflict_doc.file_path.is_empty()
    }

    pub(crate) fn compiled_ref_rules(&mut self) -> Vec<cg_core::CompiledRefGroupRule> {
        self.caches
            .ref_group_spec
            .get_or_compile(&self.config.ref_group_spec)
            .to_vec()
    }

    pub(crate) fn append_command_records(&mut self, records: Vec<cg_git::GitCommandRecord>) {
        if records.is_empty() {
            return;
        }
        self.engine.command_log.extend(records);
        const MAX_LOG: usize = 500;
        if self.engine.command_log.len() > MAX_LOG {
            let drain_count = self.engine.command_log.len() - MAX_LOG;
            self.engine.command_log.drain(0..drain_count);
        }
    }

    pub(crate) fn apply_theme(&mut self, ctx: &egui::Context) {
        self.palette = if self.config.dark_mode {
            ThemePalette::dark()
        } else {
            ThemePalette::light()
        };
        crate::theme::apply_theme(ctx, &self.palette);
        self.caches.syntax_jobs.invalidate_all();
    }

    pub(crate) fn sync_layout_to_config(&mut self) {
        self.layout_state.sync_to_config(&mut self.config);
        self.selection.sync_to_config(&mut self.config);
        self.conflict.sync_to_config(&mut self.config);
    }

    pub fn request_refresh_repository(&mut self, ctx: &egui::Context) {
        let Some(repo_path) = self.config.active_repo_path.clone() else {
            return;
        };
        if !repo_path.is_dir() {
            return;
        }
        self.layout_state.expanded_repos.insert(repo_path.clone());
        let rules = self.compiled_ref_rules();
        self.jobs.dispatch_load_snapshot(
            ctx,
            repo_path,
            rules,
            self.selection.log_max_commits,
        );
    }

    fn track_viewport_geometry(&mut self, ctx: &egui::Context) {
        let zoom = if self.config.ui_zoom.is_finite() {
            self.config
                .ui_zoom
                .clamp(cg_core::MIN_UI_ZOOM, cg_core::MAX_UI_ZOOM)
        } else {
            cg_core::DEFAULT_UI_ZOOM
        };
        let (inner_size, outer_pos, maximized) = ctx.input(|i| {
            let vp = i.viewport();
            (
                vp.inner_rect.map(|r| (r.width() * zoom, r.height() * zoom)),
                vp.outer_rect.map(|r| (r.min.x * zoom, r.min.y * zoom)),
                vp.maximized.unwrap_or(self.layout_state.window_maximized),
            )
        });
        self.apply_viewport_geometry(ctx, inner_size, outer_pos, maximized);
    }

    pub(crate) fn apply_viewport_geometry(
        &mut self,
        ctx: &egui::Context,
        inner_size: Option<(f32, f32)>,
        outer_pos: Option<(f32, f32)>,
        maximized: bool,
    ) {
        let mut changed = false;
        if !maximized
            && let Some((w, h)) = inner_size
            && w.is_finite()
            && h.is_finite()
            && w >= 640.0
            && h >= 480.0
            && ((w - self.layout_state.window_width).abs() > 2.0
                || (h - self.layout_state.window_height).abs() > 2.0)
        {
            self.layout_state.window_width = w;
            self.layout_state.window_height = h;
            changed = true;
        }
        if !maximized
            && let Some((x, y)) = outer_pos
            && x.is_finite()
            && y.is_finite()
            && (self.layout_state.window_x != Some(x) || self.layout_state.window_y != Some(y))
        {
            self.layout_state.window_x = Some(x);
            self.layout_state.window_y = Some(y);
            changed = true;
        }
        if maximized != self.layout_state.window_maximized {
            self.layout_state.window_maximized = maximized;
            changed = true;
        }
        if changed {
            self.mark_config_dirty(ctx);
        }
    }

    pub(crate) fn render_obsidian_frame(&mut self, ctx: &egui::Context) {
        self.jobs.lang = self.config.language.resolve();
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("cg_active_lang"), self.config.language));
        self.render_top_bar(ctx);
        self.render_repo_tabs_bar(ctx);
        self.render_status_bar(ctx);
        self.render_activity_rail(ctx);
        self.render_repo_state_banner(ctx);

        let show_welcome = self.is_welcome_screen_active();
        let show_sidebar =
            !show_welcome && left_sidebar_visible_for_perspective(self.config.active_perspective);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(to_color32(self.palette.bg_secondary))
                    .inner_margin(egui::Margin::symmetric(4, 4)),
            )
            .show(ctx, |ui| {
                let full_rect = ui.available_rect_before_wrap();
                ui.allocate_rect(full_rect, Sense::hover());

                if show_welcome {
                    self.render_welcome_screen(ui, full_rect);
                    return;
                }

                if !show_sidebar {
                    self.render_active_perspective_in_rect(ui, full_rect);
                    return;
                }

                let splitter_w = 6.0f32;
                let max_left_w = (full_rect.width() - 360.0).max(160.0);
                self.layout_state.left_sidebar_width =
                    self.layout_state.left_sidebar_width.clamp(160.0, max_left_w);

                let left_rect = Rect::from_min_size(
                    full_rect.min,
                    Vec2::new(self.layout_state.left_sidebar_width, full_rect.height()),
                );
                let v_split_rect = Rect::from_min_size(
                    Pos2::new(left_rect.right(), full_rect.top()),
                    Vec2::new(splitter_w, full_rect.height()),
                );
                let right_rect = Rect::from_min_max(
                    Pos2::new(v_split_rect.right(), full_rect.top()),
                    full_rect.max,
                );

                self.render_left_sidebar_in_rect(ui, left_rect);
                self.render_active_perspective_in_rect(ui, right_rect);

                let dx = crate::widgets::splitter::interact_and_paint_splitter(
                    ui,
                    v_split_rect,
                    "main_left_right_v_splitter",
                    true,
                    &self.palette,
                );
                if dx.abs() > 0.0 {
                    self.layout_state.left_sidebar_width =
                        (self.layout_state.left_sidebar_width + dx).clamp(160.0, max_left_w);
                    self.mark_config_dirty(ctx);
                }
            });

        self.render_modals(ctx);
        self.render_conflict_solver_viewport(ctx);
        self.handle_external_repo_drop(ctx);
    }

    fn render_active_perspective_in_rect(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let mut child_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min)),
        );
        child_ui.set_clip_rect(rect);
        match self.config.active_perspective {
            WindowPerspective::WorkingTree => self.render_working_tree_perspective(&mut child_ui),
            WindowPerspective::LogGraph => self.render_log_graph_perspective(&mut child_ui),
            WindowPerspective::Standard => self.render_standard_perspective(&mut child_ui),
            WindowPerspective::ConflictSolver => {
                self.render_conflict_solver_perspective(&mut child_ui)
            }
            WindowPerspective::DeepGit => self.render_deepgit_perspective(&mut child_ui),
            WindowPerspective::Hosting => self.render_hosting_perspective(&mut child_ui),
        }
    }
}

pub(crate) fn active_i18n(ctx: &egui::Context) -> &'static cg_core::I18n {
    ctx.data(|d| d.get_temp::<cg_core::LanguagePreference>(egui::Id::new("cg_active_lang")))
        .map(|lang| cg_core::I18n::for_lang(lang.resolve()))
        .unwrap_or(&cg_core::I18N_EN)
}

impl eframe::App for CleverGitApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let frame_t0 = std::time::Instant::now();
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        crate::theme::apply_ui_zoom(ctx, self.config.ui_zoom);
        self.poll_background_tasks(ctx);
        self.handle_shortcuts(ctx);
        self.track_viewport_geometry(ctx);
        self.render_obsidian_frame(ctx);
        let elapsed_ms = frame_t0.elapsed().as_millis();
        if elapsed_ms >= 200 {
            log::warn!("Slow UI frame detected: {elapsed_ms} ms");
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        log::info!("CleverGit exiting cleanly");
        self.sync_layout_to_config();
        if let Err(err) = self.config_saver.flush_sync(&self.config) {
            eprintln!("CleverGit failed to flush config on exit: {err}");
        }
    }
}
