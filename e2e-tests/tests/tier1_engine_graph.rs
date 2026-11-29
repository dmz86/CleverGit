use std::collections::HashSet;
use std::fs;
use std::time::Instant;

use cg_core::{FileFilterConfig, RefGroupRule};
use cg_diff::{DeepGitEngine, FileDiffDocument, ThreeWayMergeDocument};
use cg_git::{ActiveGitOperation, CommitNode, GitEngine, RefBadgeKind};
use cg_graph::CommitGraphLayout;
use clevergit_e2e_tests::{TestRepo, collect_rs_files, crates_dir};
use tempfile::TempDir;

// =============================================================================
// F08: Multi-Slot Async JobScheduler & FsWatcher (5 tests)
// =============================================================================

#[test]
fn t1_f08_job_scheduler_defines_seven_async_slots_and_cancellation() {
    let worker_dir = crates_dir().join("cg-app").join("src").join("worker");
    assert!(worker_dir.is_dir(), "expected worker/ dir at {}", worker_dir.display());
    let files = collect_rs_files(&worker_dir).unwrap();
    let combined: String = files
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");

    for required in [
        "JobScheduler",
        "RepoRefresh",
        "DiffLoad",
        "DeepGit",
        "RemoteOp",
        "CloneOp",
        "AiOp",
        "HostingSync",
    ] {
        assert!(
            combined.contains(required),
            "worker/ missing required JobScheduler symbol `{required}`"
        );
    }
    assert!(
        combined.contains("Cancel") || combined.contains("cancel"),
        "worker/ must support cancellation tokens"
    );
}

#[test]
fn t1_f08_repo_generation_id_discards_stale_results() {
    let src_dir = crates_dir().join("cg-app").join("src");
    let files = collect_rs_files(&src_dir).unwrap();
    let combined: String = files
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        (combined.contains("repo_generation") && combined.contains("RepoScoped"))
            || combined.contains("repo_generation_id"),
        "cg-app must track repo_generation / RepoScoped to discard stale async task results"
    );
    assert!(
        !combined.contains("self.ai_busy") && !combined.contains("ai_rx"),
        "single shared self.ai_busy / ai_rx bottleneck must be removed"
    );
}

#[test]
fn t1_f08_fs_watcher_uses_notify_debounce() {
    let worker_dir = crates_dir().join("cg-app").join("src").join("worker");
    let files = collect_rs_files(&worker_dir).unwrap();
    let combined: String = files
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        combined.contains("notify") && combined.contains("250"),
        "worker/ must integrate `notify` filesystem watching with ~250ms debounce"
    );
}

#[test]
fn t1_f08_no_rfd_file_dialog_inside_std_thread_spawn() {
    let files = collect_rs_files(&crates_dir().join("cg-app").join("src")).unwrap();
    for file in files {
        let content = fs::read_to_string(&file).unwrap();
        let lines: Vec<&str> = content.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            if line.contains("rfd::FileDialog") {
                let window_start = i.saturating_sub(10);
                let context = lines[window_start..=i].join("\n");
                assert!(
                    !context.contains("thread::spawn"),
                    "rfd::FileDialog invoked inside thread::spawn at {}:{}",
                    file.display(),
                    i + 1
                );
            }
        }
    }
}

#[test]
fn t1_f08_zero_blocking_engine_calls_in_cg_app_views() {
    let views_dir = crates_dir().join("cg-app").join("src").join("views");
    assert!(views_dir.is_dir(), "expected views/ dir");
    for file in collect_rs_files(&views_dir).unwrap() {
        let content = fs::read_to_string(&file).unwrap();
        assert!(
            !content.contains("self.engine."),
            "UI view {} still calls blocking self.engine.* synchronously",
            file.display()
        );
    }
}

// =============================================================================
// F09: cg-git Plumbing & Metadata Fixes (7 tests)
// =============================================================================

