use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cg_core::{HostingAccount, HostingProviderKind, LanguagePreference, WindowPerspective, WorkspaceConfig};
use cg_git::{BranchInfo, BranchStackEntry, CascadeRebaseReport, CascadeRebaseStatus, GitEngine, RemoteInfo, StackTreeNode};
use cg_providers::{CiCheckStatus, PullRequestItem, PullRequestState};
use eframe::egui::{self, Pos2, RawInput, Rect};

use super::dock_layout_tests::assert_no_text_rect_intersections;
use super::collect_egui_text_shapes;
use crate::app::CleverGitApp;
use crate::state::stack_state::StackModalState;
use crate::worker::stack_jobs::{StackJobOp, spawn_stack_job};

const ALL_LANGS: [LanguagePreference; 6] = [
    LanguagePreference::English,
    LanguagePreference::Italian,
    LanguagePreference::Spanish,
    LanguagePreference::French,
    LanguagePreference::German,
    LanguagePreference::Japanese,
];

fn make_ctx_for_lang(lang: LanguagePreference) -> egui::Context {
    let ctx = egui::Context::default();
    if lang == LanguagePreference::Japanese {
        crate::theme::fonts::setup_cjk_fonts(&ctx);
    }
    ctx.options_mut(|o| o.warn_on_id_clash = true);
    ctx
}

fn assert_no_id_clashes(shapes: &[egui::epaint::ClippedShape], label: &str) {
    let mut texts = Vec::new();
    collect_egui_text_shapes(shapes, &mut texts);
    let clashes: Vec<_> = texts
        .into_iter()
        .filter(|t| {
            t.contains("\u{1F525}")
                || t.contains("ID clash")
                || t.contains("First use of")
                || t.contains("Second use of")
                || t.contains("Double use of")
        })
        .collect();
    assert!(clashes.is_empty(), "ID clashes ({label}): {clashes:?}");
}

fn init_repo_with_bare_remote() -> (tempfile::TempDir, tempfile::TempDir, GitEngine, PathBuf) {
    let bare = tempfile::TempDir::new().expect("bare tempdir");
    let work = tempfile::TempDir::new().expect("work tempdir");
    let repo = work.path().to_path_buf();
    let mut engine = GitEngine::new();
    engine
        .run_git(bare.path(), &["init", "--bare"])
        .expect("bare init");
    engine.run_git(&repo, &["init", "-b", "main"]).expect("init");
    engine.run_git(&repo, &["config", "user.name", "Dev"]).expect("name");
    engine
        .run_git(&repo, &["config", "user.email", "dev@example.com"])
        .expect("email");
    engine
        .run_git(
            &repo,
            &["remote", "add", "origin", bare.path().to_str().unwrap()],
        )
        .expect("add origin");
    std::fs::write(repo.join("base.txt"), "base\n").expect("write");
    engine.run_git(&repo, &["add", "base.txt"]).expect("add");
    engine.commit(&repo, "base commit", false, false, false).expect("commit");
    engine
        .run_git(&repo, &["push", "-u", "origin", "main"])
        .expect("push main");
    (bare, work, engine, repo)
}

