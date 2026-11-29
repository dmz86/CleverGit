pub(crate) mod fonts;
pub(crate) mod palette;

use cg_core::{RgbColor, ThemePalette};
use eframe::egui::{self, Color32, CornerRadius, Stroke};

pub(crate) fn to_color32(c: RgbColor) -> Color32 {
    Color32::from_rgb(c.0, c.1, c.2)
}

pub(crate) fn to_rgba(c: RgbColor, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.0, c.1, c.2, alpha)
}

pub(crate) fn apply_theme(ctx: &egui::Context, palette: &ThemePalette) {
    let mut visuals = if palette.dark_mode {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };

    visuals.panel_fill = to_color32(palette.bg_primary);
    visuals.window_fill = to_color32(palette.bg_secondary);
    visuals.faint_bg_color = to_color32(palette.bg_secondary);
    visuals.extreme_bg_color = to_color32(palette.bg_primary);
    visuals.selection.bg_fill = to_color32(palette.accent).gamma_multiply(0.22);
    visuals.selection.stroke = Stroke::new(1.0, to_color32(palette.accent));
    visuals.widgets.noninteractive.bg_fill = to_color32(palette.bg_secondary);
    visuals.widgets.inactive.bg_fill = to_color32(palette.bg_elevated);
    visuals.widgets.hovered.bg_fill = to_color32(palette.accent).gamma_multiply(0.18);
    visuals.widgets.active.bg_fill = to_color32(palette.accent).gamma_multiply(0.30);
    visuals.window_corner_radius = CornerRadius::same(4);
    ctx.set_visuals(visuals);
}
