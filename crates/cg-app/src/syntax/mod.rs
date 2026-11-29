pub(crate) mod guides;
mod lang_data;
mod lang_keywords;
pub(crate) mod languages;
#[cfg(test)]
mod tests;

pub(crate) use languages::SyntaxLanguage;

use cg_core::ThemePalette;
use eframe::egui::{Color32, FontId, TextFormat, text::LayoutJob};

use crate::theme::palette::{SyntaxColors, syntax_colors, transparent};
use crate::theme::to_color32;

#[inline]
pub(crate) fn step_char(line: &str, idx: usize) -> usize {
    if idx >= line.len() {
        return line.len();
    }
    let ch_len = line[idx..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    (idx + ch_len).min(line.len())
}

#[inline]
pub(crate) fn push_span(
    spans: &mut Vec<(usize, usize, Color32)>,
    start: usize,
    end: usize,
    color: Color32,
) {
    if start >= end {
        return;
    }
    if let Some(last) = spans.last_mut()
        && last.1 == start
        && last.2 == color
    {
        last.1 = end;
    } else {
        spans.push((start, end, color));
    }
}

pub(crate) fn scan_ident_end(line: &str, bytes: &[u8], start: usize) -> usize {
    let len = bytes.len();
    let mut i = start;
    while i < len {
        let ch = line[i..].chars().next().unwrap_or(' ');
        if ch.is_alphanumeric() || bytes[i] == b'_' {
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    i
}

pub(crate) fn scan_number_end(bytes: &[u8], start: usize) -> usize {
    let len = bytes.len();
    let mut i = start;
    if bytes[i..].starts_with(b"0x")
        || bytes[i..].starts_with(b"0X")
        || bytes[i..].starts_with(b"0b")
        || bytes[i..].starts_with(b"0B")
        || bytes[i..].starts_with(b"0o")
        || bytes[i..].starts_with(b"0O")
    {
        i += 2;
    } else {
        i += 1;
    }
    while i < len {
        let b = bytes[i];
        if b.is_ascii_alphanumeric() || b == b'_' {
            if (b == b'e' || b == b'E') && matches!(bytes.get(i + 1), Some(b'+' | b'-')) {
                i += 2;
            } else {
                i += 1;
            }
        } else if b == b'.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit) {
            i += 1;
        } else {
            break;
        }
    }
    i
}

pub(crate) fn scan_block_comment_end(
    line: &str,
    bytes: &[u8],
    mut k: usize,
    close_pat: &[u8],
) -> usize {
    let len = bytes.len();
    let pat_len = close_pat.len();
    while k + pat_len <= len && &bytes[k..k + pat_len] != close_pat {
        k = step_char(line, k);
    }
    if k + pat_len <= len {
        k + pat_len
    } else {
        len
    }
}

pub(crate) fn scan_rust_raw_string_end(
    line: &str,
    bytes: &[u8],
    start: usize,
) -> Option<usize> {
    let len = bytes.len();
    let r_idx = if (bytes[start] == b'b' || bytes[start] == b'c')
        && bytes.get(start + 1) == Some(&b'r')
    {
        start + 1
    } else if bytes[start] == b'r' {
        start
    } else {
        return None;
    };
    let mut hashes = 0usize;
    while bytes.get(r_idx + 1 + hashes) == Some(&b'#') {
        hashes += 1;
    }
    if bytes.get(r_idx + 1 + hashes) != Some(&b'"') {
        return None;
    }
    let mut k = r_idx + 2 + hashes;
    while k < len {
        if bytes[k] == b'"'
            && k + 1 + hashes <= len
            && bytes[k + 1..k + 1 + hashes].iter().all(|&c| c == b'#')
        {
            return Some(k + 1 + hashes);
        }
        k = step_char(line, k);
    }
    Some(len)
}

pub(crate) fn scan_char_or_lifetime_rust(
    line: &str,
    bytes: &[u8],
    i: usize,
) -> (usize, bool) {
    let len = bytes.len();
    let k = i + 1;
    if k >= len {
        return (len, false);
    }
    if bytes[k] == b'\\' {
        let after_esc = step_char(line, k + 1);
        let mut scan = after_esc;
        while scan < len && scan - i <= 14 && bytes[scan] != b'\'' && bytes[scan] != b' ' {
            scan = step_char(line, scan);
        }
        if bytes.get(scan) == Some(&b'\'') {
            return (scan + 1, false);
        }
        return (after_esc.min(len), false);
    }
    let ch_end = step_char(line, k);
    if bytes.get(ch_end) == Some(&b'\'') {
        return (ch_end + 1, false);
    }
    if bytes[k].is_ascii_alphabetic() || bytes[k] == b'_' {
        let mut ident_end = k + 1;
        while ident_end < len
            && (bytes[ident_end].is_ascii_alphanumeric() || bytes[ident_end] == b'_')
        {
            ident_end += 1;
        }
        return (ident_end, true);
    }
    (ch_end, false)
}

/// UTF-8 safe string literal scanner starting at `quote_idx`.
pub(crate) fn scan_string_literal(line: &str, bytes: &[u8], quote_idx: usize) -> usize {
    let len = bytes.len();
    let step_escape = |idx: usize| -> usize {
        let next = idx + 1;
        if next < len {
            step_char(line, next)
        } else {
            len
        }
    };

    if bytes[quote_idx..].starts_with(b"\"\"\"") || bytes[quote_idx..].starts_with(b"'''") {
        let delim = &bytes[quote_idx..quote_idx + 3];
        let mut k = quote_idx + 3;
        while k < len {
            if bytes[k] == b'\\' {
                k = step_escape(k);
                continue;
            }
            if bytes[k..].starts_with(delim) {
                return k + 3;
            }
            k = step_char(line, k);
        }
        len
    } else {
        let q = bytes[quote_idx];
        let mut k = quote_idx + 1;
        while k < len {
            if bytes[k] == b'\\' {
                k = step_escape(k);
                continue;
            }
            if bytes[k] == q {
                return k + 1;
            }
            k = step_char(line, k);
        }
        len
    }
}

pub(crate) fn is_syntax_keyword(word: &str) -> bool {
    matches!(
        word,
        "def" | "for" | "in" | "if" | "not" | "continue" | "and" | "elif" | "else" | "return"
            | "or" | "is" | "lambda" | "pass" | "break" | "while" | "try" | "except" | "finally"
            | "raise" | "with" | "as" | "yield" | "import" | "from" | "class" | "async" | "await"
            | "del" | "global" | "nonlocal" | "assert" | "fn" | "let" | "mut" | "pub" | "use"
            | "mod" | "struct" | "enum" | "impl" | "trait" | "where" | "match" | "loop" | "move"
            | "ref" | "const" | "static" | "type" | "unsafe" | "extern" | "crate" | "super"
            | "dyn" | "function" | "var" | "interface" | "export" | "default" | "new" | "delete"
            | "typeof" | "instanceof" | "void" | "switch" | "case" | "throw" | "catch"
            | "extends" | "implements" | "package" | "private" | "protected" | "public"
            | "readonly" | "final" | "abstract" | "synchronized" | "volatile" | "go" | "defer"
            | "chan" | "select" | "fallthrough" | "func" | "include" | "define" | "ifdef"
            | "ifndef" | "endif" | "pragma" | "namespace" | "template" | "typename" | "virtual"
            | "override" | "constexpr" | "noexcept" | "nullptr" | "sizeof" | "typedef" | "union"
            | "goto" | "do" | "then" | "fi" | "done"
    )
}

pub(crate) fn is_syntax_builtin(word: &str) -> bool {
    matches!(
        word,
        "str" | "len" | "int" | "bool" | "float" | "dict" | "list" | "set" | "tuple" | "bytes"
            | "range" | "print" | "enumerate" | "zip" | "map" | "filter" | "isinstance"
            | "getattr" | "setattr" | "hasattr" | "open" | "repr" | "abs" | "min" | "max" | "sum"
            | "sorted" | "reversed" | "any" | "all" | "self" | "cls" | "Self" | "True" | "False"
            | "None" | "true" | "false" | "null" | "undefined" | "NaN" | "Infinity" | "u8" | "u16"
            | "u32" | "u64" | "u128" | "usize" | "i8" | "i16" | "i32" | "i64" | "i128" | "isize"
            | "f32" | "f64" | "char" | "String" | "Vec" | "Option" | "Result" | "Box" | "Arc"
            | "Rc" | "Some" | "Ok" | "Err" | "console" | "Math" | "Promise" | "Object" | "Array"
            | "Error"
    )
}

fn scan_comment_or_attr_auto(
    line: &str,
    bytes: &[u8],
    i: usize,
    comment_col: Color32,
    decorator_col: Color32,
) -> Option<(usize, Color32, bool)> {
    let len = bytes.len();
    if bytes[i..].starts_with(b"//") {
        return Some((len, comment_col, true));
    }
    if bytes[i..].starts_with(b"/*") {
        return Some((scan_block_comment_end(line, bytes, i + 2, b"*/"), comment_col, false));
    }
    if bytes[i] == b'#' && !bytes[i..].starts_with(b"#[") && !bytes[i..].starts_with(b"#![") {
        return Some((len, comment_col, true));
    }
    if bytes[i..].starts_with(b"#[") || bytes[i..].starts_with(b"#![") {
        let mut k = i;
        while k < len && bytes[k] != b']' {
            k = step_char(line, k);
        }
        if k < len {
            k += 1;
        }
        return Some((k, decorator_col, false));
    }
    if bytes[i] == b'@' {
        let mut k = i + 1;
        while k < len && (bytes[k].is_ascii_alphanumeric() || bytes[k] == b'_' || bytes[k] == b'.') {
            k += 1;
        }
        return Some((k, decorator_col, false));
    }
    None
}

fn scan_lifetime_end_auto(bytes: &[u8], i: usize) -> Option<usize> {
    let len = bytes.len();
    if bytes[i] != b'\'' || bytes[i..].starts_with(b"'''") {
        return None;
    }
    let after = i + 1;
    if after < len && (bytes[after].is_ascii_alphabetic() || bytes[after] == b'_') {
        let mut ident_end = after + 1;
        while ident_end < len
            && (bytes[ident_end].is_ascii_alphanumeric() || bytes[ident_end] == b'_')
        {
            ident_end += 1;
        }
        if ident_end - after > 1 && bytes.get(ident_end) != Some(&b'\'') {
            return Some(ident_end);
        }
    }
    None
}

pub(crate) fn tokenize_auto_line(
    line: &str,
    colors: &SyntaxColors,
) -> Vec<(usize, usize, Color32)> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    if len == 0 {
        return Vec::new();
    }
    let mut spans: Vec<(usize, usize, Color32)> = Vec::with_capacity(16);
    let mut i = 0usize;
    let mut prev_fn_def = false;

    while i < len {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            let start = i;
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            push_span(&mut spans, start, i, colors.normal);
            continue;
        }
        if let Some((end, col, stop)) =
            scan_comment_or_attr_auto(line, bytes, i, colors.comment, colors.decorator)
        {
            push_span(&mut spans, i, end, col);
            i = end;
            if stop {
                break;
            }
            continue;
        }
        if b == b'"' || b == b'`' || b == b'\'' {
            if let Some(ident_end) = scan_lifetime_end_auto(bytes, i) {
                push_span(&mut spans, i, ident_end, colors.decorator);
                i = ident_end;
                continue;
            }
            let end = scan_string_literal(line, bytes, i);
            push_span(&mut spans, i, end, colors.string);
            i = end;
            prev_fn_def = false;
            continue;
        }
        if b.is_ascii_digit() {
            let start = i;
            i = scan_number_end(bytes, i);
            push_span(&mut spans, start, i, colors.number);
            prev_fn_def = false;
            continue;
        }
        let ch = line[i..].chars().next().unwrap_or(' ');
        if ch.is_alphabetic() || b == b'_' {
            let start = i;
            i = scan_ident_end(line, bytes, i);
            let ident = &line[start..i];
            if matches!(ident, "r" | "R" | "f" | "F" | "b" | "B" | "fr" | "rf" | "br" | "rb")
                && i < len
                && (bytes[i] == b'"' || bytes[i] == b'\'')
            {
                let end = scan_string_literal(line, bytes, i);
                push_span(&mut spans, start, end, colors.string);
                i = end;
                prev_fn_def = false;
                continue;
            }
            let color = classify_auto_ident(ident, bytes, &mut i, &mut prev_fn_def, colors);
            push_span(&mut spans, start, i, color);
            continue;
        }
        let end = step_char(line, i);
        push_span(&mut spans, i, end, colors.normal);
        if b != b' ' && b != b'\t' {
            prev_fn_def = false;
        }
        i = end;
    }
    spans
}

