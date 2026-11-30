use cg_core::ThemePalette;
use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Pos2, RichText, Sense, Stroke, TextFormat,
    Vec2, text::LayoutJob,
};

use crate::theme::palette::panel_border_color;
use crate::theme::to_color32;

#[derive(Clone, Copy, Default)]
struct InlineStyle {
    bold: bool,
    italic: bool,
    strike: bool,
}

/// Render Markdown inside a themed card frame for PR descriptions and rich notes.
pub(crate) fn render_markdown_card(
    ui: &mut egui::Ui,
    markdown: &str,
    base_size: f32,
    palette: &ThemePalette,
) {
    egui::Frame::NONE
        .fill(to_color32(palette.bg_secondary))
        .stroke(Stroke::new(1.0, panel_border_color(palette)))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            render_markdown(ui, markdown, base_size, palette);
        });
}

/// Render Markdown (headings, lists, blockquotes, fenced code blocks, bold/italic/code/links)
/// styled natively with CleverGit's active `ThemePalette`.
pub(crate) fn render_markdown(
    ui: &mut egui::Ui,
    markdown: &str,
    base_size: f32,
    palette: &ThemePalette,
) {
    let normalized = markdown.replace("\r\n", "\n");
    let mut in_code_block = false;
    let mut code_lang = String::new();
    let mut code_buf = String::new();

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        for raw_line in normalized.lines() {
            let trimmed = raw_line.trim();
            if let Some(fence) = trimmed
                .strip_prefix("```")
                .or_else(|| trimmed.strip_prefix("~~~"))
            {
                if in_code_block {
                    render_code_block(ui, &code_lang, &code_buf, base_size, palette);
                    code_lang.clear();
                    code_buf.clear();
                    in_code_block = false;
                } else {
                    code_lang = fence.trim().to_string();
                    code_buf.clear();
                    in_code_block = true;
                }
                continue;
            }
            if in_code_block {
                if !code_buf.is_empty() {
                    code_buf.push('\n');
                }
                code_buf.push_str(raw_line);
                continue;
            }

            if trimmed.is_empty() {
                ui.add_space(4.0);
                continue;
            }
            if is_horizontal_rule(trimmed) {
                ui.separator();
                continue;
            }
            if let Some((level, heading_text)) = parse_heading(trimmed) {
                render_heading(ui, level, heading_text, base_size, palette);
                continue;
            }
            if let Some(quote_text) = trimmed
                .strip_prefix("> ")
                .or_else(|| trimmed.strip_prefix('>'))
            {
                render_blockquote(ui, quote_text.trim(), base_size, palette);
                continue;
            }
            if let Some((indent, item_text)) = parse_bullet_item(raw_line) {
                render_bullet_item(ui, indent, item_text, base_size, palette);
                continue;
            }
            if let Some((indent, num_label, item_text)) = parse_ordered_item(raw_line) {
                render_ordered_item(ui, indent, num_label, item_text, base_size, palette);
                continue;
            }
            render_inline_markdown_label(ui, trimmed, base_size, palette);
        }

        if in_code_block && !code_buf.is_empty() {
            render_code_block(ui, &code_lang, &code_buf, base_size, palette);
        }
    });
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    let chars: Vec<char> = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    chars.len() >= 3
        && matches!(chars[0], '-' | '*' | '_')
        && chars.iter().all(|&c| c == chars[0])
}

fn parse_heading(trimmed: &str) -> Option<(usize, &str)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &trimmed[hashes..];
        if rest.starts_with(' ') || rest.starts_with('\t') {
            return Some((hashes, rest.trim()));
        }
    }
    None
}

fn parse_bullet_item(raw_line: &str) -> Option<(f32, &str)> {
    let leading_spaces = raw_line.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
    let rest = &raw_line[leading_spaces..];
    for prefix in ["- ", "* ", "+ "] {
        if let Some(item) = rest.strip_prefix(prefix) {
            let indent = ((leading_spaces / 2) as f32 * 14.0).min(42.0);
            return Some((indent, item.trim()));
        }
    }
    None
}

