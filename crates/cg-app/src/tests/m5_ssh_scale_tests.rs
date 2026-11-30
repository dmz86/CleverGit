use std::path::PathBuf;
use std::time::{Duration, Instant};

use cg_core::{LanguagePreference, WindowPerspective, WorkspaceConfig};
use cg_git::{FsMonitorStatus, GitEngine, MaintenanceStatus, SparseCheckoutStatus, SshKeyMetadata};
use eframe::egui::{self, Pos2, RawInput, Rect};

use super::dock_layout_tests::assert_no_text_rect_intersections;
use super::collect_egui_text_shapes;
use crate::app::CleverGitApp;
use crate::modals::monorepo_scale::{append_dir_to_sparse_input, parse_sparse_dir_inputs};
use crate::worker::ssh_monorepo_jobs::{MonorepoJobOp, spawn_monorepo_job};
use crate::worker::{DialogTarget, JobOutput};

const ALL_LANGS: [LanguagePreference; 6] = [
    LanguagePreference::English,
    LanguagePreference::Italian,
    LanguagePreference::Spanish,
    LanguagePreference::French,
    LanguagePreference::German,
    LanguagePreference::Japanese,
];

fn make_ctx_for_lang(lang: LanguagePreference) -> egui::Context {
    let ctx = egui::Context::default();
    if lang == LanguagePreference::Japanese {
        crate::theme::fonts::setup_cjk_fonts(&ctx);
    }
    ctx.options_mut(|o| o.warn_on_id_clash = true);
    ctx
}

fn assert_no_id_clashes(shapes: &[egui::epaint::ClippedShape], label: &str) {
    let mut texts = Vec::new();
    collect_egui_text_shapes(shapes, &mut texts);
    let clashes: Vec<_> = texts
        .into_iter()
        .filter(|t| {
            t.contains("\u{1F525}")
                || t.contains("ID clash")
                || t.contains("First use of")
                || t.contains("Second use of")
                || t.contains("Double use of")
        })
        .collect();
    assert!(clashes.is_empty(), "ID clashes ({label}): {clashes:?}");
}

#[test]
fn parse_sparse_dir_inputs_preserves_spaces_and_quotes() {
    assert!(parse_sparse_dir_inputs("   ").is_empty());
    assert_eq!(
        parse_sparse_dir_inputs("crates/core, \"packages/my app\", docs"),
        vec!["crates/core", "packages/my app", "docs"]
    );
    assert_eq!(
        parse_sparse_dir_inputs("\"packages/my app\" apps/web"),
        vec!["packages/my app", "apps/web"]
    );

    let mut buf = String::new();
    append_dir_to_sparse_input(&mut buf, "packages/my app");
    append_dir_to_sparse_input(&mut buf, "packages/my app");
    append_dir_to_sparse_input(&mut buf, "docs");
    assert_eq!(buf, "\"packages/my app\", docs");
    assert_eq!(parse_sparse_dir_inputs(&buf), vec!["packages/my app", "docs"]);

    let mut space_then_comma = "\"packages/my app\" apps/web".to_string();
    append_dir_to_sparse_input(&mut space_then_comma, "docs");
    assert_eq!(
        parse_sparse_dir_inputs(&space_then_comma),
        vec!["packages/my app", "apps/web", "docs"]
    );
    assert_eq!(
        parse_sparse_dir_inputs("\"packages/a,b\"\n'libs/my lib',apps/web"),
        vec!["packages/a,b", "libs/my lib", "apps/web"]
    );
}

#[test]
fn clone_wizard_options_propagate_partial_and_sparse_flags() {
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig::default());
    app.clone_wizard.clone_recurse_submodules = false;
    app.clone_wizard.clone_branch = "develop".into();
    app.clone_wizard.clone_shallow = true;
    app.clone_wizard.clone_shallow_depth = 5;
    app.clone_wizard.clone_partial_blobless = true;
    app.clone_wizard.clone_sparse_cone = true;

    let opts = app.current_clone_options();
    assert!(!opts.recurse_submodules);
    assert_eq!(opts.branch.as_deref(), Some("develop"));
    assert_eq!(opts.shallow_depth, Some(5));
    assert!(opts.partial_clone_blobless);
    assert!(opts.sparse_cone);
}

