use std::collections::HashSet;
use std::fs;
use std::process::Command;

use cg_core::{
    AiProviderKind, AiSettings, AppLanguage, HostingAccount, HostingProviderKind, I18n,
};
use cg_diff::FileDiffDocument;
use cg_providers::{AiAssistant, HostingIntegration, PullRequestState};
use clevergit_e2e_tests::{
    MockHttpResponse, MockHttpServer, crates_dir, make_hosting_account, project_root,
};

// =============================================================================
// F19: Live Hosting & Pull Requests REST APIs (5 tests)
// =============================================================================

fn mock_account(kind: HostingProviderKind, base_url: &str) -> HostingAccount {
    make_hosting_account(
        kind,
        kind.label(),
        base_url,
        "e2e-user",
        "tok_live_e2e_12345",
        true,
    )
}

#[test]
fn t1_f19_github_mock_pr_list_disables_sample_42_fallback() {
    // When a real repository has 0 open PRs, CleverGit must return an empty Vec (never sample #42!)
    let server = MockHttpServer::start(|req| {
        if req.path.contains("/pulls") {
            MockHttpResponse::json(200, "[]")
        } else {
            MockHttpResponse::json(404, "{}")
        }
    })
    .unwrap();

    let acct = mock_account(HostingProviderKind::SelfHostedGit, &server.base_url());
    let prs = HostingIntegration::fetch_pull_requests(&acct, "owner/repo").unwrap();
    assert!(
        prs.is_empty(),
        "empty PR response must return 0 PRs, not sample fallback: {prs:?}"
    );
    assert!(
        !server.requests().is_empty(),
        "expected HTTP GET request to mock server"
    );
}

#[test]
fn t1_f19_gitlab_nested_group_url_preserves_full_namespace() {
    let (kind, slug) = HostingIntegration::detect_from_remote_url(
        "https://gitlab.com/org/team/sub/my-repo.git",
    );
    assert_eq!(kind, HostingProviderKind::GitLab);
    assert_eq!(
        slug, "org/team/sub/my-repo",
        "GitLab nested groups must not be truncated to 2 segments!"
    );

    let (ssh_kind, ssh_slug) = HostingIntegration::detect_from_remote_url(
        "git@gitlab.com:org/team/sub/my-repo.git",
    );
    assert_eq!(ssh_kind, HostingProviderKind::GitLab);
    assert_eq!(ssh_slug, "org/team/sub/my-repo");
}