fn parse_ordered_item(raw_line: &str) -> Option<(f32, &str, &str)> {
    let leading_spaces = raw_line.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
    let rest = &raw_line[leading_spaces..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits > 4 {
        return None;
    }
    let after_digits = &rest[digits..];
    let item = after_digits
        .strip_prefix(". ")
        .or_else(|| after_digits.strip_prefix(") "))?;
    let indent = ((leading_spaces / 2) as f32 * 14.0).min(42.0);
    Some((indent, &rest[..=digits], item.trim()))
}

fn render_heading(
    ui: &mut egui::Ui,
    level: usize,
    text: &str,
    base_size: f32,
    palette: &ThemePalette,
) {
    ui.add_space(if level <= 2 { 5.0 } else { 3.0 });
    let size = match level {
        1 => base_size + 4.0,
        2 => base_size + 2.5,
        3 => base_size + 1.5,
        _ => base_size + 0.5,
    };
    let color = if level <= 2 {
        to_color32(palette.accent)
    } else if palette.dark_mode {
        Color32::WHITE
    } else {
        Color32::BLACK
    };
    let mut job = LayoutJob::default();
    append_inline_spans(
        &mut job,
        text,
        size,
        palette,
        InlineStyle {
            bold: true,
            ..Default::default()
        },
        Some(color),
    );
    ui.add(egui::Label::new(job).wrap());
    if level <= 2 {
        ui.separator();
    }
}

fn render_blockquote(ui: &mut egui::Ui, text: &str, base_size: f32, palette: &ThemePalette) {
    let accent = to_color32(palette.accent);
    let bg = to_color32(palette.bg_secondary);
    let resp = egui::Frame::NONE
        .fill(bg)
        .corner_radius(CornerRadius::same(3))
        .inner_margin(egui::Margin {
            left: 12,
            right: 8,
            top: 4,
            bottom: 4,
        })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            render_inline_markdown_label(ui, text, base_size, palette);
        });
    let r = resp.response.rect;
    ui.painter().rect_filled(
        egui::Rect::from_min_size(r.min, Vec2::new(3.0, r.height())),
        CornerRadius::same(1),
        accent,
    );
}

fn render_bullet_item(
    ui: &mut egui::Ui,
    indent: f32,
    text: &str,
    base_size: f32,
    palette: &ThemePalette,
) {
    ui.horizontal_top(|ui| {
        if indent > 0.0 {
            ui.add_space(indent);
        }
        let (dot_rect, _) = ui.allocate_exact_size(Vec2::new(12.0, base_size + 3.0), Sense::hover());
        ui.painter().circle_filled(
            Pos2::new(dot_rect.center().x, dot_rect.top() + base_size * 0.62),
            2.4,
            to_color32(palette.accent),
        );
        ui.vertical(|ui| {
            render_inline_markdown_label(ui, text, base_size, palette);
        });
    });
}

fn render_ordered_item(
    ui: &mut egui::Ui,
    indent: f32,
    num_label: &str,
    text: &str,
    base_size: f32,
    palette: &ThemePalette,
) {
    ui.horizontal_top(|ui| {
        if indent > 0.0 {
            ui.add_space(indent);
        }
        ui.label(
            RichText::new(num_label)
                .strong()
                .size(base_size)
                .color(to_color32(palette.accent)),
        );
        ui.vertical(|ui| {
            render_inline_markdown_label(ui, text, base_size, palette);
        });
    });
}

fn render_code_block(
    ui: &mut egui::Ui,
    lang: &str,
    code: &str,
    base_size: f32,
    palette: &ThemePalette,
) {
    egui::Frame::NONE
        .fill(to_color32(palette.bg_code))
        .stroke(Stroke::new(1.0, panel_border_color(palette)))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            if !lang.is_empty() {
                ui.label(
                    RichText::new(lang)
                        .monospace()
                        .size((base_size - 2.0).max(9.5))
                        .color(to_color32(palette.text_muted)),
                );
                ui.add_space(2.0);
            }
            ui.add(
                egui::Label::new(
                    RichText::new(code)
                        .monospace()
                        .size((base_size - 0.5).max(10.5))
                        .color(to_color32(palette.text_primary)),
                )
                .wrap(),
            );
        });
}

