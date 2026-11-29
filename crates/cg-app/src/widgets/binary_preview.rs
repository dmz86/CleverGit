use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;

use cg_core::{I18n, ThemePalette};
use cg_git::FileContent;
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, RichText, Stroke, StrokeKind, Vec2};

use crate::theme::palette::panel_border_color;
use crate::theme::to_color32;
use crate::widgets::{apply_accessible_button, paint_focus_ring};

const MAX_IMAGE_PIXELS: u64 = 16_000_000;
const MAX_IMAGE_DIM: u32 = 1024;
const MAX_HEX_BYTES: usize = 64 * 16;

#[derive(Clone)]
pub(crate) struct DecodedImageData {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) color_image: Arc<egui::ColorImage>,
}

impl std::fmt::Debug for DecodedImageData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DecodedImageData")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish()
    }
}

impl PartialEq for DecodedImageData {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width
            && self.height == other.height
            && (Arc::ptr_eq(&self.color_image, &other.color_image)
                || self.color_image.as_raw() == other.color_image.as_raw())
    }
}

impl Eq for DecodedImageData {}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum BinaryFormatKind {
    PngImage,
    JpegImage,
    GifImage,
    WebpImage,
    BmpImage,
    IcoIcon,
    SvgVector,
    ElfBinary,
    PeExecutable,
    MachOBinary,
    PdfDocument,
    ZipArchive,
    GzipArchive,
    WebAssembly,
    SqliteDatabase,
    FontAsset,
    #[default]
    GenericBinary,
}

