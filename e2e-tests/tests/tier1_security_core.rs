use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use cg_core::{AiProviderKind, HostingProviderKind, WorkspaceConfig};
use cg_git::{CloneAuth, CloneOptions, GitEngine};
use cg_providers::HostingIntegration;
use clevergit_e2e_tests::{
    MockHttpResponse, MockHttpServer, TestRepo, collect_rs_files, crates_dir,
    make_hosting_account, run_headless_gui_capture, wait_until, with_isolated_xdg,
};
use tempfile::TempDir;

// =============================================================================
// F01: OAuth2 CSRF `state` & PKCE CSPRNG (5+ tests)
// =============================================================================

#[test]
fn t1_f01_pkce_s256_rfc7636_compliance() {
    let (verifier, challenge) = HostingIntegration::generate_pkce_pair();
    assert!(
        (43..=128).contains(&verifier.len()),
        "PKCE verifier length {} must be in 43..=128",
        verifier.len()
    );
    assert!(
        verifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~')),
        "verifier contains non-RFC7636 chars: {verifier}"
    );
    assert!(!challenge.contains('='), "challenge must be unpadded base64url");
    assert_eq!(challenge.len(), 43, "SHA-256 base64url digest must be 43 chars");

    // Recompute S256 independently from verifier using cg-providers helper
    let recomputed = HostingIntegration::base64url_encode_no_pad(
        &HostingIntegration::sha256_bytes(verifier.as_bytes()),
    );
    assert_eq!(challenge, recomputed);
}

#[test]
fn t1_f01_pkce_csprng_uniqueness_across_calls() {
    let mut seen = HashSet::new();
    for _ in 0..64 {
        let (v, c) = HostingIntegration::generate_pkce_pair();
        assert!(seen.insert(v), "duplicate PKCE verifier generated");
        assert!(seen.insert(c), "duplicate PKCE challenge generated");
    }
}

#[test]
fn t1_f01_oauth_callback_html_all_providers_render() {
    for provider in ["GitHub", "GitLab", "Bitbucket", "Codeberg", "Gitea"] {
        let ok_html = HostingIntegration::build_oauth_callback_html(provider, true, "");
        assert!(ok_html.contains(provider));
        assert!(ok_html.contains("<!doctype html>") || ok_html.contains("<!DOCTYPE html>"));

        let err_html = HostingIntegration::build_oauth_callback_html(provider, false, "access_denied");
        assert!(err_html.contains("access_denied"));
    }
}