fn wait_until_stacks_idle(app: &mut CleverGitApp, ctx: &egui::Context) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.modals.stacks.busy {
        app.poll_stack_jobs(ctx);
        assert!(
            Instant::now() < deadline,
            "timed out waiting for stack job"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    app.poll_stack_jobs(ctx);
}

#[test]
fn stack_state_reset_and_disk_pause_detection() {
    let mut state = StackModalState {
        open: true,
        busy: true,
        generation: 4,
        loaded_repo: Some(PathBuf::from("/tmp/repo-a")),
        paused_cascade: true,
        entries: vec![BranchStackEntry {
            branch: "feat/a".into(),
            parent: "main".into(),
            pr_number: Some(12),
            parent_head_oid: None,
        }],
        ..Default::default()
    };
    state.reset_for_repo_switch();
    assert_eq!(state.generation, 5);
    assert!(!state.busy);
    assert!(state.loaded_repo.is_none());
    assert!(state.entries.is_empty());
    assert!(!state.paused_cascade);

    let tmp = tempfile::TempDir::new().expect("tempdir");
    let mut engine = GitEngine::new();
    engine.run_git(tmp.path(), &["init", "-b", "main"]).expect("init");
    assert!(!StackModalState::is_paused_on_disk(tmp.path()));

    let git_dir = tmp.path().join(".git");
    std::fs::write(git_dir.join("clevergit-stack-rebase.json"), "{}").expect("write json");
    // Without rebase-merge/rebase-apply active, is_paused_on_disk stays false
    assert!(!StackModalState::is_paused_on_disk(tmp.path()));
    std::fs::create_dir_all(git_dir.join("rebase-merge")).expect("mkdir rebase-merge");
    assert!(StackModalState::is_paused_on_disk(tmp.path()));
}

#[test]
fn stack_jobs_create_reparent_cascade_and_push_against_bare_remote() {
    let (_bare, _work, mut engine, repo) = init_repo_with_bare_remote();
    let ctx = egui::Context::default();
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig {
        active_repo_path: Some(repo.clone()),
        ..WorkspaceConfig::default()
    });
    let tr = app.config.i18n();

    // 1. Create feat/p1 on main
    app.modals.stacks.busy = true;
    spawn_stack_job(
        &ctx,
        app.modals.stacks.job_tx.clone(),
        app.jobs.fs_suppress_handle.clone(),
        StackJobOp::CreateStackedBranch {
            repo: repo.clone(),
            name: "feat/p1".into(),
            parent: "main".into(),
            checkout: true,
        },
        tr,
    );
    wait_until_stacks_idle(&mut app, &ctx);
    assert!(!app.modals.toast_is_error);
    std::fs::write(repo.join("p1.txt"), "p1 v1\n").unwrap();
    engine.run_git(&repo, &["add", "p1.txt"]).unwrap();
    engine.commit(&repo, "p1 v1", false, false, false).unwrap();

    // 2. Create feat/p2 on feat/p1
    app.modals.stacks.busy = true;
    spawn_stack_job(
        &ctx,
        app.modals.stacks.job_tx.clone(),
        app.jobs.fs_suppress_handle.clone(),
        StackJobOp::CreateStackedBranch {
            repo: repo.clone(),
            name: "feat/p2".into(),
            parent: "feat/p1".into(),
            checkout: true,
        },
        tr,
    );
    wait_until_stacks_idle(&mut app, &ctx);
    std::fs::write(repo.join("p2.txt"), "p2\n").unwrap();
    engine.run_git(&repo, &["add", "p2.txt"]).unwrap();
    engine.commit(&repo, "p2", false, false, false).unwrap();

    // 3. Cycle rejection when trying to reparent main -> feat/p2
    app.modals.stacks.busy = true;
    spawn_stack_job(
        &ctx,
        app.modals.stacks.job_tx.clone(),
        app.jobs.fs_suppress_handle.clone(),
        StackJobOp::SetParent {
            repo: repo.clone(),
            branch: "main".into(),
            parent: "feat/p2".into(),
            pr_number: None,
        },
        tr,
    );
    wait_until_stacks_idle(&mut app, &ctx);
    assert!(app.modals.toast_is_error);

    // 4. Advance feat/p1, cascade rebase feat/p2, then push entire stack
    engine.run_git(&repo, &["checkout", "feat/p1"]).unwrap();
    std::fs::write(repo.join("p1.txt"), "p1 v2\n").unwrap();
    engine.run_git(&repo, &["add", "p1.txt"]).unwrap();
    engine.commit(&repo, "p1 v2", false, false, false).unwrap();

    app.modals.stacks.busy = true;
    spawn_stack_job(
        &ctx,
        app.modals.stacks.job_tx.clone(),
        app.jobs.fs_suppress_handle.clone(),
        StackJobOp::CascadeRebase {
            repo: repo.clone(),
            root_branch: "main".into(),
            include_root: false,
        },
        tr,
    );
    wait_until_stacks_idle(&mut app, &ctx);
    assert!(!app.modals.toast_is_error);

    app.modals.stacks.busy = true;
    spawn_stack_job(
        &ctx,
        app.modals.stacks.job_tx.clone(),
        app.jobs.fs_suppress_handle.clone(),
        StackJobOp::PushStack {
            repo: repo.clone(),
            root_branch: "main".into(),
            remote: Some("origin".into()),
            include_root: false,
            auth: None,
        },
        tr,
    );
    wait_until_stacks_idle(&mut app, &ctx);
    assert!(!app.modals.toast_is_error);

    // 5. Remove feat/p2 from stack
    app.modals.stacks.busy = true;
    spawn_stack_job(
        &ctx,
        app.modals.stacks.job_tx.clone(),
        app.jobs.fs_suppress_handle.clone(),
        StackJobOp::RemoveFromStack {
            repo: repo.clone(),
            branch: "feat/p2".into(),
        },
        tr,
    );
    wait_until_stacks_idle(&mut app, &ctx);
    assert!(app.modals.stacks.find_entry("feat/p2").is_none());
}