fn classify_auto_ident(
    ident: &str,
    bytes: &[u8],
    i: &mut usize,
    prev_fn_def: &mut bool,
    colors: &SyntaxColors,
) -> Color32 {
    if *prev_fn_def {
        *prev_fn_def = false;
        colors.function
    } else if bytes.get(*i) == Some(&b'!') {
        *i += 1;
        colors.decorator
    } else if is_syntax_keyword(ident) {
        if matches!(ident, "def" | "fn" | "func" | "function") {
            *prev_fn_def = true;
        }
        colors.keyword
    } else if is_syntax_builtin(ident) {
        colors.builtin
    } else if ident.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
        colors.type_name
    } else {
        colors.normal
    }
}

pub(crate) const MAX_SYNTAX_HIGHLIGHT_BYTES: usize = 4_096;
pub(crate) const MAX_RENDER_LINE_BYTES: usize = 2_048;

pub(crate) fn clamp_display_line(line: &str) -> (&str, usize) {
    if line.len() <= MAX_RENDER_LINE_BYTES {
        return (line, 0);
    }
    let mut end = MAX_RENDER_LINE_BYTES;
    while end > 0 && !line.is_char_boundary(end) {
        end -= 1;
    }
    (&line[..end], line.len() - end)
}

/// Tokenize a single line of source code using the specified `SyntaxLanguage`.
pub(crate) fn syntax_highlight_spans_for_lang(
    line: &str,
    lang: SyntaxLanguage,
    palette: &ThemePalette,
) -> Vec<(usize, usize, Color32)> {
    if line.is_empty() {
        return Vec::new();
    }
    let colors = syntax_colors(palette);
    if line.len() > MAX_SYNTAX_HIGHLIGHT_BYTES {
        return vec![(0, line.len(), colors.normal)];
    }
    languages::tokenize_language_line(line, lang, &colors)
}

