use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use cg_core::{I18n, ThemePalette};
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};

use crate::theme::palette::panel_border_color;
use crate::theme::to_color32;
use crate::widgets::binary_preview::{
    BinaryPairPreview, DecodedImageData, paint_alpha_checkerboard, render_binary_side_cards_row,
};
use crate::widgets::{apply_accessible_button, paint_focus_ring};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum BinaryPreviewScope {
    WorkingTree,
    CommitDiff,
    FileCompare,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ImageDiffMode {
    #[default]
    SideBySide,
    Swipe,
    OnionSkin,
    PixelDiff,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ImageDiffUiState {
    pub(crate) mode: ImageDiffMode,
    pub(crate) swipe_pos: f32,
    pub(crate) onion_alpha: f32,
    pub(crate) pixel_tolerance: u8,
}

impl Default for ImageDiffUiState {
    fn default() -> Self {
        Self {
            mode: ImageDiffMode::SideBySide,
            swipe_pos: 0.5,
            onion_alpha: 0.5,
            pixel_tolerance: 0,
        }
    }
}

#[derive(Clone)]
pub(crate) struct PixelDiffSummary {
    pub(crate) changed_pixels: usize,
    pub(crate) total_pixels: usize,
    pub(crate) diff_image: Arc<egui::ColorImage>,
}

/// Bounded LRU texture cache for old (`slot = 0`), new (`slot = 1`), and pixel-diff (`slot = 2`) images.
#[derive(Default)]
pub(crate) struct ImageDiffTextureCache {
    textures: HashMap<(u64, BinaryPreviewScope, u8, u8), egui::TextureHandle>,
    lru_order: VecDeque<(u64, BinaryPreviewScope, u8, u8)>,
    pixel_stats: HashMap<(u64, BinaryPreviewScope, u8), (usize, usize)>,
}

impl ImageDiffTextureCache {
    pub(crate) const MAX_TEXTURES: usize = 24;

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.textures.len()
    }

    pub(crate) fn get_or_insert(
        &mut self,
        key: (u64, BinaryPreviewScope, u8, u8),
        build: impl FnOnce() -> egui::TextureHandle,
    ) -> egui::TextureHandle {
        if let Some(existing) = self.textures.get(&key).cloned() {
            self.lru_order.retain(|k| k != &key);
            self.lru_order.push_back(key);
            return existing;
        }
        while self.textures.len() >= Self::MAX_TEXTURES {
            if let Some(evicted) = self.lru_order.pop_front() {
                self.textures.remove(&evicted);
                if evicted.2 == 2 {
                    self.pixel_stats.remove(&(evicted.0, evicted.1, evicted.3));
                }
            } else {
                break;
            }
        }
        let handle = build();
        self.textures.insert(key, handle.clone());
        self.lru_order.push_back(key);
        handle
    }

    pub(crate) fn get_or_insert_pixel_diff(
        &mut self,
        key: (u64, BinaryPreviewScope, u8, u8),
        build: impl FnOnce() -> (egui::TextureHandle, usize, usize),
    ) -> (egui::TextureHandle, usize, usize) {
        let stat_key = (key.0, key.1, key.3);
        if let (Some(existing), Some(&(changed, total))) =
            (self.textures.get(&key).cloned(), self.pixel_stats.get(&stat_key))
        {
            self.lru_order.retain(|k| k != &key);
            self.lru_order.push_back(key);
            return (existing, changed, total);
        }
        let mut built_stats = None;
        let handle = self.get_or_insert(key, || {
            let (tex, changed, total) = build();
            built_stats = Some((changed, total));
            tex
        });
        let (changed, total) = built_stats
            .or_else(|| self.pixel_stats.get(&stat_key).copied())
            .unwrap_or((0, 0));
        self.pixel_stats.insert(stat_key, (changed, total));
        (handle, changed, total)
    }

    pub(crate) fn evict_scope(&mut self, scope: BinaryPreviewScope) {
        self.textures.retain(|&(_, s, _, _), _| s != scope);
        self.lru_order.retain(|&(_, s, _, _)| s != scope);
        self.pixel_stats.retain(|&(_, s, _), _| s != scope);
    }

    pub(crate) fn iter_base_handles(
        &self,
    ) -> impl Iterator<Item = ((u64, bool, bool), &egui::TextureHandle)> {
        self.textures
            .iter()
            .filter_map(|(&(gen_id, scope, slot, param), h)| {
                if param == 0
                    && (slot == 0 || slot == 1)
                    && matches!(
                        scope,
                        BinaryPreviewScope::WorkingTree | BinaryPreviewScope::CommitDiff
                    )
                {
                    Some((
                        (gen_id, scope == BinaryPreviewScope::CommitDiff, slot == 1),
                        h,
                    ))
                } else {
                    None
                }
            })
    }
}

pub(crate) fn compute_pixel_diff(
    old: &DecodedImageData,
    new: &DecodedImageData,
    tolerance: u8,
    palette: &ThemePalette,
) -> PixelDiffSummary {
    let old_w = old.color_image.width();
    let old_h = old.color_image.height();
    let new_w = new.color_image.width();
    let new_h = new.color_image.height();
    let w = old_w.max(new_w);
    let h = old_h.max(new_h);
    let total_pixels = w.saturating_mul(h);

    if w == 0 || h == 0 {
        return PixelDiffSummary {
            changed_pixels: 0,
            total_pixels: 0,
            diff_image: Arc::new(egui::ColorImage::new([1, 1], Color32::TRANSPARENT)),
        };
    }

    let hi = to_color32(palette.diff_del_fg);
    let bg = to_color32(palette.bg_recessed);
    let hi_rgba = [hi.r(), hi.g(), hi.b(), 235u8];
    let tol = i16::from(tolerance);

    let mut rgba_bytes = Vec::with_capacity(total_pixels * 4);
    let mut changed_pixels = 0usize;

    for y in 0..h {
        for x in 0..w {
            let in_old = x < old_w && y < old_h;
            let in_new = x < new_w && y < new_h;
            if !in_old || !in_new {
                changed_pixels += 1;
                rgba_bytes.extend_from_slice(&hi_rgba);
                continue;
            }
            let p_old = old.color_image[(x, y)];
            let p_new = new.color_image[(x, y)];
            let dr = (i16::from(p_old.r()) - i16::from(p_new.r())).abs();
            let dg = (i16::from(p_old.g()) - i16::from(p_new.g())).abs();
            let db = (i16::from(p_old.b()) - i16::from(p_new.b())).abs();
            let da = (i16::from(p_old.a()) - i16::from(p_new.a())).abs();
            if dr.max(dg).max(db).max(da) > tol {
                changed_pixels += 1;
                rgba_bytes.extend_from_slice(&hi_rgba);
            } else {
                let lum = ((u16::from(p_new.r()) * 77
                    + u16::from(p_new.g()) * 150
                    + u16::from(p_new.b()) * 29)
                    >> 8) as u8;
                let r = ((u16::from(lum) + u16::from(bg.r()) * 2) / 3) as u8;
                let g = ((u16::from(lum) + u16::from(bg.g()) * 2) / 3) as u8;
                let b = ((u16::from(lum) + u16::from(bg.b()) * 2) / 3) as u8;
                let a = p_new.a().max(60);
                rgba_bytes.extend_from_slice(&[r, g, b, a]);
            }
        }
    }

    PixelDiffSummary {
        changed_pixels,
        total_pixels,
        diff_image: Arc::new(egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba_bytes)),
    }
}

