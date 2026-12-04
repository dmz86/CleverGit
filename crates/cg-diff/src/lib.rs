use std::path::Path;

use anyhow::Result;
use cg_git::{FileContent, GitEngine};
use serde::{Deserialize, Serialize};
use similar::{ChangeTag, TextDiff};

pub mod move_detect;
pub use move_detect::{MovedBlock, annotate_moved_blocks};

type WordDiffPair = (Vec<(String, bool)>, Vec<(String, bool)>);

fn default_lf() -> String {
    "\n".to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FileEol {
    #[default]
    Lf,
    Crlf,
    Mixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum IgnoreWhitespace {
    #[default]
    None,
    All,
    Change,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiffLineKind {
    Context,
    Addition,
    Deletion,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub old_lineno: Option<usize>, // 1-based
    pub new_lineno: Option<usize>, // 1-based
    pub text: String,
    #[serde(default = "default_lf")]
    pub eol_suffix: String,
    /// Non-zero group ID when this deleted/added line belongs to an in-file moved code block.
    #[serde(default)]
    pub moved_group_id: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffHunk {
    pub header: String,
    pub old_start: usize,
    pub old_count: usize,
    pub new_start: usize,
    pub new_count: usize,
    pub hidden_before: usize,
    pub hidden_old_start: usize,
    pub hidden_new_start: usize,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SideBySideCell {
    pub lineno: usize,
    pub text: String,
    pub kind: DiffLineKind,
    pub line_idx_in_hunk: usize,
    /// Word-level segments `(segment_text, is_emphasized)` for intra-line diff highlighting
    pub segments: Vec<(String, bool)>,
    /// Non-zero group ID when this cell belongs to an in-file moved code block.
    #[serde(default)]
    pub moved_group_id: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum SideBySideRow {
    HiddenContext {
        block_id: usize,
        count: usize,
        old_start: usize,
        new_start: usize,
    },
    LinePair {
        hunk_index: usize,
        change_group_id: Option<usize>,
        is_first_in_group: bool,
        is_modified_pair: bool,
        left: Option<SideBySideCell>,
        right: Option<SideBySideCell>,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FileDiffDocument {
    pub file_path: String,
    pub eol_label: String,
    pub hunks: Vec<DiffHunk>,
    pub additions: usize,
    pub deletions: usize,
    pub modified_blocks: usize,
    pub old_lines_full: Vec<String>,
    pub new_lines_full: Vec<String>,
    #[serde(default)]
    pub old_eol: FileEol,
    #[serde(default)]
    pub new_eol: FileEol,
    #[serde(default)]
    pub old_has_eof_newline: bool,
    #[serde(default)]
    pub new_has_eof_newline: bool,
    #[serde(default)]
    pub is_new_file: bool,
    #[serde(default)]
    pub is_deleted_file: bool,
    #[serde(default)]
    pub ignore_ws: IgnoreWhitespace,
    #[serde(default)]
    pub old_line_endings: Vec<String>,
    #[serde(default)]
    pub new_line_endings: Vec<String>,
    /// Detected in-file moved/reordered code blocks.
    #[serde(default)]
    pub moved_blocks: Vec<MovedBlock>,
}

impl FileDiffDocument {
    fn split_lines_with_endings(text: &str) -> (Vec<String>, Vec<String>, FileEol, bool) {
        if text.is_empty() {
            return (Vec::new(), Vec::new(), FileEol::Lf, false);
        }
        let mut lines = Vec::new();
        let mut endings = Vec::new();
        let mut has_crlf = false;
        let mut has_lf = false;
        let bytes = text.as_bytes();
        let mut start = 0usize;

        while start < bytes.len() {
            if let Some(rel_nl) = bytes[start..].iter().position(|&b| b == b'\n') {
                let nl_idx = start + rel_nl;
                if nl_idx > start && bytes[nl_idx - 1] == b'\r' {
                    lines.push(text[start..nl_idx - 1].to_string());
                    endings.push("\r\n".to_string());
                    has_crlf = true;
                } else {
                    lines.push(text[start..nl_idx].to_string());
                    endings.push("\n".to_string());
                    has_lf = true;
                }
                start = nl_idx + 1;
            } else {
                lines.push(text[start..].to_string());
                endings.push(String::new());
                break;
            }
        }

        let eol = match (has_crlf, has_lf) {
            (true, true) => FileEol::Mixed,
            (true, false) => FileEol::Crlf,
            _ => FileEol::Lf,
        };
        let has_eof_newline = text.ends_with('\n');
        (lines, endings, eol, has_eof_newline)
    }

    fn normalize_line_for_ws(line: &str, ignore_ws: IgnoreWhitespace) -> String {
        match ignore_ws {
            IgnoreWhitespace::None => line.to_string(),
            IgnoreWhitespace::All => line.chars().filter(|c| !c.is_whitespace()).collect(),
            IgnoreWhitespace::Change => {
                let trimmed = line.trim_end_matches([' ', '\t']);
                let mut out = String::with_capacity(trimmed.len());
                let mut in_ws = false;
                for ch in trimmed.chars() {
                    if ch == ' ' || ch == '\t' {
                        if !in_ws {
                            out.push(' ');
                            in_ws = true;
                        }
                    } else {
                        out.push(ch);
                        in_ws = false;
                    }
                }
                out
            }
        }
    }

    /// Compute structured 2-way diff hunks from structured `FileContent` pairs.
    pub fn compute_from_contents(
        file_path: &str,
        old: &FileContent,
        new: &FileContent,
        context_radius: usize,
        ignore_ws: IgnoreWhitespace,
    ) -> Self {
        let is_new_file = !old.exists && new.exists;
        let is_deleted_file = old.exists && !new.exists;
        if old.is_binary || new.is_binary {
            return Self {
                file_path: file_path.to_string(),
                eol_label: "Binary".to_string(),
                is_new_file,
                is_deleted_file,
                ignore_ws,
                ..Default::default()
            };
        }
        Self::compute_texts_with_options(
            file_path,
            &old.text,
            &new.text,
            context_radius,
            ignore_ws,
            is_new_file,
            is_deleted_file,
        )
    }

    /// Compute structured 2-way diff hunks between `old_text` and `new_text`.
    pub fn compute(file_path: &str, old_text: &str, new_text: &str, context_radius: usize) -> Self {
        let is_new_file = old_text.is_empty() && !new_text.is_empty();
        let is_deleted_file = !old_text.is_empty() && new_text.is_empty();
        Self::compute_texts_with_options(
            file_path,
            old_text,
            new_text,
            context_radius,
            IgnoreWhitespace::None,
            is_new_file,
            is_deleted_file,
        )
    }

    /// Compute structured 2-way diff hunks with explicit whitespace and file-existence options.
    pub fn compute_texts_with_options(
        file_path: &str,
        old_text: &str,
        new_text: &str,
        context_radius: usize,
        ignore_ws: IgnoreWhitespace,
        is_new_file: bool,
        is_deleted_file: bool,
    ) -> Self {
        let (old_lines_full, old_line_endings, old_eol, old_has_eof_newline) =
            Self::split_lines_with_endings(old_text);
        let (new_lines_full, new_line_endings, new_eol, new_has_eof_newline) =
            Self::split_lines_with_endings(new_text);

        let eol_label = match (old_eol, new_eol) {
            (FileEol::Crlf, _) | (_, FileEol::Crlf) => "Windows".to_string(),
            (FileEol::Mixed, _) | (_, FileEol::Mixed) => "Mixed".to_string(),
            _ => "Unix".to_string(),
        };

        let old_cmp: Vec<String> = match ignore_ws {
            IgnoreWhitespace::None => old_lines_full
                .iter()
                .zip(old_line_endings.iter())
                .map(|(l, e)| format!("{l}{e}"))
                .collect(),
            _ => old_lines_full
                .iter()
                .map(|l| Self::normalize_line_for_ws(l, ignore_ws))
                .collect(),
        };
        let new_cmp: Vec<String> = match ignore_ws {
            IgnoreWhitespace::None => new_lines_full
                .iter()
                .zip(new_line_endings.iter())
                .map(|(l, e)| format!("{l}{e}"))
                .collect(),
            _ => new_lines_full
                .iter()
                .map(|l| Self::normalize_line_for_ws(l, ignore_ws))
                .collect(),
        };

        let old_refs: Vec<&str> = old_cmp.iter().map(String::as_str).collect();
        let new_refs: Vec<&str> = new_cmp.iter().map(String::as_str).collect();
        let diff = TextDiff::from_slices(&old_refs, &new_refs);
        let mut hunks = Vec::new();
        let mut additions = 0usize;
        let mut deletions = 0usize;
        let mut modified_blocks = 0usize;
        let mut prev_old_end = 1usize;
        let mut prev_new_end = 1usize;

        for group in diff.grouped_ops(context_radius) {
            let first_old_idx = group.first().map(|op| op.old_range().start).unwrap_or(0);
            let first_new_idx = group.first().map(|op| op.new_range().start).unwrap_or(0);
            let mut lines = Vec::new();
            let mut old_start = None;
            let mut new_start = None;
            let mut old_count = 0usize;
            let mut new_count = 0usize;

            for op in group {
                if !matches!(op.tag(), similar::DiffTag::Equal) {
                    modified_blocks += 1;
                }
                for change in diff.iter_changes(&op) {
                    let old_idx = change.old_index();
                    let new_idx = change.new_index();
                    let old_ln = old_idx.map(|i| i + 1);
                    let new_ln = new_idx.map(|i| i + 1);
                    if old_start.is_none() && old_ln.is_some() {
                        old_start = old_ln;
                    }
                    if new_start.is_none() && new_ln.is_some() {
                        new_start = new_ln;
                    }
                    let (kind, text, eol_suffix) = match change.tag() {
                        ChangeTag::Equal => {
                            old_count += 1;
                            new_count += 1;
                            let oi = old_idx.unwrap_or(0);
                            let ni = new_idx.unwrap_or(0);
                            (
                                DiffLineKind::Context,
                                old_lines_full.get(oi).cloned().unwrap_or_default(),
                                new_line_endings
                                    .get(ni)
                                    .or_else(|| old_line_endings.get(oi))
                                    .cloned()
                                    .unwrap_or_else(default_lf),
                            )
                        }
                        ChangeTag::Insert => {
                            new_count += 1;
                            additions += 1;
                            let ni = new_idx.unwrap_or(0);
                            (
                                DiffLineKind::Addition,
                                new_lines_full.get(ni).cloned().unwrap_or_default(),
                                new_line_endings
                                    .get(ni)
                                    .cloned()
                                    .unwrap_or_else(default_lf),
                            )
                        }
                        ChangeTag::Delete => {
                            old_count += 1;
                            deletions += 1;
                            let oi = old_idx.unwrap_or(0);
                            (
                                DiffLineKind::Deletion,
                                old_lines_full.get(oi).cloned().unwrap_or_default(),
                                old_line_endings
                                    .get(oi)
                                    .cloned()
                                    .unwrap_or_else(default_lf),
                            )
                        }
                    };
                    lines.push(DiffLine {
                        kind,
                        old_lineno: old_ln,
                        new_lineno: new_ln,
                        text,
                        eol_suffix,
                        moved_group_id: None,
                    });
                }
            }

            let o_start = if old_count == 0 {
                first_old_idx
            } else {
                old_start.unwrap_or(prev_old_end)
            };
            let n_start = if new_count == 0 {
                first_new_idx
            } else {
                new_start.unwrap_or(prev_new_end)
            };

            let hidden_before = if old_count == 0 {
                (o_start + 1).saturating_sub(prev_old_end)
            } else {
                o_start.saturating_sub(prev_old_end)
            };
            let hidden_old_start = prev_old_end;
            let hidden_new_start = prev_new_end;
            prev_old_end = if old_count == 0 {
                o_start + 1
            } else {
                o_start + old_count
            };
            prev_new_end = if new_count == 0 {
                n_start + 1
            } else {
                n_start + new_count
            };

            let header = format!("@@ -{o_start},{old_count} +{n_start},{new_count} @@");
            hunks.push(DiffHunk {
                header,
                old_start: o_start,
                old_count,
                new_start: n_start,
                new_count,
                hidden_before,
                hidden_old_start,
                hidden_new_start,
                lines,
            });
        }

        let moved_blocks = annotate_moved_blocks(&mut hunks);

        Self {
            file_path: file_path.to_string(),
            eol_label,
            hunks,
            additions,
            deletions,
            modified_blocks,
            old_lines_full,
            new_lines_full,
            old_eol,
            new_eol,
            old_has_eof_newline,
            new_has_eof_newline,
            is_new_file,
            is_deleted_file,
            ignore_ws,
            old_line_endings,
            new_line_endings,
            moved_blocks,
        }
    }

    /// Build aligned Side-by-Side rows with collapsible `HiddenContext` headers (`▲ 36 lines hidden ▲ show ▼`)
    /// and word-level intra-line diff segments (`ZOOM_200`).
    pub fn build_side_by_side_rows(
        &self,
        expanded_blocks: &std::collections::HashSet<usize>,
        compact: bool,
    ) -> Vec<SideBySideRow> {
        let mut rows = Vec::new();
        let mut change_group_counter = 0usize;

        for (hunk_idx, hunk) in self.hunks.iter().enumerate() {
            if hunk.hidden_before > 0 {
                if compact && !expanded_blocks.contains(&hunk_idx) {
                    rows.push(SideBySideRow::HiddenContext {
                        block_id: hunk_idx,
                        count: hunk.hidden_before,
                        old_start: hunk.hidden_old_start,
                        new_start: hunk.hidden_new_start,
                    });
                } else {
                    for offset in 0..hunk.hidden_before {
                        let o_ln = hunk.hidden_old_start + offset;
                        let n_ln = hunk.hidden_new_start + offset;
                        let o_txt = self
                            .old_lines_full
                            .get(o_ln.saturating_sub(1))
                            .cloned()
                            .unwrap_or_default();
                        let n_txt = self
                            .new_lines_full
                            .get(n_ln.saturating_sub(1))
                            .cloned()
                            .unwrap_or_default();
                        rows.push(SideBySideRow::LinePair {
                            hunk_index: hunk_idx,
                            change_group_id: None,
                            is_first_in_group: false,
                            is_modified_pair: false,
                            left: Some(SideBySideCell {
                                lineno: o_ln,
                                segments: vec![(o_txt.clone(), false)],
                                text: o_txt,
                                kind: DiffLineKind::Context,
                                line_idx_in_hunk: 0,
                                moved_group_id: None,
                            }),
                            right: Some(SideBySideCell {
                                lineno: n_ln,
                                segments: vec![(n_txt.clone(), false)],
                                text: n_txt,
                                kind: DiffLineKind::Context,
                                line_idx_in_hunk: 0,
                                moved_group_id: None,
                            }),
                        });
                    }
                }
            }

            let mut idx = 0;
            while idx < hunk.lines.len() {
                let line = &hunk.lines[idx];
                if line.kind == DiffLineKind::Context {
                    rows.push(SideBySideRow::LinePair {
                        hunk_index: hunk_idx,
                        change_group_id: None,
                        is_first_in_group: false,
                        is_modified_pair: false,
                        left: Some(SideBySideCell {
                            lineno: line.old_lineno.unwrap_or(0),
                            segments: vec![(line.text.clone(), false)],
                            text: line.text.clone(),
                            kind: DiffLineKind::Context,
                            line_idx_in_hunk: idx,
                            moved_group_id: None,
                        }),
                        right: Some(SideBySideCell {
                            lineno: line.new_lineno.unwrap_or(0),
                            segments: vec![(line.text.clone(), false)],
                            text: line.text.clone(),
                            kind: DiffLineKind::Context,
                            line_idx_in_hunk: idx,
                            moved_group_id: None,
                        }),
                    });
                    idx += 1;
                } else {
                    // Collect contiguous Deletions and Additions in this change cluster
                    let mut dels: Vec<(usize, &DiffLine)> = Vec::new();
                    let mut adds: Vec<(usize, &DiffLine)> = Vec::new();
                    while idx < hunk.lines.len() && hunk.lines[idx].kind != DiffLineKind::Context {
                        match hunk.lines[idx].kind {
                            DiffLineKind::Deletion => dels.push((idx, &hunk.lines[idx])),
                            DiffLineKind::Addition => adds.push((idx, &hunk.lines[idx])),
                            DiffLineKind::Context => unreachable!(),
                        }
                        idx += 1;
                    }
                    let group_id = change_group_counter;
                    change_group_counter += 1;
                    let max_len = dels.len().max(adds.len());
                    let is_modified_pair = !dels.is_empty() && !adds.is_empty();

                    for pair_i in 0..max_len {
                        let d_opt = dels.get(pair_i);
                        let a_opt = adds.get(pair_i);
                        let (l_segs, r_segs) = match (d_opt, a_opt) {
                            (Some((_, d)), Some((_, a))) => {
                                Self::word_diff_segments(&d.text, &a.text, self.ignore_ws)
                            }
                            (Some((_, d)), None) => (vec![(d.text.clone(), false)], Vec::new()),
                            (None, Some((_, a))) => (Vec::new(), vec![(a.text.clone(), false)]),
                            (None, None) => (Vec::new(), Vec::new()),
                        };

                        rows.push(SideBySideRow::LinePair {
                            hunk_index: hunk_idx,
                            change_group_id: Some(group_id),
                            is_first_in_group: pair_i == 0,
                            is_modified_pair,
                            left: d_opt.map(|(l_idx, d)| SideBySideCell {
                                lineno: d.old_lineno.unwrap_or(0),
                                text: d.text.clone(),
                                kind: DiffLineKind::Deletion,
                                line_idx_in_hunk: *l_idx,
                                segments: l_segs,
                                moved_group_id: d.moved_group_id,
                            }),
                            right: a_opt.map(|(r_idx, a)| SideBySideCell {
                                lineno: a.new_lineno.unwrap_or(0),
                                text: a.text.clone(),
                                kind: DiffLineKind::Addition,
                                line_idx_in_hunk: *r_idx,
                                segments: r_segs,
                                moved_group_id: a.moved_group_id,
                            }),
                        });
                    }
                }
            }
        }

        rows
    }

    fn push_coalesced_segment(out: &mut Vec<(String, bool)>, text: &str, emphasized: bool) {
        if text.is_empty() {
            return;
        }
        if let Some((last_text, last_emp)) = out.last_mut()
            && *last_emp == emphasized
        {
            last_text.push_str(text);
            return;
        }
        out.push((text.to_string(), emphasized));
    }

    fn word_diff_segments(
        old_line: &str,
        new_line: &str,
        ignore_ws: IgnoreWhitespace,
    ) -> WordDiffPair {
        let suppress_ws = matches!(ignore_ws, IgnoreWhitespace::All | IgnoreWhitespace::Change);
        if old_line.len() > 500 || new_line.len() > 500 {
            let old_emp = !suppress_ws || !old_line.chars().all(char::is_whitespace);
            let new_emp = !suppress_ws || !new_line.chars().all(char::is_whitespace);
            let left = if old_line.is_empty() {
                Vec::new()
            } else {
                vec![(old_line.to_string(), old_emp)]
            };
            let right = if new_line.is_empty() {
                Vec::new()
            } else {
                vec![(new_line.to_string(), new_emp)]
            };
            return (left, right);
        }
        let diff = TextDiff::from_words(old_line, new_line);
        let mut left = Vec::new();
        let mut right = Vec::new();
        for change in diff.iter_all_changes() {
            let val = change.value();
            match change.tag() {
                ChangeTag::Equal => {
                    Self::push_coalesced_segment(&mut left, val, false);
                    Self::push_coalesced_segment(&mut right, val, false);
                }
                ChangeTag::Delete => {
                    let emp = !suppress_ws || !val.chars().all(char::is_whitespace);
                    Self::push_coalesced_segment(&mut left, val, emp);
                }
                ChangeTag::Insert => {
                    let emp = !suppress_ws || !val.chars().all(char::is_whitespace);
                    Self::push_coalesced_segment(&mut right, val, emp);
                }
            }
        }
        (left, right)
    }

    fn format_git_patch_path(prefix: &str, path: &str) -> String {
        let full = format!("{prefix}{path}");
        let needs_quote = full
            .bytes()
            .any(|b| matches!(b, b'"' | b'\\' | b'\t' | b'\n' | b'\r' | 0x00..=0x1f | 0x7f));
        if !needs_quote {
            return full;
        }
        let mut out = String::with_capacity(full.len() + 4);
        out.push('"');
        for ch in full.chars() {
            match ch {
                '\\' => out.push_str("\\\\"),
                '"' => out.push_str("\\\""),
                '\t' => out.push_str("\\t"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\x07' => out.push_str("\\a"),
                '\x08' => out.push_str("\\b"),
                '\x0b' => out.push_str("\\v"),
                '\x0c' => out.push_str("\\f"),
                c if (c as u32) < 0x20 || (c as u32) == 0x7f => {
                    out.push_str(&format!("\\{:03o}", c as u32));
                }
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }

    fn patch_headers(&self, new_file: bool, deleted_file: bool) -> (String, String) {
        let a_path = Self::format_git_patch_path("a/", &self.file_path);
        let b_path = Self::format_git_patch_path("b/", &self.file_path);
        if new_file {
            ("--- /dev/null\n".to_string(), format!("+++ {b_path}\n"))
        } else if deleted_file {
            (format!("--- {a_path}\n"), "+++ /dev/null\n".to_string())
        } else {
            (format!("--- {a_path}\n"), format!("+++ {b_path}\n"))
        }
    }

    fn push_patch_line(out: &mut String, prefix: char, text: &str, eol_suffix: &str) {
        out.push(prefix);
        out.push_str(text);
        if eol_suffix.is_empty() {
            out.push_str("\n\\ No newline at end of file\n");
        } else {
            out.push_str(eol_suffix);
        }
    }

    /// Generate a standalone unified diff patch for a single hunk (`hunk_index`) suitable for
    /// `git apply --cached --unidiff-zero` or `git apply --reverse --unidiff-zero`.
    pub fn build_hunk_patch(&self, hunk_index: usize) -> Option<String> {
        self.build_hunk_patch_with_direction(hunk_index, false)
    }

    /// Generate a standalone forward-formatted unified diff patch for a single hunk (`hunk_index`).
    ///
    /// `_reverse` is retained for API symmetry with [`Self::build_single_line_patch_with_direction`]:
    /// because a full hunk patch already includes every old (`-`) and new (`+`) line in the hunk,
    /// the forward-formatted unified patch is natively valid for both `git apply --cached` (forward)
    /// and `git apply --reverse` / `git apply --cached --reverse` (reverse).
    pub fn build_hunk_patch_with_direction(&self, hunk_index: usize, _reverse: bool) -> Option<String> {
        let hunk = self.hunks.get(hunk_index)?;
        let (hdr_old, hdr_new) = self.patch_headers(self.is_new_file, self.is_deleted_file);
        let mut out = String::new();
        out.push_str(&hdr_old);
        out.push_str(&hdr_new);
        out.push_str(&format!(
            "@@ -{},{} +{},{} @@\n",
            hunk.old_start, hunk.old_count, hunk.new_start, hunk.new_count
        ));
        for line in &hunk.lines {
            let prefix = match line.kind {
                DiffLineKind::Context => ' ',
                DiffLineKind::Addition => '+',
                DiffLineKind::Deletion => '-',
            };
            Self::push_patch_line(&mut out, prefix, &line.text, &line.eol_suffix);
        }
        Some(out)
    }

    /// Generate a contextual unified diff patch for a single changed line (`line_index` within `hunk_index`)
    /// for forward `git apply --cached`.
    pub fn build_single_line_patch(&self, hunk_index: usize, line_index: usize) -> Option<String> {
        self.build_single_line_patch_with_direction(hunk_index, line_index, false)
    }

    /// Generate a unified diff patch for a single changed line (`line_index` within `hunk_index`),
    /// anchoring context in `old_lines_full` when `reverse == false` (forward stage/apply)
    /// and in `new_lines_full` when `reverse == true` (`git apply --reverse` unstage/discard).
    pub fn build_single_line_patch_with_direction(
        &self,
        hunk_index: usize,
        line_index: usize,
        reverse: bool,
    ) -> Option<String> {
        let hunk = self.hunks.get(hunk_index)?;
        let target = hunk.lines.get(line_index)?;
        if target.kind == DiffLineKind::Context {
            return None;
        }

        let mut out = String::new();
        if !reverse {
            if self.is_new_file {
                let (hdr_old, hdr_new) = self.patch_headers(true, false);
                out.push_str(&hdr_old);
                out.push_str(&hdr_new);
                out.push_str("@@ -0,0 +1,1 @@\n");
                Self::push_patch_line(&mut out, '+', &target.text, &target.eol_suffix);
                return Some(out);
            }
            if self.is_deleted_file && self.old_lines_full.len() == 1 {
                let (hdr_old, hdr_new) = self.patch_headers(false, true);
                out.push_str(&hdr_old);
                out.push_str(&hdr_new);
                out.push_str("@@ -1,1 +0,0 @@\n");
                Self::push_patch_line(&mut out, '-', &target.text, &target.eol_suffix);
                return Some(out);
            }

            let (hdr_old, hdr_new) = self.patch_headers(false, false);
            out.push_str(&hdr_old);
            out.push_str(&hdr_new);

            match target.kind {
                DiffLineKind::Deletion => {
                    let idx = target.old_lineno?.saturating_sub(1);
                    let ctx_start = idx.saturating_sub(3);
                    let ctx_end = (idx + 4).min(self.old_lines_full.len());
                    let before_len = idx - ctx_start;
                    let after_len = ctx_end.saturating_sub(idx + 1);
                    let old_start = ctx_start + 1;
                    let old_count = before_len + 1 + after_len;
                    let new_count = before_len + after_len;
                    let new_start = if new_count == 0 { 0 } else { old_start };
                    out.push_str(&format!(
                        "@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"
                    ));
                    for i in ctx_start..idx {
                        let eol = self
                            .old_line_endings
                            .get(i)
                            .map(String::as_str)
                            .unwrap_or("\n");
                        Self::push_patch_line(&mut out, ' ', &self.old_lines_full[i], eol);
                    }
                    Self::push_patch_line(&mut out, '-', &target.text, &target.eol_suffix);
                    for i in (idx + 1)..ctx_end {
                        let eol = self
                            .old_line_endings
                            .get(i)
                            .map(String::as_str)
                            .unwrap_or("\n");
                        Self::push_patch_line(&mut out, ' ', &self.old_lines_full[i], eol);
                    }
                }
                DiffLineKind::Addition => {
                    let anchor_old = hunk.lines[..line_index]
                        .iter()
                        .rev()
                        .find_map(|l| l.old_lineno)
                        .unwrap_or_else(|| {
                            if hunk.old_count > 0 {
                                hunk.old_start.saturating_sub(1)
                            } else {
                                hunk.old_start
                            }
                        })
                        .min(self.old_lines_full.len());

                    if anchor_old == self.old_lines_full.len()
                        && !self.old_has_eof_newline
                        && !self.old_lines_full.is_empty()
                    {
                        let last_idx = self.old_lines_full.len() - 1;
                        let ctx_start = last_idx.saturating_sub(2);
                        let before_len = last_idx - ctx_start;
                        let old_start = ctx_start + 1;
                        let old_count = before_len + 1;
                        let new_start = old_start;
                        let new_count = before_len + 2;
                        out.push_str(&format!(
                            "@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"
                        ));
                        for i in ctx_start..last_idx {
                            let eol = self
                                .old_line_endings
                                .get(i)
                                .map(String::as_str)
                                .unwrap_or("\n");
                            Self::push_patch_line(&mut out, ' ', &self.old_lines_full[i], eol);
                        }
                        let last_text = &self.old_lines_full[last_idx];
                        Self::push_patch_line(&mut out, '-', last_text, "");
                        let restored_eol = match self.old_eol {
                            FileEol::Crlf => "\r\n",
                            _ => "\n",
                        };
                        Self::push_patch_line(&mut out, '+', last_text, restored_eol);
                        Self::push_patch_line(&mut out, '+', &target.text, &target.eol_suffix);
                    } else {
                        let ctx_start = anchor_old.saturating_sub(3);
                        let ctx_end = (anchor_old + 3).min(self.old_lines_full.len());
                        let before_len = anchor_old - ctx_start;
                        let after_len = ctx_end - anchor_old;
                        let old_count = before_len + after_len;
                        let old_start = if old_count == 0 { 0 } else { ctx_start + 1 };
                        let new_count = old_count + 1;
                        let new_start = if old_count == 0 { 1 } else { old_start };
                        out.push_str(&format!(
                            "@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"
                        ));
                        for i in ctx_start..anchor_old {
                            let eol = self
                                .old_line_endings
                                .get(i)
                                .map(String::as_str)
                                .unwrap_or("\n");
                            Self::push_patch_line(&mut out, ' ', &self.old_lines_full[i], eol);
                        }
                        Self::push_patch_line(&mut out, '+', &target.text, &target.eol_suffix);
                        for i in anchor_old..ctx_end {
                            let eol = self
                                .old_line_endings
                                .get(i)
                                .map(String::as_str)
                                .unwrap_or("\n");
                            Self::push_patch_line(&mut out, ' ', &self.old_lines_full[i], eol);
                        }
                    }
                }
                DiffLineKind::Context => unreachable!(),
            }
        } else {
            // Reverse mode (`git apply --reverse`): patch must match `new_lines_full`
            if self.is_new_file && self.new_lines_full.len() == 1 {
                let (hdr_old, hdr_new) = self.patch_headers(true, false);
                out.push_str(&hdr_old);
                out.push_str(&hdr_new);
                out.push_str("@@ -0,0 +1,1 @@\n");
                Self::push_patch_line(&mut out, '+', &target.text, &target.eol_suffix);
                return Some(out);
            }
            // Intentionally does NOT require `old_lines_full.len() == 1` (symmetric with `is_new_file`
            // in forward mode): in `--reverse`, `new_lines_full` is empty, so restoring the first line
            // must emit `+++ /dev/null`. Callers must recompute `FileDiffDocument` before a second line.
            if self.is_deleted_file {
                let (hdr_old, hdr_new) = self.patch_headers(false, true);
                out.push_str(&hdr_old);
                out.push_str(&hdr_new);
                out.push_str("@@ -1,1 +0,0 @@\n");
                Self::push_patch_line(&mut out, '-', &target.text, &target.eol_suffix);
                return Some(out);
            }

            let (hdr_old, hdr_new) = self.patch_headers(false, false);
            out.push_str(&hdr_old);
            out.push_str(&hdr_new);

            match target.kind {
                DiffLineKind::Addition => {
                    let idx = target.new_lineno?.saturating_sub(1);
                    let ctx_start = idx.saturating_sub(3);
                    let ctx_end = (idx + 4).min(self.new_lines_full.len());
                    let before_len = idx - ctx_start;
                    let after_len = ctx_end.saturating_sub(idx + 1);
                    let new_start = ctx_start + 1;
                    let new_count = before_len + 1 + after_len;
                    let old_count = before_len + after_len;
                    let old_start = if old_count == 0 { 0 } else { new_start };
                    out.push_str(&format!(
                        "@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"
                    ));
                    for i in ctx_start..idx {
                        let eol = self
                            .new_line_endings
                            .get(i)
                            .map(String::as_str)
                            .unwrap_or("\n");
                        Self::push_patch_line(&mut out, ' ', &self.new_lines_full[i], eol);
                    }
                    Self::push_patch_line(&mut out, '+', &target.text, &target.eol_suffix);
                    for i in (idx + 1)..ctx_end {
                        let eol = self
                            .new_line_endings
                            .get(i)
                            .map(String::as_str)
                            .unwrap_or("\n");
                        Self::push_patch_line(&mut out, ' ', &self.new_lines_full[i], eol);
                    }
                }
                DiffLineKind::Deletion => {
                    let anchor_new = hunk.lines[..line_index]
                        .iter()
                        .rev()
                        .find_map(|l| l.new_lineno)
                        .unwrap_or_else(|| {
                            if hunk.new_count > 0 {
                                hunk.new_start.saturating_sub(1)
                            } else {
                                hunk.new_start
                            }
                        })
                        .min(self.new_lines_full.len());

                    if anchor_new == self.new_lines_full.len()
                        && !self.new_has_eof_newline
                        && !self.new_lines_full.is_empty()
                    {
                        let last_idx = self.new_lines_full.len() - 1;
                        let ctx_start = last_idx.saturating_sub(2);
                        let before_len = last_idx - ctx_start;
                        let new_start = ctx_start + 1;
                        let new_count = before_len + 1;
                        let old_start = new_start;
                        let old_count = before_len + 2;
                        out.push_str(&format!(
                            "@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"
                        ));
                        for i in ctx_start..last_idx {
                            let eol = self
                                .new_line_endings
                                .get(i)
                                .map(String::as_str)
                                .unwrap_or("\n");
                            Self::push_patch_line(&mut out, ' ', &self.new_lines_full[i], eol);
                        }
                        let last_text = &self.new_lines_full[last_idx];
                        let restored_eol = match self.new_eol {
                            FileEol::Crlf => "\r\n",
                            _ => "\n",
                        };
                        Self::push_patch_line(&mut out, '-', last_text, restored_eol);
                        Self::push_patch_line(&mut out, '-', &target.text, &target.eol_suffix);
                        Self::push_patch_line(&mut out, '+', last_text, "");
                    } else {
                        let ctx_start = anchor_new.saturating_sub(3);
                        let ctx_end = (anchor_new + 3).min(self.new_lines_full.len());
                        let before_len = anchor_new - ctx_start;
                        let after_len = ctx_end - anchor_new;
                        let new_count = before_len + after_len;
                        let new_start = if new_count == 0 { 0 } else { ctx_start + 1 };
                        let old_count = new_count + 1;
                        let old_start = if new_count == 0 { 1 } else { new_start };
                        out.push_str(&format!(
                            "@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"
                        ));
                        for i in ctx_start..anchor_new {
                            let eol = self
                                .new_line_endings
                                .get(i)
                                .map(String::as_str)
                                .unwrap_or("\n");
                            Self::push_patch_line(&mut out, ' ', &self.new_lines_full[i], eol);
                        }
                        Self::push_patch_line(&mut out, '-', &target.text, &target.eol_suffix);
                        for i in anchor_new..ctx_end {
                            let eol = self
                                .new_line_endings
                                .get(i)
                                .map(String::as_str)
                                .unwrap_or("\n");
                            Self::push_patch_line(&mut out, ' ', &self.new_lines_full[i], eol);
                        }
                    }
                }
                DiffLineKind::Context => unreachable!(),
            }
        }
        Some(out)
    }

    /// Find the `(del_line_idx, add_line_idx)` pair inside `hunk_index` if `line_index` belongs to
    /// an aligned modified line pair (`k`-th deletion paired with `k`-th addition in a change cluster).
    pub fn find_paired_modification(
        &self,
        hunk_index: usize,
        line_index: usize,
    ) -> Option<(usize, usize)> {
        let hunk = self.hunks.get(hunk_index)?;
        if line_index >= hunk.lines.len() || hunk.lines[line_index].kind == DiffLineKind::Context {
            return None;
        }
        let mut idx = 0usize;
        while idx < hunk.lines.len() {
            if hunk.lines[idx].kind == DiffLineKind::Context {
                idx += 1;
                continue;
            }
            let cluster_start = idx;
            let mut dels = Vec::new();
            let mut adds = Vec::new();
            while idx < hunk.lines.len() && hunk.lines[idx].kind != DiffLineKind::Context {
                match hunk.lines[idx].kind {
                    DiffLineKind::Deletion => dels.push(idx),
                    DiffLineKind::Addition => adds.push(idx),
                    DiffLineKind::Context => unreachable!(),
                }
                idx += 1;
            }
            if line_index >= cluster_start && line_index < idx {
                let paired_len = dels.len().min(adds.len());
                for k in 0..paired_len {
                    if dels[k] == line_index || adds[k] == line_index {
                        return Some((dels[k], adds[k]));
                    }
                }
                return None;
            }
        }
        None
    }

    /// Generate an atomic replacement unified patch (`-old_line` + `+new_line`) for a paired
    /// modified line, anchored in `old_lines_full` when `reverse == false` (Stage Line) and in
    /// `new_lines_full` when `reverse == true` (Unstage Line / Discard Line).
    pub fn build_modified_pair_patch_with_direction(
        &self,
        hunk_index: usize,
        del_line_index: usize,
        add_line_index: usize,
        reverse: bool,
    ) -> Option<String> {
        if self.is_new_file || self.is_deleted_file {
            return None;
        }
        let hunk = self.hunks.get(hunk_index)?;
        let del_line = hunk.lines.get(del_line_index)?;
        let add_line = hunk.lines.get(add_line_index)?;
        if del_line.kind != DiffLineKind::Deletion || add_line.kind != DiffLineKind::Addition {
            return None;
        }

        let mut out = String::new();
        let (hdr_old, hdr_new) = self.patch_headers(false, false);
        out.push_str(&hdr_old);
        out.push_str(&hdr_new);

        if !reverse {
            let idx = del_line.old_lineno?.saturating_sub(1);
            if idx >= self.old_lines_full.len() {
                return None;
            }
            let ctx_start = idx.saturating_sub(3);
            let ctx_end = (idx + 4).min(self.old_lines_full.len());
            let count = (idx - ctx_start) + 1 + ctx_end.saturating_sub(idx + 1);
            let start = ctx_start + 1;
            out.push_str(&format!("@@ -{start},{count} +{start},{count} @@\n"));
            for i in ctx_start..idx {
                let eol = self
                    .old_line_endings
                    .get(i)
                    .map(String::as_str)
                    .unwrap_or("\n");
                Self::push_patch_line(&mut out, ' ', &self.old_lines_full[i], eol);
            }
            Self::push_patch_line(&mut out, '-', &del_line.text, &del_line.eol_suffix);
            Self::push_patch_line(&mut out, '+', &add_line.text, &add_line.eol_suffix);
            for i in (idx + 1)..ctx_end {
                let eol = self
                    .old_line_endings
                    .get(i)
                    .map(String::as_str)
                    .unwrap_or("\n");
                Self::push_patch_line(&mut out, ' ', &self.old_lines_full[i], eol);
            }
        } else {
            let idx = add_line.new_lineno?.saturating_sub(1);
            if idx >= self.new_lines_full.len() {
                return None;
            }
            let ctx_start = idx.saturating_sub(3);
            let ctx_end = (idx + 4).min(self.new_lines_full.len());
            let count = (idx - ctx_start) + 1 + ctx_end.saturating_sub(idx + 1);
            let start = ctx_start + 1;
            out.push_str(&format!("@@ -{start},{count} +{start},{count} @@\n"));
            for i in ctx_start..idx {
                let eol = self
                    .new_line_endings
                    .get(i)
                    .map(String::as_str)
                    .unwrap_or("\n");
                Self::push_patch_line(&mut out, ' ', &self.new_lines_full[i], eol);
            }
            Self::push_patch_line(&mut out, '-', &del_line.text, &del_line.eol_suffix);
            Self::push_patch_line(&mut out, '+', &add_line.text, &add_line.eol_suffix);
            for i in (idx + 1)..ctx_end {
                let eol = self
                    .new_line_endings
                    .get(i)
                    .map(String::as_str)
                    .unwrap_or("\n");
                Self::push_patch_line(&mut out, ' ', &self.new_lines_full[i], eol);
            }
        }
        Some(out)
    }

    /// Stage/unstage/discard a single row's change: if `line_index` belongs to a modified line pair
    /// (`-old` -> `+new`), replaces the line in-place instead of duplicating or deleting the whole line;
    /// otherwise applies the standalone addition or deletion.
    pub fn build_smart_line_patch_with_direction(
        &self,
        hunk_index: usize,
        line_index: usize,
        reverse: bool,
    ) -> Option<String> {
        if let Some((del_idx, add_idx)) = self.find_paired_modification(hunk_index, line_index) {
            self.build_modified_pair_patch_with_direction(hunk_index, del_idx, add_idx, reverse)
        } else {
            self.build_single_line_patch_with_direction(hunk_index, line_index, reverse)
        }
    }
}

// =============================================================================
// 3-Way Conflict Solver (`wndConflictSolver`)
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConflictSolverLayout {
    /// `mergelayout-left-merge` — Ours & Merged side by side
    LeftAndMerge,
    /// `mergelayout-all` — Ours | Working Tree (Merged) | Theirs
    ThreeColumnsAll,
    /// `mergelayout-merge-right` — Merged & Theirs side by side
    MergeAndRight,
    /// `mergelayout-left-right-above-merge` — Ours & Theirs on top, Merged Output below
    LeftRightAboveMerge,
}

impl ConflictSolverLayout {
    pub fn all() -> &'static [Self] {
        &[
            Self::LeftAndMerge,
            Self::ThreeColumnsAll,
            Self::MergeAndRight,
            Self::LeftRightAboveMerge,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::LeftAndMerge => "Left + Merge",
            Self::ThreeColumnsAll => "All",
            Self::MergeAndRight => "Merge + Right",
            Self::LeftRightAboveMerge => "Merge Below",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConflictChoice {
    Unresolved,
    TakeOurs,
    TakeTheirs,
    TakeBothOursFirst,
    TakeBothTheirsFirst,
    Custom(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConflictLineStyle {
    Clean,
    ConflictNormal,
    ConflictMarker,
    ConflictWorkingMod,
    Resolved,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictPaneLine {
    pub lineno: usize,
    pub text: String,
    pub conflict_id: Option<usize>,
    pub style: ConflictLineStyle,
    pub is_active_line: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictRibbonSpan {
    pub conflict_id: usize,
    pub is_resolved: bool,
    /// 0-based `[start, end)` line range in Left (`ours`) pane
    pub left_range: (usize, usize),
    /// 0-based `[start, end)` line range in Center (`Working Tree`) pane
    pub center_range: (usize, usize),
    /// 0-based `[start, end)` line range in Right (`theirs`) pane
    pub right_range: (usize, usize),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ThreeWayPaneProjection {
    pub left_lines: Vec<ConflictPaneLine>,
    pub center_lines: Vec<ConflictPaneLine>,
    pub right_lines: Vec<ConflictPaneLine>,
    pub ribbons: Vec<ConflictRibbonSpan>,
    #[serde(default)]
    pub max_code_chars: usize,
}

pub fn is_conflict_marker_line(line: &str) -> bool {
    let trimmed = line.trim_end_matches('\r');
    trimmed.starts_with("<<<<<<<")
        || trimmed.starts_with(">>>>>>>")
        || trimmed.starts_with("|||||||")
        || trimmed == "======="
        || trimmed.starts_with("======= ")
        || trimmed.starts_with("=======\t")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConflictStageValidationError {
    UnresolvedRegions {
        count: usize,
        first_conflict_id: usize,
    },
    RemainingMarkers {
        line_no: usize,
        marker: String,
    },
}

impl std::fmt::Display for ConflictStageValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnresolvedRegions {
                count,
                first_conflict_id,
            } => write!(
                f,
                "{count} unresolved conflict region(s) remaining (first: #{first_conflict_id})"
            ),
            Self::RemainingMarkers { line_no, marker } => {
                write!(f, "Remaining conflict marker '{marker}' at line {line_no}")
            }
        }
    }
}

impl std::error::Error for ConflictStageValidationError {}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictRegion {
    pub id: usize,
    pub ours_label: String,
    pub theirs_label: String,
    pub ours_lines: Vec<String>,
    pub working_tree_ours_lines: Vec<String>,
    pub base_lines: Vec<String>,
    pub theirs_lines: Vec<String>,
    pub working_tree_theirs_lines: Vec<String>,
    pub choice: ConflictChoice,
    #[serde(default = "default_true")]
    pub has_markers: bool,
}

impl ConflictRegion {
    pub fn resolved_lines(&self) -> Vec<String> {
        match &self.choice {
            ConflictChoice::Unresolved => {
                if self.has_markers {
                    let mut out = vec![format!("<<<<<<< {}", self.ours_label)];
                    out.extend(self.working_tree_ours_lines.clone());
                    out.push("=======".to_string());
                    out.extend(self.working_tree_theirs_lines.clone());
                    out.push(format!(">>>>>>> {}", self.theirs_label));
                    out
                } else {
                    self.working_tree_ours_lines.clone()
                }
            }
            ConflictChoice::TakeOurs => self.ours_lines.clone(),
            ConflictChoice::TakeTheirs => self.theirs_lines.clone(),
            ConflictChoice::TakeBothOursFirst => {
                let mut out = self.ours_lines.clone();
                out.extend(self.theirs_lines.clone());
                out
            }
            ConflictChoice::TakeBothTheirsFirst => {
                let mut out = self.theirs_lines.clone();
                out.extend(self.ours_lines.clone());
                out
            }
            ConflictChoice::Custom(text) => {
                if text.is_empty() {
                    Vec::new()
                } else {
                    text.split('\n')
                        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
                        .collect()
                }
            }
        }
    }

    pub fn is_resolved(&self) -> bool {
        !matches!(self.choice, ConflictChoice::Unresolved)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum MergeSegment {
    Clean(Vec<String>),
    Conflict(ConflictRegion),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThreeWayMergeDocument {
    pub file_path: String,
    pub ours_header: String,
    pub center_header: String,
    pub theirs_header: String,
    pub segments: Vec<MergeSegment>,
    #[serde(default = "default_true")]
    pub trailing_newline: bool,
    #[serde(default)]
    pub use_crlf: bool,
}

impl Default for ThreeWayMergeDocument {
    fn default() -> Self {
        Self {
            file_path: String::new(),
            ours_header: String::new(),
            center_header: String::new(),
            theirs_header: String::new(),
            segments: Vec::new(),
            trailing_newline: true,
            use_crlf: false,
        }
    }
}

impl ThreeWayMergeDocument {
    fn is_marker_with_opt_label(line: &str, marker: &str) -> Option<String> {
        if line == marker {
            Some(String::new())
        } else if let Some(rest) = line.strip_prefix(marker)
            && (rest.starts_with(' ') || rest.starts_with('\t'))
        {
            Some(rest.trim().to_string())
        } else {
            None
        }
    }

    fn split_plain_lines(text: &str) -> Vec<String> {
        if text.is_empty() {
            return Vec::new();
        }
        text.lines()
            .map(|l| l.trim_end_matches('\r').to_string())
            .collect()
    }

    /// Parse a file containing standard Git conflict markers (`<<<<<<<`, `|||||||`, `=======`, `>>>>>>>`).
    pub fn parse_conflicted_text(file_path: &str, content: &str) -> Self {
        let mut segments = Vec::new();
        let mut current_clean = Vec::new();
        let mut conflict_id = 0usize;

        #[derive(PartialEq)]
        enum State {
            Normal,
            InOurs,
            InBase,
            InTheirs,
        }

        let mut state = State::Normal;
        let mut ours_label = String::new();
        let mut first_ours_label = String::new();
        let mut first_theirs_label = String::new();
        let mut ours_lines: Vec<String> = Vec::new();
        let mut base_lines: Vec<String> = Vec::new();
        let mut theirs_lines: Vec<String> = Vec::new();

        let trailing_newline = !content.is_empty() && content.ends_with('\n');
        let use_crlf = content.contains("\r\n");

        for raw_line in content.lines() {
            let line = raw_line.trim_end_matches('\r');
            if state == State::Normal
                && let Some(lbl) = Self::is_marker_with_opt_label(line, "<<<<<<<")
            {
                if !current_clean.is_empty() {
                    segments.push(MergeSegment::Clean(std::mem::take(&mut current_clean)));
                }
                ours_label = lbl;
                if first_ours_label.is_empty() && !ours_label.is_empty() {
                    first_ours_label = ours_label.clone();
                }
                ours_lines.clear();
                base_lines.clear();
                theirs_lines.clear();
                state = State::InOurs;
            } else if state == State::InOurs
                && Self::is_marker_with_opt_label(line, "|||||||").is_some()
            {
                state = State::InBase;
            } else if (state == State::InOurs || state == State::InBase) && line == "=======" {
                state = State::InTheirs;
            } else if state == State::InTheirs
                && let Some(theirs_label) = Self::is_marker_with_opt_label(line, ">>>>>>>")
            {
                if first_theirs_label.is_empty() && !theirs_label.is_empty() {
                    first_theirs_label = theirs_label.clone();
                }
                conflict_id += 1;
                let wt_ours = ours_lines.clone();
                let wt_theirs = theirs_lines.clone();
                segments.push(MergeSegment::Conflict(ConflictRegion {
                    id: conflict_id,
                    ours_label: if ours_label.is_empty() {
                        "HEAD".to_string()
                    } else {
                        std::mem::take(&mut ours_label)
                    },
                    theirs_label: if theirs_label.is_empty() {
                        "incoming".to_string()
                    } else {
                        theirs_label
                    },
                    ours_lines: std::mem::take(&mut ours_lines),
                    working_tree_ours_lines: wt_ours,
                    base_lines: std::mem::take(&mut base_lines),
                    theirs_lines: std::mem::take(&mut theirs_lines),
                    working_tree_theirs_lines: wt_theirs,
                    choice: ConflictChoice::Unresolved,
                    has_markers: true,
                }));
                state = State::Normal;
            } else {
                match state {
                    State::Normal => current_clean.push(line.to_string()),
                    State::InOurs => ours_lines.push(line.to_string()),
                    State::InBase => base_lines.push(line.to_string()),
                    State::InTheirs => theirs_lines.push(line.to_string()),
                }
            }
        }

        // Flush any unclosed conflict block at EOF without silently discarding lines
        match state {
            State::Normal => {}
            State::InTheirs => {
                if !current_clean.is_empty() {
                    segments.push(MergeSegment::Clean(std::mem::take(&mut current_clean)));
                }
                conflict_id += 1;
                let wt_ours = ours_lines.clone();
                let wt_theirs = theirs_lines.clone();
                segments.push(MergeSegment::Conflict(ConflictRegion {
                    id: conflict_id,
                    ours_label: if ours_label.is_empty() {
                        "HEAD".to_string()
                    } else {
                        std::mem::take(&mut ours_label)
                    },
                    theirs_label: "unclosed".to_string(),
                    ours_lines: std::mem::take(&mut ours_lines),
                    working_tree_ours_lines: wt_ours,
                    base_lines: std::mem::take(&mut base_lines),
                    theirs_lines: std::mem::take(&mut theirs_lines),
                    working_tree_theirs_lines: wt_theirs,
                    choice: ConflictChoice::Unresolved,
                    has_markers: true,
                }));
            }
            State::InOurs => {
                if ours_label.is_empty() {
                    current_clean.push("<<<<<<<".to_string());
                } else {
                    current_clean.push(format!("<<<<<<< {ours_label}"));
                }
                current_clean.extend(ours_lines);
            }
            State::InBase => {
                if ours_label.is_empty() {
                    current_clean.push("<<<<<<<".to_string());
                } else {
                    current_clean.push(format!("<<<<<<< {ours_label}"));
                }
                current_clean.extend(ours_lines);
                current_clean.push("||||||| base".to_string());
                current_clean.extend(base_lines);
            }
        }

        if !current_clean.is_empty() {
            segments.push(MergeSegment::Clean(current_clean));
        }

        let ours_hdr = if first_ours_label.is_empty() {
            format!("HEAD (\"ours\" — {file_path})")
        } else {
            format!("{first_ours_label} (\"ours\")")
        };
        let theirs_hdr = if first_theirs_label.is_empty() {
            format!("Merge source (\"theirs\" — {file_path})")
        } else {
            format!("{first_theirs_label} (\"theirs\")")
        };

        Self {
            file_path: file_path.to_string(),
            ours_header: ours_hdr,
            center_header: format!("Working Tree — {file_path}"),
            theirs_header: theirs_hdr,
            segments,
            trailing_newline,
            use_crlf,
        }
    }

    /// Build a 3-Way Merge Document directly from three versions of a real repository file using
    /// true 3-way `diff3` alignment against `base_text`:
    /// - `left_text` ("ours", e.g., `HEAD:<path>` or index stage `:2:<path>`)
    /// - `center_text` ("Working Tree", e.g., the file on disk in `<repo>/<path>`)
    /// - `right_text` ("theirs", e.g., index stage `:3:<path>`, `<branch>:<path>`, `Index`, or modified version)
    #[allow(clippy::too_many_arguments)]
    pub fn from_three_versions(
        file_path: &str,
        ours_header: &str,
        center_header: &str,
        theirs_header: &str,
        ours_label: &str,
        theirs_label: &str,
        base_text: &str,
        left_text: &str,
        center_text: &str,
        right_text: &str,
        has_markers: bool,
    ) -> Self {
        let has_stage_blobs = !left_text.is_empty() || !right_text.is_empty();
        if has_markers
            && !has_stage_blobs
            && center_text.lines().any(|raw| {
                Self::is_marker_with_opt_label(raw.trim_end_matches('\r'), "<<<<<<<").is_some()
            })
        {
            let mut doc = Self::parse_conflicted_text(file_path, center_text);
            doc.ours_header = ours_header.to_string();
            doc.center_header = center_header.to_string();
            doc.theirs_header = theirs_header.to_string();
            return doc;
        }

        let parsed_wt_conflicts: Vec<ConflictRegion> = if has_markers {
            Self::parse_conflicted_text(file_path, center_text)
                .segments
                .into_iter()
                .filter_map(|seg| match seg {
                    MergeSegment::Conflict(c) => Some(c),
                    MergeSegment::Clean(_) => None,
                })
                .collect()
        } else {
            Vec::new()
        };

        let base_lines = Self::split_plain_lines(base_text);
        let left_lines = Self::split_plain_lines(left_text);
        let center_lines = if has_markers {
            left_lines.clone()
        } else {
            Self::split_plain_lines(center_text)
        };
        let right_lines = Self::split_plain_lines(right_text);

        let n_b = base_lines.len();
        let n_l = left_lines.len();
        let n_c = center_lines.len();
        let n_r = right_lines.len();

        let base_refs: Vec<&str> = base_lines.iter().map(String::as_str).collect();
        let map_base_eq = |other: &[String]| -> Vec<Option<usize>> {
            let other_refs: Vec<&str> = other.iter().map(String::as_str).collect();
            let diff = TextDiff::from_slices(&base_refs, &other_refs);
            let mut eq = vec![None; n_b];
            for op in diff.ops() {
                if let similar::DiffOp::Equal {
                    old_index,
                    new_index,
                    len,
                } = *op
                {
                    for k in 0..len {
                        if old_index + k < n_b {
                            eq[old_index + k] = Some(new_index + k);
                        }
                    }
                }
            }
            eq
        };

        let left_eq = map_base_eq(&left_lines);
        let right_eq = map_base_eq(&right_lines);
        let center_eq = if has_markers {
            left_eq.clone()
        } else {
            map_base_eq(&center_lines)
        };

        let mut segments = Vec::new();
        let mut current_clean = Vec::new();
        let mut conflict_id = 0usize;
        let mut unresolved_wt_idx = 0usize;

        let mut next_b = 0usize;
        let mut next_l = 0usize;
        let mut next_r = 0usize;
        let mut next_c = 0usize;

        let encode_custom_lines = |lines: &[String]| -> ConflictChoice {
            if lines.len() == 1 && lines[0].is_empty() {
                ConflictChoice::Custom("\r".to_string())
            } else {
                ConflictChoice::Custom(lines.join("\n"))
            }
        };

        let mut emit_span = |b_range: std::ops::Range<usize>,
                             l_range: std::ops::Range<usize>,
                             r_range: std::ops::Range<usize>,
                             c_range: std::ops::Range<usize>,
                             segments: &mut Vec<MergeSegment>,
                             current_clean: &mut Vec<String>,
                             conflict_id: &mut usize| {
            let b_slice = &base_lines[b_range.start.min(n_b)..b_range.end.min(n_b)];
            let l_slice = &left_lines[l_range.start.min(n_l)..l_range.end.min(n_l)];
            let r_slice = &right_lines[r_range.start.min(n_r)..r_range.end.min(n_r)];
            let c_slice = &center_lines[c_range.start.min(n_c)..c_range.end.min(n_c)];

            if l_slice == b_slice && r_slice == b_slice && c_slice == b_slice {
                current_clean.extend(b_slice.iter().cloned());
                return;
            }

            if !current_clean.is_empty() {
                segments.push(MergeSegment::Clean(std::mem::take(current_clean)));
            }

            let choice = if l_slice != b_slice && r_slice == b_slice {
                if !has_markers && c_slice != b_slice && c_slice != l_slice {
                    encode_custom_lines(c_slice)
                } else {
                    ConflictChoice::TakeOurs
                }
            } else if r_slice != b_slice && l_slice == b_slice {
                if !has_markers && c_slice != b_slice && c_slice != r_slice {
                    encode_custom_lines(c_slice)
                } else {
                    ConflictChoice::TakeTheirs
                }
            } else if l_slice == r_slice && l_slice != b_slice {
                if !has_markers && c_slice != b_slice && c_slice != l_slice {
                    encode_custom_lines(c_slice)
                } else {
                    ConflictChoice::TakeOurs
                }
            } else if !has_markers && l_slice == b_slice && r_slice == b_slice && c_slice != b_slice
            {
                encode_custom_lines(c_slice)
            } else {
                ConflictChoice::Unresolved
            };

            *conflict_id += 1;
            let (wt_ours, wt_theirs, eff_ours_lbl, eff_theirs_lbl) =
                if matches!(choice, ConflictChoice::Unresolved) && has_markers {
                    let idx = unresolved_wt_idx;
                    unresolved_wt_idx += 1;
                    if let Some(parsed) = parsed_wt_conflicts.get(idx) {
                        (
                            parsed.working_tree_ours_lines.clone(),
                            parsed.working_tree_theirs_lines.clone(),
                            if ours_label.is_empty() {
                                parsed.ours_label.clone()
                            } else {
                                ours_label.to_string()
                            },
                            if theirs_label.is_empty() {
                                parsed.theirs_label.clone()
                            } else {
                                theirs_label.to_string()
                            },
                        )
                    } else {
                        (
                            l_slice.to_vec(),
                            r_slice.to_vec(),
                            ours_label.to_string(),
                            theirs_label.to_string(),
                        )
                    }
                } else {
                    let wt_o = if !has_markers && c_slice != l_slice {
                        c_slice.to_vec()
                    } else {
                        l_slice.to_vec()
                    };
                    (
                        wt_o,
                        r_slice.to_vec(),
                        ours_label.to_string(),
                        theirs_label.to_string(),
                    )
                };
            segments.push(MergeSegment::Conflict(ConflictRegion {
                id: *conflict_id,
                ours_label: eff_ours_lbl,
                theirs_label: eff_theirs_lbl,
                ours_lines: l_slice.to_vec(),
                working_tree_ours_lines: wt_ours,
                base_lines: b_slice.to_vec(),
                theirs_lines: r_slice.to_vec(),
                working_tree_theirs_lines: wt_theirs,
                choice,
                has_markers,
            }));
        };

        for b_idx in 0..n_b {
            if let (Some(l_idx), Some(r_idx), Some(c_idx)) =
                (left_eq[b_idx], right_eq[b_idx], center_eq[b_idx])
                && l_idx >= next_l
                && r_idx >= next_r
                && c_idx >= next_c
            {
                if b_idx > next_b || l_idx > next_l || r_idx > next_r || c_idx > next_c {
                    emit_span(
                        next_b..b_idx,
                        next_l..l_idx,
                        next_r..r_idx,
                        next_c..c_idx,
                        &mut segments,
                        &mut current_clean,
                        &mut conflict_id,
                    );
                }
                current_clean.push(base_lines[b_idx].clone());
                next_b = b_idx + 1;
                next_l = l_idx + 1;
                next_r = r_idx + 1;
                next_c = c_idx + 1;
            }
        }

        if next_b < n_b || next_l < n_l || next_r < n_r || next_c < n_c {
            emit_span(
                next_b..n_b,
                next_l..n_l,
                next_r..n_r,
                next_c..n_c,
                &mut segments,
                &mut current_clean,
                &mut conflict_id,
            );
        }
        if !current_clean.is_empty() {
            segments.push(MergeSegment::Clean(current_clean));
        }

        let ref_text = if !center_text.is_empty() {
            center_text
        } else if !left_text.is_empty() {
            left_text
        } else {
            right_text
        };
        let trailing_newline = !ref_text.is_empty() && ref_text.ends_with('\n');
        let use_crlf = ref_text.contains("\r\n");

        Self {
            file_path: file_path.to_string(),
            ours_header: ours_header.to_string(),
            center_header: center_header.to_string(),
            theirs_header: theirs_header.to_string(),
            segments,
            trailing_newline,
            use_crlf,
        }
    }

    /// Create the exact 3-way conflict document matching the SmartGit `[README.md] - Conflict Solver` reference screenshot!
    pub fn sample_conflict_document() -> Self {
        Self {
            file_path: "README.md".to_string(),
            ours_header: "main (\"ours\", 65f6f459)".to_string(),
            center_header: "Working Tree".to_string(),
            theirs_header: "Merge source (\"theirs\", b74fb955)".to_string(),
            segments: vec![
                MergeSegment::Clean(vec![
                    "# syntevo-tutorial".to_string(),
                    "A repo to demonstrate various features of SmartGit for the documentation.".to_string(),
                    String::new(),
                ]),
                MergeSegment::Conflict(ConflictRegion {
                    id: 1,
                    ours_label: "HEAD".to_string(),
                    theirs_label: "origin/main".to_string(),
                    ours_lines: vec![
                        "This is the paragraph with some Local modifications.".to_string(),
                    ],
                    working_tree_ours_lines: vec![
                        "This is the paragraph with local Working Directory modifications.".to_string(),
                    ],
                    base_lines: vec![
                        "This is the original base paragraph before modification.".to_string(),
                    ],
                    theirs_lines: vec![
                        "This is the paragraph with server side modifications.".to_string(),
                    ],
                    working_tree_theirs_lines: vec![
                        "This is the paragraph with Remote modifications.".to_string(),
                    ],
                    choice: ConflictChoice::Unresolved,
                    has_markers: true,
                }),
                MergeSegment::Clean(vec![
                    String::new(),
                ]),
            ],
            trailing_newline: true,
            use_crlf: false,
        }
    }

    pub fn conflict_region(&self, id: usize) -> Option<&ConflictRegion> {
        self.segments.iter().find_map(|seg| match seg {
            MergeSegment::Conflict(c) if c.id == id => Some(c),
            _ => None,
        })
    }

    pub fn set_conflict_choice(&mut self, conflict_id: usize, choice: ConflictChoice) {
        for seg in &mut self.segments {
            if let MergeSegment::Conflict(c) = seg
                && c.id == conflict_id
            {
                c.choice = choice;
                return;
            }
        }
    }

    fn push_pane_line(
        target: &mut Vec<ConflictPaneLine>,
        text: String,
        conflict_id: Option<usize>,
        style: ConflictLineStyle,
        is_active_line: bool,
    ) {
        let lineno = target.len() + 1;
        target.push(ConflictPaneLine {
            lineno,
            text,
            conflict_id,
            style,
            is_active_line,
        });
    }

    fn push_conflict_center_lines(
        center_lines: &mut Vec<ConflictPaneLine>,
        c: &ConflictRegion,
        active_conflict_id: usize,
        show_base_changes: bool,
    ) {
        if c.is_resolved() {
            let resolved = c.resolved_lines();
            if resolved.is_empty() {
                Self::push_pane_line(
                    center_lines,
                    String::new(),
                    Some(c.id),
                    ConflictLineStyle::Resolved,
                    c.id == active_conflict_id,
                );
                return;
            }
            for (idx, rl) in resolved.into_iter().enumerate() {
                Self::push_pane_line(
                    center_lines,
                    rl,
                    Some(c.id),
                    ConflictLineStyle::Resolved,
                    c.id == active_conflict_id && idx == 0,
                );
            }
            return;
        }
        if c.has_markers {
            Self::push_pane_line(
                center_lines,
                format!("<<<<<<< {}", c.ours_label),
                Some(c.id),
                ConflictLineStyle::ConflictMarker,
                false,
            );
        }
        for (idx, wl) in c.working_tree_ours_lines.iter().enumerate() {
            Self::push_pane_line(
                center_lines,
                wl.clone(),
                Some(c.id),
                ConflictLineStyle::ConflictWorkingMod,
                c.id == active_conflict_id && idx == 0,
            );
        }
        if show_base_changes && !c.base_lines.is_empty() {
            let base_hdr = if c.has_markers {
                "||||||| base"
            } else {
                "||||||| base (HEAD)"
            };
            Self::push_pane_line(
                center_lines,
                base_hdr.to_string(),
                Some(c.id),
                ConflictLineStyle::ConflictMarker,
                false,
            );
            for bl in &c.base_lines {
                Self::push_pane_line(
                    center_lines,
                    bl.clone(),
                    Some(c.id),
                    ConflictLineStyle::ConflictNormal,
                    false,
                );
            }
        }
        if c.has_markers {
            Self::push_pane_line(
                center_lines,
                "=======".to_string(),
                Some(c.id),
                ConflictLineStyle::ConflictMarker,
                false,
            );
            for wl in &c.working_tree_theirs_lines {
                Self::push_pane_line(
                    center_lines,
                    wl.clone(),
                    Some(c.id),
                    ConflictLineStyle::ConflictNormal,
                    false,
                );
            }
            Self::push_pane_line(
                center_lines,
                format!(">>>>>>> {}", c.theirs_label),
                Some(c.id),
                ConflictLineStyle::ConflictMarker,
                false,
            );
        }
    }

    /// Project the document into 3 independent line vectors (`left_lines`, `center_lines`, `right_lines`)
    /// plus `ConflictRibbonSpan` entries that connect each conflict's `[start, end)` range across the 2 gutters!
    pub fn project_panes(
        &self,
        active_conflict_id: usize,
        show_base_changes: bool,
    ) -> ThreeWayPaneProjection {
        let mut left_lines = Vec::new();
        let mut center_lines = Vec::new();
        let mut right_lines = Vec::new();
        let mut ribbons = Vec::new();

        for seg in &self.segments {
            match seg {
                MergeSegment::Clean(lines) => {
                    for line in lines {
                        Self::push_pane_line(
                            &mut left_lines,
                            line.clone(),
                            None,
                            ConflictLineStyle::Clean,
                            false,
                        );
                        Self::push_pane_line(
                            &mut center_lines,
                            line.clone(),
                            None,
                            ConflictLineStyle::Clean,
                            false,
                        );
                        Self::push_pane_line(
                            &mut right_lines,
                            line.clone(),
                            None,
                            ConflictLineStyle::Clean,
                            false,
                        );
                    }
                }
                MergeSegment::Conflict(c) => {
                    let left_start = left_lines.len();
                    let center_start = center_lines.len();
                    let right_start = right_lines.len();
                    let side_style = if c.is_resolved() {
                        ConflictLineStyle::Resolved
                    } else {
                        ConflictLineStyle::ConflictNormal
                    };

                    for l in &c.ours_lines {
                        Self::push_pane_line(
                            &mut left_lines,
                            l.clone(),
                            Some(c.id),
                            side_style,
                            false,
                        );
                    }
                    for r in &c.theirs_lines {
                        Self::push_pane_line(
                            &mut right_lines,
                            r.clone(),
                            Some(c.id),
                            side_style,
                            false,
                        );
                    }
                    Self::push_conflict_center_lines(
                        &mut center_lines,
                        c,
                        active_conflict_id,
                        show_base_changes,
                    );

                    ribbons.push(ConflictRibbonSpan {
                        conflict_id: c.id,
                        is_resolved: c.is_resolved(),
                        left_range: (left_start, left_lines.len()),
                        center_range: (center_start, center_lines.len()),
                        right_range: (right_start, right_lines.len()),
                    });
                }
            }
        }

        let max_code_chars = left_lines
            .iter()
            .chain(center_lines.iter())
            .chain(right_lines.iter())
            .map(|l| l.text.chars().count())
            .max()
            .unwrap_or(0);

        ThreeWayPaneProjection {
            left_lines,
            center_lines,
            right_lines,
            ribbons,
            max_code_chars,
        }
    }

    pub fn total_conflicts(&self) -> usize {
        self.segments
            .iter()
            .filter(|s| matches!(s, MergeSegment::Conflict(_)))
            .count()
    }

    pub fn unresolved_conflicts(&self) -> usize {
        self.segments
            .iter()
            .filter(|s| matches!(s, MergeSegment::Conflict(c) if !c.is_resolved()))
            .count()
    }

    pub fn validate_for_stage(&self) -> std::result::Result<(), ConflictStageValidationError> {
        let mut unresolved_count = 0usize;
        let mut first_conflict_id = None;
        for seg in &self.segments {
            if let MergeSegment::Conflict(c) = seg
                && !c.is_resolved()
            {
                unresolved_count += 1;
                if first_conflict_id.is_none() {
                    first_conflict_id = Some(c.id);
                }
            }
        }
        if unresolved_count > 0 {
            return Err(ConflictStageValidationError::UnresolvedRegions {
                count: unresolved_count,
                first_conflict_id: first_conflict_id.unwrap_or(1),
            });
        }

        let mut line_no = 1usize;
        for seg in &self.segments {
            match seg {
                MergeSegment::Clean(lines) => {
                    line_no += lines.len();
                }
                MergeSegment::Conflict(c) => {
                    let resolved = c.resolved_lines();
                    if matches!(c.choice, ConflictChoice::Custom(_)) {
                        for (offset, line) in resolved.iter().enumerate() {
                            if is_conflict_marker_line(line) {
                                return Err(ConflictStageValidationError::RemainingMarkers {
                                    line_no: line_no + offset,
                                    marker: line.clone(),
                                });
                            }
                        }
                    }
                    line_no += resolved.len();
                }
            }
        }

        Ok(())
    }

    pub fn render_merged_output(&self) -> String {
        let mut lines = Vec::new();
        for seg in &self.segments {
            match seg {
                MergeSegment::Clean(c) => lines.extend(c.iter().cloned()),
                MergeSegment::Conflict(c) => lines.extend(c.resolved_lines()),
            }
        }
        if lines.is_empty() {
            return String::new();
        }
        let nl = if self.use_crlf { "\r\n" } else { "\n" };
        let mut out = lines.join(nl);
        if self.trailing_newline {
            out.push_str(nl);
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictChoicesSnapshot {
    pub choices: Vec<(usize, ConflictChoice)>,
    pub active_conflict_id: usize,
}

impl ConflictChoicesSnapshot {
    pub fn capture(doc: &ThreeWayMergeDocument, active_conflict_id: usize) -> Self {
        let choices = doc
            .segments
            .iter()
            .filter_map(|seg| match seg {
                MergeSegment::Conflict(c) => Some((c.id, c.choice.clone())),
                MergeSegment::Clean(_) => None,
            })
            .collect();
        Self {
            choices,
            active_conflict_id,
        }
    }

    pub fn apply_to(&self, doc: &mut ThreeWayMergeDocument) -> usize {
        for (id, choice) in &self.choices {
            doc.set_conflict_choice(*id, choice.clone());
        }
        self.active_conflict_id
    }
}

#[derive(Debug, Clone)]
pub struct ConflictEditHistory {
    undo_stack: Vec<ConflictChoicesSnapshot>,
    redo_stack: Vec<ConflictChoicesSnapshot>,
    last_typing_time: Option<std::time::Instant>,
    last_typing_conflict_id: Option<usize>,
}

impl Default for ConflictEditHistory {
    fn default() -> Self {
        Self::new()
    }
}

impl ConflictEditHistory {
    pub const MAX_ENTRIES: usize = 200;
    pub const TYPING_COALESCE_MS: u64 = 600;

    pub fn new() -> Self {
        Self {
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            last_typing_time: None,
            last_typing_conflict_id: None,
        }
    }

    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.last_typing_time = None;
        self.last_typing_conflict_id = None;
    }

    fn push_undo_snapshot(&mut self, snap: ConflictChoicesSnapshot) {
        if self
            .undo_stack
            .last()
            .is_some_and(|last| last.choices == snap.choices)
        {
            return;
        }
        if self.undo_stack.len() >= Self::MAX_ENTRIES {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(snap);
    }

    pub fn record_before_mutation(&mut self, doc: &ThreeWayMergeDocument, active_id: usize) {
        let snap = ConflictChoicesSnapshot::capture(doc, active_id);
        self.redo_stack.clear();
        self.last_typing_time = None;
        self.last_typing_conflict_id = None;
        self.push_undo_snapshot(snap);
    }

    pub fn record_typing_coalesced(
        &mut self,
        doc: &ThreeWayMergeDocument,
        active_id: usize,
        now: std::time::Instant,
    ) {
        let window = std::time::Duration::from_millis(Self::TYPING_COALESCE_MS);
        let within_window = self.last_typing_conflict_id == Some(active_id)
            && self
                .last_typing_time
                .is_some_and(|prev| now.saturating_duration_since(prev) <= window);
        self.redo_stack.clear();
        self.last_typing_time = Some(now);
        self.last_typing_conflict_id = Some(active_id);
        if within_window && !self.undo_stack.is_empty() {
            return;
        }
        let snap = ConflictChoicesSnapshot::capture(doc, active_id);
        self.push_undo_snapshot(snap);
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo(&mut self, doc: &mut ThreeWayMergeDocument) -> Option<usize> {
        let target = self.undo_stack.pop()?;
        let current = ConflictChoicesSnapshot::capture(doc, target.active_conflict_id);
        if self.redo_stack.len() >= Self::MAX_ENTRIES {
            self.redo_stack.remove(0);
        }
        self.redo_stack.push(current);
        self.last_typing_time = None;
        self.last_typing_conflict_id = None;
        Some(target.apply_to(doc))
    }

    pub fn redo(&mut self, doc: &mut ThreeWayMergeDocument) -> Option<usize> {
        let target = self.redo_stack.pop()?;
        let current = ConflictChoicesSnapshot::capture(doc, target.active_conflict_id);
        if self.undo_stack.len() >= Self::MAX_ENTRIES {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(current);
        self.last_typing_time = None;
        self.last_typing_conflict_id = None;
        Some(target.apply_to(doc))
    }
}

// =============================================================================
// DeepGit & Annotate Engine (`wndDeepgit` / `wndAnnotate`)
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeepGitConfidence {
    /// `dg.confidence.high` (#80C080)
    High,
    /// `dg.confidence.low` (#C08080)
    Low,
    /// `dg.confidence.none` (#B0B0B0)
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeepGitMatchKind {
    /// `dg.match.creation` (#50797A)
    Creation,
    /// `dg.match.inPlace` (#6B4730)
    InPlaceModify,
    MovedOrRenamed,
}

impl DeepGitMatchKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Creation => "Block Creation",
            Self::InPlaceModify => "In-Place Modification",
            Self::MovedOrRenamed => "Code Movement / Rename",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlameLineEntry {
    pub lineno: usize,
    pub commit_oid: String,
    pub short_oid: String,
    pub author: String,
    pub timestamp: i64,
    pub summary: String,
    pub orig_path: String,
    pub code: String,
    /// 0.0 (oldest in file) ..= 1.0 (newest in file) for SmartGit Annotate heat-map coloring
    pub recency_heat: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BlameReport {
    pub entries: Vec<BlameLineEntry>,
    pub is_truncated: bool,
    pub total_lines: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeepGitOriginStep {
    pub commit_oid: String,
    pub short_oid: String,
    pub author: String,
    pub date_relative: String,
    pub subject: String,
    pub file_path: String,
    pub match_kind: DeepGitMatchKind,
    pub confidence: DeepGitConfidence,
    pub diff_excerpt: String,
}

pub struct DeepGitEngine;

impl DeepGitEngine {
    pub const MAX_BLAME_LINES: usize = 50_000;

    /// Parse raw `git blame --porcelain` output (supports both 40-char SHA-1 and 64-char SHA-256 OIDs).
    pub fn parse_porcelain_blame(raw: &str, fallback_path: &str) -> BlameReport {
        let mut entries = Vec::new();
        let mut total_lines = 0usize;
        let mut is_truncated = false;
        let mut meta_author = std::collections::HashMap::<String, String>::new();
        let mut meta_time = std::collections::HashMap::<String, i64>::new();
        let mut meta_summary = std::collections::HashMap::<String, String>::new();
        let mut meta_filename = std::collections::HashMap::<String, String>::new();

        let mut current_oid = String::new();
        let mut current_lineno = 0usize;

        for line in raw.lines() {
            if let Some(code) = line.strip_prefix('\t') {
                total_lines += 1;
                if entries.len() >= Self::MAX_BLAME_LINES {
                    is_truncated = true;
                    continue;
                }
                let short_oid = current_oid.chars().take(8).collect();
                let author = meta_author
                    .get(&current_oid)
                    .cloned()
                    .unwrap_or_else(|| "Unknown".to_string());
                let timestamp = meta_time.get(&current_oid).copied().unwrap_or(0);
                let summary = meta_summary.get(&current_oid).cloned().unwrap_or_default();
                let orig_path = meta_filename
                    .get(&current_oid)
                    .cloned()
                    .unwrap_or_else(|| fallback_path.to_string());
                entries.push(BlameLineEntry {
                    lineno: current_lineno,
                    commit_oid: current_oid.clone(),
                    short_oid,
                    author,
                    timestamp,
                    summary,
                    orig_path,
                    code: code.to_string(),
                    recency_heat: 0.5,
                });
            } else {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() >= 3
                    && (parts[0].len() == 40 || parts[0].len() == 64)
                    && parts[0].bytes().all(|b| b.is_ascii_hexdigit())
                {
                    current_oid = parts[0].to_string();
                    current_lineno = parts[2].parse().unwrap_or(entries.len() + 1);
                } else if let Some(rest) = line.strip_prefix("author ") {
                    meta_author.insert(current_oid.clone(), rest.to_string());
                } else if let Some(rest) = line.strip_prefix("author-time ") {
                    meta_time.insert(current_oid.clone(), rest.parse().unwrap_or(0));
                } else if let Some(rest) = line.strip_prefix("summary ") {
                    meta_summary.insert(current_oid.clone(), rest.to_string());
                } else if let Some(rest) = line.strip_prefix("filename ") {
                    meta_filename.insert(current_oid.clone(), rest.to_string());
                }
            }
        }

        // Normalize recency heat-map scores (0.0..=1.0)
        if let (Some(min_t), Some(max_t)) = (
            entries.iter().map(|e| e.timestamp).min(),
            entries.iter().map(|e| e.timestamp).max(),
        ) {
            let span = (max_t - min_t).max(1) as f32;
            for entry in &mut entries {
                entry.recency_heat = ((entry.timestamp - min_t) as f32 / span).clamp(0.0, 1.0);
            }
        }

        BlameReport {
            entries,
            is_truncated,
            total_lines,
        }
    }

    /// Run `git -c core.quotePath=false blame --porcelain -M -C` and return a structured `BlameReport`.
    /// Gracefully falls back to working-tree lines if the file is untracked or not yet committed.
    pub fn blame_file_report(engine: &mut GitEngine, repo: &Path, path: &str) -> Result<BlameReport> {
        let wt_path = cg_git::resolve_repo_subpath(repo, path)?;
        let git_rel = cg_git::normalize_repo_rel_posix(path)?;
        let raw = match engine.run_git(
            repo,
            &[
                "--literal-pathspecs",
                "-c",
                "core.quotePath=false",
                "blame",
                "--porcelain",
                "-M",
                "-C",
                "--",
                &git_rel,
            ],
        ) {
            Ok(out) => out,
            Err(git_err) => {
                if !wt_path.is_file() {
                    return Err(git_err);
                }
                let text = std::fs::read_to_string(&wt_path).map_err(|io_err| {
                    anyhow::anyhow!(
                        "Failed to blame '{}' ({git_err}) and failed to read working-tree file: {io_err}",
                        git_rel
                    )
                })?;
                let all_lines: Vec<&str> = text.lines().collect();
                let total_lines = all_lines.len();
                let is_truncated = total_lines > Self::MAX_BLAME_LINES;
                let entries = all_lines
                    .into_iter()
                    .take(Self::MAX_BLAME_LINES)
                    .enumerate()
                    .map(|(i, line)| BlameLineEntry {
                        lineno: i + 1,
                        commit_oid: "0000000000000000000000000000000000000000".to_string(),
                        short_oid: "worktree".to_string(),
                        author: "Working Tree".to_string(),
                        timestamp: 0,
                        summary: "Uncommitted local changes".to_string(),
                        orig_path: git_rel.clone(),
                        code: line.to_string(),
                        recency_heat: 1.0,
                    })
                    .collect();
                return Ok(BlameReport {
                    entries,
                    is_truncated,
                    total_lines,
                });
            }
        };

        Ok(Self::parse_porcelain_blame(&raw, &git_rel))
    }

    /// Run `git blame --porcelain -M -C` and parse into `BlameLineEntry` rows with heat-map scores.
    pub fn blame_file(engine: &mut GitEngine, repo: &Path, path: &str) -> Result<Vec<BlameLineEntry>> {
        Self::blame_file_report(engine, repo, path).map(|r| r.entries)
    }

    /// DeepGit Code Archaeology (`wndDeepgit`): trace the history and origin of lines `start_line..=end_line`
    /// in `path` across movements, refactorings, and renames using `git log -n 20 -L start,end:path -M -C`.
    /// Automatically clamps `start_line..=end_line` to the actual line count of `HEAD:path` so `git log -L`
    /// never fails with `fatal: file ... has only N lines`.
    pub fn trace_code_origin(
        engine: &mut GitEngine,
        repo: &Path,
        path: &str,
        start_line: usize,
        end_line: usize,
    ) -> Result<Vec<DeepGitOriginStep>> {
        let wt_path = cg_git::resolve_repo_subpath(repo, path)?;
        let git_rel = cg_git::normalize_repo_rel_posix(path)?;
        let head_blob = match engine.run_git(
            repo,
            &["-c", "core.quotePath=false", "show", &format!("HEAD:{git_rel}")],
        ) {
            Ok(blob) => blob,
            Err(git_err) => {
                if !wt_path.is_file() {
                    return Err(git_err);
                }
                let wt_text = std::fs::read_to_string(&wt_path).map_err(|io_err| {
                    anyhow::anyhow!(
                        "Failed to trace origin for '{}' ({git_err}) and failed to read working-tree file: {io_err}",
                        git_rel
                    )
                })?;
                let s = start_line.max(1);
                let e = end_line.max(s);
                let excerpt = wt_text
                    .lines()
                    .skip(s.saturating_sub(1))
                    .take((e - s + 1).min(18))
                    .map(|l| format!("+{l}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                return Ok(vec![DeepGitOriginStep {
                    commit_oid: "HEAD".to_string(),
                    short_oid: "worktree".to_string(),
                    author: "Working Tree".to_string(),
                    date_relative: "now".to_string(),
                    subject: "New or uncommitted file (not yet in HEAD)".to_string(),
                    file_path: git_rel,
                    match_kind: DeepGitMatchKind::Creation,
                    confidence: DeepGitConfidence::High,
                    diff_excerpt: excerpt,
                }]);
            }
        };
        let head_line_count = head_blob.lines().count();
        if head_line_count == 0 {
            if wt_path.is_file() {
                let wt_text = std::fs::read_to_string(&wt_path).map_err(|io_err| {
                    anyhow::anyhow!("Failed to read working-tree file '{}': {io_err}", git_rel)
                })?;
                if !wt_text.is_empty() {
                    let s = start_line.max(1);
                    let e = end_line.max(s);
                    let excerpt = wt_text
                        .lines()
                        .skip(s.saturating_sub(1))
                        .take((e - s + 1).min(18))
                        .map(|l| format!("+{l}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    return Ok(vec![DeepGitOriginStep {
                        commit_oid: "HEAD".to_string(),
                        short_oid: "worktree".to_string(),
                        author: "Working Tree".to_string(),
                        date_relative: "now".to_string(),
                        subject: "Uncommitted local lines (HEAD file is empty)".to_string(),
                        file_path: git_rel,
                        match_kind: DeepGitMatchKind::Creation,
                        confidence: DeepGitConfidence::High,
                        diff_excerpt: excerpt,
                    }]);
                }
            }
            return Ok(Vec::new());
        }

        let s = start_line.clamp(1, head_line_count);
        let e = end_line.max(s).min(head_line_count);
        let range_spec = format!("{s},{e}:{git_rel}");
        let raw = engine.run_git(
            repo,
            &[
                "-c",
                "core.quotePath=false",
                "log",
                "-n",
                "20",
                "-M",
                "-C",
                "--format=%x1e%H%x1f%h%x1f%an%x1f%ar%x1f%s",
                "-L",
                &range_spec,
            ],
        )?;

        let mut steps = Vec::new();
        for chunk in raw.split('\x1e').skip(1) {
            let mut lines = chunk.lines();
            let header = lines.next().unwrap_or("");
            let cols: Vec<&str> = header.split('\x1f').collect();
            if cols.len() < 5 {
                continue;
            }
            let diff_body: Vec<&str> = lines.collect();
            let mut detected_path = git_rel.clone();
            let mut in_diff_header = true;
            for dl in &diff_body {
                if dl.starts_with("diff --git ") {
                    in_diff_header = true;
                } else if dl.starts_with("@@") {
                    in_diff_header = false;
                } else if in_diff_header
                    && let Some(p) = dl.strip_prefix("+++ b/")
                {
                    let trimmed = p.trim();
                    if !trimmed.is_empty() {
                        detected_path = trimmed.to_string();
                    }
                }
            }
            let excerpt = diff_body
                .iter()
                .filter(|l| {
                    l.starts_with("@@")
                        || l.starts_with('+')
                        || l.starts_with('-')
                        || l.starts_with(' ')
                })
                .take(18)
                .copied()
                .collect::<Vec<_>>()
                .join("\n");

            let has_deletions = diff_body
                .iter()
                .any(|l| l.starts_with('-') && !l.starts_with("---"));

            let match_kind = if detected_path != git_rel {
                DeepGitMatchKind::MovedOrRenamed
            } else if !has_deletions {
                DeepGitMatchKind::Creation
            } else {
                DeepGitMatchKind::InPlaceModify
            };

            let confidence = match match_kind {
                DeepGitMatchKind::Creation | DeepGitMatchKind::InPlaceModify => {
                    DeepGitConfidence::High
                }
                DeepGitMatchKind::MovedOrRenamed => DeepGitConfidence::Low,
            };

            steps.push(DeepGitOriginStep {
                commit_oid: cols[0].to_string(),
                short_oid: cols[1].to_string(),
                author: cols[2].to_string(),
                date_relative: cols[3].to_string(),
                subject: cols[4].to_string(),
                file_path: detected_path,
                match_kind,
                confidence,
                diff_excerpt: excerpt,
            });
        }

        Ok(steps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn init_repo(dir: &Path) -> GitEngine {
        let mut engine = GitEngine::new();
        engine.run_git(dir, &["init", "-b", "main"]).expect("init");
        engine
            .run_git(dir, &["config", "user.name", "Test"])
            .expect("user.name");
        engine
            .run_git(dir, &["config", "user.email", "test@example.com"])
            .expect("user.email");
        engine
    }

    #[test]
    fn test_diff_and_single_line_patch_generation() {
        let old_text = "line 1\nline 2\nline 3\n";
        let new_text = "line 1\nline 2 modified\nline 3\nline 4 added\n";
        let doc = FileDiffDocument::compute("src/main.rs", old_text, new_text, 3);
        assert_eq!(doc.additions, 2);
        assert_eq!(doc.deletions, 1);
        assert_eq!(doc.hunks.len(), 1);
        let hunk_patch = doc.build_hunk_patch(0).expect("hunk patch");
        assert!(hunk_patch.contains("--- a/src/main.rs"));
        assert!(hunk_patch.contains("-line 2"));
        assert!(hunk_patch.contains("+line 2 modified"));
    }

    #[test]
    fn test_hunk_and_single_line_patches_with_real_git_apply_forward_and_reverse() {
        // 1. Multi-hunk / duplicate lines: unstage `-b` (`reverse = true`) on `x\na\nc\n` -> exact `x\na\nb\nc\n`
        {
            let dir = tempfile::TempDir::new().expect("tempdir");
            let repo = dir.path();
            let mut engine = init_repo(repo);
            std::fs::write(repo.join("dup.txt"), "a\nb\nc\n").expect("write old");
            engine.run_git(repo, &["add", "dup.txt"]).expect("add");
            engine.commit(repo, "init", false, false, false).expect("commit");

            std::fs::write(repo.join("dup.txt"), "x\na\nc\n").expect("write new");
            engine.run_git(repo, &["add", "dup.txt"]).expect("stage new");

            let (old_fc, new_fc) = engine
                .read_file_pair(repo, "dup.txt", true)
                .expect("read staged pair");
            let doc = FileDiffDocument::compute_from_contents(
                "dup.txt",
                &old_fc,
                &new_fc,
                3,
                IgnoreWhitespace::None,
            );
            let del_idx = doc.hunks[0]
                .lines
                .iter()
                .position(|l| l.kind == DiffLineKind::Deletion && l.text == "b")
                .expect("find -b");
            let rev_patch = doc
                .build_single_line_patch_with_direction(0, del_idx, true)
                .expect("reverse patch for -b");
            engine
                .apply_patch_to_index(repo, &rev_patch, true)
                .expect("apply reverse patch to index");
            let staged_after = engine
                .run_git(repo, &["show", ":dup.txt"])
                .expect("show staged");
            assert_eq!(staged_after, "x\na\nb\nc\n");
        }

        // 2. Adjacent deletion+addition block: forward stage +a2 / -d2 and reverse unstage +a2 / -d2
        {
            let dir = tempfile::TempDir::new().expect("tempdir");
            let repo = dir.path();
            let mut engine = init_repo(repo);
            std::fs::write(repo.join("blk.txt"), "k\nd1\nd2\nd3\nm\n").expect("write old");
            engine.run_git(repo, &["add", "blk.txt"]).expect("add");
            engine.commit(repo, "init", false, false, false).expect("commit");

            std::fs::write(repo.join("blk.txt"), "k\na1\na2\na3\nm\n").expect("write new");
            let (old_fc, new_fc) = engine
                .read_file_pair(repo, "blk.txt", false)
                .expect("read wt pair");
            let doc = FileDiffDocument::compute_from_contents(
                "blk.txt",
                &old_fc,
                &new_fc,
                3,
                IgnoreWhitespace::None,
            );

            // Forward stage +a2
            let add_a2_idx = doc.hunks[0]
                .lines
                .iter()
                .position(|l| l.kind == DiffLineKind::Addition && l.text == "a2")
                .expect("find +a2");
            let fwd_a2 = doc
                .build_single_line_patch_with_direction(0, add_a2_idx, false)
                .expect("fwd +a2");
            engine
                .apply_patch_to_index(repo, &fwd_a2, false)
                .expect("apply fwd +a2");
            assert_eq!(
                engine.run_git(repo, &["show", ":blk.txt"]).unwrap(),
                "k\nd1\nd2\nd3\na2\nm\n"
            );

            // Forward stage -d2 on fresh diff (or direct on old)
            engine.run_git(repo, &["reset", "--", "blk.txt"]).expect("reset");
            let del_d2_idx = doc.hunks[0]
                .lines
                .iter()
                .position(|l| l.kind == DiffLineKind::Deletion && l.text == "d2")
                .expect("find -d2");
            let fwd_d2 = doc
                .build_single_line_patch_with_direction(0, del_d2_idx, false)
                .expect("fwd -d2");
            engine
                .apply_patch_to_index(repo, &fwd_d2, false)
                .expect("apply fwd -d2");
            assert_eq!(
                engine.run_git(repo, &["show", ":blk.txt"]).unwrap(),
                "k\nd1\nd3\nm\n"
            );

            // Reverse unstage +a2 and -d2 from fully staged state
            engine.run_git(repo, &["add", "blk.txt"]).expect("stage full new");
            let rev_a2 = doc
                .build_single_line_patch_with_direction(0, add_a2_idx, true)
                .expect("rev +a2");
            engine
                .apply_patch_to_index(repo, &rev_a2, true)
                .expect("apply rev +a2");
            assert_eq!(
                engine.run_git(repo, &["show", ":blk.txt"]).unwrap(),
                "k\na1\na3\nm\n"
            );

            engine.run_git(repo, &["add", "blk.txt"]).expect("re-stage full new");
            let rev_d2 = doc
                .build_single_line_patch_with_direction(0, del_d2_idx, true)
                .expect("rev -d2");
            engine
                .apply_patch_to_index(repo, &rev_d2, true)
                .expect("apply rev -d2");
            assert_eq!(
                engine.run_git(repo, &["show", ":blk.txt"]).unwrap(),
                "k\nd2\na1\na2\na3\nm\n"
            );
        }

        // 3. New file, deleted file, and existing 0-byte tracked file forward & reverse
        {
            let dir = tempfile::TempDir::new().expect("tempdir");
            let repo = dir.path();
            let mut engine = init_repo(repo);
            std::fs::write(repo.join("empty.txt"), "").expect("write 0-byte");
            std::fs::write(repo.join("todelete.txt"), "bye\n").expect("write todelete");
            engine.run_git(repo, &["add", "-A"]).expect("add");
            engine.commit(repo, "init", false, false, false).expect("commit");

            // Existing 0-byte file edited
            std::fs::write(repo.join("empty.txt"), "first line\n").expect("fill empty.txt");
            let (old_e, new_e) = engine.read_file_pair(repo, "empty.txt", false).unwrap();
            let doc_e = FileDiffDocument::compute_from_contents(
                "empty.txt",
                &old_e,
                &new_e,
                3,
                IgnoreWhitespace::None,
            );
            assert!(!doc_e.is_new_file);
            let patch_e = doc_e.build_hunk_patch(0).expect("patch empty");
            engine
                .apply_patch_to_index(repo, &patch_e, false)
                .expect("apply forward on existing 0-byte tracked file");
            assert_eq!(engine.run_git(repo, &["show", ":empty.txt"]).unwrap(), "first line\n");
            engine
                .apply_patch_to_index(repo, &patch_e, true)
                .expect("apply reverse on existing 0-byte tracked file");
            assert_eq!(engine.run_git(repo, &["show", ":empty.txt"]).unwrap(), "");

            // New file
            std::fs::write(repo.join("brand_new.txt"), "one\ntwo\n").expect("write new");
            let (old_n, new_n) = engine.read_file_pair(repo, "brand_new.txt", false).unwrap();
            let doc_n = FileDiffDocument::compute_from_contents(
                "brand_new.txt",
                &old_n,
                &new_n,
                3,
                IgnoreWhitespace::None,
            );
            assert!(doc_n.is_new_file);
            let patch_n = doc_n.build_hunk_patch(0).expect("patch new");
            assert!(patch_n.contains("--- /dev/null"));
            engine
                .apply_patch_to_index(repo, &patch_n, false)
                .expect("apply forward new file");
            assert_eq!(
                engine.run_git(repo, &["show", ":brand_new.txt"]).unwrap(),
                "one\ntwo\n"
            );
            engine
                .apply_patch_to_index(repo, &patch_n, true)
                .expect("apply reverse new file");
            assert!(engine.run_git(repo, &["show", ":brand_new.txt"]).is_err());

            // Deleted file
            std::fs::remove_file(repo.join("todelete.txt")).expect("rm todelete");
            let (old_d, new_d) = engine.read_file_pair(repo, "todelete.txt", false).unwrap();
            let doc_d = FileDiffDocument::compute_from_contents(
                "todelete.txt",
                &old_d,
                &new_d,
                3,
                IgnoreWhitespace::None,
            );
            assert!(doc_d.is_deleted_file);
            let patch_d = doc_d.build_hunk_patch(0).expect("patch del");
            assert!(patch_d.contains("+++ /dev/null"));
            engine
                .apply_patch_to_index(repo, &patch_d, false)
                .expect("apply forward deleted file");
            assert!(engine.run_git(repo, &["show", ":todelete.txt"]).is_err());
            engine
                .apply_patch_to_index(repo, &patch_d, true)
                .expect("apply reverse deleted file");
            assert_eq!(engine.run_git(repo, &["show", ":todelete.txt"]).unwrap(), "bye\n");
        }

        // 4. CRLF preservation forward & reverse
        {
            let dir = tempfile::TempDir::new().expect("tempdir");
            let repo = dir.path();
            let mut engine = init_repo(repo);
            std::fs::write(repo.join("win.txt"), b"l1\r\nl2\r\nl3\r\n").expect("write crlf");
            engine.run_git(repo, &["add", "win.txt"]).expect("add");
            engine.commit(repo, "init", false, false, false).expect("commit");

            std::fs::write(repo.join("win.txt"), b"l1\r\nl2_mod\r\nl3\r\n").expect("mod crlf");
            let (old_w, new_w) = engine.read_file_pair(repo, "win.txt", false).unwrap();
            let doc_w = FileDiffDocument::compute_from_contents(
                "win.txt",
                &old_w,
                &new_w,
                3,
                IgnoreWhitespace::None,
            );
            let patch_w = doc_w.build_hunk_patch(0).expect("patch crlf");
            engine
                .apply_patch_to_index(repo, &patch_w, false)
                .expect("apply crlf fwd");
            assert_eq!(
                engine.run_git_bytes(repo, &["show", ":win.txt"]).unwrap(),
                b"l1\r\nl2_mod\r\nl3\r\n"
            );
            engine
                .apply_patch_to_index(repo, &patch_w, true)
                .expect("apply crlf rev");
            assert_eq!(
                engine.run_git_bytes(repo, &["show", ":win.txt"]).unwrap(),
                b"l1\r\nl2\r\nl3\r\n"
            );
        }

        // 5. Missing EOF newline forward & reverse (both expanding and replacing last line)
        {
            let dir = tempfile::TempDir::new().expect("tempdir");
            let repo = dir.path();
            let mut engine = init_repo(repo);
            std::fs::write(repo.join("noeol.txt"), b"a\nb").expect("write noeol");
            engine.run_git(repo, &["add", "noeol.txt"]).expect("add");
            engine.commit(repo, "init", false, false, false).expect("commit");

            std::fs::write(repo.join("noeol.txt"), b"a\nb\nc\n").expect("write with eol");
            let (old_1, new_1) = engine.read_file_pair(repo, "noeol.txt", false).unwrap();
            let doc_1 = FileDiffDocument::compute_from_contents(
                "noeol.txt",
                &old_1,
                &new_1,
                3,
                IgnoreWhitespace::None,
            );
            let patch_1 = doc_1.build_hunk_patch(0).expect("patch noeol 1");
            engine
                .apply_patch_to_index(repo, &patch_1, false)
                .expect("apply noeol 1 fwd");
            assert_eq!(
                engine.run_git_bytes(repo, &["show", ":noeol.txt"]).unwrap(),
                b"a\nb\nc\n"
            );
            engine
                .apply_patch_to_index(repo, &patch_1, true)
                .expect("apply noeol 1 rev");
            assert_eq!(
                engine.run_git_bytes(repo, &["show", ":noeol.txt"]).unwrap(),
                b"a\nb"
            );

            // Also test single-line addition after no-EOF-newline file + worktree discard
            let add_c_idx = doc_1.hunks[0]
                .lines
                .iter()
                .position(|l| l.kind == DiffLineKind::Addition && l.text == "c")
                .expect("find +c");
            let single_add_c = doc_1
                .build_single_line_patch_with_direction(0, add_c_idx, false)
                .expect("single +c");
            engine
                .apply_patch_to_index(repo, &single_add_c, false)
                .expect("apply single +c after noeol");
            assert_eq!(
                engine.run_git_bytes(repo, &["show", ":noeol.txt"]).unwrap(),
                b"a\nb\nc\n"
            );

            // Worktree discard via `git apply --reverse`
            let rev_wt = doc_1.build_hunk_patch_with_direction(0, true).expect("hunk rev");
            engine
                .discard_patch_in_worktree(repo, &rev_wt)
                .expect("discard in worktree");
            assert_eq!(std::fs::read(repo.join("noeol.txt")).unwrap(), b"a\nb");
        }
    }

    #[test]
    fn test_ignore_whitespace_diff() {
        let old = "fn main() {\n    let x = 1;\n}\n";
        let new = "fn main() {\n        let x   =   1;\n}\n";
        let doc_ws = FileDiffDocument::compute_texts_with_options(
            "src/lib.rs",
            old,
            new,
            3,
            IgnoreWhitespace::All,
            false,
            false,
        );
        assert_eq!(doc_ws.hunks.len(), 0);
        assert_eq!(doc_ws.old_lines_full[1], "    let x = 1;");
        assert_eq!(doc_ws.new_lines_full[1], "        let x   =   1;");
    }

    #[test]
    fn test_three_way_diff3_auto_merge_and_trailing_newline() {
        let base = "1\n2\n3\n4\n5";
        let left = "1_ours\n2\n3\n4\n5";
        let right = "1\n2\n3\n4\n5_theirs";
        let doc = ThreeWayMergeDocument::from_three_versions(
            "nums.txt",
            "ours",
            "center",
            "theirs",
            "HEAD",
            "feature",
            base,
            left,
            base,
            right,
            false,
        );
        assert_eq!(doc.unresolved_conflicts(), 0);
        assert_eq!(doc.render_merged_output(), "1_ours\n2\n3\n4\n5_theirs");

        // True conflicting span preserves exact base_lines
        let conflict_doc = ThreeWayMergeDocument::from_three_versions(
            "nums.txt",
            "ours",
            "center",
            "theirs",
            "HEAD",
            "feature",
            "top\norig_a\norig_b\nbottom\n",
            "top\nours_a\nbottom\n",
            "top\nours_a\nbottom\n",
            "top\ntheirs_a\nbottom\n",
            false,
        );
        assert_eq!(conflict_doc.unresolved_conflicts(), 1);
        let c = conflict_doc
            .segments
            .iter()
            .find_map(|s| match s {
                MergeSegment::Conflict(c) => Some(c),
                _ => None,
            })
            .expect("conflict segment");
        assert_eq!(c.base_lines, vec!["orig_a", "orig_b"]);
        assert_eq!(c.ours_lines, vec!["ours_a"]);
        assert_eq!(c.theirs_lines, vec!["theirs_a"]);
    }

    #[test]
    fn test_parse_conflicted_text_unclosed_and_markdown_hr() {
        // Markdown horizontal rule `===============` inside conflict must NOT split conflict
        let md = "before\n<<<<<<< HEAD\nours line\n===============\nstill ours\n=======\ntheirs line\n>>>>>>> branch\nafter\n";
        let doc = ThreeWayMergeDocument::parse_conflicted_text("README.md", md);
        assert_eq!(doc.total_conflicts(), 1);
        let c = doc
            .segments
            .iter()
            .find_map(|s| match s {
                MergeSegment::Conflict(c) => Some(c),
                _ => None,
            })
            .expect("conflict");
        assert_eq!(c.ours_lines, vec!["ours line", "===============", "still ours"]);
        assert_eq!(c.theirs_lines, vec!["theirs line"]);

        // Unclosed conflict at EOF preserves all lines without dropping data
        let unclosed = "top\n<<<<<<< HEAD\nours_u\n=======\ntheirs_u";
        let doc_u = ThreeWayMergeDocument::parse_conflicted_text("u.txt", unclosed);
        assert_eq!(doc_u.total_conflicts(), 1);
        let out = doc_u.render_merged_output();
        assert!(out.contains("ours_u"));
        assert!(out.contains("theirs_u"));
        assert!(!out.ends_with('\n'));
    }

    #[test]
    fn test_conflict_solver_parsing_and_resolution() {
        let mut doc = ThreeWayMergeDocument::sample_conflict_document();
        assert_eq!(doc.total_conflicts(), 1);
        assert_eq!(doc.unresolved_conflicts(), 1);

        let proj = doc.project_panes(1, false);
        assert_eq!(proj.left_lines.len(), 5);
        assert_eq!(proj.center_lines.len(), 9);
        assert_eq!(proj.right_lines.len(), 5);
        assert_eq!(proj.ribbons.len(), 1);
        assert_eq!(proj.ribbons[0].left_range, (3, 4));
        assert_eq!(proj.ribbons[0].center_range, (3, 8));
        assert_eq!(proj.ribbons[0].right_range, (3, 4));

        doc.set_conflict_choice(1, ConflictChoice::TakeOurs);
        assert_eq!(doc.unresolved_conflicts(), 0);
        let merged = doc.render_merged_output();
        assert!(!merged.contains("<<<<<<<"));
        assert!(merged.contains("This is the paragraph with some Local modifications."));
    }

    #[test]
    fn test_deepgit_sha256_and_marker_collision_safe() {
        // 1. Verify 64-char SHA-256 porcelain blame parsing
        let sha256 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let porcelain = format!(
            "{sha256} 1 1 1\nauthor Alice\nauthor-time 1700000000\nsummary sha256 commit\nfilename main.rs\n\tfn main() {{}}\n"
        );
        let report = DeepGitEngine::parse_porcelain_blame(&porcelain, "main.rs");
        assert!(!report.is_truncated);
        assert_eq!(report.total_lines, 1);
        assert_eq!(report.entries.len(), 1);
        assert_eq!(report.entries[0].commit_oid, sha256);
        assert_eq!(report.entries[0].author, "Alice");

        // Also test against a real SHA-256 git repo if supported by local git
        let dir = tempfile::TempDir::new().expect("tempdir");
        let sha256_repo = dir.path().join("sha256_repo");
        std::fs::create_dir_all(&sha256_repo).expect("mkdir");
        let mut eng256 = GitEngine::new();
        if eng256
            .run_git(&sha256_repo, &["init", "--object-format=sha256", "-b", "main"])
            .is_ok()
        {
            eng256
                .run_git(&sha256_repo, &["config", "user.name", "Sha256"])
                .unwrap();
            eng256
                .run_git(&sha256_repo, &["config", "user.email", "s@example.com"])
                .unwrap();
            std::fs::write(sha256_repo.join("f.rs"), "let a = 1;\n").unwrap();
            eng256.run_git(&sha256_repo, &["add", "f.rs"]).unwrap();
            eng256
                .commit(&sha256_repo, "sha256 init", false, false, false)
                .unwrap();
            let rep = DeepGitEngine::blame_file_report(&mut eng256, &sha256_repo, "f.rs").unwrap();
            assert_eq!(rep.entries.len(), 1);
            assert_eq!(rep.entries[0].commit_oid.len(), 64);
        }

        // 2. Verify trace_code_origin works cleanly on file containing literal `"__CG_COMMIT__"`
        let repo = dir.path().join("repo_marker");
        std::fs::create_dir_all(&repo).expect("mkdir");
        let mut engine = init_repo(&repo);
        std::fs::write(
            repo.join("marker.rs"),
            "let m = \"__CG_COMMIT__\";\nlet k = 42;\n",
        )
        .expect("write marker.rs");
        engine.run_git(&repo, &["add", "marker.rs"]).expect("add");
        engine
            .commit(&repo, "commit with marker string", false, false, false)
            .expect("commit");

        let steps = DeepGitEngine::trace_code_origin(&mut engine, &repo, "marker.rs", 1, 2)
            .expect("trace_code_origin");
        assert_eq!(steps.len(), 1);
        assert!(steps[0].diff_excerpt.contains("__CG_COMMIT__"));
        assert!(!steps[0].subject.contains("non ancora"));
    }

    #[test]
    fn test_deepgit_rejects_path_traversal() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path().join("repo");
        let outside = dir.path().join("outside_secret.txt");
        std::fs::create_dir_all(&repo).expect("mkdir repo");
        std::fs::write(&outside, "TOP_SECRET").expect("write outside");

        let mut engine = init_repo(&repo);
        std::fs::write(repo.join("a.txt"), "hello\n").expect("write a.txt");
        engine.run_git(&repo, &["add", "a.txt"]).expect("add");
        engine.run_git(&repo, &["commit", "-m", "init"]).expect("commit");

        assert!(DeepGitEngine::blame_file(&mut engine, &repo, "../outside_secret.txt").is_err());
        assert!(DeepGitEngine::blame_file(&mut engine, &repo, ".git/config").is_err());
        assert!(
            DeepGitEngine::trace_code_origin(&mut engine, &repo, "../outside_secret.txt", 1, 5)
                .is_err()
        );
        assert!(
            DeepGitEngine::trace_code_origin(&mut engine, &repo, ".git/config", 1, 5).is_err()
        );
    }

    #[test]
    fn test_deepgit_nonexistent_file_errors_and_untracked_file_succeeds() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(repo.join("sub")).expect("mkdir");
        let mut engine = init_repo(&repo);

        std::fs::write(repo.join("real.rs"), "fn real() {}\n").expect("write real");
        std::fs::write(repo.join("sub/inner.rs"), "fn inner() {}\n").expect("write inner");
        std::fs::write(repo.join("empty.rs"), "").expect("write empty");
        engine.run_git(&repo, &["add", "-A"]).expect("add");
        engine
            .commit(&repo, "init", false, false, false)
            .expect("commit");

        // 1. Nonexistent file must error on both blame and trace_code_origin
        assert!(DeepGitEngine::blame_file_report(&mut engine, &repo, "does_not_exist.rs").is_err());
        assert!(DeepGitEngine::blame_file(&mut engine, &repo, "does_not_exist.rs").is_err());
        assert!(
            DeepGitEngine::trace_code_origin(&mut engine, &repo, "does_not_exist.rs", 1, 5)
                .is_err()
        );

        // 2. Directory path must also error (not fabricate empty report)
        assert!(DeepGitEngine::blame_file_report(&mut engine, &repo, "sub").is_err());
        assert!(DeepGitEngine::trace_code_origin(&mut engine, &repo, "sub", 1, 5).is_err());

        // 3. Untracked existing file on disk must still return clean worktree preview
        std::fs::write(repo.join("untracked.rs"), "fn hello() {}\n").expect("write untracked");
        let rep_u = DeepGitEngine::blame_file_report(&mut engine, &repo, "untracked.rs")
            .expect("untracked blame ok");
        assert_eq!(rep_u.entries.len(), 1);
        assert_eq!(rep_u.entries[0].short_oid, "worktree");
        assert_eq!(rep_u.entries[0].code, "fn hello() {}");

        let steps_u = DeepGitEngine::trace_code_origin(&mut engine, &repo, "untracked.rs", 1, 5)
            .expect("untracked origin ok");
        assert_eq!(steps_u.len(), 1);
        assert_eq!(steps_u[0].short_oid, "worktree");
        assert_eq!(steps_u[0].subject, "New or uncommitted file (not yet in HEAD)");

        // 4. Committed 0-byte file must not crash git log -L or claim "not yet in HEAD"
        let rep_e =
            DeepGitEngine::blame_file_report(&mut engine, &repo, "empty.rs").expect("empty blame");
        assert_eq!(rep_e.total_lines, 0);
        let steps_e = DeepGitEngine::trace_code_origin(&mut engine, &repo, "empty.rs", 1, 5)
            .expect("empty origin");
        assert!(steps_e.is_empty());

        // 5. Escaping and broken symlinks must be rejected
        #[cfg(unix)]
        {
            let outside = dir.path().join("outside.txt");
            std::fs::write(&outside, "secret\n").expect("write outside");
            std::os::unix::fs::symlink(&outside, repo.join("escape_link.txt")).expect("symlink");
            std::os::unix::fs::symlink(
                dir.path().join("missing_outside.txt"),
                repo.join("broken_link.txt"),
            )
            .expect("broken symlink");
            assert!(
                DeepGitEngine::blame_file_report(&mut engine, &repo, "escape_link.txt").is_err()
            );
            assert!(
                DeepGitEngine::trace_code_origin(&mut engine, &repo, "escape_link.txt", 1, 3)
                    .is_err()
            );
            assert!(
                DeepGitEngine::blame_file_report(&mut engine, &repo, "broken_link.txt").is_err()
            );
            assert!(
                DeepGitEngine::trace_code_origin(&mut engine, &repo, "broken_link.txt", 1, 3)
                    .is_err()
            );
        }
    }

    #[test]
    fn test_deepgit_trace_origin_ignores_plus_plus_b_inside_hunk() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_repo(repo);

        std::fs::write(
            repo.join("notes.rs"),
            "let marker = \"++ b/spoofed_path.rs\";\nlet ok = 1;\n",
        )
        .expect("write notes.rs");
        engine.run_git(repo, &["add", "notes.rs"]).expect("add");
        engine
            .commit(repo, "add notes with ++ b/ literal", false, false, false)
            .expect("commit");

        let steps = DeepGitEngine::trace_code_origin(&mut engine, repo, "notes.rs", 1, 2)
            .expect("trace_code_origin");
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].file_path, "notes.rs");
        assert_eq!(steps[0].match_kind, DeepGitMatchKind::Creation);
        assert_eq!(steps[0].confidence, DeepGitConfidence::High);
        assert!(steps[0].diff_excerpt.contains("++ b/spoofed_path.rs"));
    }

    #[test]
    fn test_conflict_custom_trailing_newline_preservation() {
        let mut doc = ThreeWayMergeDocument::sample_conflict_document();
        doc.set_conflict_choice(1, ConflictChoice::Custom("line one\n".to_string()));
        let region = doc.conflict_region(1).expect("conflict 1");
        assert_eq!(region.resolved_lines(), vec!["line one", ""]);

        let proj = doc.project_panes(1, false);
        // Clean(3) + Custom("line one\n" -> 2 lines) + Clean(1) = 6 lines
        assert_eq!(proj.center_lines.len(), 6);
        assert_eq!(proj.center_lines[3].text, "line one");
        assert_eq!(proj.center_lines[4].text, "");

        doc.set_conflict_choice(1, ConflictChoice::Custom("crlf line\r\n".to_string()));
        assert_eq!(
            doc.conflict_region(1).unwrap().resolved_lines(),
            vec!["crlf line", ""]
        );

        doc.set_conflict_choice(1, ConflictChoice::Custom("\n".to_string()));
        assert_eq!(
            doc.conflict_region(1).unwrap().resolved_lines(),
            vec!["", ""]
        );

        doc.set_conflict_choice(1, ConflictChoice::Custom(String::new()));
        assert!(doc.conflict_region(1).unwrap().resolved_lines().is_empty());
        let empty_proj = doc.project_panes(1, false);
        assert_eq!(empty_proj.center_lines.len(), 5);
        assert_eq!(empty_proj.center_lines[3].conflict_id, Some(1));
        assert_eq!(empty_proj.center_lines[3].text, "");
        assert_eq!(empty_proj.ribbons[0].center_range, (3, 4));
        assert_eq!(
            doc.render_merged_output(),
            "# syntevo-tutorial\nA repo to demonstrate various features of SmartGit for the documentation.\n\n\n"
        );
        assert!(doc.conflict_region(999).is_none());
    }

    #[test]
    fn test_conflict_validate_for_stage_guards() {
        assert!(is_conflict_marker_line("<<<<<<< HEAD"));
        assert!(is_conflict_marker_line("<<<<<<<"));
        assert!(is_conflict_marker_line(">>>>>>> feature/x"));
        assert!(is_conflict_marker_line("||||||| base"));
        assert!(is_conflict_marker_line("======="));
        assert!(is_conflict_marker_line("=======\r"));
        assert!(is_conflict_marker_line("======= incoming"));
        assert!(!is_conflict_marker_line("==============="));
        assert!(!is_conflict_marker_line("let x = \"<<<<<<<\";"));

        let mut doc = ThreeWayMergeDocument::parse_conflicted_text(
            "cfg.txt",
            "top\n<<<<<<< HEAD\na\n=======\nb\n>>>>>>> feat\nmid\n<<<<<<< HEAD\nc\n=======\nd\n>>>>>>> feat\n",
        );

        // 1. Unresolved regions fail with count and first_conflict_id
        let err = doc.validate_for_stage().expect_err("must reject unresolved");
        assert_eq!(
            err,
            ConflictStageValidationError::UnresolvedRegions {
                count: 2,
                first_conflict_id: 1,
            }
        );
        assert!(err.to_string().contains("2 unresolved"));

        // Resolve #1, leave #2 unresolved
        doc.set_conflict_choice(1, ConflictChoice::TakeOurs);
        let err2 = doc.validate_for_stage().expect_err("still 1 unresolved");
        assert_eq!(
            err2,
            ConflictStageValidationError::UnresolvedRegions {
                count: 1,
                first_conflict_id: 2,
            }
        );

        // 2. Custom edits containing leftover conflict markers must still be rejected
        for marker in [
            "<<<<<<< HEAD",
            "=======",
            ">>>>>>> feat",
            "||||||| base",
        ] {
            doc.set_conflict_choice(2, ConflictChoice::Custom(format!("ok\n{marker}\nok2")));
            let err_m = doc
                .validate_for_stage()
                .expect_err("must reject leftover marker in Custom");
            assert_eq!(
                err_m,
                ConflictStageValidationError::RemainingMarkers {
                    line_no: 5,
                    marker: marker.to_string(),
                }
            );
            assert!(err_m.to_string().contains("line 5"));
        }

        // 3. Markdown horizontal rule is allowed and clean resolution passes
        doc.set_conflict_choice(2, ConflictChoice::Custom("===============\ndone".to_string()));
        assert!(doc.validate_for_stage().is_ok());
    }

    #[test]
    fn test_conflict_edit_history_undo_redo_and_coalescing() {
        let mut doc = ThreeWayMergeDocument::parse_conflicted_text(
            "multi.txt",
            "<<<<<<< HEAD\na1\n=======\nb1\n>>>>>>> br\nsep\n<<<<<<< HEAD\na2\n=======\nb2\n>>>>>>> br\n",
        );
        let mut history = ConflictEditHistory::new();
        assert!(!history.can_undo());
        assert!(!history.can_redo());

        // Discrete mutation on conflict #1
        history.record_before_mutation(&doc, 1);
        // Calling again before any choice change deduplicates
        history.record_before_mutation(&doc, 1);
        doc.set_conflict_choice(1, ConflictChoice::TakeOurs);
        assert!(history.can_undo());
        assert!(!history.can_redo());

        // Discrete mutation on conflict #2
        history.record_before_mutation(&doc, 2);
        doc.set_conflict_choice(2, ConflictChoice::TakeTheirs);

        // Undo #2 -> Redo #2 round-trip
        assert_eq!(history.undo(&mut doc), Some(2));
        assert_eq!(
            doc.conflict_region(2).unwrap().choice,
            ConflictChoice::Unresolved
        );
        assert_eq!(
            doc.conflict_region(1).unwrap().choice,
            ConflictChoice::TakeOurs
        );
        assert!(history.can_redo());

        assert_eq!(history.redo(&mut doc), Some(2));
        assert_eq!(
            doc.conflict_region(2).unwrap().choice,
            ConflictChoice::TakeTheirs
        );
        assert!(!history.can_redo());

        // Typing coalescing within 600ms on conflict #1
        let t0 = std::time::Instant::now();
        history.record_typing_coalesced(&doc, 1, t0);
        doc.set_conflict_choice(1, ConflictChoice::Custom("x".to_string()));

        history.record_typing_coalesced(&doc, 1, t0 + std::time::Duration::from_millis(200));
        doc.set_conflict_choice(1, ConflictChoice::Custom("xy".to_string()));

        history.record_typing_coalesced(&doc, 1, t0 + std::time::Duration::from_millis(500));
        doc.set_conflict_choice(1, ConflictChoice::Custom("xyz".to_string()));

        // Undo collapses the entire 500ms typing burst back to TakeOurs
        assert_eq!(history.undo(&mut doc), Some(1));
        assert_eq!(
            doc.conflict_region(1).unwrap().choice,
            ConflictChoice::TakeOurs
        );

        // New burst > 600ms later creates separate undo entries
        let t1 = t0 + std::time::Duration::from_millis(1200);
        history.record_typing_coalesced(&doc, 1, t1);
        doc.set_conflict_choice(1, ConflictChoice::Custom("first".to_string()));

        history.record_typing_coalesced(&doc, 1, t1 + std::time::Duration::from_millis(700));
        doc.set_conflict_choice(1, ConflictChoice::Custom("first second".to_string()));

        // Switching conflict ID within 600ms also starts a separate entry
        history.record_typing_coalesced(&doc, 2, t1 + std::time::Duration::from_millis(800));
        doc.set_conflict_choice(2, ConflictChoice::Custom("c2".to_string()));

        assert_eq!(history.undo(&mut doc), Some(2));
        assert_eq!(
            doc.conflict_region(2).unwrap().choice,
            ConflictChoice::TakeTheirs
        );
        assert_eq!(history.undo(&mut doc), Some(1));
        assert_eq!(
            doc.conflict_region(1).unwrap().choice,
            ConflictChoice::Custom("first".to_string())
        );

        // History is bounded to MAX_ENTRIES (200)
        history.clear();
        for i in 0..225usize {
            history.record_before_mutation(&doc, 1);
            doc.set_conflict_choice(1, ConflictChoice::Custom(format!("v{i}")));
        }
        let mut undo_count = 0usize;
        while history.undo(&mut doc).is_some() {
            undo_count += 1;
        }
        assert_eq!(undo_count, ConflictEditHistory::MAX_ENTRIES);
    }

    #[test]
    fn test_three_way_pane_projection_max_code_chars() {
        let mut doc = ThreeWayMergeDocument::parse_conflicted_text(
            "wide.rs",
            "short\n<<<<<<< HEAD\nours_1234567890\n=======\ntheirs_éé_1234567890123456\n>>>>>>> br\n",
        );
        // Longest line is in right/center: "theirs_éé_1234567890123456" (26 chars, 28 bytes)
        let proj = doc.project_panes(1, false);
        assert_eq!(proj.max_code_chars, "theirs_éé_1234567890123456".chars().count());

        // When resolved to a longer custom line, max_code_chars reflects center pane
        let custom_long = "custom_center_line_that_is_clearly_longest_12345";
        doc.set_conflict_choice(1, ConflictChoice::Custom(custom_long.to_string()));
        let proj2 = doc.project_panes(1, false);
        assert_eq!(proj2.max_code_chars, custom_long.chars().count());
    }

    #[test]
    fn test_word_diff_segments_coalescing_and_ignore_whitespace() {
        // 1. Adjacent segments sharing the same emphasis flag must be coalesced
        let (left, right) =
            FileDiffDocument::word_diff_segments("let x = foo(bar);", "let y = foo(bar);", IgnoreWhitespace::None);
        assert_eq!(
            left,
            vec![
                ("let ".to_string(), false),
                ("x".to_string(), true),
                (" = foo(bar);".to_string(), false),
            ]
        );
        assert_eq!(
            right,
            vec![
                ("let ".to_string(), false),
                ("y".to_string(), true),
                (" = foo(bar);".to_string(), false),
            ]
        );
        for segs in [&left, &right] {
            for pair in segs.windows(2) {
                assert_ne!(pair[0].1, pair[1].1, "adjacent segments must coalesce");
            }
        }

        // 2. IgnoreWhitespace::All / Change suppresses emphasis on pure-whitespace tokens
        let (l_ws, r_ws) = FileDiffDocument::word_diff_segments(
            "    let x = 1;",
            "        let y   =   1;",
            IgnoreWhitespace::All,
        );
        assert_eq!(
            l_ws,
            vec![
                ("    let ".to_string(), false),
                ("x".to_string(), true),
                (" = 1;".to_string(), false),
            ]
        );
        assert_eq!(
            r_ws,
            vec![
                ("        let ".to_string(), false),
                ("y".to_string(), true),
                ("   =   1;".to_string(), false),
            ]
        );

        // Pure whitespace differences yield zero emphasized segments under IgnoreWhitespace::Change
        let (l_only_ws, r_only_ws) = FileDiffDocument::word_diff_segments(
            "  foo  ",
            "    foo    ",
            IgnoreWhitespace::Change,
        );
        assert_eq!(l_only_ws, vec![("  foo  ".to_string(), false)]);
        assert_eq!(r_only_ws, vec![("    foo    ".to_string(), false)]);

        // End-to-end through build_side_by_side_rows with IgnoreWhitespace::Change
        let doc = FileDiffDocument::compute_texts_with_options(
            "lib.rs",
            "    let alpha = 1;\n",
            "        let alpha   =   2;\n",
            3,
            IgnoreWhitespace::Change,
            false,
            false,
        );
        let rows = doc.build_side_by_side_rows(&std::collections::HashSet::new(), false);
        assert_eq!(rows.len(), 1);
        if let SideBySideRow::LinePair {
            left: Some(l),
            right: Some(r),
            ..
        } = &rows[0]
        {
            assert!(
                l.segments
                    .iter()
                    .all(|(txt, emp)| !(*emp && txt.chars().all(char::is_whitespace)))
            );
            assert!(
                r.segments
                    .iter()
                    .all(|(txt, emp)| !(*emp && txt.chars().all(char::is_whitespace)))
            );
            assert!(
                l.segments.iter().any(|(txt, emp)| *emp && txt == "1;"),
                "left segments: {:?}",
                l.segments
            );
            assert!(
                r.segments.iter().any(|(txt, emp)| *emp && txt == "2;"),
                "right segments: {:?}",
                r.segments
            );
        } else {
            panic!("expected LinePair");
        }
    }

    #[test]
    fn test_from_three_versions_with_markers_and_stage_blobs_preserves_base_lines() {
        let base = "header\noriginal base line\nfooter\n";
        let left = "header\nours modified line\nfooter\n";
        let right = "header\ntheirs modified line\nfooter\n";
        let center_wt = "header\n<<<<<<< HEAD\nours modified line\n=======\ntheirs modified line\n>>>>>>> feature\nfooter\n";

        let doc = ThreeWayMergeDocument::from_three_versions(
            "README.md",
            "HEAD (ours)",
            "Working Tree",
            "feature (theirs)",
            "HEAD",
            "feature",
            base,
            left,
            center_wt,
            right,
            true,
        );
        assert_eq!(doc.unresolved_conflicts(), 1);
        let region = doc.conflict_region(1).expect("conflict 1");
        assert_eq!(region.base_lines, vec!["original base line"]);
        assert_eq!(region.ours_lines, vec!["ours modified line"]);
        assert_eq!(region.theirs_lines, vec!["theirs modified line"]);

        let proj_with_base = doc.project_panes(1, true);
        assert!(
            proj_with_base
                .center_lines
                .iter()
                .any(|l| l.text == "original base line"),
            "Show Base must render base_lines from stage :1: even when conflictStyle is merge"
        );
    }

    #[test]
    fn test_validate_for_stage_allows_rst_headings_in_clean_and_ours_theirs_and_preserves_single_blank_line() {
        let base = "Title\n=======\nbody_base\n";
        let left = "Title\n=======\n<<<<<<< test literal in ours\n";
        let right = "Title\n=======\nbody_theirs\n";
        let mut doc = ThreeWayMergeDocument::from_three_versions(
            "doc.rst",
            "ours",
            "center",
            "theirs",
            "HEAD",
            "feat",
            base,
            left,
            left,
            right,
            false,
        );
        assert_eq!(doc.unresolved_conflicts(), 1);
        doc.set_conflict_choice(1, ConflictChoice::TakeOurs);
        assert!(
            doc.validate_for_stage().is_ok(),
            "Clean RST ======= and TakeOurs literal <<<<<<< must not be rejected by validate_for_stage"
        );

        // Single blank line in center_text (3-way compare) must not be dropped
        let blank_doc = ThreeWayMergeDocument::from_three_versions(
            "blank.txt",
            "ours",
            "center",
            "theirs",
            "HEAD",
            "Index",
            "top\nold_middle\nbottom\n",
            "top\nold_middle\nbottom\n",
            "top\n\nbottom\n",
            "top\nold_middle\nbottom\n",
            false,
        );
        assert_eq!(blank_doc.render_merged_output(), "top\n\nbottom\n");
    }

    #[test]
    fn test_patch_headers_c_quotes_quotes_tabs_and_backslashes() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_repo(repo);

        #[cfg(unix)]
        let tricky_names = ["quote \"file\".txt", "tab\tfile.txt", "back\\slash.txt"];
        #[cfg(not(unix))]
        let tricky_names = ["quote_file.txt"];

        for name in tricky_names {
            std::fs::write(repo.join(name), "line 1\nline 2\n").expect("write initial");
        }
        engine.run_git(repo, &["add", "-A"]).expect("git add");
        engine.commit(repo, "init tricky", false, false, false).expect("commit");

        for name in tricky_names {
            std::fs::write(repo.join(name), "line 1\nline 2 updated\n").expect("write updated");
            let doc = FileDiffDocument::compute(
                name,
                "line 1\nline 2\n",
                "line 1\nline 2 updated\n",
                3,
            );
            let patch = doc.build_hunk_patch(0).expect("hunk patch");
            if name.contains(['"', '\\', '\t']) {
                assert!(
                    patch.starts_with("--- \"a/"),
                    "expected C-quoted patch header for {name:?}, got:\n{patch}"
                );
            }
            engine
                .apply_patch_to_index(repo, &patch, false)
                .unwrap_or_else(|e| panic!("git apply failed for {name:?}: {e}\npatch:\n{patch}"));
            assert_eq!(
                engine.run_git(repo, &["show", &format!(":{name}")]).unwrap(),
                "line 1\nline 2 updated\n"
            );
        }
    }

    #[test]
    fn test_smart_line_patch_stages_and_unstages_line_modification_in_place() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_repo(repo);
        std::fs::write(
            repo.join("mod.rs"),
            "fn demo() {\n    let x = 1;\n    let y = 2;\n}\n",
        )
        .expect("write initial");
        engine.run_git(repo, &["add", "mod.rs"]).expect("add");
        engine.commit(repo, "init", false, false, false).expect("commit");

        std::fs::write(
            repo.join("mod.rs"),
            "fn demo() {\n    let x = 10;\n    let y = 20;\n}\n",
        )
        .expect("write modified");

        let old_txt = engine.run_git(repo, &["show", ":mod.rs"]).unwrap();
        let new_txt = std::fs::read_to_string(repo.join("mod.rs")).unwrap();
        let wt_doc = FileDiffDocument::compute("mod.rs", &old_txt, &new_txt, 3);

        // Stage ONLY the first modified row (`let x = 1;` -> `let x = 10;`)
        let add_x_idx = wt_doc.hunks[0]
            .lines
            .iter()
            .position(|l| l.kind == DiffLineKind::Addition && l.text.contains("x = 10"))
            .expect("find +x=10");
        let stage_x_patch = wt_doc
            .build_smart_line_patch_with_direction(0, add_x_idx, false)
            .expect("smart stage patch");
        engine
            .apply_patch_to_index(repo, &stage_x_patch, false)
            .expect("apply smart stage patch");

        // Index must replace `let x = 1;` with `let x = 10;` in-place (never duplicating the line!)
        let staged_txt = engine.run_git(repo, &["show", ":mod.rs"]).unwrap();
        assert_eq!(staged_txt, "fn demo() {\n    let x = 10;\n    let y = 2;\n}\n");

        // Unstage that modified row back to `let x = 1;`
        let head_txt = engine.run_git(repo, &["show", "HEAD:mod.rs"]).unwrap();
        let staged_doc = FileDiffDocument::compute("mod.rs", &head_txt, &staged_txt, 3);
        let staged_add_idx = staged_doc.hunks[0]
            .lines
            .iter()
            .position(|l| l.kind == DiffLineKind::Addition)
            .expect("staged +x=10");
        let unstage_x_patch = staged_doc
            .build_smart_line_patch_with_direction(0, staged_add_idx, true)
            .expect("smart unstage patch");
        engine
            .apply_patch_to_index(repo, &unstage_x_patch, true)
            .expect("apply smart unstage patch");
        assert_eq!(
            engine.run_git(repo, &["show", ":mod.rs"]).unwrap(),
            "fn demo() {\n    let x = 1;\n    let y = 2;\n}\n"
        );
    }
}