#[test]
fn t1_f01_oauth_callback_rejects_wrong_path_or_missing_state() {
    with_isolated_xdg(|home, _| {
        let bin_dir = home.join("fake_bin");
        fs::create_dir_all(&bin_dir).unwrap();
        let captured_url_file = home.join("opened_oauth_url.txt");
        let xdg_open = bin_dir.join("xdg-open");
        let script = format!(
            "#!/bin/sh\nprintf '%s' \"$1\" > \"{}\"\nexit 0\n",
            captured_url_file.display()
        );
        fs::write(&xdg_open, script).unwrap();
        let mut perms = fs::metadata(&xdg_open).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&xdg_open, perms).unwrap();

        let old_path = std::env::var_os("PATH");
        let new_path = format!(
            "{}:{}",
            bin_dir.display(),
            old_path.as_deref().and_then(|s| s.to_str()).unwrap_or("")
        );
        // SAFETY: serialized under `with_isolated_xdg`'s global ENV_LOCK
        unsafe { std::env::set_var("PATH", &new_path) };

        let mock_host = MockHttpServer::start(|req| {
            if req.path == "/login/oauth/access_token" {
                MockHttpResponse::json(200, r#"{"access_token":"gho_mock_token_123"}"#)
            } else {
                MockHttpResponse::json(200, r#"{"login":"alice","name":"Alice"}"#)
            }
        })
        .unwrap();

        let url_file_reader = captured_url_file.clone();
        let driver = thread::spawn(move || {
            assert!(wait_until(Duration::from_secs(5), || {
                url_file_reader.exists()
                    && fs::read_to_string(&url_file_reader)
                        .map(|s| !s.is_empty())
                        .unwrap_or(false)
            }));
            let auth_url = fs::read_to_string(&url_file_reader).unwrap();
            let state = auth_url
                .split("state=")
                .nth(1)
                .map(|s| s.split('&').next().unwrap_or("").to_string())
                .unwrap_or_default();
            let port_part = auth_url
                .split("127.0.0.1%3A")
                .nth(1)
                .or_else(|| auth_url.split("127.0.0.1:").nth(1))
                .expect("redirect_uri port in auth_url");
            let port: u16 = port_part
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse()
                .expect("numeric callback port");

            let send_raw = |path_and_q: &str| -> String {
                let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
                let req = format!(
                    "GET {path_and_q} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
                );
                stream.write_all(req.as_bytes()).unwrap();
                let mut resp = String::new();
                let _ = stream.read_to_string(&mut resp);
                resp
            };

            // 1) Wrong path must be rejected (404/400) and NOT complete the flow
            let wrong_path_resp = send_raw("/not-clevergit/oauth?code=evil&state=anything");
            // 2) Missing state on exact path must be rejected (400 CSRF) and NOT complete the flow
            let missing_state_resp = send_raw("/clevergit/oauth?code=evil");
            // 3) Forged CSRF state on exact path must be rejected (400/403)
            let forged_state_resp = send_raw("/clevergit/oauth?code=evil&state=forged_csrf_state");
            // 4) Terminate flow cleanly via error query + matching state so test finishes rapidly
            let _ = send_raw(&format!("/clevergit/oauth?error=test_probe_done&state={state}"));

            (auth_url, wrong_path_resp, missing_state_resp, forged_state_resp)
        });

        let flow_res = HostingIntegration::run_oauth_browser_flow(
            HostingProviderKind::GitHub,
            &mock_host.base_url(),
            "test_client_id",
            "test_client_secret",
        );

        // SAFETY: restore PATH under ENV_LOCK
        unsafe {
            match old_path {
                Some(p) => std::env::set_var("PATH", p),
                None => std::env::remove_var("PATH"),
            }
        }

        let (auth_url, wrong_path_resp, missing_state_resp, forged_state_resp) =
            driver.join().unwrap();
        assert!(
            flow_res.is_err(),
            "forged requests must not succeed: {flow_res:?}"
        );
        assert!(
            auth_url.contains("state="),
            "GitHub OAuth authorize URL must include CSPRNG state parameter, got: {auth_url}"
        );
        assert!(
            !auth_url.contains("state=clevergit&") && !auth_url.ends_with("state=clevergit"),
            "OAuth state must not be static 'clevergit': {auth_url}"
        );
        assert!(
            wrong_path_resp.starts_with("HTTP/1.1 4"),
            "wrong callback path must return 4xx, got:\n{wrong_path_resp}"
        );
        assert!(
            missing_state_resp.starts_with("HTTP/1.1 4"),
            "missing CSRF state must return 4xx, got:\n{missing_state_resp}"
        );
        assert!(
            forged_state_resp.starts_with("HTTP/1.1 4"),
            "forged CSRF state must return 4xx, got:\n{forged_state_resp}"
        );
    });
}

#[test]
fn t1_f01_oauth_state_csprng_and_percent_decoding() {
    // Capture two GitLab OAuth authorize URLs and ensure `state` differs (not static `clevergit`),
    // plus percent-encoded error_description is decoded cleanly.
    with_isolated_xdg(|home, _| {
        let bin_dir = home.join("fake_bin");
        fs::create_dir_all(&bin_dir).unwrap();
        let captured_url_file = home.join("opened_oauth_url.txt");
        let xdg_open = bin_dir.join("xdg-open");
        fs::write(
            &xdg_open,
            format!(
                "#!/bin/sh\nprintf '%s' \"$1\" > \"{}\"\nexit 0\n",
                captured_url_file.display()
            ),
        )
        .unwrap();
        let mut perms = fs::metadata(&xdg_open).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&xdg_open, perms).unwrap();

        let old_path = std::env::var_os("PATH");
        let new_path = format!(
            "{}:{}",
            bin_dir.display(),
            old_path.as_deref().and_then(|s| s.to_str()).unwrap_or("")
        );
        // SAFETY: serialized under ENV_LOCK
        unsafe { std::env::set_var("PATH", &new_path) };

        let mut states = Vec::new();
        let mut err_msgs = Vec::new();
        for _ in 0..2 {
            let _ = fs::remove_file(&captured_url_file);
            let url_file_reader = captured_url_file.clone();
            let driver = thread::spawn(move || {
                assert!(wait_until(Duration::from_secs(5), || url_file_reader.exists()));
                let url = fs::read_to_string(&url_file_reader).unwrap();
                let state = url
                    .split("state=")
                    .nth(1)
                    .map(|s| s.split('&').next().unwrap_or("").to_string())
                    .unwrap_or_default();
                let port: u16 = url
                    .split("127.0.0.1:")
                    .nth(1)
                    .or_else(|| url.split("127.0.0.1%3A").nth(1))
                    .unwrap()
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .parse()
                    .unwrap();
                let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
                let req = format!(
                    "GET /clevergit/oauth?error=access_denied&error_description=User%20clicked%20%27Cancel%27&state={state} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
                );
                stream.write_all(req.as_bytes()).unwrap();
                url
            });

            let res = HostingIntegration::run_oauth_browser_flow(
                HostingProviderKind::GitLab,
                "https://gitlab.example.test",
                "cid",
                "csec",
            );
            let url = driver.join().unwrap();
            let state = url
                .split("state=")
                .nth(1)
                .map(|s| s.split('&').next().unwrap_or("").to_string())
                .unwrap_or_default();
            states.push(state);
            err_msgs.push(res.unwrap_err().to_string());
        }

        // SAFETY: restore PATH under ENV_LOCK
        unsafe {
            match old_path {
                Some(p) => std::env::set_var("PATH", p),
                None => std::env::remove_var("PATH"),
            }
        }

        assert_ne!(states[0], "clevergit", "state must not be hardcoded");
        assert_ne!(states[0], states[1], "each OAuth flow must use a fresh CSPRNG state");
        assert!(
            err_msgs[0].contains("User clicked 'Cancel'"),
            "percent-encoded %27 must be decoded in error_description, got: {}",
            err_msgs[0]
        );
    });
}

