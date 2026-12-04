use cg_core::{I18n, ThemePalette};
use eframe::egui::{self, CornerRadius, Key, RichText, Stroke, StrokeKind};

use crate::icons::{UtilityIconKind, paint_utility_icon};
use crate::theme::palette::panel_border_color;
use crate::theme::to_color32;
use crate::widgets::{apply_accessible_button, paint_focus_ring};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiffSearchMatch {
    pub(crate) row_idx: usize,
    pub(crate) side: u8,
    pub(crate) byte_start: usize,
    pub(crate) byte_end: usize,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct DiffSearchState {
    pub(crate) open: bool,
    pub(crate) focus_requested: bool,
    pub(crate) query: String,
    pub(crate) case_sensitive: bool,
    pub(crate) matches: Vec<DiffSearchMatch>,
    pub(crate) active_match_idx: usize,
    pub(crate) scroll_to_active: bool,
    pub(crate) last_key: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum DiffSearchBarAction {
    None,
    QueryChanged,
    Next,
    Prev,
    Closed,
}

#[allow(dead_code)]
impl DiffSearchState {
    pub(crate) fn open_and_focus(&mut self) {
        self.open = true;
        self.focus_requested = true;
    }

    pub(crate) fn close(&mut self) {
        self.open = false;
        self.focus_requested = false;
        self.scroll_to_active = false;
    }

    pub(crate) fn step_next(&mut self) {
        if self.matches.is_empty() {
            self.active_match_idx = 0;
            self.scroll_to_active = false;
            return;
        }
        self.active_match_idx = (self.active_match_idx + 1) % self.matches.len();
        self.scroll_to_active = true;
    }

    pub(crate) fn step_prev(&mut self) {
        if self.matches.is_empty() {
            self.active_match_idx = 0;
            self.scroll_to_active = false;
            return;
        }
        let n = self.matches.len();
        self.active_match_idx = (self.active_match_idx + n - 1) % n;
        self.scroll_to_active = true;
    }

    pub(crate) fn active_match(&self) -> Option<&DiffSearchMatch> {
        self.matches.get(self.active_match_idx)
    }

    pub(crate) fn set_matches(&mut self, key: u64, matches: Vec<DiffSearchMatch>) {
        self.matches = matches;
        if self.last_key != key {
            self.last_key = key;
            self.active_match_idx = 0;
        } else if self.active_match_idx >= self.matches.len() {
            self.active_match_idx = 0;
        }
    }

    pub(crate) fn matches_for_row(&self, row_idx: usize, side: u8) -> Vec<(usize, usize, bool)> {
        let mut out = Vec::new();
        for (idx, m) in self.matches.iter().enumerate() {
            if m.row_idx == row_idx && m.side == side {
                out.push((m.byte_start, m.byte_end, idx == self.active_match_idx));
            }
        }
        out
    }
}

/// 100% UTF-8-safe byte range search inside `haystack` (handles Unicode case-folding length changes).
pub(crate) fn find_match_byte_ranges(
    haystack: &str,
    needle: &str,
    case_sensitive: bool,
) -> Vec<(usize, usize)> {
    if haystack.is_empty() || needle.is_empty() {
        return Vec::new();
    }
    if case_sensitive {
        let mut out = Vec::new();
        let mut pos = 0usize;
        while pos <= haystack.len() {
            if let Some(rel) = haystack[pos..].find(needle) {
                let s = pos + rel;
                let e = s + needle.len();
                out.push((s, e));
                pos = e;
            } else {
                break;
            }
        }
        return out;
    }

    let needle_lower: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    if needle_lower.is_empty() {
        return Vec::new();
    }

    let mut hay_lower: Vec<(usize, usize, char)> = Vec::with_capacity(haystack.len());
    for (byte_idx, ch) in haystack.char_indices() {
        let byte_end = byte_idx + ch.len_utf8();
        for lc in ch.to_lowercase() {
            hay_lower.push((byte_idx, byte_end, lc));
        }
    }

    let nlen = needle_lower.len();
    if hay_lower.len() < nlen {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut k = 0usize;
    while k + nlen <= hay_lower.len() {
        let matched = (0..nlen).all(|j| hay_lower[k + j].2 == needle_lower[j]);
        if matched {
            let s = hay_lower[k].0;
            let e = hay_lower[k + nlen - 1].1;
            if haystack.is_char_boundary(s) && haystack.is_char_boundary(e) && s < e {
                out.push((s, e));
            }
            k += nlen;
        } else {
            k += 1;
        }
    }
    out
}

/// Render a reusable Obsidian Studio `Ctrl/Cmd+F` search toolbar with auto-focus, `Aa` toggle,
/// `"N / M"` badge, `Prev (Shift+Enter)`, `Next (Enter)` (preserving input focus), and `Esc` close.
#[allow(dead_code)]
pub(crate) fn render_diff_search_bar(
    ui: &mut egui::Ui,
    state: &mut DiffSearchState,
    palette: &ThemePalette,
    tr: &'static I18n,
) -> DiffSearchBarAction {
    if !state.open {
        return DiffSearchBarAction::None;
    }

    let mut action = DiffSearchBarAction::None;
    let border_col = panel_border_color(palette);
    egui::Frame::NONE
        .fill(to_color32(palette.bg_header))
        .stroke(Stroke::new(1.0, border_col))
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (icon_rect, _) =
                    ui.allocate_exact_size(egui::Vec2::splat(16.0), egui::Sense::hover());
                paint_utility_icon(
                    ui.painter(),
                    icon_rect.center(),
                    13.0,
                    UtilityIconKind::Search,
                    to_color32(palette.text_muted),
                    to_color32(palette.bg_header),
                );

                let input_w = (ui.available_width() - 185.0).clamp(110.0, 280.0);
                let te_resp = ui.add(
                    egui::TextEdit::singleline(&mut state.query)
                        .hint_text(tr.diff_search_hint)
                        .desired_width(input_w),
                );
                if state.focus_requested {
                    te_resp.request_focus();
                    state.focus_requested = false;
                }
                if te_resp.changed() {
                    state.active_match_idx = 0;
                    state.scroll_to_active = !state.query.is_empty();
                    action = DiffSearchBarAction::QueryChanged;
                }

                let (enter_pressed, shift_held, esc_pressed) = ui.input(|i| {
                    (
                        i.key_pressed(Key::Enter),
                        i.modifiers.shift,
                        i.key_pressed(Key::Escape),
                    )
                });
                if (te_resp.has_focus() || te_resp.lost_focus()) && enter_pressed {
                    te_resp.request_focus();
                    if shift_held {
                        state.step_prev();
                        action = DiffSearchBarAction::Prev;
                    } else {
                        state.step_next();
                        action = DiffSearchBarAction::Next;
                    }
                } else if (te_resp.has_focus() || te_resp.lost_focus()) && esc_pressed {
                    state.close();
                    action = DiffSearchBarAction::Closed;
                }

                let case_resp = ui.selectable_label(state.case_sensitive, "Aa");
                apply_accessible_button(
                    &case_resp,
                    tr.search_match_case,
                    Some(state.case_sensitive),
                    true,
                );
                if case_resp.has_focus() {
                    paint_focus_ring(ui, case_resp.rect, CornerRadius::same(4), palette);
                }
                if case_resp.on_hover_text(tr.search_match_case).clicked() {
                    state.case_sensitive = !state.case_sensitive;
                    state.active_match_idx = 0;
                    state.scroll_to_active = !state.query.is_empty();
                    action = DiffSearchBarAction::QueryChanged;
                }

                let count_text = if state.query.is_empty() || state.matches.is_empty() {
                    "0 / 0".to_string()
                } else {
                    format!("{} / {}", state.active_match_idx + 1, state.matches.len())
                };
                let count_col = if !state.query.is_empty() && state.matches.is_empty() {
                    to_color32(palette.accent_rose)
                } else {
                    to_color32(palette.text_muted)
                };
                ui.label(RichText::new(count_text).monospace().size(11.0).color(count_col));

                let has_matches = !state.matches.is_empty();
                let prev_resp = ui.add_enabled(has_matches, egui::Button::new("<").small());
                apply_accessible_button(&prev_resp, tr.search_prev_match, None, has_matches);
                if has_matches && prev_resp.has_focus() {
                    paint_focus_ring(ui, prev_resp.rect, CornerRadius::same(4), palette);
                }
                if prev_resp
                    .on_hover_text(format!("{} (Shift+Enter)", tr.search_prev_match))
                    .clicked()
                {
                    state.step_prev();
                    te_resp.request_focus();
                    action = DiffSearchBarAction::Prev;
                }

                let next_resp = ui.add_enabled(has_matches, egui::Button::new(">").small());
                apply_accessible_button(&next_resp, tr.search_next_match, None, has_matches);
                if has_matches && next_resp.has_focus() {
                    paint_focus_ring(ui, next_resp.rect, CornerRadius::same(4), palette);
                }
                if next_resp.on_hover_text(format!("{} (Enter)", tr.search_next_match)).clicked() {
                    state.step_next();
                    te_resp.request_focus();
                    action = DiffSearchBarAction::Next;
                }

                let close_resp = ui.small_button("x");
                apply_accessible_button(&close_resp, tr.search_close, None, true);
                if close_resp.has_focus() {
                    paint_focus_ring(ui, close_resp.rect, CornerRadius::same(4), palette);
                }
                if close_resp.on_hover_text(format!("{} (Esc)", tr.search_close)).clicked() {
                    state.close();
                    action = DiffSearchBarAction::Closed;
                }
            });
        });

    let _ = StrokeKind::Inside;
    action
}

