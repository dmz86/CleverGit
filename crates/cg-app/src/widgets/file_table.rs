use std::collections::BTreeSet;

use cg_core::{I18n, ThemePalette};
use cg_git::{FileChangeKind, FileStatusEntry};
use eframe::egui::{self, Align, Layout, RichText, Sense, Vec2};

use crate::icons::{StatusBadgeKind, paint_status_badge_icon};
use crate::state::caches_filters::{FileSortColumn, FileSortSpec};
use crate::theme::to_color32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileDragPayload {
    pub(crate) from_staged: bool,
    pub(crate) paths: Vec<String>,
}

#[allow(dead_code)]
pub(crate) enum FileTableAction {
    Select(String),
    SelectClick {
        path: String,
        row_idx: usize,
        ctrl_or_cmd: bool,
        shift: bool,
    },
    Stage(String),
    StageSelected(Vec<String>),
    Unstage(String),
    UnstageSelected(Vec<String>),
    OpenConflictSolver(String),
    OpenIndexEditor(String),
    Discard {
        path: String,
        untracked: bool,
    },
    DiscardSelected(Vec<(String, bool)>),
    OpenBlame(String),
    OpenCompare {
        path: String,
        staged: bool,
    },
    OpenInTerminal(String),
    RevealInFileManager(String),
    OpenInDefaultEditor(String),
    SortColumn(FileSortColumn),
}

pub(crate) fn is_purely_staged_file(file: &FileStatusEntry) -> bool {
    file.is_staged() && !file.is_conflicted && file.worktree_status == FileChangeKind::Clean
}

