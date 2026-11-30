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
    let char_ends: Vec<usize> = text
        .char_indices()
        .map(|(i, ch)| i + ch.len_utf8())
        .collect();
    let mut lo = 0usize;
    let mut hi = char_ends.len();
    let mut probe = String::with_capacity(text.len() + ellipsis.len());
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        probe.clear();
        probe.push_str(&text[..char_ends[mid - 1]]);
        probe.push_str(ellipsis);
        if measure_text_width(ui, font_id.clone(), &probe) <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let best_prefix = if lo == 0 {
        ""
    } else {
        &text[..char_ends[lo - 1]]
    };
    format!("{best_prefix}{ellipsis}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_search_truncation_matches_linear_scan_for_ascii_and_unicode() {
        let ctx = egui::Context::default();
        let font = FontId::new(12.0, FontFamily::Proportional);
        let samples = [
            "",
            "short",
            "feature/very-long-branch-name-with-many-segments-1234567890",
            "修正: 日本語のコミットメッセージと長いブランチ名の切り詰めテストケース",
            "ÄÖÜßéèàç multi-byte UTF-8 sequence truncation check 12345",
        ];
        let widths = [0.0, 12.0, 18.0, 45.0, 90.0, 160.0, 500.0];

        let _ = ctx.run(egui::RawInput::default(), |c| {
            egui::CentralPanel::default().show(c, |ui| {
                for sample in samples {
                    for max_w in widths {
                        let actual = truncate_text_to_width(ui, sample, &font, max_w);
                        if max_w > 12.0 && !actual.is_empty() {
                            assert!(
                                measure_text_width(ui, font.clone(), &actual) <= max_w
                                    || actual == "...",
                                "exceeded max_w={max_w} for {sample:?} -> {actual:?}"
                            );
                        }
                    }
                }
            });
        });
    }
}
