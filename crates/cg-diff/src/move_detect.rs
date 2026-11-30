use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::{DiffHunk, DiffLineKind};

/// A contiguous block of lines deleted in one region of a file and inserted in another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MovedBlock {
    pub group_id: u32,
    pub old_start_line: usize,
    pub new_start_line: usize,
    pub line_count: usize,
}

#[derive(Clone)]
struct LineRef {
    hunk_idx: usize,
    line_idx: usize,
    lineno: usize,
    norm: String,
    is_meaningful: bool,
}

fn normalize_move_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_meaningful_line(norm: &str) -> bool {
    let len = norm.len();
    if len < 4 {
        return false;
    }
    !matches!(norm, "{}" | "};" | ");" | "return;" | "else {" | "} else {")
}

/// Detect contiguous moved/reordered/split code blocks across all hunks of a single file diff
/// and annotate matching `DiffLine::moved_group_id` entries in-place.
pub fn annotate_moved_blocks(hunks: &mut [DiffHunk]) -> Vec<MovedBlock> {
    let mut dels: Vec<LineRef> = Vec::new();
    let mut adds: Vec<LineRef> = Vec::new();

    for (h_idx, hunk) in hunks.iter().enumerate() {
        for (l_idx, line) in hunk.lines.iter().enumerate() {
            match line.kind {
                DiffLineKind::Deletion => {
                    let norm = normalize_move_line(&line.text);
                    let meaningful = is_meaningful_line(&norm);
                    dels.push(LineRef {
                        hunk_idx: h_idx,
                        line_idx: l_idx,
                        lineno: line.old_lineno.unwrap_or(0),
                        norm,
                        is_meaningful: meaningful,
                    });
                }
                DiffLineKind::Addition => {
                    let norm = normalize_move_line(&line.text);
                    let meaningful = is_meaningful_line(&norm);
                    adds.push(LineRef {
                        hunk_idx: h_idx,
                        line_idx: l_idx,
                        lineno: line.new_lineno.unwrap_or(0),
                        norm,
                        is_meaningful: meaningful,
                    });
                }
                DiffLineKind::Context => {}
            }
        }
    }

    if dels.len() < 2 || adds.len() < 2 {
        return Vec::new();
    }

    // Cap work on huge generated files to keep diff computation instantaneous.
    if dels.len() > 8000 || adds.len() > 8000 {
        return Vec::new();
    }

    const MAX_CANDIDATE_OCCURRENCES: usize = 32;
    let mut add_by_norm: HashMap<&str, Vec<usize>> = HashMap::new();
    for (idx, a) in adds.iter().enumerate() {
        if !a.norm.is_empty() {
            add_by_norm.entry(a.norm.as_str()).or_default().push(idx);
        }
    }
    add_by_norm.retain(|_, positions| positions.len() <= MAX_CANDIDATE_OCCURRENCES);

    let mut del_used = vec![false; dels.len()];
    let mut add_used = vec![false; adds.len()];
    let mut moved_blocks = Vec::new();
    let mut next_group_id = 1u32;

    let mut d_idx = 0usize;
    while d_idx < dels.len() {
        if del_used[d_idx] || dels[d_idx].norm.is_empty() {
            d_idx += 1;
            continue;
        }
        let Some(candidates) = add_by_norm.get(dels[d_idx].norm.as_str()) else {
            d_idx += 1;
            continue;
        };

        let mut best_match: Option<(usize, usize)> = None; // (add_start, match_len)
        for &a_start in candidates {
            if add_used[a_start] {
                continue;
            }
            // Must not be the exact same unchanged position (already guaranteed by diff, but also
            // avoid tagging trivial in-place 1-to-1 replacements inside the same adjacent line cluster).
            let mut len = 0usize;
            let mut meaningful_count = 0usize;
            while d_idx + len < dels.len()
                && a_start + len < adds.len()
                && !del_used[d_idx + len]
                && !add_used[a_start + len]
                && dels[d_idx + len].norm == adds[a_start + len].norm
            {
                // Keep matches contiguous in original file line numbers
                if len > 0 {
                    let prev_d = dels[d_idx + len - 1].lineno;
                    let cur_d = dels[d_idx + len].lineno;
                    let prev_a = adds[a_start + len - 1].lineno;
                    let cur_a = adds[a_start + len].lineno;
                    if cur_d != prev_d + 1 || cur_a != prev_a + 1 {
                        break;
                    }
                }
                if dels[d_idx + len].is_meaningful {
                    meaningful_count += 1;
                }
                len += 1;
            }

            // Require at least 2 contiguous lines with at least 1 meaningful line,
            // and require the block to actually have moved away from its original cluster.
            if len >= 2 && meaningful_count >= 1 {
                let same_cluster = dels[d_idx].hunk_idx == adds[a_start].hunk_idx
                    && dels[d_idx].lineno.abs_diff(adds[a_start].lineno) <= len;
                if !same_cluster
                    && best_match.is_none_or(|(_, best_len)| len > best_len)
                {
                    best_match = Some((a_start, len));
                }
            }
        }

        if let Some((a_start, len)) = best_match {
            let group_id = next_group_id;
            next_group_id += 1;
            for offset in 0..len {
                del_used[d_idx + offset] = true;
                add_used[a_start + offset] = true;
                let dr = &dels[d_idx + offset];
                let ar = &adds[a_start + offset];
                hunks[dr.hunk_idx].lines[dr.line_idx].moved_group_id = Some(group_id);
                hunks[ar.hunk_idx].lines[ar.line_idx].moved_group_id = Some(group_id);
            }
            moved_blocks.push(MovedBlock {
                group_id,
                old_start_line: dels[d_idx].lineno,
                new_start_line: adds[a_start].lineno,
                line_count: len,
            });
            d_idx += len;
        } else {
            d_idx += 1;
        }
    }

    moved_blocks
}

