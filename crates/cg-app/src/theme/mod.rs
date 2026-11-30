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

pub(crate) fn apply_ui_zoom(ctx: &egui::Context, zoom: f32) {
    let safe_zoom = if zoom.is_finite() {
        zoom.clamp(cg_core::MIN_UI_ZOOM, cg_core::MAX_UI_ZOOM)
    } else {
        cg_core::DEFAULT_UI_ZOOM
    };
    let cur_zoom = ctx.zoom_factor();
    if (!cur_zoom.is_finite() || (cur_zoom - safe_zoom).abs() > 0.001)
        && ctx.pixels_per_point().is_finite()
    {
        ctx.set_zoom_factor(safe_zoom);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_ui_zoom_guards_nan_and_clamps_bounds() {
        let ctx = egui::Context::default();
        apply_ui_zoom(&ctx, 1.25);
        let _ = ctx.run(Default::default(), |_| {});
        assert!((ctx.zoom_factor() - 1.25).abs() < 0.001);

        apply_ui_zoom(&ctx, f32::NAN);
        let _ = ctx.run(Default::default(), |_| {});
        assert!((ctx.zoom_factor() - cg_core::DEFAULT_UI_ZOOM).abs() < 0.001);

        apply_ui_zoom(&ctx, f32::INFINITY);
        let _ = ctx.run(Default::default(), |_| {});
        assert!((ctx.zoom_factor() - cg_core::DEFAULT_UI_ZOOM).abs() < 0.001);

        apply_ui_zoom(&ctx, 0.2);
        let _ = ctx.run(Default::default(), |_| {});
        assert!((ctx.zoom_factor() - cg_core::MIN_UI_ZOOM).abs() < 0.001);

        apply_ui_zoom(&ctx, 5.0);
        let _ = ctx.run(Default::default(), |_| {});
        assert!((ctx.zoom_factor() - cg_core::MAX_UI_ZOOM).abs() < 0.001);
    }
}
