use std::hash::{Hash, Hasher};

use cg_core::ThemePalette;
use cg_diff::SideBySideCell;
use eframe::egui::{Color32, FontId, TextFormat, text::LayoutJob};

use crate::syntax::{
    SyntaxLanguage, clamp_display_line, search_match_bg, syntax_highlight_spans_for_lang,
};
use crate::theme::palette::transparent;

pub(super) fn hash_search_matches(matches: &[(usize, usize, bool)]) -> u64 {
    if matches.is_empty() {
        return 0;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    matches.hash(&mut h);
    h.finish()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_sbs_cell_job(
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
