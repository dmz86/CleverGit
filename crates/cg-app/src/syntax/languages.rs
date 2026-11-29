use eframe::egui::Color32;

use crate::theme::palette::SyntaxColors;

use super::lang_data::{
    tokenize_css, tokenize_html_xml, tokenize_json, tokenize_markdown, tokenize_shell,
    tokenize_sql, tokenize_toml, tokenize_yaml,
};
use super::lang_keywords::{
    is_c_cpp_builtin, is_c_cpp_keyword, is_go_builtin, is_go_keyword, is_js_ts_builtin,
    is_js_ts_keyword, is_python_builtin, is_python_keyword, is_rust_builtin, is_rust_keyword,
};
use super::{
    push_span, scan_block_comment_end, scan_char_or_lifetime_rust, scan_ident_end, scan_number_end,
    scan_rust_raw_string_end, scan_string_literal, step_char,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub(crate) enum SyntaxLanguage {
    Auto = 0,
    Rust,
    TypeScript,
    JavaScript,
    Python,
    Go,
    CCpp,
    Json,
    Toml,
    Yaml,
    HtmlXml,
    Css,
    Sql,
    Shell,
    Markdown,
    PlainText,
}

impl SyntaxLanguage {
    pub(crate) fn from_path(path: &str) -> Self {
        let file_name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let lower_name = file_name.to_ascii_lowercase();
        match lower_name.as_str() {
            "cargo.lock" | "cargo.toml" | "pyproject.toml" => return Self::Toml,
            "makefile" | "gnumakefile" | "dockerfile" | "containerfile" | ".bashrc" | ".zshrc"
            | ".profile" | ".bash_profile" | ".zprofile" | ".gitignore" | ".gitattributes"
            | ".editorconfig" | ".env" => return Self::Shell,
            "package-lock.json" | ".eslintrc" | ".prettierrc" => return Self::Json,
            _ => {}
        }
        let Some((_, ext)) = lower_name.rsplit_once('.') else {
            return Self::Auto;
        };
        match ext {
            "rs" => Self::Rust,
            "ts" | "tsx" | "mts" | "cts" => Self::TypeScript,
            "js" | "jsx" | "mjs" | "cjs" => Self::JavaScript,
            "py" | "pyi" | "pyw" => Self::Python,
            "go" => Self::Go,
            "c" | "h" | "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" | "ino" => Self::CCpp,
            "json" | "jsonc" | "json5" => Self::Json,
            "toml" => Self::Toml,
            "yml" | "yaml" => Self::Yaml,
            "html" | "htm" | "xml" | "svg" | "xhtml" | "plist" | "csproj" | "xaml" => {
                Self::HtmlXml
            }
            "css" | "scss" | "sass" | "less" => Self::Css,
            "sql" | "ddl" | "dml" => Self::Sql,
            "sh" | "bash" | "zsh" | "fish" | "ksh" | "env" | "mk" => Self::Shell,
            "md" | "markdown" | "mdx" => Self::Markdown,
            "txt" | "log" | "csv" => Self::PlainText,
            _ => Self::Auto,
        }
    }
}

pub(crate) fn tokenize_language_line(
    line: &str,
    lang: SyntaxLanguage,
    colors: &SyntaxColors,
) -> Vec<(usize, usize, Color32)> {
    match lang {
        SyntaxLanguage::Auto => super::tokenize_auto_line(line, colors),
        SyntaxLanguage::Rust => tokenize_rust(line, colors),
        SyntaxLanguage::TypeScript => tokenize_js_ts(line, true, colors),
        SyntaxLanguage::JavaScript => tokenize_js_ts(line, false, colors),
        SyntaxLanguage::Python => tokenize_python(line, colors),
        SyntaxLanguage::Go => tokenize_go(line, colors),
        SyntaxLanguage::CCpp => tokenize_c_cpp(line, colors),
        SyntaxLanguage::Json => tokenize_json(line, colors),
        SyntaxLanguage::Toml => tokenize_toml(line, colors),
        SyntaxLanguage::Yaml => tokenize_yaml(line, colors),
        SyntaxLanguage::HtmlXml => tokenize_html_xml(line, colors),
        SyntaxLanguage::Css => tokenize_css(line, colors),
        SyntaxLanguage::Sql => tokenize_sql(line, colors),
        SyntaxLanguage::Shell => tokenize_shell(line, colors),
        SyntaxLanguage::Markdown => tokenize_markdown(line, colors),
        SyntaxLanguage::PlainText => {
            if line.is_empty() {
                Vec::new()
            } else {
                vec![(0, line.len(), colors.normal)]
            }
        }
    }
}

fn push_rust_non_ident(
    spans: &mut Vec<(usize, usize, Color32)>,
    last_was_ident: &mut bool,
    start: usize,
    end: usize,
    color: Color32,
) {
    if start >= end {
        return;
    }
    if *last_was_ident {
        spans.push((start, end, color));
        *last_was_ident = false;
    } else {
        push_span(spans, start, end, color);
    }
}

fn tokenize_rust(line: &str, colors: &SyntaxColors) -> Vec<(usize, usize, Color32)> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::with_capacity(16);
    let mut i = 0usize;
    let mut expect_fn = false;
    let mut last_was_ident = false;

    while i < len {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            let start = i;
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            push_rust_non_ident(&mut spans, &mut last_was_ident, start, i, colors.normal);
            continue;
        }
        if bytes[i..].starts_with(b"//") {
            push_rust_non_ident(&mut spans, &mut last_was_ident, i, len, colors.comment);
            break;
        }
        if bytes[i..].starts_with(b"/*") {
            let end = scan_block_comment_end(line, bytes, i + 2, b"*/");
            push_rust_non_ident(&mut spans, &mut last_was_ident, i, end, colors.comment);
            i = end;
            continue;
        }
        if bytes[i..].starts_with(b"#[") || bytes[i..].starts_with(b"#![") {
            let mut k = i + 2;
            while k < len && bytes[k] != b']' {
                k = step_char(line, k);
            }
            if k < len {
                k += 1;
            }
            push_rust_non_ident(&mut spans, &mut last_was_ident, i, k, colors.decorator);
            i = k;
            continue;
        }
        if let Some(end) = scan_rust_raw_string_end(line, bytes, i) {
            push_rust_non_ident(&mut spans, &mut last_was_ident, i, end, colors.string);
            i = end;
            expect_fn = false;
            continue;
        }
        if ((b == b'b' || b == b'c') && bytes.get(i + 1) == Some(&b'"'))
            || (b == b'b' && bytes.get(i + 1) == Some(&b'\''))
        {
            let end = scan_string_literal(line, bytes, i + 1);
            push_rust_non_ident(&mut spans, &mut last_was_ident, i, end, colors.string);
            i = end;
            expect_fn = false;
            continue;
        }
        if b == b'"' {
            let end = scan_string_literal(line, bytes, i);
            push_rust_non_ident(&mut spans, &mut last_was_ident, i, end, colors.string);
            i = end;
            expect_fn = false;
            continue;
        }
        if b == b'\'' {
            let (end, is_lifetime) = scan_char_or_lifetime_rust(line, bytes, i);
            let col = if is_lifetime {
                colors.decorator
            } else {
                colors.string
            };
            push_rust_non_ident(&mut spans, &mut last_was_ident, i, end, col);
            i = end;
            continue;
        }
        if b.is_ascii_digit() {
            let end = scan_number_end(bytes, i);
            push_rust_non_ident(&mut spans, &mut last_was_ident, i, end, colors.number);
            i = end;
            expect_fn = false;
            continue;
        }
        let ch = line[i..].chars().next().unwrap_or(' ');
        if ch.is_alphabetic() || b == b'_' {
            let start = i;
            i = scan_ident_end(line, bytes, i);
            let ident = &line[start..i];
            let col = if expect_fn {
                expect_fn = false;
                colors.function
            } else if bytes.get(i) == Some(&b'!') {
                i += 1;
                colors.decorator
            } else if is_rust_keyword(ident) {
                if ident == "fn" {
                    expect_fn = true;
                }
                colors.keyword
            } else if is_rust_builtin(ident) {
                colors.builtin
            } else if ident.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                colors.type_name
            } else {
                colors.normal
            };
            spans.push((start, i, col));
            last_was_ident = true;
            continue;
        }
        let end = step_char(line, i);
        push_rust_non_ident(&mut spans, &mut last_was_ident, i, end, colors.normal);
        expect_fn = false;
        i = end;
    }
    spans
}

