use std::hash::{Hash, Hasher};

use cg_core::ThemePalette;
use cg_diff::{DiffLineKind, SideBySideCell};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Sense, Stroke, StrokeKind,
    TextFormat, Vec2, epaint::CubicBezierShape, text::LayoutJob,
};

use crate::state::caches::{SyntaxLayoutJobCache, hash_sbs_segments};
use crate::syntax::guides::paint_indent_guides;
use crate::syntax::{
    SyntaxLanguage, clamp_display_line, search_match_bg, syntax_highlight_spans_for_lang,
};
use crate::theme::palette::{
    diff_add_word_bg, diff_del_word_bg, diff_mod_bg, panel_border_color, syntax_colors,
    transparent,
};
use crate::theme::to_color32;
use crate::widgets::{apply_accessible_button, paint_focus_ring};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum SbsPatchAction {
    Hunk {
        hunk_index: usize,
        reverse: bool,
        discard_wt: bool,
    },
    SingleLine {
        hunk_index: usize,
        line_idx_in_hunk: usize,
        reverse: bool,
        discard_wt: bool,
    },
}

#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub(crate) struct SbsLineRenderOptions<'a> {
    pub(crate) selected_file_staged: bool,
    pub(crate) hunk_index: usize,
    pub(crate) is_first_in_group: bool,
    pub(crate) is_modified_pair: bool,
    pub(crate) h_scroll_x: f32,
    pub(crate) lang: SyntaxLanguage,
    pub(crate) left_search_matches: &'a [(usize, usize, bool)],
    pub(crate) right_search_matches: &'a [(usize, usize, bool)],
    pub(crate) enable_line_actions: bool,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_sbs_line_pair_with_options(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    syntax_jobs: &mut SyntaxLayoutJobCache,
    diff_sbs_split_ratio: &mut f32,
    opts: &SbsLineRenderOptions<'_>,
    left: Option<&SideBySideCell>,
    right: Option<&SideBySideCell>,
    pending_action: &mut Option<SbsPatchAction>,
) {
    let row_h = 19.0;
    let total_w = ui.available_width();
    let gutter_w = 38.0;
    let usable_w = (total_w - gutter_w).max(160.0);
    *diff_sbs_split_ratio = diff_sbs_split_ratio.clamp(0.20, 0.80);
    let left_w = (usable_w * *diff_sbs_split_ratio).max(80.0);
    let right_w = (usable_w - left_w).max(80.0);
    let lineno_w = 34.0;

    let (rect, _) = ui.allocate_exact_size(Vec2::new(total_w, row_h), Sense::hover());
    let left_rect = Rect::from_min_size(rect.min, Vec2::new(left_w, row_h));
    let mid_rect = Rect::from_min_size(
        Pos2::new(rect.min.x + left_w, rect.min.y),
        Vec2::new(gutter_w, row_h),
    );
    let right_rect = Rect::from_min_size(
        Pos2::new(rect.min.x + left_w + gutter_w, rect.min.y),
        Vec2::new(right_w, row_h),
    );

    let del_bg = to_color32(palette.diff_del_bg);
    let add_bg = to_color32(palette.diff_add_bg);
    let move_bg = to_color32(palette.accent_indigo).gamma_multiply(0.18);
    let mod_right_bg = diff_mod_bg(palette);
    let token_del_bg = diff_del_word_bg(palette);
    let token_add_bg = diff_add_word_bg(palette);

    let left_line_bg = if left.is_some_and(|c| c.moved_group_id.is_some()) {
        move_bg
    } else {
        del_bg
    };
    paint_sbs_cell(
        ui,
        palette,
        syntax_jobs,
        left_rect,
        lineno_w,
        left,
        left_line_bg,
        token_del_bg,
        false,
        opts,
        opts.left_search_matches,
        pending_action,
    );

    let right_line_bg = if right.is_some_and(|c| c.moved_group_id.is_some()) {
        move_bg
    } else if opts.is_modified_pair {
        mod_right_bg
    } else {
        add_bg
    };
    paint_sbs_cell(
        ui,
        palette,
        syntax_jobs,
        right_rect,
        lineno_w,
        right,
        right_line_bg,
        token_add_bg,
        true,
        opts,
        opts.right_search_matches,
        pending_action,
    );

    let has_change = left.is_some_and(|c| c.kind != DiffLineKind::Context)
        || right.is_some_and(|c| c.kind != DiffLineKind::Context);

    if has_change {
        paint_sbs_gutter_buttons(
            ui,
            palette,
            mid_rect,
            rect.min.y,
            row_h,
            opts.hunk_index,
            opts.is_first_in_group && opts.enable_line_actions,
            opts.is_modified_pair || left.is_some(),
            opts.selected_file_staged,
            pending_action,
        );
    } else {
        paint_sbs_gutter_resizer(
            ui,
            palette,
            mid_rect,
            rect.min.y,
            usable_w,
            diff_sbs_split_ratio,
        );
    }

    let border = panel_border_color(palette);
    ui.painter().line_segment(
        [
            Pos2::new(left_rect.right(), left_rect.top()),
            Pos2::new(left_rect.right(), left_rect.bottom()),
        ],
        Stroke::new(1.0, border),
    );
    ui.painter().line_segment(
        [
            Pos2::new(right_rect.left(), right_rect.top()),
            Pos2::new(right_rect.left(), right_rect.bottom()),
        ],
        Stroke::new(1.0, border),
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_sbs_gutter_buttons(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    mid_rect: Rect,
    row_top_y: f32,
    row_h: f32,
    hunk_index: usize,
    is_first_in_group: bool,
    is_del_side: bool,
    selected_file_staged: bool,
    pending_action: &mut Option<SbsPatchAction>,
) {
    let connector_col = if is_del_side {
        to_color32(palette.diff_del_bg)
    } else {
        to_color32(palette.diff_add_bg)
    };
    ui.painter()
        .rect_filled(mid_rect, CornerRadius::ZERO, connector_col);

    let stroke_col = if is_del_side {
        to_color32(palette.diff_del_fg).gamma_multiply(0.45)
    } else {
        to_color32(palette.diff_add_fg).gamma_multiply(0.45)
    };
    let bez = CubicBezierShape::from_points_stroke(
        [
            Pos2::new(mid_rect.left(), mid_rect.center().y),
            Pos2::new(mid_rect.center().x, mid_rect.center().y),
            Pos2::new(mid_rect.center().x, mid_rect.center().y),
            Pos2::new(mid_rect.right(), mid_rect.center().y),
        ],
        false,
        transparent(),
        Stroke::new(1.0, stroke_col),
    );
    ui.painter().add(bez);

    if is_first_in_group {
        let tr = crate::app::active_i18n(ui.ctx());
        if selected_file_staged {
            let unstage_rect = Rect::from_min_size(
                Pos2::new(mid_rect.left() + 6.0, mid_rect.top() + 1.0),
                Vec2::new(26.0, row_h - 2.0),
            );
            let resp = ui.interact(
                unstage_rect,
                ui.id().with(("sbs_unstage", hunk_index, row_top_y as i32)),
                Sense::click(),
            );
            apply_accessible_button(&resp, tr.diff_unstage_block, None, true);
            if resp.hovered() {
                ui.painter().rect_filled(
                    unstage_rect,
                    CornerRadius::same(3),
                    to_color32(palette.accent_amber).gamma_multiply(0.22),
                );
            }
            ui.painter().text(
                unstage_rect.center(),
                Align2::CENTER_CENTER,
                "<<",
                FontId::new(10.5, FontFamily::Monospace),
                to_color32(palette.accent_amber),
            );
            if resp.has_focus() {
                paint_focus_ring(ui, unstage_rect, CornerRadius::same(3), palette);
            }
            if resp
                .on_hover_text(tr.diff_unstage_block)
                .clicked()
            {
                *pending_action = Some(SbsPatchAction::Hunk {
                    hunk_index,
                    reverse: true,
                    discard_wt: false,
                });
            }
        } else {
            let stage_rect = Rect::from_min_size(
                Pos2::new(mid_rect.left() + 2.0, mid_rect.top() + 1.0),
                Vec2::new(16.0, row_h - 2.0),
            );
            let discard_rect = Rect::from_min_size(
                Pos2::new(mid_rect.left() + 20.0, mid_rect.top() + 1.0),
                Vec2::new(16.0, row_h - 2.0),
            );
            let stage_resp = ui.interact(
                stage_rect,
                ui.id().with(("sbs_stage", hunk_index, row_top_y as i32)),
                Sense::click(),
            );
            let discard_resp = ui.interact(
                discard_rect,
                ui.id().with(("sbs_disc", hunk_index, row_top_y as i32)),
                Sense::click(),
            );
            apply_accessible_button(&stage_resp, tr.diff_stage_block, None, true);
            apply_accessible_button(&discard_resp, tr.diff_discard_block, None, true);

            ui.painter().text(
                stage_rect.center(),
                Align2::CENTER_CENTER,
                ">>",
                FontId::new(10.5, FontFamily::Monospace),
                to_color32(palette.text_primary),
            );
            ui.painter().text(
                discard_rect.center(),
                Align2::CENTER_CENTER,
                "x",
                FontId::new(12.0, FontFamily::Monospace),
                to_color32(palette.diff_del_fg),
            );
            if stage_resp.has_focus() {
                paint_focus_ring(ui, stage_rect, CornerRadius::same(3), palette);
            }
            if discard_resp.has_focus() {
                paint_focus_ring(ui, discard_rect, CornerRadius::same(3), palette);
            }
            if stage_resp
                .on_hover_text(tr.diff_stage_block)
                .clicked()
            {
                *pending_action = Some(SbsPatchAction::Hunk {
                    hunk_index,
                    reverse: false,
                    discard_wt: false,
                });
            }
            if discard_resp
                .on_hover_text(tr.diff_discard_block)
                .clicked()
            {
                *pending_action = Some(SbsPatchAction::Hunk {
                    hunk_index,
                    reverse: false,
                    discard_wt: true,
                });
            }
        }
    }
}

fn paint_sbs_gutter_resizer(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    mid_rect: Rect,
    row_top_y: f32,
    usable_w: f32,
    diff_sbs_split_ratio: &mut f32,
) {
    ui.painter().rect_filled(
        mid_rect,
        CornerRadius::ZERO,
        to_color32(palette.bg_secondary),
    );
    let drag_resp = ui.interact(
        mid_rect,
        ui.id().with(("sbs_gutter_resize", row_top_y as i32)),
        Sense::drag(),
    );
    if drag_resp.hovered() || drag_resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    if drag_resp.dragged() && usable_w > 20.0 {
        *diff_sbs_split_ratio =
            (*diff_sbs_split_ratio + drag_resp.drag_delta().x / usable_w).clamp(0.20, 0.80);
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_sbs_cell(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    syntax_jobs: &mut SyntaxLayoutJobCache,
    rect: Rect,
    lineno_w: f32,
    cell: Option<&SideBySideCell>,
    changed_bg: Color32,
    emphasized_token_bg: Color32,
    is_right_side: bool,
    opts: &SbsLineRenderOptions<'_>,
    search_matches: &[(usize, usize, bool)],
    pending_action: &mut Option<SbsPatchAction>,
) {
    let sc = syntax_colors(palette);
    let action_w = if opts.enable_line_actions { 20.0 } else { 0.0 };
    let num_rect = Rect::from_min_size(rect.min, Vec2::new(lineno_w, rect.height()));
    let action_rect = Rect::from_min_size(
        Pos2::new(rect.min.x + lineno_w, rect.min.y),
        Vec2::new(action_w, rect.height()),
    );
    let code_rect = Rect::from_min_size(
        Pos2::new(rect.min.x + lineno_w + action_w, rect.min.y),
        Vec2::new((rect.width() - lineno_w - action_w).max(10.0), rect.height()),
    );

    ui.painter()
        .rect_filled(num_rect, CornerRadius::ZERO, sc.gutter_bg);
    if action_w > 0.0 {
        ui.painter()
            .rect_filled(action_rect, CornerRadius::ZERO, sc.gutter_bg);
    }

    let Some(c) = cell else {
        ui.painter().rect_filled(
            code_rect,
            CornerRadius::ZERO,
            to_color32(palette.bg_secondary).gamma_multiply(0.5),
        );
        return;
    };

    let bg = if c.kind != DiffLineKind::Context {
        changed_bg
    } else {
        sc.code_bg
    };
    ui.painter().rect_filled(code_rect, CornerRadius::ZERO, bg);

    ui.painter().text(
        Pos2::new(num_rect.right() - 5.0, num_rect.center().y),
        Align2::RIGHT_CENTER,
        format!("{}", c.lineno),
        FontId::new(11.0, FontFamily::Monospace),
        to_color32(palette.text_muted),
    );

    if opts.enable_line_actions && c.kind != DiffLineKind::Context {
        paint_sbs_cell_line_action(
            ui,
            palette,
            action_rect,
            code_rect,
            is_right_side,
            opts.hunk_index,
            c.line_idx_in_hunk,
            opts.selected_file_staged,
            pending_action,
        );
    }

    paint_sbs_cell_text(
        ui,
        palette,
        syntax_jobs,
        code_rect,
        c,
        emphasized_token_bg,
        opts.h_scroll_x,
        opts.lang,
        search_matches,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_sbs_cell_line_action(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    action_rect: Rect,
    code_rect: Rect,
    is_right_side: bool,
    hunk_index: usize,
    line_idx_in_hunk: usize,
    selected_file_staged: bool,
    pending_action: &mut Option<SbsPatchAction>,
) {
    let pill_rect = action_rect.shrink2(Vec2::new(1.5, 2.0));
    let btn_resp = ui.interact(
        pill_rect,
        ui.id()
            .with(("sbs_line_act", is_right_side, hunk_index, line_idx_in_hunk, action_rect.top() as i32)),
        Sense::click(),
    );
    let tr = crate::app::active_i18n(ui.ctx());
    let (label, tip, accent_col) = if selected_file_staged {
        (
            "-L",
            tr.changes_unstage_line,
            to_color32(palette.accent_amber),
        )
    } else {
        (
            "+L",
            tr.changes_stage_line,
            to_color32(palette.accent_mint),
        )
    };
    apply_accessible_button(&btn_resp, tip, None, true);
    let fill = if btn_resp.hovered() {
        accent_col.gamma_multiply(0.32)
    } else {
        accent_col.gamma_multiply(0.14)
    };
    ui.painter()
        .rect_filled(pill_rect, CornerRadius::same(3), fill);
    ui.painter().rect_stroke(
        pill_rect,
        CornerRadius::same(3),
        Stroke::new(0.8, accent_col.gamma_multiply(0.55)),
        StrokeKind::Inside,
    );
    ui.painter().text(
        pill_rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::new(9.5, FontFamily::Monospace),
        accent_col,
    );
    if btn_resp.has_focus() {
        paint_focus_ring(ui, pill_rect, CornerRadius::same(3), palette);
    }
    if btn_resp.on_hover_text(tip).clicked() {
        *pending_action = Some(SbsPatchAction::SingleLine {
            hunk_index,
            line_idx_in_hunk,
            reverse: selected_file_staged,
            discard_wt: false,
        });
    }

    let row_ctx_resp = ui.interact(
        code_rect,
        ui.id().with((
            "sbs_line_ctx",
            is_right_side,
            hunk_index,
            line_idx_in_hunk,
            code_rect.top() as i32,
        )),
        Sense::click(),
    );
    row_ctx_resp.context_menu(|ui| {
        if selected_file_staged {
            if ui.button(format!("{} (-L)", tr.changes_unstage_line)).clicked() {
                ui.close_menu();
                *pending_action = Some(SbsPatchAction::SingleLine {
                    hunk_index,
                    line_idx_in_hunk,
                    reverse: true,
                    discard_wt: false,
                });
            }
        } else {
            if ui.button(format!("{} (+L)", tr.changes_stage_line)).clicked() {
                ui.close_menu();
                *pending_action = Some(SbsPatchAction::SingleLine {
                    hunk_index,
                    line_idx_in_hunk,
                    reverse: false,
                    discard_wt: false,
                });
            }
            if ui.button(tr.changes_discard_line).clicked() {
                ui.close_menu();
                *pending_action = Some(SbsPatchAction::SingleLine {
                    hunk_index,
                    line_idx_in_hunk,
                    reverse: false,
                    discard_wt: true,
                });
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn paint_sbs_cell_text(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    syntax_jobs: &mut SyntaxLayoutJobCache,
    code_rect: Rect,
    cell: &SideBySideCell,
    emphasized_token_bg: Color32,
    h_scroll_x: f32,
    lang: SyntaxLanguage,
    search_matches: &[(usize, usize, bool)],
) {
    let safe_code_clip = code_rect.intersect(ui.clip_rect());
    if safe_code_clip.width() <= 2.0 {
        return;
    }
    let code_painter = ui.painter_at(safe_code_clip);
    let font = FontId::new(12.0, FontFamily::Monospace);
    let text_x = code_rect.left() + 6.0 - h_scroll_x;
    paint_indent_guides(
        &code_painter,
        text_x,
        code_rect.top(),
        code_rect.bottom(),
        &cell.text,
        font.size * 0.60,
        palette,
    );

    let fg = to_color32(palette.text_primary);
    let is_changed = cell.kind != DiffLineKind::Context;
    let emp_hash = hash_sbs_segments(&cell.segments)
        ^ ((is_changed as u64) << 63)
        ^ ((lang as u64) << 52)
        ^ hash_search_matches(search_matches)
        ^ (emphasized_token_bg.r() as u64)
        ^ ((emphasized_token_bg.g() as u64) << 8);
    let job_arc = syntax_jobs.get_or_build_for_lang(
        &cell.text,
        cell.lineno,
        lang,
        palette.dark_mode,
        &font,
        emp_hash,
        || {
            build_sbs_cell_job(
                palette,
                &font,
                cell,
                lang,
                is_changed,
                emphasized_token_bg,
                fg,
                search_matches,
            )
        },
    );
    let galley = ui.fonts(|f| f.layout_job((*job_arc).clone()));
    code_painter.galley(Pos2::new(text_x, code_rect.top() + 2.0), galley, fg);
}

fn hash_search_matches(matches: &[(usize, usize, bool)]) -> u64 {
    if matches.is_empty() {
        return 0;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    matches.hash(&mut h);
    h.finish()
}

#[allow(clippy::too_many_arguments)]
fn build_sbs_cell_job(
    palette: &ThemePalette,
    font: &FontId,
    cell: &SideBySideCell,
    lang: SyntaxLanguage,
    is_changed: bool,
    emphasized_token_bg: Color32,
    fg: Color32,
    search_matches: &[(usize, usize, bool)],
) -> LayoutJob {
    let (visible_text, omitted_bytes) = clamp_display_line(&cell.text);
    if omitted_bytes > 0 {
        let mut job = LayoutJob::default();
        crate::syntax::append_highlighted_line_with_matches(
            &mut job,
            &cell.text,
            lang,
            font,
            palette,
            None,
            search_matches,
        );
        return job;
    }
    let syntax_spans = syntax_highlight_spans_for_lang(visible_text, lang, palette);
    let mut job = LayoutJob::default();
    let mut byte_cursor = 0usize;

    for (seg_text, is_emp) in &cell.segments {
        let seg_start = byte_cursor;
        let seg_end = seg_start + seg_text.len();
        byte_cursor = seg_end;

        let base_bg = if *is_emp && is_changed {
            emphasized_token_bg
        } else {
            transparent()
        };

        if seg_end <= cell.text.len() && !syntax_spans.is_empty() {
            for &(tok_s, tok_e, tok_col) in &syntax_spans {
                if tok_e <= seg_start {
                    continue;
                }
                if tok_s >= seg_end {
                    break;
                }
                let sub_s = seg_start.max(tok_s);
                let sub_e = seg_end.min(tok_e);
                if sub_s < sub_e {
                    append_subspan_with_search(
                        &mut job,
                        &cell.text,
                        sub_s,
                        sub_e,
                        font,
                        tok_col,
                        base_bg,
                        palette,
                        search_matches,
                    );
                }
            }
        } else {
            job.append(
                seg_text,
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: fg,
                    background: base_bg,
                    ..Default::default()
                },
            );
        }
    }
    job
}

#[allow(clippy::too_many_arguments)]
fn append_subspan_with_search(
    job: &mut LayoutJob,
    line: &str,
    sub_s: usize,
    sub_e: usize,
    font: &FontId,
    tok_col: Color32,
    base_bg: Color32,
    palette: &ThemePalette,
    search_matches: &[(usize, usize, bool)],
) {
    let normalized = crate::syntax::normalize_search_matches(line, search_matches);
    if normalized.is_empty() {
        job.append(
            &line[sub_s..sub_e],
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: tok_col,
                background: base_bg,
                ..Default::default()
            },
        );
        return;
    }

    let mut cur = sub_s;
    for &(ms, me, is_active) in &normalized {
        if me <= cur || ms >= sub_e {
            continue;
        }
        if ms > cur {
            job.append(
                &line[cur..ms],
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: tok_col,
                    background: base_bg,
                    ..Default::default()
                },
            );
        }
        let hi_s = cur.max(ms);
        let hi_e = sub_e.min(me);
        if hi_s < hi_e {
            job.append(
                &line[hi_s..hi_e],
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: tok_col,
                    background: search_match_bg(palette, is_active),
                    ..Default::default()
                },
            );
            cur = hi_e;
        }
    }
    if cur < sub_e {
        job.append(
            &line[cur..sub_e],
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: tok_col,
                background: base_bg,
                ..Default::default()
            },
        );
    }
}