#[test]
fn t1_f09_snapshot_handles_utf8_and_space_filenames() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("café crème.txt", b"bonjour\n").unwrap();
    repo.write_file("日本語/テスト.rs", b"fn main() {}\n").unwrap();
    repo.commit_all("utf8 files").unwrap();
    repo.write_file("café crème.txt", b"bonjour monde\n").unwrap();

    let mut engine = GitEngine::new();
    let snap = engine.load_snapshot(repo.path(), 50).unwrap();

    assert!(
        snap.files.iter().any(|f| f.path == "café crème.txt"),
        "expected unescaped 'café crème.txt', got: {:?}",
        snap.files.iter().map(|f| &f.path).collect::<Vec<_>>()
    );
    assert!(
        snap.files.iter().any(|f| f.path == "日本語/テスト.rs"),
        "expected unescaped '日本語/テスト.rs', got: {:?}",
        snap.files.iter().map(|f| &f.path).collect::<Vec<_>>()
    );
}

#[test]
fn t1_f09_slash_local_branch_classified_as_local_not_remote() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("init").unwrap();
    repo.git(&["checkout", "-b", "feature/deepgit-blame"]).unwrap();
    repo.write_file("a.txt", b"2\n").unwrap();
    repo.commit_all("feature work").unwrap();

    let mut engine = GitEngine::new();
    let snap = engine.load_snapshot(repo.path(), 50).unwrap();
    let head_commit = &snap.commits[0];
    let badge = head_commit
        .refs
        .iter()
        .find(|r| r.name.contains("feature/deepgit-blame"))
        .expect("feature/deepgit-blame badge present on HEAD");
    assert!(
        matches!(badge.kind, RefBadgeKind::HeadBranch | RefBadgeKind::LocalBranch),
        "local branch with `/` misclassified as {:?}: {:?}",
        badge.kind,
        badge
    );
}

#[test]
fn t1_f09_worktree_detects_active_operation_via_git_dir() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("conflict.txt", b"base\n").unwrap();
    repo.commit_all("base").unwrap();

    repo.git(&["checkout", "-b", "wt-branch"]).unwrap();
    repo.write_file("conflict.txt", b"branch line\n").unwrap();
    repo.commit_all("branch change").unwrap();

    repo.git(&["checkout", "main"]).unwrap();
    repo.write_file("conflict.txt", b"main line\n").unwrap();
    repo.commit_all("main change").unwrap();

    let wt_parent = TempDir::new().unwrap();
    let wt_path = wt_parent.path().join("linked_wt");
    repo.git(&["worktree", "add", wt_path.to_str().unwrap(), "wt-branch"])
        .unwrap();

    // `.git` in a linked worktree is a regular file (`gitdir: ...`), not a directory!
    assert!(wt_path.join(".git").is_file());
    // Trigger rebase conflict inside linked worktree
    let rebase_out = std::process::Command::new("git")
        .arg("-C")
        .arg(&wt_path)
        .args(["rebase", "main"])
        .output()
        .unwrap();
    assert!(!rebase_out.status.success(), "expected rebase conflict in worktree");

    let op = GitEngine::detect_active_operation(&wt_path);
    assert_eq!(
        op,
        ActiveGitOperation::Rebasing,
        "detect_active_operation must detect Rebasing inside a linked worktree"
    );
}

#[test]
fn t1_f09_non_current_branches_report_real_upstream_track_counts() {
    let bare = TestRepo::init_bare().unwrap();
    let work = TestRepo::init().unwrap();
    work.write_file("f.txt", b"v1\n").unwrap();
    work.commit_all("init").unwrap();
    work.git(&["remote", "add", "origin", bare.path().to_str().unwrap()])
        .unwrap();
    work.git(&["push", "-u", "origin", "main"]).unwrap();

    // Create side branch tracking origin/main, advance it by 2 commits, then switch back to main
    work.git(&["checkout", "-b", "topic", "--track", "origin/main"])
        .unwrap();
    work.write_file("f.txt", b"v2\n").unwrap();
    work.commit_all("topic 1").unwrap();
    work.write_file("f.txt", b"v3\n").unwrap();
    work.commit_all("topic 2").unwrap();
    work.git(&["checkout", "main"]).unwrap();

    let mut engine = GitEngine::new();
    let snap = engine.load_snapshot(work.path(), 50).unwrap();
    let topic = snap
        .branches_local
        .iter()
        .find(|b| b.name == "topic")
        .expect("topic branch present");
    assert_eq!(
        topic.ahead, 2,
        "non-current branch `topic` must report ahead == 2 from %(upstream:track)"
    );
}

