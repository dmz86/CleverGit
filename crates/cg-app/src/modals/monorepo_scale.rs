use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};

use cg_core::I18n;
use cg_git::{FsMonitorStatus, MaintenanceStatus, SparseCheckoutStatus};
use eframe::egui::{self, Align, CornerRadius, FontFamily, FontId, Layout, RichText, Stroke};

use crate::app::CleverGitApp;
use crate::modals::{DetachedDialogSpec, dialog_frame_colors, show_detached_dialog};
use crate::theme::fonts::{measure_text_width, truncate_text_to_width};
use crate::theme::palette::{on_accent, panel_border_color, to_color32};
use crate::worker::DialogTarget;
use crate::worker::ssh_monorepo_jobs::{MonorepoJobOp, MonorepoJobOutput, spawn_monorepo_job};

const VALID_MAINTENANCE_TASKS: [&str; 6] = [
    "gc",
    "commit-graph",
    "prefetch",
    "loose-objects",
    "incremental-repack",
    "pack-refs",
];

pub(crate) struct MonorepoScaleModalState {
    pub(crate) open: bool,
    pub(crate) busy: bool,
    pub(crate) sparse_status: SparseCheckoutStatus,
    pub(crate) maintenance_status: MaintenanceStatus,
    pub(crate) fsmonitor_status: FsMonitorStatus,
    pub(crate) sparse_paths_input: String,
    pub(crate) discovered_top_dirs: Vec<String>,
    pub(crate) selected_maint_task: String,
    pub(crate) status: Option<(bool, String)>,
    pub(crate) job_tx: Sender<MonorepoJobOutput>,
    pub(crate) job_rx: Receiver<MonorepoJobOutput>,
}

impl Default for MonorepoScaleModalState {
    fn default() -> Self {
        let (job_tx, job_rx) = mpsc::channel();
        Self {
            open: false,
            busy: false,
            sparse_status: SparseCheckoutStatus::default(),
            maintenance_status: MaintenanceStatus::default(),
            fsmonitor_status: FsMonitorStatus::default(),
            sparse_paths_input: String::new(),
            discovered_top_dirs: Vec::new(),
            selected_maint_task: "gc".to_string(),
            status: None,
            job_tx,
            job_rx,
        }
    }
}

impl MonorepoScaleModalState {
    pub(crate) fn reset_for_repo_switch(&mut self) {
        self.busy = false;
        self.sparse_status = SparseCheckoutStatus::default();
        self.maintenance_status = MaintenanceStatus::default();
        self.fsmonitor_status = FsMonitorStatus::default();
        self.sparse_paths_input.clear();
        self.discovered_top_dirs.clear();
        self.status = None;
    }
}

pub(crate) fn parse_sparse_dir_inputs(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in raw.trim().chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => cur.push(ch),
            None if (ch == '"' || ch == '\'') && cur.is_empty() => quote = Some(ch),
            None if ch == ',' || ch.is_whitespace() => {
                let tok = cur.trim();
                if !tok.is_empty() {
                    out.push(tok.to_string());
                }
                cur.clear();
            }
            None => cur.push(ch),
        }
    }
    let tok = cur.trim();
    if !tok.is_empty() {
        out.push(tok.to_string());
    }
    out
}

pub(crate) fn discover_top_level_dirs(repo: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(repo) else {
        return Vec::new();
    };
    let mut dirs: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let is_dir = e.file_type().ok().is_some_and(|ft| ft.is_dir());
            if !is_dir {
                return None;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            if name == ".git" || name.starts_with('.') {
                None
            } else {
                Some(name)
            }
        })
        .collect();
    dirs.sort();
    dirs.truncate(24);
    dirs
}

impl CleverGitApp {
    pub(crate) fn open_monorepo_scale_modal(&mut self, ctx: &egui::Context) {
        self.modals.monorepo_scale.open = true;
        self.modals.monorepo_scale.status = None;
        if let Some(repo) = self.config.active_repo_path.clone() {
            self.modals.monorepo_scale.discovered_top_dirs = discover_top_level_dirs(&repo);
            self.dispatch_monorepo_job(ctx, MonorepoJobOp::LoadStatus { repo });
        }
    }

    fn dispatch_monorepo_job(&mut self, ctx: &egui::Context, op: MonorepoJobOp) {
        self.modals.monorepo_scale.busy = true;
        let tx = self.modals.monorepo_scale.job_tx.clone();
        let tr = self.config.i18n();
        spawn_monorepo_job(ctx, tx, self.jobs.fs_suppress_handle.clone(), op, tr);
    }

    pub(crate) fn spawn_pick_sparse_checkout_folder(&mut self, ctx: &egui::Context) {
        if self.jobs.is_dialog_open() {
            return;
        }
        let mut dialog = rfd::AsyncFileDialog::new();
        if let Some(repo) = self.config.active_repo_path.as_ref().filter(|p| p.is_dir()) {
            dialog = dialog.set_directory(repo);
        }
        let fut = dialog.pick_folder();
        self.jobs
            .dispatch_file_dialog(ctx, DialogTarget::SparseCheckoutFolder, fut);
    }

