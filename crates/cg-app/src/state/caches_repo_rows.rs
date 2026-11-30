use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use cg_core::{RepoGroupMeta, RepositoryEntry};
use cg_git::{RepoQuickStatus, RepositorySnapshot};

use super::caches::stable_hash;
use super::caches_rows::hash_unordered_strs;

#[derive(Debug, Clone)]
pub(crate) enum SidebarRepoRow {
    GroupHeader {
        group_name: String,
        is_collapsed: bool,
        repo_count: usize,
        total_dirty: usize,
        total_ahead: usize,
        total_behind: usize,
        total_prs: usize,
    },
    UngroupedHeader {
        repo_count: usize,
        total_dirty: usize,
        total_ahead: usize,
        total_behind: usize,
        total_prs: usize,
    },
    ActiveRepoRoot {
        repo_idx: usize,
        indent_level: usize,
        is_expanded: bool,
        is_selected: bool,
    },
    Directory {
        rel_path: String,
        display_name: String,
        depth: usize,
        base_indent: f32,
        is_dirty: bool,
        has_children: bool,
        is_expanded: bool,
        is_selected: bool,
    },
    InactiveRepo {
        repo_idx: usize,
        indent_level: usize,
    },
}

#[derive(Default, Clone, Copy)]
pub(crate) struct RepoBadgeCounts {
    pub(crate) dirty: usize,
    pub(crate) ahead: usize,
    pub(crate) behind: usize,
    pub(crate) prs: usize,
    pub(crate) is_missing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SidebarRepoKey {
    snapshot_gen: u64,
    statuses_gen: u64,
    repos_hash: u64,
    groups_hash: u64,
    active_repo_hash: u64,
    expanded_repos_hash: u64,
    expanded_dirs_hash: u64,
    selected_dir_hash: u64,
    active_pr_count: usize,
}

#[derive(Default)]
pub(crate) struct CachedSidebarRepoRows {
    last_key: Option<SidebarRepoKey>,
    pub(crate) rows: Vec<SidebarRepoRow>,
}

fn hash_unordered_paths<'a>(iter: impl Iterator<Item = &'a PathBuf>) -> u64 {
    let mut acc = 0u64;
    let mut count = 0u64;
    for item in iter {
        acc = acc.wrapping_add(stable_hash(item).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        count += 1;
    }
    acc ^ count
}

pub(crate) fn normalized_group_name(group: Option<&str>) -> Option<String> {
    group
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub(crate) fn paths_refer_to_same_repo(a: &std::path::Path, b: &std::path::Path) -> bool {
    if a == b {
        return true;
    }
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

pub(crate) fn lookup_repo_map<'a, V>(
    map: &'a HashMap<PathBuf, V>,
    path: &std::path::Path,
) -> Option<&'a V> {
    if let Some(v) = map.get(path) {
        return Some(v);
    }
    if let Ok(canon) = path.canonicalize()
        && let Some(v) = map.get(&canon)
    {
        return Some(v);
    }
    map.iter()
        .find(|(k, _)| paths_refer_to_same_repo(k, path))
        .map(|(_, v)| v)
}

pub(crate) fn repo_badge_counts(
    entry: &RepositoryEntry,
    active_repo: Option<&PathBuf>,
    snapshot: &RepositorySnapshot,
    repo_statuses: &HashMap<PathBuf, RepoQuickStatus>,
    repo_pr_counts: &HashMap<PathBuf, usize>,
    active_pr_count: usize,
) -> RepoBadgeCounts {
    if active_repo.is_some_and(|a| paths_refer_to_same_repo(a, &entry.path)) {
        let prs = if active_pr_count > 0 {
            active_pr_count
        } else {
            lookup_repo_map(repo_pr_counts, &entry.path)
                .copied()
                .unwrap_or(0)
        };
        RepoBadgeCounts {
            dirty: snapshot
                .files
                .iter()
                .filter(|f| f.is_unstaged() || f.is_staged() || f.is_conflicted)
                .count(),
            ahead: snapshot.ahead,
            behind: snapshot.behind,
            prs,
            is_missing: !entry.path.is_dir(),
        }
    } else if let Some(qs) = lookup_repo_map(repo_statuses, &entry.path) {
        RepoBadgeCounts {
            dirty: qs.dirty_count,
            ahead: qs.ahead,
            behind: qs.behind,
            prs: lookup_repo_map(repo_pr_counts, &entry.path)
                .copied()
                .unwrap_or(0),
            is_missing: qs.is_missing || !entry.path.is_dir(),
        }
    } else {
        RepoBadgeCounts {
            prs: lookup_repo_map(repo_pr_counts, &entry.path)
                .copied()
                .unwrap_or(0),
            is_missing: !entry.path.is_dir(),
            ..Default::default()
        }
    }
}

fn aggregate_group_badges(
    indices: &[usize],
    repositories: &[RepositoryEntry],
    active_repo: Option<&PathBuf>,
    snapshot: &RepositorySnapshot,
    repo_statuses: &HashMap<PathBuf, RepoQuickStatus>,
    repo_pr_counts: &HashMap<PathBuf, usize>,
    active_pr_count: usize,
) -> (usize, usize, usize, usize) {
    let (mut dirty, mut ahead, mut behind, mut prs) = (0, 0, 0, 0);
    for &idx in indices {
        let b = repo_badge_counts(
            &repositories[idx],
            active_repo,
            snapshot,
            repo_statuses,
            repo_pr_counts,
            active_pr_count,
        );
        dirty += b.dirty;
        ahead += b.ahead;
        behind += b.behind;
        prs += b.prs;
    }
    (dirty, ahead, behind, prs)
}

fn collect_dirty_dirs(snapshot: &RepositorySnapshot) -> HashSet<String> {
    let mut dirty_dirs = HashSet::new();
    for f in &snapshot.files {
        if f.is_unstaged() || f.is_staged() {
            let mut cur = f.path.as_str();
            while let Some((p, _)) = cur.rsplit_once('/') {
                dirty_dirs.insert(p.to_string());
                cur = p;
            }
        }
    }
    dirty_dirs
}

fn collect_parent_dirs(directories: &[String]) -> HashSet<String> {
    let mut out = HashSet::new();
    for d in directories {
        if let Some((parent, _)) = d.rsplit_once('/') {
            out.insert(parent.to_string());
        }
    }
    out
}

impl CachedSidebarRepoRows {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ensure_updated(
        &mut self,
        snapshot_gen: u64,
        statuses_gen: u64,
        repositories: &[RepositoryEntry],
        repo_groups: &[RepoGroupMeta],
        active_repo: Option<&PathBuf>,
        snapshot: &RepositorySnapshot,
        repo_statuses: &HashMap<PathBuf, RepoQuickStatus>,
        repo_pr_counts: &HashMap<PathBuf, usize>,
        active_pr_count: usize,
        expanded_repos: &HashSet<PathBuf>,
        expanded_dirs: &HashSet<String>,
        selected_dir: Option<&str>,
    ) {
        let repos_h = repositories.iter().fold(0u64, |acc, r| {
            acc.wrapping_mul(31)
                .wrapping_add(stable_hash(&r.path) ^ stable_hash(&r.name) ^ stable_hash(&r.group))
        });
        let groups_h = repo_groups.iter().fold(0u64, |acc, g| {
            acc.wrapping_mul(31)
                .wrapping_add(stable_hash(&g.name) ^ u64::from(g.collapsed))
        });
        let key = SidebarRepoKey {
            snapshot_gen,
            statuses_gen,
            repos_hash: repos_h,
            groups_hash: groups_h,
            active_repo_hash: stable_hash(&active_repo),
            expanded_repos_hash: hash_unordered_paths(expanded_repos.iter()),
            expanded_dirs_hash: hash_unordered_strs(expanded_dirs.iter().map(String::as_str)),
            selected_dir_hash: stable_hash(&selected_dir),
            active_pr_count,
        };
        if self.last_key.as_ref() == Some(&key) {
            return;
        }
        self.rows.clear();
        let dirty_dirs = collect_dirty_dirs(snapshot);
        let dirs_with_children = collect_parent_dirs(&snapshot.directories);
        let unique_indices = deduplicate_repo_indices(repositories);
        let ordered_groups = collect_ordered_groups(repo_groups, repositories, &unique_indices);

        if ordered_groups.is_empty() {
            for idx in unique_indices {
                self.push_repo_and_dirs(
                    idx,
                    0,
                    &repositories[idx],
                    active_repo,
                    snapshot,
                    &dirty_dirs,
                    &dirs_with_children,
                    expanded_repos,
                    expanded_dirs,
                    selected_dir,
                );
            }
        } else {
            self.push_grouped_sections(
                &unique_indices,
                &ordered_groups,
                repositories,
                repo_groups,
                active_repo,
                snapshot,
                repo_statuses,
                repo_pr_counts,
                active_pr_count,
                &dirty_dirs,
                &dirs_with_children,
                expanded_repos,
                expanded_dirs,
                selected_dir,
            );
        }
        self.last_key = Some(key);
    }

    #[allow(clippy::too_many_arguments)]
    fn push_grouped_sections(
        &mut self,
        unique_indices: &[usize],
        ordered_groups: &[String],
        repositories: &[RepositoryEntry],
        repo_groups: &[RepoGroupMeta],
        active_repo: Option<&PathBuf>,
        snapshot: &RepositorySnapshot,
        repo_statuses: &HashMap<PathBuf, RepoQuickStatus>,
        repo_pr_counts: &HashMap<PathBuf, usize>,
        active_pr_count: usize,
        dirty_dirs: &HashSet<String>,
        dirs_with_children: &HashSet<String>,
        expanded_repos: &HashSet<PathBuf>,
        expanded_dirs: &HashSet<String>,
        selected_dir: Option<&str>,
    ) {
        for group_name in ordered_groups {
            let members: Vec<usize> = unique_indices
                .iter()
                .copied()
                .filter(|&i| {
                    normalized_group_name(repositories[i].group.as_deref()).as_deref()
                        == Some(group_name.as_str())
                })
                .collect();
            let (total_dirty, total_ahead, total_behind, total_prs) = aggregate_group_badges(
                &members,
                repositories,
                active_repo,
                snapshot,
                repo_statuses,
                repo_pr_counts,
                active_pr_count,
            );
            let is_collapsed = repo_groups
                .iter()
                .find(|g| g.name.trim() == group_name.as_str())
                .is_some_and(|g| g.collapsed);
            self.rows.push(SidebarRepoRow::GroupHeader {
                group_name: group_name.clone(),
                is_collapsed,
                repo_count: members.len(),
                total_dirty,
                total_ahead,
                total_behind,
                total_prs,
            });
            if !is_collapsed {
                for idx in members {
                    self.push_repo_and_dirs(
                        idx, 1, &repositories[idx], active_repo, snapshot, dirty_dirs,
                        dirs_with_children, expanded_repos, expanded_dirs, selected_dir,
                    );
                }
            }
        }
        let ungrouped: Vec<usize> = unique_indices
            .iter()
            .copied()
            .filter(|&i| normalized_group_name(repositories[i].group.as_deref()).is_none())
            .collect();
        if !ungrouped.is_empty() {
            let (total_dirty, total_ahead, total_behind, total_prs) = aggregate_group_badges(
                &ungrouped, repositories, active_repo, snapshot, repo_statuses,
                repo_pr_counts, active_pr_count,
            );
            self.rows.push(SidebarRepoRow::UngroupedHeader {
                repo_count: ungrouped.len(),
                total_dirty,
                total_ahead,
                total_behind,
                total_prs,
            });
            for idx in ungrouped {
                self.push_repo_and_dirs(
                    idx, 1, &repositories[idx], active_repo, snapshot, dirty_dirs,
                    dirs_with_children, expanded_repos, expanded_dirs, selected_dir,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_repo_and_dirs(
        &mut self,
        repo_idx: usize,
        indent_level: usize,
        entry: &RepositoryEntry,
        active_repo: Option<&PathBuf>,
        snapshot: &RepositorySnapshot,
        dirty_dirs: &HashSet<String>,
        dirs_with_children: &HashSet<String>,
        expanded_repos: &HashSet<PathBuf>,
        expanded_dirs: &HashSet<String>,
        selected_dir: Option<&str>,
    ) {
        if active_repo.is_some_and(|a| paths_refer_to_same_repo(a, &entry.path)) {
            let repo_open = expanded_repos
                .iter()
                .any(|p| paths_refer_to_same_repo(p, &entry.path));
            self.rows.push(SidebarRepoRow::ActiveRepoRoot {
                repo_idx,
                indent_level,
                is_expanded: repo_open,
                is_selected: selected_dir.is_none(),
            });
            if repo_open {
                let base_indent = (indent_level as f32) * 12.0;
                self.push_visible_dirs(
                    &snapshot.directories, dirty_dirs, dirs_with_children,
                    expanded_dirs, selected_dir, base_indent,
                );
            }
        } else {
            self.rows.push(SidebarRepoRow::InactiveRepo { repo_idx, indent_level });
        }
    }

    fn push_visible_dirs(
        &mut self,
        directories: &[String],
        dirty_dirs: &HashSet<String>,
        dirs_with_children: &HashSet<String>,
        expanded_dirs: &HashSet<String>,
        selected_dir: Option<&str>,
        base_indent: f32,
    ) {
        for dir in directories {
            let mut all_ancestors_open = true;
            let mut scan = dir.as_str();
            while let Some((parent, _)) = scan.rsplit_once('/') {
                if !expanded_dirs.contains(parent) {
                    all_ancestors_open = false;
                    break;
                }
                scan = parent;
            }
            if !all_ancestors_open {
                continue;
            }
            self.rows.push(SidebarRepoRow::Directory {
                rel_path: dir.clone(),
                display_name: dir.rsplit('/').next().unwrap_or(dir).to_string(),
                depth: dir.matches('/').count(),
                base_indent,
                is_dirty: dirty_dirs.contains(dir),
                has_children: dirs_with_children.contains(dir),
                is_expanded: expanded_dirs.contains(dir),
                is_selected: selected_dir == Some(dir.as_str()),
            });
        }
    }
}

fn deduplicate_repo_indices(repositories: &[RepositoryEntry]) -> Vec<usize> {
    let mut seen_paths = HashSet::new();
    let mut out = Vec::with_capacity(repositories.len());
    for (idx, entry) in repositories.iter().enumerate() {
        let canon = entry.path.canonicalize().unwrap_or_else(|_| entry.path.clone());
        if seen_paths.insert(canon) {
            out.push(idx);
        }
    }
    out
}

fn collect_ordered_groups(
    repo_groups: &[RepoGroupMeta],
    repositories: &[RepositoryEntry],
    unique_indices: &[usize],
) -> Vec<String> {
    let mut out = Vec::new();
    for g in repo_groups {
        if let Some(clean) = normalized_group_name(Some(&g.name))
            && !out.iter().any(|x| x == &clean)
        {
            out.push(clean);
        }
    }
    for &idx in unique_indices {
        if let Some(clean) = normalized_group_name(repositories[idx].group.as_deref())
            && !out.iter().any(|x| x == &clean)
        {
            out.push(clean);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_repo_rows_deduplicates_paths_and_aggregates_group_badges() {
        let tmp = tempfile::TempDir::new().expect("tmp");
        let repo_a = tmp.path().join("repo-a");
        std::fs::create_dir_all(&repo_a).expect("mkdir");
        let missing = tmp.path().join("missing-repo");

        let repos = vec![
            RepositoryEntry {
                name: "repo-a".to_string(),
                path: repo_a.clone(),
                group: Some("Backend".to_string()),
                favorite: false,
            },
            RepositoryEntry {
                name: "repo-a-dup".to_string(),
                path: repo_a.clone(),
                group: Some("Backend".to_string()),
                favorite: false,
            },
            RepositoryEntry {
                name: "missing".to_string(),
                path: missing.clone(),
                group: Some("Backend".to_string()),
                favorite: false,
            },
        ];
        let groups = vec![RepoGroupMeta {
            name: "Backend".to_string(),
            collapsed: false,
        }];
        let mut statuses = HashMap::new();
        statuses.insert(
            repo_a.clone(),
            RepoQuickStatus {
                head_branch: "main".to_string(),
                dirty_count: 2,
                ahead: 1,
                behind: 3,
                is_missing: false,
            },
        );
        statuses.insert(
            missing,
            RepoQuickStatus {
                head_branch: String::new(),
                dirty_count: 0,
                ahead: 0,
                behind: 0,
                is_missing: true,
            },
        );
        let mut pr_counts = HashMap::new();
        pr_counts.insert(repo_a, 4);

        let mut cache = CachedSidebarRepoRows::default();
        cache.ensure_updated(
            1,
            1,
            &repos,
            &groups,
            None,
            &RepositorySnapshot::default(),
            &statuses,
            &pr_counts,
            0,
            &HashSet::new(),
            &HashSet::new(),
            None,
        );

        assert_eq!(cache.rows.len(), 3);
        match &cache.rows[0] {
            SidebarRepoRow::GroupHeader {
                group_name,
                repo_count,
                total_dirty,
                total_ahead,
                total_behind,
                total_prs,
                ..
            } => {
                assert_eq!(group_name, "Backend");
                assert_eq!(*repo_count, 2);
                assert_eq!(*total_dirty, 2);
                assert_eq!(*total_ahead, 1);
                assert_eq!(*total_behind, 3);
                assert_eq!(*total_prs, 4);
            }
            other => panic!("expected GroupHeader, got {other:?}"),
        }
    }

    #[test]
    fn symlink_first_active_repo_resolves_as_active_root_and_single_counts_mm_dirty() {
        use cg_git::{FileChangeKind, FileStatusEntry};

        let tmp = tempfile::TempDir::new().expect("tmp");
        let canonical_repo = tmp.path().join("canonical-repo");
        std::fs::create_dir_all(&canonical_repo).expect("mkdir");
        let link_repo = tmp.path().join("link-repo");
        #[cfg(unix)]
        let repos_input = if std::os::unix::fs::symlink(&canonical_repo, &link_repo).is_ok() {
            vec![
                RepositoryEntry {
                    name: "link".to_string(),
                    path: link_repo.clone(),
                    group: None,
                    favorite: false,
                },
                RepositoryEntry {
                    name: "canon".to_string(),
                    path: canonical_repo.clone(),
                    group: None,
                    favorite: false,
                },
            ]
        } else {
            vec![RepositoryEntry {
                name: "canon".to_string(),
                path: canonical_repo.clone(),
                group: None,
                favorite: false,
            }]
        };
        #[cfg(not(unix))]
        let repos_input = vec![RepositoryEntry {
            name: "canon".to_string(),
            path: canonical_repo.clone(),
            group: None,
            favorite: false,
        }];

        let snapshot = RepositorySnapshot {
            files: vec![
                // MM file: both staged and unstaged -> must count once, not twice
                FileStatusEntry {
                    path: "both.rs".to_string(),
                    orig_path: None,
                    index_status: FileChangeKind::Modified,
                    worktree_status: FileChangeKind::Modified,
                    is_conflicted: false,
                    is_submodule: false,
                },
                FileStatusEntry {
                    path: "staged.rs".to_string(),
                    orig_path: None,
                    index_status: FileChangeKind::Added,
                    worktree_status: FileChangeKind::Clean,
                    is_conflicted: false,
                    is_submodule: false,
                },
                FileStatusEntry {
                    path: "untracked.rs".to_string(),
                    orig_path: None,
                    index_status: FileChangeKind::Untracked,
                    worktree_status: FileChangeKind::Untracked,
                    is_conflicted: false,
                    is_submodule: false,
                },
            ],
            ..Default::default()
        };

        let mut cache = CachedSidebarRepoRows::default();
        cache.ensure_updated(
            1,
            1,
            &repos_input,
            &[],
            Some(&canonical_repo),
            &snapshot,
            &HashMap::new(),
            &HashMap::new(),
            0,
            &HashSet::new(),
            &HashSet::new(),
            None,
        );
        assert!(matches!(
            cache.rows.first(),
            Some(SidebarRepoRow::ActiveRepoRoot { .. })
        ));
        let counts = repo_badge_counts(
            &repos_input[0],
            Some(&canonical_repo),
            &snapshot,
            &HashMap::new(),
            &HashMap::new(),
            0,
        );
        assert_eq!(counts.dirty, 3);
    }
}
