use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::Result;
use regex::Regex;
use serde::{Deserialize, Serialize};

pub mod extensions;
pub use extensions::*;
pub mod i18n;
pub use i18n::*;
pub mod keyring_vault;
pub use keyring_vault::{
    AI_API_KEY_ACCOUNT, JIRA_API_TOKEN_ACCOUNT, KEYRING_SERVICE, MemorySecretStore, OsKeyringStore,
    SecretStore, ci_connector_account_key,
};

/// The Three Main Window Styles of SmartGit (`Working Tree`, `Log`, `Standard`) plus specialized tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WindowPerspective {
    /// `wndGit` — File-Centric Working Tree Window (Repositories/Directories Tree, Split Files Table, Commit Pane, Side-by-Side Changes, Journal)
    #[default]
    WorkingTree,
    /// `wndLog` — Commit-Centric Log Window (Full Commit DAG Graph, Ref Grouping, Interactive History & Commit Inspector)
    LogGraph,
    /// `wndStd` — All-in-One Standard Window (Tabbed repositories, simplified local changes & graph navigation)
    Standard,
    /// `wndConflictSolver` — 3-Way Merge & Conflict Solver (`Ours` | `Merged` | `Theirs` + `Base`)
    ConflictSolver,
    /// `wndDeepgit` + `wndAnnotate` — Code Archaeology (Line History, Blame Heat-Map & Code Movement Origin)
    DeepGit,
    /// Hosting & DevOps — Pull Requests, Merge Requests, Review Comments & CI Status
    Hosting,
}

impl WindowPerspective {
    pub fn all() -> &'static [WindowPerspective] {
        &[
            Self::WorkingTree,
            Self::LogGraph,
            Self::Standard,
            Self::ConflictSolver,
            Self::DeepGit,
            Self::Hosting,
        ]
    }

    pub fn three_window_styles() -> &'static [WindowPerspective] {
        &[Self::WorkingTree, Self::LogGraph, Self::Standard]
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::WorkingTree => "Working Tree",
            Self::LogGraph => "Log Window",
            Self::Standard => "Standard Window",
            Self::ConflictSolver => "Conflict Solver",
            Self::DeepGit => "DeepGit & Blame",
            Self::Hosting => "Pull Requests & CI",
        }
    }

    pub fn localized_label(&self, tr: &'static I18n) -> &'static str {
        match self {
            Self::WorkingTree => tr.persp_working_tree,
            Self::LogGraph => tr.persp_log_window,
            Self::Standard => tr.persp_standard_window,
            Self::ConflictSolver => tr.persp_conflict_solver,
            Self::DeepGit => tr.persp_deepgit_blame,
            Self::Hosting => tr.persp_pull_requests,
        }
    }

    pub fn shortcut_hint(&self) -> &'static str {
        match self {
            Self::WorkingTree => "Alt+1",
            Self::LogGraph => "Alt+2",
            Self::Standard => "Alt+3",
            Self::ConflictSolver => "Alt+4",
            Self::DeepGit => "Alt+5",
            Self::Hosting => "Alt+6",
        }
    }
}

/// Filter bar state for the `Files` view in the Working Tree Window.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileFilterConfig {
    #[serde(default)]
    pub search_query: String,
    #[serde(default)]
    pub use_regex: bool,
    /// Include files from subdirectories of the selected folder
    #[serde(default = "default_true")]
    pub recursive: bool,
    /// Show modified/deleted files in Working Tree
    #[serde(default = "default_true")]
    pub show_modified: bool,
    /// Show staged files in Index
    #[serde(default = "default_true")]
    pub show_staged: bool,
    /// Show tracked unchanged files (`Unchanged` state as in SmartGit screenshot)
    #[serde(default = "default_true")]
    pub show_unchanged: bool,
    /// Show untracked (`?`) files
    #[serde(default = "default_true")]
    pub show_untracked: bool,
    /// Split Working Tree (top table) and Index/Staged (bottom table) inside the Files view
    #[serde(default = "default_true")]
    pub split_staged_table: bool,
}

impl Default for FileFilterConfig {
    fn default() -> Self {
        Self {
            search_query: String::new(),
            use_regex: false,
            recursive: true,
            show_modified: true,
            show_staged: true,
            show_unchanged: true,
            show_untracked: true,
            split_staged_table: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CompiledFileFilter {
    query_lower: String,
    regex: Option<Regex>,
    regex_valid: bool,
    is_empty: bool,
}

impl CompiledFileFilter {
    pub fn compile(search_query: &str, use_regex: bool) -> Self {
        let q = search_query.trim();
        if q.is_empty() {
            return Self {
                query_lower: String::new(),
                regex: None,
                regex_valid: true,
                is_empty: true,
            };
        }
        if use_regex {
            match Regex::new(q) {
                Ok(re) => Self {
                    query_lower: String::new(),
                    regex: Some(re),
                    regex_valid: true,
                    is_empty: false,
                },
                Err(_) => Self {
                    query_lower: q.to_lowercase(),
                    regex: None,
                    regex_valid: false,
                    is_empty: false,
                },
            }
        } else {
            Self {
                query_lower: q.to_lowercase(),
                regex: None,
                regex_valid: true,
                is_empty: false,
            }
        }
    }

    pub fn matches(&self, path: &str) -> bool {
        if self.is_empty {
            return true;
        }
        if let Some(ref re) = self.regex {
            return re.is_match(path);
        }
        path.to_lowercase().contains(&self.query_lower)
    }

    pub fn is_valid_regex(&self) -> bool {
        self.regex_valid
    }
}

impl FileFilterConfig {
    pub fn compile_matcher(&self) -> CompiledFileFilter {
        CompiledFileFilter::compile(&self.search_query, self.use_regex)
    }

    pub fn matches_query(&self, path: &str) -> bool {
        self.compile_matcher().matches(path)
    }
}

/// RGB Color tuple usable across core/graph/UI crates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RgbColor(pub u8, pub u8, pub u8);

impl RgbColor {
    pub const fn from_hex(hex: u32) -> Self {
        Self(
            ((hex >> 16) & 0xFF) as u8,
            ((hex >> 8) & 0xFF) as u8,
            (hex & 0xFF) as u8,
        )
    }

    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
        let mix = |a: u8, b: u8| -> u8 {
            ((a as f32) + ((b as f32) - (a as f32)) * t)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Self(mix(self.0, other.0), mix(self.1, other.1), mix(self.2, other.2))
    }

    /// WCAG 2.1 relative luminance in `[0.0, 1.0]`.
    pub fn relative_luminance(self) -> f32 {
        fn channel(c: u8) -> f32 {
            let s = c as f32 / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * channel(self.0) + 0.7152 * channel(self.1) + 0.0722 * channel(self.2)
    }

    /// WCAG 2.1 contrast ratio in `[1.0, 21.0]`.
    pub fn contrast_ratio(self, other: Self) -> f32 {
        let l1 = self.relative_luminance();
        let l2 = other.relative_luminance();
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }
}

/// Syntax highlighting token palette (JetBrains Islands Dark / Darcula and Light).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyntaxPalette {
    pub normal: RgbColor,
    pub keyword: RgbColor,
    pub function: RgbColor,
    pub builtin: RgbColor,
    pub string: RgbColor,
    pub number: RgbColor,
    pub comment: RgbColor,
    pub decorator: RgbColor,
    pub type_name: RgbColor,
}

/// Semantic 3-Way Conflict Solver pane, block, and Bézier ribbon tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConflictPalette {
    pub ours_bg: RgbColor,
    pub ours_border: RgbColor,
    pub theirs_bg: RgbColor,
    pub theirs_border: RgbColor,
    pub both_bg: RgbColor,
    pub unresolved_bg: RgbColor,
    pub unresolved_border: RgbColor,
    pub resolved_bg: RgbColor,
    pub resolved_border: RgbColor,
    pub base_bg: RgbColor,
    pub active_line_bg: RgbColor,
    pub sel_bg: RgbColor,
    pub ribbon_unresolved_alpha: u8,
    pub ribbon_resolved_alpha: u8,
}

/// Hosting provider brand colors for vector badges and pills.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderPalette {
    pub github: RgbColor,
    pub gitlab: RgbColor,
    pub bitbucket: RgbColor,
    pub gitea: RgbColor,
    pub codeberg: RgbColor,
    pub self_hosted: RgbColor,
}

/// Obsidian Studio palette + 16-lane DAG connector colors and semantic UI/diff/syntax/conflict tokens.
#[derive(Debug, Clone)]
pub struct ThemePalette {
    pub dark_mode: bool,
    /// `graph.connector.1` .. `graph.connector.16`
    pub graph_lanes: [RgbColor; 16],
    /// `graph.dot.wtIndexModified` (#F2B63D)
    pub wt_index_modified: RgbColor,
    /// `graph.dot.wtIndexUnmodified` (#3EEF5B)
    pub wt_index_unmodified: RgbColor,
    /// `graph.dot.bisectGood` (#80C080)
    pub bisect_good: RgbColor,
    /// `graph.dot.bisectBad` (#C08080)
    pub bisect_bad: RgbColor,
    /// `graph.connector.ahead`
    pub ahead_color: RgbColor,
    /// `graph.connector.behind`
    pub behind_color: RgbColor,
    /// `dg.confidence.high` / `low` / `none`
    pub dg_confidence_high: RgbColor,
    pub dg_confidence_low: RgbColor,
    pub dg_confidence_none: RgbColor,
    /// Surface, border, and selection colors
    pub bg_primary: RgbColor,
    pub bg_secondary: RgbColor,
    pub bg_elevated: RgbColor,
    pub bg_recessed: RgbColor,
    pub bg_rail: RgbColor,
    pub bg_header: RgbColor,
    pub bg_code: RgbColor,
    pub bg_gutter: RgbColor,
    pub border_subtle: RgbColor,
    pub border_strong: RgbColor,
    pub selection_bg: RgbColor,
    pub hover_bg: RgbColor,
    pub overlay_pill_bg: RgbColor,
    /// Brand & semantic accents
    pub accent: RgbColor,
    pub accent_mint: RgbColor,
    pub accent_indigo: RgbColor,
    pub accent_amber: RgbColor,
    pub accent_rose: RgbColor,
    /// Typography colors
    pub text_primary: RgbColor,
    pub text_muted: RgbColor,
    pub on_accent: RgbColor,
    pub on_dark_badge: RgbColor,
    /// Badge / status pill backgrounds
    pub badge_verified_bg: RgbColor,
    pub badge_info_bg: RgbColor,
    pub badge_warning_bg: RgbColor,
    pub badge_error_bg: RgbColor,
    pub badge_mint_bg: RgbColor,
    pub badge_draft_bg: RgbColor,
    pub badge_merged_bg: RgbColor,
    /// Diff & indent guide colors
    pub diff_add_bg: RgbColor,
    pub diff_del_bg: RgbColor,
    pub diff_add_fg: RgbColor,
    pub diff_del_fg: RgbColor,
    pub diff_mod_bg: RgbColor,
    pub diff_add_word_bg: RgbColor,
    pub diff_del_word_bg: RgbColor,
    pub diff_hidden_ctx_bg: RgbColor,
    pub indent_guide_rgb: RgbColor,
    pub indent_guide_alpha: u8,
    /// DeepGit age heat-map stops (hot = newest -> mid -> cold = oldest)
    pub heatmap_hot: RgbColor,
    pub heatmap_mid: RgbColor,
    pub heatmap_cold: RgbColor,
    /// Conflict Solver & Syntax & Provider sub-palettes
    pub conflict: ConflictPalette,
    pub syntax: SyntaxPalette,
    pub providers: ProviderPalette,
}

impl ThemePalette {
    /// CleverGit 2.0 "Obsidian Studio" Dark Theme palette.
    pub fn dark() -> Self {
        Self {
            dark_mode: true,
            graph_lanes: [
                RgbColor::from_hex(0xD99077), // graph.connector.1
                RgbColor::from_hex(0xCC9670), // graph.connector.2
                RgbColor::from_hex(0xCCA970), // graph.connector.3
                RgbColor::from_hex(0xB3A562), // graph.connector.4
                RgbColor::from_hex(0x99A65B), // graph.connector.5
                RgbColor::from_hex(0x74A65B), // graph.connector.6
                RgbColor::from_hex(0x5BA687), // graph.connector.7
                RgbColor::from_hex(0x5BA0A6), // graph.connector.8
                RgbColor::from_hex(0x7EBAE6), // graph.connector.9
                RgbColor::from_hex(0x94B8FF), // graph.connector.10
                RgbColor::from_hex(0xBBB5FF), // graph.connector.11
                RgbColor::from_hex(0xD1A3FF), // graph.connector.12
                RgbColor::from_hex(0xC877D9), // graph.connector.13
                RgbColor::from_hex(0xCC70BD), // graph.connector.14
                RgbColor::from_hex(0xE67EB2), // graph.connector.15
                RgbColor::from_hex(0xE67E87), // graph.connector.16
            ],
            wt_index_modified: RgbColor::from_hex(0xF59E0B),
            wt_index_unmodified: RgbColor::from_hex(0x34D399),
            bisect_good: RgbColor::from_hex(0x34D399),
            bisect_bad: RgbColor::from_hex(0xF43F5E),
            ahead_color: RgbColor::from_hex(0xF59E0B),
            behind_color: RgbColor::from_hex(0x34D399),
            dg_confidence_high: RgbColor::from_hex(0x34D399),
            dg_confidence_low: RgbColor::from_hex(0xF43F5E),
            dg_confidence_none: RgbColor::from_hex(0x8B949E),
            bg_primary: RgbColor::from_hex(0x131720),
            bg_secondary: RgbColor::from_hex(0x161B26),
            bg_elevated: RgbColor::from_hex(0x1A1F2B),
            bg_recessed: RgbColor::from_hex(0x11151E),
            bg_rail: RgbColor::from_hex(0x131720),
            bg_header: RgbColor::from_hex(0x161B26),
            bg_code: RgbColor::from_hex(0x1E1F22),
            bg_gutter: RgbColor::from_hex(0x1A1B1E),
            border_subtle: RgbColor::from_hex(0x2A3142),
            border_strong: RgbColor::from_hex(0x3B445B),
            selection_bg: RgbColor::from_hex(0x264F78),
            hover_bg: RgbColor::from_hex(0x252C3D),
            overlay_pill_bg: RgbColor::from_hex(0x141820),
            accent: RgbColor::from_hex(0x38BDF8),
            accent_mint: RgbColor::from_hex(0x34D399),
            accent_indigo: RgbColor::from_hex(0x6366F1),
            accent_amber: RgbColor::from_hex(0xF59E0B),
            accent_rose: RgbColor::from_hex(0xF43F5E),
            text_primary: RgbColor::from_hex(0xE6EDF3),
            text_muted: RgbColor::from_hex(0x8B949E),
            on_accent: RgbColor::from_hex(0x0F172A),
            on_dark_badge: RgbColor::from_hex(0xFFFFFF),
            badge_verified_bg: RgbColor::from_hex(0x182A22),
            badge_info_bg: RgbColor::from_hex(0x1C222C),
            badge_warning_bg: RgbColor::from_hex(0x2E2414),
            badge_error_bg: RgbColor::from_hex(0x341820),
            badge_mint_bg: RgbColor::from_hex(0x173327),
            badge_draft_bg: RgbColor::from_hex(0x262A36),
            badge_merged_bg: RgbColor::from_hex(0x241E38),
            diff_add_bg: RgbColor::from_hex(0x173327),
            diff_del_bg: RgbColor::from_hex(0x3A1D26),
            diff_add_fg: RgbColor::from_hex(0x34D399),
            diff_del_fg: RgbColor::from_hex(0xF43F5E),
            diff_mod_bg: RgbColor::from_hex(0x382026),
            diff_add_word_bg: RgbColor::from_hex(0x215C41),
            diff_del_word_bg: RgbColor::from_hex(0x6D2634),
            diff_hidden_ctx_bg: RgbColor::from_hex(0x202634),
            indent_guide_rgb: RgbColor::from_hex(0xFFFFFF),
            indent_guide_alpha: 24,
            heatmap_hot: RgbColor::from_hex(0xF59E0B),
            heatmap_mid: RgbColor::from_hex(0x38BDF8),
            heatmap_cold: RgbColor::from_hex(0x34D399),
            conflict: ConflictPalette {
                ours_bg: RgbColor::from_hex(0x163029),
                ours_border: RgbColor::from_hex(0x34D399),
                theirs_bg: RgbColor::from_hex(0x1D223A),
                theirs_border: RgbColor::from_hex(0x6366F1),
                both_bg: RgbColor::from_hex(0x1B2E36),
                unresolved_bg: RgbColor::from_hex(0x4A2226),
                unresolved_border: RgbColor::from_hex(0xA55555),
                resolved_bg: RgbColor::from_hex(0x20462A),
                resolved_border: RgbColor::from_hex(0x50A562),
                base_bg: RgbColor::from_hex(0x2A2618),
                active_line_bg: RgbColor::from_hex(0x4E461C),
                sel_bg: RgbColor::from_hex(0x264F78),
                ribbon_unresolved_alpha: 150,
                ribbon_resolved_alpha: 150,
            },
            syntax: SyntaxPalette {
                normal: RgbColor::from_hex(0xBCBEC4),
                keyword: RgbColor::from_hex(0xCF8E6D),
                function: RgbColor::from_hex(0x56A8F5),
                builtin: RgbColor::from_hex(0x8888C6),
                string: RgbColor::from_hex(0x6AAB73),
                number: RgbColor::from_hex(0x2AACB8),
                comment: RgbColor::from_hex(0x7A7E85),
                decorator: RgbColor::from_hex(0xBBB529),
                type_name: RgbColor::from_hex(0xC6CCD6),
            },
            providers: ProviderPalette {
                github: RgbColor::from_hex(0x82AFFF),
                gitlab: RgbColor::from_hex(0xFC6D26),
                bitbucket: RgbColor::from_hex(0x2684FF),
                gitea: RgbColor::from_hex(0x60B345),
                codeberg: RgbColor::from_hex(0x2185D0),
                self_hosted: RgbColor::from_hex(0xA0AAB9),
            },
        }
    }