fn tokenize_js_ts(line: &str, is_ts: bool, colors: &SyntaxColors) -> Vec<(usize, usize, Color32)> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::with_capacity(16);
    let mut i = 0usize;
    let mut expect_fn = false;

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
        if bytes[i..].starts_with(b"//") {
            push_span(&mut spans, i, len, colors.comment);
            break;
        }
        if bytes[i..].starts_with(b"/*") {
            let end = scan_block_comment_end(line, bytes, i + 2, b"*/");
            push_span(&mut spans, i, end, colors.comment);
            i = end;
            continue;
        }
        if b == b'@' {
            let end = scan_dotted_ident_end(bytes, i + 1);
            push_span(&mut spans, i, end, colors.decorator);
            i = end;
            continue;
        }
        if b == b'"' || b == b'\'' || b == b'`' {
            let end = scan_string_literal(line, bytes, i);
            push_span(&mut spans, i, end, colors.string);
            i = end;
            expect_fn = false;
            continue;
        }
        if b.is_ascii_digit() {
            let end = scan_number_end(bytes, i);
            push_span(&mut spans, i, end, colors.number);
            i = end;
            continue;
        }
        let ch = line[i..].chars().next().unwrap_or(' ');
        if ch.is_alphabetic() || b == b'_' || b == b'$' {
            let start = i;
            i = scan_js_ident_end(line, bytes, i);
            let ident = &line[start..i];
            let col = if expect_fn {
                expect_fn = false;
                colors.function
            } else if is_js_ts_keyword(ident, is_ts) {
                if ident == "function" {
                    expect_fn = true;
                }
                colors.keyword
            } else if is_js_ts_builtin(ident, is_ts) {
                colors.builtin
            } else if ident.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                colors.type_name
            } else {
                colors.normal
            };
            push_span(&mut spans, start, i, col);
            continue;
        }
        let end = step_char(line, i);
        push_span(&mut spans, i, end, colors.normal);
        expect_fn = false;
        i = end;
    }
    spans
}

