use cg_core::FileFilterConfig;
use cg_diff::{DeepGitConfidence, DeepGitMatchKind, DeepGitOriginStep};
use cg_git::{CommitNode, CommitRefBadge, FileChangeKind, FileContent, FileStatusEntry};
use cg_providers::HostingProviderKind;
use cg_providers::RemoteRepositoryItem;
use eframe::egui::{FontId, text::LayoutJob};

use super::caches::*;

fn sample_file(path: &str, idx: FileChangeKind, wt: FileChangeKind) -> FileStatusEntry {
    FileStatusEntry {
        path: path.to_string(),
        orig_path: None,
        index_status: idx,
        worktree_status: wt,
        is_conflicted: false,
        is_submodule: false,
    }
}

#[test]
fn test_cached_file_filter_memoization_and_invalid_regex() {
    let mut cache = CachedFileFilter::default();
    let files = vec![
        sample_file("src/main.rs", FileChangeKind::Clean, FileChangeKind::Modified),
        sample_file("src/staged.rs", FileChangeKind::Added, FileChangeKind::Clean),
        sample_file("README.md", FileChangeKind::Clean, FileChangeKind::Untracked),
    ];
    let mut cfg = FileFilterConfig {
        show_modified: true,
        show_staged: true,
        show_untracked: true,
        split_staged_table: true,
        search_query: "[invalid".to_string(),
        use_regex: true,
        ..FileFilterConfig::default()
    };

    let default_sort = crate::state::caches_filters::FileSortSpec::default();
    cache.ensure_updated(&files, None, &cfg, 1, default_sort, default_sort);
    assert!(!cache.is_valid_regex());
    assert_eq!(cache.wt_indices.len(), 0);

    cfg.search_query = r".*\.rs$".to_string();
    cache.ensure_updated(&files, None, &cfg, 1, default_sort, default_sort);
    assert!(cache.is_valid_regex());
    assert_eq!(cache.wt_indices, vec![0]);
    assert_eq!(cache.staged_indices, vec![1]);

    cfg.search_query.clear();
    cfg.use_regex = false;
    cfg.recursive = false;
    cache.ensure_updated(&files, Some("src"), &cfg, 1, default_sort, default_sort);
    assert_eq!(cache.wt_indices, vec![0]);
    assert_eq!(cache.staged_indices, vec![1]);
}

#[test]
fn test_cached_file_filter_column_sorting_asc_and_desc() {
    use crate::state::caches_filters::{FileSortColumn, FileSortSpec};

    let mut cache = CachedFileFilter::default();
    let files = vec![
        sample_file("zeta/b.rs", FileChangeKind::Clean, FileChangeKind::Clean),
        sample_file("alpha/Z_file.rs", FileChangeKind::Clean, FileChangeKind::Modified),
        sample_file("beta/a_file.rs", FileChangeKind::Clean, FileChangeKind::Untracked),
        sample_file("README.md", FileChangeKind::Added, FileChangeKind::Clean),
    ];
    let cfg = FileFilterConfig {
        show_modified: true,
        show_staged: true,
        show_unchanged: true,
        show_untracked: true,
        split_staged_table: true,
        ..FileFilterConfig::default()
    };

    // Default (State ascending): Modified -> Untracked -> Unchanged
    let mut sort = FileSortSpec::default();
    cache.ensure_updated(&files, None, &cfg, 1, sort, sort);
    let wt_names = |idxs: &[usize]| -> Vec<&str> {
        idxs.iter().map(|&i| files[i].file_name()).collect()
    };
    assert_eq!(wt_names(&cache.wt_indices), vec!["Z_file.rs", "a_file.rs", "b.rs"]);

    // Name ascending (case-insensitive): a_file.rs, b.rs, Z_file.rs
    sort.toggle(FileSortColumn::Name);
    assert_eq!(sort, FileSortSpec { column: FileSortColumn::Name, ascending: true });
    cache.ensure_updated(&files, None, &cfg, 1, sort, FileSortSpec::default());
    assert_eq!(wt_names(&cache.wt_indices), vec!["a_file.rs", "b.rs", "Z_file.rs"]);

    // Name descending: Z_file.rs, b.rs, a_file.rs
    sort.toggle(FileSortColumn::Name);
    assert!(!sort.ascending);
    cache.ensure_updated(&files, None, &cfg, 1, sort, FileSortSpec::default());
    assert_eq!(wt_names(&cache.wt_indices), vec!["Z_file.rs", "b.rs", "a_file.rs"]);

    // RelativeDir ascending: alpha, beta, zeta
    sort.toggle(FileSortColumn::RelativeDir);
    cache.ensure_updated(&files, None, &cfg, 1, sort, FileSortSpec::default());
    assert_eq!(wt_names(&cache.wt_indices), vec!["Z_file.rs", "a_file.rs", "b.rs"]);

    // RelativeDir descending: zeta, beta, alpha
    sort.toggle(FileSortColumn::RelativeDir);
    cache.ensure_updated(&files, None, &cfg, 1, sort, FileSortSpec::default());
    assert_eq!(wt_names(&cache.wt_indices), vec!["b.rs", "a_file.rs", "Z_file.rs"]);
}