#[cfg(test)]
mod tests {
    use crate::FileDiffDocument;

    #[test]
    fn test_in_file_move_detection_identifies_reordered_function() {
        let old_src = "\
fn helper_alpha(x: i32) -> i32 {
    let doubled = x * 2;
    doubled + 1
}

fn middle_one() -> i32 {
    10
}

fn middle_two() -> i32 {
    20
}

fn middle_three() -> i32 {
    30
}

fn bottom_anchor() -> i32 {
    99
}
";
        let new_src = "\
fn middle_one() -> i32 {
    10
}

fn middle_two() -> i32 {
    20
}

fn middle_three() -> i32 {
    30
}

fn helper_alpha(x: i32) -> i32 {
    let doubled = x * 2;
    doubled + 1
}

fn bottom_anchor() -> i32 {
    99
}
";
        let doc = FileDiffDocument::compute("src/demo.rs", old_src, new_src, 3);
        assert!(
            !doc.moved_blocks.is_empty(),
            "Expected moved function block to be detected"
        );
        assert!(doc.moved_blocks[0].line_count >= 3);
        let moved_dels = doc
            .hunks
            .iter()
            .flat_map(|h| &h.lines)
            .filter(|l| l.moved_group_id == Some(1) && l.kind == crate::DiffLineKind::Deletion)
            .count();
        let moved_adds = doc
            .hunks
            .iter()
            .flat_map(|h| &h.lines)
            .filter(|l| l.moved_group_id == Some(1) && l.kind == crate::DiffLineKind::Addition)
            .count();
        assert_eq!(moved_dels, moved_adds);
        assert!(moved_dels >= 3);
    }

    #[test]
    fn test_move_detection_skips_high_frequency_boilerplate_without_quadratic_blowup() {
        let mut old_lines = Vec::new();
        let mut new_lines = Vec::new();
        old_lines.push("fn unique_moved_fn(a: i64) -> i64 {".to_string());
        old_lines.push("    a.wrapping_mul(17) + 99".to_string());
        old_lines.push("}".to_string());
        for i in 0..200 {
            old_lines.push("    let boilerplate = 0;".to_string());
            if i == 100 {
                old_lines.push("const ANCHOR: usize = 1;".to_string());
            }
        }
        for i in 0..200 {
            new_lines.push("    let boilerplate_v2 = 0;".to_string());
            new_lines.push("    let boilerplate = 0;".to_string());
            if i == 100 {
                new_lines.push("const ANCHOR: usize = 1;".to_string());
            }
        }
        new_lines.push("fn unique_moved_fn(a: i64) -> i64 {".to_string());
        new_lines.push("    a.wrapping_mul(17) + 99".to_string());
        new_lines.push("}".to_string());

        let old_src = format!("{}\n", old_lines.join("\n"));
        let new_src = format!("{}\n", new_lines.join("\n"));
        let start = std::time::Instant::now();
        let doc = FileDiffDocument::compute("src/repeated.rs", &old_src, &new_src, 3);
        assert!(start.elapsed().as_secs() < 2);
        assert!(
            doc.moved_blocks
                .iter()
                .any(|b| b.old_start_line == 1 && b.line_count >= 2),
            "unique moved block should still be detected despite >32 repeated boilerplate lines"
        );
    }
}
