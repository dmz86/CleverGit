use std::io::Cursor;
use std::sync::Arc;

use cg_core::I18n;
use cg_git::FileContent;
use eframe::egui;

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
    } else if format_kind == BinaryFormatKind::SvgVector && !bytes.is_empty() {
        decode_svg_image_capped(bytes)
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

pub(crate) fn is_svg_path(path: &str) -> bool {
    path.rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("svg"))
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

fn decode_svg_image_capped(bytes: &[u8]) -> Option<DecodedImageData> {
    let initial = egui_extras::image::load_svg_bytes_with_size(
        bytes,
        Some(egui::SizeHint::Scale(1.0.into())),
    )
    .ok()?;
    let orig_w = initial.width() as u32;
    let orig_h = initial.height() as u32;
    if orig_w == 0 || orig_h == 0 || u64::from(orig_w) * u64::from(orig_h) > MAX_IMAGE_PIXELS {
        return None;
    }
    let final_img = if orig_w > MAX_IMAGE_DIM || orig_h > MAX_IMAGE_DIM {
        let scale = (MAX_IMAGE_DIM as f32 / orig_w as f32).min(MAX_IMAGE_DIM as f32 / orig_h as f32);
        let tw = ((orig_w as f32 * scale).round() as u32).max(1);
        let th = ((orig_h as f32 * scale).round() as u32).max(1);
        egui_extras::image::load_svg_bytes_with_size(bytes, Some(egui::SizeHint::Size(tw, th)))
            .ok()
            .unwrap_or(initial)
    } else {
        initial
    };
    Some(DecodedImageData {
        width: orig_w as usize,
        height: orig_h as usize,
        color_image: Arc::new(final_img),
    })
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