#[test]
fn test_cached_log_filter_regex_and_fallback() {
    let mut cache = CachedLogFilter::default();
    let commits = vec![
        CommitNode {
            oid: "1111111111111111111111111111111111111111".to_string(),
            short_oid: "1111111".to_string(),
            parents: Vec::new(),
            author_name: "Alice".to_string(),
            author_email: "alice@example.com".to_string(),
            timestamp: 1_700_000_000,
            date_relative: "1d".to_string(),
            subject: "feat: async scheduler".to_string(),
            body: String::new(),
            refs: vec![CommitRefBadge {
                name: "main".to_string(),
                full_ref: "refs/heads/main".to_string(),
                kind: cg_git::RefBadgeKind::LocalBranch,
            }],
            is_head: true,
            is_unpushed: false,
            is_signed: false,
        },
        CommitNode {
            oid: "2222222222222222222222222222222222222222".to_string(),
            short_oid: "2222222".to_string(),
            parents: Vec::new(),
            author_name: "Bob".to_string(),
            author_email: "bob@example.com".to_string(),
            timestamp: 1_700_000_100,
            date_relative: "1h".to_string(),
            subject: "fix: virtualize list".to_string(),
            body: String::new(),
            refs: Vec::new(),
            is_head: false,
            is_unpushed: false,
            is_signed: false,
        },
    ];

    cache.ensure_updated(&commits, "regex:^feat:.*", 1);
    assert!(cache.regex_valid);
    assert_eq!(cache.filtered_commit_indices, vec![0]);
    assert_eq!(
        cache.commit_oid_to_index.get(&commits[1].oid),
        Some(&1)
    );

    cache.ensure_updated(&commits, "regex:[unclosed", 1);
    assert!(!cache.regex_valid);
    assert!(cache.filtered_commit_indices.is_empty());

    cache.ensure_updated(&commits, "virtualize", 1);
    assert!(cache.regex_valid);
    assert_eq!(cache.filtered_commit_indices, vec![1]);
}

#[test]
fn test_cached_clone_repo_filter_visibility_and_search() {
    let mut cache = CachedCloneRepoFilter::default();
    let repos = vec![
        RemoteRepositoryItem {
            provider_kind: HostingProviderKind::GitHub,
            full_name: "org/public-rs".to_string(),
            name: "public-rs".to_string(),
            owner: "org".to_string(),
            description: "Fast Rust tool".to_string(),
            private: false,
            fork: false,
            default_branch: "main".to_string(),
            language: "Rust".to_string(),
            updated_at: String::new(),
            clone_url_https: "https://example.com/org/public-rs.git".to_string(),
            clone_url_ssh: "git@example.com:org/public-rs.git".to_string(),
        },
        RemoteRepositoryItem {
            provider_kind: HostingProviderKind::GitHub,
            full_name: "org/secret-ui".to_string(),
            name: "secret-ui".to_string(),
            owner: "org".to_string(),
            description: "Internal UI".to_string(),
            private: true,
            fork: false,
            default_branch: "main".to_string(),
            language: "TypeScript".to_string(),
            updated_at: String::new(),
            clone_url_https: "https://example.com/org/secret-ui.git".to_string(),
            clone_url_ssh: "git@example.com:org/secret-ui.git".to_string(),
        },
    ];

    cache.ensure_updated(&repos, "", 1, 1);
    assert_eq!(cache.filtered_indices, vec![1]);

    cache.ensure_updated(&repos, "rust", 0, 1);
    assert_eq!(cache.filtered_indices, vec![0]);
}