#[test]
fn sparse_checkout_folder_dialog_enforces_repo_containment() {
    let repo_dir = tempfile::TempDir::new().expect("repo");
    let sub_dir = repo_dir.path().join("packages/my app");
    std::fs::create_dir_all(&sub_dir).expect("mkdir sub");
    let outside_dir = tempfile::TempDir::new().expect("outside");

    let ctx = egui::Context::default();
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig {
        active_repo_path: Some(repo_dir.path().to_path_buf()),
        ..WorkspaceConfig::default()
    });

    app.handle_dialog_and_timeout_output(
        &ctx,
        JobOutput::FileDialogCompleted {
            target: DialogTarget::SparseCheckoutFolder,
            path: Some(outside_dir.path().to_path_buf()),
        },
    );
    assert!(app.modals.toast_is_error);
    assert!(app.modals.monorepo_scale.sparse_paths_input.is_empty());

    app.modals.toast_is_error = false;
    app.handle_dialog_and_timeout_output(
        &ctx,
        JobOutput::FileDialogCompleted {
            target: DialogTarget::SparseCheckoutFolder,
            path: Some(sub_dir),
        },
    );
    assert!(!app.modals.toast_is_error);
    assert_eq!(
        parse_sparse_dir_inputs(&app.modals.monorepo_scale.sparse_paths_input),
        vec!["packages/my app"]
    );
}

#[test]
fn monorepo_worker_round_trip_on_real_git_repo() {
    let tmp = tempfile::TempDir::new().expect("tempdir");
    let repo = tmp.path().to_path_buf();
    let mut engine = GitEngine::new();
    engine.run_git(&repo, &["init", "-b", "main"]).unwrap();
    engine.run_git(&repo, &["config", "user.name", "Dev"]).unwrap();
    engine.run_git(&repo, &["config", "user.email", "dev@example.com"]).unwrap();
    std::fs::create_dir_all(repo.join("apps/web")).unwrap();
    std::fs::create_dir_all(repo.join("libs/core")).unwrap();
    std::fs::write(repo.join("apps/web/a.txt"), "web\n").unwrap();
    std::fs::write(repo.join("libs/core/b.txt"), "core\n").unwrap();
    engine.run_git(&repo, &["add", "."]).unwrap();
    engine.commit(&repo, "init", false, false, false).unwrap();

    let ctx = egui::Context::default();
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig {
        active_repo_path: Some(repo.clone()),
        ..WorkspaceConfig::default()
    });
    let tr = app.config.i18n();

    let run_wait = |app: &mut CleverGitApp, op: MonorepoJobOp| {
        app.modals.monorepo_scale.busy = true;
        spawn_monorepo_job(
            &ctx,
            app.modals.monorepo_scale.job_tx.clone(),
            app.jobs.fs_suppress_handle.clone(),
            op,
            tr,
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        while app.modals.monorepo_scale.busy {
            app.poll_monorepo_jobs(&ctx);
            assert!(Instant::now() < deadline, "timed out waiting for monorepo job");
            std::thread::sleep(Duration::from_millis(10));
        }
        app.poll_monorepo_jobs(&ctx);
    };

    run_wait(&mut app, MonorepoJobOp::SparseInitCone { repo: repo.clone() });
    assert!(!app.modals.toast_is_error);
    assert!(app.modals.monorepo_scale.sparse_status.enabled);

    run_wait(
        &mut app,
        MonorepoJobOp::SparseSet {
            repo: repo.clone(),
            dirs: vec!["apps/web".into()],
        },
    );
    assert!(!app.modals.toast_is_error);
    assert!(repo.join("apps/web/a.txt").is_file());
    assert!(!repo.join("libs/core/b.txt").exists());

    run_wait(&mut app, MonorepoJobOp::SparseDisable { repo: repo.clone() });
    assert!(!app.modals.toast_is_error);
    assert!(!app.modals.monorepo_scale.sparse_status.enabled);
    assert!(repo.join("libs/core/b.txt").is_file());

    run_wait(
        &mut app,
        MonorepoJobOp::FsMonitorSetEnabled {
            repo,
            enabled: true,
        },
    );
    assert!(!app.modals.toast_is_error);
    assert!(app.modals.monorepo_scale.fsmonitor_status.enabled);
}