impl BinaryFormatKind {
    pub(crate) fn label(self, tr: &'static I18n) -> &'static str {
        match self {
            Self::PngImage => tr.bin_fmt_png,
            Self::JpegImage => tr.bin_fmt_jpeg,
            Self::GifImage => tr.bin_fmt_gif,
            Self::WebpImage => tr.bin_fmt_webp,
            Self::BmpImage => tr.bin_fmt_bmp,
            Self::IcoIcon => tr.bin_fmt_ico,
            Self::SvgVector => tr.bin_fmt_svg,
            Self::ElfBinary => tr.bin_fmt_elf,
            Self::PeExecutable => tr.bin_fmt_pe,
            Self::MachOBinary => tr.bin_fmt_macho,
            Self::PdfDocument => tr.bin_fmt_pdf,
            Self::ZipArchive => tr.bin_fmt_zip,
            Self::GzipArchive => tr.bin_fmt_gzip,
            Self::WebAssembly => tr.bin_fmt_wasm,
            Self::SqliteDatabase => tr.bin_fmt_sqlite,
            Self::FontAsset => tr.bin_fmt_font,
            Self::GenericBinary => tr.bin_fmt_generic,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct BinarySidePreview {
    pub(crate) exists: bool,
    pub(crate) byte_len: usize,
    pub(crate) is_truncated: bool,
    pub(crate) format_kind: BinaryFormatKind,
    pub(crate) image: Option<DecodedImageData>,
    pub(crate) hex_lines: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct BinaryPairPreview {
    pub(crate) path: String,
    pub(crate) old: BinarySidePreview,
    pub(crate) new: BinarySidePreview,
}

pub(crate) fn build_binary_pair_preview(
    path: &str,
    old_fc: Option<&FileContent>,
    new_fc: Option<&FileContent>,
) -> BinaryPairPreview {
    BinaryPairPreview {
        path: path.to_string(),
        old: build_side_preview(path, old_fc),
        new: build_side_preview(path, new_fc),
    }
}

fn build_side_preview(path: &str, fc_opt: Option<&FileContent>) -> BinarySidePreview {
    let Some(fc) = fc_opt else {
        return BinarySidePreview::default();
    };
    if !fc.exists && fc.raw_bytes.is_empty() && fc.byte_len == 0 {
        return BinarySidePreview::default();
    }
    let bytes = &fc.raw_bytes;
    let (format_kind, is_raster_image) = detect_binary_format_kind(path, bytes);
    let image = if is_raster_image && !bytes.is_empty() {
        decode_raster_image_capped(bytes)
    } else {
        None
    };
    let hex_lines = format_hex_dump_lines(bytes);
    BinarySidePreview {
        exists: fc.exists || !bytes.is_empty() || fc.byte_len > 0,
        byte_len: fc.byte_len,
        is_truncated: fc.is_truncated,
        format_kind,
        image,
        hex_lines,
    }
}

pub(crate) fn detect_binary_format_kind(path: &str, bytes: &[u8]) -> (BinaryFormatKind, bool) {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return (BinaryFormatKind::PngImage, true);
    }
    if bytes.starts_with(b"\xFF\xD8\xFF") {
        return (BinaryFormatKind::JpegImage, true);
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return (BinaryFormatKind::GifImage, true);
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return (BinaryFormatKind::WebpImage, true);
    }
    if bytes.starts_with(b"BM") && bytes.len() >= 14 {
        return (BinaryFormatKind::BmpImage, true);
    }
    if bytes.starts_with(b"\x00\x00\x01\x00") {
        return (BinaryFormatKind::IcoIcon, true);
    }
    if bytes.starts_with(b"\x7fELF") {
        return (BinaryFormatKind::ElfBinary, false);
    }
    if bytes.starts_with(b"MZ") {
        return (BinaryFormatKind::PeExecutable, false);
    }
    if bytes.starts_with(b"\xFE\xED\xFA\xCE")
        || bytes.starts_with(b"\xFE\xED\xFA\xCF")
        || bytes.starts_with(b"\xCE\xFA\xED\xFE")
        || bytes.starts_with(b"\xCF\xFA\xED\xFE")
        || bytes.starts_with(b"\xCA\xFE\xBA\xBE")
    {
        return (BinaryFormatKind::MachOBinary, false);
    }
    if bytes.starts_with(b"%PDF-") {
        return (BinaryFormatKind::PdfDocument, false);
    }
    if bytes.starts_with(b"PK\x03\x04") {
        return (BinaryFormatKind::ZipArchive, false);
    }
    if bytes.starts_with(b"\x1F\x8B") {
        return (BinaryFormatKind::GzipArchive, false);
    }
    if bytes.starts_with(b"\x00asm") {
        return (BinaryFormatKind::WebAssembly, false);
    }
    if bytes.starts_with(b"SQLite format 3\0") {
        return (BinaryFormatKind::SqliteDatabase, false);
    }
    let ext = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase());
    let kind = match ext.as_deref() {
        Some("png") => BinaryFormatKind::PngImage,
        Some("jpg" | "jpeg") => BinaryFormatKind::JpegImage,
        Some("gif") => BinaryFormatKind::GifImage,
        Some("webp") => BinaryFormatKind::WebpImage,
        Some("bmp") => BinaryFormatKind::BmpImage,
        Some("ico") => BinaryFormatKind::IcoIcon,
        Some("svg") => BinaryFormatKind::SvgVector,
        Some("wasm") => BinaryFormatKind::WebAssembly,
        Some("pdf") => BinaryFormatKind::PdfDocument,
        Some("ttf" | "otf" | "woff" | "woff2") => BinaryFormatKind::FontAsset,
        _ => BinaryFormatKind::GenericBinary,
    };
    (kind, false)
}

#[cfg(test)]
pub(crate) fn detect_binary_format(
    path: &str,
    bytes: &[u8],
    tr: &'static I18n,
) -> (&'static str, bool) {
    let (kind, is_img) = detect_binary_format_kind(path, bytes);
    (kind.label(tr), is_img)
}

fn decode_raster_image_capped(bytes: &[u8]) -> Option<DecodedImageData> {
    if let Ok(reader) = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()
        && let Ok((w, h)) = reader.into_dimensions()
        && u64::from(w) * u64::from(h) > MAX_IMAGE_PIXELS
    {
        return None;
    }
    let decoded = image::load_from_memory(bytes).ok()?;
    let orig_w = decoded.width();
    let orig_h = decoded.height();
    if u64::from(orig_w) * u64::from(orig_h) > MAX_IMAGE_PIXELS {
        return None;
    }
    let resized = if orig_w > MAX_IMAGE_DIM || orig_h > MAX_IMAGE_DIM {
        decoded.resize(
            MAX_IMAGE_DIM,
            MAX_IMAGE_DIM,
            image::imageops::FilterType::Triangle,
        )
    } else {
        decoded
    };
    let rgba = resized.to_rgba8();
    let width = rgba.width() as usize;
    let height = rgba.height() as usize;
    let color_image = Arc::new(egui::ColorImage::from_rgba_unmultiplied(
        [width, height],
        rgba.as_raw(),
    ));
    Some(DecodedImageData {
        width: orig_w as usize,
        height: orig_h as usize,
        color_image,
    })
}

pub(crate) fn format_hex_dump_lines(bytes: &[u8]) -> Vec<String> {
    use std::fmt::Write;
    let slice = &bytes[..bytes.len().min(MAX_HEX_BYTES)];
    let mut lines = Vec::with_capacity(slice.len().div_ceil(16));
    for (row_idx, chunk) in slice.chunks(16).enumerate() {
        let offset = row_idx * 16;
        let mut hex_left = String::with_capacity(24);
        let mut hex_right = String::with_capacity(24);
        let mut ascii = String::with_capacity(16);
        for i in 0..16 {
            let target = if i < 8 { &mut hex_left } else { &mut hex_right };
            if i != 0 && i != 8 {
                target.push(' ');
            }
            if let Some(&b) = chunk.get(i) {
                let _ = write!(target, "{b:02X}");
                let ch = if (0x20..=0x7E).contains(&b) {
                    b as char
                } else {
                    '.'
                };
                ascii.push(ch);
            } else {
                target.push_str("  ");
                ascii.push(' ');
            }
        }
        lines.push(format!("{offset:08X}  {hex_left}  {hex_right}  |{ascii}|"));
    }
    lines
}

/// Render side-by-side binary/image preview with alpha checkerboard, byte delta, and `[Image | Hex]` tabs.
#[allow(dead_code)]
pub(crate) fn render_binary_pair_preview(
    ui: &mut egui::Ui,
    preview: &BinaryPairPreview,
    texture_cache: &mut HashMap<(u64, bool, bool), egui::TextureHandle>,
    diff_gen: u64,
    palette: &ThemePalette,
    tr: &'static I18n,
) {
    render_binary_pair_preview_scoped(
        ui,
        preview,
        texture_cache,
        diff_gen,
        false,
        palette,
        tr,
    );
}

#[allow(dead_code)]
pub(crate) fn render_binary_pair_preview_scoped(
    ui: &mut egui::Ui,
    preview: &BinaryPairPreview,
    texture_cache: &mut HashMap<(u64, bool, bool), egui::TextureHandle>,
    diff_gen: u64,
    is_commit_diff: bool,
    palette: &ThemePalette,
    tr: &'static I18n,
) {
    let has_any_image = preview.old.image.is_some() || preview.new.image.is_some();
    let tab_id = ui.make_persistent_id(("binary_preview_hex_tab", is_commit_diff));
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

    ui.horizontal(|ui| {
        ui.label(RichText::new(tr.diff_binary_title).strong().size(12.0));
        ui.label(
            RichText::new(format!(
                "{}: {} B -> {} B ({delta_str})",
                tr.diff_binary_sizes, preview.old.byte_len, preview.new.byte_len
            ))
            .monospace()
            .size(11.0)
            .color(delta_col),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let hex_resp = ui.selectable_label(show_hex, tr.binary_hex_tab);
            apply_accessible_button(&hex_resp, tr.binary_hex_tab, Some(show_hex), true);
            if hex_resp.has_focus() {
                paint_focus_ring(ui, hex_resp.rect, CornerRadius::same(4), palette);
            }
            if hex_resp.clicked() {
                show_hex = true;
            }
            let img_resp = ui
                .add_enabled_ui(has_any_image, |ui| {
                    ui.selectable_label(!show_hex && has_any_image, tr.binary_image_tab)
                })
                .inner;
            apply_accessible_button(
                &img_resp,
                tr.binary_image_tab,
                Some(!show_hex && has_any_image),
                has_any_image,
            );
            if has_any_image && img_resp.has_focus() {
                paint_focus_ring(ui, img_resp.rect, CornerRadius::same(4), palette);
            }
            if img_resp.clicked() {
                show_hex = false;
            }
        });
    });
    ui.data_mut(|d| d.insert_temp(tab_id, show_hex));
    ui.add_space(4.0);

    let avail_w = ui.available_width();
    let avail_h = ui.available_height().max(120.0);
    let col_w = ((avail_w - 8.0) * 0.5).max(120.0);
    let ctx = ui.ctx().clone();

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        render_binary_side_card(
            ui,
            &ctx,
            tr.bin_old_base,
            &preview.old,
            false,
            show_hex,
            col_w,
            avail_h,
            texture_cache,
            diff_gen,
            is_commit_diff,
            palette,
            tr,
        );
        render_binary_side_card(
            ui,
            &ctx,
            tr.bin_new_target,
            &preview.new,
            true,
            show_hex,
            col_w,
            avail_h,
            texture_cache,
            diff_gen,
            is_commit_diff,
            palette,
            tr,
        );
    });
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
    texture_cache: &mut HashMap<(u64, bool, bool), egui::TextureHandle>,
    diff_gen: u64,
    is_commit_diff: bool,
    palette: &ThemePalette,
    tr: &'static I18n,
) {
    let border_col = panel_border_color(palette);
    egui::Frame::NONE
        .fill(to_color32(palette.bg_secondary))
        .stroke(Stroke::new(1.0, border_col))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_min_width((card_w - 18.0).max(100.0));
            ui.set_max_width((card_w - 18.0).max(100.0));
            ui.set_min_height((card_h - 18.0).max(80.0));

            ui.horizontal(|ui| {
                ui.label(RichText::new(title).strong().size(11.5));
                if side.exists {
                    let fmt_lbl = side.format_kind.label(tr);
                    let meta = if let Some(img) = &side.image {
                        format!("{fmt_lbl} ({}x{}, {} B)", img.width, img.height, side.byte_len)
                    } else {
                        format!("{fmt_lbl} ({} B)", side.byte_len)
                    };
                    ui.label(
                        RichText::new(meta)
                            .monospace()
                            .size(10.5)
                            .color(to_color32(palette.text_muted)),
                    );
                }
            });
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
                let key = (diff_gen, is_commit_diff, is_new_side);
                let tex = texture_cache
                    .entry(key)
                    .or_insert_with(|| {
                        let name = format!("cg_bin_{diff_gen}_{is_commit_diff}_{is_new_side}");
                        ctx.load_texture(
                            name,
                            (*img.color_image).clone(),
                            egui::TextureOptions::LINEAR,
                        )
                    })
                    .clone();
                let max_w = ui.available_width().max(40.0);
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
                    .id_salt(("bin_hex_scroll", is_new_side, diff_gen, is_commit_diff))
                    .max_height(scroll_h)
                    .auto_shrink([false, false])
                    .show_rows(ui, 16.0, side.hex_lines.len(), |ui, row_range| {
                        for idx in row_range {
                            ui.label(
                                RichText::new(&side.hex_lines[idx])
                                    .monospace()
                                    .size(10.5)
                                    .color(to_color32(palette.text_primary)),
                            );
                        }
                    });
            }
        });
}

fn paint_alpha_checkerboard(ui: &egui::Ui, rect: Rect, palette: &ThemePalette) {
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