#[test]
fn t1_f09_remotes_preserve_separate_fetch_and_push_urls() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("init").unwrap();
    repo.git(&["remote", "add", "origin", "https://fetch.example.test/org/repo.git"])
        .unwrap();
    repo.git(&[
        "remote",
        "set-url",
        "--push",
        "origin",
        "ssh://git@push.example.test/org/repo.git",
    ])
    .unwrap();

    let mut engine = GitEngine::new();
    let snap = engine.load_snapshot(repo.path(), 20).unwrap();
    let origin = snap
        .remotes
        .iter()
        .find(|r| r.name == "origin")
        .expect("origin remote");
    assert_eq!(origin.fetch_url, "https://fetch.example.test/org/repo.git");
    assert_eq!(origin.push_url, "ssh://git@push.example.test/org/repo.git");
}

#[test]
fn t1_f09_submodules_populated_via_git_submodule_status() {
    let sub_src = TestRepo::init().unwrap();
    sub_src.write_file("sub.txt", b"sub\n").unwrap();
    sub_src.commit_all("sub init").unwrap();

    let parent = TestRepo::init().unwrap();
    parent.write_file("main.txt", b"main\n").unwrap();
    parent.commit_all("parent init").unwrap();
    parent
        .git(&[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            sub_src.path().to_str().unwrap(),
            "libs/sub",
        ])
        .unwrap();
    parent.commit_all("add submodule").unwrap();

    let mut engine = GitEngine::new();
    let snap = engine.load_snapshot(parent.path(), 20).unwrap();
    assert!(
        snap.submodules.iter().any(|s| s.path == "libs/sub"),
        "expected libs/sub in snap.submodules, got: {:?}",
        snap.submodules
    );
}

#[test]
fn t1_f09_write_index_preserves_100755_executable_mode() {
    let repo = TestRepo::init().unwrap();
    repo.write_executable("run.sh", b"#!/bin/sh\necho v1\n").unwrap();
    repo.commit_all("add executable").unwrap();

    let mut engine = GitEngine::new();
    engine
        .write_index_and_worktree(
            repo.path(),
            "run.sh",
            "#!/bin/sh\necho staged\n",
            Some("#!/bin/sh\necho worktree\n"),
        )
        .unwrap();

    let ls_stage = repo.git(&["ls-files", "--stage", "--", "run.sh"]).unwrap();
    assert!(
        ls_stage.starts_with("100755 "),
        "executable file mode 100755 lost in index! got: {ls_stage}"
    );
}

// =============================================================================
// F10: cg-diff Patch, Diff3 & DeepGit Fixes (5 tests)
// =============================================================================

#[cfg(not(feature = "m2_contracts"))]
#[test]
fn t1_f10_diff_single_line_patch_applies_forward_and_reverse() {
    use cg_diff::IgnoreWhitespace;
    // Classic bug case: line 2 deleted & line 1 inserted ("a\nb\nc\n" -> "x\na\nc\n")
    let repo = TestRepo::init().unwrap();
    let old_text = "a\nb\nc\n";
    let new_text = "x\na\nc\n";
    repo.write_file("lines.txt", old_text.as_bytes()).unwrap();
    repo.commit_all("base").unwrap();

    repo.write_file("lines.txt", new_text.as_bytes()).unwrap();
    repo.git(&["add", "lines.txt"]).unwrap();

    let doc = FileDiffDocument::compute_texts_with_options(
        "lines.txt",
        old_text,
        new_text,
        3,
        IgnoreWhitespace::None,
        false,
        false,
    );
    let del_idx = doc.hunks[0]
        .lines
        .iter()
        .position(|l| l.text == "b")
        .expect("deletion line b");
    let patch = doc
        .build_single_line_patch_with_direction(0, del_idx, true)
        .unwrap();

    let mut engine = GitEngine::new();
    engine.apply_patch_to_index(repo.path(), &patch, true).unwrap();
    let index_after = repo.git(&["show", ":lines.txt"]).unwrap();
    assert_eq!(
        index_after, "x\na\nb\nc\n",
        "reverse single-line patch placed deleted line at wrong position!"
    );
}

