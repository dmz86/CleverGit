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
    let mut file_to_commits: HashMap<&str, usize> = HashMap::new();
    let mut sets: HashMap<&str, HashSet<&str>> = HashMap::with_capacity(commit_oids.len());

    for oid in commit_oids {
        let mut set = HashSet::new();
        if let Some(files) = commit_files.get(oid) {
            for f in files {
                if set.insert(f.as_str()) {
                    *file_to_commits.entry(f.as_str()).or_insert(0) += 1;
                }
            }
        }
        sets.insert(oid.as_str(), set);
    }

    let anchor_set: Option<&HashSet<&str>> = anchor_oid.and_then(|a| sets.get(a));

    let mut out = HashMap::with_capacity(commit_oids.len());
    for oid in commit_oids {
        let is_anchor = anchor_oid == Some(oid.as_str());
        let my_files = sets.get(oid.as_str());
        let total_files = my_files.map_or(0, HashSet::len);

        let mut shared_files = Vec::new();
        let mut shared_with_anchor = 0usize;
        if let (Some(mine), Some(anchor)) = (my_files, anchor_set)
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

        // Count how many peers share at least one file with this commit (capped cleanly).
        let mut peer_count = 0usize;
        if let Some(mine) = my_files
            && !mine.is_empty()
        {
            let has_any_shared_file = mine
                .iter()
                .any(|f| file_to_commits.get(f).copied().unwrap_or(0) > 1);
            if has_any_shared_file {
                for other_oid in commit_oids {
                    if other_oid == oid {
                        continue;
                    }
                    if let Some(other_set) = sets.get(other_oid.as_str())
                        && mine.iter().any(|f| other_set.contains(f))
                    {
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
}
