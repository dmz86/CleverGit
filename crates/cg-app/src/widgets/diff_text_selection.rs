use std::sync::Arc;

use cg_core::{I18n, ThemePalette};
use eframe::egui::{self, CornerRadius, Id, Key, Pos2, Rect, Sense, Vec2, text::CCursor};

use crate::theme::to_color32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct DiffTextPos {
    pub(crate) row: usize,
    pub(crate) col_chars: usize,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct DiffSelectionState {
    pub(crate) active_pane: Option<Id>,
    pub(crate) anchor: Option<DiffTextPos>,
    pub(crate) head: Option<DiffTextPos>,
    pub(crate) dragging: bool,
}

impl DiffSelectionState {
    pub(crate) fn ordered_range_for(&self, pane_id: Id) -> Option<(DiffTextPos, DiffTextPos)> {
        if self.active_pane != Some(pane_id) {
            return None;
        }
        let a = self.anchor?;
        let h = self.head?;
        if a == h {
            None
        } else if a < h {
            Some((a, h))
        } else {
            Some((h, a))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PaneCopyAction {
    CopySelection,
    SelectAll,
}

fn state_storage_id() -> Id {
    Id::new("cg_diff_text_selection_state")
}

pub(crate) fn has_any_diff_selection(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<DiffSelectionState>(state_storage_id()))
        .is_some_and(|s| match (s.anchor, s.head) {
            (Some(a), Some(h)) => a != h,
            _ => false,
        })
}

pub(crate) fn clear_diff_selection(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove::<DiffSelectionState>(state_storage_id()));
}

pub(crate) fn has_selection_in_pane(ctx: &egui::Context, pane_id: Id) -> bool {
    ctx.data(|d| d.get_temp::<DiffSelectionState>(state_storage_id()))
        .and_then(|s| s.ordered_range_for(pane_id))
        .is_some()
}

fn char_to_byte_offset(s: &str, char_idx: usize) -> usize {
    if char_idx == 0 {
        return 0;
    }
    s.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(s.len())
}

pub(crate) fn slice_chars(s: &str, start_char: usize, end_char: usize) -> &str {
    if end_char <= start_char {
        return "";
    }
    let b0 = char_to_byte_offset(s, start_char);
    let b1 = char_to_byte_offset(s, end_char);
    &s[b0.min(b1)..b1.max(b0)]
}

fn word_bounds_at_char(s: &str, col_chars: usize) -> (usize, usize) {
    let chars: Vec<char> = s.chars().collect();
    if chars.is_empty() {
        return (0, 0);
    }
    let idx = col_chars.min(chars.len() - 1);
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    if is_word(chars[idx]) {
        let mut s_idx = idx;
        while s_idx > 0 && is_word(chars[s_idx - 1]) {
            s_idx -= 1;
        }
        let mut e_idx = idx + 1;
        while e_idx < chars.len() && is_word(chars[e_idx]) {
            e_idx += 1;
        }
        (s_idx, e_idx)
    } else {
        (0, chars.len())
    }
}

/// Extract the exact selected text across `start..=end` from an arbitrary virtualized line source.
pub(crate) fn extract_selected_text<'a>(
    start: DiffTextPos,
    end: DiffTextPos,
    mut line_at: impl FnMut(usize) -> Option<&'a str>,
) -> String {
    if start == end {
        return String::new();
    }
    if start.row == end.row {
        let Some(line) = line_at(start.row) else {
            return String::new();
        };
        let len = line.chars().count();
        return slice_chars(line, start.col_chars.min(len), end.col_chars.min(len)).to_string();
    }
    let mut lines_out = Vec::with_capacity(end.row - start.row + 1);
    for r in start.row..=end.row {
        let Some(line) = line_at(r) else {
            continue;
        };
        let len = line.chars().count();
        if r == start.row {
            lines_out.push(slice_chars(line, start.col_chars.min(len), len).to_string());
        } else if r == end.row {
            lines_out.push(slice_chars(line, 0, end.col_chars.min(len)).to_string());
        } else {
            lines_out.push(line.to_string());
        }
    }
    lines_out.join("\n")
}

/// Handle mouse selection interaction & paint selection highlight for a single virtualized code cell.
/// Returns `(Response, was_plain_unselected_click)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn interact_and_paint_cell_selection(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    pane_id: Id,
    row_idx: usize,
    code_rect: Rect,
    galley_pos: Pos2,
    galley: &Arc<egui::Galley>,
    line_text: &str,
) -> (egui::Response, bool) {
    let resp = ui.interact(
        code_rect,
        pane_id.with(("cg_diff_cell_sel", row_idx)),
        Sense::click_and_drag(),
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
    }

    let char_len = line_text.chars().count();
    let col_at = |ptr: Pos2| -> usize {
        let local_x = (ptr.x - galley_pos.x).max(0.0);
        let cc = galley
            .cursor_from_pos(Vec2::new(local_x, galley.size().y * 0.5))
            .ccursor
            .index;
        cc.min(char_len)
    };

    let (primary_pressed, primary_down, shift_held, interact_pos) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.modifiers.shift,
            i.pointer.interact_pos(),
        )
    });

    let storage_id = state_storage_id();
    let mut state = ui
        .ctx()
        .data_mut(|d| d.get_temp::<DiffSelectionState>(storage_id))
        .unwrap_or_default();

    if resp.double_clicked()
        && let Some(ptr) = interact_pos
    {
        let (ws, we) = word_bounds_at_char(line_text, col_at(ptr));
        state.active_pane = Some(pane_id);
        state.anchor = Some(DiffTextPos {
            row: row_idx,
            col_chars: ws,
        });
        state.head = Some(DiffTextPos {
            row: row_idx,
            col_chars: we,
        });
        state.dragging = false;
    } else if (resp.drag_started_by(egui::PointerButton::Primary)
        || (primary_pressed && resp.hovered()))
        && let Some(ptr) = interact_pos
    {
        let pos = DiffTextPos {
            row: row_idx,
            col_chars: col_at(ptr),
        };
        if shift_held && state.active_pane == Some(pane_id) && state.anchor.is_some() {
            state.head = Some(pos);
        } else {
            state.active_pane = Some(pane_id);
            state.anchor = Some(pos);
            state.head = Some(pos);
        }
        state.dragging = true;
    } else if state.dragging && state.active_pane == Some(pane_id) {
        if primary_down {
            if let Some(ptr) = interact_pos
                && ptr.y >= code_rect.top()
                && ptr.y <= code_rect.bottom()
            {
                state.head = Some(DiffTextPos {
                    row: row_idx,
                    col_chars: col_at(ptr),
                });
            }
        } else {
            state.dragging = false;
        }
    }

    let ordered = state.ordered_range_for(pane_id);
    ui.ctx().data_mut(|d| d.insert_temp(storage_id, state));

    if let Some((start, end)) = ordered
        && row_idx >= start.row
        && row_idx <= end.row
    {
        let c0 = if row_idx == start.row {
            start.col_chars.min(char_len)
        } else {
            0
        };
        let c1 = if row_idx == end.row {
            end.col_chars.min(char_len)
        } else {
            char_len
        };
        let x0 = galley_pos.x + galley.pos_from_ccursor(CCursor::new(c0)).min.x;
        let x1 = if row_idx < end.row && c1 == char_len {
            (galley_pos.x + galley.size().x + 6.0).max(x0 + 5.0)
        } else {
            galley_pos.x + galley.pos_from_ccursor(CCursor::new(c1)).min.x
        };
        if x1 > x0 {
            let sel_clip = code_rect.intersect(ui.clip_rect());
            if sel_clip.width() > 1.0 {
                let sel_rect = Rect::from_min_max(
                    Pos2::new(x0, code_rect.top() + 1.0),
                    Pos2::new(x1, code_rect.bottom() - 1.0),
                );
                ui.painter_at(sel_clip).rect_filled(
                    sel_rect,
                    CornerRadius::same(2),
                    to_color32(palette.accent).gamma_multiply(0.36),
                );
            }
        }
    }

    let was_plain_click = resp.clicked() && ordered.is_none();
    (resp, was_plain_click)
}

