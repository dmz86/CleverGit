use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use cg_core::{PersistedConflictLayout, WorkspaceConfig};
use cg_diff::{
    ConflictChoice, ConflictEditHistory, ConflictSolverLayout, MergeSegment,
    ThreeWayMergeDocument, ThreeWayPaneProjection,
};

use crate::widgets::diff_search::{DiffSearchMatch, DiffSearchState, find_match_byte_ranges};

pub(crate) struct ConflictSolverState {
    pub(crate) show_conflict_solver_window: bool,
    pub(crate) conflict_layout: ConflictSolverLayout,
    pub(crate) conflict_doc: ThreeWayMergeDocument,
    pub(crate) active_conflict_id: usize,
    pub(crate) conflict_show_base_changes: bool,
    pub(crate) conflict_ai_hint: String,
    pub(crate) conflict_scroll_to_active: bool,
    pub(crate) conflict_ai_popover_open: bool,
    pub(crate) history: ConflictEditHistory,
    pub(crate) editing_conflict_id: Option<usize>,
    pub(crate) custom_edit_buf: String,
    pub(crate) h_scroll_x: f32,
    pub(crate) save_guard_error: Option<String>,
    pub(crate) ai_pending_suggestion: Option<(usize, String)>,
    pub(crate) ai_error: Option<String>,
    pub(crate) inline_editor_widget_id: Option<eframe::egui::Id>,
    pub(crate) search: DiffSearchState,
}

impl ConflictSolverState {
    pub(crate) fn from_config(cfg: &WorkspaceConfig) -> Self {
        let conflict_layout = match cfg.diff.conflict_layout {
            PersistedConflictLayout::LeftAndMerge => ConflictSolverLayout::LeftAndMerge,
            PersistedConflictLayout::ThreeColumnsAll => ConflictSolverLayout::ThreeColumnsAll,
            PersistedConflictLayout::MergeAndRight => ConflictSolverLayout::MergeAndRight,
            PersistedConflictLayout::LeftRightAboveMerge => {
                ConflictSolverLayout::LeftRightAboveMerge
            }
        };
        Self {
            show_conflict_solver_window: false,
            conflict_layout,
            conflict_doc: ThreeWayMergeDocument::default(),
            active_conflict_id: 1,
            conflict_show_base_changes: cfg.diff.conflict_show_base_changes,
            conflict_ai_hint: String::new(),
            conflict_scroll_to_active: true,
            conflict_ai_popover_open: false,
            history: ConflictEditHistory::new(),
            editing_conflict_id: None,
            custom_edit_buf: String::new(),
            h_scroll_x: 0.0,
            save_guard_error: None,
            ai_pending_suggestion: None,
            ai_error: None,
            inline_editor_widget_id: None,
            search: DiffSearchState::default(),
        }
    }

    pub(crate) fn sync_to_config(&self, cfg: &mut WorkspaceConfig) {
        cfg.diff.conflict_layout = match self.conflict_layout {
            ConflictSolverLayout::LeftAndMerge => PersistedConflictLayout::LeftAndMerge,
            ConflictSolverLayout::ThreeColumnsAll => PersistedConflictLayout::ThreeColumnsAll,
            ConflictSolverLayout::MergeAndRight => PersistedConflictLayout::MergeAndRight,
            ConflictSolverLayout::LeftRightAboveMerge => {
                PersistedConflictLayout::LeftRightAboveMerge
            }
        };
        cfg.diff.conflict_show_base_changes = self.conflict_show_base_changes;
    }

    pub(crate) fn apply_choice_with_history(&mut self, cid: usize, choice: ConflictChoice) {
        if self.conflict_doc.conflict_region(cid).is_none() {
            return;
        }
        self.history
            .record_before_mutation(&self.conflict_doc, self.active_conflict_id);
        self.conflict_doc.set_conflict_choice(cid, choice);
        self.active_conflict_id = cid;
        self.save_guard_error = None;
        if self.editing_conflict_id == Some(cid) {
            self.sync_custom_buf_from_doc(cid);
        }
    }

    pub(crate) fn apply_custom_typing(&mut self, cid: usize, text: String) {
        if self.conflict_doc.conflict_region(cid).is_none() {
            return;
        }
        self.history.record_typing_coalesced(
            &self.conflict_doc,
            cid,
            std::time::Instant::now(),
        );
        self.conflict_doc
            .set_conflict_choice(cid, ConflictChoice::Custom(text));
        self.active_conflict_id = cid;
        self.save_guard_error = None;
    }

    pub(crate) fn sync_custom_buf_from_doc(&mut self, cid: usize) {
        if let Some(region) = self.conflict_doc.conflict_region(cid) {
            self.custom_edit_buf = region.resolved_lines().join("\n");
        } else {
            self.custom_edit_buf.clear();
        }
    }

    pub(crate) fn undo_edit(&mut self) -> bool {
        let Some(cid) = self.history.undo(&mut self.conflict_doc) else {
            return false;
        };
        self.active_conflict_id = cid;
        self.conflict_scroll_to_active = true;
        self.save_guard_error = None;
        if let Some(edit_cid) = self.editing_conflict_id {
            self.sync_custom_buf_from_doc(edit_cid);
        } else if cid > 0 {
            self.sync_custom_buf_from_doc(cid);
        }
        true
    }