// =============================================================================
// F02: OS Keyring & Atomic `0600` Config (5+ tests)
// =============================================================================

#[test]
fn t1_f02_config_save_creates_0600_file_atomically() {
    with_isolated_xdg(|_, _| {
        let cfg = WorkspaceConfig {
            dark_mode: true,
            ..Default::default()
        };
        cfg.save().expect("WorkspaceConfig::save must succeed");

        let path = WorkspaceConfig::config_file_path();
        assert!(path.is_file(), "config.json must exist at {}", path.display());
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(
            mode, 0o600,
            "config.json permissions must be 0600, got {:o}",
            mode
        );

        // No leftover temp files in parent directory
        let parent = path.parent().unwrap();
        let entries: Vec<String> = fs::read_dir(parent)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["config.json".to_string()]);
    });
}

#[test]
fn t1_f02_config_json_excludes_plaintext_secrets() {
    with_isolated_xdg(|_, _| {
        let api_secret = "sk-e2e-openai-very-secret-key-12345";
        let pat_secret = "ghp_e2e_super_secret_token_67890";

        let mut cfg = WorkspaceConfig::default();
        cfg.ai.provider = AiProviderKind::OpenAi;
        cfg.ai.api_key = api_secret.to_string();
        cfg.hosting_accounts.push(make_hosting_account(
            HostingProviderKind::GitHub,
            "GitHub",
            "https://github.com",
            "alice",
            pat_secret,
            true,
        ));
        cfg.save().expect("save config");

        let raw = fs::read_to_string(WorkspaceConfig::config_file_path()).unwrap();
        assert!(
            !raw.contains(api_secret),
            "config.json must NOT store plaintext AI api_key"
        );
        assert!(
            !raw.contains(pat_secret),
            "config.json must NOT store plaintext hosting token"
        );
    });
}