fn render_inline_markdown_label(
    ui: &mut egui::Ui,
    text: &str,
    base_size: f32,
    palette: &ThemePalette,
) {
    let job = build_inline_markdown_job(text, base_size, palette);
    ui.add(egui::Label::new(job).wrap());
}

pub(crate) fn build_inline_markdown_job(
    text: &str,
    base_size: f32,
    palette: &ThemePalette,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    append_inline_spans(&mut job, text, base_size, palette, InlineStyle::default(), None);
    job
}

fn make_text_format(
    base_size: f32,
    palette: &ThemePalette,
    style: InlineStyle,
    color_override: Option<Color32>,
) -> TextFormat {
    let color = color_override.unwrap_or_else(|| {
        if style.bold {
            if palette.dark_mode {
                Color32::WHITE
            } else {
                Color32::BLACK
            }
        } else {
            to_color32(palette.text_primary)
        }
    });
    let size = if style.bold { base_size + 0.4 } else { base_size };
    TextFormat {
        font_id: FontId::new(size, FontFamily::Proportional),
        color,
        italics: style.italic,
        strikethrough: if style.strike {
            Stroke::new(1.0, to_color32(palette.text_muted))
        } else {
            Stroke::NONE
        },
        ..Default::default()
    }
}

fn try_append_emphasis(
    job: &mut LayoutJob,
    text: &str,
    i: usize,
    base_size: f32,
    palette: &ThemePalette,
    style: InlineStyle,
    color_override: Option<Color32>,
) -> Option<usize> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    if text[i..].starts_with("***")
        && let Some(rel_end) = text[i + 3..].find("***")
        && rel_end > 0
    {
        let next = InlineStyle { bold: true, italic: true, strike: style.strike };
        append_inline_spans(job, &text[i + 3..i + 3 + rel_end], base_size, palette, next, color_override);
        return Some(i + 3 + rel_end + 3);
    }
    if (text[i..].starts_with("**") || text[i..].starts_with("__"))
        && let Some(rel_end) = text[i + 2..].find(&text[i..i + 2])
        && rel_end > 0
    {
        let next = InlineStyle { bold: true, italic: style.italic, strike: style.strike };
        append_inline_spans(job, &text[i + 2..i + 2 + rel_end], base_size, palette, next, color_override);
        return Some(i + 2 + rel_end + 2);
    }
    if text[i..].starts_with("~~")
        && let Some(rel_end) = text[i + 2..].find("~~")
        && rel_end > 0
    {
        let next = InlineStyle { bold: style.bold, italic: style.italic, strike: true };
        append_inline_spans(job, &text[i + 2..i + 2 + rel_end], base_size, palette, next, color_override);
        return Some(i + 2 + rel_end + 2);
    }
    if bytes[i] == b'*'
        && i + 1 < len
        && !bytes[i + 1].is_ascii_whitespace()
        && let Some(rel_end) = find_closing_single(text, i + 1, b'*')
    {
        let next = InlineStyle { bold: style.bold, italic: true, strike: style.strike };
        append_inline_spans(job, &text[i + 1..i + 1 + rel_end], base_size, palette, next, color_override);
        return Some(i + 1 + rel_end + 1);
    }
    if bytes[i] == b'_'
        && is_word_boundary_before(text, i)
        && i + 1 < len
        && !bytes[i + 1].is_ascii_whitespace()
        && let Some(rel_end) = find_closing_underscore(text, i + 1)
    {
        let next = InlineStyle { bold: style.bold, italic: true, strike: style.strike };
        append_inline_spans(job, &text[i + 1..i + 1 + rel_end], base_size, palette, next, color_override);
        return Some(i + 1 + rel_end + 1);
    }
    None
}

