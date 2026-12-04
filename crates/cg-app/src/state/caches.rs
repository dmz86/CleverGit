use std::hash::{Hash, Hasher};

use cg_core::ThemePalette;
use cg_git::FileContent;
use eframe::egui::{self, FontId, text::LayoutJob};

use crate::syntax::{SyntaxLanguage, guides::paint_indent_guides};
use crate::theme::to_color32;
use crate::widgets::binary_preview::{BinaryPairPreview, build_binary_pair_preview, is_svg_path};
use crate::widgets::image_diff::{BinaryPreviewScope, ImageDiffTextureCache};

pub(crate) use super::caches_filters::*;
pub(crate) use super::caches_repo_rows::CachedSidebarRepoRows;
pub(crate) use super::caches_rows::*;
pub(crate) use super::caches_syntax::*;

pub(crate) fn stable_hash<T: Hash + ?Sized>(val: &T) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    val.hash(&mut h);
    h.finish()
}

/// Structured metadata for an old/new file pair loaded from Git/worktree (`F09` -> `cg-app`).
#[derive(Clone, Default)]
pub(crate) struct DiffPairMeta {
    pub(crate) old_is_binary: bool,
    pub(crate) new_is_binary: bool,
    pub(crate) old_is_truncated: bool,
    pub(crate) new_is_truncated: bool,
    pub(crate) old_byte_len: usize,
    pub(crate) new_byte_len: usize,
    pub(crate) binary_preview: Option<BinaryPairPreview>,
}

impl std::fmt::Debug for DiffPairMeta {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DiffPairMeta")
            .field("old_is_binary", &self.old_is_binary)
            .field("new_is_binary", &self.new_is_binary)
            .field("old_is_truncated", &self.old_is_truncated)
            .field("new_is_truncated", &self.new_is_truncated)
            .field("old_byte_len", &self.old_byte_len)
            .field("new_byte_len", &self.new_byte_len)
            .field("has_binary_preview", &self.binary_preview.is_some())
            .finish()
    }
}

impl DiffPairMeta {
    pub(crate) fn from_contents(old: &FileContent, new: &FileContent) -> Self {
        Self {
            old_is_binary: old.is_binary,
            new_is_binary: new.is_binary,
            old_is_truncated: old.is_truncated,
            new_is_truncated: new.is_truncated,
            old_byte_len: old.byte_len,
            new_byte_len: new.byte_len,
            binary_preview: None,
        }
    }

    pub(crate) fn from_contents_for_path(
        path: &str,
        old: &FileContent,
        new: &FileContent,
    ) -> Self {
        let mut meta = Self::from_contents(old, new);
        if meta.any_binary() || is_svg_path(path) {
            meta.binary_preview = Some(build_binary_pair_preview(path, Some(old), Some(new)));
        }
        meta
    }

    pub(crate) fn any_binary(&self) -> bool {
        self.old_is_binary || self.new_is_binary
    }

    pub(crate) fn any_truncated(&self) -> bool {
        self.old_is_truncated || self.new_is_truncated
    }
}

/// Centralized UI derivation caches invalidated via monotonic generations and content hashes.
pub(crate) struct CgUiCaches {
    pub(crate) snapshot_generation: u64,
    pub(crate) diff_generation: u64,
    pub(crate) commit_diff_generation: u64,
    pub(crate) deepgit_generation: u64,
    pub(crate) clone_repos_generation: u64,

    pub(crate) file_filter: CachedFileFilter,
    pub(crate) log_filter: CachedLogFilter,
    pub(crate) clone_repo_filter: CachedCloneRepoFilter,
    pub(crate) conflict_file_picker: CachedConflictFilePicker,
    pub(crate) ref_group_spec: CachedRefGroupSpec,

    pub(crate) sidebar_repo_rows: CachedSidebarRepoRows,
    pub(crate) sidebar_branch_rows: CachedSidebarBranchRows,
    pub(crate) pref_tree_rows: CachedPrefTreeRows,

    pub(crate) unified_diff_rows: CachedUnifiedDiffRows,
    pub(crate) commit_diff_rows: CachedUnifiedDiffRows,
    pub(crate) deepgit_origin_heights: CachedOriginHeights,
    pub(crate) deepgit_blame_metrics: CachedBlameMetrics,

