use cg_core::ThemePalette;
use eframe::egui::{Painter, Pos2, Stroke};

use crate::theme::palette::indent_guide_color;

/// Paint subtle vertical 1px IDE indentation guide lines at every 4-space tab stop inside leading whitespace.
pub(crate) fn paint_indent_guides(
    painter: &Painter,
    text_start_x: f32,
    top_y: f32,
    bottom_y: f32,
    line: &str,
    char_width: f32,
    palette: &ThemePalette,
) {
    let mut leading_cols = 0usize;
    for b in line.bytes() {
        if b == b' ' {
            leading_cols += 1;
        } else if b == b'\t' {
            leading_cols += 4;
        } else {
            break;
        }
    }
    if leading_cols < 4 {
        return;
    }
    let guide_col = indent_guide_color(palette);
    let max_level = (leading_cols / 4).min(16);
    for level in 1..=max_level {
        let x = (text_start_x + (level * 4) as f32 * char_width - 1.0).round();
        painter.line_segment(
            [Pos2::new(x, top_y), Pos2::new(x, bottom_y)],
            Stroke::new(1.0, guide_col),
        );
    }
}
