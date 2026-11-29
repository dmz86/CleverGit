use super::guides::paint_indent_guides;
use super::{
    SyntaxLanguage, search_match_bg, syntax_highlight_layout_job_for_lang,
    syntax_highlight_layout_job_for_path, syntax_highlight_line_job_with_matches,
    syntax_highlight_spans_for_lang,
};
use crate::theme::palette::syntax_colors;
use cg_core::ThemePalette;
use eframe::egui::{self, FontFamily, FontId, Pos2, Rect, Vec2};

#[test]
fn test_syntax_language_from_path_all_variants() {
    assert_eq!(SyntaxLanguage::from_path("src/main.RS"), SyntaxLanguage::Rust);
    assert_eq!(SyntaxLanguage::from_path("app.tsx"), SyntaxLanguage::TypeScript);
    assert_eq!(SyntaxLanguage::from_path("index.mjs"), SyntaxLanguage::JavaScript);
    assert_eq!(SyntaxLanguage::from_path("script.py"), SyntaxLanguage::Python);
    assert_eq!(SyntaxLanguage::from_path("server/main.go"), SyntaxLanguage::Go);
    assert_eq!(SyntaxLanguage::from_path("include/vec.hpp"), SyntaxLanguage::CCpp);
    assert_eq!(SyntaxLanguage::from_path("package.json"), SyntaxLanguage::Json);
    assert_eq!(SyntaxLanguage::from_path("Cargo.lock"), SyntaxLanguage::Toml);
    assert_eq!(SyntaxLanguage::from_path(".github/ci.yml"), SyntaxLanguage::Yaml);
    assert_eq!(SyntaxLanguage::from_path("assets/icon.svg"), SyntaxLanguage::HtmlXml);
    assert_eq!(SyntaxLanguage::from_path("styles/app.scss"), SyntaxLanguage::Css);
    assert_eq!(SyntaxLanguage::from_path("migrations/01.sql"), SyntaxLanguage::Sql);
    assert_eq!(SyntaxLanguage::from_path("Makefile"), SyntaxLanguage::Shell);
    assert_eq!(SyntaxLanguage::from_path(".gitignore"), SyntaxLanguage::Shell);
    assert_eq!(SyntaxLanguage::from_path("README.md"), SyntaxLanguage::Markdown);
    assert_eq!(SyntaxLanguage::from_path("notes.txt"), SyntaxLanguage::PlainText);
    assert_eq!(SyntaxLanguage::from_path("file.unknownext"), SyntaxLanguage::Auto);
}

#[test]
fn test_hash_token_disambiguation_c_css_markdown_python() {
    let palette = ThemePalette::dark();
    let colors = syntax_colors(&palette);

    let cpp_line = "#include <vector>";
    let cpp_spans = syntax_highlight_spans_for_lang(cpp_line, SyntaxLanguage::CCpp, &palette);
    assert!(
        cpp_spans.iter().any(|&(s, e, c)| &cpp_line[s..e] == "#include" && c == colors.decorator),
        "C/C++ #include must be decorator, got {cpp_spans:?}"
    );
    assert!(
        cpp_spans.iter().any(|&(s, e, c)| &cpp_line[s..e] == "<vector>" && c == colors.string)
    );

    let css_line = "color: #38BDF8;";
    let css_spans = syntax_highlight_spans_for_lang(css_line, SyntaxLanguage::Css, &palette);
    assert!(
        css_spans.iter().any(|&(s, e, c)| &css_line[s..e] == "#38BDF8" && c == colors.number),
        "CSS hex color must be number, not comment"
    );
    assert!(
        css_spans.iter().any(|&(s, e, c)| &css_line[s..e] == "color" && c == colors.function)
    );

    let md_line = "## Heading Title";
    let md_spans = syntax_highlight_spans_for_lang(md_line, SyntaxLanguage::Markdown, &palette);
    assert!(
        md_spans.iter().any(|&(s, e, c)| &md_line[s..e] == "## Heading Title" && c == colors.keyword),
        "Markdown heading must be keyword, not comment"
    );

    let py_line = "x = 1 # real comment";
    let py_spans = syntax_highlight_spans_for_lang(py_line, SyntaxLanguage::Python, &palette);
    assert!(
        py_spans.iter().any(|&(s, e, c)| &py_line[s..e] == "# real comment" && c == colors.comment)
    );
}

