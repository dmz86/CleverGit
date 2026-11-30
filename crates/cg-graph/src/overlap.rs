use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

/// Visual overlap summary for a commit row in the Commit Graph's "Overlap" column.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitOverlapInfo {
    /// True if this row is the currently selected anchor commit.
    pub is_anchor: bool,
    /// Number of files this commit shares with the selected anchor commit.
    pub shared_with_anchor: usize,
    /// Up to 8 shared file paths for hover tooltip clarity.
    pub shared_files: Vec<String>,
    /// Total number of distinct files touched by this commit.
    pub total_files: usize,
    /// Number of other visible commits in the loaded window that touch at least one file in common.
    pub overlapping_peer_commits: usize,
}

/// Compute SmartGit-style Commit Overlap metrics for each commit OID in `commit_oids`.
///
/// - `commit_files`: map from full commit OID -> list of file paths modified in that commit.
/// - `anchor_oid`: currently selected commit OID (if any); every other commit gets exact
///   `shared_with_anchor` and `shared_files` counts relative to the anchor so developers
///   can immediately spot squash/reorder/split candidates.
pub fn compute_commit_overlaps(
    commit_oids: &[String],
    commit_files: &HashMap<String, Vec<String>>,
    anchor_oid: Option<&str>,
) -> HashMap<String, CommitOverlapInfo> {
    let mut file_to_commit_indices: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut commit_unique_files: Vec<Vec<&str>> = Vec::with_capacity(commit_oids.len());
    let mut anchor_set: Option<HashSet<&str>> = None;

    for (idx, oid) in commit_oids.iter().enumerate() {
        let mut set = HashSet::new();
        let mut unique_files = Vec::new();
        if let Some(files) = commit_files.get(oid) {
            for f in files {
                if set.insert(f.as_str()) {
                    unique_files.push(f.as_str());
                    file_to_commit_indices
                        .entry(f.as_str())
                        .or_default()
                        .push(idx);
                }
            }
        }
        if anchor_oid == Some(oid.as_str()) && anchor_set.is_none() {
            anchor_set = Some(set);
        }
        commit_unique_files.push(unique_files);
    }

    if anchor_set.is_none()
        && let Some(a_oid) = anchor_oid
        && let Some(files) = commit_files.get(a_oid)
    {
        anchor_set = Some(files.iter().map(String::as_str).collect());
    }

    let mut seen_peer_stamp = vec![0u32; commit_oids.len()];
    let mut out = HashMap::with_capacity(commit_oids.len());

    for (idx, oid) in commit_oids.iter().enumerate() {
        let is_anchor = anchor_oid == Some(oid.as_str());
        let mine = &commit_unique_files[idx];
        let total_files = mine.len();

        let mut shared_files = Vec::new();
        let mut shared_with_anchor = 0usize;
        if let Some(ref anchor) = anchor_set
            && !is_anchor
        {
            for &f in mine {
                if anchor.contains(f) {
                    shared_with_anchor += 1;
                    if shared_files.len() < 8 {
                        shared_files.push(f.to_string());
                    }
                }
            }
            shared_files.sort();
        }

        let stamp = (idx + 1) as u32;
        let mut peer_count = 0usize;
        for &f in mine {
            if let Some(indices) = file_to_commit_indices.get(f)
                && indices.len() > 1
            {
                for &peer_idx in indices {
                    if peer_idx != idx
                        && commit_oids[peer_idx] != *oid
                        && seen_peer_stamp[peer_idx] != stamp
                    {
                        seen_peer_stamp[peer_idx] = stamp;
                        peer_count += 1;
                    }
                }
            }
        }

        out.insert(
            oid.clone(),
            CommitOverlapInfo {
                is_anchor,
                shared_with_anchor,
                shared_files,
                total_files,
                overlapping_peer_commits: peer_count,
            },
        );
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_commit_overlap_highlights_shared_files_with_anchor() {
        let oids = vec!["c1".into(), "c2".into(), "c3".into()];
        let mut files = HashMap::new();
        files.insert("c1".into(), vec!["src/a.rs".into(), "src/b.rs".into()]);
        files.insert("c2".into(), vec!["src/c.rs".into()]);
        files.insert("c3".into(), vec!["src/b.rs".into(), "README.md".into()]);

        let overlaps = compute_commit_overlaps(&oids, &files, Some("c1"));
        assert!(overlaps["c1"].is_anchor);
        assert_eq!(overlaps["c1"].overlapping_peer_commits, 1);
        assert_eq!(overlaps["c2"].shared_with_anchor, 0);
        assert_eq!(overlaps["c2"].overlapping_peer_commits, 0);
        assert_eq!(overlaps["c3"].shared_with_anchor, 1);
        assert_eq!(overlaps["c3"].shared_files, vec!["src/b.rs".to_string()]);
    }

    #[test]
    fn test_commit_overlap_inverted_index_deduplicates_multi_file_peers_linearly() {
        // c1 and c2 share TWO files (`x.rs` and `y.rs`); peer count must still be 1 (not 2),
        // and 1,500 disjoint commits must compute instantaneously.
        let mut oids: Vec<String> = (0..1500).map(|i| format!("commit_{i}")).collect();
        let mut files: HashMap<String, Vec<String>> = HashMap::new();
        for (i, oid) in oids.iter().enumerate() {
            files.insert(oid.clone(), vec![format!("pkg/mod_{i}.rs")]);
        }
        oids.push("peer_a".into());
        oids.push("peer_b".into());
        files.insert(
            "peer_a".into(),
            vec!["shared/x.rs".into(), "shared/y.rs".into(), "shared/x.rs".into()],
        );
        files.insert(
            "peer_b".into(),
            vec!["shared/x.rs".into(), "shared/y.rs".into()],
        );

        let overlaps = compute_commit_overlaps(&oids, &files, Some("peer_a"));
        assert_eq!(overlaps["peer_a"].total_files, 2);
        assert_eq!(overlaps["peer_a"].overlapping_peer_commits, 1);
        assert_eq!(overlaps["peer_b"].shared_with_anchor, 2);
        assert_eq!(overlaps["peer_b"].overlapping_peer_commits, 1);
        assert_eq!(overlaps["commit_0"].overlapping_peer_commits, 0);
    }
}