fn pending_copy_storage_id() -> Id {
    Id::new("cg_diff_pending_pane_copy_action")
}

/// Render standard `Copy Selection` / `Copy Line` / `Select All` items inside a cell's context menu.
pub(crate) fn render_pane_copy_menu_items(
    ui: &mut egui::Ui,
    pane_id: Id,
    line_text: &str,
    tr: &'static I18n,
) {
    let key = pending_copy_storage_id();
    if has_selection_in_pane(ui.ctx(), pane_id) && ui.button(tr.diff_ctx_copy_selection).clicked() {
        ui.ctx()
            .data_mut(|d| d.insert_temp(key, (pane_id, PaneCopyAction::CopySelection)));
        ui.close_menu();
    }
    if ui.button(tr.diff_ctx_copy_line).clicked() {
        ui.ctx().copy_text(line_text.to_string());
        ui.close_menu();
    }
    if ui.button(tr.diff_ctx_select_all).clicked() {
        ui.ctx()
            .data_mut(|d| d.insert_temp(key, (pane_id, PaneCopyAction::SelectAll)));
        ui.close_menu();
    }
}

/// Process keyboard `Ctrl+C`/`Cmd+C` (`Event::Copy` + `Key::C`), `Ctrl+A`/`Cmd+A`, `Escape`,
/// and context-menu `PaneCopyAction` for `pane_id` over all `total_rows` (including virtualized rows).
pub(crate) fn finalize_pane_selection_shortcuts<'a>(
    ctx: &egui::Context,
    pane_id: Id,
    total_rows: usize,
    mut line_at: impl FnMut(usize) -> Option<&'a str>,
) {
    let pending_key = pending_copy_storage_id();
    let menu_action = ctx.data_mut(|d| {
        let cur = d.get_temp::<(Id, PaneCopyAction)>(pending_key);
        if cur.is_some_and(|(pid, _)| pid == pane_id) {
            d.remove::<(Id, PaneCopyAction)>(pending_key);
            cur
        } else {
            None
        }
    });

    let storage_id = state_storage_id();
    let mut state = ctx
        .data_mut(|d| d.get_temp::<DiffSelectionState>(storage_id))
        .unwrap_or_default();

    let (primary_down, copy_pressed, select_all_pressed, esc_pressed) = ctx.input(|i| {
        let primary_mod = i.modifiers.ctrl || i.modifiers.command;
        let has_copy_ev = i.events.iter().any(|ev| matches!(ev, egui::Event::Copy));
        (
            i.pointer.primary_down(),
            has_copy_ev
                || (primary_mod && !i.modifiers.shift && !i.modifiers.alt && i.key_pressed(Key::C)),
            primary_mod && !i.modifiers.shift && !i.modifiers.alt && i.key_pressed(Key::A),
            !primary_mod && !i.modifiers.shift && !i.modifiers.alt && i.key_pressed(Key::Escape),
        )
    });

    if !primary_down {
        state.dragging = false;
    }

    if let Some((_, PaneCopyAction::SelectAll)) = menu_action {
        apply_select_all_to_state(&mut state, pane_id, total_rows, &mut line_at);
        ctx.data_mut(|d| d.insert_temp(storage_id, state));
        return;
    }

    if state.active_pane != Some(pane_id) {
        ctx.data_mut(|d| d.insert_temp(storage_id, state));
        return;
    }

    let kb_free = !ctx.wants_keyboard_input();
    if kb_free && select_all_pressed {
        apply_select_all_to_state(&mut state, pane_id, total_rows, &mut line_at);
        ctx.data_mut(|d| d.insert_temp(storage_id, state));
        return;
    }

    let do_copy = matches!(menu_action, Some((_, PaneCopyAction::CopySelection)))
        || (kb_free && copy_pressed);
    if do_copy && let Some((start, end)) = state.ordered_range_for(pane_id) {
        let copied = extract_selected_text(start, end, &mut line_at);
        if !copied.is_empty() {
            ctx.copy_text(copied);
        }
    }

    if kb_free && esc_pressed && state.ordered_range_for(pane_id).is_some() {
        state.anchor = None;
        state.head = None;
        state.dragging = false;
    }

    ctx.data_mut(|d| d.insert_temp(storage_id, state));
}

