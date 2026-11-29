use cg_core::{HostingProviderKind, ThemePalette};
use eframe::egui::Color32;

pub(crate) use super::to_color32;
use super::to_rgba;

#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub(crate) struct SyntaxColors {
    pub(crate) normal: Color32,
    pub(crate) keyword: Color32,
    pub(crate) function: Color32,
    pub(crate) builtin: Color32,
    pub(crate) string: Color32,
    pub(crate) number: Color32,
    pub(crate) comment: Color32,
    pub(crate) decorator: Color32,
    pub(crate) type_name: Color32,
    pub(crate) gutter_bg: Color32,
    pub(crate) code_bg: Color32,
    pub(crate) indent_guide: Color32,
}

#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub(crate) struct ConflictColors {
    pub(crate) ours_bg: Color32,
    pub(crate) ours_border: Color32,
    pub(crate) theirs_bg: Color32,
    pub(crate) theirs_border: Color32,
    pub(crate) both_bg: Color32,
    pub(crate) unresolved_bg: Color32,
    pub(crate) unresolved_border: Color32,
    pub(crate) resolved_bg: Color32,
    pub(crate) resolved_border: Color32,
    pub(crate) base_bg: Color32,
    pub(crate) active_line_bg: Color32,
    pub(crate) sel_bg: Color32,
    pub(crate) ribbon_unresolved_alpha: u8,
    pub(crate) ribbon_resolved_alpha: u8,
}

#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub(crate) struct BadgeColors {
    pub(crate) verified_bg: Color32,
    pub(crate) info_bg: Color32,
    pub(crate) warning_bg: Color32,
    pub(crate) error_bg: Color32,
    pub(crate) mint_bg: Color32,
    pub(crate) draft_bg: Color32,
    pub(crate) merged_bg: Color32,
}

pub(crate) fn syntax_colors(palette: &ThemePalette) -> SyntaxColors {
    SyntaxColors {
        normal: to_color32(palette.syntax.normal),
        keyword: to_color32(palette.syntax.keyword),
        function: to_color32(palette.syntax.function),
        builtin: to_color32(palette.syntax.builtin),
        string: to_color32(palette.syntax.string),
        number: to_color32(palette.syntax.number),
        comment: to_color32(palette.syntax.comment),
        decorator: to_color32(palette.syntax.decorator),
        type_name: to_color32(palette.syntax.type_name),
        gutter_bg: to_color32(palette.bg_gutter),
        code_bg: to_color32(palette.bg_code),
        indent_guide: indent_guide_color(palette),
    }
}

pub(crate) fn panel_border_color(palette: &ThemePalette) -> Color32 {
    to_color32(palette.border_subtle)
}

pub(crate) fn dock_header_bg(palette: &ThemePalette) -> Color32 {
    to_color32(palette.bg_header)
}

pub(crate) fn indent_guide_color(palette: &ThemePalette) -> Color32 {
    to_rgba(palette.indent_guide_rgb, palette.indent_guide_alpha)
}

pub(crate) fn diff_mod_bg(palette: &ThemePalette) -> Color32 {
    to_color32(palette.diff_mod_bg)
}

pub(crate) fn diff_del_word_bg(palette: &ThemePalette) -> Color32 {
    to_color32(palette.diff_del_word_bg)
}

pub(crate) fn diff_add_word_bg(palette: &ThemePalette) -> Color32 {
    to_color32(palette.diff_add_word_bg)
}

#[allow(dead_code)]
pub(crate) fn diff_hidden_ctx_bg(palette: &ThemePalette) -> Color32 {
    to_color32(palette.diff_hidden_ctx_bg)
}

pub(crate) fn overlay_pill_bg(palette: &ThemePalette) -> Color32 {
    to_rgba(palette.overlay_pill_bg, 230)
}

pub(crate) fn on_dark_badge(palette: &ThemePalette) -> Color32 {
    to_color32(palette.on_dark_badge)
}

pub(crate) fn provider_color(palette: &ThemePalette, kind: HostingProviderKind) -> Color32 {
    to_color32(palette.provider_color(kind))
}