#[test]
fn test_rust_raw_strings_lifetimes_macros_and_attributes() {
    let palette = ThemePalette::dark();
    let colors = syntax_colors(&palette);
    let line = r##"#[inline] fn foo<'a>(def: &'a str) { let s = r#"hi "rust""#; println!("ok"); }"##;
    let spans = syntax_highlight_spans_for_lang(line, SyntaxLanguage::Rust, &palette);

    assert!(spans.iter().any(|&(s, e, c)| &line[s..e] == "#[inline]" && c == colors.decorator));
    assert!(spans.iter().any(|&(s, e, c)| &line[s..e] == "fn" && c == colors.keyword));
    assert!(spans.iter().any(|&(s, e, c)| &line[s..e] == "foo" && c == colors.function));
    assert!(spans.iter().any(|&(s, e, c)| &line[s..e] == "'a" && c == colors.decorator));
    assert!(spans.iter().any(|&(s, e, c)| &line[s..e] == "def" && c == colors.normal));
    assert!(spans.iter().any(|&(s, e, c)| &line[s..e] == r##"r#"hi "rust""#"## && c == colors.string));
    assert!(spans.iter().any(|&(s, e, c)| &line[s..e] == "println!" && c == colors.decorator));
}

#[test]
fn test_all_languages_utf8_safety_and_specific_tokens() {
    let palette = ThemePalette::light();
    let colors = syntax_colors(&palette);
    let samples = [
        (SyntaxLanguage::TypeScript, "const x = `hi \\\\u{1F980} \u{1F980}`; @Inject()"),
        (SyntaxLanguage::JavaScript, "export function run() { return `\\\u{00E0}`; }"),
        (SyntaxLanguage::Python, "f\"\\\u{00E0} {x}\" + \"\"\"doc\\\u{1F980}\"\"\" # comment"),
        (SyntaxLanguage::Go, "func main() { s := `raw \\\u{00E0}`; make([]int, 2) }"),
        (SyntaxLanguage::Json, "{\"key\": \"val\\\u{1F980}\", \"ok\": true, \"n\": -12.5}"),
        (SyntaxLanguage::Toml, "[package]\nname = \"cg\""),
        (SyntaxLanguage::Yaml, "---\n- key: true # note"),
        (SyntaxLanguage::HtmlXml, "<!-- hi --> <div class=\"a\\\u{1F980}\">"),
        (SyntaxLanguage::Sql, "select id FROM users WHERE name = 'a' -- c"),
        (SyntaxLanguage::Shell, "export PATH=\"$HOME/${BIN}\" # sh"),
        (SyntaxLanguage::Markdown, "See `code` and **bold** at [docs](url)"),
        (SyntaxLanguage::PlainText, "plain \\\u{00E0} \u{1F980} text"),
    ];
    for (lang, text) in samples {
        for line in text.split('\n') {
            let spans = syntax_highlight_spans_for_lang(line, lang, &palette);
            for (s, e, _) in spans {
                assert!(line.is_char_boundary(s) && line.is_char_boundary(e) && s <= e);
            }
        }
        let job = syntax_highlight_layout_job_for_lang(
            text,
            lang,
            FontId::new(12.0, FontFamily::Monospace),
            &palette,
            Some(20.0),
        );
        assert_eq!(job.text, text);
    }

    let sql_spans =
        syntax_highlight_spans_for_lang("select * from t", SyntaxLanguage::Sql, &palette);
    assert!(sql_spans.iter().any(|&(s, e, c)| &"select * from t"[s..e] == "select" && c == colors.keyword));
    assert!(sql_spans.iter().any(|&(s, e, c)| &"select * from t"[s..e] == "from" && c == colors.keyword));

    let path_job = syntax_highlight_layout_job_for_path(
        "fn ok() {}",
        "src/lib.rs",
        FontId::new(12.0, FontFamily::Monospace),
        &palette,
    );
    assert_eq!(path_job.text, "fn ok() {}");
}

#[test]
fn test_search_match_highlights_in_layout_job() {
    let palette = ThemePalette::dark();
    let line = "let alpha = alpha_two;";
    let font = FontId::new(12.0, FontFamily::Monospace);
    let matches = [(4, 9, true), (12, 17, false)];
    let job = syntax_highlight_line_job_with_matches(
        line,
        SyntaxLanguage::Rust,
        font,
        &palette,
        Some(20.0),
        &matches,
    );
    let active_bg = search_match_bg(&palette, true);
    let other_bg = search_match_bg(&palette, false);
    assert!(job.sections.iter().any(|s| s.format.background == active_bg));
    assert!(job.sections.iter().any(|s| s.format.background == other_bg));
    assert!(job.sections.iter().all(|s| s.format.line_height == Some(20.0)));
}

#[test]
fn test_paint_indent_guides_every_four_columns() {
    let ctx = egui::Context::default();
    let palette = ThemePalette::dark();

    let count_lines = |line: &str| -> usize {
        let mut shapes_count = 0usize;
        let out = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(300.0, 20.0));
                let painter = ui.painter_at(rect);
                paint_indent_guides(&painter, 10.0, 0.0, 20.0, line, 7.2, &palette);
            });
        });
        for c in &out.shapes {
            if matches!(c.shape, egui::epaint::Shape::LineSegment { .. }) {
                shapes_count += 1;
            }
        }
        shapes_count
    };

    assert_eq!(count_lines("no_indent"), 0);
    assert_eq!(count_lines("  two_spaces"), 0);
    assert_eq!(count_lines("    four_spaces"), 1);
    assert_eq!(count_lines("        eight_spaces"), 2);
    assert_eq!(count_lines("\t\t\tthree_tabs"), 3);
}