#[cfg(feature = "m2_contracts")]
#[test]
fn t1_f10_diff_single_line_patch_applies_forward_and_reverse() {
    use cg_diff::IgnoreWhitespace;
    let repo = TestRepo::init().unwrap();
    let old_text = "a\nb\nc\n";
    let new_text = "x\na\nc\n";
    repo.write_file("lines.txt", old_text.as_bytes()).unwrap();
    repo.commit_all("base").unwrap();
    repo.write_file("lines.txt", new_text.as_bytes()).unwrap();
    repo.git(&["add", "lines.txt"]).unwrap();

    let doc = FileDiffDocument::compute_texts_with_options(
        "lines.txt",
        old_text,
        new_text,
        3,
        IgnoreWhitespace::None,
        false,
        false,
    );
    let del_idx = doc.hunks[0]
        .lines
        .iter()
        .position(|l| l.text == "b")
        .expect("deletion line b");
    let patch = doc
        .build_single_line_patch_with_direction(0, del_idx, true)
        .unwrap();
    let mut engine = GitEngine::new();
    engine.apply_patch_to_index(repo.path(), &patch, true).unwrap();
    assert_eq!(repo.git(&["show", ":lines.txt"]).unwrap(), "x\na\nb\nc\n");
}

#[test]
fn t1_f10_diff_hunk_patch_applies_for_new_and_deleted_files() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("keep.txt", b"keep\n").unwrap();
    repo.commit_all("init").unwrap();

    // New file staged via patch
    let new_content = "line1\nline2\n";
    let new_doc = FileDiffDocument::compute("brand_new.txt", "", new_content, 3);
    let new_patch = new_doc.build_hunk_patch(0).unwrap();
    repo.write_file("brand_new.txt", new_content.as_bytes()).unwrap();

    let mut engine = GitEngine::new();
    engine
        .apply_patch_to_index(repo.path(), &new_patch, false)
        .expect("hunk patch for brand-new file must apply cleanly via git apply --cached");
    assert_eq!(repo.git(&["show", ":brand_new.txt"]).unwrap(), new_content);
}

#[test]
fn t1_f10_diff3_auto_merges_non_conflicting_base_edits() {
    let base = "alpha\nbeta\ngamma\ndelta\n";
    let ours = "ALPHA_OURS\nbeta\ngamma\ndelta\n";
    let theirs = "alpha\nbeta\ngamma\nDELTA_THEIRS\n";

    let doc = ThreeWayMergeDocument::from_three_versions(
        "file.txt",
        "Ours",
        "Base",
        "Theirs",
        "HEAD",
        "feature",
        base,
        ours,
        base,
        theirs,
        false,
    );
    assert_eq!(
        doc.unresolved_conflicts(),
        0,
        "disjoint edits relative to base must auto-merge with 0 conflicts"
    );
    let merged = doc.render_merged_output();
    assert!(merged.contains("ALPHA_OURS") && merged.contains("DELTA_THEIRS"));
}

#[test]
fn t1_f10_parse_conflicted_text_handles_unclosed_and_equals_body() {
    // Markdown `===============` inside a conflict body must not split the conflict prematurely,
    // and an unclosed `<<<<<<<` at EOF must not drop lines.
    let text = "\
clean top
<<<<<<< HEAD
ours line 1
===============
ours markdown divider
=======
theirs line 1
>>>>>>> branch
<<<<<<< HEAD
unclosed ours line
";
    let doc = ThreeWayMergeDocument::parse_conflicted_text("doc.md", text);
    let rendered = doc.render_merged_output();
    assert!(
        rendered.contains("ours markdown divider"),
        "conflict body after `===============` was truncated/lost"
    );
    assert!(
        rendered.contains("unclosed ours line"),
        "unclosed conflict block at EOF dropped lines!"
    );
}