    /// CleverGit 2.0 "Obsidian Studio" High-Contrast Light Theme palette.
    pub fn light() -> Self {
        Self {
            dark_mode: false,
            graph_lanes: [
                RgbColor::from_hex(0xAD4C2B), // graph.connector.1
                RgbColor::from_hex(0xA35C29), // graph.connector.2
                RgbColor::from_hex(0xA37429), // graph.connector.3
                RgbColor::from_hex(0x8F7D24), // graph.connector.4
                RgbColor::from_hex(0x748521), // graph.connector.5
                RgbColor::from_hex(0x428521), // graph.connector.6
                RgbColor::from_hex(0x21855B), // graph.connector.7
                RgbColor::from_hex(0x217C85), // graph.connector.8
                RgbColor::from_hex(0x2E7EB8), // graph.connector.9
                RgbColor::from_hex(0x3B6BCC), // graph.connector.10
                RgbColor::from_hex(0x726ACC), // graph.connector.11
                RgbColor::from_hex(0x8F52CC), // graph.connector.12
                RgbColor::from_hex(0x982BAD), // graph.connector.13
                RgbColor::from_hex(0xA3298F), // graph.connector.14
                RgbColor::from_hex(0xB82E73), // graph.connector.15
                RgbColor::from_hex(0xB82E39), // graph.connector.16
            ],
            wt_index_modified: RgbColor::from_hex(0xB45309),
            wt_index_unmodified: RgbColor::from_hex(0x1A7F37),
            bisect_good: RgbColor::from_hex(0x1A7F37),
            bisect_bad: RgbColor::from_hex(0xCF222E),
            ahead_color: RgbColor::from_hex(0xB45309),
            behind_color: RgbColor::from_hex(0x1A7F37),
            dg_confidence_high: RgbColor::from_hex(0x1A7F37),
            dg_confidence_low: RgbColor::from_hex(0xCF222E),
            dg_confidence_none: RgbColor::from_hex(0x475569),
            bg_primary: RgbColor::from_hex(0xF1F5F9),
            bg_secondary: RgbColor::from_hex(0xE2E8F0),
            bg_elevated: RgbColor::from_hex(0xFFFFFF),
            bg_recessed: RgbColor::from_hex(0xE8EEF5),
            bg_rail: RgbColor::from_hex(0xF1F5F9),
            bg_header: RgbColor::from_hex(0xF8FAFC),
            bg_code: RgbColor::from_hex(0xFFFFFF),
            bg_gutter: RgbColor::from_hex(0xF3F4F6),
            border_subtle: RgbColor::from_hex(0xCBD5E1),
            border_strong: RgbColor::from_hex(0x94A3B8),
            selection_bg: RgbColor::from_hex(0xD1E8FF),
            hover_bg: RgbColor::from_hex(0xE2E8F0),
            overlay_pill_bg: RgbColor::from_hex(0x1E293B),
            accent: RgbColor::from_hex(0x0969DA),
            accent_mint: RgbColor::from_hex(0x1A7F37),
            accent_indigo: RgbColor::from_hex(0x4F46E5),
            accent_amber: RgbColor::from_hex(0xB45309),
            accent_rose: RgbColor::from_hex(0xCF222E),
            text_primary: RgbColor::from_hex(0x0F172A),
            text_muted: RgbColor::from_hex(0x475569),
            on_accent: RgbColor::from_hex(0xFFFFFF),
            on_dark_badge: RgbColor::from_hex(0xFFFFFF),
            badge_verified_bg: RgbColor::from_hex(0xDCFCE7),
            badge_info_bg: RgbColor::from_hex(0xE0F2FE),
            badge_warning_bg: RgbColor::from_hex(0xFEF3C7),
            badge_error_bg: RgbColor::from_hex(0xFFE4E6),
            badge_mint_bg: RgbColor::from_hex(0xD1F7DA),
            badge_draft_bg: RgbColor::from_hex(0xE2E8F0),
            badge_merged_bg: RgbColor::from_hex(0xEDE9FE),
            diff_add_bg: RgbColor::from_hex(0xE6FFEC),
            diff_del_bg: RgbColor::from_hex(0xFFEBE9),
            diff_add_fg: RgbColor::from_hex(0x1A7F37),
            diff_del_fg: RgbColor::from_hex(0xCF222E),
            diff_mod_bg: RgbColor::from_hex(0xFFEBE9),
            diff_add_word_bg: RgbColor::from_hex(0xA2F2B4),
            diff_del_word_bg: RgbColor::from_hex(0xFFC0BC),
            diff_hidden_ctx_bg: RgbColor::from_hex(0xEAEFF5),
            indent_guide_rgb: RgbColor::from_hex(0x000000),
            indent_guide_alpha: 24,
            heatmap_hot: RgbColor::from_hex(0xD97706),
            heatmap_mid: RgbColor::from_hex(0x0284C7),
            heatmap_cold: RgbColor::from_hex(0x059669),
            conflict: ConflictPalette {
                ours_bg: RgbColor::from_hex(0xDCFCE7),
                ours_border: RgbColor::from_hex(0x1A7F37),
                theirs_bg: RgbColor::from_hex(0xE0E7FF),
                theirs_border: RgbColor::from_hex(0x4F46E5),
                both_bg: RgbColor::from_hex(0xE0F2FE),
                unresolved_bg: RgbColor::from_hex(0xFADADA),
                unresolved_border: RgbColor::from_hex(0xE4A0A0),
                resolved_bg: RgbColor::from_hex(0xDCF5E0),
                resolved_border: RgbColor::from_hex(0x87C694),
                base_bg: RgbColor::from_hex(0xFEF3C7),
                active_line_bg: RgbColor::from_hex(0xFFFABC),
                sel_bg: RgbColor::from_hex(0xD1E8FF),
                ribbon_unresolved_alpha: 225,
                ribbon_resolved_alpha: 225,
            },
            syntax: SyntaxPalette {
                normal: RgbColor::from_hex(0x181A1F),
                keyword: RgbColor::from_hex(0xAF3A03),
                function: RgbColor::from_hex(0x00627A),
                builtin: RgbColor::from_hex(0x5C2699),
                string: RgbColor::from_hex(0x067D17),
                number: RgbColor::from_hex(0x1750EB),
                comment: RgbColor::from_hex(0x8C9098),
                decorator: RgbColor::from_hex(0x806400),
                type_name: RgbColor::from_hex(0x004A77),
            },
            providers: ProviderPalette {
                github: RgbColor::from_hex(0x1F2328),
                gitlab: RgbColor::from_hex(0xE24329),
                bitbucket: RgbColor::from_hex(0x0052CC),
                gitea: RgbColor::from_hex(0x4E9A06),
                codeberg: RgbColor::from_hex(0x2185D0),
                self_hosted: RgbColor::from_hex(0x6E7781),
            },
        }
    }

    pub fn lane_color(&self, lane: usize) -> RgbColor {
        self.graph_lanes[lane % self.graph_lanes.len()]
    }

    /// Interpolates the DeepGit blame age heat-map gradient (`0.0` = newest/hot -> `0.5` = mid -> `1.0` = oldest/cold).
    pub fn deepgit_heat_color(&self, age_ratio: f32) -> RgbColor {
        let t = if age_ratio.is_finite() {
            age_ratio.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if t <= 0.5 {
            self.heatmap_hot.lerp(self.heatmap_mid, t * 2.0)
        } else {
            self.heatmap_mid.lerp(self.heatmap_cold, (t - 0.5) * 2.0)
        }
    }

    pub fn provider_color(&self, kind: HostingProviderKind) -> RgbColor {
        match kind {
            HostingProviderKind::GitHub => self.providers.github,
            HostingProviderKind::GitLab => self.providers.gitlab,
            HostingProviderKind::Bitbucket => self.providers.bitbucket,
            HostingProviderKind::AzureDevOps => RgbColor(0, 120, 212),
            HostingProviderKind::GiteaForgejo => self.providers.gitea,
            HostingProviderKind::Codeberg => self.providers.codeberg,
            HostingProviderKind::SelfHostedGit => self.providers.self_hosted,
        }
    }
}

/// Regex-based Ref Grouping rule as documented in SmartGit's `ttpGroupPatterns`
/// (e.g., `build:refs/tags/build-(?<name>.*),version:refs/tags/\d+\.\d+.*`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefGroupRule {
    pub title: String,
    pub pattern: String,
    #[serde(skip, default)]
    compiled: std::sync::OnceLock<Option<Regex>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupedRefMatch {
    pub group_title: String,
    pub short_name: String,
    pub full_ref: String,
}

#[derive(Debug, Clone)]
pub struct CompiledRefGroupRule {
    pub title: String,
    pub pattern: String,
    regex: Option<Regex>,
}

impl CompiledRefGroupRule {
    pub fn compile(rule: &RefGroupRule) -> Self {
        let regex = rule
            .compiled
            .get_or_init(|| Regex::new(&rule.pattern).ok())
            .clone();
        Self {
            title: rule.title.clone(),
            pattern: rule.pattern.clone(),
            regex,
        }
    }

    pub fn parse_and_compile_spec(spec: &str) -> Vec<Self> {
        RefGroupRule::parse_spec(spec)
            .iter()
            .map(Self::compile)
            .collect()
    }

    pub fn match_ref(&self, full_ref: &str) -> Option<GroupedRefMatch> {
        let re = self.regex.as_ref()?;
        let caps = re.captures(full_ref)?;
        let short_name = caps
            .name("name")
            .map(|m| m.as_str().to_string())
            .unwrap_or_else(|| full_ref.rsplit('/').next().unwrap_or(full_ref).to_string());
        Some(GroupedRefMatch {
            group_title: self.title.clone(),
            short_name,
            full_ref: full_ref.to_string(),
        })
    }
}

impl RefGroupRule {
    /// Parse SmartGit's comma-separated `title:regex` specification.
    pub fn parse_spec(spec: &str) -> Vec<Self> {
        spec.split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|entry| {
                let (title, pattern) = if let Some((title, pat)) = entry.split_once(':')
                    && !title.is_empty()
                    && title.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    && !pat.starts_with("//")
                {
                    (title.to_string(), pat.to_string())
                } else {
                    ("group".to_string(), entry.to_string())
                };
                let compiled = std::sync::OnceLock::new();
                let _ = compiled.set(Regex::new(&pattern).ok());
                Self {
                    title,
                    pattern,
                    compiled,
                }
            })
            .collect()
    }

    pub fn compile(&self) -> CompiledRefGroupRule {
        CompiledRefGroupRule::compile(self)
    }

    /// Match a full ref name (e.g. `refs/tags/build-123`) and extract the shortened display name.
    pub fn match_ref(&self, full_ref: &str) -> Option<GroupedRefMatch> {
        let re = self
            .compiled
            .get_or_init(|| Regex::new(&self.pattern).ok())
            .as_ref()?;
        let caps = re.captures(full_ref)?;
        let short_name = if let Some(named) = caps.name("name") {
            named.as_str().to_string()
        } else {
            full_ref.rsplit('/').next().unwrap_or(full_ref).to_string()
        };
        Some(GroupedRefMatch {
            group_title: self.title.clone(),
            short_name,
            full_ref: full_ref.to_string(),
        })
    }
}

/// Tracked repository entry in CleverGit's workspace.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepositoryEntry {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub path: PathBuf,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub favorite: bool,
}

fn default_main_branch() -> String {
    "main".to_string()
}

fn default_develop_branch() -> String {
    "develop".to_string()
}

fn default_feature_prefix() -> String {
    "feature/".to_string()
}

fn default_release_prefix() -> String {
    "release/".to_string()
}

fn default_hotfix_prefix() -> String {
    "hotfix/".to_string()
}

fn default_support_prefix() -> String {
    "support/".to_string()
}

fn default_version_tag_prefix() -> String {
    "v".to_string()
}

/// Git-Flow branch configuration for a repository (`dlgSgFlowConfigure`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitFlowConfig {
    #[serde(default)]
    pub mode: GitFlowMode,
    #[serde(default = "default_main_branch")]
    pub main_branch: String,
    #[serde(default = "default_develop_branch")]
    pub develop_branch: String,
    #[serde(default = "default_feature_prefix")]
    pub feature_prefix: String,
    #[serde(default = "default_release_prefix")]
    pub release_prefix: String,
    #[serde(default = "default_hotfix_prefix")]
    pub hotfix_prefix: String,
    #[serde(default = "default_support_prefix")]
    pub support_prefix: String,
    #[serde(default = "default_version_tag_prefix")]
    pub version_tag_prefix: String,
}

impl Default for GitFlowConfig {
    fn default() -> Self {
        Self {
            mode: GitFlowMode::Classic,
            main_branch: default_main_branch(),
            develop_branch: default_develop_branch(),
            feature_prefix: default_feature_prefix(),
            release_prefix: default_release_prefix(),
            hotfix_prefix: default_hotfix_prefix(),
            support_prefix: default_support_prefix(),
            version_tag_prefix: default_version_tag_prefix(),
        }
    }
}

/// Supported AI Providers matching SmartGit 26.1 plus Google Gemini via Antigravity CLI (`agy`) and Google Gemini API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AiProviderKind {
    #[default]
    GeminiAgy,
    GeminiApi,
    OpenAi,
    Anthropic,
    Mistral,
    Ollama,
}

impl AiProviderKind {
    pub fn all() -> &'static [AiProviderKind] {
        &[
            Self::GeminiAgy,
            Self::GeminiApi,
            Self::OpenAi,
            Self::Anthropic,
            Self::Mistral,
            Self::Ollama,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::GeminiAgy => "Antigravity CLI (agy)",
            Self::GeminiApi => "Google Gemini API",
            Self::OpenAi => "OpenAI",
            Self::Anthropic => "Anthropic Claude",
            Self::Mistral => "Mistral AI",
            Self::Ollama => "Ollama (Local)",
        }
    }

    pub fn default_model(&self) -> &'static str {
        match self {
            Self::GeminiAgy => "gemini-4-hydrogen-low",
            Self::GeminiApi => "gemini-2.5-flash",
            Self::OpenAi => "gpt-5.4-mini",
            Self::Anthropic => "claude-sonnet-4-6",
            Self::Mistral => "mistral-small-latest",
            Self::Ollama => "llama3.2",
        }
    }

    pub fn gemini_agy_presets() -> &'static [(&'static str, &'static str)] {
        &[
            ("gemini-4-hydrogen-low", "Gemini 4 Hydrogen (Low / Fast)"),
            ("gemini-4-carbon-low", "Gemini 4 Carbon (Low)"),
            ("gemini-4-neon-low", "Gemini 4 Neon (Low)"),
        ]
    }
}

fn default_ai_model() -> String {
    AiProviderKind::GeminiAgy.default_model().to_string()
}

fn default_ollama_endpoint() -> String {
    "http://127.0.0.1:11434".to_string()
}

fn default_agy_binary() -> String {
    "agy".to_string()
}

fn default_commit_language() -> String {
    "en".to_string()
}

fn default_timeout_ollama_secs() -> u64 {
    30
}

fn default_timeout_cloud_secs() -> u64 {
    20
}

fn default_timeout_agy_secs() -> u64 {
    20
}

fn default_max_retries() -> u8 {
    1
}

fn default_openai_endpoint() -> String {
    "https://api.openai.com/v1".to_string()
}

fn default_mistral_endpoint() -> String {
    "https://api.mistral.ai/v1".to_string()
}

fn default_anthropic_endpoint() -> String {
    "https://api.anthropic.com/v1".to_string()
}

pub fn default_gemini_endpoint() -> String {
    "https://generativelanguage.googleapis.com/v1beta".to_string()
}

pub fn default_commit_prompt() -> String {
    "Write a concise Conventional Commit message (subject line + bullet points) for these Git changes:"
        .to_string()
}

pub fn default_reword_prompt() -> String {
    "Polish and format this commit message into clean Conventional Commits style:".to_string()
}

pub fn default_conflict_prompt() -> String {
    "Resolve this 3-way Git merge conflict by combining OURS and THEIRS relative to BASE without losing functionality. Output ONLY the final resolved code/text lines without any conflict markers (<<<<<<<, =======, >>>>>>>) and without markdown code fences."
        .to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Serialize, Deserialize)]
pub struct AiSettings {
    #[serde(default)]
    pub provider: AiProviderKind,
    #[serde(default = "default_ai_model")]
    pub model: String,
    #[serde(default, skip_serializing)]
    pub api_key: String,
    #[serde(default = "default_ollama_endpoint")]
    pub ollama_endpoint: String,
    #[serde(default = "default_agy_binary")]
    pub agy_binary: String,
    #[serde(default = "default_true")]
    pub follow_gui_language: bool,
    #[serde(default = "default_commit_language")]
    pub commit_language: String,
    #[serde(default = "default_commit_prompt")]
    pub commit_prompt: String,
    #[serde(default = "default_reword_prompt")]
    pub reword_prompt: String,
    #[serde(default = "default_conflict_prompt")]
    pub conflict_prompt: String,
    #[serde(default = "default_timeout_ollama_secs")]
    pub timeout_ollama_secs: u64,
    #[serde(default = "default_timeout_cloud_secs")]
    pub timeout_cloud_secs: u64,
    #[serde(default = "default_timeout_agy_secs")]
    pub timeout_agy_secs: u64,
    #[serde(default = "default_max_retries")]
    pub max_retries: u8,
    #[serde(default = "default_openai_endpoint")]
    pub openai_endpoint: String,
    #[serde(default = "default_mistral_endpoint")]
    pub mistral_endpoint: String,
    #[serde(default = "default_anthropic_endpoint")]
    pub anthropic_endpoint: String,
    #[serde(default = "default_gemini_endpoint")]
    pub gemini_endpoint: String,
    #[serde(skip)]
    pub repo_workdir: Option<std::path::PathBuf>,
}

impl std::fmt::Debug for AiSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiSettings")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .field("api_key", &"[REDACTED]")
            .field("ollama_endpoint", &self.ollama_endpoint)
            .field("agy_binary", &self.agy_binary)
            .field("follow_gui_language", &self.follow_gui_language)
            .field("commit_language", &self.commit_language)
            .field("commit_prompt", &self.commit_prompt)
            .field("reword_prompt", &self.reword_prompt)
            .field("conflict_prompt", &self.conflict_prompt)
            .field("timeout_ollama_secs", &self.timeout_ollama_secs)
            .field("timeout_cloud_secs", &self.timeout_cloud_secs)
            .field("timeout_agy_secs", &self.timeout_agy_secs)
            .field("max_retries", &self.max_retries)
            .field("openai_endpoint", &self.openai_endpoint)
            .field("mistral_endpoint", &self.mistral_endpoint)
            .field("anthropic_endpoint", &self.anthropic_endpoint)
            .field("gemini_endpoint", &self.gemini_endpoint)
            .field("repo_workdir", &self.repo_workdir)
            .finish()
    }
}

impl AiSettings {
    pub fn with_repo_workdir(&self, repo_workdir: Option<std::path::PathBuf>) -> Self {
        let mut cloned = self.clone();
        cloned.repo_workdir = repo_workdir;
        cloned
    }

    /// Effective language sent to AI providers.
    /// When `follow_gui_language` is `true`, returns lowercase 3-letter `AppLanguage::code()`
    /// (e.g., `"eng"`, `"ita"`, `"esp"`, `"fra"`, `"deu"`, `"jpn"`).
    /// Otherwise returns trimmed `commit_language`, falling back to `"en"` if blank.
    pub fn effective_commit_language(&self, gui_lang: AppLanguage) -> String {
        if self.follow_gui_language {
            gui_lang.code().to_ascii_lowercase()
        } else {
            let manual = self.commit_language.trim();
            if manual.is_empty() {
                default_commit_language()
            } else {
                manual.to_string()
            }
        }
    }

    pub fn effective_timeout_secs(&self) -> u64 {
        match self.provider {
            AiProviderKind::Ollama => self.timeout_ollama_secs.clamp(1, 300),
            AiProviderKind::GeminiAgy => self.timeout_agy_secs.clamp(1, 300),
            AiProviderKind::GeminiApi
            | AiProviderKind::OpenAi
            | AiProviderKind::Anthropic
            | AiProviderKind::Mistral => self.timeout_cloud_secs.clamp(1, 300),
        }
    }

    pub fn effective_chat_url(&self) -> String {
        match self.provider {
            AiProviderKind::Ollama => {
                let raw = self.ollama_endpoint.trim().trim_end_matches('/');
                let base = if raw.is_empty() {
                    default_ollama_endpoint()
                } else {
                    raw.to_string()
                };
                if base.ends_with("/api/chat") {
                    base
                } else {
                    format!("{base}/api/chat")
                }
            }
            AiProviderKind::OpenAi => {
                let raw = self.openai_endpoint.trim().trim_end_matches('/');
                let base = if raw.is_empty() {
                    default_openai_endpoint()
                } else {
                    raw.to_string()
                };
                if base.ends_with("/chat/completions") {
                    base
                } else {
                    format!("{base}/chat/completions")
                }
            }
            AiProviderKind::Mistral => {
                let raw = self.mistral_endpoint.trim().trim_end_matches('/');
                let base = if raw.is_empty() {
                    default_mistral_endpoint()
                } else {
                    raw.to_string()
                };
                if base.ends_with("/chat/completions") {
                    base
                } else {
                    format!("{base}/chat/completions")
                }
            }
            AiProviderKind::Anthropic => {
                let raw = self.anthropic_endpoint.trim().trim_end_matches('/');
                let base = if raw.is_empty() {
                    default_anthropic_endpoint()
                } else {
                    raw.to_string()
                };
                if base.ends_with("/messages") {
                    base
                } else {
                    format!("{base}/messages")
                }
            }
            AiProviderKind::GeminiApi => {
                let raw = self.gemini_endpoint.trim().trim_end_matches('/');
                let base = if raw.is_empty() {
                    default_gemini_endpoint()
                } else {
                    raw.to_string()
                };
                if base.contains(":generateContent") {
                    base
                } else {
                    let model = if self.model.trim().is_empty() {
                        AiProviderKind::GeminiApi.default_model()
                    } else {
                        self.model.trim()
                    };
                    format!("{base}/models/{model}:generateContent")
                }
            }
            AiProviderKind::GeminiAgy => String::new(),
        }
    }