fn read_http_request(s: &mut std::net::TcpStream) -> (String, String) {
    let mut raw = Vec::new();
    let mut chunk = [0u8; 2048];
    let header_end = loop {
        let n = s.read(&mut chunk).unwrap_or(0);
        if n == 0 {
            return (String::new(), String::new());
        }
        raw.extend_from_slice(&chunk[..n]);
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };
    let header_str = String::from_utf8_lossy(&raw[..header_end]).to_string();
    let content_len = header_str
        .lines()
        .find_map(|line| {
            let (k, v) = line.split_once(':')?;
            if k.trim().eq_ignore_ascii_case("content-length") {
                v.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0);
    while raw.len() < header_end + content_len {
        let n = s.read(&mut chunk).unwrap_or(0);
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..n]);
    }
    let first_line = header_str.lines().next().unwrap_or("").to_string();
    let body = String::from_utf8_lossy(&raw[header_end..(header_end + content_len).min(raw.len())])
        .to_string();
    (first_line, body)
}

fn spawn_mock_github_stack_server() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let rec_clone = Arc::clone(&recorded);
    std::thread::spawn(move || {
        for mut s in listener.incoming().take(6).flatten() {
            let (first_line, body_part) = read_http_request(&mut s);
            rec_clone.lock().unwrap().push(format!("{first_line} :: {body_part}"));

            let (status, json) = if first_line.starts_with("GET /repos/org/app/pulls") {
                (
                    "200 OK",
                    r#"[{"number":101,"title":"Part 1","state":"open","user":{"login":"dev"},"head":{"ref":"feat/p1"},"base":{"ref":"stale-base"},"updated_at":"2026-11-29T00:00:00Z","body":""}]"#,
                )
            } else if first_line.starts_with("PATCH /repos/org/app/pulls/101") {
                (
                    "200 OK",
                    r#"{"number":101,"title":"Part 1","state":"open","user":{"login":"dev"},"head":{"ref":"feat/p1"},"base":{"ref":"main"},"updated_at":"2026-11-29T00:00:00Z","body":""}"#,
                )
            } else if first_line.starts_with("POST /repos/org/app/pulls") {
                (
                    "201 Created",
                    r#"{"number":102,"title":"p2 commit","state":"open","user":{"login":"dev"},"head":{"ref":"feat/p2"},"base":{"ref":"feat/p1"},"updated_at":"2026-11-29T00:00:00Z","body":""}"#,
                )
            } else {
                ("404 Not Found", "{}")
            };
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                json.len()
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });
    (format!("http://{addr}"), recorded)
}

#[test]
fn stack_jobs_publish_and_retarget_prs_with_mock_http() {
    let (_bare, _work, mut engine, repo) = init_repo_with_bare_remote();
    engine.create_branch(&repo, "feat/p1", "main", true).unwrap();
    std::fs::write(repo.join("p1.txt"), "p1\n").unwrap();
    engine.run_git(&repo, &["add", "p1.txt"]).unwrap();
    engine.commit(&repo, "p1 commit", false, false, false).unwrap();
    engine.create_branch(&repo, "feat/p2", "feat/p1", true).unwrap();
    std::fs::write(repo.join("p2.txt"), "p2\n").unwrap();
    engine.run_git(&repo, &["add", "p2.txt"]).unwrap();
    engine.commit(&repo, "p2 commit", false, false, false).unwrap();

    engine.set_branch_stack_parent(&repo, "feat/p1", "main", None).unwrap();
    engine.set_branch_stack_parent(&repo, "feat/p2", "feat/p1", None).unwrap();

    let (base_url, recorded) = spawn_mock_github_stack_server();
    let acct = HostingAccount {
        kind: HostingProviderKind::GitHub,
        provider_name: "GitHub".into(),
        host_url: base_url,
        username: "dev".into(),
        token: "tok".into(),
        verified: true,
        ..Default::default()
    };

    let ctx = egui::Context::default();
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig {
        active_repo_path: Some(repo.clone()),
        ..WorkspaceConfig::default()
    });
    let tr = app.config.i18n();
    app.modals.stacks.busy = true;
    spawn_stack_job(
        &ctx,
        app.modals.stacks.job_tx.clone(),
        app.jobs.fs_suppress_handle.clone(),
        StackJobOp::PublishAndUpdatePrs {
            repo: repo.clone(),
            root_branch: "main".into(),
            include_root: false,
            acct,
            slug: "org/app".into(),
        },
        tr,
    );
    wait_until_stacks_idle(&mut app, &ctx);
    assert!(!app.modals.toast_is_error, "toast={}", app.modals.status_toast);
    assert_eq!(app.modals.stacks.find_entry("feat/p1").and_then(|e| e.pr_number), Some(101));
    assert_eq!(app.modals.stacks.find_entry("feat/p2").and_then(|e| e.pr_number), Some(102));

    let reqs = recorded.lock().unwrap();
    assert!(reqs.iter().any(|r| r.contains("PATCH /repos/org/app/pulls/101") && r.contains("\"base\":\"main\"")));
    assert!(reqs.iter().any(|r| r.contains("POST /repos/org/app/pulls") && r.contains("\"base\":\"feat/p1\"")));
}