#[test]
fn t1_f10_deepgit_blame_supports_sha256_and_trace_origin_uses_x1e() {
    let repo = TestRepo::init_sha256().unwrap();
    repo.write_file(
        "marker.rs",
        b"const DELIM: &str = \"__CG_COMMIT__\";\nfn alpha() { println!(\"{DELIM}\"); }\n",
    )
    .unwrap();
    repo.commit_all("initial sha256 commit").unwrap();

    let mut engine = GitEngine::new();
    let blame = DeepGitEngine::blame_file(&mut engine, repo.path(), "marker.rs").unwrap();
    assert_eq!(blame.len(), 2);
    assert_eq!(
        blame[0].commit_oid.len(),
        64,
        "SHA-256 blame commit_oid must be 64 hex chars, got: {}",
        blame[0].commit_oid
    );

    let steps = DeepGitEngine::trace_code_origin(&mut engine, repo.path(), "marker.rs", 1, 2)
        .unwrap();
    assert!(
        !steps.is_empty(),
        "trace_code_origin failed on file containing literal __CG_COMMIT__"
    );
    assert_eq!(steps[0].commit_oid.len(), 64);
}

// =============================================================================
// F11: cg-graph Layout & Performance Fixes (5 tests)
// =============================================================================

fn make_commit(oid: &str, parents: &[&str], refs: Vec<cg_git::CommitRefBadge>) -> CommitNode {
    CommitNode {
        oid: oid.to_string(),
        short_oid: oid.chars().take(7).collect(),
        parents: parents.iter().map(|s| s.to_string()).collect(),
        author_name: "Tester".to_string(),
        author_email: "t@example.test".to_string(),
        timestamp: 1_700_000_000,
        date_relative: "1m ago".to_string(),
        subject: format!("commit {oid}"),
        body: String::new(),
        refs,
        is_head: false,
        is_unpushed: false,
        is_signed: false,
    }
}

#[test]
fn t1_f11_graph_preserves_mainline_lane_zero_on_noff_merge() {
    // Topological order where feature commit F1 is younger than mainline parent C1:
    // M (parents=[C1, F1]) -> F1 (parents=[C1]) -> C1
    let commits = vec![
        make_commit("M", &["C1", "F1"], vec![]),
        make_commit("F1", &["C1"], vec![]),
        make_commit("C1", &[], vec![]),
    ];
    let layout = CommitGraphLayout::build(&commits, "");
    assert_eq!(layout.rows[0].node_lane, 0, "Merge M on lane 0");
    assert_eq!(
        layout.rows[2].node_lane, 0,
        "Mainline first-parent C1 hijacked from lane 0 to lane {}!",
        layout.rows[2].node_lane
    );
    assert_eq!(
        layout.rows[2].node_color_index, layout.rows[0].node_color_index,
        "Mainline C1 lost merge M's mainline color"
    );
}

#[test]
fn t1_f11_graph_emits_convergent_segments_without_hanging_stubs() {
    // Two branches B1 and B2 both branch from C0 so row C0 receives >1 matching lane
    let commits = vec![
        make_commit("M", &["B1", "B2"], vec![]),
        make_commit("B1", &["C0"], vec![]),
        make_commit("B2", &["C0"], vec![]),
        make_commit("C0", &[], vec![]),
    ];
    let layout = CommitGraphLayout::build(&commits, "");
    // Row B2 (index 2) or Row C0 (index 3) must connect the converging lane into C0's node_lane
    let b2_row = &layout.rows[2];
    let c0_lane = layout.rows[3].node_lane;
    let connects_to_c0 = b2_row
        .outgoing_segments
        .iter()
        .any(|seg| seg.to_lane == c0_lane)
        || layout.rows[3]
            .incoming_segments
            .iter()
            .any(|seg| seg.to_lane == c0_lane);
    assert!(
        connects_to_c0,
        "convergent lanes left hanging vertical stub without connecting segment: b2_out={:?}, c0_in={:?}",
        b2_row.outgoing_segments, layout.rows[3].incoming_segments
    );
}