pub(crate) fn finalize_sbs_selection_shortcuts(
    ctx: &egui::Context,
    scope_id: Id,
    sbs_rows: &[cg_diff::SideBySideRow],
    fallback_lines: Option<&[String]>,
) {
    let left_id = scope_id.with("left");
    let right_id = scope_id.with("right");
    if !sbs_rows.is_empty() {
        let n = sbs_rows.len();
        finalize_pane_selection_shortcuts(ctx, left_id, n, |idx| match sbs_rows.get(idx)? {
            cg_diff::SideBySideRow::LinePair { left, .. } => left.as_ref().map(|c| c.text.as_str()),
            cg_diff::SideBySideRow::HiddenContext { .. } => None,
        });
        finalize_pane_selection_shortcuts(ctx, right_id, n, |idx| match sbs_rows.get(idx)? {
            cg_diff::SideBySideRow::LinePair { right, .. } => {
                right.as_ref().map(|c| c.text.as_str())
            }
            cg_diff::SideBySideRow::HiddenContext { .. } => None,
        });
    } else if let Some(lines) = fallback_lines {
        let n = lines.len();
        finalize_pane_selection_shortcuts(ctx, left_id, n, |idx| lines.get(idx).map(String::as_str));
        finalize_pane_selection_shortcuts(ctx, right_id, n, |idx| lines.get(idx).map(String::as_str));
    }
}