#[test]
fn test_syntax_layout_job_cache_lru_eviction_and_theme_invalidation() {
    let mut cache = SyntaxLayoutJobCache::with_capacity(16);
    let font = FontId::monospace(12.0);
    for i in 0..24 {
        let _ = cache.get_or_build_for_lang(
            &format!("let x{i} = {i};"),
            i,
            crate::syntax::SyntaxLanguage::Rust,
            true,
            &font,
            0,
            LayoutJob::default,
        );
    }
    assert!(cache.len() <= 16);
    assert!(cache.len() >= 8);

    let _ = cache.get_or_build_for_lang(
        "let x23 = 23;",
        23,
        crate::syntax::SyntaxLanguage::Rust,
        true,
        &font,
        0,
        || panic!("most recent entry should still be cached"),
    );

    let _ = cache.get_or_build_for_lang(
        "let y = 1;",
        0,
        crate::syntax::SyntaxLanguage::Rust,
        false,
        &font,
        0,
        LayoutJob::default,
    );
    assert_eq!(cache.len(), 1);
}

#[test]
fn test_cached_origin_heights_prefix_offsets_and_diff_meta() {
    let mut heights = CachedOriginHeights::default();
    let steps = vec![
        DeepGitOriginStep {
            commit_oid: "aaa".to_string(),
            short_oid: "aaa".to_string(),
            author: "Alice".to_string(),
            date_relative: "1d".to_string(),
            subject: "short".to_string(),
            file_path: "a.rs".to_string(),
            match_kind: DeepGitMatchKind::InPlaceModify,
            confidence: DeepGitConfidence::High,
            diff_excerpt: "line1\nline2".to_string(),
        },
        DeepGitOriginStep {
            commit_oid: "bbb".to_string(),
            short_oid: "bbb".to_string(),
            author: "Bob".to_string(),
            date_relative: "2d".to_string(),
            subject: "another".to_string(),
            file_path: "b.rs".to_string(),
            match_kind: DeepGitMatchKind::MovedOrRenamed,
            confidence: DeepGitConfidence::Low,
            diff_excerpt: "only_one".to_string(),
        },
    ];
    heights.ensure_updated(&steps, 1, 400.0);
    assert_eq!(heights.card_heights.len(), 2);
    assert_eq!(heights.prefix_offsets[0], 0.0);
    assert!((heights.prefix_offsets[1] - (heights.card_heights[0] + 6.0)).abs() < 1e-3);
    assert!(heights.total_height > heights.prefix_offsets[1]);

    let old_fc = FileContent {
        is_binary: true,
        byte_len: 128,
        exists: true,
        ..FileContent::default()
    };
    let new_fc = FileContent {
        text: "ok".to_string(),
        is_truncated: true,
        byte_len: 2,
        exists: true,
        ..FileContent::default()
    };
    let meta = DiffPairMeta::from_contents(&old_fc, &new_fc);
    assert!(meta.any_binary());
    assert!(meta.any_truncated());
    assert_eq!(meta.old_byte_len, 128);
    assert_eq!(meta.new_byte_len, 2);
}