    pub(crate) fn redo_edit(&mut self) -> bool {
        let Some(cid) = self.history.redo(&mut self.conflict_doc) else {
            return false;
        };
        self.active_conflict_id = cid;
        self.conflict_scroll_to_active = true;
        self.save_guard_error = None;
        if let Some(edit_cid) = self.editing_conflict_id {
            self.sync_custom_buf_from_doc(edit_cid);
        } else if cid > 0 {
            self.sync_custom_buf_from_doc(cid);
        }
        true
    }

    pub(crate) fn on_doc_loaded(&mut self, doc: ThreeWayMergeDocument) {
        let first_cid = doc.segments.iter().find_map(|seg| match seg {
            MergeSegment::Conflict(c) => Some(c.id),
            MergeSegment::Clean(_) => None,
        });
        self.conflict_doc = doc;
        self.history.clear();
        self.active_conflict_id = first_cid.unwrap_or(1);
        self.editing_conflict_id = first_cid;
        self.conflict_scroll_to_active = true;
        self.h_scroll_x = 0.0;
        self.save_guard_error = None;
        self.ai_pending_suggestion = None;
        self.ai_error = None;
        self.inline_editor_widget_id = None;
        if let Some(cid) = first_cid {
            self.sync_custom_buf_from_doc(cid);
        } else {
            self.custom_edit_buf.clear();
        }
    }

    pub(crate) fn apply_pending_ai_suggestion(&mut self) -> bool {
        let Some((cid, text)) = self.ai_pending_suggestion.take() else {
            return false;
        };
        self.apply_choice_with_history(cid, ConflictChoice::Custom(text));
        self.conflict_ai_popover_open = false;
        true
    }

    pub(crate) fn reset_for_repo_switch(&mut self) {
        self.show_conflict_solver_window = false;
        self.conflict_doc = ThreeWayMergeDocument::default();
        self.active_conflict_id = 1;
        self.conflict_scroll_to_active = true;
        self.conflict_ai_popover_open = false;
        self.history.clear();
        self.editing_conflict_id = None;
        self.custom_edit_buf.clear();
        self.h_scroll_x = 0.0;
        self.save_guard_error = None;
        self.ai_pending_suggestion = None;
        self.ai_error = None;
        self.inline_editor_widget_id = None;
        self.search = DiffSearchState::default();
    }

    pub(crate) fn sync_search_matches(
        &mut self,
        proj: &ThreeWayPaneProjection,
        show_left: bool,
        show_right: bool,
    ) {
        if !self.search.open || self.search.query.is_empty() {
            self.search.set_matches(0, Vec::new());
            return;
        }
        let mut hasher = DefaultHasher::new();
        self.conflict_doc.file_path.hash(&mut hasher);
        self.search.query.hash(&mut hasher);
        self.search.case_sensitive.hash(&mut hasher);
        show_left.hash(&mut hasher);
        show_right.hash(&mut hasher);
        proj.left_lines.len().hash(&mut hasher);
        proj.center_lines.len().hash(&mut hasher);
        proj.right_lines.len().hash(&mut hasher);
        for l in &proj.center_lines {
            l.text.hash(&mut hasher);
        }
        let key = hasher.finish();
        if self.search.last_key == key {
            return;
        }

        let query = &self.search.query;
        let cs = self.search.case_sensitive;
        let max_rows = proj
            .left_lines
            .len()
            .max(proj.center_lines.len())
            .max(proj.right_lines.len());
        let mut matches = Vec::new();
        for r_idx in 0..max_rows {
            if show_left && let Some(l) = proj.left_lines.get(r_idx) {
                for (s, e) in find_match_byte_ranges(&l.text, query, cs) {
                    matches.push(DiffSearchMatch {
                        row_idx: r_idx,
                        side: 0,
                        byte_start: s,
                        byte_end: e,
                    });
                }
            }
            if let Some(c) = proj.center_lines.get(r_idx) {
                for (s, e) in find_match_byte_ranges(&c.text, query, cs) {
                    matches.push(DiffSearchMatch {
                        row_idx: r_idx,
                        side: 1,
                        byte_start: s,
                        byte_end: e,
                    });
                }
            }
            if show_right && let Some(r) = proj.right_lines.get(r_idx) {
                for (s, e) in find_match_byte_ranges(&r.text, query, cs) {
                    matches.push(DiffSearchMatch {
                        row_idx: r_idx,
                        side: 2,
                        byte_start: s,
                        byte_end: e,
                    });
                }
            }
        }
        self.search.set_matches(key, matches);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_conflict_3way_search_matches_across_ours_center_theirs() {
        let mut st = ConflictSolverState::from_config(&WorkspaceConfig::default());
        st.on_doc_loaded(ThreeWayMergeDocument::parse_conflicted_text(
            "src/lib.rs",
            "fn start() {}\n<<<<<<< HEAD\nlet needle_ours = 1;\n=======\nlet needle_theirs = 2;\n>>>>>>> feat\n",
        ));
        st.search.open_and_focus();
        st.search.query = "needle".to_string();
        let proj = st.conflict_doc.project_panes(st.active_conflict_id, false);
        st.sync_search_matches(&proj, true, true);
        assert!(st.search.open);
        assert!(st.search.matches.iter().any(|m| m.side == 0));
        assert!(st.search.matches.iter().any(|m| m.side == 1));
        assert!(st.search.matches.iter().any(|m| m.side == 2));
    }
}
