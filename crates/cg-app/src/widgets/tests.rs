use std::collections::{BTreeSet, HashMap};

use cg_core::{I18N_EN, I18N_JA, ThemePalette, WorkspaceConfig};
use cg_diff::{DiffLineKind, SideBySideCell};
use cg_git::{FileChangeKind, FileContent, FileStatusEntry};
use eframe::egui::{self, Pos2, Rect, Vec2};

use super::binary_preview::{
    BinaryFormatKind, build_binary_pair_preview, detect_binary_format, format_hex_dump_lines,
    render_binary_pair_preview,
};
use super::diff_search::{
    DiffSearchBarAction, DiffSearchMatch, DiffSearchState, find_match_byte_ranges,
    render_diff_search_bar,
};
use super::file_table::{
    FileDragPayload, FileTableAction, render_three_col_file_table_multi,
};
use super::split_button::split_button;
use super::splitter::render_tile_header_grip;
use super::virtual_diff::{
    SbsLineRenderOptions, SbsPatchAction, paint_sbs_line_pair_with_options,
};
use crate::state::caches::SyntaxLayoutJobCache;
use crate::syntax::SyntaxLanguage;

#[test]
fn test_diff_search_utf8_case_insensitive_and_navigation() {
    let hay = "Café alpha ALPHA café \u{1F980}";
    let ranges = find_match_byte_ranges(hay, "CAFÉ", false);
    assert_eq!(ranges.len(), 2);
    assert_eq!(&hay[ranges[0].0..ranges[0].1], "Café");
    assert_eq!(&hay[ranges[1].0..ranges[1].1], "café");

    assert!(find_match_byte_ranges(hay, "", false).is_empty());
    assert!(find_match_byte_ranges("", "a", true).is_empty());
    assert_eq!(find_match_byte_ranges(hay, "alpha", true).len(), 1);

    let mut st = DiffSearchState::default();
    st.open_and_focus();
    assert!(st.open && st.focus_requested);
    st.set_matches(
        1,
        vec![
            DiffSearchMatch {
                row_idx: 2,
                side: 0,
                byte_start: 0,
                byte_end: 4,
            },
            DiffSearchMatch {
                row_idx: 5,
                side: 1,
                byte_start: 3,
                byte_end: 7,
            },
        ],
    );
    assert_eq!(st.active_match_idx, 0);
    st.step_next();
    assert_eq!(st.active_match_idx, 1);
    st.step_next();
    assert_eq!(st.active_match_idx, 0);
    st.step_prev();
    assert_eq!(st.active_match_idx, 1);
    assert_eq!(st.matches_for_row(5, 1), vec![(3, 7, true)]);
    st.close();
    assert!(!st.open);
}

#[test]
fn test_render_diff_search_bar_headless() {
    let ctx = egui::Context::default();
    let palette = ThemePalette::dark();
    let mut state = DiffSearchState::default();
    state.open_and_focus();
    state.query = "alpha".to_string();
    state.set_matches(
        42,
        vec![DiffSearchMatch {
            row_idx: 0,
            side: 0,
            byte_start: 0,
            byte_end: 5,
        }],
    );

    let mut action = DiffSearchBarAction::None;
    let out = ctx.run(Default::default(), |ctx| {
        egui::TopBottomPanel::top("search_test").show(ctx, |ui| {
            action = render_diff_search_bar(ui, &mut state, &palette, &I18N_EN);
        });
    });
    assert_eq!(action, DiffSearchBarAction::None);
    assert!(!out.shapes.is_empty());
}