/// Tokenize a single line of source code into `(byte_start, byte_end, Color32)` spans
/// using the active `ThemePalette`'s JetBrains Islands Dark / Darcula & Light tokens.
#[cfg(test)]
pub(crate) fn syntax_highlight_spans(
    line: &str,
    palette: &ThemePalette,
) -> Vec<(usize, usize, Color32)> {
    syntax_highlight_spans_for_lang(line, SyntaxLanguage::Auto, palette)
}

/// Highlight background color for `Ctrl+F` search matches (cyan for active, amber/yellow for other matches).
pub(crate) fn search_match_bg(palette: &ThemePalette, is_active: bool) -> Color32 {
    if is_active {
        to_color32(palette.accent).gamma_multiply(0.45)
    } else {
        to_color32(palette.accent_amber).gamma_multiply(0.35)
    }
}

/// Normalize, sort, and split/merge `search_matches` into sorted, non-overlapping char-boundary intervals.
pub(crate) fn normalize_search_matches(
    line: &str,
    search_matches: &[(usize, usize, bool)],
) -> Vec<(usize, usize, bool)> {
    let valid: Vec<(usize, usize, bool)> = search_matches
        .iter()
        .filter_map(|&(ms, me, is_active)| {
            let ms = ms.min(line.len());
            let me = me.min(line.len());
            (ms < me && line.is_char_boundary(ms) && line.is_char_boundary(me))
                .then_some((ms, me, is_active))
        })
        .collect();
    if valid.is_empty() {
        return Vec::new();
    }
    let mut pts = Vec::with_capacity(valid.len() * 2);
    for &(ms, me, _) in &valid {
        pts.push(ms);
        pts.push(me);
    }
    pts.sort_unstable();
    pts.dedup();

    let mut merged: Vec<(usize, usize, bool)> = Vec::new();
    for pair in pts.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if a >= b {
            continue;
        }
        let mut covered = false;
        let mut active = false;
        for &(ms, me, is_active) in &valid {
            if ms <= a && b <= me {
                covered = true;
                active |= is_active;
            }
        }
        if !covered {
            continue;
        }
        if let Some(last) = merged.last_mut()
            && last.1 == a
            && last.2 == active
        {
            last.1 = b;
        } else {
            merged.push((a, b, active));
        }
    }
    merged
}

