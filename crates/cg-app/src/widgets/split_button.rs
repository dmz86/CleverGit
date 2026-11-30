use cg_core::ThemePalette;
use eframe::egui::{
    self, Align2, CornerRadius, FontFamily, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind,
    Vec2,
};

use crate::icons::paint_toolbar_icon;
use crate::theme::fonts::measure_text_width;
use crate::theme::palette::panel_border_color;
use crate::theme::to_color32;
use crate::widgets::{apply_accessible_button, paint_focus_ring};

/// Obsidian Studio split-button widget: `[icon + label]` primary click zone + inner divider + `[16px chevron]` dropdown popup.
#[allow(dead_code)]
pub(crate) fn split_button(
    ui: &mut egui::Ui,
    id_salt: &str,
    icon_kind: &str,
    label: &str,
    enabled: bool,
    palette: &ThemePalette,
    render_menu: impl FnOnce(&mut egui::Ui),
) -> bool {
    let font = FontId::new(11.5, FontFamily::Proportional);
    let text_w = measure_text_width(ui, font.clone(), label);
    let primary_w = (22.0 + text_w + 10.0).max(52.0);
    let chevron_w = 16.0;
    let total_w = primary_w + chevron_w;
    let height = 28.0;

    let (full_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, height), Sense::hover());
    let primary_rect = Rect::from_min_size(full_rect.min, Vec2::new(primary_w, height));
    let chevron_rect = Rect::from_min_size(
        Pos2::new(primary_rect.right(), full_rect.top()),
        Vec2::new(chevron_w, height),
    );

    let (primary_resp, chevron_resp) = ui
        .add_enabled_ui(enabled, |ui| {
            let p_resp = ui.interact(
                primary_rect,
                ui.id().with((id_salt, "primary")),
                Sense::click(),
            );
            let c_resp = ui.interact(
                chevron_rect,
                ui.id().with((id_salt, "chevron")),
                Sense::click(),
            );
            (p_resp, c_resp)
        })
        .inner;

    let popup_id = ui.make_persistent_id((id_salt, "split_popup"));
    let popup_open = ui.memory(|m| m.is_popup_open(popup_id));
    apply_accessible_button(&primary_resp, label, None, enabled);
    apply_accessible_button(
        &chevron_resp,
        label,
        Some(popup_open),
        enabled,
    );

    let p = ui.painter();
    let any_hover = enabled && (primary_resp.hovered() || chevron_resp.hovered());
    let fill_col = if any_hover {
        to_color32(palette.bg_elevated)
    } else {
        to_color32(palette.bg_secondary)
    };
    p.rect_filled(full_rect, CornerRadius::same(6), fill_col);
    if enabled && primary_resp.hovered() {
        p.rect_filled(
            primary_rect,
            CornerRadius::same(6),
            to_color32(palette.accent).gamma_multiply(0.14),
        );
    }
    if enabled && chevron_resp.hovered() {
        p.rect_filled(
            chevron_rect,
            CornerRadius::same(6),
            to_color32(palette.accent).gamma_multiply(0.18),
        );
    }
    let border_col = panel_border_color(palette);
    p.rect_stroke(
        full_rect,
        CornerRadius::same(6),
        Stroke::new(1.0, border_col),
        StrokeKind::Inside,
    );
    p.line_segment(
        [
            Pos2::new(primary_rect.right(), full_rect.top() + 4.0),
            Pos2::new(primary_rect.right(), full_rect.bottom() - 4.0),
        ],
        Stroke::new(1.0, border_col),
    );

    let icon_col = if enabled {
        to_color32(palette.accent)
    } else {
        to_color32(palette.text_muted).gamma_multiply(0.55)
    };
    let text_col = if enabled {
        to_color32(palette.text_primary)
    } else {
        to_color32(palette.text_muted).gamma_multiply(0.55)
    };
    paint_toolbar_icon(
        p,
        Pos2::new(primary_rect.left() + 12.0, primary_rect.center().y),
        icon_kind,
        icon_col,
        fill_col,
    );
    p.text(
        Pos2::new(primary_rect.left() + 23.0, primary_rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        text_col,
    );

    let tri_c = chevron_rect.center();
    p.add(Shape::convex_polygon(
        vec![
            Pos2::new(tri_c.x - 3.0, tri_c.y - 1.5),
            Pos2::new(tri_c.x + 3.0, tri_c.y - 1.5),
            Pos2::new(tri_c.x, tri_c.y + 2.5),
        ],
        text_col,
        Stroke::NONE,
    ));

    if enabled && primary_resp.has_focus() {
        paint_focus_ring(ui, primary_rect, CornerRadius::same(6), palette);
    }
    if enabled && chevron_resp.has_focus() {
        paint_focus_ring(ui, chevron_rect, CornerRadius::same(6), palette);
    }

    if enabled && chevron_resp.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup_id));
    }
    egui::popup_below_widget(
        ui,
        popup_id,
        &chevron_resp,
        egui::PopupCloseBehavior::CloseOnClick,
        |ui| {
            ui.set_min_width(175.0);
            ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), render_menu);
        },
    );

    enabled && primary_resp.clicked()
}