#[test]
fn test_binary_preview_magic_bytes_image_decode_and_hex() {
    assert_eq!(detect_binary_format("a.bin", b"\x7fELF\x02\x01", &I18N_EN).0, "ELF Binary");
    assert_eq!(detect_binary_format("a.bin", b"%PDF-1.7", &I18N_EN).0, "PDF Document");
    assert_eq!(detect_binary_format("a.bin", b"PK\x03\x04", &I18N_EN).0, "ZIP Archive");

    let mut png_bytes = Vec::new();
    let img = image::DynamicImage::new_rgba8(6, 4);
    img.write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
        .expect("encode png");

    let new_fc = FileContent::from_bytes(png_bytes, true);
    let preview = build_binary_pair_preview("assets/logo.png", None, Some(&new_fc));
    assert!(!preview.old.exists);
    assert!(preview.new.exists);
    assert_eq!(preview.new.format_kind, BinaryFormatKind::PngImage);
    assert_eq!(preview.new.format_kind.label(&I18N_JA), I18N_JA.bin_fmt_png);
    let decoded = preview.new.image.as_ref().expect("decoded png");
    assert_eq!((decoded.width, decoded.height), (6, 4));
    assert!(!preview.new.hex_lines.is_empty());

    let hex = format_hex_dump_lines(&vec![0xABu8; 2048]);
    assert_eq!(hex.len(), 64);

    let ctx = egui::Context::default();
    let palette = ThemePalette::dark();
    let mut cache = HashMap::new();
    let out = ctx.run(Default::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            render_binary_pair_preview(ui, &preview, &mut cache, 1, &palette, &I18N_EN);
        });
    });
    assert!(!out.shapes.is_empty());
    assert_eq!(cache.len(), 1);
}

#[test]
fn test_virtual_diff_sbs_staged_polarity_and_line_actions() {
    let ctx = egui::Context::default();
    let palette = ThemePalette::dark();
    let mut jobs = SyntaxLayoutJobCache::default();
    let left = SideBySideCell {
        lineno: 10,
        text: "    let old_val = 1;".to_string(),
        kind: DiffLineKind::Deletion,
        line_idx_in_hunk: 0,
        segments: vec![("    let old_val = 1;".to_string(), true)],
        moved_group_id: None,
    };
    let right = SideBySideCell {
        lineno: 10,
        text: "    let new_val = 2;".to_string(),
        kind: DiffLineKind::Addition,
        line_idx_in_hunk: 1,
        segments: vec![("    let new_val = 2;".to_string(), true)],
        moved_group_id: None,
    };

    for staged in [false, true] {
        let mut split = 0.5;
        let mut pending: Option<SbsPatchAction> = None;
        let opts = SbsLineRenderOptions {
            row_index: 0,
            selection_scope_id: egui::Id::new("test_sbs_scope"),
            selected_file_staged: staged,
            hunk_index: 0,
            is_first_in_group: true,
            is_modified_pair: true,
            h_scroll_x: 12.0,
            lang: SyntaxLanguage::Rust,
            left_search_matches: &[(8, 15, true)],
            right_search_matches: &[(8, 15, false)],
            enable_line_actions: true,
        };
        let out = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint_sbs_line_pair_with_options(
                    ui,
                    &palette,
                    &mut jobs,
                    &mut split,
                    &opts,
                    Some(&left),
                    Some(&right),
                    &mut pending,
                );
            });
        });
        let mut collected = Vec::new();
        crate::tests::collect_egui_text_shapes(&out.shapes, &mut collected);
        if staged {
            assert!(collected.iter().any(|t| t == "<<"));
            assert!(!collected.iter().any(|t| t == "x"));
            assert!(collected.iter().any(|t| t == "-L"));
        } else {
            assert!(collected.iter().any(|t| t == ">>"));
            assert!(collected.iter().any(|t| t == "x"));
            assert!(collected.iter().any(|t| t == "+L"));
        }
    }
}

#[test]
fn test_file_table_multi_select_and_accessible_widgets() {
    let ctx = egui::Context::default();
    let palette = ThemePalette::dark();
    let files = vec![
        FileStatusEntry {
            path: "src/a.rs".to_string(),
            orig_path: None,
            index_status: FileChangeKind::Clean,
            worktree_status: FileChangeKind::Modified,
            is_conflicted: false,
            is_submodule: false,
        },
        FileStatusEntry {
            path: "src/b.rs".to_string(),
            orig_path: None,
            index_status: FileChangeKind::Clean,
            worktree_status: FileChangeKind::Untracked,
            is_conflicted: false,
            is_submodule: false,
        },
    ];
    let mut selected = BTreeSet::new();
    selected.insert("src/a.rs".to_string());
    selected.insert("src/b.rs".to_string());
    let mut layout = crate::state::WorkspaceLayoutState::from_config(&WorkspaceConfig::default());

    let payload = FileDragPayload {
        from_staged: false,
        paths: vec!["src/a.rs".to_string()],
    };
    assert_eq!(payload.paths.len(), 1);

    let out = ctx.run(Default::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let act: Option<FileTableAction> = render_three_col_file_table_multi(
                ui,
                "test_multi_tbl",
                &[0, 1],
                &files,
                false,
                true,
                160.0,
                &selected,
                false,
                Some(false),
                crate::state::caches_filters::FileSortSpec::default(),
                &I18N_EN,
                &palette,
            );
            assert!(act.is_none());
            let _ = split_button(ui, "pull_test", "pull", "Pull", false, &palette, |_| {});
            render_tile_header_grip(
                ui,
                &mut layout,
                &palette,
                cg_core::WindowPerspective::Standard,
                crate::state::WorkspaceTile::Files,
                "Files",
                120.0,
            );
            super::paint_focus_ring(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(20.0, 20.0)),
                egui::CornerRadius::same(4),
                &palette,
            );
        });
    });
    assert!(!out.shapes.is_empty());
}