pub(crate) fn render_interactive_image_diff(
    ui: &mut egui::Ui,
    preview: &BinaryPairPreview,
    texture_cache: &mut ImageDiffTextureCache,
    diff_gen: u64,
    scope: BinaryPreviewScope,
    palette: &ThemePalette,
    tr: &'static I18n,
) {
    let state_id = ui.make_persistent_id(("img_diff_ui_state", diff_gen, scope));
    let mut state = ui
        .data(|d| d.get_temp::<ImageDiffUiState>(state_id))
        .unwrap_or_default();

    let ctx = ui.ctx().clone();
    let pixel_count_id = ui.make_persistent_id((
        "img_diff_pixel_count",
        diff_gen,
        scope,
        state.pixel_tolerance,
    ));
    let cached_pixel_count = ui.data(|d| d.get_temp::<(usize, usize)>(pixel_count_id));

    render_image_diff_toolbar(ui, &mut state, cached_pixel_count, palette, tr);
    ui.add_space(4.0);

    match state.mode {
        ImageDiffMode::SideBySide => {
            render_binary_side_cards_row(
                ui,
                &ctx,
                preview,
                false,
                texture_cache,
                diff_gen,
                scope,
                palette,
                tr,
            );
        }
        ImageDiffMode::Swipe => {
            render_image_diff_swipe(
                ui,
                &ctx,
                preview,
                &mut state,
                texture_cache,
                diff_gen,
                scope,
                palette,
                tr,
            );
        }
        ImageDiffMode::OnionSkin => {
            render_image_diff_onion(
                ui,
                &ctx,
                preview,
                &state,
                texture_cache,
                diff_gen,
                scope,
                palette,
                tr,
            );
        }
        ImageDiffMode::PixelDiff => {
            let counts = render_image_diff_pixel(
                ui,
                &ctx,
                preview,
                &state,
                texture_cache,
                diff_gen,
                scope,
                palette,
                tr,
            );
            if let Some(c) = counts {
                ui.data_mut(|d| d.insert_temp(pixel_count_id, c));
            }
        }
    }

    ui.data_mut(|d| d.insert_temp(state_id, state));
}

