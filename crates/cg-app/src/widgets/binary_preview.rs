use std::collections::HashMap;

use cg_core::{I18n, ThemePalette};
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, RichText, Stroke, StrokeKind, Vec2};

use crate::theme::palette::panel_border_color;
use crate::theme::to_color32;
use crate::widgets::{apply_accessible_button, paint_focus_ring};

#[cfg(test)]
pub(crate) use super::binary_preview_model::{
    BinaryFormatKind, detect_binary_format, format_hex_dump_lines,
};
pub(crate) use super::binary_preview_model::{
    BinaryPairPreview, BinarySidePreview, DecodedImageData, build_binary_pair_preview, is_svg_path,
};
pub(crate) use super::image_diff::BinaryPreviewScope;

/// Test-compatible adapter preserving `HashMap<(u64, bool, bool), egui::TextureHandle>` callers.
#[allow(dead_code)]
pub(crate) fn render_binary_pair_preview(
    ui: &mut egui::Ui,
    preview: &BinaryPairPreview,
    texture_cache: &mut HashMap<(u64, bool, bool), egui::TextureHandle>,
    diff_gen: u64,
    palette: &ThemePalette,
    tr: &'static I18n,
) {
    let mut lru = crate::widgets::image_diff::ImageDiffTextureCache::default();
    for (&(g, c, is_new), handle) in texture_cache.iter() {
        let s = if c {
            BinaryPreviewScope::CommitDiff
        } else {
            BinaryPreviewScope::WorkingTree
        };
        let _ = lru.get_or_insert((g, s, u8::from(is_new), 0), || handle.clone());
    }
    render_binary_pair_preview_scoped(
        ui,
        preview,
        &mut lru,
        diff_gen,
        BinaryPreviewScope::WorkingTree,
        palette,
        tr,
    );
    texture_cache.clear();
    for (k, handle) in lru.iter_base_handles() {
        texture_cache.insert(k, handle.clone());
    }
}

#[allow(dead_code)]
pub(crate) fn render_binary_pair_preview_scoped(
    ui: &mut egui::Ui,
    preview: &BinaryPairPreview,
    texture_cache: &mut crate::widgets::image_diff::ImageDiffTextureCache,
    diff_gen: u64,
    scope: BinaryPreviewScope,
    palette: &ThemePalette,
    tr: &'static I18n,
) {
    let has_any_image = preview.old.image.is_some() || preview.new.image.is_some();
    let tab_id = ui.make_persistent_id(("binary_preview_hex_tab", scope));
    let mut show_hex = ui
        .data(|d| d.get_temp::<bool>(tab_id))
        .unwrap_or(!has_any_image);
    if !has_any_image {
        show_hex = true;
    }

    let delta = preview.new.byte_len as isize - preview.old.byte_len as isize;
    let delta_str = if delta >= 0 {
        format!("+{delta} B")
    } else {
        format!("{delta} B")
    };
    let delta_col = if delta > 0 {
        to_color32(palette.diff_add_fg)
    } else if delta < 0 {
        to_color32(palette.diff_del_fg)
    } else {
        to_color32(palette.text_muted)
    };

    show_hex = render_binary_preview_header(
        ui,
        preview,
        &delta_str,
        delta_col,
        has_any_image,
        show_hex,
        palette,
        tr,
    );
    ui.data_mut(|d| d.insert_temp(tab_id, show_hex));
    ui.add_space(4.0);

    if !show_hex && has_any_image {
        crate::widgets::image_diff::render_interactive_image_diff(
            ui,
            preview,
            texture_cache,
            diff_gen,
            scope,
            palette,
            tr,
        );
    } else {
        let ctx = ui.ctx().clone();
        render_binary_side_cards_row(
            ui,
            &ctx,
            preview,
            show_hex,
            texture_cache,
            diff_gen,
            scope,
            palette,
            tr,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_binary_preview_header(
    ui: &mut egui::Ui,
    preview: &BinaryPairPreview,
    delta_str: &str,
    delta_col: Color32,
    has_any_image: bool,
    mut show_hex: bool,
    palette: &ThemePalette,
    tr: &'static I18n,
) -> bool {
    let size_text = format!(
        "{}: {} B -> {} B ({delta_str})",
        tr.diff_binary_sizes, preview.old.byte_len, preview.new.byte_len
    );
    let title_w = crate::theme::fonts::measure_text_width(
        ui,
        egui::FontId::proportional(12.0),
        tr.diff_binary_title,
    );
    let size_w = crate::theme::fonts::measure_text_width(
        ui,
        egui::FontId::monospace(11.0),
        &size_text,
    );
    let tabs_w = crate::theme::fonts::measure_text_width(
        ui,
        egui::FontId::proportional(12.0),
        tr.binary_hex_tab,
    ) + crate::theme::fonts::measure_text_width(
        ui,
        egui::FontId::proportional(12.0),
        tr.binary_image_tab,
    ) + 32.0;

    if title_w + size_w + tabs_w + 28.0 <= ui.available_width() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr.diff_binary_title).strong().size(12.0));
            ui.label(
                RichText::new(&size_text)
                    .monospace()
                    .size(11.0)
                    .color(delta_col),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                show_hex = render_binary_preview_tabs(
                    ui,
                    has_any_image,
                    show_hex,
                    true,
                    palette,
                    tr,
                );
            });
        });
    } else {
        let avail_w = ui.available_width();
        ui.vertical(|ui| {
            if title_w + size_w + 12.0 <= avail_w {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr.diff_binary_title).strong().size(12.0));
                    ui.label(
                        RichText::new(&size_text)
                            .monospace()
                            .size(11.0)
                            .color(delta_col),
                    );
                });
            } else {
                ui.label(RichText::new(tr.diff_binary_title).strong().size(12.0));
                ui.label(
                    RichText::new(&size_text)
                        .monospace()
                        .size(11.0)
                        .color(delta_col),
                );
            }
            ui.horizontal_wrapped(|ui| {
                show_hex = render_binary_preview_tabs(
                    ui,
                    has_any_image,
                    show_hex,
                    false,
                    palette,
                    tr,
                );
            });
        });
    }
    show_hex
}

