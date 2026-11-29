use eframe::egui::Color32;

use crate::theme::palette::SyntaxColors;

use super::lang_keywords::is_sql_keyword_ci;
use super::{
    push_span, scan_block_comment_end, scan_ident_end, scan_number_end, scan_string_literal,
    step_char,
};

pub(super) fn tokenize_json(line: &str, colors: &SyntaxColors) -> Vec<(usize, usize, Color32)> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::with_capacity(12);
    let mut i = 0usize;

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
        if b == b'"' {
            let end = scan_string_literal(line, bytes, i);
            let mut look = end;
            while look < len && bytes[look].is_ascii_whitespace() {
                look += 1;
            }
            let col = if bytes.get(look) == Some(&b':') {
                colors.function
            } else {
                colors.string
            };
            push_span(&mut spans, i, end, col);
            i = end;
            continue;
        }
        if b.is_ascii_digit() || (b == b'-' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            let start = i;
            let num_start = if b == b'-' { i + 1 } else { i };
            let end = scan_number_end(bytes, num_start);
            push_span(&mut spans, start, end, colors.number);
            i = end;
            continue;
        }
        let ch = line[i..].chars().next().unwrap_or(' ');
        if ch.is_alphabetic() {
            let start = i;
            i = scan_ident_end(line, bytes, i);
            let ident = &line[start..i];
            let col = if matches!(ident, "true" | "false" | "null") {
                colors.keyword
            } else {
                colors.normal
            };
            push_span(&mut spans, start, i, col);
            continue;
        }
        let end = step_char(line, i);
        push_span(&mut spans, i, end, colors.normal);
        i = end;
    }
    spans
}

pub(super) fn tokenize_toml(line: &str, colors: &SyntaxColors) -> Vec<(usize, usize, Color32)> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::with_capacity(12);
    let mut i = 0usize;
    let trimmed_start = bytes.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(len);

    if trimmed_start < len && bytes[trimmed_start] == b'[' {
        if trimmed_start > 0 {
            push_span(&mut spans, 0, trimmed_start, colors.normal);
        }
        let mut k = trimmed_start + 1;
        while k < len && bytes[k] != b'#' {
            k = step_char(line, k);
        }
        push_span(&mut spans, trimmed_start, k, colors.decorator);
        if k < len {
            push_span(&mut spans, k, len, colors.comment);
        }
        return spans;
    }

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
        if b == b'#' {
            push_span(&mut spans, i, len, colors.comment);
            break;
        }
        if b == b'"' || b == b'\'' {
            let end = scan_string_literal(line, bytes, i);
            push_span(&mut spans, i, end, colors.string);
            i = end;
            continue;
        }
        if b.is_ascii_digit() {
            let end = scan_number_end(bytes, i);
            push_span(&mut spans, i, end, colors.number);
            i = end;
            continue;
        }
        let ch = line[i..].chars().next().unwrap_or(' ');
        if ch.is_alphabetic() || b == b'_' {
            let start = i;
            i = scan_ident_end(line, bytes, i);
            let mut look = i;
            while look < len && bytes[look].is_ascii_whitespace() {
                look += 1;
            }
            let ident = &line[start..i];
            let col = if bytes.get(look) == Some(&b'=') {
                colors.function
            } else if matches!(ident, "true" | "false") {
                colors.keyword
            } else {
                colors.normal
            };
            push_span(&mut spans, start, i, col);
            continue;
        }
        let end = step_char(line, i);
        push_span(&mut spans, i, end, colors.normal);
        i = end;
    }
    spans
}