    pub(crate) fn render_monorepo_scale_modal(&mut self, ctx: &egui::Context) {
        if !self.modals.monorepo_scale.open {
            return;
        }
        let tr = self.config.i18n();
        let mut open = self.modals.monorepo_scale.open;
        let mut close_clicked = false;
        let colors = dialog_frame_colors(&self.palette);
        let repo_opt = self.config.active_repo_path.clone();

        show_detached_dialog(
            ctx,
            colors,
            DetachedDialogSpec {
                id: "cg_monorepo_scale_modal",
                title: tr.mono_title,
                default_size: [640.0, 500.0],
                min_size: [480.0, 340.0],
                embedded_max_size: Some([960.0, 580.0]),
                resizable: true,
                show_close_x: true,
            },
            &mut open,
            |vp_ctx, ui| {
                ui.horizontal_wrapped(|ui| {
                    if let Some(ref repo) = repo_opt {
                        ui.add(
                            egui::Label::new(RichText::new(repo.display().to_string()).strong())
                                .truncate(),
                        );
                        if ui
                            .add_enabled(
                                !self.modals.monorepo_scale.busy,
                                egui::Button::new(tr.reflog_btn_refresh).small(),
                            )
                            .clicked()
                        {
                            self.modals.monorepo_scale.discovered_top_dirs =
                                discover_top_level_dirs(repo);
                            self.dispatch_monorepo_job(
                                vp_ctx,
                                MonorepoJobOp::LoadStatus { repo: repo.clone() },
                            );
                        }
                    } else {
                        ui.label(RichText::new(tr.hdr_no_repo).color(to_color32(self.palette.text_muted)));
                    }
                    if self.modals.monorepo_scale.busy {
                        ui.spinner();
                    }
                });
                ui.add_space(6.0);

                let body_max_h = (ui.available_height() - 42.0).max(160.0);
                egui::ScrollArea::vertical()
                    .id_salt("mono_body_scroll")
                    .max_height(body_max_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if let Some(ref repo) = repo_opt {
                            self.render_mono_sparse_section(ui, vp_ctx, repo, tr);
                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(6.0);
                            self.render_mono_maintenance_section(ui, vp_ctx, repo, tr);
                        }
                    });

                ui.add_space(6.0);
                ui.separator();
                ui.horizontal(|ui| {
                    let btn_font = egui::TextStyle::Button.resolve(ui.style());
                    let close_reserve = measure_text_width(ui, btn_font, tr.btn_close)
                        + ui.spacing().button_padding.x * 2.0
                        + 14.0;
                    let status_max = (ui.available_width() - close_reserve).max(0.0);
                    if let Some((is_err, ref msg)) = self.modals.monorepo_scale.status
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
            self.modals.monorepo_scale.open = false;
        }
    }

    fn render_mono_sparse_section(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        repo: &Path,
        tr: &'static I18n,
    ) {
        let card_bg = to_color32(self.palette.bg_secondary);
        let border = panel_border_color(&self.palette);
        let sparse = self.modals.monorepo_scale.sparse_status.clone();
        let busy = self.modals.monorepo_scale.busy;

        ui.label(RichText::new(tr.mono_sparse_section).strong().size(12.5));
        ui.add_space(4.0);
        let status_lbl = if sparse.enabled {
            tr.mono_sparse_status_enabled
        } else {
            tr.mono_sparse_status_disabled
        };
        let status_col = if sparse.enabled {
            to_color32(self.palette.accent_mint)
        } else {
            to_color32(self.palette.text_muted)
        };
        ui.label(RichText::new(status_lbl).strong().color(status_col));
        ui.add_space(4.0);

        if !sparse.patterns.is_empty() {
            egui::Frame::NONE
                .fill(card_bg)
                .stroke(Stroke::new(1.0, border))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .id_salt("mono_sparse_patterns_scroll")
                        .max_height(80.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for pat in &sparse.patterns {
                                ui.label(RichText::new(pat).monospace().size(11.5));
                            }
                        });
                });
            ui.add_space(4.0);
        }