fn render_image_diff_toolbar(
    ui: &mut egui::Ui,
    state: &mut ImageDiffUiState,
    pixel_counts: Option<(usize, usize)>,
    palette: &ThemePalette,
    tr: &'static I18n,
) {
    ui.horizontal_wrapped(|ui| {
        for (mode, label) in [
            (ImageDiffMode::SideBySide, tr.img_diff_mode_sbs),
            (ImageDiffMode::Swipe, tr.img_diff_mode_swipe),
            (ImageDiffMode::OnionSkin, tr.img_diff_mode_onion),
            (ImageDiffMode::PixelDiff, tr.img_diff_mode_pixel),
        ] {
            let selected = state.mode == mode;
            let resp = ui.selectable_label(selected, label);
            apply_accessible_button(&resp, label, Some(selected), true);
            if resp.has_focus() {
                paint_focus_ring(ui, resp.rect, CornerRadius::same(4), palette);
            }
            if resp.clicked() {
                state.mode = mode;
            }
        }
    });
    if state.mode == ImageDiffMode::SideBySide {
        return;
    }
    ui.horizontal_wrapped(|ui| match state.mode {
        ImageDiffMode::SideBySide => {}
        ImageDiffMode::Swipe => {
            ui.add(
                egui::Label::new(
                    RichText::new(tr.img_diff_swipe_pos)
                        .size(11.0)
                        .color(to_color32(palette.text_muted)),
                )
                .extend(),
            );
            ui.add(egui::Slider::new(&mut state.swipe_pos, 0.0..=1.0).show_value(true));
        }
        ImageDiffMode::OnionSkin => {
            ui.add(
                egui::Label::new(
                    RichText::new(tr.img_diff_onion_opacity)
                        .size(11.0)
                        .color(to_color32(palette.text_muted)),
                )
                .extend(),
            );
            ui.add(egui::Slider::new(&mut state.onion_alpha, 0.0..=1.0).show_value(true));
        }
        ImageDiffMode::PixelDiff => {
            ui.add(
                egui::Slider::new(&mut state.pixel_tolerance, 0..=64)
                    .text("tol")
                    .show_value(true),
            );
            if let Some((changed, total)) = pixel_counts {
                let (msg, col) = if changed == 0 {
                    (tr.img_diff_identical.to_string(), to_color32(palette.diff_add_fg))
                } else {
                    (
                        format!("{} {changed} / {total}", tr.img_diff_changed_pixels),
                        to_color32(palette.diff_del_fg),
                    )
                };
                ui.add(egui::Label::new(RichText::new(msg).size(11.0).color(col)).extend());
            }
        }
    });
}

fn ensure_side_texture(
    ctx: &egui::Context,
    cache: &mut ImageDiffTextureCache,
    diff_gen: u64,
    scope: BinaryPreviewScope,
    is_new_side: bool,
    img: &DecodedImageData,
) -> egui::TextureHandle {
    let slot = u8::from(is_new_side);
    cache.get_or_insert((diff_gen, scope, slot, 0), || {
        let name = format!("cg_bin_{diff_gen}_{scope:?}_{is_new_side}");
        ctx.load_texture(
            name,
            (*img.color_image).clone(),
            egui::TextureOptions::LINEAR,
        )
    })
}