fn render_mm_split_tables_frame(
    ctx: &egui::Context,
    files: &[FileStatusEntry],
    selected: &BTreeSet<String>,
    palette: &ThemePalette,
    input: egui::RawInput,
) -> (egui::FullOutput, Option<FileTableAction>, Option<FileTableAction>) {
    let mut wt_act: Option<FileTableAction> = None;
    let mut staged_act: Option<FileTableAction> = None;
    let out = ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 500.0))),
            ..input
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                wt_act = render_three_col_file_table_multi(
                    ui,
                    "wt_tbl",
                    &[0, 1],
                    files,
                    false,
                    true,
                    160.0,
                    selected,
                    false,
                    Some(false),
                    crate::state::caches_filters::FileSortSpec::default(),
                    &I18N_EN,
                    palette,
                );
                ui.add_space(16.0);
                staged_act = render_three_col_file_table_multi(
                    ui,
                    "staged_tbl",
                    &[0],
                    files,
                    true,
                    true,
                    160.0,
                    selected,
                    false,
                    Some(false),
                    crate::state::caches_filters::FileSortSpec::default(),
                    &I18N_EN,
                    palette,
                );
            });
        },
    );
    (out, wt_act, staged_act)
}

fn simulate_mm_table_drag(
    ctx: &egui::Context,
    files: &[FileStatusEntry],
    selected: &BTreeSet<String>,
    palette: &ThemePalette,
    start_pos: Pos2,
) -> Option<FileDragPayload> {
    let _ = render_mm_split_tables_frame(
        ctx,
        files,
        selected,
        palette,
        egui::RawInput {
            events: vec![
                egui::Event::PointerMoved(start_pos),
                egui::Event::PointerButton {
                    pos: start_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        },
    );
    let _ = render_mm_split_tables_frame(
        ctx,
        files,
        selected,
        palette,
        egui::RawInput {
            events: vec![egui::Event::PointerMoved(start_pos + Vec2::new(18.0, 2.0))],
            ..Default::default()
        },
    );
    let payload = egui::DragAndDrop::payload::<FileDragPayload>(ctx).map(|p| (*p).clone());
    let _ = render_mm_split_tables_frame(
        ctx,
        files,
        selected,
        palette,
        egui::RawInput {
            events: vec![egui::Event::PointerButton {
                pos: start_pos + Vec2::new(18.0, 2.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        },
    );
    payload
}

#[test]
fn test_file_table_mm_inactive_table_ignores_other_table_selection() {
    let ctx = egui::Context::default();
    let palette = ThemePalette::dark();
    let files = vec![
        FileStatusEntry {
            path: "src/mm.rs".to_string(),
            orig_path: None,
            index_status: FileChangeKind::Modified,
            worktree_status: FileChangeKind::Modified,
            is_conflicted: false,
            is_submodule: false,
        },
        FileStatusEntry {
            path: "src/other.rs".to_string(),
            orig_path: None,
            index_status: FileChangeKind::Clean,
            worktree_status: FileChangeKind::Modified,
            is_conflicted: false,
            is_submodule: false,
        },
    ];
    let mut selected = BTreeSet::new();
    selected.insert("src/mm.rs".to_string());
    selected.insert("src/other.rs".to_string());

    let (base_out, _, _) =
        render_mm_split_tables_frame(&ctx, &files, &selected, &palette, Default::default());
    let mm_rects: Vec<_> = crate::tests::collect_egui_text_rects(&base_out.shapes)
        .into_iter()
        .filter(|(t, _, _)| t == "mm.rs")
        .map(|(_, r, _)| r)
        .collect();
    assert!(mm_rects.len() >= 2, "expected mm.rs in both tables");
    let wt_pos = mm_rects[0].center();
    let staged_pos = mm_rects[1].center();

    // 1. Secondary click on mm.rs in inactive staged_tbl must emit SelectClick for mm.rs
    let _ = render_mm_split_tables_frame(
        &ctx,
        &files,
        &selected,
        &palette,
        egui::RawInput {
            events: vec![
                egui::Event::PointerMoved(staged_pos),
                egui::Event::PointerButton {
                    pos: staged_pos,
                    button: egui::PointerButton::Secondary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        },
    );
    let (rclick_out, _, staged_rclick_act) = render_mm_split_tables_frame(
        &ctx,
        &files,
        &selected,
        &palette,
        egui::RawInput {
            events: vec![egui::Event::PointerButton {
                pos: staged_pos,
                button: egui::PointerButton::Secondary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        },
    );
    assert!(matches!(
        staged_rclick_act,
        Some(FileTableAction::SelectClick { ref path, .. }) if path == "src/mm.rs"
    ));
    let has_batch_menu = crate::tests::collect_egui_text_rects(&rclick_out.shapes)
        .into_iter()
        .any(|(t, _, _)| t.contains("selected"));
    assert!(!has_batch_menu);

    // 2. Dragging mm.rs from inactive staged_tbl must drag ONLY src/mm.rs
    assert_eq!(
        simulate_mm_table_drag(&ctx, &files, &selected, &palette, staged_pos),
        Some(FileDragPayload {
            from_staged: true,
            paths: vec!["src/mm.rs".to_string()],
        })
    );
    // 3. Dragging mm.rs from active wt_tbl must drag BOTH selected WT paths
    assert_eq!(
        simulate_mm_table_drag(&ctx, &files, &selected, &palette, wt_pos),
        Some(FileDragPayload {
            from_staged: false,
            paths: vec!["src/mm.rs".to_string(), "src/other.rs".to_string()],
        })
    );
}

#[test]
fn test_clicking_file_table_headers_emits_sort_actions() {
    use crate::state::caches_filters::{FileSortColumn, FileSortSpec};

    let ctx = egui::Context::default();
    let palette = ThemePalette::dark();
    let files = vec![FileStatusEntry {
        path: "src/a.rs".to_string(),
        orig_path: None,
        index_status: FileChangeKind::Clean,
        worktree_status: FileChangeKind::Modified,
        is_conflicted: false,
        is_submodule: false,
    }];
    let selected = BTreeSet::new();
    let sort = FileSortSpec::default();

    let run = |input: egui::RawInput| -> (egui::FullOutput, Option<FileTableAction>) {
        let mut act = None;
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 300.0))),
                ..input
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    act = render_three_col_file_table_multi(
                        ui,
                        "hdr_click_tbl",
                        &[0],
                        &files,
                        false,
                        true,
                        180.0,
                        &selected,
                        false,
                        Some(false),
                        sort,
                        &I18N_EN,
                        &palette,
                    );
                });
            },
        );
        (out, act)
    };

    let (init_out, _) = run(Default::default());
    let rects = crate::tests::collect_egui_text_rects(&init_out.shapes);
    for (needle, expected) in [
        ("Name (Working Tree)", FileSortColumn::Name),
        ("State", FileSortColumn::State),
        ("Relative Directory", FileSortColumn::RelativeDir),
    ] {
        let pos = rects
            .iter()
            .find(|(t, _, _)| t == needle)
            .map(|(_, r, _)| r.center())
            .unwrap_or_else(|| panic!("missing header text `{needle}`"));
        let _ = run(egui::RawInput {
            events: vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        });
        let (_, act) = run(egui::RawInput {
            events: vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        });
        assert!(
            matches!(act, Some(FileTableAction::SortColumn(col)) if col == expected),
            "clicking header `{needle}` did not emit SortColumn({expected:?})"
        );
    }
}