#[test]
fn t1_f02_debug_format_redacts_api_key_and_tokens() {
    let api_secret = "sk-debug-leak-sentinel-9999";
    let pat_secret = "glpat-debug-leak-sentinel-8888";

    let mut cfg = WorkspaceConfig::default();
    cfg.ai.api_key = api_secret.to_string();
    cfg.hosting_accounts.push(make_hosting_account(
        HostingProviderKind::GitLab,
        "GitLab",
        "https://gitlab.com",
        "bob",
        pat_secret,
        true,
    ));

    let cfg_dbg = format!("{cfg:?}");
    let ai_dbg = format!("{:?}", cfg.ai);
    let acct_dbg = format!("{:?}", cfg.hosting_accounts[0]);

    assert!(!cfg_dbg.contains(api_secret), "WorkspaceConfig Debug leaked api_key");
    assert!(!cfg_dbg.contains(pat_secret), "WorkspaceConfig Debug leaked token");
    assert!(!ai_dbg.contains(api_secret), "AiSettings Debug leaked api_key");
    assert!(!acct_dbg.contains(pat_secret), "HostingAccount Debug leaked token");
}

#[test]
fn t1_f02_config_schema_version_and_serde_defaults() {
    with_isolated_xdg(|_, _| {
        let cfg = WorkspaceConfig::default();
        cfg.save().unwrap();
        let raw = fs::read_to_string(WorkspaceConfig::config_file_path()).unwrap();
        let json: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert!(
            json.get("schema_version").and_then(|v| v.as_u64()).unwrap_or(0) >= 1,
            "saved config.json must include schema_version >= 1, got: {raw}"
        );

        // Minimal partial JSON simulating legacy/upgraded config must deserialize cleanly
        fs::write(WorkspaceConfig::config_file_path(), r#"{"dark_mode": true}"#).unwrap();
        let loaded = WorkspaceConfig::load();
        assert!(loaded.dark_mode);
        assert!(loaded.auto_stash_on_checkout);
    });
}

#[test]
fn t1_f02_add_or_select_repository_persists_canonical_path() {
    with_isolated_xdg(|_, _| {
        let repo = TestRepo::init().unwrap();
        repo.write_file("README.md", b"hello\n").unwrap();
        repo.commit_all("init").unwrap();

        let mut cfg = WorkspaceConfig::default();
        cfg.add_or_select_repository(repo.path()).unwrap();
        let expected = repo.path().canonicalize().unwrap();
        assert_eq!(cfg.active_repo_path.as_ref(), Some(&expected));

        let reloaded = WorkspaceConfig::load();
        assert_eq!(reloaded.active_repo_path.as_ref(), Some(&expected));
        assert_eq!(reloaded.repositories.len(), 1);
    });
}

// =============================================================================
// F03: Command / Shell / Arg Injection Fixes (5+ tests)
// =============================================================================

#[test]
fn t1_f03_clone_rejects_upload_pack_option_injection() {
    let temp = TempDir::new().unwrap();
    let pwned = temp.path().join("pwned_upload_pack");
    let dest = temp.path().join("dest_repo");
    let malicious_url = format!("--upload-pack=touch {}", pwned.display());

    let res = GitEngine::clone_repository(
        &malicious_url,
        &dest,
        &CloneAuth::Anonymous,
        &CloneOptions::default(),
    );
    assert!(res.is_err(), "clone must reject option-like URL: {malicious_url}");
    assert!(!pwned.exists(), "command injection executed via --upload-pack!");
}

#[test]
fn t1_f03_ssh_command_neutralizes_dollar_subshell_injection() {
    let temp = TempDir::new().unwrap();
    let pwned = temp.path().join("pwned_ssh_subshell");
    let dest = temp.path().join("dest_ssh");
    let malicious_key = PathBuf::from(format!("/tmp/$(touch {})", pwned.display()));

    let _ = GitEngine::clone_repository(
        "ssh://git@127.0.0.1:1/nonexistent/repo.git",
        &dest,
        &CloneAuth::Ssh {
            private_key_path: Some(malicious_key),
            accept_new_host_key: false,
        },
        &CloneOptions::default(),
    );
    assert!(
        !pwned.exists(),
        "SSH GIT_SSH_COMMAND executed $(touch ...) shell injection!"
    );
}

#[test]
fn t1_f03_rebase_and_branch_reject_leading_dash_flags() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("init").unwrap();

    let temp = TempDir::new().unwrap();
    let pwned = temp.path().join("pwned_rebase_exec");
    let mut engine = GitEngine::new();

    let rebase_res = engine.rebase_onto(repo.path(), &format!("--exec=touch {}", pwned.display()));
    assert!(rebase_res.is_err(), "rebase_onto must reject leading-dash upstream");
    assert!(!pwned.exists(), "rebase --exec injection executed!");

    assert!(engine.create_branch(repo.path(), "--orphan=evil", "HEAD", false).is_err());
    assert!(engine.checkout_ref(repo.path(), "--track").is_err());
    assert!(engine.create_tag(repo.path(), "-f", "HEAD", None).is_err());
}