    pub fn commit_prompt_presets() -> &'static [(&'static str, &'static str)] {
        &[
            (
                "Conventional (EN)",
                "Write a concise Conventional Commit message (subject line + bullet points) for these Git changes:",
            ),
            (
                "Conventional (IT)",
                "Scrivi un messaggio di commit conciso in formato Conventional Commits (tipo(scope): oggetto in italiano + elenco puntato sintetico) per queste modifiche Git:",
            ),
            (
                "1 Riga / Short (IT)",
                "Scrivi un messaggio di commit di una sola riga, chiaro e sintetico in italiano, per queste modifiche Git:",
            ),
            (
                "Dettagliato Tecnico",
                "Analizza i file modificati e il diff e scrivi un messaggio di commit tecnico dettagliato con titolo Conventional Commits, motivazione e riepilogo delle modifiche:",
            ),
        ]
    }
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            provider: AiProviderKind::GeminiAgy,
            model: default_ai_model(),
            api_key: String::new(),
            ollama_endpoint: default_ollama_endpoint(),
            agy_binary: default_agy_binary(),
            follow_gui_language: true,
            commit_language: default_commit_language(),
            commit_prompt: default_commit_prompt(),
            reword_prompt: default_reword_prompt(),
            conflict_prompt: default_conflict_prompt(),
            timeout_ollama_secs: default_timeout_ollama_secs(),
            timeout_cloud_secs: default_timeout_cloud_secs(),
            timeout_agy_secs: default_timeout_agy_secs(),
            max_retries: default_max_retries(),
            openai_endpoint: default_openai_endpoint(),
            mistral_endpoint: default_mistral_endpoint(),
            anthropic_endpoint: default_anthropic_endpoint(),
            gemini_endpoint: default_gemini_endpoint(),
            repo_workdir: None,
        }
    }
}

/// Supported Git Hosting Providers (Cloud & Self-Hosted / Enterprise).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum HostingProviderKind {
    #[default]
    GitHub,
    GitLab,
    Bitbucket,
    AzureDevOps,
    Codeberg,
    GiteaForgejo,
    SelfHostedGit,
}

pub fn extract_url_host(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let after_scheme = trimmed
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(trimmed);
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim();
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, h)| h)
        .unwrap_or(authority)
        .trim();
    let host = if host_port.starts_with('[') {
        if let Some(end_bracket) = host_port.find(']') {
            &host_port[..=end_bracket]
        } else {
            host_port
        }
    } else if let Some((h, port)) = host_port.rsplit_once(':')
        && !port.is_empty()
        && port.chars().all(|c| c.is_ascii_digit())
    {
        h
    } else {
        host_port
    };
    host.trim_end_matches('.').to_ascii_lowercase()
}

pub fn is_bitbucket_cloud_url(url: &str) -> bool {
    let host = extract_url_host(url);
    host == "bitbucket.org" || host == "api.bitbucket.org"
}

impl HostingProviderKind {
    pub fn all() -> &'static [HostingProviderKind] {
        &[
            Self::GitHub,
            Self::GitLab,
            Self::Bitbucket,
            Self::AzureDevOps,
            Self::Codeberg,
            Self::GiteaForgejo,
            Self::SelfHostedGit,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::GitHub => "GitHub",
            Self::GitLab => "GitLab",
            Self::Bitbucket => "Bitbucket",
            Self::AzureDevOps => "Azure DevOps",
            Self::GiteaForgejo => "Gitea / Forgejo",
            Self::Codeberg => "Codeberg",
            Self::SelfHostedGit => "Generic Git / Custom",
        }
    }

    pub fn full_title(&self) -> &'static str {
        match self {
            Self::GitHub => "GitHub (GitHub.com & Enterprise Server)",
            Self::GitLab => "GitLab (GitLab.com & Self-Managed)",
            Self::Bitbucket => "Bitbucket (Cloud & Data Center)",
            Self::AzureDevOps => "Azure DevOps (dev.azure.com & Server)",
            Self::GiteaForgejo => "Gitea / Forgejo (Self-Hosted)",
            Self::Codeberg => "Codeberg.org (Forgejo Cloud)",
            Self::SelfHostedGit => "Generic Git / Gogs / Custom HTTPS",
        }
    }

    pub fn default_host_url(&self) -> &'static str {
        match self {
            Self::GitHub => "https://github.com",
            Self::GitLab => "https://gitlab.com",
            Self::Bitbucket => "https://bitbucket.org",
            Self::AzureDevOps => "https://dev.azure.com",
            Self::GiteaForgejo => "https://gitea.com",
            Self::Codeberg => "https://codeberg.org",
            Self::SelfHostedGit => "https://git.example.com",
        }
    }

    pub fn default_api_url(&self, host_url: &str) -> String {
        let base = host_url.trim().trim_end_matches('/');
        let base = if base.is_empty() {
            self.default_host_url()
        } else {
            base
        };
        let lower = base.to_ascii_lowercase();
        let is_loopback_http = lower.starts_with("http://127.0.0.1")
            || lower.starts_with("http://localhost")
            || lower.starts_with("http://[::1]");
        match self {
            Self::GitHub => {
                if lower == "https://github.com"
                    || lower == "http://github.com"
                    || lower == "https://api.github.com"
                {
                    "https://api.github.com".to_string()
                } else if lower.ends_with("/api/v3") || is_loopback_http {
                    base.to_string()
                } else {
                    format!("{base}/api/v3")
                }
            }
            Self::GitLab => {
                if lower.ends_with("/api/v4") {
                    base.to_string()
                } else {
                    format!("{base}/api/v4")
                }
            }
            Self::Bitbucket => {
                if is_bitbucket_cloud_url(base) {
                    "https://api.bitbucket.org/2.0".to_string()
                } else if lower.ends_with("/rest/api/1.0") {
                    base.to_string()
                } else {
                    format!("{base}/rest/api/1.0")
                }
            }
            Self::AzureDevOps => base.to_string(),
            Self::GiteaForgejo | Self::Codeberg => {
                if lower.ends_with("/api/v1") {
                    base.to_string()
                } else {
                    format!("{base}/api/v1")
                }
            }
            Self::SelfHostedGit => {
                if is_loopback_http || lower.ends_with("/api/v1") {
                    base.to_string()
                } else {
                    format!("{base}/api/v1")
                }
            }
        }
    }

    /// Direct web URL to open in the user's browser to generate a Personal Access Token / API Token.
    pub fn token_creation_url(&self, host_url: &str) -> String {
        let base = host_url.trim().trim_end_matches('/');
        let base = if base.is_empty() {
            self.default_host_url()
        } else {
            base
        };
        match self {
            Self::GitHub => format!(
                "{base}/settings/tokens/new?description=CleverGit&scopes=repo,read:org,workflow,read:user"
            ),
            Self::GitLab => format!(
                "{base}/-/user_settings/personal_access_tokens?name=CleverGit&scopes=api,read_user,read_repository,write_repository"
            ),
            Self::Bitbucket => {
                if is_bitbucket_cloud_url(base) {
                    // Atlassian retired /account/settings/app-passwords/new and replaced it with Atlassian Account API Tokens:
                    "https://id.atlassian.com/manage-profile/security/api-tokens".to_string()
                } else {
                    format!("{base}/plugins/servlet/access-tokens/manage")
                }
            }
            Self::AzureDevOps => format!("{base}/_usersSettings/tokens"),
            Self::GiteaForgejo | Self::Codeberg | Self::SelfHostedGit => {
                format!("{base}/user/settings/applications")
            }
        }
    }

    /// Optional secondary URL (e.g., GitHub Fine-Grained PAT, Bitbucket Account Settings, GitLab legacy profile path).
    pub fn secondary_token_url(&self, host_url: &str) -> Option<(&'static str, String)> {
        let base = host_url.trim().trim_end_matches('/');
        let base = if base.is_empty() {
            self.default_host_url()
        } else {
            base
        };
        match self {
            Self::GitHub => Some((
                "Fine-Grained Token",
                format!("{base}/settings/personal-access-tokens/new"),
            )),
            Self::GitLab => Some((
                "GitLab Legacy Path (/-/profile)",
                format!("{base}/-/profile/personal_access_tokens"),
            )),
            Self::Bitbucket => Some((
                "Bitbucket Account Settings",
                "https://bitbucket.org/account/settings/".to_string(),
            )),
            _ => None,
        }
    }

    pub fn recommended_scopes(&self) -> &'static [&'static str] {
        match self {
            Self::GitHub => &["repo (Full control of repositories)", "read:org", "workflow", "read:user"],
            Self::GitLab => &["api", "read_user", "read_repository", "write_repository"],
            Self::Bitbucket => &[
                "Atlassian API Token (use Atlassian Email as Username)",
                "or Repository/Workspace Access Token (repository:write, pullrequest:write)",
            ],
            Self::AzureDevOps => &[
                "Code (Read & Write)",
                "Pull Request Threads (Read & Write)",
                "Build (Read)",
            ],
            Self::GiteaForgejo | Self::Codeberg => &["read:user", "write:repository", "write:issue"],
            Self::SelfHostedGit => &["repo / api (HTTPS Git & REST API access)"],
        }
    }

    pub fn token_placeholder(&self) -> &'static str {
        match self {
            Self::GitHub => "ghp_xxxxxxxxxxxxxxxxxxxx or github_pat_...",
            Self::GitLab => "glpat-xxxxxxxxxxxxxxxxxxxx",
            Self::Bitbucket => "ATATT3x... (Atlassian API Token) or ATBB... (Access Token)",
            Self::AzureDevOps => "Azure DevOps PAT (Base64 / 52+ chars)",
            Self::GiteaForgejo | Self::Codeberg | Self::SelfHostedGit => "Access Token (SHA1 / Bearer)...",
        }
    }

    pub fn requires_username(&self) -> bool {
        matches!(self, Self::Bitbucket | Self::AzureDevOps | Self::SelfHostedGit)
    }

    pub fn supports_cli_import(&self) -> Option<&'static str> {
        match self {
            Self::GitHub => Some("gh auth token (GitHub CLI)"),
            Self::GitLab => Some("glab auth status (GitLab CLI)"),
            _ => None,
        }
    }

    /// Whether this provider supports the 1-click OAuth2 / SSO Browser Flow.
    pub fn supports_oauth_sso(&self) -> bool {
        matches!(
            self,
            Self::Bitbucket
                | Self::GitHub
                | Self::GitLab
                | Self::Codeberg
                | Self::GiteaForgejo
        )
    }

    /// URL where the developer/workspace admin can register a dedicated "CleverGit" OAuth2 Consumer/App
    /// (with callback `http://127.0.0.1:60013/clevergit/oauth`) so the consent screen shows "CleverGit".
    pub fn oauth_consumer_registration_url(&self, host_url: &str) -> Option<String> {
        let base = host_url.trim().trim_end_matches('/');
        let base = if base.is_empty() {
            self.default_host_url()
        } else {
            base
        };
        match self {
            Self::Bitbucket => Some("https://bitbucket.org/account/workspaces".to_string()),
            Self::GitHub => Some(format!("{base}/settings/developers")),
            Self::GitLab => Some(format!("{base}/-/user_settings/applications")),
            Self::Codeberg | Self::GiteaForgejo => {
                Some(format!("{base}/user/settings/applications"))
            }
            _ => None,
        }
    }

    pub fn from_name_or_url(name: &str, url: &str) -> Self {
        let combined = format!("{} {}", name.to_lowercase(), url.to_lowercase());
        if combined.contains("github") {
            Self::GitHub
        } else if combined.contains("gitlab") {
            Self::GitLab
        } else if combined.contains("bitbucket") {
            Self::Bitbucket
        } else if combined.contains("dev.azure.com")
            || combined.contains("visualstudio.com")
            || combined.contains("azure")
        {
            Self::AzureDevOps
        } else if combined.contains("codeberg") {
            Self::Codeberg
        } else if combined.contains("gitea") || combined.contains("forgejo") {
            Self::GiteaForgejo
        } else {
            Self::SelfHostedGit
        }
    }
}

pub const CURRENT_CONFIG_SCHEMA_VERSION: u32 = 2;

#[derive(Clone, Serialize, Deserialize)]
pub struct HostingAccount {
    #[serde(default)]
    pub account_id: String,
    #[serde(default)]
    pub kind: HostingProviderKind,
    #[serde(default)]
    pub provider_name: String,
    #[serde(default)]
    pub host_url: String,
    #[serde(default)]
    pub username: String,
    #[serde(default, skip_serializing)]
    pub token: String,
    #[serde(default, skip_serializing)]
    pub refresh_token: String,
    #[serde(default)]
    pub expires_at: Option<i64>,
    #[serde(default)]
    pub verified: bool,
    #[serde(default)]
    pub last_status: String,
    #[serde(default = "default_true")]
    pub use_for_git_https: bool,
}

impl Default for HostingAccount {
    fn default() -> Self {
        Self {
            account_id: String::new(),
            kind: HostingProviderKind::default(),
            provider_name: String::new(),
            host_url: String::new(),
            username: String::new(),
            token: String::new(),
            refresh_token: String::new(),
            expires_at: None,
            verified: false,
            last_status: String::new(),
            use_for_git_https: true,
        }
    }
}

impl std::fmt::Debug for HostingAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostingAccount")
            .field("account_id", &self.account_id)
            .field("kind", &self.kind)
            .field("provider_name", &self.provider_name)
            .field("host_url", &self.host_url)
            .field("username", &self.username)
            .field("token", &"[REDACTED]")
            .field("refresh_token", &"[REDACTED]")
            .field("expires_at", &self.expires_at)
            .field("verified", &self.verified)
            .field("last_status", &self.last_status)
            .field("use_for_git_https", &self.use_for_git_https)
            .finish()
    }
}

fn generate_hosting_account_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = u64::from(std::process::id());
    format!("{nanos:016x}{:016x}", (pid << 32) ^ seq)
}

impl HostingAccount {
    pub fn effective_kind(&self) -> HostingProviderKind {
        if self.kind != HostingProviderKind::SelfHostedGit {
            self.kind
        } else {
            HostingProviderKind::from_name_or_url(&self.provider_name, &self.host_url)
        }
    }

    pub fn ensure_account_id(&mut self) {
        if self.account_id.trim().is_empty() {
            self.account_id = generate_hosting_account_id();
        }
    }

    fn normalized_keyring_host(&self) -> String {
        self.host_url
            .trim()
            .to_lowercase()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_end_matches('/')
            .to_string()
    }

    pub fn legacy_keyring_account_key(&self) -> String {
        let kind = format!("{:?}", self.effective_kind()).to_lowercase();
        let host = self.normalized_keyring_host();
        let user = self.username.trim().to_lowercase();
        format!("hosting/{kind}/{host}/{user}")
    }

    pub fn legacy_keyring_refresh_account_key(&self) -> String {
        format!("{}/refresh_token", self.legacy_keyring_account_key())
    }

    fn legacy_fallback_account_keys(&self) -> [String; 2] {
        let kind = format!("{:?}", self.effective_kind()).to_lowercase();
        let host = self.normalized_keyring_host();
        [
            format!("hosting/{kind}/{host}/"),
            format!("hosting/{kind}/{host}/x-token-auth"),
        ]
    }

    pub fn keyring_account_key(&self) -> String {
        let id = self.account_id.trim();
        if !id.is_empty() {
            format!("hosting/id/{id}")
        } else {
            self.legacy_keyring_account_key()
        }
    }

    pub fn keyring_refresh_account_key(&self) -> String {
        format!("{}/refresh_token", self.keyring_account_key())
    }

    pub fn masked_token(&self) -> String {
        let t = self.token.trim();
        if t.is_empty() {
            "(no token)".to_string()
        } else if t.len() <= 8 {
            "••••••••".to_string()
        } else {
            let prefix: String = t.chars().take(4).collect();
            let suffix: String = t
                .chars()
                .rev()
                .take(4)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            format!("{prefix}••••••••{suffix}")
        }
    }
}

fn default_ref_group_spec() -> String {
    "build:refs/tags/build-(?<name>.*),release:refs/tags/v(?<name>\\d+\\.\\d+.*)".to_string()
}

fn default_sidebar_width() -> f32 {
    255.0
}

fn default_sidebar_split_ratio() -> f32 {
    0.48
}

fn default_files_split_ratio() -> f32 {
    0.56
}

fn default_diff_sbs_split_ratio() -> f32 {
    0.50
}

fn default_deepgit_split_ratio() -> f32 {
    0.46
}

fn default_window_width() -> f32 {
    1520.0
}

fn default_window_height() -> f32 {
    920.0
}

fn default_tile_weight() -> f32 {
    1.0
}

/// Mirror enum for `cg-app` `LeftBottomTab` (zero `egui` dependency in `cg-core`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PersistedLeftBottomTab {
    #[default]
    Branches,
    PullRequests,
}

/// Mirror enum for `cg-app` `WorkspaceTile` (zero `egui` dependency in `cg-core`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PersistedTileId {
    Files,
    Commit,
    Changes,
    Journal,
    CommitGraph,
}

/// Persisted horizontal row of workspace tiles with relative height and width weights.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PersistedTileRow {
    #[serde(default = "default_tile_weight")]
    pub height_weight: f32,
    #[serde(default)]
    pub tiles: Vec<(PersistedTileId, f32)>,
}

impl Default for PersistedTileRow {
    fn default() -> Self {
        Self {
            height_weight: default_tile_weight(),
            tiles: Vec::new(),
        }
    }
}

pub fn default_wt_tile_rows() -> Vec<PersistedTileRow> {
    vec![
        PersistedTileRow {
            height_weight: 0.35,
            tiles: vec![
                (PersistedTileId::Files, 0.66),
                (PersistedTileId::Commit, 0.34),
            ],
        },
        PersistedTileRow {
            height_weight: 0.40,
            tiles: vec![(PersistedTileId::Changes, 1.0)],
        },
        PersistedTileRow {
            height_weight: 0.25,
            tiles: vec![(PersistedTileId::Journal, 1.0)],
        },
    ]
}

pub fn default_std_tile_rows() -> Vec<PersistedTileRow> {
    vec![
        PersistedTileRow {
            height_weight: 0.50,
            tiles: vec![
                (PersistedTileId::Files, 0.48),
                (PersistedTileId::Changes, 0.52),
            ],
        },
        PersistedTileRow {
            height_weight: 0.50,
            tiles: vec![
                (PersistedTileId::CommitGraph, 0.54),
                (PersistedTileId::Commit, 0.46),
            ],
        },
    ]
}

/// Persisted workspace panel, splitter, tile-grid, and window-geometry layout state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceLayoutConfig {
    #[serde(default = "default_sidebar_width")]
    pub left_sidebar_width: f32,
    #[serde(default = "default_sidebar_split_ratio")]
    pub left_sidebar_split_ratio: f32,
    #[serde(default)]
    pub left_bottom_tab: PersistedLeftBottomTab,
    #[serde(default = "default_wt_tile_rows")]
    pub wt_tile_rows: Vec<PersistedTileRow>,
    #[serde(default = "default_std_tile_rows")]
    pub std_tile_rows: Vec<PersistedTileRow>,
    #[serde(default = "default_files_split_ratio")]
    pub files_split_ratio: f32,
    #[serde(default = "default_diff_sbs_split_ratio")]
    pub diff_sbs_split_ratio: f32,
    #[serde(default = "default_deepgit_split_ratio")]
    pub deepgit_split_ratio: f32,
    #[serde(default = "default_window_width")]
    pub window_width: f32,
    #[serde(default = "default_window_height")]
    pub window_height: f32,
    #[serde(default)]
    pub window_x: Option<f32>,
    #[serde(default)]
    pub window_y: Option<f32>,
    #[serde(default)]
    pub window_maximized: bool,
}

impl Default for WorkspaceLayoutConfig {
    fn default() -> Self {
        Self {
            left_sidebar_width: default_sidebar_width(),
            left_sidebar_split_ratio: default_sidebar_split_ratio(),
            left_bottom_tab: PersistedLeftBottomTab::default(),
            wt_tile_rows: default_wt_tile_rows(),
            std_tile_rows: default_std_tile_rows(),
            files_split_ratio: default_files_split_ratio(),
            diff_sbs_split_ratio: default_diff_sbs_split_ratio(),
            deepgit_split_ratio: default_deepgit_split_ratio(),
            window_width: default_window_width(),
            window_height: default_window_height(),
            window_x: None,
            window_y: None,
            window_maximized: false,
        }
    }
}

/// Mirror enum for `cg-app` `DiffViewStyle` (zero `egui` dependency in `cg-core`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PersistedDiffStyle {
    Unified,
    #[default]
    SideBySide,
}

/// Mirror enum for `cg-diff` `ConflictSolverLayout` (zero `cg-diff` dependency in `cg-core`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PersistedConflictLayout {
    LeftAndMerge,
    #[default]
    ThreeColumnsAll,
    MergeAndRight,
    LeftRightAboveMerge,
}

/// Persisted Diff Viewer, Conflict Solver, and DeepGit view preferences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffPreferencesConfig {
    #[serde(default)]
    pub diff_style: PersistedDiffStyle,
    #[serde(default = "default_true")]
    pub diff_compact: bool,
    #[serde(default)]
    pub diff_ignore_ws: bool,
    #[serde(default)]
    pub diff_word_wrap: bool,
    #[serde(default = "default_true")]
    pub diff_detect_moves: bool,
    #[serde(default)]
    pub conflict_layout: PersistedConflictLayout,
    #[serde(default)]
    pub conflict_show_base_changes: bool,
    #[serde(default)]
    pub deepgit_investigate_mode: bool,
}