pub(super) fn tokenize_yaml(line: &str, colors: &SyntaxColors) -> Vec<(usize, usize, Color32)> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::with_capacity(12);
    let trimmed = line.trim_start();
    if trimmed == "---" || trimmed == "..." {
        push_span(&mut spans, 0, len, colors.keyword);
        return spans;
    }
    let mut i = 0usize;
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
        if b == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            push_span(&mut spans, i, len, colors.comment);
            break;
        }
        if b == b'-' && bytes.get(i + 1).is_none_or(|n| n.is_ascii_whitespace()) {
            push_span(&mut spans, i, i + 1, colors.decorator);
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' {
            let end = scan_string_literal(line, bytes, i);
            push_span(&mut spans, i, end, colors.string);
            i = end;
            continue;
        }
        if b.is_ascii_digit() {
            let end = scan_number_end(bytes, i);
            push_span(&mut spans, i, end, colors.number);
            i = end;
            continue;
        }
        let ch = line[i..].chars().next().unwrap_or(' ');
        if ch.is_alphabetic() || b == b'_' {
            let start = i;
            while i < len {
                let c = line[i..].chars().next().unwrap_or(' ');
                if c.is_alphanumeric() || matches!(bytes[i], b'_' | b'-' | b'.') {
                    i += c.len_utf8();
                } else {
                    break;
                }
            }
            if i == start {
                i = step_char(line, start);
            }
            let ident = &line[start..i];
            let is_key = bytes.get(i) == Some(&b':')
                && bytes.get(i + 1).is_none_or(|n| n.is_ascii_whitespace());
            let col = if is_key {
                colors.function
            } else if matches!(ident, "true" | "false" | "null" | "yes" | "no") {
                colors.keyword
            } else {
                colors.normal
            };
            push_span(&mut spans, start, i, col);
            continue;
        }
        let end = step_char(line, i);
        push_span(&mut spans, i, end, colors.normal);
        i = end;
    }
    spans
}

pub(super) fn tokenize_html_xml(
    line: &str,
    colors: &SyntaxColors,
) -> Vec<(usize, usize, Color32)> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::with_capacity(12);
    let mut i = 0usize;
    let mut in_tag = false;
    let mut expect_tag_name = false;

    while i < len {
        let b = bytes[i];
        if bytes[i..].starts_with(b"<!--") {
            let end = scan_block_comment_end(line, bytes, i + 4, b"-->");
            push_span(&mut spans, i, end, colors.comment);
            i = end;
            continue;
        }
        if b == b'<' {
            let end = if bytes[i..].starts_with(b"</") || bytes[i..].starts_with(b"<?") {
                i + 2
            } else {
                i + 1
            };
            push_span(&mut spans, i, end, colors.keyword);
            i = end;
            in_tag = true;
            expect_tag_name = true;
            continue;
        }
        if in_tag && (bytes[i..].starts_with(b"/>") || bytes[i..].starts_with(b"?>") || b == b'>')
        {
            let end = if b == b'>' { i + 1 } else { i + 2 };
            push_span(&mut spans, i, end, colors.keyword);
            i = end;
            in_tag = false;
            expect_tag_name = false;
            continue;
        }
        if in_tag && (b == b'"' || b == b'\'') {
            let end = scan_string_literal(line, bytes, i);
            push_span(&mut spans, i, end, colors.string);
            i = end;
            continue;
        }
        if in_tag && (b.is_ascii_alphabetic() || b == b'_' || b == b':') {
            let start = i;
            while i < len
                && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'-' | b':'))
            {
                i += 1;
            }
            let col = if expect_tag_name {
                expect_tag_name = false;
                colors.keyword
            } else if bytes.get(i) == Some(&b'=') {
                colors.function
            } else {
                colors.normal
            };
            push_span(&mut spans, start, i, col);
            continue;
        }
        let end = step_char(line, i);
        push_span(&mut spans, i, end, colors.normal);
        i = end;
    }
    spans
}