#[test]
fn stacks_modal_no_overlap_no_id_clashes_all_6_langs_1024x640() {
    for populated in [false, true] {
        for lang in ALL_LANGS {
            let ctx = make_ctx_for_lang(lang);
            let mut app = CleverGitApp::new_for_test(WorkspaceConfig {
                active_perspective: WindowPerspective::Standard,
                language: lang,
                active_repo_path: Some(PathBuf::from("/tmp/cg-stacks-layout-test")),
                ..WorkspaceConfig::default()
            });
            app.modals.stacks.open = true;
            app.modals.stacks.loaded_repo = app.config.active_repo_path.clone();
            if populated {
                app.snapshot.head_branch = "feat/part2".into();
                app.modals.stacks.selected_branch = Some("feat/part2".into());
                app.modals.stacks.paused_cascade = true;
                app.modals.stacks.last_cascade_report = Some(CascadeRebaseReport {
                    status: CascadeRebaseStatus::PausedOnConflict,
                    rebased_branches: vec!["feat/part1".into()],
                    remaining_branches: vec!["feat/part3".into()],
                    conflicted_branch: Some("feat/part2".into()),
                    conflict_message: Some("conflict in lib.rs".into()),
                });
                app.modals.stacks.entries = vec![
                    BranchStackEntry { branch: "feat/part1".into(), parent: "main".into(), pr_number: Some(10), parent_head_oid: None },
                    BranchStackEntry { branch: "feat/part2".into(), parent: "feat/part1".into(), pr_number: Some(11), parent_head_oid: None },
                ];
                app.modals.stacks.trees = vec![StackTreeNode {
                    branch: "main".into(),
                    parent: None,
                    pr_number: None,
                    head_oid: "1111111".into(),
                    ahead_of_parent: 0,
                    behind_parent: 0,
                    needs_rebase: false,
                    children: vec![StackTreeNode {
                        branch: "feat/part1".into(),
                        parent: Some("main".into()),
                        pr_number: Some(10),
                        head_oid: "2222222".into(),
                        ahead_of_parent: 2,
                        behind_parent: 0,
                        needs_rebase: false,
                        children: vec![StackTreeNode {
                            branch: "feat/part2".into(),
                            parent: Some("feat/part1".into()),
                            pr_number: Some(11),
                            head_oid: "3333333".into(),
                            ahead_of_parent: 1,
                            behind_parent: 1,
                            needs_rebase: true,
                            children: Vec::new(),
                        }],
                    }],
                }];
            }

            let mut out = egui::FullOutput::default();
            for _ in 0..2 {
                out = ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 640.0))),
                        ..Default::default()
                    },
                    |c| app.render_stacks_modal(c),
                );
            }
            let tr = app.config.i18n();
            let lbl = format!("StacksModal-pop={populated}-{lang:?}");
            assert_no_id_clashes(&out.shapes, &lbl);
            assert_no_text_rect_intersections(
                &out.shapes,
                egui::vec2(1024.0, 640.0),
                &[tr.stacks_title, tr.stacks_cascade_rebase, tr.stacks_publish_prs, tr.btn_close],
                &lbl,
            );
        }
    }
}

