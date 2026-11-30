use std::collections::HashMap;

use cg_core::{CompiledRefGroupRule, GroupedRefMatch};
use cg_git::CommitNode;
use serde::{Deserialize, Serialize};

pub mod overlap;
pub use overlap::{CommitOverlapInfo, compute_commit_overlaps};

/// Visual segment connecting row `r` to row `r + 1` in the DAG Commit Graph canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphEdgeSegment {
    pub from_lane: usize,
    pub to_lane: usize,
    pub color_index: usize,
    pub is_merge_edge: bool,
}

/// One laid-out row in SmartGit's Log / DAG Commit Graph (`wndLog` / `wndStd`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphRow {
    pub commit_index: usize,
    pub node_lane: usize,
    pub node_color_index: usize,
    pub active_lane_count: usize,
    /// Segments entering the top half of this row into the commit dot (including convergent edges) or passing straight through.
    pub incoming_segments: Vec<GraphEdgeSegment>,
    /// Segments connecting from this row's center (`r`) to the next row (`r + 1`).
    pub outgoing_segments: Vec<GraphEdgeSegment>,
    /// True if any parent OID of this commit is missing from the loaded commit slice.
    #[serde(default)]
    pub has_truncated_parents: bool,
    /// True if this commit has not yet been pushed to a remote tracking branch.
    #[serde(default)]
    pub is_unpushed: bool,
    /// Grouped refs computed by SmartGit's `RefGroupRule` regex matcher (`ttpGroupPatterns`).
    pub grouped_refs: Vec<GroupedRefMatch>,
}

#[derive(Debug, Clone, Default)]
pub struct CommitGraphLayout {
    pub rows: Vec<GraphRow>,
    pub max_lanes: usize,
}

#[derive(Clone)]
struct ActiveSlot {
    expected_oid: String,
    color_index: usize,
}

impl CommitGraphLayout {
    /// Compute the deterministic 16-color topological DAG swimlane layout for `commits`.
    pub fn build(commits: &[CommitNode], ref_group_spec: &str) -> Self {
        let group_rules = CompiledRefGroupRule::parse_and_compile_spec(ref_group_spec);
        Self::build_with_rules(commits, &group_rules)
    }

