pub(crate) mod binary_preview;
pub(crate) mod binary_preview_model;
pub(crate) mod dag_canvas;
pub(crate) mod diff_overview_bar;
pub(crate) mod diff_search;
pub(crate) mod diff_text_selection;
pub(crate) mod file_table;
pub(crate) mod image_diff;
pub(crate) mod markdown;
pub(crate) mod split_button;
pub(crate) mod splitter;
#[cfg(test)]
mod tests;
pub(crate) mod virtual_diff;
pub(crate) mod virtual_diff_text;

use cg_core::ThemePalette;
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Stroke, StrokeKind};

use crate::theme::to_color32;

/// Paint single-line text strictly clipped to `clip_rect` so it never overflows into adjacent columns.
pub(crate) fn paint_clipped_text(
    ui: &egui::Ui,
    clip_rect: Rect,
    pos: Pos2,
    align: Align2,
    text: &str,
    font: FontId,
    color: Color32,
) {
    let safe_rect = clip_rect.intersect(ui.clip_rect());
    if safe_rect.width() <= 1.0 || safe_rect.height() <= 1.0 {
        return;
    }
    ui.painter_at(safe_rect).text(pos, align, text, font, color);
}

/// Attach accessible `WidgetInfo` metadata (`Button` or `SelectableLabel`, `enabled`, `label`, `selected`)
/// unconditionally without requiring the `accesskit` Cargo feature.
pub(crate) fn apply_accessible_button(
    resp: &egui::Response,
    label: &str,
    selected: Option<bool>,
    enabled: bool,
) {
    let label_owned = label.to_string();
    resp.widget_info(move || {
        if let Some(is_selected) = selected {
            egui::WidgetInfo::selected(
                egui::WidgetType::SelectableLabel,
                enabled,
                is_selected,
                label_owned.clone(),
            )
        } else {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label_owned.clone())
        }
    });
}

/// Paint a crisp 2px keyboard focus ring around `rect` using the active `ThemePalette`'s accent token.
pub(crate) fn paint_focus_ring(
    ui: &egui::Ui,
    rect: Rect,
    rounding: CornerRadius,
    palette: &ThemePalette,
) {
    ui.painter().rect_stroke(
        rect.expand(1.0),
        rounding,
        Stroke::new(2.0, to_color32(palette.accent)),
        StrokeKind::Outside,
    );
}
