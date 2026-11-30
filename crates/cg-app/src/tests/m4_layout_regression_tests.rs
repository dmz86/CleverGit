use std::path::PathBuf;
use std::sync::Arc;

use cg_core::{LanguagePreference, WindowPerspective, WorkspaceConfig};
use cg_git::{CommitNode, FileChangeKind, FileStatusEntry};
use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, RawInput, Rect};

use super::dock_layout_tests::assert_no_text_rect_intersections;
use super::{collect_egui_text_rects, collect_egui_text_shapes};
use crate::app::CleverGitApp;
use crate::state::caches::DiffPairMeta;
use crate::widgets::binary_preview::{
    BinaryFormatKind, BinaryPairPreview, BinaryPreviewScope, BinarySidePreview, DecodedImageData,
    format_hex_dump_lines,
};
use crate::widgets::image_diff::ImageDiffTextureCache;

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

fn run_1024x640(
    ctx: &egui::Context,
    app: &mut CleverGitApp,
    file_compare_only: bool,
    input: RawInput,
) -> egui::FullOutput {
    ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 640.0))),
            ..input
        },
        |c| {
            if file_compare_only {
                app.render_file_compare_modal(c);
            } else {
                app.handle_shortcuts(c);
                app.render_obsidian_frame(c);
            }
        },
    )
}

fn click_at(
    ctx: &egui::Context,
    app: &mut CleverGitApp,
    file_compare_only: bool,
    pos: Pos2,
) -> egui::FullOutput {
    let _ = run_1024x640(
        ctx,
        app,
        file_compare_only,
        RawInput {
            events: vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
            ..Default::default()
        },
    );
    let _ = run_1024x640(
        ctx,
        app,
        file_compare_only,
        RawInput {
            events: vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        },
    );
    run_1024x640(ctx, app, file_compare_only, RawInput::default())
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

fn dummy_img(w: usize, h: usize, fill: egui::Color32) -> Option<DecodedImageData> {
    Some(DecodedImageData {
        width: w,
        height: h,
        color_image: Arc::new(egui::ColorImage::new([w, h], fill)),
    })
}

fn make_binary_meta(path: &str, old_side: BinarySidePreview, new_side: BinarySidePreview) -> DiffPairMeta {
    DiffPairMeta {
        old_is_binary: true,
        new_is_binary: true,
        old_byte_len: old_side.byte_len,
        new_byte_len: new_side.byte_len,
        binary_preview: Some(BinaryPairPreview {
            path: path.to_string(),
            old: old_side,
            new: new_side,
        }),
        ..Default::default()
    }
}

fn setup_binary_app(persp: WindowPerspective, lang: LanguagePreference, path: &str, meta: DiffPairMeta) -> CleverGitApp {
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig {
        active_perspective: persp,
        language: lang,
        active_repo_path: Some(PathBuf::from("/tmp/cg-m4-reg-test")),
        ..WorkspaceConfig::default()
    });
    if persp == WindowPerspective::LogGraph {
        let oid = "1111111111111111111111111111111111111111".to_string();
        app.snapshot.commits = vec![CommitNode {
            oid: oid.clone(),
            short_oid: "1111111".into(),
            parents: Vec::new(),
            author_name: "Alice".into(),
            author_email: "alice@example.com".into(),
            timestamp: 1_700_000_000,
            date_relative: "1m".into(),
            subject: "chore: binary asset".into(),
            body: String::new(),
            refs: Vec::new(),
            is_head: true,
            is_unpushed: false,
            is_signed: false,
        }];
        app.selection.selected_commit_oid = Some(oid);
        app.selection.selected_commit_file_path = Some(path.to_string());
        app.selection.selected_commit_file_meta = Some(meta);
    } else {
        app.selection.selected_file_path = Some(path.to_string());
        app.selection.current_diff_meta = Some(meta);
    }
    app
}