pub(super) fn tokenize_css(line: &str, colors: &SyntaxColors) -> Vec<(usize, usize, Color32)> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::with_capacity(12);
    let mut i = 0usize;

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
        if bytes[i..].starts_with(b"/*") {
            let end = scan_block_comment_end(line, bytes, i + 2, b"*/");
            push_span(&mut spans, i, end, colors.comment);
            i = end;
            continue;
        }
        if b == b'#' {
            let mut k = i + 1;
            while k < len && (bytes[k].is_ascii_alphanumeric() || matches!(bytes[k], b'-' | b'_')) {
                k += 1;
            }
            let body = &bytes[i + 1..k];
            let is_hex = matches!(body.len(), 3 | 4 | 6 | 8)
                && body.iter().all(u8::is_ascii_hexdigit);
            let col = if is_hex {
                colors.number
            } else {
                colors.decorator
            };
            push_span(&mut spans, i, k, col);
            i = k;
            continue;
        }
        if b == b'@' || b == b'!' {
            let mut k = i + 1;
            while k < len && (bytes[k].is_ascii_alphanumeric() || bytes[k] == b'-') {
                k += 1;
            }
            let col = if b == b'@' {
                colors.decorator
            } else {
                colors.keyword
            };
            push_span(&mut spans, i, k, col);
            i = k;
            continue;
        }
        if b == b'"' || b == b'\'' {
            let end = scan_string_literal(line, bytes, i);
            push_span(&mut spans, i, end, colors.string);
            i = end;
            continue;
        }
        if b.is_ascii_digit() {
            let mut end = scan_number_end(bytes, i);
            while end < len && (bytes[end].is_ascii_alphabetic() || bytes[end] == b'%') {
                end += 1;
            }
            push_span(&mut spans, i, end, colors.number);
            i = end;
            continue;
        }
        if b == b'.' && bytes.get(i + 1).is_some_and(|n| n.is_ascii_alphabetic() || *n == b'_') {
            let mut k = i + 1;
            while k < len && (bytes[k].is_ascii_alphanumeric() || matches!(bytes[k], b'-' | b'_')) {
                k += 1;
            }
            push_span(&mut spans, i, k, colors.type_name);
            i = k;
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'-' || b == b'_' {
            let start = i;
            while i < len && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_')) {
                i += 1;
            }
            let col = if bytes.get(i) == Some(&b':') {
                colors.function
            } else {
                colors.normal
            };
            push_span(&mut spans, start, i, col);
            continue;
        }
        let end = step_char(line, i);
        push_span(&mut spans, i, end, colors.normal);
        i = end;
    }
    spans
}

pub(super) fn tokenize_sql(line: &str, colors: &SyntaxColors) -> Vec<(usize, usize, Color32)> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::with_capacity(12);
    let mut i = 0usize;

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
        if bytes[i..].starts_with(b"--") {
            push_span(&mut spans, i, len, colors.comment);
            break;
        }
        if bytes[i..].starts_with(b"/*") {
            let end = scan_block_comment_end(line, bytes, i + 2, b"*/");
            push_span(&mut spans, i, end, colors.comment);
            i = end;
            continue;
        }
        if b == b'\'' || b == b'"' {
            let end = scan_string_literal(line, bytes, i);
            push_span(&mut spans, i, end, colors.string);
            i = end;
            continue;
        }
        if b.is_ascii_digit() {
            let end = scan_number_end(bytes, i);
            push_span(&mut spans, i, end, colors.number);
            i = end;
            continue;
        }
        let ch = line[i..].chars().next().unwrap_or(' ');
        if ch.is_alphabetic() || b == b'_' {
            let start = i;
            i = scan_ident_end(line, bytes, i);
            let ident = &line[start..i];
            let col = if is_sql_keyword_ci(ident) {
                colors.keyword
            } else {
                colors.normal
            };
            push_span(&mut spans, start, i, col);
            continue;
        }
        let end = step_char(line, i);
        push_span(&mut spans, i, end, colors.normal);
        i = end;
    }
    spans
}