pub(crate) fn finalize_3way_selection_shortcuts(
    ctx: &egui::Context,
    is_standalone: bool,
    proj: &cg_diff::ThreeWayPaneProjection,
    is_merge_below: bool,
) {
    let left_id = Id::new(("sel_cs_ours", is_standalone));
    let right_id = Id::new(("sel_cs_theirs", is_standalone));
    let center_id = if is_merge_below {
        Id::new(("sel_cs_mb_center", is_standalone))
    } else {
        Id::new(("sel_cs_center", is_standalone))
    };
    finalize_pane_selection_shortcuts(ctx, left_id, proj.left_lines.len(), |idx| {
        proj.left_lines.get(idx).map(|l| l.text.as_str())
    });
    finalize_pane_selection_shortcuts(ctx, center_id, proj.center_lines.len(), |idx| {
        proj.center_lines.get(idx).map(|l| l.text.as_str())
    });
    finalize_pane_selection_shortcuts(ctx, right_id, proj.right_lines.len(), |idx| {
        proj.right_lines.get(idx).map(|l| l.text.as_str())
    });
}

fn apply_select_all_to_state<'a>(
    state: &mut DiffSelectionState,
    pane_id: Id,
    total_rows: usize,
    line_at: &mut impl FnMut(usize) -> Option<&'a str>,
) {
    if total_rows == 0 {
        return;
    }
    let last_row = total_rows - 1;
    let last_len = line_at(last_row).map_or(0, |s| s.chars().count());
    state.active_pane = Some(pane_id);
    state.anchor = Some(DiffTextPos {
        row: 0,
        col_chars: 0,
    });
    state.head = Some(DiffTextPos {
        row: last_row,
        col_chars: last_len,
    });
    state.dragging = false;
}

#[cfg(test)]
mod tests {
    use super::*;
    use cg_diff::{FileDiffDocument, ThreeWayMergeDocument};
    use std::collections::HashSet;

    #[test]
    fn test_diff_text_selection_column_isolated_copy_in_2way_and_3way() {
        let lines = ["let caffè = 1;", "let beta = 2;", "let omega = 3;"];
        let sub = extract_selected_text(
            DiffTextPos {
                row: 0,
                col_chars: 4,
            },
            DiffTextPos {
                row: 2,
                col_chars: 9,
            },
            |idx| lines.get(idx).copied(),
        );
        assert_eq!(sub, "caffè = 1;\nlet beta = 2;\nlet omega");

        let doc = FileDiffDocument::compute(
            "src/lib.rs",
            "old_first()\nold_second()\n",
            "new_first()\nnew_second()\n",
            3,
        );
        let sbs_rows = doc.build_side_by_side_rows(&HashSet::new(), false);
        let ctx = egui::Context::default();
        let scope_id = Id::new("wt_sbs_sel");
        let right_id = scope_id.with("right");
        ctx.data_mut(|d| {
            d.insert_temp(
                state_storage_id(),
                DiffSelectionState {
                    active_pane: Some(right_id),
                    anchor: Some(DiffTextPos {
                        row: 0,
                        col_chars: 0,
                    }),
                    head: Some(DiffTextPos {
                        row: 1,
                        col_chars: 12,
                    }),
                    dragging: false,
                },
            );
        });
        let out = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::Copy],
                ..Default::default()
            },
            |c| finalize_sbs_selection_shortcuts(c, scope_id, &sbs_rows, None),
        );
        let copied = out
            .platform_output
            .commands
            .iter()
            .find_map(|cmd| match cmd {
                egui::OutputCommand::CopyText(t) => Some(t.clone()),
                _ => None,
            })
            .expect("CopyText command must be emitted for 2-way selection");
        assert_eq!(copied, "new_first()\nnew_second()");
        assert!(!copied.contains("old_"));

        let doc3 = ThreeWayMergeDocument::parse_conflicted_text(
            "src/m.rs",
            "top()\n<<<<<<< HEAD\nours_only()\n=======\ntheirs_only()\n>>>>>>> br\nbot()\n",
        );
        let proj = doc3.project_panes(1, false);
        let ours_id = Id::new(("sel_cs_ours", true));
        ctx.data_mut(|d| {
            d.insert_temp(
                state_storage_id(),
                DiffSelectionState {
                    active_pane: Some(ours_id),
                    anchor: None,
                    head: None,
                    dragging: false,
                },
            );
        });
        let _ = ctx.run(
            egui::RawInput {
                modifiers: egui::Modifiers::CTRL,
                events: vec![egui::Event::Key {
                    key: Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::CTRL,
                }],
                ..Default::default()
            },
            |c| finalize_3way_selection_shortcuts(c, true, &proj, false),
        );
        let out3 = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::Copy],
                ..Default::default()
            },
            |c| finalize_3way_selection_shortcuts(c, true, &proj, false),
        );
        let copied3 = out3
            .platform_output
            .commands
            .iter()
            .find_map(|cmd| match cmd {
                egui::OutputCommand::CopyText(t) => Some(t.clone()),
                _ => None,
            })
            .expect("CopyText command must be emitted for 3-way Ours pane");
        assert_eq!(copied3, "top()\nours_only()\nbot()");
    }
}