#[test]
fn hosting_perspective_with_stacks_button_1024x640_all_6_langs() {
    for lang in ALL_LANGS {
        let ctx = make_ctx_for_lang(lang);
        let mut app = CleverGitApp::new_for_test(WorkspaceConfig {
            active_perspective: WindowPerspective::Hosting,
            language: lang,
            active_repo_path: Some(PathBuf::from("/tmp/cg-hosting-stacks-hdr")),
            ..WorkspaceConfig::default()
        });
        let mut out = egui::FullOutput::default();
        for _ in 0..2 {
            out = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 640.0))),
                    ..Default::default()
                },
                |c| app.render_obsidian_frame(c),
            );
        }
        let tr = app.config.i18n();
        let lbl = format!("HostingHeaderStacks-{lang:?}");
        assert_no_id_clashes(&out.shapes, &lbl);
        assert_no_text_rect_intersections(
            &out.shapes,
            egui::vec2(1024.0, 640.0),
            &[tr.pr_new, tr.hosting_sync_live, tr.stacks_menu_item, tr.hosting_configure_wizard],
            &lbl,
        );
    }
}

fn mk_br(name: &str, is_current: bool) -> BranchInfo {
    BranchInfo {
        name: name.into(),
        full_ref: format!("refs/heads/{name}"),
        is_current,
        is_remote: false,
        upstream: None,
        ahead: 0,
        behind: 0,
        head_oid: "abcdef1".into(),
        last_subject: "stack test".into(),
    }
}

fn mk_node(branch: &str, parent: Option<&str>, pr_number: Option<u64>, rebase: bool, children: Vec<StackTreeNode>) -> StackTreeNode {
    StackTreeNode {
        branch: branch.into(),
        parent: parent.map(str::to_string),
        pr_number,
        head_oid: "1111111".into(),
        ahead_of_parent: if parent.is_some() { 3 } else { 0 },
        behind_parent: if parent.is_some() { 2 } else { 0 },
        needs_rebase: rebase,
        children,
    }
}

#[test]
fn stacks_modal_long_names_paused_and_error_all_6_langs_1024x640() {
    let b1 = "feature/very-long-stacked-root-branch-name-for-regression-test-001";
    let b2 = "feature/very-long-stacked-child-branch-name-for-regression-test-02";
    let b3 = "feature/very-long-stacked-grandchild-branch-regression-test-000003";
    for lang in ALL_LANGS {
        let ctx = make_ctx_for_lang(lang);
        let mut app = CleverGitApp::new_for_test(WorkspaceConfig {
            active_perspective: WindowPerspective::Standard,
            language: lang,
            active_repo_path: Some(PathBuf::from("/tmp/cg-stacks-long-names")),
            ..WorkspaceConfig::default()
        });
        app.snapshot.head_branch = b3.into();
        app.snapshot.branches_local = vec![mk_br("main", false), mk_br(b1, false), mk_br(b2, false), mk_br(b3, true)];
        app.modals.stacks.open = true;
        app.modals.stacks.loaded_repo = app.config.active_repo_path.clone();
        app.modals.stacks.loaded_snapshot_gen = app.caches.snapshot_generation;
        app.modals.stacks.new_child_parent = b3.into();
        app.modals.stacks.paused_cascade = true;
        app.modals.stacks.last_cascade_report = Some(CascadeRebaseReport {
            status: CascadeRebaseStatus::PausedOnConflict,
            rebased_branches: vec![b1.into()],
            remaining_branches: vec![b3.into()],
            conflicted_branch: Some(b2.into()),
            conflict_message: Some("conflict in extremely_long_module_path.rs".into()),
        });
        app.modals.stacks.status = Some((true, "Stack operation failed: unable to cascade rebase onto upstream due to persistent merge conflict in crates/cg-app/src/modals/stacks_modal.rs".into()));
        app.modals.stacks.entries = vec![
            BranchStackEntry { branch: b1.into(), parent: "main".into(), pr_number: Some(123), parent_head_oid: None },
            BranchStackEntry { branch: b2.into(), parent: b1.into(), pr_number: Some(124), parent_head_oid: None },
            BranchStackEntry { branch: b3.into(), parent: b2.into(), pr_number: Some(125), parent_head_oid: None },
        ];
        app.modals.stacks.trees = vec![mk_node("main", None, None, false, vec![
            mk_node(b1, Some("main"), Some(123), true, vec![
                mk_node(b2, Some(b1), Some(124), true, vec![mk_node(b3, Some(b2), Some(125), true, vec![])]),
            ]),
        ])];
        app.modals.stacks.select_branch(Some(b3.into()));

        let mut out = egui::FullOutput::default();
        for _ in 0..2 {
            out = ctx.run(RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 640.0))), ..Default::default() }, |c| app.render_stacks_modal(c));
        }
        let tr = app.config.i18n();
        let lbl = format!("StacksModalLong-{lang:?}");
        assert_no_id_clashes(&out.shapes, &lbl);
        assert_no_text_rect_intersections(&out.shapes, egui::vec2(1024.0, 640.0), &[tr.stacks_title, tr.stacks_cascade_rebase, tr.stacks_publish_prs, tr.banner_open_conflict_solver, tr.banner_continue, tr.banner_abort, tr.btn_close], &lbl);
    }
}