#[test]
fn ssh_keys_and_monorepo_modals_no_overlap_all_6_langs_1024x640() {
    for lang in ALL_LANGS {
        let ctx = make_ctx_for_lang(lang);
        let mut app = CleverGitApp::new_for_test(WorkspaceConfig {
            active_perspective: WindowPerspective::Standard,
            language: lang,
            active_repo_path: Some(PathBuf::from("/tmp/cg-m5-modals")),
            ..WorkspaceConfig::default()
        });
        app.modals.ssh_keys.open = true;
        app.modals.ssh_keys.selected_key_idx = Some(0);
        app.modals.ssh_keys.keys = vec![SshKeyMetadata {
            name: "id_ed25519_clevergit".into(),
            private_path: PathBuf::from("/tmp/.ssh/id_ed25519_clevergit"),
            public_path: Some(PathBuf::from("/tmp/.ssh/id_ed25519_clevergit.pub")),
            key_type: "ED25519".into(),
            fingerprint: "SHA256:abcdef123456".into(),
            comment: "dev@example.com".into(),
            public_key: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA dev@example.com".into(),
        }];
        let mut out = egui::FullOutput::default();
        for _ in 0..2 {
            out = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 640.0))),
                    ..Default::default()
                },
                |c| app.render_ssh_keys_modal(c),
            );
        }
        let tr = app.config.i18n();
        let ssh_lbl = format!("SshKeysModal-{lang:?}");
        assert_no_id_clashes(&out.shapes, &ssh_lbl);
        assert_no_text_rect_intersections(
            &out.shapes,
            egui::vec2(1024.0, 640.0),
            &[tr.ssh_mgr_title, tr.ssh_mgr_gen_btn, tr.ssh_mgr_test_btn, tr.btn_close],
            &ssh_lbl,
        );

        app.modals.ssh_keys.open = false;
        app.modals.monorepo_scale.open = true;
        app.modals.monorepo_scale.sparse_status = SparseCheckoutStatus {
            enabled: true,
            cone_mode: true,
            patterns: vec!["apps/web".into(), "packages/my app".into()],
        };
        app.modals.monorepo_scale.maintenance_status = MaintenanceStatus {
            enabled: true,
            auto_enabled: true,
            registered: true,
            strategy: Some("incremental".into()),
        };
        app.modals.monorepo_scale.fsmonitor_status = FsMonitorStatus {
            enabled: true,
            raw_value: Some("true".into()),
        };
        app.modals.monorepo_scale.discovered_top_dirs = vec!["apps".into(), "docs".into(), "libs".into()];

        for _ in 0..2 {
            out = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 640.0))),
                    ..Default::default()
                },
                |c| app.render_monorepo_scale_modal(c),
            );
        }
        let mono_lbl = format!("MonorepoModal-{lang:?}");
        assert_no_id_clashes(&out.shapes, &mono_lbl);
        assert_no_text_rect_intersections(
            &out.shapes,
            egui::vec2(1024.0, 640.0),
            &[tr.mono_title, tr.mono_sparse_init_cone, tr.mono_maint_run_now, tr.btn_close],
            &mono_lbl,
        );
    }
}