impl Default for DiffPreferencesConfig {
    fn default() -> Self {
        Self {
            diff_style: PersistedDiffStyle::default(),
            diff_compact: true,
            diff_ignore_ws: false,
            diff_word_wrap: false,
            diff_detect_moves: true,
            conflict_layout: PersistedConflictLayout::default(),
            conflict_show_base_changes: false,
            deepgit_investigate_mode: false,
        }
    }
}

pub const MIN_AUTO_FETCH_INTERVAL_MINS: u32 = 1;
pub const MAX_AUTO_FETCH_INTERVAL_MINS: u32 = 120;
pub const DEFAULT_AUTO_FETCH_INTERVAL_MINS: u32 = 5;

pub const MIN_UI_ZOOM: f32 = 0.75;
pub const MAX_UI_ZOOM: f32 = 2.0;
pub const DEFAULT_UI_ZOOM: f32 = 1.0;

fn default_auto_fetch_interval_mins() -> u32 {
    DEFAULT_AUTO_FETCH_INTERVAL_MINS
}

fn default_ui_zoom() -> f32 {
    DEFAULT_UI_ZOOM
}

fn serialize_auto_fetch_interval_mins<S>(
    mins: &u32,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    serializer.serialize_u32(
        (*mins).clamp(MIN_AUTO_FETCH_INTERVAL_MINS, MAX_AUTO_FETCH_INTERVAL_MINS),
    )
}

fn deserialize_auto_fetch_interval_mins<'de, D>(
    deserializer: D,
) -> std::result::Result<u32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = Option::<serde_json::Value>::deserialize(deserializer)?;
    let mins = match val {
        None | Some(serde_json::Value::Null) => DEFAULT_AUTO_FETCH_INTERVAL_MINS,
        Some(serde_json::Value::Number(n)) => {
            if let Some(u) = n.as_u64() {
                u.clamp(
                    u64::from(MIN_AUTO_FETCH_INTERVAL_MINS),
                    u64::from(MAX_AUTO_FETCH_INTERVAL_MINS),
                ) as u32
            } else if let Some(i) = n.as_i64() {
                i.clamp(
                    i64::from(MIN_AUTO_FETCH_INTERVAL_MINS),
                    i64::from(MAX_AUTO_FETCH_INTERVAL_MINS),
                ) as u32
            } else if let Some(f) = n.as_f64() {
                if f.is_finite() {
                    f.round().clamp(
                        f64::from(MIN_AUTO_FETCH_INTERVAL_MINS),
                        f64::from(MAX_AUTO_FETCH_INTERVAL_MINS),
                    ) as u32
                } else {
                    DEFAULT_AUTO_FETCH_INTERVAL_MINS
                }
            } else {
                DEFAULT_AUTO_FETCH_INTERVAL_MINS
            }
        }
        Some(_) => DEFAULT_AUTO_FETCH_INTERVAL_MINS,
    };
    Ok(mins)
}

fn serialize_ui_zoom<S>(zoom: &f32, serializer: S) -> std::result::Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    let clean = if zoom.is_finite() {
        zoom.clamp(MIN_UI_ZOOM, MAX_UI_ZOOM)
    } else {
        DEFAULT_UI_ZOOM
    };
    serializer.serialize_f32(clean)
}

fn deserialize_ui_zoom<'de, D>(deserializer: D) -> std::result::Result<f32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = Option::<serde_json::Value>::deserialize(deserializer)?;
    let zoom = match val {
        None | Some(serde_json::Value::Null) => DEFAULT_UI_ZOOM,
        Some(serde_json::Value::Number(n)) => {
            if let Some(f) = n.as_f64() {
                if f.is_finite() {
                    let z = f as f32;
                    if z.is_finite() {
                        z.clamp(MIN_UI_ZOOM, MAX_UI_ZOOM)
                    } else if f > 0.0 {
                        MAX_UI_ZOOM
                    } else {
                        MIN_UI_ZOOM
                    }
                } else {
                    DEFAULT_UI_ZOOM
                }
            } else {
                DEFAULT_UI_ZOOM
            }
        }
        Some(_) => DEFAULT_UI_ZOOM,
    };
    Ok(zoom)
}

/// Activation context for a shortcut so context-scoped actions (e.g. ConflictSolver vs Workspace)
/// do not falsely report conflicts when sharing a chord such as `Ctrl+Z`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutScope {
    Global,
    Workspace,
    ConflictSolver,
}

impl ShortcutScope {
    pub fn overlaps(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Global, _)
                | (_, Self::Global)
                | (Self::Workspace, Self::Workspace)
                | (Self::ConflictSolver, Self::ConflictSolver)
        )
    }
}

/// Platform-independent key identifier for customizable shortcuts (mapped to `egui::Key` in `cg-app`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ShortcutKey {
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    Num0,
    Num1,
    Num2,
    Num3,
    Num4,
    Num5,
    Num6,
    Num7,
    Num8,
    Num9,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    Plus,
    Equals,
    Minus,
    Comma,
    Period,
    Slash,
    Backslash,
    Semicolon,
    Quote,
    OpenBracket,
    CloseBracket,
    Space,
    Enter,
    Tab,
    Backspace,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
}

impl ShortcutKey {
    pub fn all() -> &'static [Self] {
        &[
            Self::A,
            Self::B,
            Self::C,
            Self::D,
            Self::E,
            Self::F,
            Self::G,
            Self::H,
            Self::I,
            Self::J,
            Self::K,
            Self::L,
            Self::M,
            Self::N,
            Self::O,
            Self::P,
            Self::Q,
            Self::R,
            Self::S,
            Self::T,
            Self::U,
            Self::V,
            Self::W,
            Self::X,
            Self::Y,
            Self::Z,
            Self::Num0,
            Self::Num1,
            Self::Num2,
            Self::Num3,
            Self::Num4,
            Self::Num5,
            Self::Num6,
            Self::Num7,
            Self::Num8,
            Self::Num9,
            Self::F1,
            Self::F2,
            Self::F3,
            Self::F4,
            Self::F5,
            Self::F6,
            Self::F7,
            Self::F8,
            Self::F9,
            Self::F10,
            Self::F11,
            Self::F12,
            Self::Plus,
            Self::Equals,
            Self::Minus,
            Self::Comma,
            Self::Period,
            Self::Slash,
            Self::Backslash,
            Self::Semicolon,
            Self::Quote,
            Self::OpenBracket,
            Self::CloseBracket,
            Self::Space,
            Self::Enter,
            Self::Tab,
            Self::Backspace,
            Self::Delete,
            Self::Home,
            Self::End,
            Self::PageUp,
            Self::PageDown,
            Self::ArrowUp,
            Self::ArrowDown,
            Self::ArrowLeft,
            Self::ArrowRight,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::C => "C",
            Self::D => "D",
            Self::E => "E",
            Self::F => "F",
            Self::G => "G",
            Self::H => "H",
            Self::I => "I",
            Self::J => "J",
            Self::K => "K",
            Self::L => "L",
            Self::M => "M",
            Self::N => "N",
            Self::O => "O",
            Self::P => "P",
            Self::Q => "Q",
            Self::R => "R",
            Self::S => "S",
            Self::T => "T",
            Self::U => "U",
            Self::V => "V",
            Self::W => "W",
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
            Self::Num0 => "0",
            Self::Num1 => "1",
            Self::Num2 => "2",
            Self::Num3 => "3",
            Self::Num4 => "4",
            Self::Num5 => "5",
            Self::Num6 => "6",
            Self::Num7 => "7",
            Self::Num8 => "8",
            Self::Num9 => "9",
            Self::F1 => "F1",
            Self::F2 => "F2",
            Self::F3 => "F3",
            Self::F4 => "F4",
            Self::F5 => "F5",
            Self::F6 => "F6",
            Self::F7 => "F7",
            Self::F8 => "F8",
            Self::F9 => "F9",
            Self::F10 => "F10",
            Self::F11 => "F11",
            Self::F12 => "F12",
            Self::Plus => "+",
            Self::Equals => "=",
            Self::Minus => "-",
            Self::Comma => ",",
            Self::Period => ".",
            Self::Slash => "/",
            Self::Backslash => "\\",
            Self::Semicolon => ";",
            Self::Quote => "'",
            Self::OpenBracket => "[",
            Self::CloseBracket => "]",
            Self::Space => "Space",
            Self::Enter => "Enter",
            Self::Tab => "Tab",
            Self::Backspace => "Backspace",
            Self::Delete => "Delete",
            Self::Home => "Home",
            Self::End => "End",
            Self::PageUp => "PageUp",
            Self::PageDown => "PageDown",
            Self::ArrowUp => "Up",
            Self::ArrowDown => "Down",
            Self::ArrowLeft => "Left",
            Self::ArrowRight => "Right",
        }
    }
}

/// Modifier + key combination for a customizable keyboard shortcut.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct KeyChord {
    #[serde(default)]
    pub primary: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub alt: bool,
    pub key: ShortcutKey,
}

impl KeyChord {
    pub const fn plain(key: ShortcutKey) -> Self {
        Self {
            primary: false,
            shift: false,
            alt: false,
            key,
        }
    }

    pub const fn primary(key: ShortcutKey) -> Self {
        Self {
            primary: true,
            shift: false,
            alt: false,
            key,
        }
    }

    pub const fn primary_shift(key: ShortcutKey) -> Self {
        Self {
            primary: true,
            shift: true,
            alt: false,
            key,
        }
    }

    pub const fn alt(key: ShortcutKey) -> Self {
        Self {
            primary: false,
            shift: false,
            alt: true,
            key,
        }
    }

    pub fn format_for_platform(self, is_macos: bool) -> String {
        let mut out = String::new();
        if self.primary {
            out.push_str(if is_macos { "⌘" } else { "Ctrl+" });
        }
        if self.alt {
            out.push_str("Alt+");
        }
        if self.shift {
            out.push_str("Shift+");
        }
        out.push_str(self.key.label());
        out
    }

    pub fn format_display(self) -> String {
        self.format_for_platform(cfg!(target_os = "macos"))
    }
}

/// Bindable application shortcut actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ShortcutAction {
    CommandPalette,
    OpenCloneWizard,
    OpenPreferences,
    SaveConflict,
    ConflictUndo,
    ConflictRedo,
    FindInDiff,
    RefreshRepo,
    PerspectiveWorkingTree,
    PerspectiveLogGraph,
    PerspectiveStandard,
    PerspectiveConflictSolver,
    PerspectiveDeepGit,
    PerspectiveHosting,
    UndoGit,
    ZoomIn,
    ZoomOut,
    ZoomReset,
}

impl ShortcutAction {
    pub fn all() -> &'static [Self] {
        &[
            Self::CommandPalette,
            Self::OpenCloneWizard,
            Self::OpenPreferences,
            Self::SaveConflict,
            Self::ConflictUndo,
            Self::ConflictRedo,
            Self::FindInDiff,
            Self::RefreshRepo,
            Self::PerspectiveWorkingTree,
            Self::PerspectiveLogGraph,
            Self::PerspectiveStandard,
            Self::PerspectiveConflictSolver,
            Self::PerspectiveDeepGit,
            Self::PerspectiveHosting,
            Self::UndoGit,
            Self::ZoomIn,
            Self::ZoomOut,
            Self::ZoomReset,
        ]
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::CommandPalette => "CommandPalette",
            Self::OpenCloneWizard => "OpenCloneWizard",
            Self::OpenPreferences => "OpenPreferences",
            Self::SaveConflict => "SaveConflict",
            Self::ConflictUndo => "ConflictUndo",
            Self::ConflictRedo => "ConflictRedo",
            Self::FindInDiff => "FindInDiff",
            Self::RefreshRepo => "RefreshRepo",
            Self::PerspectiveWorkingTree => "PerspectiveWorkingTree",
            Self::PerspectiveLogGraph => "PerspectiveLogGraph",
            Self::PerspectiveStandard => "PerspectiveStandard",
            Self::PerspectiveConflictSolver => "PerspectiveConflictSolver",
            Self::PerspectiveDeepGit => "PerspectiveDeepGit",
            Self::PerspectiveHosting => "PerspectiveHosting",
            Self::UndoGit => "UndoGit",
            Self::ZoomIn => "ZoomIn",
            Self::ZoomOut => "ZoomOut",
            Self::ZoomReset => "ZoomReset",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "CommandPalette" => Some(Self::CommandPalette),
            "OpenCloneWizard" => Some(Self::OpenCloneWizard),
            "OpenPreferences" => Some(Self::OpenPreferences),
            "SaveConflict" => Some(Self::SaveConflict),
            "ConflictUndo" => Some(Self::ConflictUndo),
            "ConflictRedo" => Some(Self::ConflictRedo),
            "FindInDiff" => Some(Self::FindInDiff),
            "RefreshRepo" => Some(Self::RefreshRepo),
            "PerspectiveWorkingTree" => Some(Self::PerspectiveWorkingTree),
            "PerspectiveLogGraph" => Some(Self::PerspectiveLogGraph),
            "PerspectiveStandard" => Some(Self::PerspectiveStandard),
            "PerspectiveConflictSolver" => Some(Self::PerspectiveConflictSolver),
            "PerspectiveDeepGit" => Some(Self::PerspectiveDeepGit),
            "PerspectiveHosting" => Some(Self::PerspectiveHosting),
            "UndoGit" => Some(Self::UndoGit),
            "ZoomIn" => Some(Self::ZoomIn),
            "ZoomOut" => Some(Self::ZoomOut),
            "ZoomReset" => Some(Self::ZoomReset),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        self.localized_label(&I18N_EN)
    }

    pub fn localized_label(self, tr: &I18n) -> &str {
        match self {
            Self::CommandPalette => tr.kb_action_command_palette,
            Self::OpenCloneWizard => tr.kb_action_clone_wizard,
            Self::OpenPreferences => tr.kb_action_preferences,
            Self::SaveConflict => tr.kb_action_save_conflict,
            Self::ConflictUndo => tr.kb_action_conflict_undo,
            Self::ConflictRedo => tr.kb_action_conflict_redo,
            Self::FindInDiff => tr.kb_action_find,
            Self::RefreshRepo => tr.kb_action_refresh,
            Self::PerspectiveWorkingTree => tr.persp_working_tree,
            Self::PerspectiveLogGraph => tr.persp_log_window,
            Self::PerspectiveStandard => tr.persp_standard_window,
            Self::PerspectiveConflictSolver => tr.persp_conflict_solver,
            Self::PerspectiveDeepGit => tr.persp_deepgit_blame,
            Self::PerspectiveHosting => tr.persp_pull_requests,
            Self::UndoGit => tr.kb_action_undo_git,
            Self::ZoomIn => tr.kb_action_zoom_in,
            Self::ZoomOut => tr.kb_action_zoom_out,
            Self::ZoomReset => tr.kb_action_zoom_reset,
        }
    }

    pub fn scope(self) -> ShortcutScope {
        match self {
            Self::SaveConflict | Self::ConflictUndo | Self::ConflictRedo => {
                ShortcutScope::ConflictSolver
            }
            Self::UndoGit => ShortcutScope::Workspace,
            _ => ShortcutScope::Global,
        }
    }

    pub fn default_chord(self) -> KeyChord {
        match self {
            Self::CommandPalette => KeyChord::primary(ShortcutKey::P),
            Self::OpenCloneWizard => KeyChord::primary_shift(ShortcutKey::O),
            Self::OpenPreferences => KeyChord::primary(ShortcutKey::Comma),
            Self::SaveConflict => KeyChord::primary(ShortcutKey::S),
            Self::ConflictUndo => KeyChord::primary(ShortcutKey::Z),
            Self::ConflictRedo => KeyChord::primary_shift(ShortcutKey::Z),
            Self::FindInDiff => KeyChord::primary(ShortcutKey::F),
            Self::RefreshRepo => KeyChord::plain(ShortcutKey::F5),
            Self::PerspectiveWorkingTree => KeyChord::alt(ShortcutKey::Num1),
            Self::PerspectiveLogGraph => KeyChord::alt(ShortcutKey::Num2),
            Self::PerspectiveStandard => KeyChord::alt(ShortcutKey::Num3),
            Self::PerspectiveConflictSolver => KeyChord::alt(ShortcutKey::Num4),
            Self::PerspectiveDeepGit => KeyChord::alt(ShortcutKey::Num5),
            Self::PerspectiveHosting => KeyChord::alt(ShortcutKey::Num6),
            Self::UndoGit => KeyChord::primary(ShortcutKey::Z),
            Self::ZoomIn => KeyChord::primary(ShortcutKey::Equals),
            Self::ZoomOut => KeyChord::primary(ShortcutKey::Minus),
            Self::ZoomReset => KeyChord::primary(ShortcutKey::Num0),
        }
    }
}

/// User-customizable keyboard shortcut table with resilient partial deserialization and scope-aware conflict checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeybindingsConfig {
    pub bindings: std::collections::BTreeMap<ShortcutAction, KeyChord>,
}

impl Default for KeybindingsConfig {
    fn default() -> Self {
        let mut bindings = std::collections::BTreeMap::new();
        for &action in ShortcutAction::all() {
            bindings.insert(action, action.default_chord());
        }
        Self { bindings }
    }
}

impl<'de> Deserialize<'de> for KeybindingsConfig {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct RawKeybindingsConfig {
            #[serde(default)]
            bindings: Option<std::collections::BTreeMap<String, serde_json::Value>>,
        }

        let Some(raw) = Option::<RawKeybindingsConfig>::deserialize(deserializer)? else {
            return Ok(Self::default());
        };
        let mut cfg = Self::default();
        if let Some(bindings) = raw.bindings {
            for (id, val) in bindings {
                if let Some(action) = ShortcutAction::from_id(&id)
                    && let Ok(chord) = serde_json::from_value::<KeyChord>(val)
                {
                    cfg.bindings.insert(action, chord);
                }
            }
        }
        Ok(cfg)
    }
}

impl KeybindingsConfig {
    pub fn get(&self, action: ShortcutAction) -> KeyChord {
        self.bindings
            .get(&action)
            .copied()
            .unwrap_or_else(|| action.default_chord())
    }

    pub fn set(&mut self, action: ShortcutAction, chord: KeyChord) {
        self.bindings.insert(action, chord);
    }

    pub fn reset_action(&mut self, action: ShortcutAction) {
        self.bindings.insert(action, action.default_chord());
    }

    pub fn reset_to_defaults(&mut self) {
        *self = Self::default();
    }

    pub fn is_customized(&self, action: ShortcutAction) -> bool {
        self.get(action) != action.default_chord()
    }

    pub fn ensure_defaults(&mut self) {
        for &action in ShortcutAction::all() {
            self.bindings
                .entry(action)
                .or_insert_with(|| action.default_chord());
        }
    }

    pub fn find_conflicts(&self) -> Vec<(ShortcutAction, ShortcutAction, KeyChord)> {
        let actions = ShortcutAction::all();
        let mut conflicts = Vec::new();
        for (i, &a) in actions.iter().enumerate() {
            let chord_a = self.get(a);
            for &b in &actions[i + 1..] {
                if a.scope().overlaps(b.scope()) && chord_a == self.get(b) {
                    conflicts.push((a, b, chord_a));
                }
            }
        }
        conflicts
    }

    pub fn conflicts_for(&self, action: ShortcutAction) -> Vec<ShortcutAction> {
        let chord = self.get(action);
        ShortcutAction::all()
            .iter()
            .copied()
            .filter(|&other| {
                other != action && action.scope().overlaps(other.scope()) && self.get(other) == chord
            })
            .collect()
    }
}

/// Collapsible repository group folder metadata for the workspace sidebar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoGroupMeta {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub collapsed: bool,
}

