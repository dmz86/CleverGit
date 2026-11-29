use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use eframe::egui::{self, FontId, text::LayoutJob};

use super::caches::stable_hash;
use crate::syntax::SyntaxLanguage;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct SyntaxCacheKey {
    content_hash: u64,
    line_idx: usize,
    pub(crate) lang: u8,
    dark_mode: bool,
    font_size_bits: u32,
    emphasis_hash: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct GalleyCacheKey {
    text_hash: u64,
    wrap_width_bits: u32,
    pub(crate) lang: u8,
    dark_mode: bool,
    font_size_bits: u32,
}

/// Bounded LRU cache for syntax-highlighted `LayoutJob`s and Index Editor `Galley`s.
pub(crate) struct SyntaxLayoutJobCache {
    capacity: usize,
    tick: u64,
    last_dark_mode: Option<bool>,
    last_font_size_bits: Option<u32>,
    entries: HashMap<SyntaxCacheKey, (u64, Arc<LayoutJob>)>,
    galleys: HashMap<GalleyCacheKey, (u64, Arc<egui::Galley>)>,
}

impl Default for SyntaxLayoutJobCache {
    fn default() -> Self {
        Self::with_capacity(512)
    }
}

impl SyntaxLayoutJobCache {
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(16),
            tick: 0,
            last_dark_mode: None,
            last_font_size_bits: None,
            entries: HashMap::new(),
            galleys: HashMap::new(),
        }
    }

    pub(crate) fn invalidate_all(&mut self) {
        self.entries.clear();
        self.galleys.clear();
    }

    fn maybe_invalidate_theme_or_font(&mut self, dark_mode: bool, font_size_bits: u32) {
        if self.last_dark_mode != Some(dark_mode)
            || self.last_font_size_bits != Some(font_size_bits)
        {
            self.entries.clear();
            self.galleys.clear();
            self.last_dark_mode = Some(dark_mode);
            self.last_font_size_bits = Some(font_size_bits);
        }
    }

    fn evict_oldest_half_jobs(&mut self) {
        if self.entries.len() < self.capacity {
            return;
        }
        let mut items: Vec<(SyntaxCacheKey, u64)> =
            self.entries.iter().map(|(&k, &(t, _))| (k, t)).collect();
        items.sort_by_key(|&(_, t)| t);
        let remove_count = (items.len() / 2).max(1);
        for (k, _) in items.into_iter().take(remove_count) {
            self.entries.remove(&k);
        }
    }

    fn evict_oldest_half_galleys(&mut self) {
        if self.galleys.len() < 32 {
            return;
        }
        let mut items: Vec<(GalleyCacheKey, u64)> =
            self.galleys.iter().map(|(&k, &(t, _))| (k, t)).collect();
        items.sort_by_key(|&(_, t)| t);
        let remove_count = (items.len() / 2).max(1);
        for (k, _) in items.into_iter().take(remove_count) {
            self.galleys.remove(&k);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn get_or_build_for_lang(
        &mut self,
        line_text: &str,
        line_idx: usize,
        lang: SyntaxLanguage,
        dark_mode: bool,
        font: &FontId,
        emphasis_hash: u64,
        builder: impl FnOnce() -> LayoutJob,
    ) -> Arc<LayoutJob> {
        let font_size_bits = font.size.to_bits();
        self.maybe_invalidate_theme_or_font(dark_mode, font_size_bits);
        let key = SyntaxCacheKey {
            content_hash: stable_hash(line_text),
            line_idx,
            lang: lang as u8,
            dark_mode,
            font_size_bits,
            emphasis_hash,
        };
        self.tick = self.tick.wrapping_add(1);
        let cur_tick = self.tick;
        if let Some((used_tick, job)) = self.entries.get_mut(&key) {
            *used_tick = cur_tick;
            return Arc::clone(job);
        }
        self.evict_oldest_half_jobs();
        let job = Arc::new(builder());
        self.entries.insert(key, (cur_tick, Arc::clone(&job)));
        job
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn get_or_build_galley_for_lang(
        &mut self,
        ui: &egui::Ui,
        text: &str,
        wrap_width: f32,
        lang: SyntaxLanguage,
        dark_mode: bool,
        font: &FontId,
        builder: impl FnOnce() -> LayoutJob,
    ) -> Arc<egui::Galley> {
        let font_size_bits = font.size.to_bits();
        self.maybe_invalidate_theme_or_font(dark_mode, font_size_bits);
        let key = GalleyCacheKey {
            text_hash: stable_hash(text),
            wrap_width_bits: wrap_width.to_bits(),
            lang: lang as u8,
            dark_mode,
            font_size_bits,
        };
        self.tick = self.tick.wrapping_add(1);
        let cur_tick = self.tick;
        if let Some((used_tick, galley)) = self.galleys.get_mut(&key) {
            *used_tick = cur_tick;
            return Arc::clone(galley);
        }
        self.evict_oldest_half_galleys();
        let mut job = builder();
        job.wrap.max_width = wrap_width;
        let galley = ui.fonts(|f| f.layout_job(job));
        self.galleys.insert(key, (cur_tick, Arc::clone(&galley)));
        galley
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

pub(crate) fn hash_sbs_segments(segments: &[(String, bool)]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    segments.len().hash(&mut h);
    for (s, emp) in segments {
        s.len().hash(&mut h);
        emp.hash(&mut h);
    }
    h.finish()
}