#[test]
fn clone_destination_card_no_overlap_all_6_langs() {
    for (w, h) in [(860.0, 560.0), (680.0, 480.0)] {
        for lang in ALL_LANGS {
            let ctx = make_ctx_for_lang(lang);
            let mut app = CleverGitApp::new_for_test(WorkspaceConfig {
                language: lang,
                ..WorkspaceConfig::default()
            });
            app.clone_wizard.clone_shallow = true;
            let mut out = egui::FullOutput::default();
            for _ in 0..2 {
                out = ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(w, h))),
                        ..Default::default()
                    },
                    |c| {
                        egui::CentralPanel::default().show(c, |ui| {
                            app.render_clone_destination_card(ui, c);
                        });
                    },
                );
            }
            let tr = app.config.i18n();
            let lbl = format!("CloneDestCard-{w}x{h}-{lang:?}");
            assert_no_id_clashes(&out.shapes, &lbl);
            assert_no_text_rect_intersections(
                &out.shapes,
                egui::vec2(w, h),
                &[
                    tr.clone_dest_section_title,
                    tr.clone_chk_partial_blobless,
                    tr.clone_chk_sparse_cone,
                ],
                &lbl,
            );
        }
    }
}

#[test]
fn ssh_keys_and_monorepo_long_error_status_no_overlap_all_6_langs_1024x640() {
    let long_err = "Operation failed: ssh-keygen or git sparse-checkout returned an unexpected diagnostic message exceeding the footer status width budget across locales".to_string();
    let keys: Vec<SshKeyMetadata> = (0..5)
        .map(|i| SshKeyMetadata {
            name: format!("id_ed25519_workstation_{i}"),
            private_path: PathBuf::from(format!("/tmp/.ssh/id_ed25519_workstation_{i}")),
            public_path: Some(PathBuf::from(format!("/tmp/.ssh/id_ed25519_workstation_{i}.pub"))),
            key_type: "ED25519".into(),
            fingerprint: format!("SHA256:abcdef1234567890_{i}"),
            comment: format!("dev{i}@example.com"),
            public_key: format!("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA dev{i}@example.com"),
        })
        .collect();

    for lang in ALL_LANGS {
        for show_pass in [false, true] {
            let ctx = make_ctx_for_lang(lang);
            let mut app = CleverGitApp::new_for_test(WorkspaceConfig {
                active_perspective: WindowPerspective::Standard,
                language: lang,
                active_repo_path: Some(PathBuf::from("/tmp/cg-m5-long-err")),
                ..WorkspaceConfig::default()
            });
            app.modals.ssh_keys.open = true;
            app.modals.ssh_keys.selected_key_idx = Some(0);
            app.modals.ssh_keys.show_passphrase = show_pass;
            app.modals.ssh_keys.keys = keys.clone();
            app.modals.ssh_keys.status = Some((true, long_err.clone()));

            let mut out = egui::FullOutput::default();
            for _ in 0..2 {
                out = ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 640.0))),
                        ..Default::default()
                    },
                    |c| app.render_ssh_keys_modal(c),
                );
            }
            let tr = app.config.i18n();
            let ssh_lbl = format!("SshKeysLongErr-pass={show_pass}-{lang:?}");
            assert_no_id_clashes(&out.shapes, &ssh_lbl);
            assert_no_text_rect_intersections(
                &out.shapes,
                egui::vec2(1024.0, 640.0),
                &[tr.ssh_mgr_title, tr.btn_close],
                &ssh_lbl,
            );
        }

        let ctx = make_ctx_for_lang(lang);
        let mut app = CleverGitApp::new_for_test(WorkspaceConfig {
            active_perspective: WindowPerspective::Standard,
            language: lang,
            active_repo_path: Some(PathBuf::from("/tmp/cg-m5-mono-long-err")),
            ..WorkspaceConfig::default()
        });
        app.modals.monorepo_scale.open = true;
        app.modals.monorepo_scale.discovered_top_dirs =
            (0..12).map(|i| format!("workspace_dir_{i}")).collect();
        app.modals.monorepo_scale.sparse_status = SparseCheckoutStatus {
            enabled: true,
            cone_mode: true,
            patterns: vec![
                "apps/web client".into(),
                "packages/my app".into(),
                "services/auth core".into(),
                "tools/dev cli".into(),
            ],
        };
        app.modals.monorepo_scale.status = Some((true, long_err.clone()));

        let mut out = egui::FullOutput::default();
        for _ in 0..2 {
            out = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 640.0))),
                    ..Default::default()
                },
                |c| app.render_monorepo_scale_modal(c),
            );
        }
        let tr = app.config.i18n();
        let mono_lbl = format!("MonorepoLongErr-{lang:?}");
        assert_no_id_clashes(&out.shapes, &mono_lbl);
        assert_no_text_rect_intersections(
            &out.shapes,
            egui::vec2(1024.0, 640.0),
            &[tr.mono_title, tr.btn_close],
            &mono_lbl,
        );
    }
}