fn render_binary_preview_tabs(
    ui: &mut egui::Ui,
    has_any_image: bool,
    mut show_hex: bool,
    hex_first: bool,
    palette: &ThemePalette,
    tr: &'static I18n,
) -> bool {
    let render_hex = |ui: &mut egui::Ui, show_hex: &mut bool| {
        let hex_resp = ui.selectable_label(*show_hex, tr.binary_hex_tab);
        apply_accessible_button(&hex_resp, tr.binary_hex_tab, Some(*show_hex), true);
        if hex_resp.has_focus() {
            paint_focus_ring(ui, hex_resp.rect, CornerRadius::same(4), palette);
        }
        if hex_resp.clicked() {
            *show_hex = true;
        }
    };
    let render_img = |ui: &mut egui::Ui, show_hex: &mut bool| {
        let img_resp = ui
            .add_enabled_ui(has_any_image, |ui| {
                ui.selectable_label(!*show_hex && has_any_image, tr.binary_image_tab)
            })
            .inner;
        apply_accessible_button(
            &img_resp,
            tr.binary_image_tab,
            Some(!*show_hex && has_any_image),
            has_any_image,
        );
        if has_any_image && img_resp.has_focus() {
            paint_focus_ring(ui, img_resp.rect, CornerRadius::same(4), palette);
        }
        if img_resp.clicked() {
            *show_hex = false;
        }
    };
    if hex_first {
        render_hex(ui, &mut show_hex);
        render_img(ui, &mut show_hex);
    } else {
        render_img(ui, &mut show_hex);
        render_hex(ui, &mut show_hex);
    }
    show_hex
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_svg_preview_or_fallthrough(
    ui: &mut egui::Ui,
    meta: &crate::state::caches::DiffPairMeta,
    texture_cache: &mut crate::widgets::image_diff::ImageDiffTextureCache,
    diff_gen: u64,
    scope: BinaryPreviewScope,
    scope_tag: &str,
    palette: &ThemePalette,
    tr: &'static I18n,
) -> bool {
    if meta.any_binary() {
        return false;
    }
    let Some(preview) = meta
        .binary_preview
        .as_ref()
        .filter(|p| p.old.image.is_some() || p.new.image.is_some())
    else {
        return false;
    };
    let svg_id = ui.make_persistent_id((scope_tag, diff_gen, scope));
    let mut show_text = ui.data(|d| d.get_temp::<bool>(svg_id)).unwrap_or(false);
    ui.horizontal(|ui| {
        if ui.selectable_label(!show_text, tr.binary_image_tab).clicked() {
            show_text = false;
        }
        if ui.selectable_label(show_text, "XML").clicked() {
            show_text = true;
        }
    });
    ui.data_mut(|d| d.insert_temp(svg_id, show_text));
    if !show_text {
        render_binary_pair_preview_scoped(
            ui,
            preview,
            texture_cache,
            diff_gen,
            scope,
            palette,
            tr,
        );
        return true;
    }
    false
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_binary_side_cards_row(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    preview: &BinaryPairPreview,
    show_hex: bool,
    texture_cache: &mut crate::widgets::image_diff::ImageDiffTextureCache,
    diff_gen: u64,
    scope: BinaryPreviewScope,
    palette: &ThemePalette,
    tr: &'static I18n,
) {
    let avail_w = ui.available_width();
    let avail_h = ui.available_height().max(120.0);
    let col_w = ((avail_w - 8.0) * 0.5).floor().max(64.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        render_binary_side_card(
            ui,
            ctx,
            tr.bin_old_base,
            &preview.old,
            false,
            show_hex,
            col_w,
            avail_h,
            texture_cache,
            diff_gen,
            scope,
            palette,
            tr,
        );
        render_binary_side_card(
            ui,
            ctx,
            tr.bin_new_target,
            &preview.new,
            true,
            show_hex,
            col_w,
            avail_h,
            texture_cache,
            diff_gen,
            scope,
            palette,
            tr,
        );
    });
}

fn render_binary_side_card_header(
    ui: &mut egui::Ui,
    title: &str,
    side: &BinarySidePreview,
    inner_w: f32,
    palette: &ThemePalette,
    tr: &'static I18n,
) {
    let meta_text = if side.exists {
        let fmt_lbl = side.format_kind.label(tr);
        Some(if let Some(img) = &side.image {
            format!("{fmt_lbl} ({}x{}, {} B)", img.width, img.height, side.byte_len)
        } else {
            format!("{fmt_lbl} ({} B)", side.byte_len)
        })
    } else {
        None
    };
    let title_font = egui::FontId::proportional(11.5);
    let meta_font = egui::FontId::monospace(10.5);
    let title_w = crate::theme::fonts::measure_text_width(ui, title_font.clone(), title);
    let meta_w = meta_text
        .as_deref()
        .map_or(0.0, |m| crate::theme::fonts::measure_text_width(ui, meta_font.clone(), m));

    if meta_text.is_none() || title_w + meta_w + 10.0 <= inner_w {
        ui.horizontal(|ui| {
            let display_title = if title_w > inner_w {
                crate::theme::fonts::truncate_text_to_width(ui, title, &title_font, inner_w)
            } else {
                title.to_string()
            };
            let title_resp = ui.add(
                egui::Label::new(RichText::new(&display_title).strong().size(11.5)).extend(),
            );
            if display_title != title {
                title_resp.on_hover_text(title);
            }
            if let Some(meta) = &meta_text {
                ui.add(
                    egui::Label::new(
                        RichText::new(meta)
                            .monospace()
                            .size(10.5)
                            .color(to_color32(palette.text_muted)),
                    )
                    .extend(),
                );
            }
        });
    } else {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let display_title = if title_w > inner_w {
                crate::theme::fonts::truncate_text_to_width(ui, title, &title_font, inner_w)
            } else {
                title.to_string()
            };
            let title_resp = ui.add(
                egui::Label::new(RichText::new(&display_title).strong().size(11.5)).extend(),
            );
            if display_title != title {
                title_resp.on_hover_text(title);
            }
            if let Some(meta) = &meta_text {
                let display_meta = if meta_w > inner_w {
                    crate::theme::fonts::truncate_text_to_width(ui, meta, &meta_font, inner_w)
                } else {
                    meta.clone()
                };
                let meta_resp = ui.add(
                    egui::Label::new(
                        RichText::new(&display_meta)
                            .monospace()
                            .size(10.5)
                            .color(to_color32(palette.text_muted)),
                    )
                    .extend(),
                );
                if display_meta != *meta {
                    meta_resp.on_hover_text(meta);
                }
            }
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn render_binary_side_card(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    title: &str,
    side: &BinarySidePreview,
    is_new_side: bool,
    show_hex: bool,
    card_w: f32,
    card_h: f32,
    texture_cache: &mut crate::widgets::image_diff::ImageDiffTextureCache,
    diff_gen: u64,
    scope: BinaryPreviewScope,
    palette: &ThemePalette,
    tr: &'static I18n,
) {
    let border_col = panel_border_color(palette);
    let inner_w = (card_w - 18.0).max(46.0);
    egui::Frame::NONE
        .fill(to_color32(palette.bg_secondary))
        .stroke(Stroke::new(1.0, border_col))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);
                ui.set_min_height((card_h - 18.0).max(80.0));

                render_binary_side_card_header(ui, title, side, inner_w, palette, tr);
                ui.add_space(4.0);

                if !side.exists {
                    ui.label(
                        RichText::new(tr.bin_not_present)
                            .size(11.0)
                            .color(to_color32(palette.text_muted)),
                    );
                    return;
                }

                if !show_hex && let Some(img) = &side.image {
                    let key = (diff_gen, scope, u8::from(is_new_side), 0);
                    let tex = texture_cache.get_or_insert(key, || {
                        let name = format!("cg_bin_{diff_gen}_{scope:?}_{is_new_side}");
                        ctx.load_texture(
                            name,
                            (*img.color_image).clone(),
                            egui::TextureOptions::LINEAR,
                        )
                    });
                    let max_w = inner_w.max(24.0);
                    let max_h = (ui.available_height() - 6.0).clamp(60.0, 360.0);
                    let src_sz = tex.size_vec2();
                    let scale = (max_w / src_sz.x.max(1.0))
                        .min(max_h / src_sz.y.max(1.0))
                        .min(1.0);
                    let draw_sz = src_sz * scale;
                    let (img_rect, _) = ui.allocate_exact_size(draw_sz, egui::Sense::hover());
                    paint_alpha_checkerboard(ui, img_rect, palette);
                    ui.painter_at(img_rect).image(
                        tex.id(),
                        img_rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    ui.painter().rect_stroke(
                        img_rect,
                        CornerRadius::ZERO,
                        Stroke::new(1.0, border_col),
                        StrokeKind::Inside,
                    );
                } else if side.hex_lines.is_empty() {
                    ui.label(
                        RichText::new(tr.diff_no_preview_available)
                            .size(11.0)
                            .color(to_color32(palette.text_muted)),
                    );
                } else {
                    let scroll_h = (ui.available_height() - 4.0).max(60.0);
                    egui::ScrollArea::both()
                        .id_salt(("bin_hex_scroll", is_new_side, diff_gen, scope))
                        .max_width(inner_w)
                        .max_height(scroll_h)
                        .auto_shrink([false, false])
                        .show_rows(ui, 16.0, side.hex_lines.len(), |ui, row_range| {
                            for idx in row_range {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&side.hex_lines[idx])
                                            .monospace()
                                            .size(10.5)
                                            .color(to_color32(palette.text_primary)),
                                    )
                                    .extend(),
                                );
                            }
                        });
                }
            });
        });
}

pub(crate) fn paint_alpha_checkerboard(ui: &egui::Ui, rect: Rect, palette: &ThemePalette) {
    let safe = rect.intersect(ui.clip_rect());
    if safe.width() <= 1.0 || safe.height() <= 1.0 {
        return;
    }
    let painter = ui.painter_at(safe);
    let c1 = to_color32(palette.bg_recessed);
    let c2 = to_color32(palette.bg_elevated);
    let tile = 10.0;
    let cols = (rect.width() / tile).ceil() as usize;
    let rows = (rect.height() / tile).ceil() as usize;
    painter.rect_filled(rect, CornerRadius::ZERO, c1);
    for r in 0..rows {
        for c in 0..cols {
            if (r + c) % 2 == 1 {
                let cell = Rect::from_min_size(
                    Pos2::new(rect.left() + c as f32 * tile, rect.top() + r as f32 * tile),
                    Vec2::splat(tile),
                );
                painter.rect_filled(cell, CornerRadius::ZERO, c2);
            }
        }
    }
}