    /// Compute the deterministic 16-color topological DAG swimlane layout using precompiled `CompiledRefGroupRule`s.
    pub fn build_with_rules(
        commits: &[CommitNode],
        group_rules: &[CompiledRefGroupRule],
    ) -> Self {
        let mut active_lanes: Vec<Option<ActiveSlot>> = Vec::new();
        let mut next_color_seed: usize = 0;
        let mut rows = Vec::with_capacity(commits.len());
        let mut max_lanes = 1usize;

        // Pre-index which OIDs actually exist in the loaded slice so dangling parent links don't hold lanes forever
        let known_oids: HashMap<&str, usize> = commits
            .iter()
            .enumerate()
            .map(|(i, c)| (c.oid.as_str(), i))
            .collect();

        for (commit_index, commit) in commits.iter().enumerate() {
            // 1. Find all lanes currently targeting `commit.oid` and snapshot incoming segments
            let matching_lanes: Vec<usize> = active_lanes
                .iter()
                .enumerate()
                .filter_map(|(lane, slot)| {
                    if slot.as_ref().map(|s| s.expected_oid.as_str()) == Some(commit.oid.as_str()) {
                        Some(lane)
                    } else {
                        None
                    }
                })
                .collect();

            let mut incoming_segments = Vec::new();
            let (node_lane, node_color_index) = if let Some(&primary_lane) = matching_lanes.first()
            {
                let color = active_lanes[primary_lane]
                    .as_ref()
                    .map(|s| s.color_index)
                    .unwrap_or(0);

                for (lane, slot_opt) in active_lanes.iter().enumerate() {
                    if let Some(slot) = slot_opt {
                        if lane == primary_lane {
                            incoming_segments.push(GraphEdgeSegment {
                                from_lane: lane,
                                to_lane: primary_lane,
                                color_index: slot.color_index,
                                is_merge_edge: false,
                            });
                        } else if matching_lanes.contains(&lane) {
                            incoming_segments.push(GraphEdgeSegment {
                                from_lane: lane,
                                to_lane: primary_lane,
                                color_index: slot.color_index,
                                is_merge_edge: true,
                            });
                        } else {
                            incoming_segments.push(GraphEdgeSegment {
                                from_lane: lane,
                                to_lane: lane,
                                color_index: slot.color_index,
                                is_merge_edge: false,
                            });
                        }
                    }
                }

                // Free duplicate lanes that converged onto this commit
                for &dup_lane in matching_lanes.iter().skip(1) {
                    active_lanes[dup_lane] = None;
                }
                (primary_lane, color)
            } else {
                for (lane, slot_opt) in active_lanes.iter().enumerate() {
                    if let Some(slot) = slot_opt {
                        incoming_segments.push(GraphEdgeSegment {
                            from_lane: lane,
                            to_lane: lane,
                            color_index: slot.color_index,
                            is_merge_edge: false,
                        });
                    }
                }

                // Allocate first free lane or push a new lane
                let color = next_color_seed % 16;
                next_color_seed = next_color_seed.wrapping_add(1);
                if let Some(free_idx) = active_lanes.iter().position(|s| s.is_none()) {
                    active_lanes[free_idx] = Some(ActiveSlot {
                        expected_oid: commit.oid.clone(),
                        color_index: color,
                    });
                    (free_idx, color)
                } else {
                    let idx = active_lanes.len();
                    active_lanes.push(Some(ActiveSlot {
                        expected_oid: commit.oid.clone(),
                        color_index: color,
                    }));
                    (idx, color)
                }
            };

            let mut outgoing_segments = Vec::new();

            // 2. Pass-through lanes (lanes not targeting `commit.oid`) continue straight down
            for (lane, slot_opt) in active_lanes.iter().enumerate() {
                if lane == node_lane {
                    continue;
                }
                if let Some(slot) = slot_opt {
                    outgoing_segments.push(GraphEdgeSegment {
                        from_lane: lane,
                        to_lane: lane,
                        color_index: slot.color_index,
                        is_merge_edge: false,
                    });
                }
            }

            // 3. Advance `node_lane` for the first parent (preserving mainline continuity),
            //    and allocate/connect lanes for secondary merge parents.
            let has_truncated_parents = commit
                .parents
                .iter()
                .any(|p| !known_oids.contains_key(p.as_str()));
            let valid_parents: Vec<&String> = commit
                .parents
                .iter()
                .filter(|p| {
                    known_oids
                        .get(p.as_str())
                        .is_some_and(|&idx| idx > commit_index)
                })
                .collect();

            if valid_parents.is_empty() {
                active_lanes[node_lane] = None;
            } else {
                for (p_idx, &parent_oid) in valid_parents.iter().enumerate() {
                    // Check if another active lane is ALREADY waiting for `parent_oid`
                    let existing_parent_lane = active_lanes.iter().enumerate().find_map(|(l, s)| {
                        if l != node_lane
                            && s.as_ref().map(|slot| slot.expected_oid.as_str())
                                == Some(parent_oid.as_str())
                        {
                            Some((l, s.as_ref().unwrap().color_index))
                        } else {
                            None
                        }
                    });

                    if p_idx == 0 {
                        if let Some((target_lane, target_color)) = existing_parent_lane
                            && target_lane < node_lane
                        {
                            // Secondary branch merging back left into mainline; curve into it and free `node_lane`
                            outgoing_segments.push(GraphEdgeSegment {
                                from_lane: node_lane,
                                to_lane: target_lane,
                                color_index: target_color,
                                is_merge_edge: false,
                            });
                            active_lanes[node_lane] = None;
                        } else {
                            // Preserve `node_lane` and `node_color_index` for mainline continuity
                            active_lanes[node_lane] = Some(ActiveSlot {
                                expected_oid: parent_oid.clone(),
                                color_index: node_color_index,
                            });
                            outgoing_segments.push(GraphEdgeSegment {
                                from_lane: node_lane,
                                to_lane: node_lane,
                                color_index: node_color_index,
                                is_merge_edge: false,
                            });
                        }
                    } else if let Some((target_lane, target_color)) = existing_parent_lane {
                        // Secondary merge parent already tracked in `target_lane`
                        outgoing_segments.push(GraphEdgeSegment {
                            from_lane: node_lane,
                            to_lane: target_lane,
                            color_index: target_color,
                            is_merge_edge: true,
                        });
                    } else {
                        // Allocate a lane for the secondary merge parent
                        let merge_color = next_color_seed % 16;
                        next_color_seed = next_color_seed.wrapping_add(1);
                        let target_lane =
                            if let Some(free_idx) = active_lanes.iter().position(|s| s.is_none()) {
                                active_lanes[free_idx] = Some(ActiveSlot {
                                    expected_oid: parent_oid.clone(),
                                    color_index: merge_color,
                                });
                                free_idx
                            } else {
                                let idx = active_lanes.len();
                                active_lanes.push(Some(ActiveSlot {
                                    expected_oid: parent_oid.clone(),
                                    color_index: merge_color,
                                }));
                                idx
                            };
                        outgoing_segments.push(GraphEdgeSegment {
                            from_lane: node_lane,
                            to_lane: target_lane,
                            color_index: merge_color,
                            is_merge_edge: true,
                        });
                    }
                }
            }

            // 4. Compact internal `None` gaps leftward and remap `outgoing_segments.to_lane`
            let mut compacted: Vec<Option<ActiveSlot>> = Vec::with_capacity(active_lanes.len());
            let mut remap: Vec<Option<usize>> = vec![None; active_lanes.len()];
            for (old_lane, slot_opt) in active_lanes.into_iter().enumerate() {
                if let Some(slot) = slot_opt {
                    let new_lane = compacted.len();
                    remap[old_lane] = Some(new_lane);
                    compacted.push(Some(slot));
                }
            }
            active_lanes = compacted;
            for seg in &mut outgoing_segments {
                if let Some(new_to) = remap.get(seg.to_lane).and_then(|&x| x) {
                    seg.to_lane = new_to;
                }
            }

            let max_seg_lane = incoming_segments
                .iter()
                .chain(outgoing_segments.iter())
                .flat_map(|s| [s.from_lane, s.to_lane])
                .max()
                .map(|m| m + 1)
                .unwrap_or(0);
            let row_lanes = active_lanes.len().max(node_lane + 1).max(max_seg_lane);
            max_lanes = max_lanes.max(row_lanes);

            // 5. Evaluate SmartGit Ref Grouping rules (`ttpGroupPatterns`) using precompiled regexes
            let mut grouped_refs = Vec::new();
            for badge in &commit.refs {
                for rule in group_rules {
                    if let Some(matched) = rule.match_ref(&badge.full_ref) {
                        grouped_refs.push(matched);
                        break;
                    }
                }
            }

            rows.push(GraphRow {
                commit_index,
                node_lane,
                node_color_index,
                active_lane_count: row_lanes,
                incoming_segments,
                outgoing_segments,
                has_truncated_parents,
                is_unpushed: commit.is_unpushed,
                grouped_refs,
            });
        }

        Self { rows, max_lanes }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cg_git::{CommitRefBadge, RefBadgeKind};

    fn make_commit(oid: &str, parents: &[&str], timestamp: i64) -> CommitNode {
        CommitNode {
            oid: oid.into(),
            short_oid: oid.into(),
            parents: parents.iter().map(|s| (*s).into()).collect(),
            author_name: "Alice".into(),
            author_email: "a@example.com".into(),
            timestamp,
            date_relative: "1m ago".into(),
            subject: format!("Commit {oid}"),
            body: String::new(),
            refs: vec![],
            is_head: false,
            is_unpushed: false,
            is_signed: false,
        }
    }

    #[test]
    fn test_dag_merge_layout_and_ref_grouping() {
        let mut c3 = make_commit("c3", &["c2", "f1"], 300);
        c3.is_head = true;
        c3.refs = vec![CommitRefBadge {
            name: "build-261057".into(),
            full_ref: "refs/tags/build-261057".into(),
            kind: RefBadgeKind::Tag,
        }];
        let commits = vec![
            c3,
            make_commit("f1", &["c1"], 200),
            make_commit("c2", &["c1"], 150),
            make_commit("c1", &[], 100),
        ];

        let layout = CommitGraphLayout::build(&commits, "build:refs/tags/build-(?<name>.*)");
        assert_eq!(layout.rows.len(), 4);
        assert!(layout.max_lanes >= 2);
        assert_eq!(layout.rows[0].grouped_refs.len(), 1);
        assert_eq!(layout.rows[0].grouped_refs[0].short_name, "261057");
    }

    #[test]
    fn test_no_ff_merge_preserves_mainline_lane_and_color() {
        let commits = vec![
            make_commit("c3", &["c2", "f1"], 300),
            make_commit("f1", &["c1"], 200),
            make_commit("c2", &["c1"], 150),
            make_commit("c1", &[], 100),
        ];

        let layout = CommitGraphLayout::build(&commits, "");
        // c3 (0), c2 (2), c1 (3) must ALL stay on mainline lane 0 with color 0
        assert_eq!(layout.rows[0].node_lane, 0);
        assert_eq!(layout.rows[0].node_color_index, 0);
        assert_eq!(layout.rows[1].node_lane, 1);
        assert_eq!(layout.rows[2].node_lane, 0);
        assert_eq!(layout.rows[2].node_color_index, 0);
        assert_eq!(layout.rows[3].node_lane, 0);
        assert_eq!(layout.rows[3].node_color_index, 0);

        // c1 row must have a convergent incoming segment from lane 1 -> lane 0
        assert!(layout.rows[3].incoming_segments.iter().any(|seg| {
            seg.from_lane == 1 && seg.to_lane == 0 && seg.is_merge_edge
        }));
    }

    #[test]
    fn test_convergent_lanes_and_leftward_compaction() {
        // Multi-branch convergence with an active outer lane 2 passing through:
        // top merges [c_main, c_branch, p_side]
        // c_branch -> root (lane 1), c_main -> root (lane 0), root -> root0 (lane 0 continues!),
        // so at `root`, lane 1 converges into lane 0 and lane 2 (`p_side`) compacts leftward to lane 1.
        let commits = vec![
            make_commit("top", &["c_main", "c_branch", "p_side"], 600),
            make_commit("c_branch", &["root"], 500),
            make_commit("c_main", &["root"], 400),
            make_commit("root", &["root0"], 300),
            make_commit("p_side", &[], 200),
            make_commit("root0", &[], 100),
        ];

        let layout = CommitGraphLayout::build(&commits, "");
        let root_row = &layout.rows[3];
        assert!(root_row.incoming_segments.iter().any(|s| {
            s.from_lane == 1 && s.to_lane == 0 && s.is_merge_edge
        }));
        assert!(root_row.outgoing_segments.iter().any(|s| {
            s.from_lane == 2 && s.to_lane == 1
        }));
        // `p_side` (index 4) now sits cleanly on compacted lane 1, and `root0` (index 5) on lane 0!
        assert_eq!(layout.rows[4].node_lane, 1);
        assert_eq!(layout.rows[5].node_lane, 0);
    }

    #[test]
    fn test_truncated_parents_flag() {
        // Slice omits `c1`, while `c4` is a true root commit with no parents
        let commits = vec![
            make_commit("c3", &["c2", "f1"], 300),
            make_commit("f1", &["c1"], 200),
            make_commit("c2", &["c1"], 150),
            make_commit("c4_root", &[], 50),
        ];

        let layout = CommitGraphLayout::build(&commits, "");
        assert!(!layout.rows[0].has_truncated_parents);
        assert!(layout.rows[1].has_truncated_parents);
        assert!(layout.rows[2].has_truncated_parents);
        assert!(!layout.rows[3].has_truncated_parents);
    }

    #[test]
    fn test_build_with_precompiled_rules_matches_spec() {
        let mut c1 = make_commit("c1", &[], 100);
        c1.refs = vec![
            CommitRefBadge {
                name: "build-777".into(),
                full_ref: "refs/tags/build-777".into(),
                kind: RefBadgeKind::Tag,
            },
            CommitRefBadge {
                name: "2.1.0".into(),
                full_ref: "refs/tags/2.1.0".into(),
                kind: RefBadgeKind::Tag,
            },
        ];
        let spec = "build:refs/tags/build-(?<name>.*),version:refs/tags/\\d+\\.\\d+.*";
        let compiled = CompiledRefGroupRule::parse_and_compile_spec(spec);
        let l1 = CommitGraphLayout::build(&[c1.clone()], spec);
        let l2 = CommitGraphLayout::build_with_rules(&[c1], &compiled);
        assert_eq!(l1.rows[0].grouped_refs, l2.rows[0].grouped_refs);
        assert_eq!(l2.rows[0].grouped_refs.len(), 2);
    }

    #[test]
    fn test_sha256_64char_oids_and_unpushed_propagation() {
        let oid_parent = "a".repeat(64);
        let oid_child = "b".repeat(64);
        let mut child = make_commit(&oid_child, &[&oid_parent], 200);
        child.is_unpushed = true;
        let parent = make_commit(&oid_parent, &[], 100);
        let layout = CommitGraphLayout::build(&[child, parent], "");
        assert_eq!(layout.rows.len(), 2);
        assert!(layout.rows[0].is_unpushed);
        assert!(!layout.rows[1].is_unpushed);
        assert!(!layout.rows[0].has_truncated_parents);
    }

    #[test]
    fn test_non_topological_parent_above_commit_index_does_not_spawn_zombie_lane() {
        // Out-of-order slice where `parent_early` appears at index 0 BEFORE its child at index 1,
        // followed by unrelated linear commits `m3 -> m2 -> m1`.
        let commits = vec![
            make_commit("parent_early", &[], 500),
            make_commit("child_late", &["parent_early"], 400),
            make_commit("m3", &["m2"], 300),
            make_commit("m2", &["m1"], 200),
            make_commit("m1", &[], 100),
        ];
        let layout = CommitGraphLayout::build(&commits, "");
        assert_eq!(layout.rows.len(), 5);
        // After `child_late` (row 1), no zombie lane for `parent_early` may remain open!
        assert_eq!(layout.rows[2].node_lane, 0);
        assert_eq!(layout.rows[3].node_lane, 0);
        assert_eq!(layout.rows[4].node_lane, 0);
        assert_eq!(layout.max_lanes, 1);
    }
}
