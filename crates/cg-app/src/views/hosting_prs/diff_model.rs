use std::collections::HashMap;

use cg_diff::{DiffHunk, DiffLine, DiffLineKind, FileDiffDocument};
use cg_providers::{PrChangedFile, ReviewComment};

fn parse_hunk_header_offsets(header: &str) -> Option<(usize, usize, usize, usize)> {
    let rest = header.strip_prefix("@@")?.trim_start();
    let inner = rest.split("@@").next()?.trim();
    let mut old_part = None;
    let mut new_part = None;
    for tok in inner.split_whitespace() {
        if let Some(s) = tok.strip_prefix('-') {
            old_part = Some(s);
        } else if let Some(s) = tok.strip_prefix('+') {
            new_part = Some(s);
        }
    }
    let parse_range = |part: &str| -> Option<(usize, usize)> {
        if let Some((start_s, count_s)) = part.split_once(',') {
            Some((start_s.parse().ok()?, count_s.parse().ok()?))
        } else {
            Some((part.parse().ok()?, 1))
        }
    };
    let (old_start, old_count) = parse_range(old_part?)?;
    let (new_start, new_count) = parse_range(new_part?)?;
    Some((old_start, old_count, new_start, new_count))
}

fn push_pr_diff_hunk(
    hunks: &mut Vec<DiffHunk>,
    header: String,
    old_start: usize,
    parsed_old_count: Option<usize>,
    new_start: usize,
    parsed_new_count: Option<usize>,
    lines: Vec<DiffLine>,
) {
    if lines.is_empty() {
        return;
    }
    let old_count = parsed_old_count.unwrap_or_else(|| {
        lines
            .iter()
            .filter(|l| matches!(l.kind, DiffLineKind::Context | DiffLineKind::Deletion))
            .count()
    });
    let new_count = parsed_new_count.unwrap_or_else(|| {
        lines
            .iter()
            .filter(|l| matches!(l.kind, DiffLineKind::Context | DiffLineKind::Addition))
            .count()
    });
    hunks.push(DiffHunk {
        header,
        old_start,
        old_count,
        new_start,
        new_count,
        hidden_before: 0,
        hidden_old_start: 0,
        hidden_new_start: 0,
        lines,
    });
}