fn fit_canvas_rect(ui: &mut egui::Ui, max_dim: Vec2) -> Rect {
    let avail_w = ui.available_width().max(60.0);
    let avail_h = (ui.available_height() - 8.0).clamp(90.0, 420.0);
    let scale = (avail_w / max_dim.x.max(1.0))
        .min(avail_h / max_dim.y.max(1.0))
        .min(1.0);
    let draw_sz = Vec2::new(
        (max_dim.x * scale).max(40.0),
        (max_dim.y * scale).max(40.0),
    );
    let (rect, _) = ui.allocate_exact_size(draw_sz, Sense::hover());
    rect
}

#[allow(clippy::too_many_arguments)]
fn render_image_diff_swipe(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    preview: &BinaryPairPreview,
    state: &mut ImageDiffUiState,
    cache: &mut ImageDiffTextureCache,
    diff_gen: u64,
    scope: BinaryPreviewScope,
    palette: &ThemePalette,
    tr: &'static I18n,
) {
    let (Some(old_img), Some(new_img)) = (&preview.old.image, &preview.new.image) else {
        render_missing_side_notice(ui, palette, tr);
        return;
    };
    let old_tex = ensure_side_texture(ctx, cache, diff_gen, scope, false, old_img);
    let new_tex = ensure_side_texture(ctx, cache, diff_gen, scope, true, new_img);
    let max_dim = Vec2::new(
        (old_img.color_image.width().max(new_img.color_image.width())) as f32,
        (old_img.color_image.height().max(new_img.color_image.height())) as f32,
    );
    let rect = fit_canvas_rect(ui, max_dim);
    paint_alpha_checkerboard(ui, rect, palette);

    let split_x = rect.left() + rect.width() * state.swipe_pos.clamp(0.0, 1.0);
    let left_clip = Rect::from_min_max(rect.min, Pos2::new(split_x, rect.max.y)).intersect(ui.clip_rect());
    let right_clip = Rect::from_min_max(Pos2::new(split_x, rect.min.y), rect.max).intersect(ui.clip_rect());
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

    if left_clip.width() > 0.5 && left_clip.height() > 0.5 {
        ui.painter_at(left_clip).image(old_tex.id(), rect, uv, Color32::WHITE);
    }
    if right_clip.width() > 0.5 && right_clip.height() > 0.5 {
        ui.painter_at(right_clip).image(new_tex.id(), rect, uv, Color32::WHITE);
    }

    let handle_rect = Rect::from_center_size(
        Pos2::new(split_x, rect.center().y),
        Vec2::new(12.0, rect.height()),
    );
    let resp = ui.interact(
        handle_rect,
        ui.id().with(("img_swipe_split", diff_gen, scope)),
        Sense::click_and_drag(),
    );
    if resp.hovered() || resp.dragged() {
        ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    if resp.dragged()
        && rect.width() > 1.0
        && let Some(pos) = resp.interact_pointer_pos()
    {
        state.swipe_pos = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
    }

    let accent = to_color32(palette.accent);
    ui.painter().line_segment(
        [Pos2::new(split_x, rect.top()), Pos2::new(split_x, rect.bottom())],
        Stroke::new(2.0, accent),
    );
    ui.painter().rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(1.0, panel_border_color(palette)),
        StrokeKind::Inside,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_image_diff_onion(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    preview: &BinaryPairPreview,
    state: &ImageDiffUiState,
    cache: &mut ImageDiffTextureCache,
    diff_gen: u64,
    scope: BinaryPreviewScope,
    palette: &ThemePalette,
    tr: &'static I18n,
) {
    let (Some(old_img), Some(new_img)) = (&preview.old.image, &preview.new.image) else {
        render_missing_side_notice(ui, palette, tr);
        return;
    };
    let old_tex = ensure_side_texture(ctx, cache, diff_gen, scope, false, old_img);
    let new_tex = ensure_side_texture(ctx, cache, diff_gen, scope, true, new_img);
    let max_dim = Vec2::new(
        (old_img.color_image.width().max(new_img.color_image.width())) as f32,
        (old_img.color_image.height().max(new_img.color_image.height())) as f32,
    );
    let rect = fit_canvas_rect(ui, max_dim);
    paint_alpha_checkerboard(ui, rect, palette);

    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    let safe_clip = rect.intersect(ui.clip_rect());
    if safe_clip.width() > 0.5 && safe_clip.height() > 0.5 {
        let painter = ui.painter_at(safe_clip);
        painter.image(old_tex.id(), rect, uv, Color32::WHITE);
        let tint = Color32::WHITE.gamma_multiply(state.onion_alpha.clamp(0.0, 1.0));
        painter.image(new_tex.id(), rect, uv, tint);
    }
    ui.painter().rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(1.0, panel_border_color(palette)),
        StrokeKind::Inside,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_image_diff_pixel(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    preview: &BinaryPairPreview,
    state: &ImageDiffUiState,
    cache: &mut ImageDiffTextureCache,
    diff_gen: u64,
    scope: BinaryPreviewScope,
    palette: &ThemePalette,
    tr: &'static I18n,
) -> Option<(usize, usize)> {
    let (Some(old_img), Some(new_img)) = (&preview.old.image, &preview.new.image) else {
        render_missing_side_notice(ui, palette, tr);
        return None;
    };
    let (tex, changed_pixels, total_pixels) = cache.get_or_insert_pixel_diff(
        (diff_gen, scope, 2, state.pixel_tolerance),
        || {
            let summary = compute_pixel_diff(old_img, new_img, state.pixel_tolerance, palette);
            let name = format!(
                "cg_pxdiff_{diff_gen}_{scope:?}_{}",
                state.pixel_tolerance
            );
            let tex = ctx.load_texture(
                name,
                (*summary.diff_image).clone(),
                egui::TextureOptions::NEAREST,
            );
            (tex, summary.changed_pixels, summary.total_pixels)
        },
    );
    let rect = fit_canvas_rect(ui, tex.size_vec2());
    paint_alpha_checkerboard(ui, rect, palette);
    let safe_clip = rect.intersect(ui.clip_rect());
    if safe_clip.width() > 0.5 && safe_clip.height() > 0.5 {
        ui.painter_at(safe_clip).image(
            tex.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    ui.painter().rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(1.0, panel_border_color(palette)),
        StrokeKind::Inside,
    );
    Some((changed_pixels, total_pixels))
}

fn render_missing_side_notice(ui: &mut egui::Ui, palette: &ThemePalette, tr: &'static I18n) {
    egui::Frame::NONE
        .fill(to_color32(palette.bg_secondary))
        .stroke(Stroke::new(1.0, panel_border_color(palette)))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.label(
                RichText::new(tr.img_diff_missing_side)
                    .size(12.0)
                    .color(to_color32(palette.text_muted)),
            );
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_img(w: usize, h: usize, fill: impl Fn(usize, usize) -> [u8; 4]) -> DecodedImageData {
        let mut rgba = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&fill(x, y));
            }
        }
        DecodedImageData {
            width: w,
            height: h,
            color_image: Arc::new(egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba)),
        }
    }

    #[test]
    fn pixel_diff_exact_and_tolerance_and_mismatch() {
        let palette = ThemePalette::dark();
        let base = make_img(8, 8, |_, _| [20, 30, 40, 255]);
        let same = compute_pixel_diff(&base, &base, 0, &palette);
        assert_eq!(same.changed_pixels, 0);
        assert_eq!(same.total_pixels, 64);

        let modified = make_img(8, 8, |x, y| {
            if (x == 1 && y == 1) || (x == 6 && y == 6) {
                [28, 30, 40, 255]
            } else {
                [20, 30, 40, 255]
            }
        });
        let exact = compute_pixel_diff(&base, &modified, 0, &palette);
        assert_eq!(exact.changed_pixels, 2);

        let tolerated = compute_pixel_diff(&base, &modified, 8, &palette);
        assert_eq!(tolerated.changed_pixels, 0);

        let larger = make_img(12, 10, |_, _| [20, 30, 40, 255]);
        let mismatched = compute_pixel_diff(&base, &larger, 0, &palette);
        assert_eq!(mismatched.total_pixels, 120);
        assert_eq!(mismatched.changed_pixels, 120 - 64);
    }

    #[test]
    fn texture_cache_enforces_lru_bound_and_scope_retention() {
        let ctx = egui::Context::default();
        let mut cache = ImageDiffTextureCache::default();
        for i in 0..30u64 {
            let scope = if i % 2 == 0 {
                BinaryPreviewScope::CommitDiff
            } else {
                BinaryPreviewScope::WorkingTree
            };
            let _ = cache.get_or_insert((i, scope, 0, 0), || {
                ctx.load_texture(
                    format!("t_{i}"),
                    egui::ColorImage::new([2, 2], Color32::TRANSPARENT),
                    egui::TextureOptions::NEAREST,
                )
            });
        }
        assert_eq!(cache.len(), ImageDiffTextureCache::MAX_TEXTURES);
        cache.evict_scope(BinaryPreviewScope::WorkingTree);
        assert!(cache.len() <= ImageDiffTextureCache::MAX_TEXTURES);
        for ((_, is_commit, _), _) in cache.iter_base_handles() {
            assert!(is_commit);
        }
    }

    #[test]
    fn svg_rasterization_and_four_mode_headless_render() {
        let old_svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><rect width="24" height="24" fill="black"/></svg>"#;
        let new_svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><rect width="24" height="24" fill="black"/><circle cx="12" cy="12" r="5" fill="white"/></svg>"#;
        let old_fc = cg_git::FileContent::from_bytes(old_svg.to_vec(), true);
        let new_fc = cg_git::FileContent::from_bytes(new_svg.to_vec(), true);
        assert!(!old_fc.is_binary);

        let meta = crate::state::caches::DiffPairMeta::from_contents_for_path(
            "icons/logo.svg",
            &old_fc,
            &new_fc,
        );
        let preview = meta.binary_preview.expect("svg binary_preview populated");
        let old_img = preview.old.image.as_ref().expect("old svg rasterized");
        let new_img = preview.new.image.as_ref().expect("new svg rasterized");
        assert_eq!((old_img.width, old_img.height), (24, 24));
        assert_eq!((new_img.width, new_img.height), (24, 24));

        let palette = ThemePalette::dark();
        let diff = compute_pixel_diff(old_img, new_img, 0, &palette);
        assert!(diff.changed_pixels > 0);

        let ctx = egui::Context::default();
        let mut cache = ImageDiffTextureCache::default();
        for mode in [
            ImageDiffMode::SideBySide,
            ImageDiffMode::Swipe,
            ImageDiffMode::OnionSkin,
            ImageDiffMode::PixelDiff,
        ] {
            let state_id = egui::Id::new(("img_diff_ui_state", 77u64, BinaryPreviewScope::WorkingTree));
            ctx.data_mut(|d| {
                d.insert_temp(
                    state_id,
                    ImageDiffUiState {
                        mode,
                        ..Default::default()
                    },
                );
            });
            let out = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_interactive_image_diff(
                        ui,
                        &preview,
                        &mut cache,
                        77,
                        BinaryPreviewScope::WorkingTree,
                        &palette,
                        &cg_core::I18N_EN,
                    );
                });
            });
            assert!(!out.shapes.is_empty());
        }
    }

    #[test]
    fn pixel_diff_cache_hit_avoids_recompute_and_evicts_stats() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let ctx = egui::Context::default();
        let mut cache = ImageDiffTextureCache::default();
        let counter = AtomicUsize::new(0);

        for _ in 0..5 {
            let (_, changed, total) = cache.get_or_insert_pixel_diff(
                (1, BinaryPreviewScope::WorkingTree, 2, 0),
                || {
                    counter.fetch_add(1, Ordering::SeqCst);
                    let tex = ctx.load_texture(
                        "px_0",
                        egui::ColorImage::new([4, 4], Color32::TRANSPARENT),
                        egui::TextureOptions::NEAREST,
                    );
                    (tex, 5, 16)
                },
            );
            assert_eq!((changed, total), (5, 16));
        }
        assert_eq!(counter.load(Ordering::SeqCst), 1);

        let (_, changed_tol, total_tol) = cache.get_or_insert_pixel_diff(
            (1, BinaryPreviewScope::WorkingTree, 2, 8),
            || {
                counter.fetch_add(1, Ordering::SeqCst);
                let tex = ctx.load_texture(
                    "px_8",
                    egui::ColorImage::new([4, 4], Color32::TRANSPARENT),
                    egui::TextureOptions::NEAREST,
                );
                (tex, 1, 16)
            },
        );
        assert_eq!((changed_tol, total_tol), (1, 16));
        assert_eq!(counter.load(Ordering::SeqCst), 2);

        cache.evict_scope(BinaryPreviewScope::WorkingTree);
        assert!(cache.pixel_stats.is_empty());
    }
}