        let top_dirs = self.modals.monorepo_scale.discovered_top_dirs.clone();
        if !top_dirs.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for dir in top_dirs {
                    if ui.small_button(&dir).clicked() {
                        append_dir_to_sparse_input(
                            &mut self.modals.monorepo_scale.sparse_paths_input,
                            &dir,
                        );
                    }
                }
            });
            ui.add_space(4.0);
        }

        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.modals.monorepo_scale.sparse_paths_input)
                    .hint_text(tr.mono_sparse_paths_hint)
                    .desired_width(340.0),
            );
            if ui.button(tr.clone_btn_browse).clicked() {
                self.spawn_pick_sparse_checkout_folder(ctx);
            }
        });
        ui.add_space(4.0);

        let parsed_dirs = parse_sparse_dir_inputs(&self.modals.monorepo_scale.sparse_paths_input);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!busy, egui::Button::new(tr.mono_sparse_init_cone))
                .clicked()
            {
                self.dispatch_monorepo_job(
                    ctx,
                    MonorepoJobOp::SparseInitCone {
                        repo: repo.to_path_buf(),
                    },
                );
            }
            if ui
                .add_enabled(
                    !busy && !parsed_dirs.is_empty(),
                    egui::Button::new(
                        RichText::new(tr.mono_sparse_set_btn)
                            .strong()
                            .color(on_accent(&self.palette)),
                    )
                    .fill(to_color32(self.palette.accent)),
                )
                .clicked()
            {
                self.dispatch_monorepo_job(
                    ctx,
                    MonorepoJobOp::SparseSet {
                        repo: repo.to_path_buf(),
                        dirs: parsed_dirs.clone(),
                    },
                );
            }
            if ui
                .add_enabled(
                    !busy && !parsed_dirs.is_empty(),
                    egui::Button::new(tr.mono_sparse_add_btn),
                )
                .clicked()
            {
                self.dispatch_monorepo_job(
                    ctx,
                    MonorepoJobOp::SparseAdd {
                        repo: repo.to_path_buf(),
                        dirs: parsed_dirs,
                    },
                );
            }
            if ui
                .add_enabled(
                    !busy && sparse.enabled,
                    egui::Button::new(tr.mono_sparse_disable),
                )
                .clicked()
            {
                self.dispatch_monorepo_job(
                    ctx,
                    MonorepoJobOp::SparseDisable {
                        repo: repo.to_path_buf(),
                    },
                );
            }
        });
    }

    fn render_mono_maintenance_section(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        repo: &Path,
        tr: &'static I18n,
    ) {
        let maint = self.modals.monorepo_scale.maintenance_status.clone();
        let busy = self.modals.monorepo_scale.busy;
        let muted = to_color32(self.palette.text_muted);

        ui.label(RichText::new(tr.mono_maint_section).strong().size(12.5));
        ui.add_space(4.0);
        ui.label(
            RichText::new(format!(
                "auto={}  registered={}  strategy={}",
                maint.auto_enabled,
                maint.registered,
                maint.strategy.as_deref().unwrap_or("-")
            ))
            .monospace()
            .size(11.0)
            .color(muted),
        );
        ui.add_space(4.0);

        ui.horizontal_wrapped(|ui| {
            let toggle_lbl = if maint.enabled {
                tr.mono_maint_disable
            } else {
                tr.mono_maint_enable
            };
            if ui.add_enabled(!busy, egui::Button::new(toggle_lbl)).clicked() {
                self.dispatch_monorepo_job(
                    ctx,
                    MonorepoJobOp::MaintenanceSetEnabled {
                        repo: repo.to_path_buf(),
                        enabled: !maint.enabled,
                    },
                );
            }
            let cur_task = self.modals.monorepo_scale.selected_maint_task.clone();
            egui::ComboBox::from_id_salt("mono_maint_task_cb")
                .selected_text(&cur_task)
                .width(150.0)
                .show_ui(ui, |ui| {
                    for task in VALID_MAINTENANCE_TASKS {
                        if ui
                            .selectable_label(
                                self.modals.monorepo_scale.selected_maint_task == task,
                                task,
                            )
                            .clicked()
                        {
                            self.modals.monorepo_scale.selected_maint_task = task.to_string();
                        }
                    }
                });
            if ui
                .add_enabled(!busy, egui::Button::new(tr.mono_maint_run_now))
                .clicked()
            {
                let task = self.modals.monorepo_scale.selected_maint_task.clone();
                self.dispatch_monorepo_job(
                    ctx,
                    MonorepoJobOp::MaintenanceRun {
                        repo: repo.to_path_buf(),
                        tasks: vec![task],
                    },
                );
            }
        });

        ui.add_space(6.0);
        let mut fs_on = self.modals.monorepo_scale.fsmonitor_status.enabled;
        if ui
            .add_enabled(!busy, egui::Checkbox::new(&mut fs_on, tr.mono_fsmonitor_toggle))
            .changed()
        {
            self.dispatch_monorepo_job(
                ctx,
                MonorepoJobOp::FsMonitorSetEnabled {
                    repo: repo.to_path_buf(),
                    enabled: fs_on,
                },
            );
        }
    }
}

pub(crate) fn append_dir_to_sparse_input(buf: &mut String, rel_dir: &str) {
    let clean = rel_dir.trim().trim_matches('"').trim_matches('\'').trim();
    if clean.is_empty() {
        return;
    }
    let existing = parse_sparse_dir_inputs(buf);
    if existing.iter().any(|e| e == clean) {
        return;
    }
    let formatted = if clean
        .chars()
        .any(|c| c.is_whitespace() || c == ',' || c == '\'')
    {
        if clean.contains('"') {
            format!("'{clean}'")
        } else {
            format!("\"{clean}\"")
        }
    } else {
        clean.to_string()
    };
    if buf.trim().is_empty() {
        *buf = formatted;
    } else {
        let trimmed_end = buf.trim_end();
        if trimmed_end.ends_with(',') {
            *buf = format!("{trimmed_end} {formatted}");
        } else {
            *buf = format!("{trimmed_end}, {formatted}");
        }
    }
}