pub(crate) fn pr_changed_file_to_diff_doc(file: &PrChangedFile) -> FileDiffDocument {
    let mut hunks = Vec::new();
    let mut cur_header = String::from("@@ -1,1 +1,1 @@");
    let mut cur_lines = Vec::new();
    let mut additions = 0usize;
    let mut deletions = 0usize;
    let mut cur_old_start = 1usize;
    let mut cur_new_start = 1usize;
    let mut cur_old_count: Option<usize> = None;
    let mut cur_new_count: Option<usize> = None;
    let mut old_ln = 1usize;
    let mut new_ln = 1usize;

    for raw in file.patch.lines() {
        if raw.starts_with("@@") {
            push_pr_diff_hunk(
                &mut hunks,
                std::mem::replace(&mut cur_header, raw.to_string()),
                cur_old_start,
                cur_old_count.take(),
                cur_new_start,
                cur_new_count.take(),
                std::mem::take(&mut cur_lines),
            );
            if let Some((os, oc, ns, nc)) = parse_hunk_header_offsets(raw) {
                cur_old_start = os;
                cur_new_start = ns;
                cur_old_count = Some(oc);
                cur_new_count = Some(nc);
                old_ln = os;
                new_ln = ns;
            } else {
                cur_old_start = 1;
                cur_new_start = 1;
                old_ln = 1;
                new_ln = 1;
            }
        } else if raw.starts_with("\\ ") {
            continue;
        } else if let Some(added) = raw.strip_prefix('+') {
            additions += 1;
            cur_lines.push(DiffLine {
                kind: DiffLineKind::Addition,
                old_lineno: None,
                new_lineno: Some(new_ln),
                text: added.to_string(),
                eol_suffix: "\n".to_string(),
                moved_group_id: None,
            });
            new_ln += 1;
        } else if let Some(deleted) = raw.strip_prefix('-') {
            deletions += 1;
            cur_lines.push(DiffLine {
                kind: DiffLineKind::Deletion,
                old_lineno: Some(old_ln),
                new_lineno: None,
                text: deleted.to_string(),
                eol_suffix: "\n".to_string(),
                moved_group_id: None,
            });
            old_ln += 1;
        } else {
            let ctx_text = raw.strip_prefix(' ').unwrap_or(raw);
            cur_lines.push(DiffLine {
                kind: DiffLineKind::Context,
                old_lineno: Some(old_ln),
                new_lineno: Some(new_ln),
                text: ctx_text.to_string(),
                eol_suffix: "\n".to_string(),
                moved_group_id: None,
            });
            old_ln += 1;
            new_ln += 1;
        }
    }
    push_pr_diff_hunk(
        &mut hunks,
        cur_header,
        cur_old_start,
        cur_old_count,
        cur_new_start,
        cur_new_count,
        cur_lines,
    );
    FileDiffDocument {
        file_path: file.filename.clone(),
        eol_label: "Unix".to_string(),
        hunks,
        additions: additions.max(file.additions),
        deletions: deletions.max(file.deletions),
        ..Default::default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PrDiffLineRow {
    pub(crate) old_lineno: Option<usize>,
    pub(crate) new_lineno: Option<usize>,
    pub(crate) kind: DiffLineKind,
    pub(crate) is_hunk_header: bool,
    pub(crate) text: String,
}

pub(crate) fn build_pr_diff_rows(file: &PrChangedFile) -> Vec<PrDiffLineRow> {
    let doc = pr_changed_file_to_diff_doc(file);
    let mut rows = Vec::new();
    for hunk in &doc.hunks {
        rows.push(PrDiffLineRow {
            old_lineno: None,
            new_lineno: None,
            kind: DiffLineKind::Context,
            is_hunk_header: true,
            text: hunk.header.clone(),
        });
        for line in &hunk.lines {
            rows.push(PrDiffLineRow {
                old_lineno: line.old_lineno,
                new_lineno: line.new_lineno,
                kind: line.kind,
                is_hunk_header: false,
                text: line.text.clone(),
            });
        }
    }
    rows
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PrCommentThread {
    pub(crate) key: String,
    pub(crate) reply_target_id: Option<String>,
    pub(crate) file_path: String,
    pub(crate) line: usize,
    pub(crate) side: String,
    pub(crate) comments: Vec<ReviewComment>,
}

pub(crate) fn normalize_review_path(path: &str) -> &str {
    path.trim().trim_start_matches('/')
}

pub(crate) fn group_pr_comments_into_threads(comments: &[ReviewComment]) -> Vec<PrCommentThread> {
    let mut threads: Vec<PrCommentThread> = Vec::new();
    let mut index_by_key: HashMap<String, usize> = HashMap::new();

    for c in comments {
        let norm_path = normalize_review_path(&c.file_path).to_string();
        let norm_side = c
            .side
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("RIGHT")
            .to_ascii_uppercase();
        let key = c
            .thread_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| c.in_reply_to.map(|p| p.to_string()))
            .or_else(|| c.id.map(|i| i.to_string()))
            .unwrap_or_else(|| format!("loc:{}:{}:{}", norm_path, norm_side, c.line));

        if let Some(&idx) = index_by_key.get(&key) {
            threads[idx].comments.push(c.clone());
        } else {
            let reply_target = c
                .thread_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| c.id.map(|v| v.to_string()));
            let idx = threads.len();
            index_by_key.insert(key.clone(), idx);
            threads.push(PrCommentThread {
                key,
                reply_target_id: reply_target,
                file_path: norm_path,
                line: c.line,
                side: norm_side,
                comments: vec![c.clone()],
            });
        }
    }

    for thread in &mut threads {
        if let Some(root) = thread.comments.iter().find(|c| c.in_reply_to.is_none()) {
            thread.reply_target_id = root
                .thread_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| root.id.map(|v| v.to_string()))
                .or_else(|| thread.reply_target_id.clone());
            if root.line > 0 {
                thread.line = root.line;
            }
            if let Some(ref s) = root.side
                && !s.trim().is_empty()
            {
                thread.side = s.trim().to_ascii_uppercase();
            }
        }
    }
    threads
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_pr_comments_into_threads_prefers_thread_id_and_groups_replies() {
        let comments = vec![
            ReviewComment {
                id: Some(100),
                thread_id: Some("disc-alpha".to_string()),
                in_reply_to: None,
                side: Some("left".to_string()),
                author: "alice".to_string(),
                file_path: "/src/lib.rs".to_string(),
                line: 12,
                body: "Check null case".to_string(),
                created_at: "2026-11-29T10:00:00Z".to_string(),
            },
            ReviewComment {
                id: Some(101),
                thread_id: Some("disc-alpha".to_string()),
                in_reply_to: Some(100),
                side: Some("left".to_string()),
                author: "bob".to_string(),
                file_path: "src/lib.rs".to_string(),
                line: 12,
                body: "Fixed in latest commit".to_string(),
                created_at: "2026-11-29T10:05:00Z".to_string(),
            },
            ReviewComment {
                id: Some(200),
                thread_id: None,
                in_reply_to: None,
                side: None,
                author: "carol".to_string(),
                file_path: "src/main.rs".to_string(),
                line: 7,
                body: "Nit".to_string(),
                created_at: "2026-11-29T10:10:00Z".to_string(),
            },
        ];

        let threads = group_pr_comments_into_threads(&comments);
        assert_eq!(threads.len(), 2);
        assert_eq!(threads[0].file_path, "src/lib.rs");
        assert_eq!(threads[0].side, "LEFT");
        assert_eq!(threads[0].reply_target_id.as_deref(), Some("disc-alpha"));
        assert_eq!(threads[0].comments.len(), 2);
        assert_eq!(threads[1].reply_target_id.as_deref(), Some("200"));
        assert_eq!(threads[1].side, "RIGHT");
    }

    #[test]
    fn build_pr_diff_rows_tracks_left_and_right_line_numbers() {
        let file = PrChangedFile {
            filename: "src/app.rs".to_string(),
            status: "modified".to_string(),
            additions: 1,
            deletions: 1,
            patch: "@@ -10,3 +10,3 @@\n ctx\n-old\n+new\n".to_string(),
        };
        let rows = build_pr_diff_rows(&file);
        assert_eq!(rows.len(), 4);
        assert!(rows[0].is_hunk_header);
        assert_eq!(rows[1].old_lineno, Some(10));
        assert_eq!(rows[1].new_lineno, Some(10));
        assert_eq!(rows[2].kind, DiffLineKind::Deletion);
        assert_eq!(rows[2].old_lineno, Some(11));
        assert_eq!(rows[2].new_lineno, None);
        assert_eq!(rows[3].kind, DiffLineKind::Addition);
        assert_eq!(rows[3].old_lineno, None);
        assert_eq!(rows[3].new_lineno, Some(11));
    }
}