pub(super) fn tokenize_shell(line: &str, colors: &SyntaxColors) -> Vec<(usize, usize, Color32)> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::with_capacity(12);
    let mut i = 0usize;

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
        if b == b'#' {
            let col = if i == 0 && bytes.starts_with(b"#!") {
                colors.decorator
            } else {
                colors.comment
            };
            push_span(&mut spans, i, len, col);
            break;
        }
        if b == b'$' {
            let mut k = i + 1;
            if bytes.get(k) == Some(&b'{') {
                k += 1;
                while k < len && bytes[k] != b'}' {
                    k = step_char(line, k);
                }
                if k < len {
                    k += 1;
                }
            } else {
                while k < len
                    && (bytes[k].is_ascii_alphanumeric()
                        || matches!(bytes[k], b'_' | b'?' | b'@' | b'*' | b'#'))
                {
                    k += 1;
                }
            }
            push_span(&mut spans, i, k, colors.decorator);
            i = k;
            continue;
        }
        if b == b'"' || b == b'\'' || b == b'`' {
            let end = scan_string_literal(line, bytes, i);
            push_span(&mut spans, i, end, colors.string);
            i = end;
            continue;
        }
        if b.is_ascii_digit() {
            let end = scan_number_end(bytes, i);
            push_span(&mut spans, i, end, colors.number);
            i = end;
            continue;
        }
        let ch = line[i..].chars().next().unwrap_or(' ');
        if ch.is_alphabetic() || b == b'_' {
            let start = i;
            i = scan_ident_end(line, bytes, i);
            let ident = &line[start..i];
            let col = if matches!(
                ident,
                "if" | "then" | "else" | "elif" | "fi" | "for" | "in" | "do" | "done" | "while"
                    | "until" | "case" | "esac" | "function" | "select" | "export" | "local"
                    | "readonly" | "unset" | "return" | "exit" | "source"
            ) {
                colors.keyword
            } else {
                colors.normal
            };
            push_span(&mut spans, start, i, col);
            continue;
        }
        let end = step_char(line, i);
        push_span(&mut spans, i, end, colors.normal);
        i = end;
    }
    spans
}

pub(super) fn tokenize_markdown(line: &str, colors: &SyntaxColors) -> Vec<(usize, usize, Color32)> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::with_capacity(8);
    let trimmed_start = bytes.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(len);
    let trimmed = &line[trimmed_start..];

    if trimmed.starts_with('#') {
        let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
        if (1..=6).contains(&hashes) && trimmed.as_bytes().get(hashes).is_none_or(|b| *b == b' ') {
            push_span(&mut spans, 0, len, colors.keyword);
            return spans;
        }
    }
    if trimmed.starts_with('>') {
        push_span(&mut spans, 0, len, colors.comment);
        return spans;
    }
    if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
        push_span(&mut spans, 0, len, colors.decorator);
        return spans;
    }

    let mut i = 0usize;
    if trimmed_start < len
        && (trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("+ "))
    {
        push_span(&mut spans, 0, trimmed_start + 1, colors.decorator);
        i = trimmed_start + 1;
    }

    while i < len {
        let b = bytes[i];
        if b == b'`' {
            let mut k = i + 1;
            while k < len && bytes[k] != b'`' {
                k = step_char(line, k);
            }
            let end = if k < len { k + 1 } else { len };
            push_span(&mut spans, i, end, colors.string);
            i = end;
            continue;
        }
        if bytes[i..].starts_with(b"**") || bytes[i..].starts_with(b"__") {
            let delim = &bytes[i..i + 2];
            let mut k = i + 2;
            while k + 1 < len && &bytes[k..k + 2] != delim {
                k = step_char(line, k);
            }
            if k + 1 < len {
                push_span(&mut spans, i, k + 2, colors.decorator);
                i = k + 2;
                continue;
            }
        }
        if b == b'[' {
            let mut k = i + 1;
            while k < len && bytes[k] != b']' {
                k = step_char(line, k);
            }
            if k + 1 < len && bytes[k + 1] == b'(' {
                let mut u = k + 2;
                while u < len && bytes[u] != b')' {
                    u = step_char(line, u);
                }
                if u < len {
                    push_span(&mut spans, i, k + 1, colors.function);
                    push_span(&mut spans, k + 1, u + 1, colors.string);
                    i = u + 1;
                    continue;
                }
            }
        }
        let end = step_char(line, i);
        push_span(&mut spans, i, end, colors.normal);
        i = end;
    }
    spans
}
