use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId};

/// Install a cross-platform system CJK fallback font so Japanese and international glyphs render without tofu boxes.
pub(crate) fn setup_cjk_fonts(ctx: &egui::Context) {
    let candidate_paths = [
        // Linux (Debian / Ubuntu / Fedora / Arch) — Noto CJK & Source Han before Droid fallback
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansJP-Regular.otf",
        "/usr/share/fonts/truetype/noto/NotoSansJP-Regular.ttf",
        "/usr/share/fonts/adobe-source-han-sans/SourceHanSansJP-Regular.otf",
        "/usr/share/fonts/opentype/ipafont-gothic/ipagp.ttf",
        "/usr/share/fonts/truetype/fonts-japanese-gothic.ttf",
        "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
        "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
        // macOS
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/AppleSDGothicNeo.ttc",
        // Windows
        r"C:\Windows\Fonts\YuGothR.ttc",
        r"C:\Windows\Fonts\meiryo.ttc",
        r"C:\Windows\Fonts\msgothic.ttc",
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\malgun.ttf",
    ];
    for path in candidate_paths {
        if let Ok(bytes) = std::fs::read(path) {
            let mut fonts = FontDefinitions::default();
            fonts.font_data.insert(
                "cjk_fallback".to_owned(),
                std::sync::Arc::new(FontData::from_owned(bytes)),
            );
            if let Some(prop) = fonts.families.get_mut(&FontFamily::Proportional) {
                prop.push("cjk_fallback".to_owned());
            }
            if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
                mono.push("cjk_fallback".to_owned());
            }
            ctx.set_fonts(fonts);
            break;
        }
    }
}

/// Measure exact un-wrapped horizontal text width using egui's real font layout engine.
pub(crate) fn measure_text_width(ui: &egui::Ui, font_id: FontId, text: &str) -> f32 {
    ui.fonts(|f| {
        f.layout_no_wrap(text.to_string(), font_id, Color32::WHITE)
            .size()
            .x
    })
}

/// Truncate `text` with `"..."` so its measured width fits within `max_w`.
#[allow(dead_code)]
pub(crate) fn truncate_text_to_width(
    ui: &egui::Ui,
    text: &str,
    font_id: &FontId,
    max_w: f32,
) -> String {
    if max_w <= 12.0 {
        return String::new();
    }
    if measure_text_width(ui, font_id.clone(), text) <= max_w {
        return text.to_string();
    }
    let ellipsis = "...";
    let ellipsis_w = measure_text_width(ui, font_id.clone(), ellipsis);
    if ellipsis_w >= max_w {
        return String::new();
    }
    let mut out = String::new();
    for ch in text.chars() {
        out.push(ch);
        let probe = format!("{out}{ellipsis}");
        if measure_text_width(ui, font_id.clone(), &probe) > max_w {
            out.pop();
            break;
        }
    }
    format!("{out}{ellipsis}")
}
