use cg_diff::{FileDiffDocument, MergeSegment};
use eframe::egui;

use crate::app::CleverGitApp;
use crate::worker::AiJobOp;

impl CleverGitApp {
    /// Clone AI settings synced to the active GUI language and active repository directory.
    pub(crate) fn ai_settings_for_gui_language(&self) -> cg_core::AiSettings {
        let mut settings = self
            .config
            .ai
            .with_repo_workdir(self.config.active_repo_path.clone());
        settings.commit_language = self
            .config
            .ai
            .effective_commit_language(self.config.language.resolve());
        settings
    }

    pub(crate) fn spawn_ai_compose(&mut self, ctx: &egui::Context) {
        if self.jobs.is_ai_busy() {
            return;
        }
        let tr = self.config.i18n();
        self.selection.ai_compose_error = None;
        let settings = self.ai_settings_for_gui_language();
        let files = self.snapshot.files.clone();
        let active_diff = self.selection.current_diff.clone();
        let msg = format!(
            "{}: {} ({})...",
            tr.commit_ai_compose,
            settings.provider.label(),
            settings.model
        );
        if self
            .jobs
            .dispatch_ai_op(
                ctx,
                AiJobOp::ComposeCommit {
                    settings,
                    files,
                    active_diff,
                },
                msg.clone(),
            )
            .is_some()
        {
            self.jobs.ai_commit_expected_draft = Some(self.selection.commit_message.clone());
            self.modals.status_toast = msg;
        }
    }

    pub(crate) fn spawn_ai_reword(&mut self, ctx: &egui::Context) {
        if self.jobs.is_ai_busy() {
            return;
        }
        let tr = self.config.i18n();
        self.selection.ai_compose_error = None;
        let settings = self.ai_settings_for_gui_language();
        let draft = self.selection.commit_message.clone();
        let msg = format!(
            "{}: {} ({})...",
            tr.commit_ai_reword,
            settings.provider.label(),
            settings.model
        );
        if self
            .jobs
            .dispatch_ai_op(ctx, AiJobOp::RewordCommit { settings, draft }, msg.clone())
            .is_some()
        {
            self.jobs.ai_commit_expected_draft = Some(self.selection.commit_message.clone());
            self.modals.status_toast = msg;
        }
    }

    pub(crate) fn spawn_ai_test(&mut self, ctx: &egui::Context) {
        if self.jobs.is_ai_busy() {
            return;
        }
        let tr = self.config.i18n();
        self.selection.ai_test_feedback = None;
        let settings = self.ai_settings_for_gui_language();
        let msg = format!(
            "{}: {} ({})...",
            tr.ai_test_conn_btn,
            settings.provider.label(),
            settings.model
        );
        if self
            .jobs
            .dispatch_ai_op(ctx, AiJobOp::TestConnection { settings }, msg.clone())
            .is_some()
        {
            self.modals.status_toast = msg;
        }
    }

    pub(crate) fn spawn_ai_explain_diff(&mut self, ctx: &egui::Context, diff: FileDiffDocument) {
        if self.jobs.is_ai_busy() {
            return;
        }
        let tr = self.config.i18n();
        let for_hosting_pr =
            self.config.active_perspective == cg_core::WindowPerspective::Hosting;
        if for_hosting_pr {
            self.hosting_ui.pr_ai_error = None;
        } else {
            self.selection.ai_diff_error = None;
        }
        let settings = self.ai_settings_for_gui_language();
        let msg = format!(
            "{}: {} ({} / {})...",
            tr.dg_ai_explain,
            diff.file_path,
            settings.provider.label(),
            settings.model
        );
        if self
            .jobs
            .dispatch_ai_op(
                ctx,
                AiJobOp::ExplainDiff {
                    settings,
                    diff,
                    for_hosting_pr,
                },
                msg.clone(),
            )
            .is_some()
        {
            self.modals.status_toast = msg;
        }
    }

    pub(crate) fn spawn_ai_resolve_conflict(&mut self, ctx: &egui::Context, conflict_id: usize) {
        if self.jobs.is_ai_busy() {
            return;
        }
        let tr = self.config.i18n();
        self.conflict.ai_error = None;
        let region_opt = self
            .conflict
            .conflict_doc
            .segments
            .iter()
            .find_map(|seg| match seg {
                MergeSegment::Conflict(r) if r.id == conflict_id => Some(r.clone()),
                _ => None,
            });
        let Some(region) = region_opt else {
            self.modals.status_toast = format!("{} #{conflict_id}", tr.persp_conflict_solver);
            return;
        };
        let settings = self.ai_settings_for_gui_language();
        let file_path = self.conflict.conflict_doc.file_path.clone();
        let hint = if self.conflict.conflict_ai_hint.trim().is_empty() {
            None
        } else {
            Some(self.conflict.conflict_ai_hint.clone())
        };
        let msg = format!(
            "{} #{conflict_id}: {file_path} ({} / {})...",
            tr.cs_ai_resolve,
            settings.provider.label(),
            settings.model
        );
        if self
            .jobs
            .dispatch_ai_op(
                ctx,
                AiJobOp::ResolveConflictRegion {
                    settings,
                    file_path,
                    region,
                    hint,
                },
                msg.clone(),
            )
            .is_some()
        {
            self.modals.status_toast = msg;
        }
    }