#[test]
fn test_cached_conflict_file_picker_caches_by_snapshot_generation() {
    let mut picker = CachedConflictFilePicker::default();
    let files_gen1 = vec![
        FileStatusEntry {
            path: "a.rs".to_string(),
            orig_path: None,
            index_status: FileChangeKind::Clean,
            worktree_status: FileChangeKind::Modified,
            is_conflicted: false,
            is_submodule: false,
        },
        FileStatusEntry {
            path: "conflict.txt".to_string(),
            orig_path: None,
            index_status: FileChangeKind::Conflicted,
            worktree_status: FileChangeKind::Conflicted,
            is_conflicted: true,
            is_submodule: false,
        },
    ];
    picker.ensure_updated(&files_gen1, 1, &cg_core::I18N_EN);
    assert_eq!(picker.candidates.len(), 2);
    assert_eq!(picker.candidates[0], ("a.rs".to_string(), "a.rs [Modified]".to_string()));
    assert_eq!(
        picker.candidates[1],
        ("conflict.txt".to_string(), "conflict.txt [CONFLICT]".to_string())
    );

    picker.ensure_updated(&[], 1, &cg_core::I18N_EN);
    assert_eq!(picker.candidates.len(), 2);

    picker.ensure_updated(&files_gen1, 1, &cg_core::I18N_JA);
    assert_eq!(
        picker.candidates[1],
        (
            "conflict.txt".to_string(),
            format!("conflict.txt{}", cg_core::I18N_JA.cs_tag_conflict)
        )
    );

    picker.ensure_updated(&[], 2, &cg_core::I18N_JA);
    assert!(picker.candidates.is_empty());
}

#[test]
fn test_cached_origin_heights_multiline_utf8_wrapping() {
    let mut heights = CachedOriginHeights::default();
    let short_step = DeepGitOriginStep {
        commit_oid: "111".to_string(),
        short_oid: "111".to_string(),
        author: "Alice".to_string(),
        date_relative: "1d".to_string(),
        subject: "short".to_string(),
        file_path: "a.rs".to_string(),
        match_kind: DeepGitMatchKind::InPlaceModify,
        confidence: DeepGitConfidence::High,
        diff_excerpt: "line1".to_string(),
    };
    let long_step = DeepGitOriginStep {
        subject: "word ".repeat(30),
        ..short_step.clone()
    };
    // 25 chars (each 3-byte UTF-8) = 25 * 7 = 175px < 200px (1 line) even though byte len is 75!
    let utf8_one_line = DeepGitOriginStep {
        subject: "日".repeat(25),
        ..short_step.clone()
    };
    heights.ensure_updated(&[short_step, long_step, utf8_one_line], 1, 200.0);
    assert_eq!(heights.card_heights.len(), 3);
    assert!(
        heights.card_heights[1] >= heights.card_heights[0] + 36.0,
        "3+ wrapped lines should add >= 36px: short={}, long={}",
        heights.card_heights[0],
        heights.card_heights[1]
    );
    assert_eq!(
        heights.card_heights[2], heights.card_heights[0],
        "UTF-8 char count (not byte len) should keep 25 CJK chars on 1 line at 200px"
    );
}

#[test]
fn test_syntax_layout_job_cache_language_key_separation() {
    let mut cache = SyntaxLayoutJobCache::with_capacity(16);
    let font = FontId::monospace(12.0);
    let line = "#include <stdio.h>";

    let rust_job = cache.get_or_build_for_lang(
        line,
        1,
        crate::syntax::SyntaxLanguage::Rust,
        true,
        &font,
        0,
        || LayoutJob {
            text: "rust".to_string(),
            ..Default::default()
        },
    );
    let cpp_job = cache.get_or_build_for_lang(
        line,
        1,
        crate::syntax::SyntaxLanguage::CCpp,
        true,
        &font,
        0,
        || LayoutJob {
            text: "cpp".to_string(),
            ..Default::default()
        },
    );
    assert_eq!(rust_job.text, "rust");
    assert_eq!(cpp_job.text, "cpp");
    assert_eq!(cache.len(), 2);
}