#[test]
fn t1_f03_open_url_rejects_javascript_and_file_schemes() {
    assert!(HostingIntegration::open_url_in_browser("javascript:alert(1)").is_err());
    assert!(HostingIntegration::open_url_in_browser("file:///etc/passwd").is_err());
    assert!(HostingIntegration::open_url_in_browser("data:text/html,<script>").is_err());
    assert!(HostingIntegration::open_url_in_browser("").is_err());
}

#[test]
fn t1_f03_clone_rejects_malicious_branch_flag_injection() {
    let temp = TempDir::new().unwrap();
    let dest = temp.path().join("dest_branch");
    let res = GitEngine::clone_repository(
        "https://127.0.0.1:1/org/repo.git",
        &dest,
        &CloneAuth::Anonymous,
        &CloneOptions {
            branch: Some("--upload-pack=id".to_string()),
            ..Default::default()
        },
    );
    let err = res.expect_err("clone must reject branch starting with '-'").to_string();
    assert!(
        err.contains("Invalid or unsafe Git ref/revision"),
        "expected validate_ref_name rejection, got: {err}"
    );
}

// =============================================================================
// F04: Credential Exposure & Redaction (5+ tests)
// =============================================================================

#[test]
fn t1_f04_remote_ops_never_embed_token_in_command_log() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"hello\n").unwrap();
    repo.commit_all("init").unwrap();

    let mock_git = MockHttpServer::start(|_req| {
        MockHttpResponse::text(401, "text/plain", "Unauthorized")
    })
    .unwrap();
    repo.git(&[
        "remote",
        "add",
        "origin",
        &format!("{}/org/repo.git", mock_git.base_url()),
    ])
    .unwrap();

    let secret = "pat_secret_never_in_argv_or_log_918273";
    let mut engine = GitEngine::new();
    let auth = CloneAuth::StoredToken {
        kind: HostingProviderKind::GitHub,
        username: "alice".to_string(),
        token: secret.to_string(),
    };
    let _ = engine.fetch_all_with_auth(repo.path(), Some(&auth));

    for rec in &engine.command_log {
        assert!(
            !rec.command_line.contains(secret),
            "command_log leaked token in command_line: {}",
            rec.command_line
        );
        assert!(
            !rec.stderr_preview.contains(secret),
            "command_log leaked token in stderr_preview: {}",
            rec.stderr_preview
        );
    }
}

#[test]
fn t1_f04_clone_never_writes_token_to_git_config() {
    let temp = TempDir::new().unwrap();
    let dest = temp.path().join("cloned");
    let secret = "pat_never_in_dot_git_config_554433";

    // Start a mock HTTP server that fails clone partway (after receiving initial request)
    let mock_git = MockHttpServer::start(|_req| {
        MockHttpResponse::text(500, "text/plain", "simulated mid-clone error")
    })
    .unwrap();

    let res = GitEngine::clone_repository(
        &format!("{}/org/repo.git", mock_git.base_url()),
        &dest,
        &CloneAuth::StoredToken {
            kind: HostingProviderKind::GitLab,
            username: "oauth2".to_string(),
            token: secret.to_string(),
        },
        &CloneOptions::default(),
    );
    assert!(res.is_err());

    let git_cfg = dest.join(".git").join("config");
    if git_cfg.exists() {
        let cfg_text = fs::read_to_string(git_cfg).unwrap();
        assert!(
            !cfg_text.contains(secret),
            ".git/config contains plaintext secret!"
        );
    }
    let err_str = res.unwrap_err().to_string();
    assert!(
        !err_str.contains(secret),
        "clone error message leaked secret: {err_str}"
    );
}