#[test]
fn t1_f11_graph_compacts_internal_empty_lanes_leftward() {
    // After a middle branch terminates as a root, subsequent lanes on the right should compact leftward
    let commits = vec![
        make_commit("R1", &["A", "B", "C"], vec![]),
        make_commit("B", &[], vec![]), // middle lane ends
        make_commit("C2", &["C3"], vec![]),
        make_commit("C3", &["A"], vec![]),
        make_commit("A", &[], vec![]),
    ];
    let layout = CommitGraphLayout::build(&commits, "");
    let c3_row = &layout.rows[3];
    assert!(
        c3_row.node_lane <= 1,
        "internal empty lane should compact leftward; C3 stayed at lane {}",
        c3_row.node_lane
    );
}

#[test]
fn t1_f11_ref_group_rule_precompiles_regex_once() {
    // Ensure RefGroupRule + CommitGraphLayout handles 2,000 decorated commits rapidly
    let rules = RefGroupRule::parse_spec(
        "build:refs/tags/build-(?<name>.*),release:refs/tags/v(?<name>\\d+\\.\\d+.*)",
    );
    assert_eq!(rules.len(), 2);

    let mut commits = Vec::with_capacity(2_000);
    for i in 0..2_000 {
        let oid = format!("c{i:07}");
        let parent = if i + 1 < 2_000 {
            vec![format!("c{:07}", i + 1)]
        } else {
            vec![]
        };
        commits.push(CommitNode {
            oid,
            short_oid: format!("c{i:06}"),
            parents: parent,
            author_name: "A".into(),
            author_email: "a@b.c".into(),
            timestamp: 1_700_000_000 - i as i64,
            date_relative: "now".into(),
            subject: "msg".into(),
            body: String::new(),
            refs: vec![cg_git::CommitRefBadge {
                name: format!("v1.{i}.0"),
                full_ref: format!("refs/tags/v1.{i}.0"),
                kind: RefBadgeKind::Tag,
            }],
            is_head: i == 0,
            is_unpushed: false,
            is_signed: false,
        });
    }

    let start = Instant::now();
    let layout = CommitGraphLayout::build(&commits, "release:refs/tags/v(?<name>\\d+\\.\\d+.*)");
    let elapsed = start.elapsed();
    assert_eq!(layout.rows.len(), 2_000);
    assert!(
        elapsed.as_millis() < 400,
        "2,000-commit graph layout + ref grouping took too long ({elapsed:?}) — likely recompiling regexes"
    );
}

#[cfg(feature = "m2_contracts")]
#[test]
fn t1_f11_graph_marks_truncated_parents_on_sliced_history() {
    let commits = vec![make_commit("C10", &["C9_OUT_OF_SLICE"], vec![])];
    let layout = CommitGraphLayout::build(&commits, "");
    assert!(
        layout.rows[0].has_truncated_parents,
        "commit whose parents fall outside loaded slice must set has_truncated_parents = true"
    );
}

#[cfg(not(feature = "m2_contracts"))]
#[test]
fn t1_f11_graph_marks_truncated_parents_on_sliced_history() {
    // Opaque contract check in cg-graph source before m2_contracts feature flag is enabled
    let src = fs::read_to_string(crates_dir().join("cg-graph/src/lib.rs")).unwrap();
    assert!(
        src.contains("has_truncated_parents"),
        "GraphRow must expose `has_truncated_parents: bool` for sliced commit history"
    );
}

// =============================================================================
// F12: 60 FPS Virtualization & Caches (5 tests)
// =============================================================================