fn tokenize_python(line: &str, colors: &SyntaxColors) -> Vec<(usize, usize, Color32)> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::with_capacity(16);
    let mut i = 0usize;
    let mut expect_fn = false;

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
        if b == b'@' {
            let end = scan_dotted_ident_end(bytes, i + 1);
            push_span(&mut spans, i, end, colors.decorator);
            i = end;
            continue;
        }
        if b == b'"' || b == b'\'' {
            let end = scan_string_literal(line, bytes, i);
            push_span(&mut spans, i, end, colors.string);
            i = end;
            expect_fn = false;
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
            if is_python_str_prefix(ident) && i < len && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let end = scan_string_literal(line, bytes, i);
                push_span(&mut spans, start, end, colors.string);
                i = end;
                expect_fn = false;
                continue;
            }
            let col = if expect_fn {
                expect_fn = false;
                colors.function
            } else if is_python_keyword(ident) {
                if ident == "def" {
                    expect_fn = true;
                }
                colors.keyword
            } else if is_python_builtin(ident) {
                colors.builtin
            } else if ident.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                colors.type_name
            } else {
                colors.normal
            };
            push_span(&mut spans, start, i, col);
            continue;
        }
        let end = step_char(line, i);
        push_span(&mut spans, i, end, colors.normal);
        expect_fn = false;
        i = end;
    }
    spans
}