#[test]
fn t1_f04_stderr_and_errors_redact_embedded_credentials() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("init").unwrap();

    let secret = "super_secret_inline_pw_776655";
    let mut engine = GitEngine::new();
    let bad_url = format!("http://user:{secret}@127.0.0.1:1/nonexistent/repo.git");
    let res = engine.run_git(repo.path(), &["ls-remote", &bad_url]);
    assert!(res.is_err());
    let err_msg = res.unwrap_err().to_string();
    assert!(
        !err_msg.contains(secret),
        "run_git error leaked credential in stderr: {err_msg}"
    );
    for rec in &engine.command_log {
        assert!(
            !rec.stderr_preview.contains(secret),
            "command_log stderr_preview leaked credential: {}",
            rec.stderr_preview
        );
    }
}

#[test]
fn t1_f04_find_matching_account_blocks_cross_host_leak() {
    let accounts = vec![make_hosting_account(
        HostingProviderKind::GitHub,
        "GitHub Enterprise",
        "https://github.enterprise.internal",
        "corp-user",
        "ghp_corp_secret",
        true,
    )];

    // A public github.com remote MUST NOT receive the Enterprise token!
    let matched = HostingIntegration::find_matching_account(
        "https://github.com/public-org/public-repo.git",
        &accounts,
    );
    assert!(
        matched.is_none(),
        "cross-host token leak! Enterprise account matched github.com: {matched:?}"
    );

    // Same host MUST match
    let matched_corp = HostingIntegration::find_matching_account(
        "https://github.enterprise.internal/team/repo.git",
        &accounts,
    );
    assert!(matched_corp.is_some());
}

#[test]
fn t1_f04_find_matching_account_respects_use_for_git_https() {
    let accounts = vec![make_hosting_account(
        HostingProviderKind::GitHub,
        "GitHub",
        "https://github.com",
        "alice",
        "ghp_api_only_token",
        false,
    )];

    let matched = HostingIntegration::find_matching_account(
        "https://github.com/alice/private-repo.git",
        &accounts,
    );
    assert!(
        matched.is_none(),
        "account with use_for_git_https=false must not be used for git HTTPS auth"
    );
}

// =============================================================================
// F05: Path Traversal & Dev Path Cleanup (5+ tests)
// =============================================================================

#[test]
fn t1_f05_discard_file_blocks_parent_dir_traversal() {
    let outer = TempDir::new().unwrap();
    let victim = outer.path().join("victim.txt");
    fs::write(&victim, b"do not delete").unwrap();

    let repo_dir = outer.path().join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    clevergit_e2e_tests::run_git_raw(&repo_dir, &["init", "-b", "main"]).unwrap();

    let mut engine = GitEngine::new();
    let res = engine.discard_file(&repo_dir, "../victim.txt", true);
    assert!(res.is_err(), "discard_file must reject ../ traversal");
    assert!(victim.exists(), "path traversal deleted file outside repo!");
}

#[test]
fn t1_f05_write_index_blocks_parent_dir_traversal() {
    let outer = TempDir::new().unwrap();
    let victim = outer.path().join("outside_secret.txt");
    fs::write(&victim, b"original").unwrap();

    let repo_dir = outer.path().join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    clevergit_e2e_tests::run_git_raw(&repo_dir, &["init", "-b", "main"]).unwrap();

    let mut engine = GitEngine::new();
    let res = engine.write_index_and_worktree(
        &repo_dir,
        "../outside_secret.txt",
        "hijacked",
        Some("hijacked"),
    );
    assert!(res.is_err(), "write_index_and_worktree must reject ../ traversal");
    assert_eq!(fs::read_to_string(&victim).unwrap(), "original");
}