pub(crate) fn effective_file_staged(
    is_staged_table: bool,
    split_staged_table: bool,
    file: &FileStatusEntry,
) -> bool {
    is_staged_table || (!split_staged_table && is_purely_staged_file(file))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_three_col_file_table_multi(
    ui: &mut egui::Ui,
    id_salt: &str,
    indices: &[usize],
    files: &[FileStatusEntry],
    is_staged_table: bool,
    split_staged_table: bool,
    max_height: f32,
    selected_paths: &BTreeSet<String>,
    selected_staged: bool,
    files_focus_staged: Option<bool>,
    sort: FileSortSpec,
    tr: &'static I18n,
    palette: &ThemePalette,
) -> Option<FileTableAction> {
    let scroll_h = (max_height - 20.0).max(20.0);
    let total_w = ui.available_width();
    let name_col_w = (total_w * 0.44).max(90.0);
    let state_col_w = (total_w * 0.22).max(65.0);
    let name_hdr = if is_staged_table {
        tr.col_file_name_staged
    } else {
        tr.col_file_name
    };
    let table_is_active = files_focus_staged.unwrap_or(selected_staged) == is_staged_table;
    let mut pending_action: Option<FileTableAction> = None;

    ui.push_id(id_salt, |ui| {
        ui.vertical(|ui| {
            egui_extras::TableBuilder::new(ui)
                .id_salt(id_salt)
                .sense(Sense::click_and_drag())
                .min_scrolled_height(scroll_h)
                .max_scroll_height(scroll_h)
                .auto_shrink([false, false])
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(
                    egui_extras::Column::initial(name_col_w)
                        .at_least(60.0)
                        .resizable(true)
                        .clip(true),
                )
                .column(
                    egui_extras::Column::initial(state_col_w)
                        .at_least(50.0)
                        .resizable(true)
                        .clip(true),
                )
                .column(egui_extras::Column::remainder().at_least(40.0).clip(true))
                .header(18.0, |mut header| {
                    header.col(|ui| {
                        render_sortable_header_cell(
                            ui,
                            name_hdr,
                            FileSortColumn::Name,
                            sort,
                            palette,
                            &mut pending_action,
                        );
                    });
                    header.col(|ui| {
                        render_sortable_header_cell(
                            ui,
                            tr.col_state,
                            FileSortColumn::State,
                            sort,
                            palette,
                            &mut pending_action,
                        );
                    });
                    header.col(|ui| {
                        render_sortable_header_cell(
                            ui,
                            tr.col_rel_dir,
                            FileSortColumn::RelativeDir,
                            sort,
                            palette,
                            &mut pending_action,
                        );
                    });
                })
                .body(|body| {
                    body.rows(20.0, indices.len(), |mut row| {
                        let row_idx = row.index();
                        let file = &files[indices[row_idx]];
                        let is_selected =
                            table_is_active && selected_paths.contains(&file.path);
                        row.set_selected(is_selected);
                        render_file_table_row(
                            &mut row,
                            row_idx,
                            file,
                            files,
                            selected_paths,
                            is_staged_table,
                            split_staged_table,
                            table_is_active,
                            tr,
                            palette,
                            &mut pending_action,
                        );
                    });
                });
        });
    });

    pending_action
}

fn render_sortable_header_cell(
    ui: &mut egui::Ui,
    label: &str,
    column: FileSortColumn,
    active_sort: FileSortSpec,
    palette: &ThemePalette,
    pending_action: &mut Option<FileTableAction>,
) {
    let is_active = active_sort.column == column;
    let cell_rect = ui.available_rect_before_wrap();
    let resp = ui.interact(
        cell_rect,
        ui.id().with(("file_hdr_sort", column)),
        Sense::click(),
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.painter().rect_filled(
            cell_rect,
            egui::CornerRadius::same(2),
            to_color32(palette.hover_bg),
        );
    }
    let text_col = if is_active || resp.hovered() {
        to_color32(palette.text_primary)
    } else {
        to_color32(palette.text_muted)
    };
    let mut text = RichText::new(label).size(11.0).color(text_col);
    if is_active {
        text = text.strong();
    }
    let reserve_w = if is_active { 14.0 } else { 2.0 };
    let lbl_max_w = (cell_rect.width() - reserve_w).max(8.0);
    let lbl_resp = ui
        .allocate_ui_with_layout(
            Vec2::new(lbl_max_w, cell_rect.height()),
            Layout::left_to_right(Align::Center),
            |ui| ui.add(egui::Label::new(text).selectable(false).truncate()),
        )
        .inner;
    if is_active {
        let cx = (lbl_resp.rect.right() + 7.0).min(cell_rect.right() - 5.0);
        let cy = cell_rect.center().y;
        let accent = to_color32(palette.accent);
        let pts = if active_sort.ascending {
            vec![
                egui::pos2(cx, cy - 2.5),
                egui::pos2(cx + 3.5, cy + 2.5),
                egui::pos2(cx - 3.5, cy + 2.5),
            ]
        } else {
            vec![
                egui::pos2(cx - 3.5, cy - 2.5),
                egui::pos2(cx + 3.5, cy - 2.5),
                egui::pos2(cx, cy + 2.5),
            ]
        };
        ui.painter()
            .add(egui::Shape::convex_polygon(pts, accent, egui::Stroke::NONE));
    }
    if resp.clicked() {
        *pending_action = Some(FileTableAction::SortColumn(column));
    }
}

#[allow(clippy::too_many_arguments)]
fn render_file_table_row(
    row: &mut egui_extras::TableRow<'_, '_>,
    row_idx: usize,
    file: &FileStatusEntry,
    all_files: &[FileStatusEntry],
    selected_paths: &BTreeSet<String>,
    is_staged_table: bool,
    split_staged_table: bool,
    table_is_active: bool,
    tr: &'static I18n,
    palette: &ThemePalette,
    pending_action: &mut Option<FileTableAction>,
) {
    let muted = to_color32(palette.text_muted);
    let add_fg = to_color32(palette.diff_add_fg);
    let del_fg = to_color32(palette.diff_del_fg);
    let accent_fg = to_color32(palette.accent);
    let conflict_fg = to_color32(palette.accent_amber);
    let effective_staged = effective_file_staged(is_staged_table, split_staged_table, file);

    let (state_text, text_color, badge_kind) = if file.is_conflicted {
        (tr.file_state_conflicted, conflict_fg, StatusBadgeKind::Conflicted)
    } else if effective_staged {
        let lbl = match file.index_status {
            FileChangeKind::Added => tr.file_state_added,
            FileChangeKind::Deleted => tr.file_state_removed,
            FileChangeKind::Renamed => tr.file_state_renamed,
            FileChangeKind::Copied => tr.file_state_copied,
            FileChangeKind::Conflicted => tr.file_state_conflicted,
            _ => tr.file_state_staged,
        };
        (lbl, add_fg, StatusBadgeKind::Staged)
    } else if file.is_unchanged() {
        (tr.file_state_unchanged, muted, StatusBadgeKind::Unchanged)
    } else if file.worktree_status == FileChangeKind::Untracked {
        (tr.file_state_untracked, accent_fg, StatusBadgeKind::Untracked)
    } else {
        let lbl = match file.worktree_status {
            FileChangeKind::Modified => tr.file_state_modified,
            FileChangeKind::Added => tr.file_state_added,
            FileChangeKind::Deleted => tr.file_state_missing,
            FileChangeKind::Renamed => tr.file_state_renamed,
            FileChangeKind::Copied => tr.file_state_copied,
            FileChangeKind::Untracked => tr.file_state_untracked,
            FileChangeKind::Ignored => tr.file_state_ignored,
            FileChangeKind::Conflicted => tr.file_state_conflicted,
            FileChangeKind::Clean => tr.file_state_unchanged,
        };
        (lbl, del_fg, StatusBadgeKind::Modified)
    };

    row.col(|ui| {
        let (badge_rect, _) = ui.allocate_exact_size(Vec2::new(10.0, 14.0), Sense::hover());
        paint_status_badge_icon(ui.painter(), badge_rect, badge_kind, text_color);
        ui.add(
            egui::Label::new(
                RichText::new(file.file_name())
                    .size(12.0)
                    .color(text_color),
            )
            .selectable(false),
        );
    });

    row.col(|ui| {
        ui.add(
            egui::Label::new(RichText::new(state_text).size(11.5).color(text_color))
                .selectable(false),
        );
    });

    row.col(|ui| {
        ui.add(
            egui::Label::new(RichText::new(file.relative_dir()).size(11.5).color(muted))
                .selectable(false),
        );
    });

    let resp = row.response();
    if resp.clicked() {
        let (ctrl_or_cmd, shift) =
            resp.ctx.input(|i| (i.modifiers.ctrl || i.modifiers.command, i.modifiers.shift));
        *pending_action = Some(FileTableAction::SelectClick {
            path: file.path.clone(),
            row_idx,
            ctrl_or_cmd,
            shift,
        });
    }
    if resp.secondary_clicked() && !(table_is_active && selected_paths.contains(&file.path)) {
        *pending_action = Some(FileTableAction::SelectClick {
            path: file.path.clone(),
            row_idx,
            ctrl_or_cmd: false,
            shift: false,
        });
    }
    if resp.double_clicked() {
        *pending_action = Some(FileTableAction::OpenCompare {
            path: file.path.clone(),
            staged: effective_staged,
        });
    }
    if resp.drag_started() {
        let drag_paths = if table_is_active
            && selected_paths.contains(&file.path)
            && !selected_paths.is_empty()
        {
            selected_paths.iter().cloned().collect()
        } else {
            vec![file.path.clone()]
        };
        resp.dnd_set_drag_payload(FileDragPayload {
            from_staged: effective_staged,
            paths: drag_paths,
        });
    }
    resp.context_menu(|ui| {
        render_file_row_context_menu(
            ui,
            file,
            all_files,
            selected_paths,
            is_staged_table,
            split_staged_table,
            table_is_active,
            tr,
            pending_action,
        );
    });
}

#[allow(clippy::too_many_arguments)]
fn render_file_row_multi_menu(
    ui: &mut egui::Ui,
    all_files: &[FileStatusEntry],
    selected_paths: &BTreeSet<String>,
    is_staged_table: bool,
    split_staged_table: bool,
    tr: &'static I18n,
    pending_action: &mut Option<FileTableAction>,
) -> bool {
    let count = selected_paths.len();
    ui.label(RichText::new(format!("{count} {}", tr.files_selected_count)).strong().size(11.5));
    ui.separator();
    let (stage_paths, unstage_paths): (Vec<String>, Vec<String>) = if split_staged_table {
        let batch: Vec<String> = selected_paths.iter().cloned().collect();
        if is_staged_table {
            (Vec::new(), batch)
        } else {
            (batch, Vec::new())
        }
    } else {
        let st = selected_paths
            .iter()
            .filter(|p| {
                all_files.iter().any(|f| {
                    &f.path == *p
                        && !f.is_unchanged()
                        && (f.worktree_status != FileChangeKind::Clean || f.is_conflicted)
                })
            })
            .cloned()
            .collect();
        let unst = selected_paths
            .iter()
            .filter(|p| all_files.iter().any(|f| &f.path == *p && f.is_staged()))
            .cloned()
            .collect();
        (st, unst)
    };
    if !stage_paths.is_empty()
        && ui
            .button(format!("+ {} ({})", tr.files_stage_selected, stage_paths.len()))
            .clicked()
    {
        ui.close_menu();
        *pending_action = Some(FileTableAction::StageSelected(stage_paths));
        return true;
    }
    if !unstage_paths.is_empty()
        && ui
            .button(format!("- {} ({})", tr.files_unstage_selected, unstage_paths.len()))
            .clicked()
    {
        ui.close_menu();
        *pending_action = Some(FileTableAction::UnstageSelected(unstage_paths));
        return true;
    }
    let discard_items: Vec<(String, bool)> = selected_paths
        .iter()
        .filter_map(|p| {
            all_files.iter().find(|f| &f.path == p).and_then(|f| {
                if f.is_unchanged() {
                    None
                } else {
                    Some((p.clone(), f.worktree_status == FileChangeKind::Untracked))
                }
            })
        })
        .collect();
    if !discard_items.is_empty()
        && ui
            .button(format!("{} ({})...", tr.files_discard_selected, discard_items.len()))
            .clicked()
    {
        ui.close_menu();
        *pending_action = Some(FileTableAction::DiscardSelected(discard_items));
        return true;
    }
    ui.separator();
    false
}

#[allow(clippy::too_many_arguments)]
fn render_file_row_context_menu(
    ui: &mut egui::Ui,
    file: &FileStatusEntry,
    all_files: &[FileStatusEntry],
    selected_paths: &BTreeSet<String>,
    is_staged_table: bool,
    split_staged_table: bool,
    table_is_active: bool,
    tr: &'static I18n,
    pending_action: &mut Option<FileTableAction>,
) {
    let multi_active =
        table_is_active && selected_paths.len() > 1 && selected_paths.contains(&file.path);
    if multi_active
        && render_file_row_multi_menu(
            ui,
            all_files,
            selected_paths,
            is_staged_table,
            split_staged_table,
            tr,
            pending_action,
        )
    {
        return;
    }

    let show_stage = if split_staged_table {
        !is_staged_table
    } else {
        !file.is_unchanged()
            && (file.worktree_status != FileChangeKind::Clean || file.is_conflicted)
    };
    let show_unstage = if split_staged_table {
        is_staged_table
    } else {
        file.is_staged()
    };

    ui.label(RichText::new(&file.path).strong().size(11.5));
    ui.separator();
    if show_stage && ui.button(format!("+ {}", tr.tb_stage)).clicked() {
        ui.close_menu();
        *pending_action = Some(FileTableAction::Stage(file.path.clone()));
    }
    if show_unstage && ui.button(format!("- {}", tr.tb_unstage)).clicked() {
        ui.close_menu();
        *pending_action = Some(FileTableAction::Unstage(file.path.clone()));
    }
    if ui.button(format!("{}...", tr.cs_window_title)).clicked() {
        ui.close_menu();
        *pending_action = Some(FileTableAction::OpenConflictSolver(file.path.clone()));
    }
    if ui.button(format!("{}...", tr.tb_index_editor)).clicked() {
        ui.close_menu();
        *pending_action = Some(FileTableAction::OpenIndexEditor(file.path.clone()));
    }
    if !file.is_unchanged() && ui.button(tr.tb_discard).clicked() {
        ui.close_menu();
        let untracked = file.worktree_status == FileChangeKind::Untracked;
        *pending_action = Some(FileTableAction::Discard {
            path: file.path.clone(),
            untracked,
        });
    }
    if ui.button(tr.tb_blame).clicked() {
        ui.close_menu();
        *pending_action = Some(FileTableAction::OpenBlame(file.path.clone()));
    }
    ui.separator();
    if ui.button(tr.os_open_terminal).clicked() {
        ui.close_menu();
        *pending_action = Some(FileTableAction::OpenInTerminal(file.path.clone()));
    }
    if ui.button(tr.os_reveal_file_manager).clicked() {
        ui.close_menu();
        *pending_action = Some(FileTableAction::RevealInFileManager(file.path.clone()));
    }
    if ui.button(tr.os_open_default_editor).clicked() {
        ui.close_menu();
        *pending_action = Some(FileTableAction::OpenInDefaultEditor(file.path.clone()));
    }
}
