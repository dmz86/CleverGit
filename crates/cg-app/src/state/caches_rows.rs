use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use cg_core::{I18n, RepositoryEntry};
use cg_diff::{BlameLineEntry, DeepGitOriginStep, FileDiffDocument};
use cg_git::RepositorySnapshot;

use super::caches::stable_hash;

#[derive(Debug, Clone)]
pub(crate) enum SidebarRepoRow {
    ActiveRepoRoot {
        repo_idx: usize,
        is_expanded: bool,
        is_selected: bool,
    },
    Directory {
        rel_path: String,
        display_name: String,
        depth: usize,
        is_dirty: bool,
        has_children: bool,
        is_expanded: bool,
        is_selected: bool,
    },
    InactiveRepo {
        repo_idx: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SidebarRepoKey {
    snapshot_gen: u64,
    repos_hash: u64,
    active_repo_hash: u64,
    expanded_repos_hash: u64,
    expanded_dirs_hash: u64,
    selected_dir_hash: u64,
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

fn hash_unordered_strs<'a>(iter: impl Iterator<Item = &'a str>) -> u64 {
    let mut acc = 0u64;
    let mut count = 0u64;
    for item in iter {
        acc = acc.wrapping_add(stable_hash(item).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        count += 1;
    }
    acc ^ count
}

impl CachedSidebarRepoRows {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ensure_updated(
        &mut self,
        snapshot_gen: u64,
        repositories: &[RepositoryEntry],
        active_repo: Option<&PathBuf>,
        snapshot: &RepositorySnapshot,
        expanded_repos: &HashSet<PathBuf>,
        expanded_dirs: &HashSet<String>,
        selected_dir: Option<&str>,
    ) {
        let mut repos_h = 0u64;
        for r in repositories {
            repos_h = repos_h
                .wrapping_mul(31)
                .wrapping_add(stable_hash(&r.path) ^ stable_hash(&r.name));
        }

        let key = SidebarRepoKey {
            snapshot_gen,
            repos_hash: repos_h,
            active_repo_hash: stable_hash(&active_repo),
            expanded_repos_hash: hash_unordered_paths(expanded_repos.iter()),
            expanded_dirs_hash: hash_unordered_strs(expanded_dirs.iter().map(String::as_str)),
            selected_dir_hash: stable_hash(&selected_dir),
        };
        if self.last_key.as_ref() == Some(&key) {
            return;
        }

        self.rows.clear();
        let dirty_dirs = collect_dirty_dirs(snapshot);
        let dirs_with_children = collect_parent_dirs(&snapshot.directories);

        for (repo_idx, entry) in repositories.iter().enumerate() {
            if active_repo == Some(&entry.path) {
                let repo_open = expanded_repos.contains(&entry.path);
                self.rows.push(SidebarRepoRow::ActiveRepoRoot {
                    repo_idx,
                    is_expanded: repo_open,
                    is_selected: selected_dir.is_none(),
                });
                if repo_open {
                    self.push_visible_dirs(
                        &snapshot.directories,
                        &dirty_dirs,
                        &dirs_with_children,
                        expanded_dirs,
                        selected_dir,
                    );
                }
            } else {
                self.rows.push(SidebarRepoRow::InactiveRepo { repo_idx });
            }
        }

        self.last_key = Some(key);
    }

    fn push_visible_dirs(
        &mut self,
        directories: &[String],
        dirty_dirs: &HashSet<String>,
        dirs_with_children: &HashSet<String>,
        expanded_dirs: &HashSet<String>,
        selected_dir: Option<&str>,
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
            let depth = dir.matches('/').count();
            let folder_name = dir.rsplit('/').next().unwrap_or(dir).to_string();
            self.rows.push(SidebarRepoRow::Directory {
                rel_path: dir.clone(),
                display_name: folder_name,
                depth,
                is_dirty: dirty_dirs.contains(dir),
                has_children: dirs_with_children.contains(dir),
                is_expanded: expanded_dirs.contains(dir),
                is_selected: selected_dir == Some(dir.as_str()),
            });
        }
    }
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

#[derive(Debug, Clone)]
pub(crate) enum SidebarBranchRow {
    SectionHeader {
        section_id: String,
        title: String,
        is_open: bool,
    },
    GroupHeader {
        group_key: String,
        label: String,
        is_open: bool,
        indent: f32,
    },
    LocalBranch {
        branch_idx: usize,
        short_name: String,
        indent: f32,
    },
    EmptyHint {
        text: String,
    },
    Stash {
        stash_idx: usize,
    },
    SaveStashButton,
    RemoteBranch {
        branch_idx: usize,
        short_name: String,
    },
    Tag {
        tag_idx: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SidebarBranchKey {
    snapshot_gen: u64,
    collapsed_hash: u64,
    lang_hash: u64,
    filter_hash: u64,
}

#[derive(Default)]
pub(crate) struct CachedSidebarBranchRows {
    last_key: Option<SidebarBranchKey>,
    pub(crate) filter_query: String,
    pub(crate) rows: Vec<SidebarBranchRow>,
}

impl CachedSidebarBranchRows {
    pub(crate) fn ensure_updated(
        &mut self,
        snapshot_gen: u64,
        snapshot: &RepositorySnapshot,
        collapsed_sections: &HashSet<String>,
        filter_query: &str,
        tr: &'static I18n,
    ) {
        let key = SidebarBranchKey {
            snapshot_gen,
            collapsed_hash: hash_unordered_strs(collapsed_sections.iter().map(String::as_str)),
            lang_hash: stable_hash(tr.tree_local_branches),
            filter_hash: stable_hash(filter_query),
        };
        if self.last_key.as_ref() == Some(&key) {
            return;
        }

        self.filter_query = filter_query.to_string();
        let q = filter_query.trim().to_lowercase();
        self.rows.clear();
        self.push_local_branch_rows(snapshot, collapsed_sections, &q, tr);
        self.push_stash_rows(snapshot, collapsed_sections, &q, tr);
        self.push_remote_and_tag_rows(snapshot, collapsed_sections, &q, tr);
        self.last_key = Some(key);
    }

    fn push_local_branch_rows(
        &mut self,
        snapshot: &RepositorySnapshot,
        collapsed_sections: &HashSet<String>,
        q: &str,
        tr: &'static I18n,
    ) {
        let sec_id = "sec_local".to_string();
        let filtering = !q.is_empty();
        let is_open = filtering || !collapsed_sections.contains(&sec_id);

        let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        let mut top_level = Vec::new();
        let mut match_count = 0usize;
        for (idx, br) in snapshot.branches_local.iter().enumerate() {
            if filtering && !br.name.to_lowercase().contains(q) {
                continue;
            }
            match_count += 1;
            if let Some((prefix, _)) = br.name.split_once('/') {
                groups.entry(format!("{prefix}/")).or_default().push(idx);
            } else {
                top_level.push(idx);
            }
        }

        let title = if filtering {
            format!(
                "{} ({}/{})",
                tr.tree_local_branches,
                match_count,
                snapshot.branches_local.len()
            )
        } else {
            format!("{} ({})", tr.tree_local_branches, snapshot.branches_local.len())
        };
        self.rows.push(SidebarBranchRow::SectionHeader {
            section_id: sec_id,
            title,
            is_open,
        });
        if !is_open {
            return;
        }
        for (group_name, indices) in groups {
            let g_key = format!("grp_local:{group_name}");
            let g_open = filtering || !collapsed_sections.contains(&g_key);
            self.rows.push(SidebarBranchRow::GroupHeader {
                group_key: g_key,
                label: group_name.clone(),
                is_open: g_open,
                indent: 14.0,
            });
            if g_open {
                for idx in indices {
                    let br = &snapshot.branches_local[idx];
                    let short = br
                        .name
                        .strip_prefix(&group_name)
                        .unwrap_or(&br.name)
                        .to_string();
                    self.rows.push(SidebarBranchRow::LocalBranch {
                        branch_idx: idx,
                        short_name: short,
                        indent: 26.0,
                    });
                }
            }
        }
        for idx in top_level {
            let name = snapshot.branches_local[idx].name.clone();
            self.rows.push(SidebarBranchRow::LocalBranch {
                branch_idx: idx,
                short_name: name,
                indent: 14.0,
            });
        }
    }

    fn push_stash_rows(
        &mut self,
        snapshot: &RepositorySnapshot,
        collapsed_sections: &HashSet<String>,
        q: &str,
        tr: &'static I18n,
    ) {
        let sec_id = "sec_stashes".to_string();
        let filtering = !q.is_empty();
        let matched: Vec<usize> = snapshot
            .stashes
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                !filtering
                    || s.message.to_lowercase().contains(q)
                    || s.selector.to_lowercase().contains(q)
            })
            .map(|(idx, _)| idx)
            .collect();
        let is_open = filtering || !collapsed_sections.contains(&sec_id);
        let title = if filtering {
            format!("{} ({}/{})", tr.tree_stashes, matched.len(), snapshot.stashes.len())
        } else {
            format!("{} ({})", tr.tree_stashes, snapshot.stashes.len())
        };
        self.rows.push(SidebarBranchRow::SectionHeader {
            section_id: sec_id,
            title,
            is_open,
        });
        if !is_open {
            return;
        }
        if matched.is_empty() {
            if !filtering {
                self.rows.push(SidebarBranchRow::EmptyHint {
                    text: tr.sb_no_local_stashes.to_string(),
                });
            }
        } else {
            for idx in matched {
                self.rows.push(SidebarBranchRow::Stash { stash_idx: idx });
            }
        }
        if !filtering {
            self.rows.push(SidebarBranchRow::SaveStashButton);
        }
    }

    fn push_remote_and_tag_rows(
        &mut self,
        snapshot: &RepositorySnapshot,
        collapsed_sections: &HashSet<String>,
        q: &str,
        tr: &'static I18n,
    ) {
        let remote_sec_id = "sec_remotes".to_string();
        let filtering = !q.is_empty();
        let remote_open = filtering || !collapsed_sections.contains(&remote_sec_id);
        let remote_url = snapshot
            .remotes
            .first()
            .map(|r| r.fetch_url.as_str())
            .unwrap_or("origin");
        let matched_remotes: Vec<usize> = snapshot
            .branches_remote
            .iter()
            .enumerate()
            .filter(|(_, br)| !filtering || br.name.to_lowercase().contains(q))
            .map(|(idx, _)| idx)
            .collect();
        let remote_title = if filtering {
            format!(
                "origin ({}/{}) - {}",
                matched_remotes.len(),
                snapshot.branches_remote.len(),
                remote_url
            )
        } else {
            format!(
                "origin ({}) - {}",
                snapshot.branches_remote.len(),
                remote_url
            )
        };
        self.rows.push(SidebarBranchRow::SectionHeader {
            section_id: remote_sec_id,
            title: remote_title,
            is_open: remote_open,
        });
        if remote_open {
            for idx in matched_remotes {
                let br = &snapshot.branches_remote[idx];
                let short = br
                    .name
                    .strip_prefix("origin/")
                    .unwrap_or(&br.name)
                    .to_string();
                self.rows.push(SidebarBranchRow::RemoteBranch {
                    branch_idx: idx,
                    short_name: short,
                });
            }
        }
        if !snapshot.tags.is_empty() {
            let tag_sec_id = "sec_tags".to_string();
            let tag_open = filtering || !collapsed_sections.contains(&tag_sec_id);
            let matched_tags: Vec<usize> = snapshot
                .tags
                .iter()
                .enumerate()
                .filter(|(_, t)| !filtering || t.name.to_lowercase().contains(q))
                .map(|(idx, _)| idx)
                .collect();
            let tag_title = if filtering {
                format!("{} ({}/{})", tr.tree_tags, matched_tags.len(), snapshot.tags.len())
            } else {
                format!("{} ({})", tr.tree_tags, snapshot.tags.len())
            };
            self.rows.push(SidebarBranchRow::SectionHeader {
                section_id: tag_sec_id,
                title: tag_title,
                is_open: tag_open,
            });
            if tag_open {
                for idx in matched_tags {
                    self.rows.push(SidebarBranchRow::Tag { tag_idx: idx });
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) enum PrefTreeRow {
    CategoryHeader {
        cat_id: &'static str,
        label: &'static str,
        is_expanded: bool,
    },
    PageLeaf {
        page_index: usize,
        title: &'static str,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PrefTreeKey {
    query_hash: u64,
    expanded_hash: u64,
    lang_hash: u64,
}

#[derive(Default)]
pub(crate) struct CachedPrefTreeRows {
    last_key: Option<PrefTreeKey>,
    pub(crate) rows: Vec<PrefTreeRow>,
}

pub(crate) type PrefTreeCategoryEntry = (
    &'static str,
    &'static str,
    Vec<(usize, &'static str, &'static str)>,
);

impl CachedPrefTreeRows {
    pub(crate) fn ensure_updated(
        &mut self,
        query_raw: &str,
        expanded_cats: &HashSet<String>,
        lang_code: &str,
        hierarchy: &[PrefTreeCategoryEntry],
    ) {
        let key = PrefTreeKey {
            query_hash: stable_hash(query_raw),
            expanded_hash: hash_unordered_strs(expanded_cats.iter().map(String::as_str)),
            lang_hash: stable_hash(lang_code),
        };
        if self.last_key.as_ref() == Some(&key) {
            return;
        }

        self.rows.clear();
        let q = query_raw.trim().to_ascii_lowercase();
        for (cat_id, cat_label, pages) in hierarchy {
            let matching: Vec<(usize, &'static str)> = pages
                .iter()
                .filter_map(|&(page_idx, title, keywords)| {
                    if q.is_empty()
                        || title.to_ascii_lowercase().contains(&q)
                        || cat_label.to_ascii_lowercase().contains(&q)
                        || keywords.to_ascii_lowercase().contains(&q)
                    {
                        Some((page_idx, title))
                    } else {
                        None
                    }
                })
                .collect();
            if matching.is_empty() {
                continue;
            }
            let is_expanded = !q.is_empty() || expanded_cats.contains(*cat_id);
            self.rows.push(PrefTreeRow::CategoryHeader {
                cat_id,
                label: cat_label,
                is_expanded,
            });
            if is_expanded {
                for (page_index, title) in matching {
                    self.rows.push(PrefTreeRow::PageLeaf { page_index, title });
                }
            }
        }

        self.last_key = Some(key);
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum UnifiedDiffRow {
    HunkHeader { hunk_idx: usize },
    Line { hunk_idx: usize, line_idx: usize },
}

#[derive(Default)]
pub(crate) struct CachedUnifiedDiffRows {
    last_diff_gen: Option<u64>,
    pub(crate) rows: Vec<UnifiedDiffRow>,
    pub(crate) max_line_w: f32,
}

impl CachedUnifiedDiffRows {
    pub(crate) fn ensure_updated(&mut self, diff: Option<&FileDiffDocument>, diff_gen: u64) {
        if self.last_diff_gen == Some(diff_gen) {
            return;
        }
        self.rows.clear();
        let mut max_chars = 0usize;
        if let Some(doc) = diff {
            for (h_idx, hunk) in doc.hunks.iter().enumerate() {
                max_chars = max_chars.max(hunk.header.chars().count());
                self.rows.push(UnifiedDiffRow::HunkHeader { hunk_idx: h_idx });
                for (l_idx, line) in hunk.lines.iter().enumerate() {
                    max_chars = max_chars.max(line.text.len().min(crate::syntax::MAX_RENDER_LINE_BYTES));
                    self.rows.push(UnifiedDiffRow::Line {
                        hunk_idx: h_idx,
                        line_idx: l_idx,
                    });
                }
            }
        }
        self.max_line_w = (150.0 + (max_chars.min(crate::syntax::MAX_RENDER_LINE_BYTES) as f32) * 7.6).max(320.0);
        self.last_diff_gen = Some(diff_gen);
    }
}

#[derive(Default)]
pub(crate) struct CachedOriginHeights {
    last_key: Option<(u64, u32)>,
    pub(crate) card_heights: Vec<f32>,
    pub(crate) prefix_offsets: Vec<f32>,
    pub(crate) total_height: f32,
}

impl CachedOriginHeights {
    pub(crate) fn ensure_updated(
        &mut self,
        steps: &[DeepGitOriginStep],
        deepgit_gen: u64,
        card_wrap_width: f32,
    ) {
        let width_bucket = (card_wrap_width.max(120.0) / 8.0) as u32;
        if self.last_key == Some((deepgit_gen, width_bucket)) {
            return;
        }
        self.card_heights.clear();
        self.prefix_offsets.clear();
        let mut cursor = 0.0f32;
        for step in steps {
            self.prefix_offsets.push(cursor);
            let excerpt_lines = step.diff_excerpt.lines().count().max(1);
            let wrap_w = (width_bucket as f32 * 8.0).max(120.0);
            let subject_lines = ((step.subject.chars().count() as f32 * 7.0) / wrap_w)
                .ceil()
                .max(1.0);
            let subject_extra = (subject_lines - 1.0) * 18.0;
            let card_h = 94.0 + subject_extra + (excerpt_lines as f32) * 16.0;
            self.card_heights.push(card_h);
            cursor += card_h + 6.0;
        }
        self.total_height = cursor;
        self.last_key = Some((deepgit_gen, width_bucket));
    }
}

#[derive(Default)]
pub(crate) struct CachedBlameMetrics {
    last_gen: Option<u64>,
    pub(crate) max_line_width: f32,
}

impl CachedBlameMetrics {
    pub(crate) fn ensure_updated(&mut self, entries: &[BlameLineEntry], deepgit_gen: u64) {
        if self.last_gen == Some(deepgit_gen) {
            return;
        }
        let max_chars = entries
            .iter()
            .map(|e| e.code.len().min(crate::syntax::MAX_RENDER_LINE_BYTES))
            .max()
            .unwrap_or(40);
        self.max_line_width = 480.0 + (max_chars as f32) * 7.4;
        self.last_gen = Some(deepgit_gen);
    }
}