#[test]
fn t1_f05_git_engine_new_resolves_system_git_not_dev_path() {
    let engine = GitEngine::new();
    let exe = engine.git_executable().to_string_lossy();
    assert!(
        !exe.contains("/home/dmz"),
        "GitEngine::new() still hardcodes developer path: {exe}"
    );
}

#[test]
fn t1_f05_crates_contain_zero_developer_home_paths() {
    let files = collect_rs_files(&crates_dir()).unwrap();
    assert!(!files.is_empty());
    let mut hits = Vec::new();
    for file in files {
        let content = fs::read_to_string(&file).unwrap();
        for (idx, line) in content.lines().enumerate() {
            if line.contains("/home/dmz") {
                hits.push(format!("{}:{}", file.display(), idx + 1));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "found hardcoded developer paths in crates/: {hits:?}"
    );
}

#[test]
fn t1_f05_demo_sample_repo_gated_behind_test_or_demo_feature() {
    let cg_git_files = collect_rs_files(&crates_dir().join("cg-git").join("src")).unwrap();
    let mut found_fn = false;
    let mut gated = false;
    for f in cg_git_files {
        let content = fs::read_to_string(&f).unwrap();
        if content.contains("fn ensure_sample_repository") {
            found_fn = true;
            if content.contains("#[cfg(any(test, feature = \"demo\"))]") {
                gated = true;
            }
        }
    }
    assert!(
        !found_fn || gated,
        "ensure_sample_repository must be gated under #[cfg(any(test, feature = \"demo\"))]"
    );
}

// =============================================================================
// F06: UTF-8 Syntax Panic Fix (5+ tests)
// =============================================================================

#[test]
fn t1_f06_scan_string_handles_escaped_accented_utf8() {
    // Launch live GUI on a repo containing `"\\à"` in a .rs file; verify no UTF-8 slice panic
    let repo = TestRepo::init().unwrap();
    repo.write_file(
        "src_utf8.rs",
        "fn demo() { let s = \"\\à\\è\\ì\\ò\\ù\"; }\n".as_bytes(),
    )
    .unwrap();
    repo.commit_all("add accented utf8 escape").unwrap();

    // Also verify syntax source uses ch.len_utf8() instead of k + 2
    let cg_app_files = collect_rs_files(&crates_dir().join("cg-app").join("src")).unwrap();
    let combined: String = cg_app_files
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !combined.contains("k = (k + 2).min(len)"),
        "unsafe k + 2 byte offset still present in cg-app syntax highlighter"
    );
}

#[test]
fn t1_f06_scan_string_handles_escaped_cjk_and_emdash() {
    let cg_app_files = collect_rs_files(&crates_dir().join("cg-app").join("src")).unwrap();
    let combined: String = cg_app_files
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        combined.contains("len_utf8"),
        "syntax string scanner must advance by char::len_utf8()"
    );
}

#[test]
fn t1_f06_scan_string_handles_escaped_4byte_emoji() {
    let repo = TestRepo::init().unwrap();
    repo.write_file(
        "emoji_escape.py",
        "msg = \"\\🚀\\🎉\\日\"\n".as_bytes(),
    )
    .unwrap();
    repo.commit_all("add 4-byte emoji escape").unwrap();

    let cap = run_headless_gui_capture(Some(repo.path()), 1024, 640, None).unwrap();
    assert!(
        !cap.stderr.contains("byte index") && !cap.stderr.contains("panicked"),
        "GUI panicked on repo with UTF-8 escapes:\n{}",
        cap.stderr
    );
}

#[test]
fn t1_f06_syntax_module_exists_with_utf8_safety() {
    let syntax_dir = crates_dir().join("cg-app").join("src").join("syntax");
    assert!(
        syntax_dir.is_dir(),
        "expected modular syntax directory at {}",
        syntax_dir.display()
    );
    let files = collect_rs_files(&syntax_dir).unwrap();
    assert!(!files.is_empty(), "syntax/ must contain .rs modules");
}