#[allow(dead_code)]
pub(crate) fn deepgit_heat_color(palette: &ThemePalette, age_ratio: f32) -> Color32 {
    to_color32(palette.deepgit_heat_color(age_ratio))
}

#[allow(dead_code)]
pub(crate) fn conflict_colors(palette: &ThemePalette) -> ConflictColors {
    ConflictColors {
        ours_bg: to_color32(palette.conflict.ours_bg),
        ours_border: to_color32(palette.conflict.ours_border),
        theirs_bg: to_color32(palette.conflict.theirs_bg),
        theirs_border: to_color32(palette.conflict.theirs_border),
        both_bg: to_color32(palette.conflict.both_bg),
        unresolved_bg: to_color32(palette.conflict.unresolved_bg),
        unresolved_border: to_color32(palette.conflict.unresolved_border),
        resolved_bg: to_color32(palette.conflict.resolved_bg),
        resolved_border: to_color32(palette.conflict.resolved_border),
        base_bg: to_color32(palette.conflict.base_bg),
        active_line_bg: to_color32(palette.conflict.active_line_bg),
        sel_bg: to_color32(palette.conflict.sel_bg),
        ribbon_unresolved_alpha: palette.conflict.ribbon_unresolved_alpha,
        ribbon_resolved_alpha: palette.conflict.ribbon_resolved_alpha,
    }
}

#[allow(dead_code)]
pub(crate) fn badge_colors(palette: &ThemePalette) -> BadgeColors {
    BadgeColors {
        verified_bg: to_color32(palette.badge_verified_bg),
        info_bg: to_color32(palette.badge_info_bg),
        warning_bg: to_color32(palette.badge_warning_bg),
        error_bg: to_color32(palette.badge_error_bg),
        mint_bg: to_color32(palette.badge_mint_bg),
        draft_bg: to_color32(palette.badge_draft_bg),
        merged_bg: to_color32(palette.badge_merged_bg),
    }
}

pub(crate) const fn transparent() -> Color32 {
    Color32::TRANSPARENT
}

pub(crate) fn on_accent(palette: &ThemePalette) -> Color32 {
    to_color32(palette.on_accent)
}

pub(crate) fn hover_row_bg(palette: &ThemePalette) -> Color32 {
    to_color32(palette.hover_bg)
}

pub(crate) fn selection_row_bg(palette: &ThemePalette) -> Color32 {
    to_color32(palette.selection_bg)
}

pub(crate) fn conflict_marker_bg(palette: &ThemePalette) -> Color32 {
    to_color32(palette.conflict.unresolved_bg).gamma_multiply(1.1)
}

pub(crate) fn conflict_ribbon_fill(palette: &ThemePalette, is_unresolved: bool) -> Color32 {
    if is_unresolved {
        to_rgba(
            palette.accent_rose,
            palette.conflict.ribbon_unresolved_alpha.min(115),
        )
    } else {
        to_rgba(
            palette.accent_mint,
            palette.conflict.ribbon_resolved_alpha.min(105),
        )
    }
}

pub(crate) fn conflict_ribbon_border(palette: &ThemePalette, is_unresolved: bool) -> Color32 {
    if is_unresolved {
        to_color32(palette.conflict.unresolved_border)
    } else {
        to_color32(palette.conflict.resolved_border)
    }
}

pub(crate) fn conflict_ribbon_hover(palette: &ThemePalette) -> Color32 {
    to_rgba(palette.on_dark_badge, 140)
}

pub(crate) fn subtle_pill_bg(palette: &ThemePalette) -> Color32 {
    to_color32(palette.overlay_pill_bg)
}

pub(crate) fn pref_category_color(palette: &ThemePalette, cat_id: &str) -> Color32 {
    match cat_id {
        "general" => to_color32(palette.accent),
        "git" => to_color32(palette.accent_mint),
        "diff" => to_color32(palette.accent_amber),
        "ai" => to_color32(palette.accent_indigo),
        _ => to_color32(palette.lane_color(7)),
    }
}
