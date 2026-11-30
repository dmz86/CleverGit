use cg_core::I18n;
use cg_providers::InlineReviewDraft;
use eframe::egui::{self, CornerRadius, RichText, Stroke};

use super::diff_model::PrCommentThread;
use crate::app::CleverGitApp;
use crate::theme::palette::panel_border_color;
use crate::theme::to_color32;

impl CleverGitApp {
    pub(super) fn render_inline_composer_card(&mut self, ui: &mut egui::Ui, tr: &'static I18n) {
        let Some(mut composer) = self.hosting_ui.pr_inline_composer.take() else {
            return;
        };
        let scroll_into_view = std::mem::take(&mut self.hosting_ui.pr_inline_scroll_to_composer);
        let mut keep_open = true;
        let frame_resp = egui::Frame::NONE
            .fill(to_color32(self.palette.bg_elevated))
            .stroke(Stroke::new(1.0, to_color32(self.palette.accent)))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(egui::Margin::same(6))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} — {} {} ({})",
                        tr.pr_inline_add_comment,
                        tr.pr_inline_line_prefix,
                        composer.line,
                        composer.side
                    ))
                    .strong()
                    .size(11.0)
                    .color(to_color32(self.palette.accent)),
                );
                ui.add(
                    egui::TextEdit::multiline(&mut composer.body)
                        .desired_rows(2)
                        .desired_width((ui.available_width() - 8.0).max(160.0)),
                );
                ui.horizontal(|ui| {
                    let can_stage = !composer.body.trim().is_empty();
                    if ui
                        .add_enabled(can_stage, egui::Button::new(tr.pr_inline_stage_draft).small())
                        .clicked()
                    {
                        self.hosting_ui.pr_inline_drafts.push(InlineReviewDraft {
                            file_path: composer.file_path.clone(),
                            line: composer.line,
                            side: composer.side.clone(),
                            body: composer.body.trim().to_string(),
                        });
                        keep_open = false;
                    }
                    if ui.small_button(tr.clone_btn_cancel).clicked() {
                        keep_open = false;
                    }
                });
            });
        if scroll_into_view {
            frame_resp.response.scroll_to_me(None);
        }
        if keep_open {
            self.hosting_ui.pr_inline_composer = Some(composer);
        }
    }

    pub(super) fn render_inline_thread_card(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        pr_num: u64,
        thread: &PrCommentThread,
        tr: &'static I18n,
    ) {
        let hosting_busy = self.jobs.is_hosting_busy();
        let header_lbl = if thread.line == 0 {
            thread.file_path.clone()
        } else {
            format!("{} {} ({})", tr.pr_inline_line_prefix, thread.line, thread.side)
        };
        egui::Frame::NONE
            .fill(to_color32(self.palette.bg_secondary))
            .stroke(Stroke::new(1.0, panel_border_color(&self.palette)))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(egui::Margin::same(6))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(header_lbl)
                        .strong()
                        .size(10.5)
                        .color(to_color32(self.palette.accent_indigo)),
                );
                for c in &thread.comments {
                    ui.label(
                        RichText::new(format!("@{} ({})", c.author, c.created_at))
                            .size(10.5)
                            .color(to_color32(self.palette.accent)),
                    );
                    ui.add(egui::Label::new(RichText::new(&c.body).size(11.5)).wrap());
                }
                if let Some(ref tid) = thread.reply_target_id {
                    let is_replying =
                        self.hosting_ui.pr_reply_target_id.as_deref() == Some(tid.as_str());
                    if !is_replying {
                        if ui.small_button(tr.pr_inline_reply).clicked() {
                            self.hosting_ui.pr_reply_target_id = Some(tid.clone());
                            self.hosting_ui.pr_reply_draft.clear();
                        }
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.hosting_ui.pr_reply_draft)
                                    .hint_text(tr.pr_inline_reply_hint)
                                    .desired_width((ui.available_width() - 140.0).max(100.0)),
                            );
                            let can_post =
                                !hosting_busy && !self.hosting_ui.pr_reply_draft.trim().is_empty();
                            if ui
                                .add_enabled(
                                    can_post,
                                    egui::Button::new(tr.pr_inline_post_reply).small(),
                                )
                                .clicked()
                            {
                                let draft = self.hosting_ui.pr_reply_draft.clone();
                                self.spawn_pr_reply_comment(ctx, pr_num, tid.clone(), draft);
                            }
                            if ui.small_button(tr.clone_btn_cancel).clicked() {
                                self.hosting_ui.pr_reply_target_id = None;
                                self.hosting_ui.pr_reply_draft.clear();
                            }
                        });
                    }
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::PrDetailTab;
    use crate::worker::JobOutput;
    use cg_core::{LanguagePreference, WindowPerspective, WorkspaceConfig};
    use cg_providers::{PrChangedFile, ReviewComment};

    #[test]
    fn inline_review_retains_drafts_on_error_and_clears_on_success() {
        let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
        app.hosting_ui.pr_inline_drafts.push(InlineReviewDraft {
            file_path: "src/lib.rs".to_string(),
            line: 14,
            side: "RIGHT".to_string(),
            body: "Add unit test".to_string(),
        });
        app.hosting_ui.pr_review_summary = "Needs one fix".to_string();
        app.hosting_ui.pr_reply_target_id = Some("disc-1".to_string());
        app.hosting_ui.pr_reply_draft = "Working on it".to_string();

        let ctx = egui::Context::default();
        app.handle_pr_inline_review_output(
            &ctx,
            JobOutput::HostingPrReviewSubmitted {
                pr_number: 42,
                ok: false,
                toast: "422 Unprocessable Entity".to_string(),
                refreshed_account: None,
            },
        );
        assert!(app.modals.toast_is_error);
        assert_eq!(app.hosting_ui.pr_inline_drafts.len(), 1);
        assert_eq!(app.hosting_ui.pr_review_summary, "Needs one fix");

        app.handle_pr_inline_review_output(
            &ctx,
            JobOutput::HostingPrCommentReplied {
                pr_number: 42,
                reply: Err("network error".to_string()),
                toast: "reply failed".to_string(),
                refreshed_account: None,
            },
        );
        assert!(app.modals.toast_is_error);
        assert_eq!(app.hosting_ui.pr_reply_draft, "Working on it");

        app.handle_pr_inline_review_output(
            &ctx,
            JobOutput::HostingPrReviewSubmitted {
                pr_number: 42,
                ok: true,
                toast: "Review submitted".to_string(),
                refreshed_account: None,
            },
        );
        assert!(!app.modals.toast_is_error);
        assert!(app.hosting_ui.pr_inline_drafts.is_empty());
        assert!(app.hosting_ui.pr_review_summary.is_empty());
    }

    #[test]
    fn inline_review_files_tab_renders_at_1024x640_without_id_clashes() {
        let cfg = WorkspaceConfig {
            active_perspective: WindowPerspective::Hosting,
            language: LanguagePreference::Japanese,
            ..WorkspaceConfig::default()
        };
        let mut app = CleverGitApp::new_for_test(cfg);
        app.hosting_ui.pr_detail_tab = PrDetailTab::FilesChanged;
        app.hosting_ui.pr_files = vec![PrChangedFile {
            filename: "src/graph.rs".to_string(),
            status: "modified".to_string(),
            additions: 1,
            deletions: 1,
            patch: "@@ -13,3 +13,3 @@\n fn a() {}\n-let x = 1;\n+let x = 2;\n".to_string(),
        }];
        if let Some(pr) = app.hosting_ui.pull_requests.first_mut() {
            pr.comments.push(ReviewComment {
                id: Some(90),
                thread_id: Some("t-90".to_string()),
                in_reply_to: None,
                side: Some("RIGHT".to_string()),
                author: "reviewer".to_string(),
                file_path: "src/graph.rs".to_string(),
                line: 14,
                body: "Looks cleaner".to_string(),
                created_at: "2026-11-29T12:00:00Z".to_string(),
            });
            app.hosting_ui.selected_pr_number = Some(pr.number);
        }
        app.hosting_ui.pr_inline_drafts.push(InlineReviewDraft {
            file_path: "src/graph.rs".to_string(),
            line: 13,
            side: "RIGHT".to_string(),
            body: "Add doc comment".to_string(),
        });

        let ctx = egui::Context::default();
        ctx.options_mut(|o| o.warn_on_id_clash = true);
        let mut last_shapes = Vec::new();
        for _ in 0..2 {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1024.0, 640.0),
                    )),
                    ..Default::default()
                },
                |c| app.render_obsidian_frame(c),
            );
            last_shapes = out.shapes;
        }
        assert!(!last_shapes.is_empty());
        let mut texts = Vec::new();
        crate::tests::collect_egui_text_shapes(&last_shapes, &mut texts);
        assert!(
            !texts.iter().any(|t| t.contains("First use of") || t.contains("Second use of")),
            "inline_review ID clash detected: {texts:?}"
        );
        crate::tests::dock_layout_tests::assert_no_text_rect_intersections(
            &last_shapes,
            egui::vec2(1024.0, 640.0),
            &[],
            "inline-review-ja-1024x640",
        );
    }

    #[test]
    fn inline_review_no_double_colon_across_all_languages() {
        use cg_providers::{CiCheckStatus, PullRequestItem, PullRequestState};

        for lang in [
            LanguagePreference::English,
            LanguagePreference::Italian,
            LanguagePreference::Spanish,
            LanguagePreference::French,
            LanguagePreference::German,
            LanguagePreference::Japanese,
        ] {
            let cfg = WorkspaceConfig {
                active_perspective: WindowPerspective::Hosting,
                active_repo_path: Some(std::path::PathBuf::from("/tmp/cg-inline-colon-test")),
                language: lang,
                ..WorkspaceConfig::default()
            };
            let mut app = CleverGitApp::new_for_test(cfg);
            app.hosting_ui.pull_requests = vec![PullRequestItem {
                number: 42,
                title: "Test PR".to_string(),
                author: "dev".to_string(),
                source_branch: "feat/a".to_string(),
                target_branch: "main".to_string(),
                state: PullRequestState::Open,
                ci_status: CiCheckStatus::Success,
                updated_at: "now".to_string(),
                description: String::new(),
                comments: Vec::new(),
            }];
            app.hosting_ui.selected_pr_number = Some(42);
            app.hosting_ui.pr_details_loaded_for = Some(42);
            app.hosting_ui.pr_detail_tab = PrDetailTab::FilesChanged;
            app.hosting_ui.pr_files = vec![PrChangedFile {
                filename: "src/lib.rs".to_string(),
                status: "modified".to_string(),
                additions: 1,
                deletions: 0,
                patch: "@@ -1,2 +1,3 @@\n line1\n+line2\n line3\n".to_string(),
            }];
            app.hosting_ui.pr_inline_drafts.push(InlineReviewDraft {
                file_path: "src/lib.rs".to_string(),
                line: 2,
                side: "RIGHT".to_string(),
                body: "draft".to_string(),
            });

            let ctx = egui::Context::default();
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1024.0, 640.0),
                    )),
                    ..Default::default()
                },
                |c| app.render_obsidian_frame(c),
            );
            let mut texts = Vec::new();
            crate::tests::collect_egui_text_shapes(&out.shapes, &mut texts);
            assert!(
                texts.iter().any(|t| t.contains("1") && t.contains(app.config.i18n().pr_inline_pending_count)),
                "pending draft counter not rendered in {lang:?}: {texts:?}"
            );
            assert!(
                !texts.iter().any(|t| t.contains("::")),
                "double colon detected in {lang:?}: {texts:?}"
            );
        }
    }

    #[test]
    fn inline_review_renders_left_context_and_unmatched_threads() {
        use cg_providers::{CiCheckStatus, PullRequestItem, PullRequestState};

        let cfg = WorkspaceConfig {
            active_perspective: WindowPerspective::Hosting,
            active_repo_path: Some(std::path::PathBuf::from("/tmp/cg-inline-ctx-test")),
            language: LanguagePreference::English,
            ..WorkspaceConfig::default()
        };
        let mut app = CleverGitApp::new_for_test(cfg);
        app.hosting_ui.pr_detail_tab = PrDetailTab::FilesChanged;
        let file = PrChangedFile {
            filename: "src/ctx.rs".to_string(),
            status: "modified".to_string(),
            additions: 2,
            deletions: 0,
            patch: "@@ -10,2 +10,4 @@\n+added1\n+added2\n unchanged_before\n unchanged_after\n"
                .to_string(),
        };
        app.hosting_ui.pr_files = vec![file];
        app.hosting_ui.pull_requests = vec![PullRequestItem {
            number: 42,
            title: "Context PR".to_string(),
            author: "dev".to_string(),
            source_branch: "feat/ctx".to_string(),
            target_branch: "main".to_string(),
            state: PullRequestState::Open,
            ci_status: CiCheckStatus::Success,
            updated_at: "now".to_string(),
            description: String::new(),
            comments: vec![
                ReviewComment {
                    id: Some(1),
                    thread_id: Some("t-left-ctx".to_string()),
                    in_reply_to: None,
                    side: Some("LEFT".to_string()),
                    author: "alice".to_string(),
                    file_path: "src/ctx.rs".to_string(),
                    line: 10,
                    body: "LEFT_CTX_COMMENT".to_string(),
                    created_at: "2026-11-29T12:00:00Z".to_string(),
                },
                ReviewComment {
                    id: Some(2),
                    thread_id: Some("t-file-level".to_string()),
                    in_reply_to: None,
                    side: Some("RIGHT".to_string()),
                    author: "bob".to_string(),
                    file_path: "src/ctx.rs".to_string(),
                    line: 0,
                    body: "FILE_LEVEL_COMMENT".to_string(),
                    created_at: "2026-11-29T12:01:00Z".to_string(),
                },
                ReviewComment {
                    id: Some(3),
                    thread_id: Some("t-out-hunk".to_string()),
                    in_reply_to: None,
                    side: Some("RIGHT".to_string()),
                    author: "carol".to_string(),
                    file_path: "src/ctx.rs".to_string(),
                    line: 999,
                    body: "OUT_OF_HUNK_COMMENT".to_string(),
                    created_at: "2026-11-29T12:02:00Z".to_string(),
                },
            ],
        }];
        app.hosting_ui.selected_pr_number = Some(42);
        app.hosting_ui.pr_details_loaded_for = Some(42);

        let ctx = egui::Context::default();
        ctx.options_mut(|o| o.warn_on_id_clash = true);
        let mut last_shapes = Vec::new();
        for _ in 0..2 {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1024.0, 960.0),
                    )),
                    ..Default::default()
                },
                |c| app.render_obsidian_frame(c),
            );
            last_shapes = out.shapes;
        }
        let mut texts = Vec::new();
        crate::tests::collect_egui_text_shapes(&last_shapes, &mut texts);
        assert!(
            texts.iter().any(|t| t.contains("LEFT_CTX_COMMENT")),
            "missing LEFT_CTX_COMMENT in {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t.contains("FILE_LEVEL_COMMENT")),
            "missing FILE_LEVEL_COMMENT in {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t.contains("OUT_OF_HUNK_COMMENT")),
            "missing OUT_OF_HUNK_COMMENT in {texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t.contains("First use of") || t.contains("Second use of")),
            "ID clash detected: {texts:?}"
        );
    }
}