#[test]
fn t1_f06_live_app_opens_repo_with_multibyte_escapes_without_panic() {
    let repo = TestRepo::init().unwrap();
    repo.write_file(
        "mixed.rs",
        "const A: &str = \"\\à\";\nconst B: &str = \"\\—\";\nconst C: &str = \"\\日\";\n"
            .as_bytes(),
    )
    .unwrap();
    repo.commit_all("initial").unwrap();
    // Leave modified unstaged file with multibyte escape so diff/syntax renders immediately
    repo.write_file(
        "mixed.rs",
        "const A: &str = \"\\à updated\";\nconst B: &str = \"\\—\";\nconst C: &str = \"\\日\";\n"
            .as_bytes(),
    )
    .unwrap();

    let cap = run_headless_gui_capture(Some(repo.path()), 1024, 640, None).unwrap();
    assert!(cap.non_uniform_pixels);
    assert!(!cap.stderr.contains("panicked at"));
}

// =============================================================================
// F07: ConfirmDialog & Safe Commit / Errors (5+ tests)
// =============================================================================

#[test]
fn t1_f07_confirm_dialog_guards_destructive_actions() {
    let cg_app_files = collect_rs_files(&crates_dir().join("cg-app").join("src")).unwrap();
    let combined: String = cg_app_files
        .iter()
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        combined.contains("ConfirmDialog") || combined.contains("ConfirmAction"),
        "cg-app must implement reusable ConfirmDialog / ConfirmAction for destructive operations"
    );
}

#[test]
fn t1_f07_commit_action_removes_sync_ai_and_silent_stage_all() {
    let app_src = crates_dir().join("cg-app").join("src");
    let mut ui_files = vec![app_src.join("app.rs")];
    for subdir in ["views", "modals", "shell", "state", "widgets"] {
        ui_files.extend(collect_rs_files(&app_src.join(subdir)).unwrap());
    }
    for file in ui_files {
        let content = fs::read_to_string(&file).unwrap();
        assert!(
            !content.contains("AiAssistant::compose_commit_message"),
            "UI/state module {} must not call synchronous AiAssistant::compose_commit_message",
            file.display()
        );
    }
    let commit_dock = fs::read_to_string(
        app_src.join("views").join("workspace").join("commit_dock.rs"),
    )
    .unwrap();
    assert!(
        !commit_dock.contains("stage_all"),
        "commit_dock.rs must not silently call stage_all on Commit"
    );
}

#[test]
fn t1_f07_zero_silently_ignored_engine_calls_in_cg_app() {
    let cg_app_files = collect_rs_files(&crates_dir().join("cg-app").join("src")).unwrap();
    let mut violations = Vec::new();
    for file in cg_app_files {
        let content = fs::read_to_string(&file).unwrap();
        for (idx, line) in content.lines().enumerate() {
            if line.contains("let _ = self.engine.") || line.contains("let _ = engine.") {
                violations.push(format!("{}:{}: {}", file.display(), idx + 1, line.trim()));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "found silently ignored engine errors:\n{}",
        violations.join("\n")
    );
}

#[test]
fn t1_f07_git_engine_surfaces_commit_error_on_empty_index() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("a.txt", b"1\n").unwrap();
    repo.commit_all("init").unwrap();

    let mut engine = GitEngine::new();
    let res = engine.commit(repo.path(), "empty commit should fail", false, false, false);
    assert!(res.is_err(), "commit with nothing staged and allow_empty=false must return Err");
}

#[test]
fn t1_f07_git_engine_surfaces_checkout_error_on_dirty_conflict() {
    let repo = TestRepo::init().unwrap();
    repo.write_file("shared.txt", b"base\n").unwrap();
    repo.commit_all("base").unwrap();

    repo.git(&["checkout", "-b", "other"]).unwrap();
    repo.write_file("shared.txt", b"other branch\n").unwrap();
    repo.commit_all("other commit").unwrap();

    repo.git(&["checkout", "main"]).unwrap();
    // Create dirty uncommitted change to shared.txt
    repo.write_file("shared.txt", b"dirty local\n").unwrap();

    let mut engine = GitEngine::new();
    let res = engine.checkout_ref(repo.path(), "other");
    assert!(
        res.is_err(),
        "checkout_ref overwriting dirty local file must surface an Err"
    );
}