/// Append a syntax-highlighted line with optional search match emphasis ranges `&[(byte_start, byte_end, is_active)]`.
pub(crate) fn append_highlighted_line_with_matches(
    job: &mut LayoutJob,
    line: &str,
    lang: SyntaxLanguage,
    font: &FontId,
    palette: &ThemePalette,
    line_height: Option<f32>,
    search_matches: &[(usize, usize, bool)],
) {
    let (visible_line, omitted_bytes) = clamp_display_line(line);
    let spans = syntax_highlight_spans_for_lang(visible_line, lang, palette);
    let normalized = normalize_search_matches(visible_line, search_matches);
    if normalized.is_empty() {
        for (s, e, color) in spans {
            job.append(
                &visible_line[s..e],
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color,
                    line_height,
                    ..Default::default()
                },
            );
        }
    } else {
        for (s, e, color) in spans {
            let mut cursor = s;
            for &(ms, me, is_active) in &normalized {
                if me <= cursor || ms >= e {
                    continue;
                }
                if ms > cursor {
                    job.append(
                        &visible_line[cursor..ms],
                        0.0,
                        TextFormat {
                            font_id: font.clone(),
                            color,
                            background: transparent(),
                            line_height,
                            ..Default::default()
                        },
                    );
                }
                let hi_start = cursor.max(ms);
                let hi_end = e.min(me);
                if hi_start < hi_end {
                    job.append(
                        &visible_line[hi_start..hi_end],
                        0.0,
                        TextFormat {
                            font_id: font.clone(),
                            color,
                            background: search_match_bg(palette, is_active),
                            line_height,
                            ..Default::default()
                        },
                    );
                    cursor = hi_end;
                }
            }
            if cursor < e {
                job.append(
                    &visible_line[cursor..e],
                    0.0,
                    TextFormat {
                        font_id: font.clone(),
                        color,
                        background: transparent(),
                        line_height,
                        ..Default::default()
                    },
                );
            }
        }
    }
    if omitted_bytes > 0 {
        job.append(
            &format!(" ... [+{omitted_bytes} B]"),
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: to_color32(palette.text_muted),
                line_height,
                ..Default::default()
            },
        );
    }
}