#[test]
fn test_cached_sidebar_branch_rows_filter_query() {
    let mut cache = CachedSidebarBranchRows::default();
    let mut snap = cg_git::RepositorySnapshot::default();
    snap.branches_local.push(cg_git::BranchInfo {
        name: "main".to_string(),
        full_ref: "refs/heads/main".to_string(),
        is_current: true,
        is_remote: false,
        upstream: None,
        ahead: 0,
        behind: 0,
        head_oid: "111".to_string(),
        last_subject: "init".to_string(),
    });
    snap.branches_local.push(cg_git::BranchInfo {
        name: "feature/oauth-pkce".to_string(),
        full_ref: "refs/heads/feature/oauth-pkce".to_string(),
        is_current: false,
        is_remote: false,
        upstream: None,
        ahead: 0,
        behind: 0,
        head_oid: "222".to_string(),
        last_subject: "oauth".to_string(),
    });
    snap.tags.push(cg_git::TagInfo {
        name: "v2.0.0".to_string(),
        oid: "111".to_string(),
        subject: "release".to_string(),
    });

    let collapsed = std::collections::HashSet::new();
    let cfg = cg_core::WorkspaceConfig {
        language: cg_core::LanguagePreference::English,
        ..cg_core::WorkspaceConfig::default()
    };
    let tr = cfg.i18n();
    cache.ensure_updated(1, &snap, &collapsed, "oauth", tr);
    assert_eq!(cache.filter_query, "oauth");
    let has_oauth = cache
        .rows
        .iter()
        .any(|r| matches!(r, SidebarBranchRow::LocalBranch { short_name, .. } if short_name == "oauth-pkce"));
    let has_main = cache
        .rows
        .iter()
        .any(|r| matches!(r, SidebarBranchRow::LocalBranch { short_name, .. } if short_name == "main"));
    let has_tag = cache
        .rows
        .iter()
        .any(|r| matches!(r, SidebarBranchRow::Tag { .. }));
    assert!(has_oauth);
    assert!(!has_main);
    assert!(!has_tag);
}

#[test]
fn test_cached_unified_diff_rows_computes_max_line_w() {
    let mut cache = CachedUnifiedDiffRows::default();
    let doc = cg_diff::FileDiffDocument::compute(
        "src/lib.rs",
        "short\n",
        &format!("{}\n", "x".repeat(120)),
        3,
    );
    cache.ensure_updated(Some(&doc), 1);
    assert!(!cache.rows.is_empty());
    assert!(cache.max_line_w > 900.0);
}

#[test]
fn test_conflict_solver_state_undo_redo_and_ai_suggestion() {
    let cfg = cg_core::WorkspaceConfig::default();
    let mut state = crate::state::ConflictSolverState::from_config(&cfg);
    let doc = cg_diff::ThreeWayMergeDocument::parse_conflicted_text(
        "a.rs",
        "fn a() {\n<<<<<<< HEAD\n    ours();\n=======\n    theirs();\n>>>>>>> feat\n}\n",
    );
    state.on_doc_loaded(doc);
    assert_eq!(state.editing_conflict_id, Some(1));
    assert_eq!(state.conflict_doc.unresolved_conflicts(), 1);

    state.apply_choice_with_history(1, cg_diff::ConflictChoice::TakeOurs);
    assert_eq!(state.conflict_doc.unresolved_conflicts(), 0);
    assert_eq!(state.custom_edit_buf, "    ours();");

    assert!(state.undo_edit());
    assert_eq!(state.conflict_doc.unresolved_conflicts(), 1);
    assert!(state.redo_edit());
    assert_eq!(state.conflict_doc.unresolved_conflicts(), 0);

    state.ai_pending_suggestion = Some((1, "    merged_ai();".to_string()));
    state.conflict_ai_popover_open = true;
    assert!(state.apply_pending_ai_suggestion());
    assert!(!state.conflict_ai_popover_open);
    assert_eq!(state.custom_edit_buf, "    merged_ai();");
    assert!(state.undo_edit());
    assert_eq!(state.custom_edit_buf, "    ours();");
}