#[test]
fn hosting_pr_detail_stacked_badge_long_branches_all_6_langs_1024x640() {
    let src_br = "feature/extremely-long-stacked-pr-source-branch-name-61-chars";
    let parent_br = "feature/extremely-long-stacked-parent-branch-name-at-64-chars-xx";
    for lang in ALL_LANGS {
        let ctx = make_ctx_for_lang(lang);
        let mut app = CleverGitApp::new_for_test(WorkspaceConfig {
            active_perspective: WindowPerspective::Hosting,
            language: lang,
            active_repo_path: Some(PathBuf::from("/tmp/cg-hosting-pr-stacked-long")),
            ..WorkspaceConfig::default()
        });
        app.snapshot.remotes = vec![RemoteInfo { name: "origin".into(), fetch_url: "https://github.com/org/app.git".into(), push_url: "https://github.com/org/app.git".into() }];
        app.hosting_ui.pull_requests = vec![PullRequestItem {
            number: 142, title: "Stacked PR detail layout regression".into(), author: "dev".into(),
            source_branch: src_br.into(), target_branch: "main".into(), state: PullRequestState::Open,
            ci_status: CiCheckStatus::Success, updated_at: "1m ago".into(), description: "Body".into(), comments: Vec::new(),
        }];
        app.hosting_ui.selected_pr_number = Some(142);
        app.modals.stacks.entries = vec![BranchStackEntry { branch: src_br.into(), parent: parent_br.into(), pr_number: Some(142), parent_head_oid: None }];

        let mut out = egui::FullOutput::default();
        for _ in 0..2 {
            out = ctx.run(RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 640.0))), ..Default::default() }, |c| app.render_obsidian_frame(c));
        }
        let tr = app.config.i18n();
        let lbl = format!("HostingStackedPrLong-{lang:?}");
        assert_no_id_clashes(&out.shapes, &lbl);
        assert_no_text_rect_intersections(&out.shapes, egui::vec2(1024.0, 640.0), &[tr.pr_new, tr.hosting_sync_live, tr.stacks_menu_item, tr.hosting_configure_wizard, tr.pr_tab_overview], &lbl);
    }
}

#[test]
fn publish_ordered_prs_ignores_closed_and_merged_pr_numbers() {
    let (_bare, _work, mut engine, repo) = init_repo_with_bare_remote();
    engine.create_branch(&repo, "feat/p1", "main", true).unwrap();
    std::fs::write(repo.join("p1.txt"), "p1\n").unwrap();
    engine.run_git(&repo, &["add", "p1.txt"]).unwrap();
    engine.commit(&repo, "p1 fresh", false, false, false).unwrap();
    engine.set_branch_stack_parent(&repo, "feat/p1", "main", Some(101)).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let rec_clone = Arc::clone(&recorded);
    std::thread::spawn(move || {
        for mut s in listener.incoming().take(4).flatten() {
            let (first_line, body_part) = read_http_request(&mut s);
            rec_clone.lock().unwrap().push(format!("{first_line} :: {body_part}"));
            let (status, json) = if first_line.starts_with("GET /repos/org/app/pulls") {
                ("200 OK", r#"[{"number":101,"title":"Old closed","state":"closed","user":{"login":"dev"},"head":{"ref":"feat/p1"},"base":{"ref":"main"},"updated_at":"2026-11-29T00:00:00Z","body":""}]"#)
            } else if first_line.starts_with("POST /repos/org/app/pulls") {
                ("201 Created", r#"{"number":201,"title":"p1 fresh","state":"open","user":{"login":"dev"},"head":{"ref":"feat/p1"},"base":{"ref":"main"},"updated_at":"2026-11-29T00:00:00Z","body":""}"#)
            } else {
                ("404 Not Found", "{}")
            };
            let resp = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}", json.len());
            let _ = s.write_all(resp.as_bytes());
        }
    });

    let acct = HostingAccount {
        kind: HostingProviderKind::GitHub, provider_name: "GitHub".into(),
        host_url: format!("http://{addr}"), username: "dev".into(), token: "tok".into(), verified: true, ..Default::default()
    };
    let ctx = egui::Context::default();
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig { active_repo_path: Some(repo.clone()), ..WorkspaceConfig::default() });
    let tr = app.config.i18n();
    app.modals.stacks.busy = true;
    spawn_stack_job(&ctx, app.modals.stacks.job_tx.clone(), app.jobs.fs_suppress_handle.clone(), StackJobOp::PublishAndUpdatePrs { repo, root_branch: "main".into(), include_root: false, acct, slug: "org/app".into() }, tr);
    wait_until_stacks_idle(&mut app, &ctx);
    assert!(!app.modals.toast_is_error, "toast={}", app.modals.status_toast);
    assert_eq!(app.modals.stacks.find_entry("feat/p1").and_then(|e| e.pr_number), Some(201));
    let reqs = recorded.lock().unwrap();
    assert!(!reqs.iter().any(|r| r.contains("PATCH /repos/org/app/pulls/101")));
    assert_eq!(reqs.iter().filter(|r| r.starts_with("POST /repos/org/app/pulls")).count(), 1);
}