#[test]
fn clone_from_url_ssh_panel_plus_dest_card_no_overlap_all_6_langs() {
    for (w, h) in [(860.0, 560.0), (680.0, 480.0)] {
        for lang in ALL_LANGS {
            let ctx = make_ctx_for_lang(lang);
            let mut app = CleverGitApp::new_for_test(WorkspaceConfig {
                language: lang,
                ..WorkspaceConfig::default()
            });
            app.clone_wizard.clone_url_input = "git@github.com:org/monorepo.git".into();
            app.clone_wizard.clone_shallow = true;
            app.clone_wizard.clone_partial_blobless = true;
            app.clone_wizard.clone_sparse_cone = true;
            let mut out = egui::FullOutput::default();
            for _ in 0..2 {
                out = ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(w, h))),
                        ..Default::default()
                    },
                    |c| {
                        egui::CentralPanel::default().show(c, |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("test_clone_url_dest_scroll")
                                .show(ui, |ui| {
                                    app.render_clone_from_url_tab(ui, c);
                                    ui.add_space(8.0);
                                    app.render_clone_destination_card(ui, c);
                                });
                        });
                    },
                );
            }
            let tr = app.config.i18n();
            let lbl = format!("CloneUrlSshDest-{w}x{h}-{lang:?}");
            assert_no_id_clashes(&out.shapes, &lbl);
            let req: Vec<&str> = if h >= 560.0 {
                vec![
                    tr.clone_ssh_title,
                    tr.clone_ssh_accept_new_chk,
                    tr.clone_ssh_test_btn,
                    tr.clone_chk_partial_blobless,
                    tr.clone_chk_sparse_cone,
                ]
            } else {
                vec![
                    tr.clone_ssh_title,
                    tr.clone_ssh_accept_new_chk,
                    tr.clone_ssh_test_btn,
                ]
            };
            assert_no_text_rect_intersections(&out.shapes, egui::vec2(w, h), &req, &lbl);
        }
    }
}

#[test]
fn parse_sparse_dir_inputs_preserves_apostrophes_and_internal_quotes() {
    assert_eq!(
        parse_sparse_dir_inputs("packages/user's-app, docs"),
        vec!["packages/user's-app", "docs"]
    );
    assert_eq!(
        parse_sparse_dir_inputs("apps/a'b/c, apps/d'e/f"),
        vec!["apps/a'b/c", "apps/d'e/f"]
    );
    let mut buf = String::new();
    append_dir_to_sparse_input(&mut buf, "packages/user's app");
    append_dir_to_sparse_input(&mut buf, "apps/O'Reilly");
    append_dir_to_sparse_input(&mut buf, "apps/O'Reilly");
    assert_eq!(
        parse_sparse_dir_inputs(&buf),
        vec!["packages/user's app", "apps/O'Reilly"]
    );
}