pub(crate) fn sync_sbs_search_matches(
    search: &mut DiffSearchState,
    seed: u64,
    sbs_rows: &[cg_diff::SideBySideRow],
    fallback_lines: Option<&[String]>,
) {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    if !search.open || search.query.is_empty() {
        search.set_matches(0, Vec::new());
        return;
    }
    let mut hasher = DefaultHasher::new();
    seed.hash(&mut hasher);
    search.query.hash(&mut hasher);
    search.case_sensitive.hash(&mut hasher);
    sbs_rows.len().hash(&mut hasher);
    let key = hasher.finish();
    if search.last_key == key {
        return;
    }

    let mut matches = Vec::new();
    let q = &search.query;
    let cs = search.case_sensitive;
    if !sbs_rows.is_empty() {
        for (r_idx, row) in sbs_rows.iter().enumerate() {
            if let cg_diff::SideBySideRow::LinePair { left, right, .. } = row {
                if let Some(c) = left {
                    for (s, e) in find_match_byte_ranges(&c.text, q, cs) {
                        matches.push(DiffSearchMatch {
                            row_idx: r_idx,
                            side: 0,
                            byte_start: s,
                            byte_end: e,
                        });
                    }
                }
                if let Some(c) = right {
                    for (s, e) in find_match_byte_ranges(&c.text, q, cs) {
                        matches.push(DiffSearchMatch {
                            row_idx: r_idx,
                            side: 1,
                            byte_start: s,
                            byte_end: e,
                        });
                    }
                }
            }
        }
    } else if let Some(lines) = fallback_lines {
        for (r_idx, line) in lines.iter().enumerate() {
            for (s, e) in find_match_byte_ranges(line, q, cs) {
                matches.push(DiffSearchMatch {
                    row_idx: r_idx,
                    side: 0,
                    byte_start: s,
                    byte_end: e,
                });
            }
        }
    }
    search.set_matches(key, matches);
}