/// Persistent application configuration stored in `~/.config/clevergit/config.json`.
#[derive(Clone, Serialize, Deserialize)]
pub struct WorkspaceConfig {
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub dark_mode: bool,
    #[serde(default)]
    pub language: LanguagePreference,
    #[serde(default)]
    pub active_perspective: WindowPerspective,
    #[serde(default)]
    pub standard_sub_view: StandardSubView,
    #[serde(default)]
    pub file_filter: FileFilterConfig,
    #[serde(default)]
    pub repositories: Vec<RepositoryEntry>,
    #[serde(default)]
    pub open_repo_tabs: Vec<PathBuf>,
    #[serde(default)]
    pub active_repo_path: Option<PathBuf>,
    #[serde(default = "default_ref_group_spec")]
    pub ref_group_spec: String,
    #[serde(default)]
    pub git_flow: GitFlowConfig,
    #[serde(default)]
    pub feature_flow: FeatureFlowConfig,
    #[serde(default)]
    pub ai: AiSettings,
    #[serde(default = "default_ai_prompt_templates")]
    pub ai_prompt_templates: Vec<AiPromptTemplate>,
    #[serde(default)]
    pub hosting_accounts: Vec<HostingAccount>,
    #[serde(default = "default_true")]
    pub pull_rebase_by_default: bool,
    #[serde(default = "default_true")]
    pub auto_stash_on_pull: bool,
    #[serde(default = "default_true")]
    pub auto_stash_on_checkout: bool,
    #[serde(default)]
    pub sign_commits: bool,
    #[serde(default)]
    pub show_submodule_files_recursive: bool,
    #[serde(default)]
    pub journal_aux_branch: Option<String>,
    #[serde(default)]
    pub bugtraq_rules: Vec<BugtraqRule>,
    #[serde(default)]
    pub external_diff_tool: Option<ExternalToolCommand>,
    #[serde(default)]
    pub external_merge_tool: Option<ExternalToolCommand>,
    #[serde(default)]
    pub external_custom_tools: Vec<ExternalCustomTool>,
    #[serde(default)]
    pub jira: JiraConfig,
    #[serde(default)]
    pub ci_connectors: Vec<CiConnectorConfig>,
    #[serde(default)]
    pub spell_check: SpellCheckConfig,
    #[serde(default)]
    pub coding_agent: CodingAgentConfig,
    #[serde(default)]
    pub layout: WorkspaceLayoutConfig,
    #[serde(default)]
    pub diff: DiffPreferencesConfig,
    #[serde(default = "default_true")]
    pub auto_fetch_enabled: bool,
    #[serde(
        default = "default_auto_fetch_interval_mins",
        serialize_with = "serialize_auto_fetch_interval_mins",
        deserialize_with = "deserialize_auto_fetch_interval_mins"
    )]
    pub auto_fetch_interval_mins: u32,
    #[serde(
        default = "default_ui_zoom",
        serialize_with = "serialize_ui_zoom",
        deserialize_with = "deserialize_ui_zoom"
    )]
    pub ui_zoom: f32,
    #[serde(default)]
    pub keybindings: KeybindingsConfig,
    #[serde(default)]
    pub repo_groups: Vec<RepoGroupMeta>,
}

impl std::fmt::Debug for WorkspaceConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkspaceConfig")
            .field("schema_version", &self.schema_version)
            .field("dark_mode", &self.dark_mode)
            .field("language", &self.language)
            .field("active_perspective", &self.active_perspective)
            .field("standard_sub_view", &self.standard_sub_view)
            .field("file_filter", &self.file_filter)
            .field("repositories", &self.repositories)
            .field("open_repo_tabs", &self.open_repo_tabs)
            .field("active_repo_path", &self.active_repo_path)
            .field("ref_group_spec", &self.ref_group_spec)
            .field("git_flow", &self.git_flow)
            .field("feature_flow", &self.feature_flow)
            .field("ai", &self.ai)
            .field("hosting_accounts", &self.hosting_accounts)
            .field("pull_rebase_by_default", &self.pull_rebase_by_default)
            .field("auto_stash_on_pull", &self.auto_stash_on_pull)
            .field("auto_stash_on_checkout", &self.auto_stash_on_checkout)
            .field("sign_commits", &self.sign_commits)
            .field("jira", &self.jira)
            .field("ci_connectors", &self.ci_connectors)
            .field("coding_agent", &self.coding_agent)
            .field("layout", &self.layout)
            .field("diff", &self.diff)
            .field("auto_fetch_enabled", &self.auto_fetch_enabled)
            .field("auto_fetch_interval_mins", &self.auto_fetch_interval_mins)
            .field("ui_zoom", &self.ui_zoom)
            .field("keybindings", &self.keybindings)
            .field("repo_groups", &self.repo_groups)
            .finish()
    }
}

impl Default for WorkspaceConfig {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_CONFIG_SCHEMA_VERSION,
            dark_mode: false, // SmartGit Light Theme as in screenshot by default (toggleable in 1 click)
            language: LanguagePreference::SystemDefault,
            active_perspective: WindowPerspective::WorkingTree,
            standard_sub_view: StandardSubView::LocalFiles,
            file_filter: FileFilterConfig::default(),
            repositories: Vec::new(),
            open_repo_tabs: Vec::new(),
            active_repo_path: None,
            ref_group_spec: default_ref_group_spec(),
            git_flow: GitFlowConfig::default(),
            feature_flow: FeatureFlowConfig::default(),
            ai: AiSettings::default(),
            ai_prompt_templates: default_ai_prompt_templates(),
            hosting_accounts: Vec::new(),
            pull_rebase_by_default: true,
            auto_stash_on_pull: true,
            auto_stash_on_checkout: true,
            sign_commits: false,
            show_submodule_files_recursive: false,
            journal_aux_branch: None,
            bugtraq_rules: Vec::new(),
            external_diff_tool: None,
            external_merge_tool: None,
            external_custom_tools: Vec::new(),
            jira: JiraConfig::default(),
            ci_connectors: Vec::new(),
            spell_check: SpellCheckConfig::default(),
            coding_agent: CodingAgentConfig::default(),
            layout: WorkspaceLayoutConfig::default(),
            diff: DiffPreferencesConfig::default(),
            auto_fetch_enabled: true,
            auto_fetch_interval_mins: DEFAULT_AUTO_FETCH_INTERVAL_MINS,
            ui_zoom: DEFAULT_UI_ZOOM,
            keybindings: KeybindingsConfig::default(),
            repo_groups: Vec::new(),
        }
    }
}