fn append_inline_spans(
    job: &mut LayoutJob,
    text: &str,
    base_size: f32,
    palette: &ThemePalette,
    style: InlineStyle,
    color_override: Option<Color32>,
) {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut plain_start = 0usize;

    let flush_plain = |job: &mut LayoutJob, start: usize, end: usize| {
        if end > start {
            job.append(
                &text[start..end],
                0.0,
                make_text_format(base_size, palette, style, color_override),
            );
        }
    };

    while i < len {
        if bytes[i] == b'\\' && i + 1 < len && bytes[i + 1].is_ascii_punctuation() {
            flush_plain(job, plain_start, i);
            job.append(
                &text[i + 1..i + 2],
                0.0,
                make_text_format(base_size, palette, style, color_override),
            );
            i += 2;
            plain_start = i;
            continue;
        }
        if bytes[i] == b'`'
            && let Some(rel_end) = text[i + 1..].find('`')
            && rel_end > 0
        {
            flush_plain(job, plain_start, i);
            let code_str = &text[i + 1..i + 1 + rel_end];
            let code_col = if palette.dark_mode {
                to_color32(palette.accent_mint)
            } else {
                to_color32(palette.accent)
            };
            job.append(
                &format!(" {code_str} "),
                0.0,
                TextFormat {
                    font_id: FontId::new((base_size - 0.5).max(10.0), FontFamily::Monospace),
                    color: code_col,
                    background: to_color32(palette.bg_code),
                    ..Default::default()
                },
            );
            i = i + 1 + rel_end + 1;
            plain_start = i;
            continue;
        }
        if bytes[i] == b'['
            && let Some((label, after_idx)) = parse_inline_link(text, i)
        {
            flush_plain(job, plain_start, i);
            job.append(
                label,
                0.0,
                TextFormat {
                    font_id: FontId::new(base_size, FontFamily::Proportional),
                    color: to_color32(palette.accent),
                    underline: Stroke::new(1.0, to_color32(palette.accent)),
                    ..Default::default()
                },
            );
            i = after_idx;
            plain_start = i;
            continue;
        }
        if matches!(bytes[i], b'*' | b'_' | b'~') {
            let mut probe = LayoutJob::default();
            if let Some(next_i) =
                try_append_emphasis(&mut probe, text, i, base_size, palette, style, color_override)
            {
                flush_plain(job, plain_start, i);
                let _ = try_append_emphasis(job, text, i, base_size, palette, style, color_override);
                i = next_i;
                plain_start = i;
                continue;
            }
        }
        let ch_len = text[i..].chars().next().map_or(1, char::len_utf8);
        i += ch_len;
    }

    flush_plain(job, plain_start, len);
}

fn is_word_boundary_before(text: &str, idx: usize) -> bool {
    text[..idx]
        .chars()
        .next_back()
        .is_none_or(|c| !c.is_alphanumeric())
}

fn is_word_boundary_after(text: &str, idx: usize) -> bool {
    text[idx..]
        .chars()
        .next()
        .is_none_or(|c| !c.is_alphanumeric())
}

fn find_closing_single(text: &str, start: usize, delim: u8) -> Option<usize> {
    let slice = &text[start..];
    let bytes = slice.as_bytes();
    for (pos, &b) in bytes.iter().enumerate() {
        if b == delim && pos > 0 && !bytes[pos - 1].is_ascii_whitespace() {
            return Some(pos);
        }
    }
    None
}

fn find_closing_underscore(text: &str, start: usize) -> Option<usize> {
    let slice = &text[start..];
    let bytes = slice.as_bytes();
    for (pos, &b) in bytes.iter().enumerate() {
        if b == b'_'
            && pos > 0
            && !bytes[pos - 1].is_ascii_whitespace()
            && is_word_boundary_after(text, start + pos + 1)
        {
            return Some(pos);
        }
    }
    None
}

fn parse_inline_link(text: &str, start: usize) -> Option<(&str, usize)> {
    let rest = &text[start + 1..];
    let close_bracket = rest.find("](")?;
    let label = &rest[..close_bracket];
    if label.is_empty() {
        return None;
    }
    let after_open_paren = start + 1 + close_bracket + 2;
    let close_paren = text[after_open_paren..].find(')')?;
    Some((label, after_open_paren + close_paren + 1))
}