#[test]
fn t1_f12_all_cg_app_scroll_areas_are_virtualized() {
    let app_src = crates_dir().join("cg-app").join("src");
    let tests_dir = app_src.join("tests");
    let files = collect_rs_files(&app_src).unwrap();
    let mut scroll_count = 0usize;
    let mut virtual_count = 0usize;
    for f in files {
        if f.starts_with(&tests_dir) {
            continue;
        }
        let s = fs::read_to_string(&f).unwrap();
        scroll_count += s.matches("ScrollArea::").count();
        virtual_count += s.matches("show_rows(").count()
            + s.matches("show_viewport(").count()
            + s.matches("TableBuilder::").count();
    }
    assert!(scroll_count > 0, "expected ScrollArea usage in cg-app");
    assert!(
        virtual_count >= 22,
        "expected >= 22 virtualized scrollable views in cg-app, got {virtual_count} (ScrollArea:: count={scroll_count})"
    );

    let required_virtual_files = [
        "views/workspace/changes_dock.rs",
        "views/workspace/changes_unified.rs",
        "views/workspace/journal_dock.rs",
        "views/log_graph/mod.rs",
        "views/log_graph/table.rs",
        "views/conflict_solver/panes.rs",
        "views/conflict_solver/toolbar.rs",
        "views/deepgit.rs",
        "views/deepgit_blame.rs",
        "views/deepgit_origin.rs",
        "views/hosting_prs/list.rs",
        "views/hosting_prs/detail.rs",
        "views/sidebar/mod.rs",
        "views/sidebar/branches_tree.rs",
        "widgets/file_table.rs",
        "widgets/binary_preview.rs",
        "modals/repo_managers.rs",
        "modals/merge_rebase.rs",
        "modals/dialogs.rs",
        "modals/clone_wizard/providers_browser.rs",
    ];
    for rel in required_virtual_files {
        let p = app_src.join(rel);
        let s = fs::read_to_string(&p)
            .unwrap_or_else(|e| panic!("missing required virtualized UI file {}: {e}", p.display()));
        assert!(
            s.contains("show_rows(") || s.contains("show_viewport(") || s.contains("TableBuilder::"),
            "list/diff/blame/DAG/table file {rel} is missing ScrollArea::show_rows/show_viewport/TableBuilder virtualization"
        );
    }
}

#[test]
fn t1_f12_dag_graph_scroll_uses_stable_id_salt() {
    let files = collect_rs_files(&crates_dir().join("cg-app").join("src")).unwrap();
    let combined: String = files
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !combined.contains("max_height as i32"),
        "dag_graph_scroll still uses viewport height in id_salt, resetting scroll on resize!"
    );
}

#[test]
fn t1_f12_no_synchronous_config_save_per_keystroke() {
    let views_dir = crates_dir().join("cg-app").join("src").join("views");
    let modals_dir = crates_dir().join("cg-app").join("src").join("modals");
    for dir in [views_dir, modals_dir] {
        for f in collect_rs_files(&dir).unwrap() {
            let s = fs::read_to_string(&f).unwrap();
            assert!(
                !s.contains("self.config.save()"),
                "view/modal {} still calls synchronous config.save() on UI thread",
                f.display()
            );
        }
    }
}

#[test]
fn t1_f12_file_filter_matches_5000_paths_under_budget() {
    let filter = FileFilterConfig {
        search_query: r"^src/.*\.(rs|toml)$".to_string(),
        use_regex: true,
        ..Default::default()
    };
    let paths: Vec<String> = (0..5_000)
        .map(|i| format!("src/module_{}/file_{i}.rs", i % 20))
        .collect();
    let matcher = filter.compile_matcher();
    let start = Instant::now();
    let mut matched = 0usize;
    for p in &paths {
        if matcher.matches(p) {
            matched += 1;
        }
    }
    let elapsed = start.elapsed();
    assert_eq!(matched, 5_000);
    // Keep threshold reasonable even in debug builds, while catching pathological per-call recompilation overhead
    let _ = HashSet::<usize>::new();
    assert!(
        elapsed.as_millis() < 250,
        "5,000 regex matches took {elapsed:?} — compile regex once!"
    );
}

#[test]
fn t1_f12_memoized_caches_module_present_in_cg_app() {
    let caches = crates_dir().join("cg-app").join("src").join("state").join("caches.rs");
    assert!(
        caches.is_file(),
        "expected memoized caches module at {}",
        caches.display()
    );
}