#[test]
fn t1_f19_bitbucket_datacenter_uses_rest_api_1_0_endpoints() {
    let server = MockHttpServer::start(|req| {
        if req.path.starts_with("/rest/api/1.0/projects/ENG/repos/core/pull-requests") {
            MockHttpResponse::json(
                200,
                r#"{"values":[{"id":7,"title":"DC PR","state":"OPEN","author":{"user":{"name":"alice"}},"fromRef":{"displayId":"feat"},"toRef":{"displayId":"main"}}]}"#,
            )
        } else {
            MockHttpResponse::json(404, r#"{"error":"wrong endpoint"}"#)
        }
    })
    .unwrap();

    let mut acct = mock_account(HostingProviderKind::Bitbucket, &server.base_url());
    acct.provider_name = "Bitbucket Data Center".to_string();
    let prs = HostingIntegration::fetch_pull_requests(&acct, "ENG/core").unwrap();
    assert_eq!(prs.len(), 1);
    assert_eq!(prs[0].number, 7);
    assert_eq!(prs[0].state, PullRequestState::Open);
}

#[cfg(feature = "m5_contracts")]
#[test]
fn t1_f19_pr_lifecycle_create_approve_comment_merge_close() {
    let server = MockHttpServer::start(|req| match (req.method.as_str(), req.path.as_str()) {
        ("POST", "/repos/org/app/pulls") => {
            MockHttpResponse::json(201, r#"{"number":101,"title":"New PR","state":"open","user":{"login":"alice"},"head":{"ref":"feat"},"base":{"ref":"main"}}"#)
        }
        ("POST", "/repos/org/app/pulls/101/reviews") => MockHttpResponse::json(200, r#"{"id":1}"#),
        ("POST", "/repos/org/app/pulls/101/comments") => MockHttpResponse::json(201, r#"{"id":2}"#),
        ("PUT", "/repos/org/app/pulls/101/merge") => MockHttpResponse::json(200, r#"{"merged":true}"#),
        ("PATCH", "/repos/org/app/pulls/101") => MockHttpResponse::json(200, r#"{"state":"closed"}"#),
        _ => MockHttpResponse::json(404, "{}"),
    })
    .unwrap();

    let acct = mock_account(HostingProviderKind::SelfHostedGit, &server.base_url());
    let created = HostingIntegration::create_pull_request(
        &acct,
        "org/app",
        "New PR",
        "feat",
        "main",
        "body",
    )
    .unwrap();
    assert_eq!(created.number, 101);
    HostingIntegration::approve_pull_request(&acct, "org/app", 101).unwrap();
    HostingIntegration::add_pr_comment(&acct, "org/app", 101, "src/lib.rs", 12, "LGTM").unwrap();
    HostingIntegration::merge_pull_request(&acct, "org/app", 101, true).unwrap();
    HostingIntegration::close_pull_request(&acct, "org/app", 101).unwrap();
}

#[cfg(not(feature = "m5_contracts"))]
#[test]
fn t1_f19_pr_lifecycle_create_approve_comment_merge_close() {
    let src: String = clevergit_e2e_tests::collect_rs_files(&crates_dir().join("cg-providers/src"))
        .unwrap()
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    for method in [
        "create_pull_request",
        "approve_pull_request",
        "request_changes_pull_request",
        "merge_pull_request",
        "close_pull_request",
        "add_pr_comment",
        "fetch_pr_diff",
        "fetch_ci_checks",
    ] {
        assert!(
            src.contains(method),
            "cg-providers must implement live PR API method `{method}` (M5)"
        );
    }
}

#[cfg(feature = "m5_contracts")]
#[test]
fn t1_f19_oauth2_token_refresh_and_pagination_via_shared_agent() {
    let server = MockHttpServer::start(|req| {
        if req.path == "/login/oauth/access_token" {
            MockHttpResponse::json(200, r#"{"access_token":"new_tok","refresh_token":"new_ref","expires_in":3600}"#)
        } else if req.path.contains("/pulls") && req.query.contains("page=2") {
            MockHttpResponse::json(200, r#"[{"number":2,"title":"Page 2 PR","state":"open","user":{"login":"bob"},"head":{"ref":"b"},"base":{"ref":"main"}}]"#)
        } else if req.path.contains("/pulls") {
            MockHttpResponse::json(200, r#"[{"number":1,"title":"Page 1 PR","state":"open","user":{"login":"alice"},"head":{"ref":"a"},"base":{"ref":"main"}}]"#)
                .with_header("Link", "</repos/org/app/pulls?page=2>; rel=\"next\"")
        } else {
            MockHttpResponse::json(404, "{}")
        }
    })
    .unwrap();

    let mut acct = mock_account(HostingProviderKind::SelfHostedGit, &server.base_url());
    acct.refresh_token = "old_ref".to_string();
    let prs = HostingIntegration::fetch_pull_requests(&acct, "org/app").unwrap();
    assert_eq!(prs.len(), 2, "pagination must follow Link rel=next to page 2");
    let refreshed = HostingIntegration::refresh_oauth_token(&mut acct, "cid", "csec").unwrap();
    assert_eq!(refreshed, "new_tok");
}

#[cfg(not(feature = "m5_contracts"))]
#[test]
fn t1_f19_oauth2_token_refresh_and_pagination_via_shared_agent() {
    let src: String = clevergit_e2e_tests::collect_rs_files(&crates_dir().join("cg-providers/src"))
        .unwrap()
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        src.contains("ureq::Agent") && src.contains("refresh_oauth_token"),
        "cg-providers must use shared ureq::Agent pool and implement refresh_oauth_token (M5)"
    );
}

// =============================================================================
// F20: Reliable AiAssistant (5 tests)
// =============================================================================

#[test]
fn t1_f20_explain_diff_sends_real_hunks_to_mock_llm() {
    let server = MockHttpServer::start(|_req| {
        MockHttpResponse::json(
            200,
            r#"{"response":"Explained the specific token change cleanly."}"#,
        )
    })
    .unwrap();

    let settings = AiSettings {
        provider: AiProviderKind::Ollama,
        model: "qwen2.5-coder:7b".to_string(),
        ollama_endpoint: server.base_url(),
        ..Default::default()
    };
    let diff = FileDiffDocument::compute(
        "auth.rs",
        "let old_secret = 1;\n",
        "let csprng_nonce_v2 = 42;\n",
        3,
    );
    let _ = AiAssistant::explain_diff(&settings, &diff);

    let reqs = server.requests();
    assert!(!reqs.is_empty(), "explain_diff must call configured Ollama endpoint");
    let body = &reqs[0].body;
    assert!(
        body.contains("csprng_nonce_v2") && body.contains("old_secret"),
        "explain_diff must send actual diff hunk lines to LLM, got payload:\n{body}"
    );
}

#[test]
fn t1_f20_ai_assistant_honors_commit_language_and_strips_fences() {
    let server = MockHttpServer::start(|_req| {
        MockHttpResponse::json(
            200,
            r#"{"response":"```text\nfeat(auth): aggiunge nonce CSPRNG\n```"}"#,
        )
    })
    .unwrap();

    let settings = AiSettings {
        provider: AiProviderKind::Ollama,
        model: "qwen2.5-coder:7b".to_string(),
        ollama_endpoint: server.base_url(),
        commit_language: "Italian".to_string(),
        ..Default::default()
    };
    let diff = FileDiffDocument::compute("a.rs", "let a = 1;\n", "let a = 2;\n", 1);
    let msg = AiAssistant::compose_commit_message(&settings, &[], Some(&diff)).unwrap();

    let reqs = server.requests();
    assert!(!reqs.is_empty());
    assert!(
        reqs[0].body.contains("Italian"),
        "compose_commit_message must include commit_language in prompt: {}",
        reqs[0].body
    );
    assert!(
        !msg.contains("```"),
        "Ollama response markdown fences were not stripped: {msg}"
    );
}

#[cfg(feature = "m5_contracts")]
#[test]
fn t1_f20_ai_assistant_returns_err_instead_of_fake_merge_on_failure() {
    let settings = AiSettings {
        provider: AiProviderKind::Ollama,
        ollama_endpoint: "http://127.0.0.1:1".to_string(),
        ..Default::default()
    };
    let region = cg_diff::ConflictRegion {
        id: 0,
        ours_label: "HEAD".into(),
        theirs_label: "feat".into(),
        ours_lines: vec!["ours".into()],
        working_tree_ours_lines: vec!["ours".into()],
        base_lines: vec!["base".into()],
        theirs_lines: vec!["theirs".into()],
        working_tree_theirs_lines: vec!["theirs".into()],
        choice: cg_diff::ConflictChoice::Unresolved,
        has_markers: true,
    };
    let res = AiAssistant::resolve_conflict_region(&settings, "f.rs", &region, None);
    assert!(res.is_err(), "offline LLM must return Err, never fake ours+theirs concat");
}

#[cfg(not(feature = "m5_contracts"))]
#[test]
fn t1_f20_ai_assistant_returns_err_instead_of_fake_merge_on_failure() {
    let src: String = clevergit_e2e_tests::collect_rs_files(&crates_dir().join("cg-providers/src"))
        .unwrap()
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        src.contains("AiError"),
        "AiAssistant must return Result<_, AiError> instead of swallowing errors (M5)"
    );
}

#[test]
fn t1_f20_ai_settings_expose_configurable_timeouts() {
    let core_src: String = clevergit_e2e_tests::collect_rs_files(&crates_dir().join("cg-core/src"))
        .unwrap()
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        core_src.contains("timeout"),
        "AiSettings must expose configurable timeout fields (Ollama 30s / Cloud 20s)"
    );
}

#[test]
fn t1_f20_agy_cli_reads_prompt_via_stdin_not_argv() {
    let prov_src: String = clevergit_e2e_tests::collect_rs_files(&crates_dir().join("cg-providers/src"))
        .unwrap()
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !prov_src.contains(".arg(&full_prompt)"),
        "agy CLI must not pass full_prompt on argv (ps aux exposure); pass via stdin"
    );
}

// =============================================================================
// F21: 100% i18n, CJK Fonts & Quality Gate (5 tests)
// =============================================================================

#[test]
fn t1_f21_all_six_languages_have_non_empty_unique_i18n_fields() {
    let langs = AppLanguage::all();
    assert_eq!(langs.len(), 6);
    let mut codes = HashSet::new();
    for lang in langs {
        codes.insert(lang.code());
        let tr = I18n::for_lang(*lang);
        let serialized = format!(
            "{}|{}|{}|{}|{}",
            tr.menu_repository, tr.menu_edit, tr.btn_commit, tr.dock_changes, tr.prefs_title
        );
        assert!(!serialized.contains("||"), "empty I18n field in {:?}", lang);
    }
    assert_eq!(codes.len(), 6);
}

#[test]
fn t1_f21_oauth_callback_html_supports_japanese_and_escapes_provider() {
    let html = HostingIntegration::build_oauth_callback_html("<script>alert(1)</script>", true, "");
    assert!(
        html.contains("ja:") || html.contains("ja :"),
        "OAuth callback HTML must support Japanese (ja) localization"
    );
    assert!(
        !html.contains("<script>alert(1)</script>"),
        "OAuth callback HTML failed to escape provider XSS payload!"
    );
}

#[test]
fn t1_f21_cjk_font_fallback_and_sys_locale_present() {
    let i18n_src = fs::read_to_string(crates_dir().join("cg-core/src/i18n.rs")).unwrap();
    assert!(
        i18n_src.contains("sys_locale"),
        "AppLanguage::detect_system() must use sys_locale crate for Windows/macOS/Linux"
    );

    let cg_app_src: String = clevergit_e2e_tests::collect_rs_files(&crates_dir().join("cg-app/src"))
        .unwrap()
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        cg_app_src.contains("NotoSansCJK") || cg_app_src.contains("DroidSansFallback"),
        "cross-platform CJK font fallback must be configured in cg-app"
    );
}

#[test]
fn t1_f21_workspace_has_at_least_80_tests() {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let out = Command::new(cargo)
        .current_dir(project_root())
        .args(["test", "--workspace", "--", "--list"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    let test_count = stdout.lines().filter(|l| l.ends_with(": test")).count();
    assert!(
        test_count >= 80,
        "workspace must have >= 80 automated tests, currently {test_count}"
    );
}

#[test]
fn t1_f21_cargo_clippy_workspace_zero_warnings() {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let out = Command::new(cargo)
        .current_dir(project_root())
        .args(["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "cargo clippy --workspace --all-targets -- -D warnings failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