    pub(crate) fn spawn_ai_resolve_all_conflicts(&mut self, ctx: &egui::Context) {
        if self.jobs.is_ai_busy() {
            return;
        }
        let tr = self.config.i18n();
        self.conflict.ai_error = None;
        let settings = self.ai_settings_for_gui_language();
        let doc = self.conflict.conflict_doc.clone();
        let hint = if self.conflict.conflict_ai_hint.trim().is_empty() {
            None
        } else {
            Some(self.conflict.conflict_ai_hint.clone())
        };
        let msg = format!(
            "{}: {} ({} / {})...",
            tr.cs_ai_resolve_all,
            doc.file_path,
            settings.provider.label(),
            settings.model
        );
        if self
            .jobs
            .dispatch_ai_op(
                ctx,
                AiJobOp::ResolveAllConflicts {
                    settings,
                    doc,
                    hint,
                },
                msg.clone(),
            )
            .is_some()
        {
            self.modals.status_toast = msg;
        }
    }

    pub(crate) fn spawn_ai_explain_commit(&mut self, ctx: &egui::Context, oid: &str, subject: &str) {
        if self.jobs.is_ai_busy() {
            return;
        }
        let tr = self.config.i18n();
        let same_oid = self.selection.selected_commit_oid.as_deref() == Some(oid);
        if !same_oid {
            self.request_select_commit(ctx, oid);
        }
        let settings = self.ai_settings_for_gui_language();
        let body = if same_oid {
            self.selection.selected_commit_body.clone()
        } else {
            String::new()
        };
        let files_summary = if same_oid {
            self.selection
                .selected_commit_files
                .iter()
                .map(|f| format!("[{}] {} (+{} -{})", f.status, f.path, f.additions, f.deletions))
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            String::new()
        };
        let short_oid: String = oid.chars().take(8).collect();
        let msg = format!(
            "{}: {short_oid} ({} / {})...",
            tr.dg_ai_explain,
            settings.provider.label(),
            settings.model
        );
        if self
            .jobs
            .dispatch_ai_op(
                ctx,
                AiJobOp::ExplainCommit {
                    settings,
                    repo: self.config.active_repo_path.clone(),
                    oid: oid.to_string(),
                    subject: subject.to_string(),
                    body,
                    files_summary,
                },
                msg.clone(),
            )
            .is_some()
        {
            self.modals.status_toast = msg;
        }
    }

    pub(crate) fn spawn_fetch_agy_models(
        &mut self,
        ctx: &egui::Context,
        force_default_flash: bool,
    ) {
        if self.selection.agy_models_loading {
            return;
        }
        self.selection.agy_models_loading = true;
        self.selection.agy_models_error = None;
        let settings = self.config.ai.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.selection.agy_models_rx = Some(rx);
        let ctx_clone = ctx.clone();
        std::thread::spawn(move || {
            let res = cg_providers::AiAssistant::list_agy_models(&settings)
                .map_err(|e| e.to_string());
            let _ = tx.send((force_default_flash, res));
            ctx_clone.request_repaint();
        });
    }

    pub(crate) fn poll_agy_models(&mut self) {
        let recv = self
            .selection
            .agy_models_rx
            .as_ref()
            .and_then(|rx| match rx.try_recv() {
                Ok(v) => Some(Ok(v)),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err(())),
            });
        let Some(outcome) = recv else {
            return;
        };
        self.selection.agy_models_rx = None;
        self.selection.agy_models_loading = false;
        if let Ok((force_default_flash, res)) = outcome {
            match res {
                Ok(models) => self.apply_discovered_agy_models(models, force_default_flash),
                Err(err) => self.selection.agy_models_error = Some(err),
            }
        }
    }

    pub(crate) fn apply_discovered_agy_models(
        &mut self,
        models: Vec<cg_providers::AgyModelEntry>,
        force_default_flash: bool,
    ) {
        let ordered = cg_providers::AiAssistant::order_agy_models_flash_first(models);
        let default_flash = cg_providers::AiAssistant::pick_default_agy_flash_model(&ordered);
        self.selection.agy_models = ordered;
        self.selection.agy_models_error = None;

        if self.config.ai.provider == cg_core::AiProviderKind::GeminiAgy
            && let Some(flash_id) = default_flash
        {
            let cur = self.config.ai.model.trim();
            let cur_valid = !cur.is_empty()
                && self.selection.agy_models.iter().any(|m| m.id == cur);
            let is_compiled_fallback = cur == cg_core::AiProviderKind::GeminiAgy.default_model()
                || cur == "gemini-3.8-flash-low";
            if (force_default_flash || !cur_valid || is_compiled_fallback)
                && self.config.ai.model != flash_id
            {
                self.config.ai.model = flash_id;
                self.save_config_async();
            }
        }
    }
}
