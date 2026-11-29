use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use cg_core::{CompiledFileFilter, CompiledRefGroupRule, FileFilterConfig};
use cg_git::{CommitNode, FileChangeKind, FileStatusEntry};
use cg_providers::RemoteRepositoryItem;

use super::caches::stable_hash;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum FileSortColumn {
    Name,
    State,
    RelativeDir,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct FileSortSpec {
    pub(crate) column: FileSortColumn,
    pub(crate) ascending: bool,
}

impl Default for FileSortSpec {
    fn default() -> Self {
        Self {
            column: FileSortColumn::State,
            ascending: true,
        }
    }
}

impl FileSortSpec {
    pub(crate) fn toggle(&mut self, column: FileSortColumn) {
        if self.column == column {
            self.ascending = !self.ascending;
        } else {
            self.column = column;
            self.ascending = true;
        }
    }
}

fn cmp_str_ci(a: &str, b: &str) -> Ordering {
    let mut ia = a.chars().flat_map(char::to_lowercase);
    let mut ib = b.chars().flat_map(char::to_lowercase);
    loop {
        match (ia.next(), ib.next()) {
            (Some(ca), Some(cb)) => {
                let ord = ca.cmp(&cb);
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(_), None) => return Ordering::Greater,
            (None, Some(_)) => return Ordering::Less,
            (None, None) => return a.cmp(b),
        }
    }
}

fn file_state_rank(f: &FileStatusEntry, is_staged_table: bool) -> u8 {
    if f.is_conflicted {
        return 0;
    }
    if is_staged_table {
        match f.index_status {
            FileChangeKind::Conflicted => 0,
            FileChangeKind::Added => 1,
            FileChangeKind::Modified => 2,
            FileChangeKind::Deleted => 3,
            FileChangeKind::Renamed => 4,
            FileChangeKind::Copied => 5,
            _ => 6,
        }
    } else if f.is_unchanged() {
        9
    } else {
        match f.worktree_status {
            FileChangeKind::Conflicted => 0,
            FileChangeKind::Modified => 1,
            FileChangeKind::Added => 2,
            FileChangeKind::Deleted => 3,
            FileChangeKind::Renamed => 4,
            FileChangeKind::Copied => 5,
            FileChangeKind::Untracked => 6,
            FileChangeKind::Clean if f.is_staged() => 7,
            FileChangeKind::Ignored => 8,
            FileChangeKind::Clean => 9,
        }
    }
}

pub(crate) fn compare_file_entries(
    a: &FileStatusEntry,
    b: &FileStatusEntry,
    is_staged_table: bool,
    sort: FileSortSpec,
) -> Ordering {
    let primary = match sort.column {
        FileSortColumn::Name => cmp_str_ci(a.file_name(), b.file_name()),
        FileSortColumn::State => {
            file_state_rank(a, is_staged_table).cmp(&file_state_rank(b, is_staged_table))
        }
        FileSortColumn::RelativeDir => cmp_str_ci(a.relative_dir(), b.relative_dir()),
    };
    let ordered = if sort.ascending {
        primary
    } else {
        primary.reverse()
    };
    ordered
        .then_with(|| cmp_str_ci(a.file_name(), b.file_name()))
        .then_with(|| cmp_str_ci(a.relative_dir(), b.relative_dir()))
        .then_with(|| a.path.cmp(&b.path))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileFilterCacheKey {
    snapshot_gen: u64,
    query_hash: u64,
    use_regex: bool,
    selected_dir_hash: u64,
    recursive: bool,
    show_modified: bool,
    show_staged: bool,
    show_unchanged: bool,
    show_untracked: bool,
    split_staged_table: bool,
    wt_sort: FileSortSpec,
    staged_sort: FileSortSpec,
}

/// Memoized compiled file filter + precomputed index lists into `snapshot.files`.
pub(crate) struct CachedFileFilter {
    last_key: Option<FileFilterCacheKey>,
    compiled: CompiledFileFilter,
    pub(crate) wt_indices: Vec<usize>,
    pub(crate) staged_indices: Vec<usize>,
    pub(crate) combined_indices: Vec<usize>,
}

impl Default for CachedFileFilter {
    fn default() -> Self {
        Self {
            last_key: None,
            compiled: CompiledFileFilter::compile("", false),
            wt_indices: Vec::new(),
            staged_indices: Vec::new(),
            combined_indices: Vec::new(),
        }
    }
}

impl CachedFileFilter {
    pub(crate) fn ensure_updated(
        &mut self,
        files: &[FileStatusEntry],
        selected_dir: Option<&str>,
        cfg: &FileFilterConfig,
        snapshot_gen: u64,
        wt_sort: FileSortSpec,
        staged_sort: FileSortSpec,
    ) {
        let key = FileFilterCacheKey {
            snapshot_gen,
            query_hash: stable_hash(&cfg.search_query),
            use_regex: cfg.use_regex,
            selected_dir_hash: stable_hash(&selected_dir),
            recursive: cfg.recursive,
            show_modified: cfg.show_modified,
            show_staged: cfg.show_staged,
            show_unchanged: cfg.show_unchanged,
            show_untracked: cfg.show_untracked,
            split_staged_table: cfg.split_staged_table,
            wt_sort,
            staged_sort,
        };
        if self.last_key.as_ref() == Some(&key) {
            return;
        }

        self.compiled = cfg.compile_matcher();
        self.wt_indices.clear();
        self.staged_indices.clear();
        self.combined_indices.clear();

        let dir_prefix = selected_dir.map(|d| format!("{d}/"));
        for (idx, f) in files.iter().enumerate() {
            if let Some(sel_dir) = selected_dir {
                let rel = f.relative_dir();
                if cfg.recursive {
                    let prefix_match = dir_prefix
                        .as_ref()
                        .is_some_and(|pfx| rel.starts_with(pfx.as_str()));
                    if rel != sel_dir && !prefix_match {
                        continue;
                    }
                } else if rel != sel_dir {
                    continue;
                }
            }
            if !self.compiled.matches(&f.path) {
                continue;
            }

            if f.is_staged() && cfg.show_staged {
                self.staged_indices.push(idx);
            }

            let is_mod = f.is_unstaged() && f.worktree_status != FileChangeKind::Untracked;
            let is_untrk = f.worktree_status == FileChangeKind::Untracked;
            let is_unch = f.is_unchanged();
            if (is_mod && cfg.show_modified)
                || (is_untrk && cfg.show_untracked)
                || (is_unch && cfg.show_unchanged)
            {
                self.wt_indices.push(idx);
            }
        }

        self.wt_indices
            .sort_by(|&a, &b| compare_file_entries(&files[a], &files[b], false, wt_sort));
        self.staged_indices
            .sort_by(|&a, &b| compare_file_entries(&files[a], &files[b], true, staged_sort));

        if !cfg.split_staged_table {
            self.combined_indices = self.wt_indices.clone();
            let seen: HashSet<usize> = self.wt_indices.iter().copied().collect();
            for &s_idx in &self.staged_indices {
                if !seen.contains(&s_idx) {
                    self.combined_indices.push(s_idx);
                }
            }
            self.combined_indices
                .sort_by(|&a, &b| compare_file_entries(&files[a], &files[b], false, wt_sort));
        }

        self.last_key = Some(key);
    }

    pub(crate) fn is_valid_regex(&self) -> bool {
        self.compiled.is_valid_regex()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LogFilterCacheKey {
    snapshot_gen: u64,
    query_hash: u64,
}

#[derive(Default)]
pub(crate) struct CachedLogFilter {
    last_key: Option<LogFilterCacheKey>,
    pub(crate) filtered_commit_indices: Vec<usize>,
    pub(crate) commit_oid_to_index: HashMap<String, usize>,
    pub(crate) regex_valid: bool,
}

impl CachedLogFilter {
    pub(crate) fn ensure_updated(
        &mut self,
        commits: &[CommitNode],
        raw_query: &str,
        snapshot_gen: u64,
    ) {
        let key = LogFilterCacheKey {
            snapshot_gen,
            query_hash: stable_hash(raw_query),
        };
        if self.last_key.as_ref() == Some(&key) {
            return;
        }

        self.filtered_commit_indices.clear();
        self.commit_oid_to_index.clear();
        self.regex_valid = true;

        for (idx, c) in commits.iter().enumerate() {
            self.commit_oid_to_index.insert(c.oid.clone(), idx);
        }

        let trimmed = raw_query.trim();
        if trimmed.is_empty() {
            self.filtered_commit_indices.extend(0..commits.len());
            self.last_key = Some(key);
            return;
        }

        if let Some(pat) = trimmed.strip_prefix("regex:") {
            let compiled = CompiledFileFilter::compile(pat.trim(), true);
            if compiled.is_valid_regex() {
                for (idx, commit) in commits.iter().enumerate() {
                    if compiled.matches(&commit.subject)
                        || compiled.matches(&commit.author_name)
                        || compiled.matches(&commit.oid)
                        || commit.refs.iter().any(|r| compiled.matches(&r.name))
                    {
                        self.filtered_commit_indices.push(idx);
                    }
                }
                self.last_key = Some(key);
                return;
            }
            self.regex_valid = false;
        }

        let q = trimmed.to_lowercase();
        for (idx, commit) in commits.iter().enumerate() {
            let matches_subject = commit.subject.to_lowercase().contains(&q);
            let matches_author = commit.author_name.to_lowercase().contains(&q);
            let matches_oid = commit.oid.to_lowercase().contains(&q);
            let matches_ref = commit.refs.iter().any(|r| r.name.to_lowercase().contains(&q));
            if matches_subject || matches_author || matches_oid || matches_ref {
                self.filtered_commit_indices.push(idx);
            }
        }

        self.last_key = Some(key);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CloneRepoFilterKey {
    repos_gen: u64,
    search_hash: u64,
    vis_filter_tag: u8,
}

#[derive(Default)]
pub(crate) struct CachedCloneRepoFilter {
    last_key: Option<CloneRepoFilterKey>,
    pub(crate) filtered_indices: Vec<usize>,
}

impl CachedCloneRepoFilter {
    pub(crate) fn ensure_updated(
        &mut self,
        repos: &[RemoteRepositoryItem],
        search: &str,
        vis_filter_tag: u8,
        repos_gen: u64,
    ) {
        let key = CloneRepoFilterKey {
            repos_gen,
            search_hash: stable_hash(search),
            vis_filter_tag,
        };
        if self.last_key.as_ref() == Some(&key) {
            return;
        }

        self.filtered_indices.clear();
        let q = search.trim().to_lowercase();
        for (idx, r) in repos.iter().enumerate() {
            let vis_ok = match vis_filter_tag {
                1 => r.private,
                2 => !r.private,
                _ => true,
            };
            if !vis_ok {
                continue;
            }
            if q.is_empty()
                || r.full_name.to_lowercase().contains(&q)
                || r.description.to_lowercase().contains(&q)
                || r.language.to_lowercase().contains(&q)
            {
                self.filtered_indices.push(idx);
            }
        }

        self.last_key = Some(key);
    }
}

#[derive(Default)]
pub(crate) struct CachedConflictFilePicker {
    last_key: Option<(u64, u64)>,
    pub(crate) candidates: Vec<(String, String)>,
}

impl CachedConflictFilePicker {
    pub(crate) fn ensure_updated(
        &mut self,
        files: &[FileStatusEntry],
        snapshot_gen: u64,
        tr: &'static cg_core::I18n,
    ) {
        let key = (snapshot_gen, stable_hash(tr.cs_tag_conflict));
        if self.last_key == Some(key) {
            return;
        }
        self.candidates.clear();
        self.candidates.reserve(files.len());
        for f in files {
            let tag = if f.is_conflicted {
                tr.cs_tag_conflict
            } else if f.is_unstaged() && f.is_staged() {
                tr.cs_tag_staged_modified
            } else if f.is_unstaged() {
                tr.cs_tag_modified
            } else if f.is_staged() {
                tr.cs_tag_staged
            } else {
                ""
            };
            self.candidates
                .push((f.path.clone(), format!("{}{tag}", f.path)));
        }
        self.last_key = Some(key);
    }
}

#[derive(Default)]
pub(crate) struct CachedRefGroupSpec {
    last_spec_hash: Option<u64>,
    pub(crate) rules: Vec<CompiledRefGroupRule>,
}

impl CachedRefGroupSpec {
    pub(crate) fn get_or_compile(&mut self, spec: &str) -> &[CompiledRefGroupRule] {
        let h = stable_hash(spec);
        if self.last_spec_hash != Some(h) {
            self.rules = CompiledRefGroupRule::parse_and_compile_spec(spec);
            self.last_spec_hash = Some(h);
        }
        &self.rules
    }
}