fn find_text_rect(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<Rect> {
    collect_egui_text_rects(shapes)
        .into_iter()
        .find(|(t, _, _)| t == needle)
        .map(|(_, r, clip)| r.intersect(clip))
}

fn find_mode_button_rect(
    shapes: &[egui::epaint::ClippedShape],
    mode_lbl: &str,
    anchor_lbl: &str,
) -> Option<Rect> {
    let rects = collect_egui_text_rects(shapes);
    let anchor = rects
        .iter()
        .rfind(|(t, _, _)| t == anchor_lbl)
        .map(|(_, r, clip)| r.intersect(*clip))?;
    rects
        .iter()
        .filter(|(t, _, _)| t == mode_lbl)
        .map(|(_, r, clip)| r.intersect(*clip))
        .min_by(|a, b| {
            let da = (a.center().y - anchor.center().y).abs();
            let db = (b.center().y - anchor.center().y).abs();
            da.total_cmp(&db)
        })
}

fn assert_hex_below_old_header(shapes: &[egui::epaint::ClippedShape], old_hdr_lbl: &str, ctx_lbl: &str) {
    let old_hdr = find_text_rect(shapes, old_hdr_lbl)
        .unwrap_or_else(|| panic!("[{ctx_lbl}] missing old header {old_hdr_lbl:?}"));
    let rects = collect_egui_text_rects(shapes);
    let hex_row = rects
        .iter()
        .find(|(t, _, _)| t.starts_with("00000000  41 41"))
        .map(|(_, r, clip)| r.intersect(*clip))
        .unwrap_or_else(|| panic!("[{ctx_lbl}] missing hex row starting with 00000000  41 41"));
    assert!(
        hex_row.top() >= old_hdr.bottom() - 1.0,
        "[{ctx_lbl}] hex row {hex_row:?} rendered beside/above header {old_hdr:?}"
    );
}

#[test]
fn bug1_binary_preview_hex_and_image_switch_no_squish_or_clip_at_1024x640_all_langs() {
    let hex_32 = format_hex_dump_lines(&vec![0x41u8; 1024]);
    let hex_64 = format_hex_dump_lines(&vec![0x41u8; 2048]);
    let png_meta = make_binary_meta(
        "assets/hero.png",
        BinarySidePreview {
            exists: true,
            byte_len: 184_320,
            is_truncated: false,
            format_kind: BinaryFormatKind::PngImage,
            image: dummy_img(1024, 1024, egui::Color32::from_rgb(30, 80, 140)),
            hex_lines: hex_32,
        },
        BinarySidePreview {
            exists: true,
            byte_len: 189_440,
            is_truncated: false,
            format_kind: BinaryFormatKind::PngImage,
            image: dummy_img(1024, 1024, egui::Color32::from_rgb(50, 140, 80)),
            hex_lines: format_hex_dump_lines(&vec![0x42u8; 1024]),
        },
    );
    let wasm_meta = make_binary_meta(
        "dist/module.wasm",
        BinarySidePreview {
            exists: true,
            byte_len: 1_234_567,
            is_truncated: true,
            format_kind: BinaryFormatKind::WebAssembly,
            image: None,
            hex_lines: hex_64,
        },
        BinarySidePreview {
            exists: true,
            byte_len: 2_345_678,
            is_truncated: true,
            format_kind: BinaryFormatKind::WebAssembly,
            image: None,
            hex_lines: format_hex_dump_lines(&vec![0x43u8; 2048]),
        },
    );

    for persp in [
        WindowPerspective::LogGraph,
        WindowPerspective::Standard,
        WindowPerspective::WorkingTree,
    ] {
        for lang in ALL_LANGS {
            let ctx = make_ctx_for_lang(lang);
            let mut app = setup_binary_app(persp, lang, "assets/hero.png", png_meta.clone());
            let _ = run_1024x640(&ctx, &mut app, false, RawInput::default());
            let img_out = run_1024x640(&ctx, &mut app, false, RawInput::default());
            let tr = app.config.i18n();
            let req = [
                tr.diff_binary_title,
                tr.binary_hex_tab,
                tr.binary_image_tab,
                tr.bin_old_base,
                tr.bin_new_target,
            ];
            let lbl = format!("Bug1-PNG-{persp:?}-{lang:?}");
            assert_no_id_clashes(&img_out.shapes, &lbl);
            assert_no_text_rect_intersections(&img_out.shapes, egui::vec2(1024.0, 640.0), &req, &lbl);

            let hex_btn = find_text_rect(&img_out.shapes, tr.binary_hex_tab)
                .expect("binary_hex_tab rect");
            let hex_out = click_at(&ctx, &mut app, false, hex_btn.center());
            let hex_lbl = format!("Bug1-PNG-Hex-{persp:?}-{lang:?}");
            assert_no_id_clashes(&hex_out.shapes, &hex_lbl);
            assert_no_text_rect_intersections(&hex_out.shapes, egui::vec2(1024.0, 640.0), &req, &hex_lbl);
            assert_hex_below_old_header(&hex_out.shapes, tr.bin_old_base, &hex_lbl);

            let ctx_w = make_ctx_for_lang(lang);
            let mut app_w = setup_binary_app(persp, lang, "dist/module.wasm", wasm_meta.clone());
            let _ = run_1024x640(&ctx_w, &mut app_w, false, RawInput::default());
            let out_w = run_1024x640(&ctx_w, &mut app_w, false, RawInput::default());
            let wasm_lbl = format!("Bug1-WASM-{persp:?}-{lang:?}");
            assert_no_id_clashes(&out_w.shapes, &wasm_lbl);
            assert_no_text_rect_intersections(&out_w.shapes, egui::vec2(1024.0, 640.0), &req, &wasm_lbl);
            assert_hex_below_old_header(&out_w.shapes, tr.bin_old_base, &wasm_lbl);
        }
    }
}

#[test]
fn bug2_image_diff_four_modes_all_perspectives_at_1024x640_all_langs() {
    let identical_meta = make_binary_meta(
        "assets/icon.png",
        BinarySidePreview {
            exists: true,
            byte_len: 16_384,
            is_truncated: false,
            format_kind: BinaryFormatKind::PngImage,
            image: dummy_img(64, 64, egui::Color32::from_rgb(20, 60, 120)),
            hex_lines: Vec::new(),
        },
        BinarySidePreview {
            exists: true,
            byte_len: 16_384,
            is_truncated: false,
            format_kind: BinaryFormatKind::PngImage,
            image: dummy_img(64, 64, egui::Color32::from_rgb(20, 60, 120)),
            hex_lines: Vec::new(),
        },
    );

    for (persp, is_fc) in [
        (WindowPerspective::LogGraph, false),
        (WindowPerspective::Standard, false),
        (WindowPerspective::WorkingTree, false),
        (WindowPerspective::Standard, true),
    ] {
        for lang in ALL_LANGS {
            let ctx = make_ctx_for_lang(lang);
            let mut app = setup_binary_app(persp, lang, "assets/icon.png", identical_meta.clone());
            if is_fc {
                app.modals.file_compare.open = true;
                app.modals.file_compare.title_path = "assets/icon.png".into();
                app.modals.file_compare.old_label = "HEAD".into();
                app.modals.file_compare.new_label = "WT".into();
                app.modals.file_compare.generation = 1;
                app.modals.file_compare.meta = Some(identical_meta.clone());
            }
            let _ = run_1024x640(&ctx, &mut app, is_fc, RawInput::default());
            let mut out = run_1024x640(&ctx, &mut app, is_fc, RawInput::default());
            let tr = app.config.i18n();
            let base_req = [
                tr.img_diff_mode_sbs,
                tr.img_diff_mode_swipe,
                tr.img_diff_mode_onion,
                tr.img_diff_mode_pixel,
            ];
            for (mode_lbl, extra_req) in [
                (tr.img_diff_mode_sbs, None),
                (tr.img_diff_mode_swipe, Some(tr.img_diff_swipe_pos)),
                (tr.img_diff_mode_onion, Some(tr.img_diff_onion_opacity)),
                (tr.img_diff_mode_pixel, Some(tr.img_diff_identical)),
            ] {
                let btn = find_mode_button_rect(&out.shapes, mode_lbl, tr.img_diff_mode_swipe)
                    .unwrap_or_else(|| panic!("missing mode btn {mode_lbl:?} ({persp:?}, fc={is_fc}, {lang:?})"));
                out = click_at(&ctx, &mut app, is_fc, btn.center());
                if mode_lbl == tr.img_diff_mode_pixel {
                    out = run_1024x640(&ctx, &mut app, is_fc, RawInput::default());
                }
                let tag = format!("Bug2-{persp:?}-fc={is_fc}-{lang:?}-{mode_lbl}");
                assert_no_id_clashes(&out.shapes, &tag);
                let mut req: Vec<&str> = base_req.to_vec();
                if let Some(ex) = extra_req {
                    req.push(ex);
                }
                assert_no_text_rect_intersections(&out.shapes, egui::vec2(1024.0, 640.0), &req, &tag);
            }

            let changed_meta = make_binary_meta(
                "assets/icon.png",
                identical_meta.binary_preview.as_ref().unwrap().old.clone(),
                BinarySidePreview {
                    exists: true,
                    byte_len: 16_384,
                    is_truncated: false,
                    format_kind: BinaryFormatKind::PngImage,
                    image: dummy_img(64, 64, egui::Color32::from_rgb(200, 40, 40)),
                    hex_lines: Vec::new(),
                },
            );
            app.caches.bump_diff();
            app.caches.bump_commit_diff();
            if is_fc {
                app.modals.file_compare.generation += 1;
                app.modals.file_compare.meta = Some(changed_meta);
            } else if persp == WindowPerspective::LogGraph {
                app.selection.selected_commit_file_meta = Some(changed_meta);
            } else {
                app.selection.current_diff_meta = Some(changed_meta);
            }
            let _ = run_1024x640(&ctx, &mut app, is_fc, RawInput::default());
            let px_btn = find_mode_button_rect(&out.shapes, tr.img_diff_mode_pixel, tr.img_diff_mode_swipe)
                .expect("pixel btn");
            let _ = click_at(&ctx, &mut app, is_fc, px_btn.center());
            let out_px = run_1024x640(&ctx, &mut app, is_fc, RawInput::default());
            let changed_lbl = format!("{} 4096 / 4096", tr.img_diff_changed_pixels);
            let mut req_px: Vec<&str> = base_req.to_vec();
            req_px.push(changed_lbl.as_str());
            let tag_px = format!("Bug2-PixelChanged-{persp:?}-fc={is_fc}-{lang:?}");
            assert_no_id_clashes(&out_px.shapes, &tag_px);
            assert_no_text_rect_intersections(&out_px.shapes, egui::vec2(1024.0, 640.0), &req_px, &tag_px);
        }
    }
}

#[test]
fn bug3_status_bar_extreme_ai_job_error_toast_and_counts_no_overlap_at_1024x640_all_langs() {
    let mut files = Vec::new();
    for i in 0..8 {
        files.push(FileStatusEntry {
            path: format!("src/mod_{i}.rs"),
            orig_path: None,
            index_status: FileChangeKind::Clean,
            worktree_status: FileChangeKind::Modified,
            is_conflicted: false,
            is_submodule: false,
        });
    }
    for i in 0..5 {
        files.push(FileStatusEntry {
            path: format!("src/staged_{i}.rs"),
            orig_path: None,
            index_status: FileChangeKind::Added,
            worktree_status: FileChangeKind::Clean,
            is_conflicted: false,
            is_submodule: false,
        });
    }
    for i in 0..5 {
        files.push(FileStatusEntry {
            path: format!("src/clean_{i}.rs"),
            orig_path: None,
            index_status: FileChangeKind::Clean,
            worktree_status: FileChangeKind::Clean,
            is_conflicted: false,
            is_submodule: false,
        });
    }

    for lang in ALL_LANGS {
        for detached in [false, true] {
            let ctx = make_ctx_for_lang(lang);
            let mut app = CleverGitApp::new_for_test(WorkspaceConfig {
                active_perspective: WindowPerspective::LogGraph,
                language: lang,
                active_repo_path: Some(PathBuf::from("/tmp/cg-bug3-status")),
                ..WorkspaceConfig::default()
            });
            app.snapshot.is_detached_head = detached;
            app.snapshot.head_branch =
                "feature/clevergit-2.2-daily-driver-perfection-extreme-branch-6".to_string();
            app.snapshot.ahead = 999;
            app.snapshot.behind = 888;
            app.snapshot.files = files.clone();
            let _ = app.jobs.alloc_slot(
                crate::worker::JobSlot::AiOp,
                "AI: Explaining diff for src/widgets/binary_preview.rs...",
                std::time::Duration::from_secs(30),
            );
            app.modals.toast_is_error = true;
            app.modals.status_toast =
                "Filter failed: regex parse error: unclosed group '[unclosed('".to_string();

            let _ = run_1024x640(&ctx, &mut app, false, RawInput::default());
            let out = run_1024x640(&ctx, &mut app, false, RawInput::default());
            let tr = app.config.i18n();
            let ai_lbl = format!("AI: {}", app.config.ai.provider.label());
            let console_lbl = format!("{} (0)", tr.status_git_console);
            let fetch_lbl = if app.config.auto_fetch_enabled {
                format!(
                    "{} ({}m)",
                    tr.status_auto_fetch_active, app.config.auto_fetch_interval_mins
                )
            } else {
                tr.status_auto_fetch_paused.to_string()
            };
            let tag = format!("Bug3-{lang:?}-detached={detached}");
            assert_no_id_clashes(&out.shapes, &tag);
            assert_no_text_rect_intersections(
                &out.shapes,
                egui::vec2(1024.0, 640.0),
                &[
                    tr.ai_cancel_btn,
                    tr.status_dismiss,
                    ai_lbl.as_str(),
                    console_lbl.as_str(),
                    fetch_lbl.as_str(),
                ],
                &tag,
            );
        }
    }
}

#[test]
fn bug4_binary_texture_cache_scopes_isolated_at_equal_generations() {
    let ctx = egui::Context::default();
    let mut cache = ImageDiffTextureCache::default();
    let mk = |name: &str, dim: usize| {
        ctx.load_texture(
            name,
            egui::ColorImage::new([dim, dim], egui::Color32::WHITE),
            egui::TextureOptions::NEAREST,
        )
    };
    let wt = cache.get_or_insert((1, BinaryPreviewScope::WorkingTree, 0, 0), || mk("wt", 8));
    let cd = cache.get_or_insert((1, BinaryPreviewScope::CommitDiff, 0, 0), || mk("cd", 16));
    let fc = cache.get_or_insert((1, BinaryPreviewScope::FileCompare, 0, 0), || mk("fc", 32));
    assert_eq!((wt.size(), cd.size(), fc.size()), ([8, 8], [16, 16], [32, 32]));

    cache.evict_scope(BinaryPreviewScope::CommitDiff);
    assert_eq!(cache.len(), 2);
    assert_eq!(
        cache.get_or_insert((1, BinaryPreviewScope::WorkingTree, 0, 0), || mk("bad", 4)).size(),
        [8, 8]
    );
    assert_eq!(
        cache.get_or_insert((1, BinaryPreviewScope::FileCompare, 0, 0), || mk("bad", 4)).size(),
        [32, 32]
    );

    let wt_meta = make_binary_meta(
        "wt.png",
        BinarySidePreview {
            exists: true,
            byte_len: 64,
            is_truncated: false,
            format_kind: BinaryFormatKind::PngImage,
            image: dummy_img(8, 8, egui::Color32::RED),
            hex_lines: Vec::new(),
        },
        BinarySidePreview {
            exists: true,
            byte_len: 64,
            is_truncated: false,
            format_kind: BinaryFormatKind::PngImage,
            image: dummy_img(8, 8, egui::Color32::GREEN),
            hex_lines: Vec::new(),
        },
    );
    let cd_meta = make_binary_meta(
        "cd.png",
        BinarySidePreview {
            exists: true,
            byte_len: 256,
            is_truncated: false,
            format_kind: BinaryFormatKind::PngImage,
            image: dummy_img(16, 16, egui::Color32::BLUE),
            hex_lines: Vec::new(),
        },
        BinarySidePreview {
            exists: true,
            byte_len: 256,
            is_truncated: false,
            format_kind: BinaryFormatKind::PngImage,
            image: dummy_img(16, 16, egui::Color32::YELLOW),
            hex_lines: Vec::new(),
        },
    );
    let fc_meta = make_binary_meta(
        "fc.png",
        BinarySidePreview {
            exists: true,
            byte_len: 1024,
            is_truncated: false,
            format_kind: BinaryFormatKind::PngImage,
            image: dummy_img(32, 32, egui::Color32::WHITE),
            hex_lines: Vec::new(),
        },
        BinarySidePreview {
            exists: true,
            byte_len: 1024,
            is_truncated: false,
            format_kind: BinaryFormatKind::PngImage,
            image: dummy_img(32, 32, egui::Color32::BLACK),
            hex_lines: Vec::new(),
        },
    );

    let mut app = setup_binary_app(
        WindowPerspective::WorkingTree,
        LanguagePreference::English,
        "wt.png",
        wt_meta,
    );
    app.caches.diff_generation = 1;
    app.caches.commit_diff_generation = 1;
    let _ = run_1024x640(&ctx, &mut app, false, RawInput::default());
    assert_eq!(app.caches.binary_textures.len(), 2);

    app.config.active_perspective = WindowPerspective::LogGraph;
    let oid = "2222222222222222222222222222222222222222".to_string();
    app.snapshot.commits = vec![CommitNode {
        oid: oid.clone(),
        short_oid: "2222222".into(),
        parents: Vec::new(),
        author_name: "Bob".into(),
        author_email: "bob@example.com".into(),
        timestamp: 1_700_000_000,
        date_relative: "1m".into(),
        subject: "chore: img".into(),
        body: String::new(),
        refs: Vec::new(),
        is_head: true,
        is_unpushed: false,
        is_signed: false,
    }];
    app.selection.selected_commit_oid = Some(oid);
    app.selection.selected_commit_file_path = Some("cd.png".into());
    app.selection.selected_commit_file_meta = Some(cd_meta);
    let _ = run_1024x640(&ctx, &mut app, false, RawInput::default());
    assert_eq!(app.caches.binary_textures.len(), 4);

    app.modals.file_compare.open = true;
    app.modals.file_compare.generation = 1;
    app.modals.file_compare.title_path = "fc.png".into();
    app.modals.file_compare.old_label = "HEAD".into();
    app.modals.file_compare.new_label = "WT".into();
    app.modals.file_compare.meta = Some(fc_meta);
    let _ = run_1024x640(&ctx, &mut app, true, RawInput::default());
    assert_eq!(app.caches.binary_textures.len(), 6);

    assert_eq!(
        app.caches
            .binary_textures
            .get_or_insert((1, BinaryPreviewScope::WorkingTree, 0, 0), || mk("x", 1))
            .size(),
        [8, 8]
    );
    assert_eq!(
        app.caches
            .binary_textures
            .get_or_insert((1, BinaryPreviewScope::CommitDiff, 0, 0), || mk("x", 1))
            .size(),
        [16, 16]
    );
    assert_eq!(
        app.caches
            .binary_textures
            .get_or_insert((1, BinaryPreviewScope::FileCompare, 0, 0), || mk("x", 1))
            .size(),
        [32, 32]
    );
}