#[test]
fn stacks_modal_syncs_edit_parent_detached_head_and_snapshot_refresh() {
    let tmp = tempfile::TempDir::new().expect("tempdir");
    let repo = tmp.path().to_path_buf();
    let mut engine = GitEngine::new();
    engine.run_git(&repo, &["init", "-b", "main"]).unwrap();
    engine.run_git(&repo, &["config", "user.name", "Dev"]).unwrap();
    engine.run_git(&repo, &["config", "user.email", "dev@example.com"]).unwrap();
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    engine.run_git(&repo, &["add", "a.txt"]).unwrap();
    engine.commit(&repo, "init", false, false, false).unwrap();
    engine.create_branch(&repo, "feat/a", "main", false).unwrap();
    engine.set_branch_stack_parent(&repo, "feat/a", "main", None).unwrap();

    let ctx = egui::Context::default();
    let mut app = CleverGitApp::new_for_test(WorkspaceConfig { active_repo_path: Some(repo.clone()), active_perspective: WindowPerspective::Hosting, ..WorkspaceConfig::default() });
    app.modals.stacks.entries = vec![
        BranchStackEntry { branch: "feat/a".into(), parent: "main".into(), pr_number: None, parent_head_oid: None },
        BranchStackEntry { branch: "feat/b".into(), parent: "feat/a".into(), pr_number: None, parent_head_oid: None },
    ];
    app.modals.stacks.select_branch(Some("feat/b".into()));
    assert_eq!(app.modals.stacks.edit_parent_branch, "feat/a");
    app.modals.stacks.select_branch(Some("feat/a".into()));
    assert_eq!(app.modals.stacks.edit_parent_branch, "main");

    app.snapshot.is_detached_head = true;
    app.snapshot.head_branch = "HEAD".into();
    app.snapshot.branches_local = vec![mk_br("main", false)];
    app.modals.stacks.new_child_parent.clear();
    app.modals.stacks.selected_branch = None;
    app.open_stacks_modal(&ctx);
    assert_eq!(app.modals.stacks.new_child_parent, "main");
    wait_until_stacks_idle(&mut app, &ctx);

    let prev_gen = app.modals.stacks.generation;
    app.modals.stacks.loaded_repo = Some(repo);
    app.modals.stacks.loaded_snapshot_gen = app.caches.snapshot_generation;
    app.caches.bump_snapshot();
    let _ = ctx.run(RawInput::default(), |c| app.render_stacks_modal(c));
    assert!(app.modals.stacks.generation > prev_gen);
    wait_until_stacks_idle(&mut app, &ctx);

    app.modals.stacks.loaded_repo = None;
    app.modals.stacks.loaded_snapshot_gen = 0;
    let gen_before_hydrate = app.modals.stacks.generation;
    app.hydrate_active_perspective(&ctx);
    assert!(app.modals.stacks.generation > gen_before_hydrate);
    wait_until_stacks_idle(&mut app, &ctx);
}