fn tokenize_go(line: &str, colors: &SyntaxColors) -> Vec<(usize, usize, Color32)> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::with_capacity(16);
    let mut i = 0usize;
    let mut expect_fn = false;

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
        if bytes[i..].starts_with(b"//") {
            push_span(&mut spans, i, len, colors.comment);
            break;
        }
        if bytes[i..].starts_with(b"/*") {
            let end = scan_block_comment_end(line, bytes, i + 2, b"*/");
            push_span(&mut spans, i, end, colors.comment);
            i = end;
            continue;
        }
        if b == b'`' {
            let mut k = i + 1;
            while k < len && bytes[k] != b'`' {
                k = step_char(line, k);
            }
            let end = if k < len { k + 1 } else { len };
            push_span(&mut spans, i, end, colors.string);
            i = end;
            expect_fn = false;
            continue;
        }
        if b == b'"' || b == b'\'' {
            let end = scan_string_literal(line, bytes, i);
            push_span(&mut spans, i, end, colors.string);
            i = end;
            expect_fn = false;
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
            let col = if expect_fn {
                expect_fn = false;
                colors.function
            } else if is_go_keyword(ident) {
                if ident == "func" {
                    expect_fn = true;
                }
                colors.keyword
            } else if is_go_builtin(ident) {
                colors.builtin
            } else if ident.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                colors.type_name
            } else {
                colors.normal
            };
            push_span(&mut spans, start, i, col);
            continue;
        }
        let end = step_char(line, i);
        push_span(&mut spans, i, end, colors.normal);
        expect_fn = false;
        i = end;
    }
    spans
}

fn tokenize_c_cpp(line: &str, colors: &SyntaxColors) -> Vec<(usize, usize, Color32)> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::with_capacity(16);
    let mut i = 0usize;
    let mut after_include = false;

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
        if bytes[i..].starts_with(b"//") {
            push_span(&mut spans, i, len, colors.comment);
            break;
        }
        if bytes[i..].starts_with(b"/*") {
            let end = scan_block_comment_end(line, bytes, i + 2, b"*/");
            push_span(&mut spans, i, end, colors.comment);
            i = end;
            continue;
        }
        if b == b'#' {
            let mut dir_end = i + 1;
            while dir_end < len && bytes[dir_end].is_ascii_whitespace() {
                dir_end += 1;
            }
            let kw_start = dir_end;
            dir_end = scan_ident_end(line, bytes, dir_end);
            after_include = &line[kw_start..dir_end] == "include";
            push_span(&mut spans, i, dir_end, colors.decorator);
            i = dir_end;
            continue;
        }
        if after_include && b == b'<' {
            let mut k = i + 1;
            while k < len && bytes[k] != b'>' {
                k = step_char(line, k);
            }
            let end = if k < len { k + 1 } else { len };
            push_span(&mut spans, i, end, colors.string);
            i = end;
            after_include = false;
            continue;
        }
        if b == b'"' || b == b'\'' {
            let end = scan_string_literal(line, bytes, i);
            push_span(&mut spans, i, end, colors.string);
            i = end;
            after_include = false;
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
            let col = if is_c_cpp_keyword(ident) {
                colors.keyword
            } else if is_c_cpp_builtin(ident) {
                colors.builtin
            } else if ident.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                colors.type_name
            } else {
                colors.normal
            };
            push_span(&mut spans, start, i, col);
            continue;
        }
        let end = step_char(line, i);
        push_span(&mut spans, i, end, colors.normal);
        after_include = false;
        i = end;
    }
    spans
}

fn scan_js_ident_end(line: &str, bytes: &[u8], start: usize) -> usize {
    let len = bytes.len();
    let mut i = start;
    while i < len {
        let ch = line[i..].chars().next().unwrap_or(' ');
        if ch.is_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'$' {
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    if i == start && start < len {
        step_char(line, start)
    } else {
        i
    }
}

fn scan_dotted_ident_end(bytes: &[u8], mut k: usize) -> usize {
    while k < bytes.len()
        && (bytes[k].is_ascii_alphanumeric() || bytes[k] == b'_' || bytes[k] == b'.')
    {
        k += 1;
    }
    k
}

fn is_python_str_prefix(word: &str) -> bool {
    matches!(
        word,
        "r" | "R" | "f" | "F" | "b" | "B" | "u" | "U" | "fr" | "rf" | "br" | "rb" | "FR" | "RF"
            | "BR" | "RB" | "fR" | "Fr" | "rF" | "Rf" | "bR" | "Br" | "rB" | "Rb"
    )
}