/// Build a single-line `LayoutJob` with language-aware syntax highlighting and `Ctrl+F` match backgrounds.
#[allow(dead_code)]
pub(crate) fn syntax_highlight_line_job_with_matches(
    line: &str,
    lang: SyntaxLanguage,
    font: FontId,
    palette: &ThemePalette,
    line_height: Option<f32>,
    search_matches: &[(usize, usize, bool)],
) -> LayoutJob {
    let mut job = LayoutJob::default();
    append_highlighted_line_with_matches(
        &mut job,
        line,
        lang,
        &font,
        palette,
        line_height,
        search_matches,
    );
    job
}

/// Build a `LayoutJob` with language-aware syntax highlighting and optional fixed `line_height`.
pub(crate) fn syntax_highlight_layout_job_for_lang(
    text: &str,
    lang: SyntaxLanguage,
    font: FontId,
    palette: &ThemePalette,
    line_height: Option<f32>,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let normal_col = syntax_colors(palette).normal;
    for (line_idx, line) in text.split('\n').enumerate() {
        if line_idx > 0 {
            job.append(
                "\n",
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: normal_col,
                    line_height,
                    ..Default::default()
                },
            );
        }
        append_highlighted_line_with_matches(
            &mut job,
            line,
            lang,
            &font,
            palette,
            line_height,
            &[],
        );
    }
    job
}

/// Build a `LayoutJob` detecting `SyntaxLanguage` from `path`.
#[allow(dead_code)]
pub(crate) fn syntax_highlight_layout_job_for_path(
    text: &str,
    path: &str,
    font: FontId,
    palette: &ThemePalette,
) -> LayoutJob {
    syntax_highlight_layout_job_for_lang(
        text,
        SyntaxLanguage::from_path(path),
        font,
        palette,
        None,
    )
}

/// Build an `egui::text::LayoutJob` with full IDE syntax highlighting for a single line or multiline text.
#[cfg(test)]
pub(crate) fn syntax_highlight_layout_job(
    text: &str,
    font: FontId,
    palette: &ThemePalette,
) -> LayoutJob {
    syntax_highlight_layout_job_for_lang(text, SyntaxLanguage::Auto, font, palette, None)
}