impl WorkspaceConfig {
    pub fn i18n(&self) -> &'static I18n {
        I18n::for_lang(self.language.resolve())
    }

    pub fn effective_auto_fetch_interval_mins(&self) -> u32 {
        self.auto_fetch_interval_mins
            .clamp(MIN_AUTO_FETCH_INTERVAL_MINS, MAX_AUTO_FETCH_INTERVAL_MINS)
    }

    pub fn effective_ui_zoom(&self) -> f32 {
        if self.ui_zoom.is_finite() {
            self.ui_zoom.clamp(MIN_UI_ZOOM, MAX_UI_ZOOM)
        } else {
            DEFAULT_UI_ZOOM
        }
    }

    pub fn set_ui_zoom(&mut self, zoom: f32) -> f32 {
        let clamped = if zoom.is_finite() {
            ((zoom.clamp(MIN_UI_ZOOM, MAX_UI_ZOOM)) * 100.0).round() / 100.0
        } else {
            DEFAULT_UI_ZOOM
        };
        self.ui_zoom = clamped;
        clamped
    }

    pub fn zoom_in(&mut self) -> f32 {
        self.set_ui_zoom(self.effective_ui_zoom() + 0.1)
    }

    pub fn zoom_out(&mut self) -> f32 {
        self.set_ui_zoom(self.effective_ui_zoom() - 0.1)
    }

    pub fn zoom_reset(&mut self) -> f32 {
        self.ui_zoom = DEFAULT_UI_ZOOM;
        DEFAULT_UI_ZOOM
    }

    pub fn ensure_repo_group(&mut self, name: &str) -> Option<String> {
        let clean = name.trim();
        if clean.is_empty() {
            return None;
        }
        if let Some(existing) = self.repo_groups.iter_mut().find(|g| g.name.trim() == clean) {
            if existing.name != clean {
                existing.name = clean.to_string();
            }
        } else {
            self.repo_groups.push(RepoGroupMeta {
                name: clean.to_string(),
                collapsed: false,
            });
        }
        Some(clean.to_string())
    }

    pub fn rename_repo_group(&mut self, old_name: &str, new_name: &str) -> bool {
        let old_clean = old_name.trim();
        let new_clean = new_name.trim();
        if old_clean.is_empty() || new_clean.is_empty() || old_clean == new_clean {
            return false;
        }
        let target_exists = self.repo_groups.iter().any(|g| g.name.trim() == new_clean);
        let mut touched = false;
        if target_exists {
            let before = self.repo_groups.len();
            self.repo_groups.retain(|g| g.name.trim() != old_clean);
            if self.repo_groups.len() != before {
                touched = true;
            }
        } else {
            for meta in &mut self.repo_groups {
                if meta.name.trim() == old_clean {
                    meta.name = new_clean.to_string();
                    touched = true;
                }
            }
        }
        for repo in &mut self.repositories {
            if repo.group.as_deref().map(str::trim) == Some(old_clean) {
                repo.group = Some(new_clean.to_string());
                touched = true;
            }
        }
        if touched {
            self.sync_repo_groups_from_repositories();
        }
        touched
    }

    pub fn delete_repo_group(&mut self, name: &str) -> bool {
        let clean = name.trim();
        if clean.is_empty() {
            return false;
        }
        let before = self.repo_groups.len();
        self.repo_groups.retain(|g| g.name.trim() != clean);
        let mut changed = self.repo_groups.len() != before;
        for repo in &mut self.repositories {
            if repo.group.as_deref().map(str::trim) == Some(clean) {
                repo.group = None;
                changed = true;
            }
        }
        changed
    }

    pub fn set_repo_group(&mut self, repo_path: &Path, group_name: Option<&str>) -> bool {
        let normalized_group = group_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let canonical = repo_path.canonicalize().ok();
        let mut updated = false;
        for repo in &mut self.repositories {
            let matches_path = repo.path == repo_path
                || canonical
                    .as_ref()
                    .is_some_and(|c| repo.path == *c || repo.path.canonicalize().ok().as_ref() == Some(c));
            if matches_path {
                repo.group = normalized_group.clone();
                updated = true;
            }
        }
        if updated && let Some(ref g) = normalized_group {
            self.ensure_repo_group(g);
        }
        updated
    }

    pub fn is_repo_group_collapsed(&self, name: &str) -> bool {
        let clean = name.trim();
        if clean.is_empty() {
            return false;
        }
        self.repo_groups
            .iter()
            .find(|g| g.name.trim() == clean)
            .is_some_and(|g| g.collapsed)
    }

    pub fn set_repo_group_collapsed(&mut self, name: &str, collapsed: bool) -> bool {
        let clean = name.trim();
        if clean.is_empty() {
            return false;
        }
        let mut found = false;
        for meta in &mut self.repo_groups {
            if meta.name.trim() == clean {
                meta.name = clean.to_string();
                meta.collapsed = collapsed;
                found = true;
            }
        }
        if !found {
            self.repo_groups.push(RepoGroupMeta {
                name: clean.to_string(),
                collapsed,
            });
        }
        true
    }

    pub fn toggle_repo_group_collapsed(&mut self, name: &str) -> bool {
        let next = !self.is_repo_group_collapsed(name);
        self.set_repo_group_collapsed(name, next);
        next
    }

    pub fn all_repo_group_names(&self) -> Vec<String> {
        let mut out = Vec::new();
        for g in &self.repo_groups {
            let clean = g.name.trim();
            if !clean.is_empty() && !out.iter().any(|existing| existing == clean) {
                out.push(clean.to_string());
            }
        }
        for repo in &self.repositories {
            if let Some(clean) = repo.group.as_deref().map(str::trim).filter(|s| !s.is_empty())
                && !out.iter().any(|existing| existing == clean)
            {
                out.push(clean.to_string());
            }
        }
        out
    }

    pub fn repositories_in_group(&self, group_name: Option<&str>) -> Vec<&RepositoryEntry> {
        let target = group_name.map(str::trim).filter(|s| !s.is_empty());
        self.repositories
            .iter()
            .filter(|r| r.group.as_deref().map(str::trim).filter(|s| !s.is_empty()) == target)
            .collect()
    }

    fn sync_repo_groups_from_repositories(&mut self) {
        let mut normalized: Vec<RepoGroupMeta> = Vec::with_capacity(self.repo_groups.len());
        for g in &self.repo_groups {
            let clean = g.name.trim();
            if !clean.is_empty() && !normalized.iter().any(|existing| existing.name == clean) {
                normalized.push(RepoGroupMeta {
                    name: clean.to_string(),
                    collapsed: g.collapsed,
                });
            }
        }
        self.repo_groups = normalized;

        for repo in &mut self.repositories {
            repo.group = repo
                .group
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
        }

        let extra: Vec<String> = self
            .repositories
            .iter()
            .filter_map(|r| r.group.clone())
            .collect();
        for name in extra {
            self.ensure_repo_group(&name);
        }
    }

    pub fn config_file_path() -> PathBuf {
        let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        base.join("clevergit").join("config.json")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::config_file_path(), &OsKeyringStore)
    }

    pub fn load_from(path: &Path, store: &dyn SecretStore) -> Self {
        let Ok(raw_bytes) = fs::read(path) else {
            return Self::default();
        };
        let parsed_cfg = std::str::from_utf8(&raw_bytes)
            .ok()
            .and_then(|text| serde_json::from_str::<Self>(text).ok());
        if let Some(mut cfg) = parsed_cfg {
            let mut needs_disk_rewrite = cfg.schema_version < CURRENT_CONFIG_SCHEMA_VERSION;
            let mut all_secrets_migrated = true;

            // Migrate or hydrate AI API key BEFORE post-load OpenAI check
            if !cfg.ai.api_key.trim().is_empty() {
                let secret = cfg.ai.api_key.trim().to_string();
                match store.set_secret(AI_API_KEY_ACCOUNT, &secret) {
                    Ok(()) => {
                        cfg.ai.api_key = secret;
                        needs_disk_rewrite = true;
                    }
                    Err(err) => {
                        eprintln!("Keyring migration warning (ai/api_key): {err}");
                        all_secrets_migrated = false;
                    }
                }
            } else if let Ok(Some(secret)) = store.get_secret(AI_API_KEY_ACCOUNT) {
                cfg.ai.api_key = secret;
            }

            // Migrate or hydrate hosting account tokens & refresh_tokens (including stable account_id migration)
            for acct in &mut cfg.hosting_accounts {
                let legacy_tok_key = acct.legacy_keyring_account_key();
                let legacy_ref_key = acct.legacy_keyring_refresh_account_key();
                let fallback_keys = acct.legacy_fallback_account_keys();
                let had_stable_id = !acct.account_id.trim().is_empty();

                if acct.token.trim().is_empty() {
                    let cur_key = acct.keyring_account_key();
                    if let Ok(Some(secret)) = store.get_secret(&cur_key) {
                        acct.token = secret;
                    } else if cur_key != legacy_tok_key
                        && let Ok(Some(secret)) = store.get_secret(&legacy_tok_key)
                    {
                        acct.token = secret;
                    } else {
                        for fk in &fallback_keys {
                            if let Ok(Some(secret)) = store.get_secret(fk) {
                                acct.token = secret;
                                break;
                            }
                        }
                    }
                }

                if acct.refresh_token.trim().is_empty() {
                    let cur_ref = acct.keyring_refresh_account_key();
                    if let Ok(Some(secret)) = store.get_secret(&cur_ref) {
                        acct.refresh_token = secret;
                    } else if cur_ref != legacy_ref_key
                        && let Ok(Some(secret)) = store.get_secret(&legacy_ref_key)
                    {
                        acct.refresh_token = secret;
                    } else {
                        for fk in &fallback_keys {
                            let fk_ref = format!("{fk}/refresh_token");
                            if let Ok(Some(secret)) = store.get_secret(&fk_ref) {
                                acct.refresh_token = secret;
                                break;
                            }
                        }
                    }
                }

                acct.ensure_account_id();
                if !had_stable_id {
                    needs_disk_rewrite = true;
                }

                let key = acct.keyring_account_key();
                if !acct.token.trim().is_empty() {
                    let secret = acct.token.trim().to_string();
                    match store.set_secret(&key, &secret) {
                        Ok(()) => {
                            acct.token = secret;
                            if key != legacy_tok_key {
                                let _ = store.delete_secret(&legacy_tok_key);
                            }
                            needs_disk_rewrite = true;
                        }
                        Err(err) => {
                            eprintln!("Keyring migration warning ({key}): {err}");
                            all_secrets_migrated = false;
                        }
                    }
                }

                let refresh_key = acct.keyring_refresh_account_key();
                if !acct.refresh_token.trim().is_empty() {
                    let secret = acct.refresh_token.trim().to_string();
                    match store.set_secret(&refresh_key, &secret) {
                        Ok(()) => {
                            acct.refresh_token = secret;
                            if refresh_key != legacy_ref_key {
                                let _ = store.delete_secret(&legacy_ref_key);
                            }
                            needs_disk_rewrite = true;
                        }
                        Err(err) => {
                            eprintln!("Keyring migration warning ({refresh_key}): {err}");
                            all_secrets_migrated = false;
                        }
                    }
                }
            }

            // Hydrate or migrate Jira API token
            if !cfg.jira.api_token.trim().is_empty() {
                let secret = cfg.jira.api_token.trim().to_string();
                match store.set_secret(JIRA_API_TOKEN_ACCOUNT, &secret) {
                    Ok(()) => {
                        cfg.jira.api_token = secret;
                        needs_disk_rewrite = true;
                    }
                    Err(err) => {
                        eprintln!("Keyring migration warning ({JIRA_API_TOKEN_ACCOUNT}): {err}");
                        all_secrets_migrated = false;
                    }
                }
            } else if let Ok(Some(secret)) = store.get_secret(JIRA_API_TOKEN_ACCOUNT) {
                cfg.jira.api_token = secret;
            }

            // Hydrate or migrate CI connector API tokens
            for (idx, ci) in cfg.ci_connectors.iter_mut().enumerate() {
                let ci_key = ci_connector_account_key(idx, &ci.name);
                if !ci.api_token.trim().is_empty() {
                    let secret = ci.api_token.trim().to_string();
                    match store.set_secret(&ci_key, &secret) {
                        Ok(()) => {
                            ci.api_token = secret;
                            needs_disk_rewrite = true;
                        }
                        Err(err) => {
                            eprintln!("Keyring migration warning ({ci_key}): {err}");
                            all_secrets_migrated = false;
                        }
                    }
                } else if let Ok(Some(secret)) = store.get_secret(&ci_key) {
                    ci.api_token = secret;
                }
            }

            if needs_disk_rewrite && all_secrets_migrated {
                cfg.schema_version = CURRENT_CONFIG_SCHEMA_VERSION;
                let _ = cfg.write_config_file_atomic(path);
            }

            // Auto-upgrade unconfigured OpenAI default to Gemini via agy
            if cfg.ai.provider == AiProviderKind::OpenAi && cfg.ai.api_key.trim().is_empty() {
                cfg.ai.provider = AiProviderKind::GeminiAgy;
                cfg.ai.model = AiProviderKind::GeminiAgy.default_model().to_string();
            }
            if cfg.ai.agy_binary.trim().is_empty() {
                cfg.ai.agy_binary = default_agy_binary();
            }
            if cfg.ai.commit_prompt.trim().is_empty() {
                cfg.ai.commit_prompt = default_commit_prompt();
            }
            if cfg.ai.reword_prompt.trim().is_empty() {
                cfg.ai.reword_prompt = default_reword_prompt();
            }
            cfg.auto_fetch_interval_mins = cfg.effective_auto_fetch_interval_mins();
            cfg.ui_zoom = cfg.effective_ui_zoom();
            cfg.keybindings.ensure_defaults();
            cfg.sync_repo_groups_from_repositories();
            return cfg;
        }

        // Non-empty unreadable/corrupt config: preserve backup at `<path>.corrupt` before falling back
        if !raw_bytes.is_empty() {
            let mut backup_os = path.as_os_str().to_os_string();
            backup_os.push(".corrupt");
            let backup_path = PathBuf::from(backup_os);
            match fs::copy(path, &backup_path) {
                Ok(_) => {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let _ = fs::set_permissions(&backup_path, fs::Permissions::from_mode(0o600));
                    }
                }
                Err(err) => {
                    eprintln!(
                        "Failed to back up corrupt config '{}' to '{}': {err}",
                        path.display(),
                        backup_path.display()
                    );
                }
            }
        }
        Self::default()
    }

    fn write_config_file_atomic(&self, path: &Path) -> Result<()> {
        let parent_dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent_dir)?;

        let mut normalized = self.clone();
        normalized.auto_fetch_interval_mins = normalized.effective_auto_fetch_interval_mins();
        normalized.ui_zoom = normalized.effective_ui_zoom();
        normalized.sync_repo_groups_from_repositories();
        let json = serde_json::to_string_pretty(&normalized)?;
        let mut tmp = tempfile::Builder::new()
            .prefix(".config.json.tmp.")
            .tempfile_in(parent_dir)?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o600))?;
        }

        tmp.write_all(json.as_bytes())?;
        tmp.as_file().sync_all()?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o600))?;
        }

        tmp.persist(path)
            .map_err(|e| anyhow::anyhow!("Atomic config persist failed: {}", e.error))?;
        Ok(())
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::config_file_path(), &OsKeyringStore)
    }

    pub fn save_to(&self, path: &Path, store: &dyn SecretStore) -> Result<()> {
        self.write_config_file_atomic(path)?;

        let mut first_err: Option<anyhow::Error> = None;
        let mut record_res = |res: Result<()>| {
            if let Err(err) = res
                && first_err.is_none()
            {
                first_err = Some(err);
            }
        };

        if !self.ai.api_key.trim().is_empty() {
            record_res(store.set_secret(AI_API_KEY_ACCOUNT, self.ai.api_key.trim()));
        } else {
            let _ = store.delete_secret(AI_API_KEY_ACCOUNT);
        }

        for acct in &self.hosting_accounts {
            let key = acct.keyring_account_key();
            if !acct.token.trim().is_empty() {
                record_res(store.set_secret(&key, acct.token.trim()));
            } else {
                let _ = store.delete_secret(&key);
            }
            let refresh_key = acct.keyring_refresh_account_key();
            if !acct.refresh_token.trim().is_empty() {
                record_res(store.set_secret(&refresh_key, acct.refresh_token.trim()));
            } else {
                let _ = store.delete_secret(&refresh_key);
            }
        }

        if !self.jira.api_token.trim().is_empty() {
            record_res(store.set_secret(JIRA_API_TOKEN_ACCOUNT, self.jira.api_token.trim()));
        } else {
            let _ = store.delete_secret(JIRA_API_TOKEN_ACCOUNT);
        }
        for (idx, ci) in self.ci_connectors.iter().enumerate() {
            let ci_key = ci_connector_account_key(idx, &ci.name);
            if !ci.api_token.trim().is_empty() {
                record_res(store.set_secret(&ci_key, ci.api_token.trim()));
            } else {
                let _ = store.delete_secret(&ci_key);
            }
        }

        if let Some(err) = first_err {
            return Err(err);
        }
        Ok(())
    }

    pub fn delete_hosting_account_secret(acct: &HostingAccount) -> Result<()> {
        Self::delete_hosting_account_secret_with_store(acct, &OsKeyringStore)
    }

    pub fn delete_hosting_account_secret_with_store(
        acct: &HostingAccount,
        store: &dyn SecretStore,
    ) -> Result<()> {
        let key = acct.keyring_account_key();
        let ref_key = acct.keyring_refresh_account_key();
        let legacy_key = acct.legacy_keyring_account_key();
        let legacy_ref = acct.legacy_keyring_refresh_account_key();
        store.delete_secret(&key)?;
        store.delete_secret(&ref_key)?;
        if legacy_key != key {
            let _ = store.delete_secret(&legacy_key);
            let _ = store.delete_secret(&legacy_ref);
        }
        Ok(())
    }

    pub fn select_or_insert_repository_in_memory(&mut self, path: &Path) -> PathBuf {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        if !self.repositories.iter().any(|r| r.path == canonical) {
            let name = canonical
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("repository")
                .to_string();
            self.repositories.push(RepositoryEntry {
                name,
                path: canonical.clone(),
                group: None,
                favorite: false,
            });
        }
        if !self.open_repo_tabs.contains(&canonical) {
            self.open_repo_tabs.push(canonical.clone());
        }
        self.active_repo_path = Some(canonical.clone());
        canonical
    }

    pub fn add_or_select_repository(&mut self, path: &Path) -> Result<()> {
        self.add_or_select_repository_to(path, &Self::config_file_path(), &OsKeyringStore)
    }

    pub fn add_or_select_repository_to(
        &mut self,
        path: &Path,
        config_path: &Path,
        store: &dyn SecretStore,
    ) -> Result<()> {
        self.select_or_insert_repository_in_memory(path);
        self.save_to(config_path, store)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ref_group_rule_parsing_and_matching() {
        let rules = RefGroupRule::parse_spec(
            "build:refs/tags/build-(?<name>.*),version:refs/tags/\\d+\\.\\d+.*",
        );
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].title, "build");
        let m1 = rules[0].match_ref("refs/tags/build-451").expect("matches build tag");
        assert_eq!(m1.short_name, "451");

        let m2 = rules[1].match_ref("refs/tags/26.1.057").expect("matches version tag");
        assert_eq!(m2.short_name, "26.1.057");
    }

    #[test]
    fn test_redacted_debug_never_leaks_secrets() {
        let mut cfg = WorkspaceConfig::default();
        cfg.ai.api_key = "sk-super-secret-999".to_string();
        cfg.hosting_accounts.push(HostingAccount {
            account_id: String::new(),
            kind: HostingProviderKind::GitHub,
            provider_name: "GitHub".to_string(),
            host_url: "https://github.com".to_string(),
            username: "alice".to_string(),
            token: "ghp_super_secret_888".to_string(),
            refresh_token: "ghr_super_secret_777".to_string(),
            expires_at: Some(1_700_000_000),
            verified: true,
            last_status: "OK".to_string(),
            use_for_git_https: true,
        });

        let dbg_cfg = format!("{cfg:?}");
        let dbg_ai = format!("{:?}", &cfg.ai);
        let dbg_acct = format!("{:?}", &cfg.hosting_accounts[0]);

        for out in [&dbg_cfg, &dbg_ai, &dbg_acct] {
            assert!(out.contains("[REDACTED]"));
            assert!(!out.contains("sk-super-secret-999"));
            assert!(!out.contains("ghp_super_secret_888"));
            assert!(!out.contains("ghr_super_secret_777"));
        }
    }

    #[test]
    fn test_partial_legacy_json_serde_defaults() {
        let empty: WorkspaceConfig = serde_json::from_str("{}").expect("empty JSON parses");
        assert_eq!(empty.schema_version, 0);
        assert!(empty.pull_rebase_by_default);
        assert!(empty.auto_stash_on_pull);
        assert!(empty.auto_stash_on_checkout);
        assert_eq!(empty.language, LanguagePreference::SystemDefault);
        assert_eq!(empty.active_perspective, WindowPerspective::WorkingTree);

        let partial: WorkspaceConfig = serde_json::from_str(
            r#"{
                "dark_mode": true,
                "hosting_accounts": [
                    { "provider_name": "GitHub", "host_url": "https://github.com" }
                ]
            }"#,
        )
        .expect("partial JSON parses");
        assert!(partial.dark_mode);
        assert_eq!(partial.hosting_accounts.len(), 1);
        assert!(partial.hosting_accounts[0].use_for_git_https);
        assert_eq!(partial.ai.provider, AiProviderKind::GeminiAgy);
    }

    #[test]
    fn test_atomic_save_0600_and_keyring_secret_isolation() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let cfg_path = dir.path().join("config.json");
        let store = MemorySecretStore::new();

        let mut cfg = WorkspaceConfig::default();
        cfg.ai.provider = AiProviderKind::OpenAi;
        cfg.ai.api_key = "sk-openai-test-secret".to_string();
        cfg.hosting_accounts.push(HostingAccount {
            account_id: String::new(),
            kind: HostingProviderKind::GitHub,
            provider_name: "GitHub".to_string(),
            host_url: "https://github.com".to_string(),
            username: "devuser".to_string(),
            token: "ghp_secret_token_123".to_string(),
            refresh_token: "ghr_refresh_secret_456".to_string(),
            expires_at: Some(1_800_000_000),
            verified: true,
            last_status: "OK".to_string(),
            use_for_git_https: true,
        });

        cfg.save_to(&cfg_path, &store).expect("save_to succeeds");
        assert!(cfg_path.exists());

        let disk_text = fs::read_to_string(&cfg_path).expect("read config.json");
        assert!(disk_text.contains("\"schema_version\": 2"));
        assert!(!disk_text.contains("sk-openai-test-secret"));
        assert!(!disk_text.contains("ghp_secret_token_123"));
        assert!(!disk_text.contains("ghr_refresh_secret_456"));
        assert!(!disk_text.contains("\"api_key\""));
        assert!(!disk_text.contains("\"token\""));
        assert!(!disk_text.contains("\"refresh_token\""));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&cfg_path)
                .expect("metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Verify no leftover temp files
        for entry in fs::read_dir(dir.path()).expect("read_dir") {
            let name = entry.unwrap().file_name().to_string_lossy().to_string();
            assert!(!name.starts_with(".config.json.tmp."), "leftover tmp: {name}");
        }

        let loaded = WorkspaceConfig::load_from(&cfg_path, &store);
        assert_eq!(loaded.ai.provider, AiProviderKind::OpenAi);
        assert_eq!(loaded.ai.api_key, "sk-openai-test-secret");
        assert_eq!(loaded.hosting_accounts.len(), 1);
        assert_eq!(loaded.hosting_accounts[0].token, "ghp_secret_token_123");
        assert_eq!(
            loaded.hosting_accounts[0].refresh_token,
            "ghr_refresh_secret_456"
        );
        assert_eq!(loaded.hosting_accounts[0].expires_at, Some(1_800_000_000));

        WorkspaceConfig::delete_hosting_account_secret_with_store(
            &loaded.hosting_accounts[0],
            &store,
        )
        .expect("delete secret succeeds");
        let after_del = WorkspaceConfig::load_from(&cfg_path, &store);
        assert!(after_del.hosting_accounts[0].token.is_empty());
        assert!(after_del.hosting_accounts[0].refresh_token.is_empty());
    }

    #[test]
    fn test_stable_account_id_preserves_keyring_secrets_across_username_update() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let cfg_path = dir.path().join("config.json");
        let store = MemorySecretStore::new();

        let mut acct = HostingAccount {
            account_id: String::new(),
            kind: HostingProviderKind::Bitbucket,
            provider_name: "Bitbucket".to_string(),
            host_url: "https://bitbucket.org".to_string(),
            username: "user@example.com".to_string(),
            token: "bb_tok_initial".to_string(),
            refresh_token: "bb_ref_initial".to_string(),
            expires_at: Some(1_900_000_000),
            verified: true,
            last_status: "OK".to_string(),
            use_for_git_https: true,
        };
        acct.ensure_account_id();
        let stable_id = acct.account_id.clone();
        assert!(!stable_id.is_empty());

        let mut cfg = WorkspaceConfig::default();
        cfg.hosting_accounts.push(acct);
        cfg.save_to(&cfg_path, &store).expect("initial save");

        // Simulate verify/OAuth updating username from email to login handle
        let mut reloaded = WorkspaceConfig::load_from(&cfg_path, &store);
        assert_eq!(reloaded.hosting_accounts[0].account_id, stable_id);
        assert_eq!(reloaded.hosting_accounts[0].token, "bb_tok_initial");
        reloaded.hosting_accounts[0].username = "new_bb_nickname".to_string();
        reloaded.save_to(&cfg_path, &store).expect("save after username update");

        // Reload again: secrets remain intact with zero orphaned entries
        let after_rename = WorkspaceConfig::load_from(&cfg_path, &store);
        assert_eq!(after_rename.hosting_accounts[0].username, "new_bb_nickname");
        assert_eq!(after_rename.hosting_accounts[0].token, "bb_tok_initial");
        assert_eq!(after_rename.hosting_accounts[0].refresh_token, "bb_ref_initial");
        assert_eq!(store.len(), 2, "must keep exactly token + refresh_token without orphans");
    }

    #[test]
    fn test_legacy_plaintext_migration_to_keyring_and_failure_safety() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let cfg_path = dir.path().join("config.json");
        let legacy_json = r#"{
            "dark_mode": true,
            "ai": {
                "provider": "OpenAi",
                "model": "gpt-5.4-mini",
                "api_key": "sk-legacy-123"
            },
            "hosting_accounts": [
                {
                    "kind": "GitLab",
                    "provider_name": "GitLab",
                    "host_url": "https://gitlab.com",
                    "username": "alice",
                    "token": "glpat-legacy-456"
                }
            ]
        }"#;
        fs::write(&cfg_path, legacy_json).expect("write legacy config");

        let store = MemorySecretStore::new();
        store.set_fail_on_write(true);

        // When keyring fails, secrets remain in memory AND are NOT wiped from disk
        let failed_mig = WorkspaceConfig::load_from(&cfg_path, &store);
        assert_eq!(failed_mig.ai.api_key, "sk-legacy-123");
        assert_eq!(failed_mig.hosting_accounts[0].token, "glpat-legacy-456");
        let disk_after_fail = fs::read_to_string(&cfg_path).expect("read config");
        assert!(disk_after_fail.contains("sk-legacy-123"));
        assert!(disk_after_fail.contains("glpat-legacy-456"));

        // Once keyring works, migration scrubs disk secrets and bumps schema_version to 2
        store.set_fail_on_write(false);
        let migrated = WorkspaceConfig::load_from(&cfg_path, &store);
        assert_eq!(migrated.schema_version, CURRENT_CONFIG_SCHEMA_VERSION);
        assert_eq!(migrated.ai.api_key, "sk-legacy-123");
        assert_eq!(migrated.hosting_accounts[0].token, "glpat-legacy-456");

        let disk_after_ok = fs::read_to_string(&cfg_path).expect("read scrubbed config");
        assert!(disk_after_ok.contains("\"schema_version\": 2"));
        assert!(!disk_after_ok.contains("sk-legacy-123"));
        assert!(!disk_after_ok.contains("glpat-legacy-456"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&cfg_path)
                .expect("metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn test_save_fail_closed_when_keyring_unavailable() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let cfg_path = dir.path().join("config.json");
        let store = MemorySecretStore::new();
        store.set_fail_on_write(true);

        let mut cfg = WorkspaceConfig::default();
        cfg.ai.api_key = "sk-never-write-to-disk".to_string();
        let res = cfg.save_to(&cfg_path, &store);
        assert!(res.is_err());

        let disk_text = fs::read_to_string(&cfg_path).expect("config exists without secret");
        assert!(!disk_text.contains("sk-never-write-to-disk"));
    }

    #[test]
    fn test_add_or_select_repository_returns_error_on_unwritable_path() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo_dir = dir.path().join("repo");
        fs::create_dir_all(&repo_dir).expect("create repo dir");

        let store = MemorySecretStore::new();
        let mut cfg = WorkspaceConfig::default();
        let invalid_cfg_path = PathBuf::from("/dev/null/clevergit_sub/config.json");
        let res = cfg.add_or_select_repository_to(&repo_dir, &invalid_cfg_path, &store);
        assert!(res.is_err());
    }

    #[test]
    fn test_compiled_file_filter_regex_and_fallback() {
        let empty = CompiledFileFilter::compile("   ", true);
        assert!(empty.is_valid_regex());
        assert!(empty.matches("src/main.rs"));

        let sub = CompiledFileFilter::compile("Main.RS", false);
        assert!(sub.is_valid_regex());
        assert!(sub.matches("crates/cg-app/src/main.rs"));
        assert!(!sub.matches("crates/cg-app/src/lib.rs"));

        let re = CompiledFileFilter::compile(r"^crates/cg-(core|git)/.*\.rs$", true);
        assert!(re.is_valid_regex());
        assert!(re.matches("crates/cg-core/src/lib.rs"));
        assert!(!re.matches("crates/cg-diff/src/lib.rs"));

        let mut cfg = FileFilterConfig {
            search_query: "[unclosed".to_string(),
            use_regex: true,
            ..FileFilterConfig::default()
        };
        let bad_re = cfg.compile_matcher();
        assert!(!bad_re.is_valid_regex());
        assert!(bad_re.matches("dir/[unclosed_file.txt"));
        assert!(!bad_re.matches("dir/normal.txt"));
        assert!(cfg.matches_query("dir/[unclosed_file.txt"));

        cfg.search_query = "^src/.*\\.rs$".to_string();
        assert!(cfg.matches_query("src/lib.rs"));
        assert!(!cfg.matches_query("tests/lib.rs"));
    }

    #[test]
    fn test_compiled_ref_group_rule_equivalence_and_precompiled_regex() {
        let spec = "build:refs/tags/build-(?<name>.*),version:refs/tags/\\d+\\.\\d+.*";
        let rules = RefGroupRule::parse_spec(spec);
        let compiled_rules = CompiledRefGroupRule::parse_and_compile_spec(spec);
        assert_eq!(rules.len(), 2);
        assert_eq!(compiled_rules.len(), 2);

        for full_ref in [
            "refs/tags/build-451",
            "refs/tags/26.1.057",
            "refs/heads/main",
        ] {
            let expected = rules.iter().find_map(|r| r.match_ref(full_ref));
            let actual = compiled_rules.iter().find_map(|r| r.match_ref(full_ref));
            assert_eq!(actual, expected);

            let via_compile = rules
                .iter()
                .map(RefGroupRule::compile)
                .find_map(|r| r.match_ref(full_ref));
            assert_eq!(via_compile, expected);
        }

        // Verify deserialized RefGroupRule initializes its skipped OnceLock lazily
        let json = serde_json::to_string(&rules[0]).expect("serialize");
        let deserialized: RefGroupRule = serde_json::from_str(&json).expect("deserialize");
        let m = deserialized
            .match_ref("refs/tags/build-999")
            .expect("lazy OnceLock compile");
        assert_eq!(m.short_name, "999");
    }

    #[test]
    fn test_select_or_insert_repository_in_memory_and_i18n_diff_keys() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo_dir = dir.path().join("my_repo");
        fs::create_dir_all(&repo_dir).expect("mkdir");

        let mut cfg = WorkspaceConfig::default();
        let canonical = cfg.select_or_insert_repository_in_memory(&repo_dir);
        assert_eq!(cfg.repositories.len(), 1);
        assert_eq!(cfg.active_repo_path.as_ref(), Some(&canonical));
        // Idempotent second call
        cfg.select_or_insert_repository_in_memory(&repo_dir);
        assert_eq!(cfg.repositories.len(), 1);

        for lang in AppLanguage::all() {
            let tr = I18n::for_lang(*lang);
            assert!(!tr.diff_binary_title.is_empty());
            assert!(!tr.diff_binary_sizes.is_empty());
            assert!(!tr.diff_truncated_notice.is_empty());
            assert!(!tr.diff_no_preview_available.is_empty());
        }
    }

    #[test]
    fn test_legacy_v2_config_without_layout_or_diff_deserializes_with_defaults() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let cfg_path = dir.path().join("config.json");
        let legacy_v2_json = r#"{
            "schema_version": 2,
            "dark_mode": true,
            "language": "Italian",
            "active_perspective": "LogGraph",
            "repositories": [
                { "name": "demo", "path": "/tmp/demo" }
            ],
            "active_repo_path": "/tmp/demo"
        }"#;
        fs::write(&cfg_path, legacy_v2_json).expect("write legacy v2 config");

        let store = MemorySecretStore::new();
        let loaded = WorkspaceConfig::load_from(&cfg_path, &store);

        assert_eq!(loaded.schema_version, CURRENT_CONFIG_SCHEMA_VERSION);
        assert!(loaded.dark_mode);
        assert_eq!(loaded.language, LanguagePreference::Italian);
        assert_eq!(loaded.active_perspective, WindowPerspective::LogGraph);
        assert_eq!(loaded.layout, WorkspaceLayoutConfig::default());
        assert_eq!(loaded.diff, DiffPreferencesConfig::default());
        assert_eq!(loaded.layout.left_sidebar_width, 255.0);
        assert_eq!(loaded.layout.wt_tile_rows.len(), 3);
        assert_eq!(loaded.layout.std_tile_rows.len(), 2);
        assert_eq!(loaded.layout.window_width, 1520.0);
        assert_eq!(loaded.layout.window_height, 920.0);
        assert_eq!(loaded.diff.diff_style, PersistedDiffStyle::SideBySide);
        assert!(loaded.diff.diff_compact);
        assert!(!loaded.diff.diff_ignore_ws);
        assert_eq!(
            loaded.diff.conflict_layout,
            PersistedConflictLayout::ThreeColumnsAll
        );
        assert!(!loaded.diff.conflict_show_base_changes);
        assert!(!loaded.diff.deepgit_investigate_mode);
    }

    #[test]
    fn test_workspace_layout_and_diff_preferences_roundtrip_0600() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let cfg_path = dir.path().join("config.json");
        let store = MemorySecretStore::new();

        let cfg = WorkspaceConfig {
            active_perspective: WindowPerspective::ConflictSolver,
            layout: WorkspaceLayoutConfig {
                left_sidebar_width: 312.5,
                left_sidebar_split_ratio: 0.62,
                left_bottom_tab: PersistedLeftBottomTab::PullRequests,
                wt_tile_rows: vec![
                    PersistedTileRow {
                        height_weight: 0.55,
                        tiles: vec![
                            (PersistedTileId::Changes, 0.7),
                            (PersistedTileId::Commit, 0.3),
                        ],
                    },
                    PersistedTileRow {
                        height_weight: 0.45,
                        tiles: vec![
                            (PersistedTileId::Files, 0.5),
                            (PersistedTileId::Journal, 0.5),
                        ],
                    },
                ],
                std_tile_rows: vec![PersistedTileRow {
                    height_weight: 1.0,
                    tiles: vec![(PersistedTileId::CommitGraph, 1.0)],
                }],
                files_split_ratio: 0.44,
                diff_sbs_split_ratio: 0.58,
                deepgit_split_ratio: 0.39,
                window_width: 1440.0,
                window_height: 900.0,
                window_x: Some(120.0),
                window_y: Some(64.0),
                window_maximized: true,
            },
            diff: DiffPreferencesConfig {
                diff_style: PersistedDiffStyle::Unified,
                diff_compact: false,
                diff_ignore_ws: true,
                diff_word_wrap: true,
                diff_detect_moves: true,
                conflict_layout: PersistedConflictLayout::LeftRightAboveMerge,
                conflict_show_base_changes: true,
                deepgit_investigate_mode: true,
            },
            ..WorkspaceConfig::default()
        };

        cfg.save_to(&cfg_path, &store).expect("save_to succeeds");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&cfg_path)
                .expect("metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        let loaded = WorkspaceConfig::load_from(&cfg_path, &store);
        assert_eq!(loaded.schema_version, CURRENT_CONFIG_SCHEMA_VERSION);
        assert!(loaded.repositories.is_empty());
        assert_eq!(loaded.active_perspective, WindowPerspective::ConflictSolver);
        assert_eq!(loaded.layout, cfg.layout);
        assert_eq!(loaded.diff, cfg.diff);
    }

    #[test]
    fn test_empty_repositories_preserves_explicit_perspective_and_defaults_missing() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let store = MemorySecretStore::new();

        let explicit_v2_path = dir.path().join("explicit_v2.json");
        fs::write(
            &explicit_v2_path,
            r#"{"schema_version": 2, "active_perspective": "ConflictSolver", "repositories": []}"#,
        )
        .expect("write explicit v2 config");
        let loaded_v2 = WorkspaceConfig::load_from(&explicit_v2_path, &store);
        assert_eq!(
            loaded_v2.active_perspective,
            WindowPerspective::ConflictSolver
        );

        let minimal_path = dir.path().join("minimal_conflict.json");
        fs::write(&minimal_path, r#"{"active_perspective": "ConflictSolver"}"#)
            .expect("write minimal config");
        let loaded_minimal = WorkspaceConfig::load_from(&minimal_path, &store);
        assert_eq!(
            loaded_minimal.active_perspective,
            WindowPerspective::ConflictSolver
        );

        let empty_path = dir.path().join("empty.json");
        fs::write(&empty_path, "{}").expect("write empty config");
        let loaded_empty = WorkspaceConfig::load_from(&empty_path, &store);
        assert_eq!(
            loaded_empty.active_perspective,
            WindowPerspective::WorkingTree
        );
    }

    #[test]
    fn test_obsidian_studio_theme_palette_tokens_and_contrast() {
        let dark = ThemePalette::dark();
        assert!(dark.dark_mode);
        assert_eq!(dark.bg_primary, RgbColor::from_hex(0x131720));
        assert_eq!(dark.bg_secondary, RgbColor::from_hex(0x161B26));
        assert_eq!(dark.bg_elevated, RgbColor::from_hex(0x1A1F2B));
        assert_eq!(dark.bg_code, RgbColor::from_hex(0x1E1F22));
        assert_eq!(dark.border_subtle, RgbColor::from_hex(0x2A3142));
        assert_eq!(dark.accent, RgbColor::from_hex(0x38BDF8));
        assert_eq!(dark.accent_mint, RgbColor::from_hex(0x34D399));
        assert_eq!(dark.accent_indigo, RgbColor::from_hex(0x6366F1));
        assert_eq!(dark.accent_amber, RgbColor::from_hex(0xF59E0B));
        assert_eq!(dark.accent_rose, RgbColor::from_hex(0xF43F5E));

        assert!(dark.text_primary.contrast_ratio(dark.bg_primary) >= 7.0);
        assert!(dark.text_primary.contrast_ratio(dark.bg_elevated) >= 7.0);
        assert!(dark.text_primary.contrast_ratio(dark.bg_code) >= 7.0);
        assert!(dark.text_muted.contrast_ratio(dark.bg_elevated) >= 4.5);
        assert!(dark.on_accent.contrast_ratio(dark.accent) >= 4.5);

        let light = ThemePalette::light();
        assert!(!light.dark_mode);
        assert_eq!(light.bg_primary, RgbColor::from_hex(0xF1F5F9));
        assert_eq!(light.bg_elevated, RgbColor::from_hex(0xFFFFFF));
        assert_eq!(light.bg_code, RgbColor::from_hex(0xFFFFFF));
        assert_eq!(light.border_subtle, RgbColor::from_hex(0xCBD5E1));
        assert_eq!(light.accent, RgbColor::from_hex(0x0969DA));

        assert!(light.text_primary.contrast_ratio(light.bg_primary) >= 7.0);
        assert!(light.text_primary.contrast_ratio(light.bg_elevated) >= 7.0);
        assert!(light.text_primary.contrast_ratio(light.bg_code) >= 7.0);
        assert!(light.text_muted.contrast_ratio(light.bg_elevated) >= 4.5);
        assert!(light.on_accent.contrast_ratio(light.accent) >= 4.5);

        // DeepGit heat-map interpolation & provider mapping sanity
        assert_eq!(dark.deepgit_heat_color(0.0), dark.heatmap_hot);
        assert_eq!(dark.deepgit_heat_color(0.5), dark.heatmap_mid);
        assert_eq!(dark.deepgit_heat_color(1.0), dark.heatmap_cold);
        assert_eq!(dark.deepgit_heat_color(f32::NAN), dark.heatmap_hot);
        assert_eq!(dark.deepgit_heat_color(f32::INFINITY), dark.heatmap_hot);
        assert_eq!(dark.deepgit_heat_color(f32::NEG_INFINITY), dark.heatmap_hot);
        assert_eq!(light.deepgit_heat_color(f32::NAN), light.heatmap_hot);
        assert_ne!(dark.deepgit_heat_color(f32::NAN), RgbColor(0, 0, 0));
        assert_ne!(dark.deepgit_heat_color(f32::INFINITY), RgbColor(0, 0, 0));
        assert_ne!(dark.deepgit_heat_color(f32::NEG_INFINITY), RgbColor(0, 0, 0));
        assert_eq!(
            dark.accent.lerp(dark.accent_rose, f32::NAN),
            dark.accent
        );
        assert_eq!(
            dark.accent.lerp(dark.accent_rose, f32::INFINITY),
            dark.accent
        );
        assert_eq!(
            dark.accent.lerp(dark.accent_rose, f32::NEG_INFINITY),
            dark.accent
        );
        for kind in HostingProviderKind::all() {
            assert_ne!(dark.provider_color(*kind), dark.bg_primary);
            assert_ne!(light.provider_color(*kind), light.bg_elevated);
        }
    }

    #[test]
    fn test_i18n_all_languages_zero_tofu_emojis_and_new_keys_populated() {
        let forbidden: &[char] = &[
            '\u{1F517}', '\u{2601}', '\u{2699}', '\u{21C4}', '\u{1F511}', '\u{2714}',
            '\u{1F510}', '\u{1F310}', '\u{26A0}', '\u{1F680}', '\u{1F4A1}', '\u{21BB}',
            '\u{1F50D}', '\u{1F512}', '\u{23F3}', '\u{1F504}', '\u{1F4C2}', '\u{2B07}',
            '\u{1F441}', '\u{1F648}', '\u{1F50C}', '\u{2728}', '\u{1F4CB}', '\u{1F525}',
            '\u{2B06}', '\u{2716}', '\u{2715}', '\u{FF0B}',
        ];
        let i18n_source = include_str!("i18n.rs");
        for ch in forbidden {
            assert!(
                !i18n_source.contains(*ch),
                "i18n.rs must not contain tofu-prone symbol {ch:?} (U+{:04X})",
                *ch as u32
            );
        }

        for lang in AppLanguage::all() {
            let tr = I18n::for_lang(*lang);
            let required_non_empty = [
                tr.rail_workspace,
                tr.rail_log_graph,
                tr.rail_deepgit,
                tr.rail_conflict_solver,
                tr.rail_hosting_prs,
                tr.rail_hosting,
                tr.rail_language,
                tr.rail_theme,
                tr.rail_preferences,
                tr.cmd_palette_placeholder,
                tr.hdr_search_placeholder,
                tr.hdr_pull,
                tr.hdr_sync,
                tr.hdr_push,
                tr.hdr_stash,
                tr.hdr_pull_rebase,
                tr.hdr_fetch_all,
                tr.hdr_push_force_lease,
                tr.hdr_push_tags,
                tr.hdr_stash_pop,
                tr.hdr_stash_list,
                tr.btn_sync,
                tr.btn_stage,
                tr.btn_unstage,
                tr.panel_files_short,
                tr.panel_changes_short,
                tr.panel_commit_short,
                tr.panel_journal_short,
                tr.col_file_name_staged,
                tr.files_working_tree,
                tr.files_staged,
                tr.changes_unified,
                tr.changes_side_by_side,
                tr.changes_compact,
                tr.changes_ignore_ws,
                tr.changes_stage_hunk,
                tr.commit_ai_compose,
                tr.dg_blame_heatmap,
                tr.dg_investigate_chain,
                tr.dg_trace_origin,
                tr.dg_origin_chain,
                tr.dg_open_in_log,
                tr.dg_ai_explain,
                tr.cs_merged_result,
                tr.cs_show_base,
                tr.cs_accept_ours,
                tr.cs_accept_theirs,
                tr.cs_accept_both,
                tr.cs_save_and_stage,
                tr.cs_conflicts_resolved,
                tr.cs_ai_suggestion,
                tr.cs_apply_suggestion,
                tr.cs_dismiss,
                tr.hosting_configured_accounts,
                tr.hosting_configure_wizard,
                tr.hosting_sync_live,
                tr.pr_tab_open,
                tr.pr_tab_draft,
                tr.pr_tab_merged,
                tr.pr_tab_overview,
                tr.pr_tab_commits,
                tr.pr_tab_files,
                tr.pr_tab_ci,
                tr.pr_new,
                tr.pr_sync_live,
                tr.pr_approve,
                tr.pr_request_changes,
                tr.pr_squash_merge,
                tr.pr_checkout_local,
                tr.clone_keyring_authenticated,
                tr.banner_merging,
                tr.banner_rebasing,
                tr.banner_cherry_picking,
                tr.banner_reverting,
                tr.banner_bisecting,
                tr.banner_detached_head,
                tr.banner_conflicts_label,
                tr.banner_open_conflict_solver,
                tr.banner_continue,
                tr.banner_skip,
                tr.banner_abort,
                tr.banner_bisect_good,
                tr.banner_bisect_bad,
                tr.banner_create_branch,
                tr.confirm_abort_op_title,
                tr.confirm_abort_op_msg,
                tr.confirm_btn_abort,
                tr.dlg_merge_title,
                tr.dlg_merge_target,
                tr.dlg_merge_mode_ff,
                tr.dlg_merge_mode_no_ff,
                tr.dlg_merge_mode_ff_only,
                tr.dlg_merge_mode_squash,
                tr.dlg_merge_no_commit,
                tr.dlg_merge_custom_msg,
                tr.btn_merge_execute,
                tr.dlg_rebase_title,
                tr.dlg_rebase_onto,
                tr.dlg_rebase_merges,
                tr.dlg_rebase_autostash,
                tr.dlg_rebase_custom_onto,
                tr.btn_rebase_execute,
                tr.dlg_irebase_title,
                tr.dlg_irebase_base,
                tr.dlg_irebase_start,
                tr.irebase_pick,
                tr.irebase_reword,
                tr.irebase_edit,
                tr.irebase_squash,
                tr.irebase_fixup,
                tr.irebase_drop,
                tr.btn_move_up,
                tr.btn_move_down,
                tr.gf_title,
                tr.gf_init_btn,
                tr.gf_tab_feature,
                tr.gf_tab_release,
                tr.gf_tab_hotfix,
                tr.gf_tab_support,
                tr.gf_name_label,
                tr.gf_version_label,
                tr.gf_base_label,
                tr.gf_start_btn,
                tr.gf_finish_btn,
                tr.gf_chk_create_tag,
                tr.gf_chk_delete_branch,
                tr.gf_tag_message_label,
                tr.gf_active_branches,
                tr.mgr_title,
                tr.mgr_tab_remotes,
                tr.mgr_tab_worktrees,
                tr.mgr_tab_submodules,
                tr.mgr_tab_reflog,
                tr.rem_add_title,
                tr.rem_name,
                tr.rem_fetch_url,
                tr.rem_push_url,
                tr.rem_btn_add,
                tr.rem_btn_update_urls,
                tr.rem_btn_rename,
                tr.rem_btn_prune,
                tr.rem_btn_remove,
                tr.confirm_remove_remote_title,
                tr.confirm_remove_remote_msg,
                tr.wt_add_title,
                tr.wt_path,
                tr.wt_branch,
                tr.wt_new_branch,
                tr.wt_btn_add,
                tr.wt_btn_open,
                tr.wt_btn_remove,
                tr.wt_btn_prune,
                tr.confirm_remove_worktree_title,
                tr.confirm_remove_worktree_msg,
                tr.sub_btn_init,
                tr.sub_btn_update_recursive,
                tr.sub_btn_sync,
                tr.sub_btn_deinit,
                tr.confirm_deinit_submodule_title,
                tr.confirm_deinit_submodule_msg,
                tr.reflog_filter_hint,
                tr.reflog_btn_refresh,
                tr.reflog_btn_checkout,
                tr.reflog_btn_cherry_pick,
                tr.reflog_btn_reset_soft,
                tr.reflog_btn_reset_mixed,
                tr.reflog_btn_reset_hard,
                tr.hint_branch_filter,
                tr.cs_undo,
                tr.cs_redo,
                tr.cs_save_blocked_title,
                tr.cs_dismiss_suggestion,
                tr.diff_search_hint,
                tr.diff_ignore_ws_empty,
                tr.binary_image_tab,
                tr.binary_hex_tab,
                tr.files_selected_count,
                tr.files_stage_selected,
                tr.files_unstage_selected,
                tr.files_discard_selected,
                tr.dg_heatmap_legend,
                tr.dnd_drop_repo_hint,
                tr.pref_spell_enable,
                tr.pref_spell_lang_mode,
                tr.pref_spell_lang_follow_gui,
                tr.pref_spell_lang_disabled,
                tr.pref_spell_lang_specific,
                tr.pref_spell_dic_path,
                tr.pref_spell_ja_auto_disabled,
                tr.commit_spell_toggle_tip,
                tr.spell_ignore_word,
                tr.hdr_undo_git_action,
                tr.undo_nothing_to_undo,
                tr.undo_applied_prefix,
                tr.undo_failed,
                tr.pref_auto_fetch_enable,
                tr.pref_auto_fetch_interval,
                tr.status_auto_fetch_active,
                tr.help_about_version,
                tr.os_open_terminal,
                tr.os_reveal_file_manager,
                tr.os_open_default_editor,
                tr.prefs_page_keybindings,
                tr.pref_ui_zoom_label,
                tr.pref_kb_title,
                tr.pref_kb_reset_defaults,
                tr.pref_kb_conflict_warn,
                tr.kb_action_clone_wizard,
                tr.kb_action_preferences,
                tr.kb_action_save_conflict,
                tr.kb_action_conflict_undo,
                tr.kb_action_conflict_redo,
                tr.commit_no_verify,
                tr.commit_load_template,
                tr.commit_co_authors,
                tr.welcome_title,
                tr.welcome_btn_clone,
                tr.pref_ai_follow_gui_lang,
                tr.pref_ai_manual_lang_override,
                tr.log_pickaxe_label,
                tr.log_load_more_500,
                tr.log_load_all,
                tr.patch_dialog_title,
                tr.img_diff_mode_sbs,
                tr.img_diff_mode_swipe,
                tr.img_diff_mode_onion,
                tr.img_diff_mode_pixel,
                tr.pr_inline_add_comment,
                tr.pr_review_submit_btn,
                tr.sb_new_group,
                tr.sb_fetch_all_repos,
                tr.stacks_title,
                tr.stacks_cascade_rebase,
                tr.ssh_mgr_title,
                tr.ssh_mgr_gen_btn,
                tr.clone_chk_partial_blobless,
                tr.clone_chk_sparse_cone,
                tr.mono_title,
                tr.mono_sparse_init_cone,
                tr.mono_fsmonitor_toggle,
            ];
            for val in required_non_empty {
                assert!(
                    !val.trim().is_empty(),
                    "Empty I18n field for language {lang:?}"
                );
            }
            for action in ShortcutAction::all() {
                assert!(
                    !action.localized_label(tr).trim().is_empty(),
                    "Empty localized shortcut label for {action:?} in {lang:?}"
                );
            }
        }
    }

    #[test]
    fn test_ai_settings_timeout_defaults_and_legacy_deserialization() {
        let legacy: AiSettings = serde_json::from_str("{}").expect("empty AiSettings parses");
        assert!(legacy.follow_gui_language);
        assert_eq!(legacy.timeout_ollama_secs, 30);
        assert_eq!(legacy.timeout_cloud_secs, 20);
        assert_eq!(legacy.timeout_agy_secs, 20);
        assert_eq!(legacy.max_retries, 1);
        assert_eq!(legacy.commit_language, "en");
        assert_eq!(legacy.openai_endpoint, "https://api.openai.com/v1");
        assert_eq!(legacy.mistral_endpoint, "https://api.mistral.ai/v1");
        assert_eq!(legacy.anthropic_endpoint, "https://api.anthropic.com/v1");
        assert_eq!(
            legacy.gemini_endpoint,
            "https://generativelanguage.googleapis.com/v1beta"
        );
        assert!(legacy.repo_workdir.is_none());

        let gemini = AiSettings {
            provider: AiProviderKind::GeminiApi,
            model: String::new(),
            ..Default::default()
        };
        assert_eq!(gemini.effective_timeout_secs(), 20);
        assert_eq!(
            gemini.effective_chat_url(),
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent"
        );
        let with_wd = gemini.with_repo_workdir(Some(PathBuf::from("/tmp/demo-repo")));
        assert_eq!(with_wd.repo_workdir.as_deref(), Some(Path::new("/tmp/demo-repo")));
        let serialized_gemini = serde_json::to_string(&with_wd).expect("serialize AiSettings");
        assert!(!serialized_gemini.contains("repo_workdir"));

        let mut ollama = AiSettings {
            provider: AiProviderKind::Ollama,
            ollama_endpoint: "http://127.0.0.1:11434/".into(),
            ..Default::default()
        };
        assert_eq!(ollama.effective_timeout_secs(), 30);
        assert_eq!(ollama.effective_chat_url(), "http://127.0.0.1:11434/api/chat");
        ollama.timeout_ollama_secs = 0;
        assert_eq!(ollama.effective_timeout_secs(), 1);
        ollama.timeout_ollama_secs = 9999;
        assert_eq!(ollama.effective_timeout_secs(), 300);

        let openai = AiSettings {
            provider: AiProviderKind::OpenAi,
            openai_endpoint: "http://127.0.0.1:9000/v1".into(),
            ..Default::default()
        };
        assert_eq!(openai.effective_timeout_secs(), 20);
        assert_eq!(
            openai.effective_chat_url(),
            "http://127.0.0.1:9000/v1/chat/completions"
        );
    }

    #[test]
    fn test_ai_settings_follow_gui_language_and_manual_override() {
        let mut ai = AiSettings::default();
        assert!(ai.follow_gui_language);
        assert_eq!(ai.effective_commit_language(AppLanguage::Italian), "ita");
        assert_eq!(ai.effective_commit_language(AppLanguage::Japanese), "jpn");
        assert_eq!(ai.effective_commit_language(AppLanguage::German), "deu");

        ai.follow_gui_language = false;
        ai.commit_language = "  es  ".to_string();
        assert_eq!(ai.effective_commit_language(AppLanguage::Italian), "es");

        ai.commit_language = "   ".to_string();
        assert_eq!(ai.effective_commit_language(AppLanguage::Italian), "en");
    }

    #[test]
    fn test_ai_settings_debug_redacts_api_key_with_new_fields() {
        let ai = AiSettings {
            api_key: "sk-secret-timeout-test".into(),
            timeout_ollama_secs: 45,
            timeout_cloud_secs: 25,
            ..Default::default()
        };
        let dbg = format!("{ai:?}");
        assert!(dbg.contains("[REDACTED]"));
        assert!(!dbg.contains("sk-secret-timeout-test"));
        assert!(dbg.contains("follow_gui_language: true"));
        assert!(dbg.contains("timeout_ollama_secs: 45"));
        assert!(dbg.contains("timeout_cloud_secs: 25"));
    }

    #[test]
    fn test_auto_fetch_and_ui_zoom_clamping_and_load_normalization() {
        let mut cfg = WorkspaceConfig::default();
        assert!(cfg.auto_fetch_enabled);
        assert_eq!(cfg.auto_fetch_interval_mins, DEFAULT_AUTO_FETCH_INTERVAL_MINS);
        assert_eq!(cfg.ui_zoom, DEFAULT_UI_ZOOM);

        cfg.auto_fetch_interval_mins = 0;
        assert_eq!(cfg.effective_auto_fetch_interval_mins(), MIN_AUTO_FETCH_INTERVAL_MINS);
        cfg.auto_fetch_interval_mins = 999;
        assert_eq!(cfg.effective_auto_fetch_interval_mins(), MAX_AUTO_FETCH_INTERVAL_MINS);

        assert_eq!(cfg.zoom_in(), 1.1);
        assert_eq!(cfg.zoom_out(), 1.0);
        assert_eq!(cfg.set_ui_zoom(0.1), MIN_UI_ZOOM);
        assert_eq!(cfg.set_ui_zoom(5.0), MAX_UI_ZOOM);
        assert_eq!(cfg.set_ui_zoom(f32::NAN), DEFAULT_UI_ZOOM);
        assert_eq!(cfg.zoom_in(), 1.1);
        assert_eq!(cfg.zoom_reset(), DEFAULT_UI_ZOOM);

        let dir = tempfile::TempDir::new().expect("tempdir");
        let cfg_path = dir.path().join("config.json");
        fs::write(
            &cfg_path,
            r#"{
                "schema_version": 2,
                "auto_fetch_enabled": false,
                "auto_fetch_interval_mins": 500,
                "ui_zoom": 9.5
            }"#,
        )
        .expect("write config");
        let store = MemorySecretStore::new();
        let loaded = WorkspaceConfig::load_from(&cfg_path, &store);
        assert!(!loaded.auto_fetch_enabled);
        assert_eq!(loaded.auto_fetch_interval_mins, MAX_AUTO_FETCH_INTERVAL_MINS);
        assert_eq!(loaded.ui_zoom, MAX_UI_ZOOM);
    }

    #[test]
    fn test_keybindings_scope_conflicts_partial_json_and_reset() {
        let mut kb = KeybindingsConfig::default();
        assert!(kb.find_conflicts().is_empty(), "Defaults must have zero conflicts");
        assert_eq!(kb.get(ShortcutAction::ConflictUndo), kb.get(ShortcutAction::UndoGit));
        assert!(kb.conflicts_for(ShortcutAction::UndoGit).is_empty());

        // Global vs Workspace conflict IS detected
        kb.set(ShortcutAction::CommandPalette, KeyChord::primary(ShortcutKey::Z));
        let conflicts = kb.find_conflicts();
        assert!(!conflicts.is_empty());
        assert!(kb.conflicts_for(ShortcutAction::UndoGit).contains(&ShortcutAction::CommandPalette));
        assert!(kb.is_customized(ShortcutAction::CommandPalette));

        kb.reset_action(ShortcutAction::CommandPalette);
        assert!(!kb.is_customized(ShortcutAction::CommandPalette));
        assert!(kb.find_conflicts().is_empty());

        kb.set(ShortcutAction::RefreshRepo, KeyChord::plain(ShortcutKey::F6));
        kb.reset_to_defaults();
        assert_eq!(kb.get(ShortcutAction::RefreshRepo), ShortcutAction::RefreshRepo.default_chord());

        // Resilient partial deserialization ignores unknown action keys and fills missing defaults
        let partial: KeybindingsConfig = serde_json::from_str(
            r#"{
                "bindings": {
                    "CommandPalette": { "primary": true, "shift": true, "alt": false, "key": "K" },
                    "FutureUnknownAction": { "primary": true, "key": "X" }
                }
            }"#,
        )
        .expect("partial keybindings parse");
        assert_eq!(
            partial.get(ShortcutAction::CommandPalette),
            KeyChord::primary_shift(ShortcutKey::K)
        );
        assert_eq!(
            partial.get(ShortcutAction::OpenPreferences),
            ShortcutAction::OpenPreferences.default_chord()
        );
        assert_eq!(
            KeyChord::primary_shift(ShortcutKey::K).format_for_platform(false),
            "Ctrl+Shift+K"
        );
        assert_eq!(
            KeyChord::primary(ShortcutKey::Comma).format_for_platform(true),
            "⌘,"
        );
    }

    #[test]
    fn test_repo_groups_crud_and_schema_v2_roundtrip() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo_a = dir.path().join("repo_a");
        let repo_b = dir.path().join("repo_b");
        fs::create_dir_all(&repo_a).expect("mkdir a");
        fs::create_dir_all(&repo_b).expect("mkdir b");

        let mut cfg = WorkspaceConfig::default();
        let can_a = cfg.select_or_insert_repository_in_memory(&repo_a);
        let can_b = cfg.select_or_insert_repository_in_memory(&repo_b);

        assert_eq!(cfg.ensure_repo_group("  "), None);
        assert_eq!(cfg.ensure_repo_group("Work"), Some("Work".to_string()));
        assert!(cfg.set_repo_group(&can_a, Some("Work")));
        assert!(cfg.set_repo_group(&can_b, Some("Personal")));
        assert_eq!(cfg.all_repo_group_names(), vec!["Work", "Personal"]);
        assert_eq!(cfg.repositories_in_group(Some("Work")).len(), 1);
        assert_eq!(cfg.repositories_in_group(None).len(), 0);

        assert!(!cfg.is_repo_group_collapsed("Work"));
        assert!(cfg.toggle_repo_group_collapsed("Work"));
        assert!(cfg.is_repo_group_collapsed("Work"));

        assert!(cfg.rename_repo_group("Work", "Client"));
        assert_eq!(cfg.repositories_in_group(Some("Client")).len(), 1);
        assert_eq!(cfg.repositories_in_group(Some("Work")).len(), 0);

        // Merging rename into existing group deduplicates repo_groups
        assert!(cfg.rename_repo_group("Client", "Personal"));
        assert_eq!(cfg.all_repo_group_names(), vec!["Personal"]);
        assert_eq!(cfg.repositories_in_group(Some("Personal")).len(), 2);

        // Deleting group ungroups repos without deleting them
        assert!(cfg.delete_repo_group("Personal"));
        assert!(cfg.all_repo_group_names().is_empty());
        assert_eq!(cfg.repositories.len(), 2);
        assert_eq!(cfg.repositories_in_group(None).len(), 2);

        // Roundtrip persistence with schema_version == 2
        assert!(cfg.set_repo_group(&can_a, Some("OSS")));
        cfg.set_repo_group_collapsed("OSS", true);
        let cfg_path = dir.path().join("config.json");
        let store = MemorySecretStore::new();
        cfg.save_to(&cfg_path, &store).expect("save config");
        let loaded = WorkspaceConfig::load_from(&cfg_path, &store);
        assert_eq!(loaded.schema_version, CURRENT_CONFIG_SCHEMA_VERSION);
        assert!(loaded.is_repo_group_collapsed("OSS"));
        assert_eq!(loaded.repositories_in_group(Some("OSS")).len(), 1);
    }

    #[test]
    fn test_default_api_url_loopback_and_real_hosts() {
        assert_eq!(
            HostingProviderKind::GitHub.default_api_url("https://github.com"),
            "https://api.github.com"
        );
        assert_eq!(
            HostingProviderKind::GitHub.default_api_url("https://ghe.corp.local"),
            "https://ghe.corp.local/api/v3"
        );
        assert_eq!(
            HostingProviderKind::GitHub.default_api_url("http://127.0.0.1:8080"),
            "http://127.0.0.1:8080"
        );
        assert_eq!(
            HostingProviderKind::SelfHostedGit.default_api_url("http://127.0.0.1:9999"),
            "http://127.0.0.1:9999"
        );
        assert_eq!(
            HostingProviderKind::SelfHostedGit.default_api_url("http://localhost:4000"),
            "http://localhost:4000"
        );
        assert_eq!(
            HostingProviderKind::SelfHostedGit.default_api_url("https://git.corp.local"),
            "https://git.corp.local/api/v1"
        );
        assert_eq!(
            HostingProviderKind::GitLab.default_api_url("https://gitlab.corp.local"),
            "https://gitlab.corp.local/api/v4"
        );
        assert_eq!(
            HostingProviderKind::Bitbucket.default_api_url("https://bitbucket.org"),
            "https://api.bitbucket.org/2.0"
        );
        assert_eq!(
            HostingProviderKind::Bitbucket.default_api_url("http://127.0.0.1:7990"),
            "http://127.0.0.1:7990/rest/api/1.0"
        );
    }

    #[test]
    fn test_keybindings_resilient_against_unknown_keys_malformed_chords_and_null() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let cfg_path = dir.path().join("config.json");
        let store = MemorySecretStore::new();

        fs::write(
            &cfg_path,
            r#"{
                "schema_version": 2,
                "dark_mode": true,
                "keybindings": {
                    "bindings": {
                        "CommandPalette": { "primary": true, "shift": true, "alt": false, "key": "K" },
                        "FutureAction": { "primary": true, "shift": false, "alt": false, "key": "Backtick" },
                        "OpenPreferences": { "primary": true, "shift": false, "alt": false, "key": "HyperF24" },
                        "ZoomIn": "bad-chord-shape"
                    }
                }
            }"#,
        )
        .expect("write config");

        let loaded = WorkspaceConfig::load_from(&cfg_path, &store);
        assert!(loaded.dark_mode, "WorkspaceConfig must not reset to default");
        assert_eq!(
            loaded.keybindings.get(ShortcutAction::CommandPalette),
            KeyChord::primary_shift(ShortcutKey::K)
        );
        assert_eq!(
            loaded.keybindings.get(ShortcutAction::OpenPreferences),
            ShortcutAction::OpenPreferences.default_chord()
        );
        assert_eq!(
            loaded.keybindings.get(ShortcutAction::ZoomIn),
            ShortcutAction::ZoomIn.default_chord()
        );

        fs::write(
            &cfg_path,
            r#"{
                "schema_version": 2,
                "dark_mode": true,
                "keybindings": null
            }"#,
        )
        .expect("write null keybindings config");
        let loaded_null = WorkspaceConfig::load_from(&cfg_path, &store);
        assert!(loaded_null.dark_mode);
        assert_eq!(loaded_null.keybindings, KeybindingsConfig::default());
    }

    #[test]
    fn test_ui_zoom_and_auto_fetch_interval_nan_infinity_null_and_negative_resilience() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo_dir = dir.path().join("sample_repo");
        fs::create_dir_all(&repo_dir).expect("mkdir repo");
        let cfg_path = dir.path().join("config.json");
        let store = MemorySecretStore::new();

        for bad_zoom in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut cfg = WorkspaceConfig {
                dark_mode: true,
                ui_zoom: bad_zoom,
                auto_fetch_interval_mins: 0,
                ..Default::default()
            };
            cfg.select_or_insert_repository_in_memory(&repo_dir);
            cfg.save_to(&cfg_path, &store).expect("save config");

            let raw = fs::read_to_string(&cfg_path).expect("read saved config");
            assert!(!raw.contains("\"ui_zoom\": null"), "Must not emit null ui_zoom: {raw}");

            let loaded = WorkspaceConfig::load_from(&cfg_path, &store);
            assert!(loaded.dark_mode);
            assert_eq!(loaded.repositories.len(), 1);
            assert_eq!(loaded.ui_zoom, DEFAULT_UI_ZOOM);
            assert_eq!(loaded.auto_fetch_interval_mins, MIN_AUTO_FETCH_INTERVAL_MINS);
        }

        fs::write(
            &cfg_path,
            r#"{
                "schema_version": 2,
                "dark_mode": true,
                "ui_zoom": null,
                "auto_fetch_interval_mins": null
            }"#,
        )
        .expect("write null numeric config");
        let loaded_null = WorkspaceConfig::load_from(&cfg_path, &store);
        assert!(loaded_null.dark_mode);
        assert_eq!(loaded_null.ui_zoom, DEFAULT_UI_ZOOM);
        assert_eq!(
            loaded_null.auto_fetch_interval_mins,
            DEFAULT_AUTO_FETCH_INTERVAL_MINS
        );

        fs::write(
            &cfg_path,
            r#"{
                "schema_version": 2,
                "dark_mode": true,
                "ui_zoom": -2.5,
                "auto_fetch_interval_mins": -1
            }"#,
        )
        .expect("write negative numeric config");
        let loaded_neg = WorkspaceConfig::load_from(&cfg_path, &store);
        assert!(loaded_neg.dark_mode);
        assert_eq!(loaded_neg.ui_zoom, MIN_UI_ZOOM);
        assert_eq!(
            loaded_neg.auto_fetch_interval_mins,
            MIN_AUTO_FETCH_INTERVAL_MINS
        );
    }

    #[test]
    fn test_repo_groups_trim_and_deduplicate_whitespace_variants() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo_dir = dir.path().join("work_repo");
        fs::create_dir_all(&repo_dir).expect("mkdir repo");
        let cfg_path = dir.path().join("config.json");
        let store = MemorySecretStore::new();

        let json = serde_json::json!({
            "schema_version": 2,
            "repositories": [
                {
                    "name": "work_repo",
                    "path": repo_dir,
                    "group": " Work ",
                    "favorite": false
                }
            ],
            "repo_groups": [
                { "name": " Work ", "collapsed": true },
                { "name": "Work", "collapsed": false },
                { "name": "   ", "collapsed": true }
            ]
        });
        fs::write(&cfg_path, serde_json::to_string_pretty(&json).expect("json"))
            .expect("write config");

        let mut loaded = WorkspaceConfig::load_from(&cfg_path, &store);
        assert_eq!(
            loaded.repo_groups,
            vec![RepoGroupMeta {
                name: "Work".to_string(),
                collapsed: true,
            }]
        );
        assert_eq!(loaded.repositories[0].group.as_deref(), Some("Work"));
        assert!(loaded.is_repo_group_collapsed("Work"));
        assert!(loaded.is_repo_group_collapsed(" Work "));
        assert_eq!(loaded.all_repo_group_names(), vec!["Work"]);

        // Renaming a nonexistent source into an existing group must return false
        assert!(!loaded.rename_repo_group("DoesNotExist", "Work"));

        assert!(loaded.delete_repo_group("Work"));
        assert!(loaded.repo_groups.is_empty());
        assert!(loaded.all_repo_group_names().is_empty());
        assert_eq!(loaded.repositories[0].group, None);
    }

    #[test]
    fn test_effective_kind_preserves_explicit_provider_on_custom_domain() {
        let custom_gitlab = HostingAccount {
            kind: HostingProviderKind::GitLab,
            provider_name: "Acme Internal Forge".to_string(),
            host_url: "https://code.acme.internal".to_string(),
            ..HostingAccount::default()
        };
        assert_eq!(custom_gitlab.effective_kind(), HostingProviderKind::GitLab);

        let custom_gitea = HostingAccount {
            kind: HostingProviderKind::GiteaForgejo,
            provider_name: "Engineering".to_string(),
            host_url: "https://src.corp.example".to_string(),
            ..HostingAccount::default()
        };
        assert_eq!(
            custom_gitea.effective_kind(),
            HostingProviderKind::GiteaForgejo
        );

        let generic_gitlab_upgrade = HostingAccount {
            kind: HostingProviderKind::SelfHostedGit,
            provider_name: "Self Hosted".to_string(),
            host_url: "https://gitlab.com".to_string(),
            ..HostingAccount::default()
        };
        assert_eq!(
            generic_gitlab_upgrade.effective_kind(),
            HostingProviderKind::GitLab
        );

        let generic_stays_generic = HostingAccount {
            kind: HostingProviderKind::SelfHostedGit,
            provider_name: "Custom Git".to_string(),
            host_url: "https://code.acme.internal".to_string(),
            ..HostingAccount::default()
        };
        assert_eq!(
            generic_stays_generic.effective_kind(),
            HostingProviderKind::SelfHostedGit
        );
    }

    #[test]
    fn test_jira_and_ci_keyring_migration_failure_preserves_disk_secrets() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let cfg_path = dir.path().join("config.json");
        let legacy_json = r#"{
            "schema_version": 1,
            "ai": {
                "provider": "OpenAi",
                "model": "gpt-5.4-mini",
                "api_key": "sk-ai-ok"
            },
            "jira": {
                "enabled": true,
                "base_url": "https://acme.atlassian.net",
                "email_or_username": "dev@acme.com",
                "api_token": "jira-secret-tok-777",
                "project_key": "ENG"
            },
            "ci_connectors": [
                {
                    "name": "Prod Jenkins",
                    "kind": "Jenkins",
                    "base_url": "https://ci.acme.com",
                    "username": "ci",
                    "api_token": "jenkins-secret-tok-888"
                }
            ]
        }"#;
        fs::write(&cfg_path, legacy_json).expect("write legacy config");

        let store = MemorySecretStore::new();
        // Fail ONLY on jira/* while ai/api_key succeeds: disk MUST NOT be scrubbed!
        store.set_fail_on_write_prefix(Some("jira/"));
        let loaded_jira_fail = WorkspaceConfig::load_from(&cfg_path, &store);
        assert_eq!(loaded_jira_fail.jira.api_token, "jira-secret-tok-777");
        assert_eq!(
            loaded_jira_fail.ci_connectors[0].api_token,
            "jenkins-secret-tok-888"
        );
        let disk_after_jira_fail = fs::read_to_string(&cfg_path).expect("read config");
        assert!(disk_after_jira_fail.contains("jira-secret-tok-777"));
        assert!(disk_after_jira_fail.contains("jenkins-secret-tok-888"));

        // Fail ONLY on ci_connector/* while ai & jira succeed: disk MUST NOT be scrubbed!
        store.set_fail_on_write_prefix(Some("ci_connector/"));
        let loaded_ci_fail = WorkspaceConfig::load_from(&cfg_path, &store);
        assert_eq!(
            loaded_ci_fail.ci_connectors[0].api_token,
            "jenkins-secret-tok-888"
        );
        let disk_after_ci_fail = fs::read_to_string(&cfg_path).expect("read config");
        assert!(disk_after_ci_fail.contains("jenkins-secret-tok-888"));

        // Once keyring succeeds for all secrets, config.json is atomically scrubbed
        store.set_fail_on_write_prefix(None);
        let migrated = WorkspaceConfig::load_from(&cfg_path, &store);
        assert_eq!(migrated.jira.api_token, "jira-secret-tok-777");
        assert_eq!(migrated.ci_connectors[0].api_token, "jenkins-secret-tok-888");
        let disk_after_ok = fs::read_to_string(&cfg_path).expect("read scrubbed config");
        assert!(!disk_after_ok.contains("jira-secret-tok-777"));
        assert!(!disk_after_ok.contains("jenkins-secret-tok-888"));
    }

    #[test]
    fn test_corrupt_config_backed_up_to_dot_corrupt_before_default() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let cfg_path = dir.path().join("config.json");
        let backup_path = dir.path().join("config.json.corrupt");
        let store = MemorySecretStore::new();

        // Empty 0-byte file does not create a .corrupt backup
        fs::write(&cfg_path, b"").expect("write empty");
        let _ = WorkspaceConfig::load_from(&cfg_path, &store);
        assert!(!backup_path.exists());

        // Non-empty malformed JSON is preserved in config.json.corrupt
        let broken = "{\n  \"dark_mode\": true,\n  \"ui_zoom\": 1.25,\n  TRAILING_SYNTAX_ERR";
        fs::write(&cfg_path, broken).expect("write corrupt config");
        let fallback = WorkspaceConfig::load_from(&cfg_path, &store);
        assert_eq!(fallback.schema_version, CURRENT_CONFIG_SCHEMA_VERSION);
        assert!(backup_path.exists(), "expected config.json.corrupt backup");
        assert_eq!(
            fs::read_to_string(&backup_path).expect("read backup"),
            broken
        );
    }
}