#[allow(dead_code)]
pub(crate) fn toolbar_btn_width(ui: &egui::Ui, label: &str, has_dropdown: bool) -> f32 {
    let extra_w = if has_dropdown { 16.0 } else { 8.0 };
    let text_w = measure_text_width(ui, FontId::new(10.5, FontFamily::Proportional), label);
    (text_w + extra_w).max(36.0)
}

#[allow(dead_code)]
pub(crate) fn toolbar_icon_btn(
    ui: &mut egui::Ui,
    icon_kind: &str,
    label: &str,
    enabled: bool,
    has_dropdown: bool,
    palette: &ThemePalette,
) -> bool {
    let resp = toolbar_icon_btn_resp(ui, icon_kind, label, enabled, has_dropdown, palette);
    enabled && resp.clicked()
}

#[allow(dead_code)]
pub(crate) fn toolbar_icon_btn_resp(
    ui: &mut egui::Ui,
    icon_kind: &str,
    label: &str,
    enabled: bool,
    has_dropdown: bool,
    palette: &ThemePalette,
) -> egui::Response {
    let btn_w = toolbar_btn_width(ui, label, has_dropdown);
    let desired = Vec2::new(btn_w, 38.0);
    let (rect, resp) = ui
        .add_enabled_ui(enabled, |ui| ui.allocate_exact_size(desired, Sense::click()))
        .inner;
    apply_accessible_button(&resp, label, None, enabled);
    if enabled && resp.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(4),
            to_color32(palette.accent).gamma_multiply(0.15),
        );
    }
    let icon_col = if !enabled {
        to_color32(palette.text_muted).gamma_multiply(0.55)
    } else {
        to_color32(palette.accent)
    };
    let text_col = if !enabled {
        to_color32(palette.text_muted).gamma_multiply(0.55)
    } else {
        to_color32(palette.text_primary)
    };

    let ic = Pos2::new(rect.center().x, rect.top() + 11.0);
    let p = ui.painter();
    paint_toolbar_icon(
        p,
        ic,
        icon_kind,
        icon_col,
        to_color32(palette.bg_secondary),
    );

    let label_x = if has_dropdown {
        rect.center().x - 4.0
    } else {
        rect.center().x
    };
    let label_y = rect.bottom() - 9.0;
    let galley = p.layout_no_wrap(
        label.to_string(),
        FontId::new(10.5, FontFamily::Proportional),
        text_col,
    );
    let text_w = galley.size().x;
    p.galley(
        Pos2::new(label_x - text_w * 0.5, label_y - galley.size().y * 0.5),
        galley,
        text_col,
    );
    if has_dropdown {
        let tri_c = Pos2::new(label_x + text_w * 0.5 + 5.5, label_y + 0.5);
        p.add(Shape::convex_polygon(
            vec![
                Pos2::new(tri_c.x - 3.0, tri_c.y - 1.5),
                Pos2::new(tri_c.x + 3.0, tri_c.y - 1.5),
                Pos2::new(tri_c.x, tri_c.y + 2.5),
            ],
            text_col,
            Stroke::NONE,
        ));
    }
    if enabled && resp.has_focus() {
        paint_focus_ring(ui, rect, CornerRadius::same(4), palette);
    }

    resp
}