#[test]
fn test_js_dollar_yaml_utf8_and_minified_lines_never_hang() {
    let palette = ThemePalette::dark();
    let font = FontId::new(12.0, FontFamily::Monospace);

    let js = "const $el = $scope.obs$; function $init($arg) { return $el + $arg; }";
    let js_spans = syntax_highlight_spans_for_lang(js, SyntaxLanguage::JavaScript, &palette);
    assert_eq!(js_spans.last().map(|s| s.1), Some(js.len()));
    let ts_spans = syntax_highlight_spans_for_lang(js, SyntaxLanguage::TypeScript, &palette);
    assert_eq!(ts_spans.last().map(|s| s.1), Some(js.len()));

    let yaml = "città: è_valido\n日本語: テスト";
    for line in yaml.lines() {
        let ys = syntax_highlight_spans_for_lang(line, SyntaxLanguage::Yaml, &palette);
        assert_eq!(ys.last().map(|s| s.1), Some(line.len()));
    }

    let minified = "var $a=1;".repeat(25_000);
    let min_spans = syntax_highlight_spans_for_lang(&minified, SyntaxLanguage::JavaScript, &palette);
    assert_eq!(min_spans.len(), 1);
    assert_eq!(min_spans[0].1, minified.len());

    let job = syntax_highlight_line_job_with_matches(
        &minified,
        SyntaxLanguage::JavaScript,
        font,
        &palette,
        Some(20.0),
        &[],
    );
    assert!(job.text.len() <= super::MAX_RENDER_LINE_BYTES + 64);
    assert!(job.text.contains("[+"));
}