    pub(crate) syntax_jobs: SyntaxLayoutJobCache,
    pub(crate) binary_textures: ImageDiffTextureCache,
}

impl Default for CgUiCaches {
    fn default() -> Self {
        Self {
            snapshot_generation: 1,
            diff_generation: 1,
            commit_diff_generation: 1,
            deepgit_generation: 1,
            clone_repos_generation: 1,
            file_filter: CachedFileFilter::default(),
            log_filter: CachedLogFilter::default(),
            clone_repo_filter: CachedCloneRepoFilter::default(),
            conflict_file_picker: CachedConflictFilePicker::default(),
            ref_group_spec: CachedRefGroupSpec::default(),
            sidebar_repo_rows: CachedSidebarRepoRows::default(),
            sidebar_branch_rows: CachedSidebarBranchRows::default(),
            pref_tree_rows: CachedPrefTreeRows::default(),
            unified_diff_rows: CachedUnifiedDiffRows::default(),
            commit_diff_rows: CachedUnifiedDiffRows::default(),
            deepgit_origin_heights: CachedOriginHeights::default(),
            deepgit_blame_metrics: CachedBlameMetrics::default(),
            syntax_jobs: SyntaxLayoutJobCache::with_capacity(512),
            binary_textures: ImageDiffTextureCache::default(),
        }
    }
}

impl CgUiCaches {
    pub(crate) fn bump_snapshot(&mut self) {
        self.snapshot_generation = self.snapshot_generation.wrapping_add(1);
    }

    pub(crate) fn bump_diff(&mut self) {
        self.diff_generation = self.diff_generation.wrapping_add(1);
        self.syntax_jobs.invalidate_all();
        self.binary_textures.evict_scope(BinaryPreviewScope::WorkingTree);
    }

    pub(crate) fn bump_commit_diff(&mut self) {
        self.commit_diff_generation = self.commit_diff_generation.wrapping_add(1);
        self.syntax_jobs.invalidate_all();
        self.binary_textures.evict_scope(BinaryPreviewScope::CommitDiff);
    }

    pub(crate) fn bump_deepgit(&mut self) {
        self.deepgit_generation = self.deepgit_generation.wrapping_add(1);
    }

    pub(crate) fn bump_clone_repos(&mut self) {
        self.clone_repos_generation = self.clone_repos_generation.wrapping_add(1);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_selectable_syntax_line_cached(
        &mut self,
        ui: &mut egui::Ui,
        pane_id: egui::Id,
        row_idx: usize,
        interact_rect: egui::Rect,
        clip_rect: egui::Rect,
        left_center_pos: egui::Pos2,
        line: &str,
        line_idx: usize,
        lang: SyntaxLanguage,
        font: FontId,
        fg_override: Option<egui::Color32>,
        emphasis_hash: u64,
        palette: &ThemePalette,
        tr: &'static cg_core::I18n,
        build_job: impl FnOnce() -> LayoutJob,
    ) -> bool {
        let safe_clip = clip_rect.intersect(ui.clip_rect());
        if safe_clip.width() <= 2.0 || safe_clip.height() <= 2.0 {
            return false;
        }
        let job = self.syntax_jobs.get_or_build_for_lang(
            line,
            line_idx,
            lang,
            palette.dark_mode,
            &font,
            emphasis_hash,
            build_job,
        );
        let galley = ui.fonts(|f| f.layout_job((*job).clone()));
        let galley_pos = egui::Pos2::new(left_center_pos.x, left_center_pos.y - galley.size().y * 0.5);
        let (resp, was_plain_click) =
            crate::widgets::diff_text_selection::interact_and_paint_cell_selection(
                ui,
                palette,
                pane_id,
                row_idx,
                interact_rect,
                galley_pos,
                &galley,
                line,
            );
        let painter = ui.painter_at(safe_clip);
        paint_indent_guides(
            &painter,
            left_center_pos.x,
            clip_rect.top(),
            clip_rect.bottom(),
            line,
            font.size * 0.60,
            palette,
        );
        painter.galley(
            galley_pos,
            galley,
            fg_override.unwrap_or_else(|| to_color32(palette.text_primary)),
        );
        resp.context_menu(|ui| {
            crate::widgets::diff_text_selection::render_pane_copy_menu_items(
                ui, pane_id, line, tr,
            );
        });
        was_plain_click
    }
}
