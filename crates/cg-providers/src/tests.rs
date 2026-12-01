use super::*;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone)]
struct CapturedReq {
    method: String,
    path_and_query: String,
    headers: Vec<(String, String)>,
    body: String,
}

struct LocalMockServer {
    port: u16,
    stop: Arc<AtomicBool>,
    requests: Arc<Mutex<Vec<CapturedReq>>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl LocalMockServer {
    fn start<F>(handler: F) -> Self
    where
        F: Fn(usize, &CapturedReq) -> (u16, Vec<(&'static str, String)>, String) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind mock server");
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).expect("nonblocking");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let requests = Arc::new(Mutex::new(Vec::new()));
        let reqs_bg = Arc::clone(&requests);
        let handler = Arc::new(handler);

        let handle = std::thread::spawn(move || {
            let mut idx = 0usize;
            while !stop_bg.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let req = read_http_request(&mut stream);
                        let (status, extra_headers, body) = handler(idx, &req);
                        idx += 1;
                        reqs_bg.lock().unwrap().push(req);
                        let reason = match status {
                            200 => "OK",
                            201 => "Created",
                            401 => "Unauthorized",
                            403 => "Forbidden",
                            404 => "Not Found",
                            429 => "Too Many Requests",
                            500 => "Internal Server Error",
                            503 => "Service Unavailable",
                            _ => "Status",
                        };
                        let mut hdrs = format!(
                            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                            body.len()
                        );
                        for (k, v) in extra_headers {
                            hdrs.push_str(&format!("{k}: {v}\r\n"));
                        }
                        hdrs.push_str("\r\n");
                        let _ = stream.write_all(hdrs.as_bytes());
                        let _ = stream.write_all(body.as_bytes());
                        let _ = stream.flush();
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            port,
            stop,
            requests,
            handle: Some(handle),
        }
    }

    fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    fn requests(&self) -> Vec<CapturedReq> {
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for LocalMockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn read_http_request(stream: &mut TcpStream) -> CapturedReq {
    let mut raw = Vec::new();
    let mut chunk = [0u8; 4096];
    let mut header_end = None;
    let mut content_len = 0usize;
    loop {
        let n = stream.read(&mut chunk).unwrap_or(0);
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..n]);
        if header_end.is_none()
            && let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n")
        {
            header_end = Some(pos + 4);
            let hdr_str = String::from_utf8_lossy(&raw[..pos]);
            for line in hdr_str.lines().skip(1) {
                if let Some((k, v)) = line.split_once(':')
                    && k.trim().eq_ignore_ascii_case("content-length")
                {
                    content_len = v.trim().parse().unwrap_or(0);
                }
            }
        }
        if let Some(hend) = header_end
            && raw.len() >= hend + content_len
        {
            break;
        }
    }
    let hend = header_end.unwrap_or(raw.len());
    let hdr_text = String::from_utf8_lossy(&raw[..hend]).to_string();
    let mut lines = hdr_text.lines();
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path_and_query = parts.next().unwrap_or("").to_string();
    let mut headers = Vec::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    let body = if raw.len() > hend {
        String::from_utf8_lossy(&raw[hend..hend + content_len.min(raw.len() - hend)]).to_string()
    } else {
        String::new()
    };
    CapturedReq {
        method,
        path_and_query,
        headers,
        body,
    }
}

fn make_acct(kind: HostingProviderKind, name: &str, host: &str, user: &str, tok: &str) -> HostingAccount {
    HostingAccount {
        account_id: String::new(),
        kind,
        provider_name: name.to_string(),
        host_url: host.to_string(),
        username: user.to_string(),
        token: tok.to_string(),
        refresh_token: String::new(),
        expires_at: None,
        verified: true,
        last_status: "OK".to_string(),
        use_for_git_https: true,
    }
}

#[test]
fn test_hosting_provider_detection_and_token_urls() {
    let (k1, s1) = HostingIntegration::detect_from_remote_url("git@github.com:org/repo.git");
    assert_eq!(k1, HostingProviderKind::GitHub);
    assert_eq!(s1, "org/repo");
    assert_eq!(
        HostingIntegration::detect_host_url_from_remote("git@github.com:org/repo.git").as_deref(),
        Some("https://github.com")
    );
    assert!(k1
        .token_creation_url("https://github.com")
        .contains("settings/tokens/new?description=CleverGit"));

    let (k2, s2) =
        HostingIntegration::detect_from_remote_url("https://gitlab.company.it/team/app.git");
    assert_eq!(k2, HostingProviderKind::GitLab);
    assert_eq!(s2, "team/app");
    assert_eq!(
        HostingIntegration::detect_host_url_from_remote("https://gitlab.company.it/team/app.git")
            .as_deref(),
        Some("https://gitlab.company.it")
    );
    assert!(k2
        .token_creation_url("https://gitlab.company.it")
        .contains("personal_access_tokens?name=CleverGit"));

    let (k3, _) = HostingIntegration::detect_from_remote_url("https://codeberg.org/u/p.git");
    assert_eq!(k3, HostingProviderKind::Codeberg);
}

#[test]
fn test_pkce_s256_rfc7636_vector() {
    let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    let hash = HostingIntegration::sha256_bytes(verifier.as_bytes());
    let challenge = HostingIntegration::base64url_encode_no_pad(&hash);
    assert_eq!(challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");

    let (v, c) = HostingIntegration::generate_pkce_pair();
    assert_eq!(v.len(), 43);
    assert_eq!(c.len(), 43);
}

#[test]
fn test_clone_wizard_url_helpers_and_matching() {
    assert_eq!(
        HostingIntegration::extract_repo_name_from_url("https://github.com/owner/clevergit.git"),
        "clevergit"
    );
    assert_eq!(
        HostingIntegration::extract_repo_name_from_url("git@codeberg.org:user/my-project.git"),
        "my-project"
    );
    assert_eq!(
        HostingIntegration::convert_url_https_ssh("https://github.com/owner/clevergit.git", true),
        "git@github.com:owner/clevergit.git"
    );
    assert_eq!(
        HostingIntegration::convert_url_https_ssh("git@github.com:owner/clevergit.git", false),
        "https://github.com/owner/clevergit.git"
    );

    let accounts = vec![make_acct(
        HostingProviderKind::Codeberg,
        "Codeberg",
        "https://codeberg.org",
        "dmz",
        "secret_tok",
    )];
    let matched =
        HostingIntegration::find_matching_account("https://codeberg.org/dmz/repo.git", &accounts);
    assert!(matched.is_some());
    assert_eq!(matched.unwrap().1.username, "dmz");

    let unmatched =
        HostingIntegration::find_matching_account("https://github.com/dmz/repo.git", &accounts);
    assert!(unmatched.is_none());
}

#[test]
fn test_pkce_csprng_uniqueness_and_s256() {
    let (v1, c1) = HostingIntegration::try_generate_pkce_pair().expect("pkce 1");
    let (v2, c2) = HostingIntegration::try_generate_pkce_pair().expect("pkce 2");
    assert_eq!(v1.len(), 43);
    assert_eq!(c1.len(), 43);
    assert_ne!(v1, v2);
    assert_ne!(c1, c2);

    let expected_c1 =
        HostingIntegration::base64url_encode_no_pad(&HostingIntegration::sha256_bytes(v1.as_bytes()));
    assert_eq!(c1, expected_c1);

    let s1 = HostingIntegration::generate_oauth_state().expect("state 1");
    let s2 = HostingIntegration::generate_oauth_state().expect("state 2");
    assert_eq!(s1.len(), 43);
    assert_ne!(s1, s2);
}

#[test]
fn test_oauth_callback_strict_path_and_csrf_state() {
    let expected_state = "s3cr3t_state_token_XYZ";
    assert_eq!(
        HostingIntegration::parse_oauth_callback_request(
            "GET /?code=abc&state=s3cr3t_state_token_XYZ HTTP/1.1",
            expected_state
        ),
        OAuthCallbackAction::IgnoreNonCallbackPath
    );
    assert_eq!(
        HostingIntegration::parse_oauth_callback_request(
            "GET /clevergit/oauth/evil?code=abc&state=s3cr3t_state_token_XYZ HTTP/1.1",
            expected_state
        ),
        OAuthCallbackAction::IgnoreNonCallbackPath
    );
    assert_eq!(
        HostingIntegration::parse_oauth_callback_request(
            "POST /clevergit/oauth?code=abc&state=s3cr3t_state_token_XYZ HTTP/1.1",
            expected_state
        ),
        OAuthCallbackAction::IgnoreNonCallbackPath
    );
    assert_eq!(
        HostingIntegration::parse_oauth_callback_request(
            "GET /favicon.ico HTTP/1.1",
            expected_state
        ),
        OAuthCallbackAction::Favicon
    );
    assert!(matches!(
        HostingIntegration::parse_oauth_callback_request(
            "GET /clevergit/oauth?code=abc HTTP/1.1",
            expected_state
        ),
        OAuthCallbackAction::RejectCsrf(_)
    ));
    assert!(matches!(
        HostingIntegration::parse_oauth_callback_request(
            "GET /clevergit/oauth?code=abc&state=wrong HTTP/1.1",
            expected_state
        ),
        OAuthCallbackAction::RejectCsrf(_)
    ));
    assert_eq!(
        HostingIntegration::parse_oauth_callback_request(
            "GET /clevergit/oauth?code=my%2Bcode%2F123&state=s3cr3t_state_token_XYZ HTTP/1.1",
            expected_state
        ),
        OAuthCallbackAction::AuthCode("my+code/123".to_string())
    );
    assert_eq!(
        HostingIntegration::parse_oauth_callback_request(
            "GET /clevergit/oauth?error=access_denied&error_description=User%20clicked%20%22Cancel%22%26stop&state=s3cr3t_state_token_XYZ HTTP/1.1",
            expected_state
        ),
        OAuthCallbackAction::ProviderError("User clicked \"Cancel\"&stop".to_string())
    );
}

#[test]
fn test_constant_time_eq() {
    assert!(HostingIntegration::constant_time_eq(b"abcdef", b"abcdef"));
    assert!(!HostingIntegration::constant_time_eq(b"abcdef", b"Xbcdef"));
    assert!(!HostingIntegration::constant_time_eq(b"abc", b"abcd"));
}

#[test]
fn test_validate_browser_url_blocks_injections_allows_oauth() {
    let valid_oauth = "https://github.com/login/oauth/authorize?client_id=abc&redirect_uri=http%3A%2F%2F127.0.0.1%3A60013%2Fclevergit%2Foauth&state=xyz";
    assert!(HostingIntegration::validate_browser_url(valid_oauth).is_ok());
    assert!(HostingIntegration::validate_browser_url("http://127.0.0.1:8080/login").is_ok());
    assert_eq!(
        HostingIntegration::validate_browser_url("http://éxample.com").unwrap(),
        "http://éxample.com"
    );
    for bad in [
        "",
        "ftp://€",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "https://github.com/a\ncalc.exe",
        "https://github.com/a|calc",
        "https://github.com/$(whoami)",
        "https://-flag/path",
    ] {
        assert!(HostingIntegration::validate_browser_url(bad).is_err());
    }
}

#[test]
fn test_oauth_callback_html_escapes_provider_label_and_detail_xss() {
    let malicious_provider = r#"Evil";alert(1);//<img src=x onerror=alert(1)>&'</script>"#;
    let malicious_detail = "<script>evil&'\"</script>";
    let html =
        HostingIntegration::build_oauth_callback_html(malicious_provider, false, malicious_detail);

    assert!(!html.contains("<img src=x"));
    assert!(!html.contains("<script>evil"));
    assert!(!html.contains(r#"";alert(1)"#));
    assert_eq!(html.matches("</script>").count(), 1);
    assert!(html.contains("&lt;img src=x onerror=alert(1)&gt;"));
    assert!(!html.contains(".innerHTML"));
    assert!(html.contains("ja:"));
    assert!(html.contains("btn-ja"));
    assert!(html.contains("Noto Sans JP"));
    assert!(html.contains(r#"["en", "it", "es", "fr", "de", "ja"]"#));
}

#[test]
fn test_oauth_listener_survives_csrf_and_accepts_legit_callback() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).expect("set_nonblocking");

    let expected_state = "csprng_state_token_ABC123";
    let redirect_uri = format!("http://127.0.0.1:{port}/clevergit/oauth");
    let server_handle = std::thread::spawn(move || {
        HostingIntegration::accept_oauth_callback(
            &listener,
            "GitHub",
            expected_state,
            &redirect_uri,
            Duration::from_secs(5),
        )
    });

    let send_req = |path_and_query: &str| -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect loopback");
        let req = format!(
            "GET {path_and_query} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(req.as_bytes()).expect("write request");
        let mut resp = String::new();
        stream.read_to_string(&mut resp).expect("read response");
        resp
    };

    assert!(send_req("/other?code=evil").starts_with("HTTP/1.1 404"));
    assert!(send_req("/clevergit/oauth?code=evil").starts_with("HTTP/1.1 400 Bad Request"));
    assert!(
        send_req("/clevergit/oauth?code=evil&state=forged_state")
            .starts_with("HTTP/1.1 400 Bad Request")
    );
    assert!(
        send_req(&format!(
            "/clevergit/oauth?code=legit%2Bcode%2F42&state={expected_state}"
        ))
        .starts_with("HTTP/1.1 200 OK")
    );

    let code = server_handle.join().unwrap().unwrap();
    assert_eq!(code, "legit+code/42");
}

#[test]
fn test_oauth_callback_honors_cancellation_immediately() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).expect("set_nonblocking");

    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_worker = Arc::clone(&cancel);
    let redirect_uri = format!("http://127.0.0.1:{port}/clevergit/oauth");
    let start = Instant::now();
    let handle = std::thread::spawn(move || {
        HostingIntegration::accept_oauth_callback_with_cancel(
            &listener,
            "GitHub",
            "expected_state",
            &redirect_uri,
            Duration::from_secs(30),
            &cancel_worker,
        )
    });

    std::thread::sleep(Duration::from_millis(80));
    cancel.store(true, Ordering::SeqCst);

    let err = handle.join().unwrap().expect_err("must abort on cancel");
    assert!(
        err.to_string().to_ascii_lowercase().contains("cancelled"),
        "unexpected error: {err}"
    );
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "cancellation took too long: {:?}",
        start.elapsed()
    );
    // Listener dropped on return -> port must be immediately reusable
    let rebound = TcpListener::bind(("127.0.0.1", port));
    assert!(rebound.is_ok(), "port {port} was not released immediately");
}

#[test]
fn test_verify_or_refresh_account_retries_on_401_with_refresh_token() {
    let srv = LocalMockServer::start(|_idx, req| {
        if req.path_and_query == "/login/oauth/access_token" {
            return (
                200,
                vec![("Content-Type", "application/json".to_string())],
                r#"{"access_token":"fresh_tok_999","refresh_token":"fresh_ref_888","expires_in":7200}"#
                    .to_string(),
            );
        }
        let has_fresh = req
            .headers
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("authorization") && v.contains("fresh_tok_999"));
        if has_fresh {
            (
                200,
                vec![("Content-Type", "application/json".to_string())],
                r#"{"username":"alice","full_name":"Alice Dev"}"#.to_string(),
            )
        } else {
            (
                401,
                vec![("Content-Type", "application/json".to_string())],
                r#"{"message":"token expired"}"#.to_string(),
            )
        }
    });

    let mut acct = HostingAccount {
        account_id: String::new(),
        kind: HostingProviderKind::GiteaForgejo,
        provider_name: "Gitea / Forgejo".to_string(),
        host_url: format!("http://127.0.0.1:{}", srv.port),
        username: "old_user".to_string(),
        token: "expired_tok_111".to_string(),
        refresh_token: "valid_refresh_222".to_string(),
        expires_at: None,
        verified: false,
        last_status: String::new(),
        use_for_git_https: true,
    };

    let (res, refreshed) =
        HostingIntegration::verify_or_refresh_account(&mut acct).expect("auto-refresh verify");
    assert!(refreshed, "expected 401 retry to refresh OAuth2 token");
    assert!(res.verified);
    assert_eq!(res.username, "alice");
    assert_eq!(acct.token, "fresh_tok_999");
    assert_eq!(acct.refresh_token, "fresh_ref_888");
    assert!(acct.expires_at.is_some());
}

#[test]
fn test_concurrent_refresh_deduplicates_single_use_rotating_token() {
    use std::sync::atomic::AtomicUsize;
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_srv = Arc::clone(&calls);
    let srv = LocalMockServer::start(move |_idx, _req| {
        let prev = calls_srv.fetch_add(1, Ordering::SeqCst);
        if prev == 0 {
            std::thread::sleep(Duration::from_millis(60));
            (
                200,
                vec![("Content-Type", "application/json".to_string())],
                r#"{"access_token":"rot_acc_777","refresh_token":"rot_ref_888","expires_in":3600}"#
                    .to_string(),
            )
        } else {
            (
                400,
                vec![("Content-Type", "application/json".to_string())],
                r#"{"error":"invalid_grant","error_description":"refresh token already used"}"#
                    .to_string(),
            )
        }
    });

    let base_acct = HostingAccount {
        account_id: "rot-dedup-test-acct-1".to_string(),
        kind: HostingProviderKind::GitLab,
        provider_name: "GitLab".to_string(),
        host_url: format!("http://127.0.0.1:{}", srv.port),
        username: "marco".to_string(),
        token: "stale_acc".to_string(),
        refresh_token: "single_use_ref_001".to_string(),
        expires_at: None,
        verified: true,
        last_status: String::new(),
        use_for_git_https: true,
    };

    let mut a1 = base_acct.clone();
    let mut a2 = base_acct;
    let t1 = std::thread::spawn(move || {
        HostingIntegration::refresh_oauth_token(&mut a1, "cid", "csec").map(|_| a1)
    });
    let t2 = std::thread::spawn(move || {
        HostingIntegration::refresh_oauth_token(&mut a2, "cid", "csec").map(|_| a2)
    });

    let r1 = t1.join().unwrap().expect("worker 1 refresh must succeed");
    let r2 = t2.join().unwrap().expect("worker 2 deduplicated refresh must succeed");
    assert_eq!(calls.load(Ordering::SeqCst), 1, "single-use refresh token must hit server once");
    assert_eq!(r1.token, "rot_acc_777");
    assert_eq!(r2.token, "rot_acc_777");
    assert_eq!(r1.refresh_token, "rot_ref_888");
    assert_eq!(r2.refresh_token, "rot_ref_888");
}

#[test]
fn test_find_matching_account_strict_host_and_https_flag() {
    let gh_ent = make_acct(
        HostingProviderKind::GitHub,
        "GitHub Enterprise",
        "https://github.enterprise.com",
        "ent_user",
        "tok_ent",
    );
    let gl_self = make_acct(
        HostingProviderKind::GitLab,
        "Company GitLab",
        "https://gitlab.company.it",
        "gl_user",
        "tok_gl_corp",
    );
    let accounts = vec![gh_ent, gl_self];

    assert!(
        HostingIntegration::find_matching_account("https://github.com/org/repo.git", &accounts)
            .is_none()
    );
    assert!(
        HostingIntegration::find_matching_account(
            "https://github.enterprise.com.evil.org/a/b.git",
            &accounts
        )
        .is_none()
    );
    let m_ssh = HostingIntegration::find_matching_account(
        "ssh://git@gitlab.company.it:2222/team/app.git",
        &accounts,
    )
    .expect("should match ssh://gitlab.company.it:2222");
    assert_eq!(m_ssh.1.username, "gl_user");
}

// =============================================================================
// M5 F19 Offline Mock HTTP & URL Parsing Tests
// =============================================================================

#[test]
fn test_url_and_custom_port_parsing_matrix() {
    let (k_gl, s_gl) =
        HostingIntegration::detect_from_remote_url("ssh://git@gitlab.corp.local:2222/a/b/c.git");
    assert_eq!(k_gl, HostingProviderKind::GitLab);
    assert_eq!(s_gl, "a/b/c");
    assert_eq!(
        HostingIntegration::detect_host_url_from_remote("ssh://git@gitlab.corp.local:2222/a/b/c.git")
            .as_deref(),
        Some("https://gitlab.corp.local")
    );
    assert_eq!(
        HostingIntegration::convert_url_https_ssh(
            "ssh://git@gitlab.corp.local:2222/org/repo.git",
            false
        ),
        "https://gitlab.corp.local/org/repo.git"
    );

    let (k_v6, s_v6) =
        HostingIntegration::detect_from_remote_url("ssh://git@[::1]:2222/org/repo.git");
    assert_eq!(k_v6, HostingProviderKind::SelfHostedGit);
    assert_eq!(s_v6, "org/repo");

    let (k_https, s_https) =
        HostingIntegration::detect_from_remote_url("https://git.corp.local:8443/org/repo.git");
    assert_eq!(k_https, HostingProviderKind::SelfHostedGit);
    assert_eq!(s_https, "org/repo");
    assert_eq!(
        HostingIntegration::detect_host_url_from_remote("https://git.corp.local:8443/org/repo.git")
            .as_deref(),
        Some("https://git.corp.local:8443")
    );
    assert_eq!(
        HostingIntegration::convert_url_https_ssh("https://git.corp.local:8443/org/repo.git", true),
        "git@git.corp.local:org/repo.git"
    );

    let (k_nested, s_nested) =
        HostingIntegration::detect_from_remote_url("git@gitlab.com:org/team/sub/my-repo.git");
    assert_eq!(k_nested, HostingProviderKind::GitLab);
    assert_eq!(s_nested, "org/team/sub/my-repo");

    let (k_ipv6, s_ipv6) =
        HostingIntegration::detect_from_remote_url("git@[::1]:org/repo.git");
    assert_eq!(k_ipv6, HostingProviderKind::SelfHostedGit);
    assert_eq!(s_ipv6, "org/repo");
    assert_eq!(
        HostingIntegration::detect_host_url_from_remote("git@[::1]:org/repo.git").as_deref(),
        Some("https://[::1]")
    );
    assert_eq!(
        HostingIntegration::convert_url_https_ssh("git@[::1]:org/repo.git", false),
        "https://[::1]/org/repo.git"
    );

    let (k_ipv6_port, s_ipv6_port) =
        HostingIntegration::detect_from_remote_url("[git@[::1]:2222]:org/repo.git");
    assert_eq!(k_ipv6_port, HostingProviderKind::SelfHostedGit);
    assert_eq!(s_ipv6_port, "org/repo");
    assert_eq!(
        HostingIntegration::detect_host_url_from_remote("[git@[::1]:2222]:org/repo.git")
            .as_deref(),
        Some("https://[::1]")
    );
    assert_eq!(
        HostingIntegration::convert_url_https_ssh("[git@[::1]:2222]:org/repo.git", false),
        "https://[::1]/org/repo.git"
    );

    let to_ssh =
        HostingIntegration::convert_url_https_ssh("https://[::1]:8443/org/repo.git", true);
    assert_eq!(to_ssh, "git@[::1]:org/repo.git");
    assert_eq!(
        HostingIntegration::convert_url_https_ssh(&to_ssh, false),
        "https://[::1]/org/repo.git"
    );
}

#[test]
fn test_shared_agent_pagination_link_header_and_x_next_page() {
    // 1. GitHub Link header rel="next"
    let gh = LocalMockServer::start(|_i, req| {
        if req.path_and_query.contains("&page=2") || req.path_and_query.contains("?page=2") {
            (
                200,
                vec![],
                r#"[{"number":2,"title":"P2","state":"open","user":{"login":"b"},"head":{"ref":"f2"},"base":{"ref":"main"}}]"#.into(),
            )
        } else {
            (
                200,
                vec![(
                    "Link",
                    "</repos/o/r/pulls?state=all&per_page=30&page=2>; rel=\"next\"".into(),
                )],
                r#"[{"number":1,"title":"P1","state":"open","user":{"login":"a"},"head":{"ref":"f1"},"base":{"ref":"main"}}]"#.into(),
            )
        }
    });
    let gh_acct = make_acct(HostingProviderKind::SelfHostedGit, "GitHub", &gh.base_url(), "a", "tok");
    let gh_prs = HostingIntegration::fetch_pull_requests(&gh_acct, "o/r").unwrap();
    assert_eq!(gh_prs.len(), 2);
    assert_eq!(gh_prs[0].number, 1);
    assert_eq!(gh_prs[1].number, 2);

    // 2. GitLab x-next-page header
    let gl = LocalMockServer::start(|_i, req| {
        if req.path_and_query.contains("&page=2") || req.path_and_query.contains("?page=2") {
            (
                200,
                vec![],
                r#"[{"iid":20,"title":"MR2","state":"merged","author":{"username":"b"},"source_branch":"b","target_branch":"main"}]"#.into(),
            )
        } else {
            (
                200,
                vec![("x-next-page", "2".into())],
                r#"[{"iid":10,"title":"MR1","state":"opened","author":{"username":"a"},"source_branch":"a","target_branch":"main"}]"#.into(),
            )
        }
    });
    let gl_acct = make_acct(HostingProviderKind::GitLab, "GitLab", &gl.base_url(), "a", "tok");
    let gl_prs = HostingIntegration::fetch_pull_requests(&gl_acct, "org/team/sub/repo").unwrap();
    assert_eq!(gl_prs.len(), 2);
    assert_eq!(gl_prs[1].state, PullRequestState::Merged);

    // 3. Bitbucket Data Center isLastPage / nextPageStart
    let bbdc = LocalMockServer::start(|_i, req| {
        if req.path_and_query.contains("start=1") {
            (
                200,
                vec![],
                r#"{"values":[{"id":2,"title":"DC2","state":"OPEN","author":{"user":{"name":"b"}},"fromRef":{"displayId":"f2"},"toRef":{"displayId":"main"}}],"isLastPage":true}"#.into(),
            )
        } else {
            (
                200,
                vec![],
                r#"{"values":[{"id":1,"title":"DC1","state":"OPEN","author":{"user":{"name":"a"}},"fromRef":{"displayId":"f1"},"toRef":{"displayId":"main"}}],"isLastPage":false,"nextPageStart":1}"#.into(),
            )
        }
    });
    let bbdc_acct = make_acct(
        HostingProviderKind::Bitbucket,
        "Bitbucket Data Center",
        &bbdc.base_url(),
        "a",
        "tok",
    );
    let dc_prs = HostingIntegration::fetch_pull_requests(&bbdc_acct, "ENG/core").unwrap();
    assert_eq!(dc_prs.len(), 2);
}

#[test]
fn test_http_error_mapping_401_403_404_429_500_without_token_leak() {
    let secret = "glpat_super_secret_token_999";
    for (status, hdrs, expected_substr) in [
        (401u16, vec![], "401 Unauthorized"),
        (403, vec![("x-ratelimit-remaining", "0".into())], "403 Rate limit exceeded"),
        (404, vec![], "404 Not Found"),
        (429, vec![("retry-after", "42".into())], "429 Too Many Requests"),
        (500, vec![], "HTTP 500"),
    ] {
        let srv = LocalMockServer::start(move |_i, _req| {
            (
                status,
                hdrs.clone(),
                format!(r#"{{"message":"error echoing {secret}"}}"#),
            )
        });
        let acct = make_acct(HostingProviderKind::GitHub, "GitHub", &srv.base_url(), "u", secret);
        let err = HostingIntegration::fetch_pull_requests(&acct, "o/r").unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains(expected_substr), "status {status}: got {msg}");
        assert!(!msg.contains(secret), "secret leaked in error: {msg}");

        // Search with token present must NOT retry unauthenticated on 401/429
        let search_err = HostingIntegration::search_provider_repositories(&acct, "test").unwrap_err();
        assert!(!search_err.to_string().contains(secret));
        let reqs = srv.requests();
        assert!(reqs.iter().all(|r| r.headers.iter().any(|(k, _)| k == "authorization")));
    }
}

#[test]
fn test_all_five_providers_pr_lifecycle() {
    // 1. GitHub lifecycle
    let gh = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("POST", "/repos/org/app/pulls") => (201, vec![], r#"{"number":11,"title":"GH","state":"open","user":{"login":"u"},"head":{"ref":"f"},"base":{"ref":"main"}}"#.into()),
        ("POST", "/repos/org/app/pulls/11/reviews") => (200, vec![], r#"{"id":1}"#.into()),
        ("GET", "/repos/org/app/pulls/11") => (200, vec![], r#"{"number":11,"head":{"sha":"abc123"}}"#.into()),
        ("POST", "/repos/org/app/pulls/11/comments") => (201, vec![], r#"{"id":2}"#.into()),
        ("GET", p) if p.starts_with("/repos/org/app/pulls/11/comments") => (200, vec![], r#"[{"user":{"login":"rev"},"path":"a.rs","line":5,"body":"nice","created_at":"2026-01-01"}]"#.into()),
        ("GET", p) if p.starts_with("/repos/org/app/issues/11/comments") => (200, vec![], "[]".into()),
        ("GET", p) if p.starts_with("/repos/org/app/pulls/11/commits") => (200, vec![], r#"[{"sha":"abc123456","commit":{"message":"init","author":{"name":"u","date":"2026-01-01"}}}]"#.into()),
        ("GET", p) if p.starts_with("/repos/org/app/pulls/11/files") => (200, vec![], r#"[{"filename":"a.rs","status":"modified","additions":2,"deletions":1,"patch":"@@ -1 +1 @@\n-a\n+b"}]"#.into()),
        ("GET", "/repos/org/app/commits/abc123/check-runs") => (200, vec![], r#"{"check_runs":[{"name":"cargo test","status":"completed","conclusion":"success","html_url":"https://ci"}]}"#.into()),
        ("PUT", "/repos/org/app/pulls/11/merge") => (200, vec![], r#"{"merged":true}"#.into()),
        ("PATCH", "/repos/org/app/pulls/11") => (200, vec![], r#"{"state":"closed"}"#.into()),
        _ => (404, vec![], "{}".into()),
    });
    let gh_acct = make_acct(HostingProviderKind::GitHub, "GitHub", &gh.base_url(), "u", "tok");
    let created = HostingIntegration::create_pull_request(&gh_acct, "org/app", "GH", "f", "main", "desc").unwrap();
    assert_eq!(created.number, 11);
    HostingIntegration::approve_pull_request(&gh_acct, "org/app", 11).unwrap();
    HostingIntegration::request_changes_pull_request(&gh_acct, "org/app", 11, "fix").unwrap();
    HostingIntegration::add_pr_comment(&gh_acct, "org/app", 11, "a.rs", 5, "nice").unwrap();
    assert_eq!(HostingIntegration::fetch_pr_comments(&gh_acct, "org/app", 11).unwrap().len(), 1);
    assert_eq!(HostingIntegration::fetch_pr_commits(&gh_acct, "org/app", 11).unwrap()[0].short_sha, "abc1234");
    assert_eq!(HostingIntegration::fetch_pr_diff(&gh_acct, "org/app", 11).unwrap()[0].filename, "a.rs");
    assert_eq!(HostingIntegration::fetch_ci_checks(&gh_acct, "org/app", 11).unwrap()[0].status, CiCheckStatus::Success);
    HostingIntegration::merge_pull_request(&gh_acct, "org/app", 11, true).unwrap();
    HostingIntegration::close_pull_request(&gh_acct, "org/app", 11).unwrap();

    // 2. GitLab nested group lifecycle
    let gl = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("POST", "/api/v4/projects/org%2Fteam%2Fsub%2Frepo/merge_requests") => (201, vec![], r#"{"iid":22,"title":"GL","state":"opened","author":{"username":"u"},"source_branch":"f","target_branch":"main"}"#.into()),
        ("POST", "/api/v4/projects/org%2Fteam%2Fsub%2Frepo/merge_requests/22/approve") => (200, vec![], "{}".into()),
        ("POST", "/api/v4/projects/org%2Fteam%2Fsub%2Frepo/merge_requests/22/unapprove") => (200, vec![], "{}".into()),
        ("POST", "/api/v4/projects/org%2Fteam%2Fsub%2Frepo/merge_requests/22/notes") => (201, vec![], "{}".into()),
        ("PUT", "/api/v4/projects/org%2Fteam%2Fsub%2Frepo/merge_requests/22/merge") => (200, vec![], "{}".into()),
        ("PUT", "/api/v4/projects/org%2Fteam%2Fsub%2Frepo/merge_requests/22") => (200, vec![], "{}".into()),
        ("GET", "/api/v4/projects/org%2Fteam%2Fsub%2Frepo/merge_requests/22/changes") => (200, vec![], r#"{"changes":[{"new_path":"x.rs","diff":"+hi"}]}"#.into()),
        ("GET", "/api/v4/projects/org%2Fteam%2Fsub%2Frepo/merge_requests/22/pipelines") => (200, vec![], r#"[{"id":9,"status":"success","web_url":"https://gl"}]"#.into()),
        _ => (404, vec![], "{}".into()),
    });
    let gl_acct = make_acct(HostingProviderKind::GitLab, "GitLab", &gl.base_url(), "u", "tok");
    let mr = HostingIntegration::create_pull_request(&gl_acct, "org/team/sub/repo", "GL", "f", "main", "d").unwrap();
    assert_eq!(mr.number, 22);
    HostingIntegration::approve_pull_request(&gl_acct, "org/team/sub/repo", 22).unwrap();
    HostingIntegration::request_changes_pull_request(&gl_acct, "org/team/sub/repo", 22, "nit").unwrap();
    assert_eq!(HostingIntegration::fetch_pr_diff(&gl_acct, "org/team/sub/repo", 22).unwrap()[0].additions, 1);
    assert_eq!(HostingIntegration::fetch_ci_checks(&gl_acct, "org/team/sub/repo", 22).unwrap()[0].status, CiCheckStatus::Success);
    HostingIntegration::merge_pull_request(&gl_acct, "org/team/sub/repo", 22, true).unwrap();
    HostingIntegration::close_pull_request(&gl_acct, "org/team/sub/repo", 22).unwrap();

    // 3. Bitbucket Data Center lifecycle
    let bbdc = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("POST", "/rest/api/1.0/projects/ENG/repos/core/pull-requests") => (201, vec![], r#"{"id":33,"title":"DC","state":"OPEN","author":{"user":{"name":"u"}},"fromRef":{"displayId":"f"},"toRef":{"displayId":"main"}}"#.into()),
        ("POST", "/rest/api/1.0/projects/ENG/repos/core/pull-requests/33/approve") => (200, vec![], "{}".into()),
        ("PUT", "/rest/api/1.0/projects/ENG/repos/core/pull-requests/33/participants/u") => (200, vec![], "{}".into()),
        ("POST", "/rest/api/1.0/projects/ENG/repos/core/pull-requests/33/comments") => (201, vec![], "{}".into()),
        ("GET", "/rest/api/1.0/projects/ENG/repos/core/pull-requests/33") => (200, vec![], r#"{"id":33,"version":4,"fromRef":{"latestCommit":"deadbeef"}}"#.into()),
        ("GET", "/rest/build-status/1.0/commits/deadbeef") => (200, vec![], r#"{"values":[{"name":"dc-build","state":"SUCCESSFUL","url":"https://ci"}]}"#.into()),
        ("POST", "/rest/api/1.0/projects/ENG/repos/core/pull-requests/33/merge?version=4") => (200, vec![], "{}".into()),
        ("POST", "/rest/api/1.0/projects/ENG/repos/core/pull-requests/33/decline?version=4") => (200, vec![], "{}".into()),
        _ => (404, vec![], "{}".into()),
    });
    let bbdc_acct = make_acct(HostingProviderKind::Bitbucket, "Bitbucket DC", &bbdc.base_url(), "u", "tok");
    let dc_pr = HostingIntegration::create_pull_request(&bbdc_acct, "ENG/core", "DC", "f", "main", "d").unwrap();
    assert_eq!(dc_pr.number, 33);
    HostingIntegration::approve_pull_request(&bbdc_acct, "ENG/core", 33).unwrap();
    HostingIntegration::request_changes_pull_request(&bbdc_acct, "ENG/core", 33, "please fix").unwrap();
    assert_eq!(HostingIntegration::fetch_ci_checks(&bbdc_acct, "ENG/core", 33).unwrap()[0].name, "dc-build");
    HostingIntegration::merge_pull_request(&bbdc_acct, "ENG/core", 33, false).unwrap();
    HostingIntegration::close_pull_request(&bbdc_acct, "ENG/core", 33).unwrap();

    // 4. Gitea / Forgejo POST .../merge
    let gitea = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("POST", "/api/v1/repos/u/r/pulls/44/merge") => (200, vec![], "{}".to_string()),
        _ => (404, vec![], "{}".to_string()),
    });
    let gitea_acct = make_acct(HostingProviderKind::GiteaForgejo, "Gitea", &gitea.base_url(), "u", "tok");
    HostingIntegration::merge_pull_request(&gitea_acct, "u/r", 44, true).unwrap();
    assert!(gitea.requests()[0].body.contains("\"Do\":\"squash\""));
}

#[test]
fn test_oauth2_token_exchange_and_refresh_updates_account_and_expires_at() {
    let srv = LocalMockServer::start(|_i, req| {
        if req.path_and_query == "/oauth/token" {
            (
                200,
                vec![],
                r#"{"access_token":"fresh_access_99","refresh_token":"fresh_ref_88","expires_in":3600}"#.into(),
            )
        } else {
            (404, vec![], "{}".into())
        }
    });
    let mut acct = make_acct(HostingProviderKind::GitLab, "GitLab", &srv.base_url(), "alice", "old_tok");
    acct.refresh_token = "old_refresh".to_string();
    acct.expires_at = Some(http::now_unix_secs() + 30); // within 60s expiry window

    let refreshed = HostingIntegration::check_or_refresh_token(&mut acct).unwrap();
    assert!(refreshed);
    assert_eq!(acct.token, "fresh_access_99");
    assert_eq!(acct.refresh_token, "fresh_ref_88");
    assert!(acct.expires_at.unwrap() > http::now_unix_secs() + 3000);

    // Not expired -> check_or_refresh_token should be a no-op
    let second = HostingIntegration::check_or_refresh_token(&mut acct).unwrap();
    assert!(!second);
    assert_eq!(srv.requests().len(), 1);
}

// =============================================================================
// M5 F20 Offline AiAssistant Tests
// =============================================================================

#[test]
fn test_strip_markdown_fences_variants() {
    assert_eq!(
        AiAssistant::strip_markdown_fences("```rust\nfn main() {}\n```"),
        "fn main() {}"
    );
    assert_eq!(
        AiAssistant::strip_markdown_fences("```text\r\nfeat: crlf\r\n```"),
        "feat: crlf"
    );
    assert_eq!(
        AiAssistant::strip_markdown_fences("```\nplain fenced\n```"),
        "plain fenced"
    );
    assert_eq!(
        AiAssistant::strip_markdown_fences("Here is the result:\n```rust\nlet x = 1;\n```"),
        "let x = 1;"
    );
    assert_eq!(
        AiAssistant::strip_markdown_fences("```rust\nunclosed fence"),
        "unclosed fence"
    );
    assert_eq!(AiAssistant::strip_markdown_fences("```inline```"), "inline");
    assert_eq!(AiAssistant::strip_markdown_fences("plain text"), "plain text");
    assert_eq!(
        AiAssistant::strip_markdown_fences("```rust\nlet a = 1;\n```\n\n```rust\nlet b = 2;\n```"),
        "let a = 1;\n\nlet b = 2;"
    );
    assert_eq!(
        AiAssistant::strip_markdown_fences(
            "Here is code:\n```text\nfeat: hi\n```\nHope that helps!"
        ),
        "feat: hi"
    );
    assert_eq!(
        AiAssistant::strip_markdown_fences("```rust\nfn x() {}\n```\n```rust\nfn y() {}"),
        "fn x() {}\n\nfn y() {}"
    );
    assert_eq!(
        AiAssistant::strip_markdown_fences("Use `foo()` and ``bar`` in `baz`."),
        "Use `foo()` and ``bar`` in `baz`."
    );
    assert_eq!(url_parse::normalize_host("git@[::1]:org/repo.git"), "[::1]");
    assert_eq!(
        url_parse::normalize_host("[git@[::1]:2222]:org/repo.git"),
        "[::1]"
    );
}

#[test]
fn test_ai_explain_diff_sends_real_hunks_and_truncates_large_diffs() {
    let srv = LocalMockServer::start(|_i, _req| (200, vec![], r#"{"response":"Explained."}"#.into()));
    let settings = AiSettings {
        provider: AiProviderKind::Ollama,
        ollama_endpoint: srv.base_url(),
        ..Default::default()
    };
    let diff = FileDiffDocument::compute("auth.rs", "let old_val = 1;\n", "let new_val = 2;\n", 2);
    let out = AiAssistant::explain_diff(&settings, &diff).unwrap();
    assert_eq!(out, "Explained.");
    let reqs = srv.requests();
    assert!(reqs[0].body.contains("@@"));
    assert!(reqs[0].body.contains("-let old_val = 1;"));
    assert!(reqs[0].body.contains("+let new_val = 2;"));

    let big_old = "alpha_line\n".repeat(5_000);
    let big_new = "beta_line\n".repeat(5_000);
    let big_diff = FileDiffDocument::compute("big.txt", &big_old, &big_new, 3);
    let _ = AiAssistant::explain_diff(&settings, &big_diff).unwrap();
    let reqs2 = srv.requests();
    assert!(reqs2[1].body.len() <= 12_000);
    assert!(reqs2[1].body.contains("[truncated]"));
}

#[test]
fn test_ai_commit_language_injected_in_prompt() {
    let srv = LocalMockServer::start(|_i, _req| (200, vec![], r#"{"response":"ok"}"#.into()));
    let settings = AiSettings {
        provider: AiProviderKind::Ollama,
        ollama_endpoint: srv.base_url(),
        commit_language: "Japanese".to_string(),
        ..Default::default()
    };
    let diff = FileDiffDocument::compute("a.rs", "1\n", "2\n", 1);
    AiAssistant::compose_commit_message(&settings, &[], Some(&diff)).unwrap();
    AiAssistant::reword_commit_message(&settings, "wip").unwrap();
    AiAssistant::explain_diff(&settings, &diff).unwrap();
    AiAssistant::explain_commit(&settings, "12345678", "subj", "body", "a.rs").unwrap();
    let reqs = srv.requests();
    assert_eq!(reqs.len(), 4);
    for r in reqs {
        assert!(r.body.contains("Japanese"), "missing language in body: {}", r.body);
    }
}

#[test]
fn test_ai_ollama_parses_both_chat_and_generate_schemas_and_strips_fences() {
    let srv = LocalMockServer::start(|i, _req| {
        if i == 0 {
            (200, vec![], r#"{"message":{"content":"```rust\r\nfeat: a\r\n```"}}"#.into())
        } else {
            (200, vec![], r#"{"response":"```text\nfeat: b\n```"}"#.into())
        }
    });
    let settings = AiSettings {
        provider: AiProviderKind::Ollama,
        ollama_endpoint: srv.base_url(),
        ..Default::default()
    };
    let diff = FileDiffDocument::compute("a.rs", "1\n", "2\n", 1);
    assert_eq!(
        AiAssistant::compose_commit_message(&settings, &[], Some(&diff)).unwrap(),
        "feat: a"
    );
    assert_eq!(
        AiAssistant::compose_commit_message(&settings, &[], Some(&diff)).unwrap(),
        "feat: b"
    );
}

#[test]
fn test_ai_openai_mistral_anthropic_parse_and_strip_fences() {
    let srv = LocalMockServer::start(|i, _req| match i {
        0 | 1 => (
            200,
            vec![],
            r#"{"choices":[{"message":{"content":"```markdown\nfix: oai\n```"}}]}"#.into(),
        ),
        _ => (
            200,
            vec![],
            r#"{"content":[{"type":"thinking","thinking":"..."},{"type":"text","text":"```text\nfeat: claude\n```"}]}"#.into(),
        ),
    });
    let diff = FileDiffDocument::compute("a.rs", "1\n", "2\n", 1);

    let oai = AiSettings {
        provider: AiProviderKind::OpenAi,
        api_key: "sk-test".into(),
        openai_endpoint: srv.base_url(),
        ..Default::default()
    };
    assert_eq!(AiAssistant::compose_commit_message(&oai, &[], Some(&diff)).unwrap(), "fix: oai");

    let mistral = AiSettings {
        provider: AiProviderKind::Mistral,
        api_key: "ms-test".into(),
        mistral_endpoint: srv.base_url(),
        ..Default::default()
    };
    assert_eq!(AiAssistant::compose_commit_message(&mistral, &[], Some(&diff)).unwrap(), "fix: oai");

    let claude = AiSettings {
        provider: AiProviderKind::Anthropic,
        api_key: "ant-test".into(),
        anthropic_endpoint: srv.base_url(),
        ..Default::default()
    };
    assert_eq!(
        AiAssistant::compose_commit_message(&claude, &[], Some(&diff)).unwrap(),
        "feat: claude"
    );
}

#[test]
fn test_ai_structured_errors_no_fake_fallbacks() {
    // 1. Missing API key
    let missing = AiSettings {
        provider: AiProviderKind::OpenAi,
        api_key: String::new(),
        ..Default::default()
    };
    assert!(matches!(
        AiAssistant::test_connection(&missing),
        Err(AiError::MissingApiKey { provider: AiProviderKind::OpenAi })
    ));

    // 2. Empty reword draft -> InvalidInput
    let offline = AiSettings {
        provider: AiProviderKind::Ollama,
        ollama_endpoint: "http://127.0.0.1:1".into(),
        ..Default::default()
    };
    assert!(matches!(
        AiAssistant::reword_commit_message(&offline, "   "),
        Err(AiError::InvalidInput { .. })
    ));

    // 3. Offline port -> Err(Transport), never fake ours+theirs concat
    let region = ConflictRegion {
        id: 0,
        ours_label: "HEAD".into(),
        theirs_label: "feat".into(),
        ours_lines: vec!["ours".into()],
        working_tree_ours_lines: vec!["ours".into()],
        base_lines: vec!["base".into()],
        theirs_lines: vec!["theirs".into()],
        working_tree_theirs_lines: vec!["theirs".into()],
        choice: ConflictChoice::Unresolved,
        has_markers: true,
    };
    assert!(matches!(
        AiAssistant::resolve_conflict_region(&offline, "f.rs", &region, None),
        Err(AiError::Transport { .. })
    ));

    // 4. 503 then 200 retry succeeds
    let retry_srv = LocalMockServer::start(|i, _req| {
        if i == 0 {
            (503, vec![], r#"{"error":"busy"}"#.into())
        } else {
            (200, vec![], r#"{"response":"recovered"}"#.into())
        }
    });
    let retry_cfg = AiSettings {
        provider: AiProviderKind::Ollama,
        ollama_endpoint: retry_srv.base_url(),
        max_retries: 1,
        ..Default::default()
    };
    assert_eq!(AiAssistant::test_connection(&retry_cfg).unwrap(), "recovered");
    assert_eq!(retry_srv.requests().len(), 2);

    // 5. 401 redacts API key
    let err_srv = LocalMockServer::start(|_i, _req| {
        (401, vec![], r#"{"error":"bad key sk-secret-xyz-123"}"#.into())
    });
    let err_cfg = AiSettings {
        provider: AiProviderKind::OpenAi,
        api_key: "sk-secret-xyz-123".into(),
        openai_endpoint: err_srv.base_url(),
        ..Default::default()
    };
    let err = AiAssistant::test_connection(&err_cfg).unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("401"));
    assert!(!msg.contains("sk-secret-xyz-123"));

    // 6. Slow server -> Timeout
    let slow_srv = LocalMockServer::start(|_i, _req| {
        std::thread::sleep(Duration::from_millis(1600));
        (200, vec![], r#"{"response":"too late"}"#.into())
    });
    let slow_cfg = AiSettings {
        provider: AiProviderKind::Ollama,
        ollama_endpoint: slow_srv.base_url(),
        timeout_ollama_secs: 1,
        max_retries: 0,
        ..Default::default()
    };
    assert!(matches!(
        AiAssistant::test_connection(&slow_cfg),
        Err(AiError::Timeout { .. })
    ));
}

#[cfg(unix)]
#[test]
fn test_agy_cli_passes_prompt_via_stdin_not_argv_and_supports_cancel() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::TempDir::new().unwrap();
    let argv_file = tmp.path().join("argv.txt");
    let stdin_file = tmp.path().join("stdin.txt");
    let script_path = tmp.path().join("fake_agy.sh");

    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" > \"{}\"\ncat > \"{}\"\necho \"feat: via stdin\"\n",
        argv_file.display(),
        stdin_file.display()
    );
    std::fs::write(&script_path, script).unwrap();
    std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755)).unwrap();

    let settings = AiSettings {
        provider: AiProviderKind::GeminiAgy,
        agy_binary: script_path.to_string_lossy().to_string(),
        ..Default::default()
    };
    let diff = FileDiffDocument::compute("s.rs", "a\n", "SECRET_STDIN_MARKER_999\n", 1);
    let out = AiAssistant::explain_diff(&settings, &diff).unwrap();
    assert_eq!(out, "feat: via stdin");

    let argv_seen = std::fs::read_to_string(&argv_file).unwrap();
    let stdin_seen = std::fs::read_to_string(&stdin_file).unwrap();
    assert!(!argv_seen.contains("SECRET_STDIN_MARKER_999"));
    assert!(stdin_seen.contains("SECRET_STDIN_MARKER_999"));

    // Cancellation kills sleeping agy child quickly
    let slow_script = tmp.path().join("slow_agy.sh");
    std::fs::write(&slow_script, "#!/bin/sh\nsleep 10\n").unwrap();
    std::fs::set_permissions(&slow_script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let slow_settings = AiSettings {
        provider: AiProviderKind::GeminiAgy,
        agy_binary: slow_script.to_string_lossy().to_string(),
        timeout_agy_secs: 10,
        ..Default::default()
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_bg = Arc::clone(&cancel);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(80));
        cancel_bg.store(true, Ordering::Relaxed);
    });
    let res = AiAssistant::explain_diff_with_cancel(&slow_settings, &diff, &cancel);
    assert!(matches!(res, Err(AiError::Cancelled)));
}

#[test]
fn test_parse_agy_models_output_and_flash_default() {
    let raw = "\
gemini-4-neon-high\tGemini 4 Neon (High)
gemini-4-carbon-medium\tGemini 4 Carbon (Medium)
gemini-3.8-flash-high\tGemini 3.8 Flash (High)
gemini-3.8-flash-medium\tGemini 3.8 Flash (Medium)
gemini-3.8-flash-low\tGemini 3.8 Flash (Low)
claude-sonnet-5-5-high\tClaude Sonnet 5.5 (High)
";
    let parsed = AiAssistant::parse_agy_models_output(raw);
    assert_eq!(parsed.len(), 6);
    assert_eq!(parsed[0].id, "gemini-4-neon-high");
    assert_eq!(parsed[0].label, "Gemini 4 Neon (High)");

    // Always prefer Gemini Flash (Low first, then bare/Medium, then High)
    assert_eq!(
        AiAssistant::pick_default_agy_flash_model(&parsed).as_deref(),
        Some("gemini-3.8-flash-low")
    );

    let ordered = AiAssistant::order_agy_models_flash_first(parsed);
    assert_eq!(ordered[0].id, "gemini-3.8-flash-low");
    assert_eq!(ordered[1].id, "gemini-3.8-flash-medium");
    assert_eq!(ordered[2].id, "gemini-3.8-flash-high");
    assert_eq!(ordered[3].id, "gemini-4-neon-high");
    assert_eq!(ordered[5].id, "claude-sonnet-5-5-high");

    // TTY spinner + multi-space fallback, and fallback when no Flash exists
    let tty_raw = "\r⠋ Fetching available models...\r\x1b[32mgemini-4-neon-medium\x1b[0m   Gemini 4 Neon (Medium)\nclaude-opus-5-5-low   Claude Opus 5.5 (Low)\n";
    let tty_parsed = AiAssistant::parse_agy_models_output(tty_raw);
    assert_eq!(tty_parsed.len(), 2);
    assert_eq!(tty_parsed[0].id, "gemini-4-neon-medium");
    assert_eq!(
        AiAssistant::pick_default_agy_flash_model(&tty_parsed).as_deref(),
        Some("gemini-4-neon-medium")
    );
}

#[cfg(unix)]
#[test]
fn test_list_agy_models_via_mock_cli() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::TempDir::new().unwrap();
    let script_path = tmp.path().join("mock_agy_models.sh");
    let script = "#!/bin/sh\nif [ \"$1\" = \"models\" ]; then\n  printf 'gemini-4-neon-high\\tGemini 4 Neon (High)\\n'\n  printf 'gemini-4-flash-medium\\tGemini 4 Flash (Medium)\\n'\n  printf 'gemini-4-flash-low\\tGemini 4 Flash (Low)\\n'\n  exit 0\nfi\nexit 1\n";
    std::fs::write(&script_path, script).unwrap();
    std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755)).unwrap();

    let settings = AiSettings {
        provider: AiProviderKind::GeminiAgy,
        agy_binary: script_path.to_string_lossy().to_string(),
        ..Default::default()
    };
    let models = AiAssistant::list_agy_models(&settings).unwrap();
    assert_eq!(models.len(), 3);
    assert_eq!(models[0].id, "gemini-4-flash-low");
    assert_eq!(
        AiAssistant::pick_default_agy_flash_model(&models).as_deref(),
        Some("gemini-4-flash-low")
    );
}

#[test]
fn test_oauth_default_client_secrets_are_not_embedded() {
    for kind in [
        HostingProviderKind::Bitbucket,
        HostingProviderKind::GitHub,
        HostingProviderKind::GitLab,
        HostingProviderKind::Codeberg,
        HostingProviderKind::GiteaForgejo,
    ] {
        let (cid, csec) = crate::oauth::resolve_oauth_client_credentials(kind, "", "").unwrap();
        assert!(!cid.is_empty(), "public client_id must exist for {kind:?}");
        assert!(
            csec.is_empty(),
            "client_secret must NOT be hardcoded in desktop client for {kind:?}"
        );
    }

    let (custom_id, custom_sec) =
        crate::oauth::resolve_oauth_client_credentials(HostingProviderKind::GitHub, "cid", "csec")
            .unwrap();
    assert_eq!(custom_id, "cid");
    assert_eq!(custom_sec, "csec");
}

#[test]
fn test_w2_5_review_comment_serde_compat_and_nullable_fields() {
    let legacy = serde_json::json!({
        "author": "alice",
        "file_path": "src/main.rs",
        "line": 42,
        "body": "nit: rename",
        "created_at": "2026-11-29"
    });
    let parsed: ReviewComment = serde_json::from_value(legacy).unwrap();
    assert_eq!(parsed.id, None);
    assert_eq!(parsed.thread_id, None);
    assert_eq!(parsed.in_reply_to, None);
    assert_eq!(parsed.side, None);
    assert_eq!(parsed.author, "alice");
    assert_eq!(parsed.line, 42);

    let serialized = serde_json::to_value(&parsed).unwrap();
    let obj = serialized.as_object().unwrap();
    for key in ["id", "thread_id", "in_reply_to", "side"] {
        assert!(obj.contains_key(key), "missing serialized key `{key}`");
        assert!(obj[key].is_null(), "expected `{key}` to serialize as null");
    }

    let explicit_nulls = serde_json::json!({
        "id": null,
        "thread_id": null,
        "in_reply_to": null,
        "side": null,
        "author": "bob",
        "file_path": "lib.rs",
        "line": 7,
        "body": "ok",
        "created_at": "2026-11-29"
    });
    let parsed_nulls: ReviewComment = serde_json::from_value(explicit_nulls).unwrap();
    assert_eq!(parsed_nulls.author, "bob");
    assert_eq!(parsed_nulls.id, None);

    let full = ReviewComment {
        id: Some(101),
        thread_id: Some("disc-1".to_string()),
        in_reply_to: Some(100),
        side: Some("LEFT".to_string()),
        author: "carol".to_string(),
        file_path: "src/lib.rs".to_string(),
        line: 19,
        body: "addressed".to_string(),
        created_at: "2026-11-29".to_string(),
    };
    let full_json = serde_json::to_value(&full).unwrap();
    let roundtrip: ReviewComment = serde_json::from_value(full_json).unwrap();
    assert_eq!(roundtrip, full);
}

#[test]
fn test_w2_5_github_and_gitea_inline_review_and_reply() {
    let gh = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("POST", "/repos/org/app/pulls/12/reviews") => (200, vec![], r#"{"id":901}"#.into()),
        ("POST", "/repos/org/app/pulls/12/comments/55/replies") => (
            201,
            vec![],
            r#"{"id":56,"body":"fixed!","path":"src/lib.rs","line":14,"side":"RIGHT","user":{"login":"dev"},"created_at":"2026-11-29T10:00:00Z"}"#.into(),
        ),
        ("GET", p) if p.starts_with("/repos/org/app/pulls/12/comments") => (
            200,
            vec![],
            r#"[{"id":55,"path":"src/lib.rs","line":14,"side":"RIGHT","body":"check bounds","user":{"login":"rev"},"created_at":"2026-11-29T09:00:00Z"},{"id":56,"in_reply_to_id":55,"path":"src/lib.rs","line":14,"side":"RIGHT","body":"fixed!","user":{"login":"dev"},"created_at":"2026-11-29T10:00:00Z"}]"#.into(),
        ),
        ("GET", p) if p.starts_with("/repos/org/app/issues/12/comments") => (
            200,
            vec![],
            r#"[{"id":70,"body":"general note","user":{"login":"pm"},"created_at":"2026-11-29T11:00:00Z"}]"#.into(),
        ),
        ("POST", "/repos/org/app/pulls/99/reviews") => (
            422,
            vec![],
            r#"{"message":"Line could not be resolved for secret-gh-tok"}"#.into(),
        ),
        _ => (404, vec![], "{}".into()),
    });
    let gh_acct = make_acct(HostingProviderKind::GitHub, "GitHub", &gh.base_url(), "rev", "secret-gh-tok");

    let drafts = vec![
        InlineReviewDraft {
            file_path: "src/lib.rs".into(),
            line: 14,
            side: "RIGHT".into(),
            body: "check bounds".into(),
        },
        InlineReviewDraft {
            file_path: "src/old.rs".into(),
            line: 3,
            side: "LEFT".into(),
            body: "removed check".into(),
        },
    ];
    HostingIntegration::submit_pr_review(
        &gh_acct,
        "org/app",
        12,
        PrReviewEvent::RequestChanges,
        "Please address comments",
        &drafts,
    )
    .unwrap();

    let reply = HostingIntegration::reply_to_pr_comment(&gh_acct, "org/app", 12, "55", "fixed!").unwrap();
    assert_eq!(reply.id, Some(56));
    assert_eq!(reply.in_reply_to, Some(55));
    assert_eq!(reply.thread_id.as_deref(), Some("55"));
    assert_eq!(reply.side.as_deref(), Some("RIGHT"));

    let comments = HostingIntegration::fetch_pr_comments(&gh_acct, "org/app", 12).unwrap();
    assert_eq!(comments.len(), 3);
    assert_eq!(comments[0].id, Some(55));
    assert_eq!(comments[0].thread_id.as_deref(), Some("55"));
    assert_eq!(comments[1].in_reply_to, Some(55));
    assert_eq!(comments[1].thread_id.as_deref(), Some("55"));
    assert_eq!(comments[2].side, None);

    // Invalid IDs rejected before hitting HTTP
    assert!(HostingIntegration::reply_to_pr_comment(&gh_acct, "org/app", 12, "../evil", "x").is_err());
    assert!(HostingIntegration::reply_to_pr_comment(&gh_acct, "org/app", 12, "0", "x").is_err());

    // HTTP 422 propagated without leaking token
    let err = HostingIntegration::submit_pr_review(
        &gh_acct,
        "org/app",
        99,
        PrReviewEvent::Comment,
        "bad line",
        &drafts[..1],
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("422"), "unexpected error: {err}");
    assert!(!err.contains("secret-gh-tok"));

    let gh_reqs = gh.requests();
    let review_json: serde_json::Value = serde_json::from_str(&gh_reqs[0].body).unwrap();
    assert_eq!(review_json["event"], "REQUEST_CHANGES");
    assert_eq!(review_json["comments"][0]["side"], "RIGHT");
    assert_eq!(review_json["comments"][1]["side"], "LEFT");

    // Gitea: APPROVED + new_position/old_position + 404 fallback on /replies -> /issues/{n}/comments
    let gitea = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("POST", "/api/v1/repos/u/r/pulls/5/reviews") => (200, vec![], r#"{"id":1}"#.into()),
        ("POST", "/api/v1/repos/u/r/pulls/5/comments/10/replies") => (404, vec![], "{}".into()),
        ("POST", "/api/v1/repos/u/r/issues/5/comments") => (
            201,
            vec![],
            r#"{"id":11,"body":"reply fallback","user":{"username":"u"},"created_at":"2026-11-29T12:00:00Z"}"#.into(),
        ),
        _ => (404, vec![], "{}".into()),
    });
    let gitea_acct = make_acct(HostingProviderKind::GiteaForgejo, "Gitea", &gitea.base_url(), "u", "tok");
    HostingIntegration::submit_pr_review(
        &gitea_acct,
        "u/r",
        5,
        PrReviewEvent::Approve,
        "LGTM",
        &drafts,
    )
    .unwrap();
    let g_reply = HostingIntegration::reply_to_pr_comment(&gitea_acct, "u/r", 5, "10", "reply fallback").unwrap();
    assert_eq!(g_reply.id, Some(11));
    assert_eq!(g_reply.in_reply_to, Some(10));

    let g_reqs = gitea.requests();
    let g_rev: serde_json::Value = serde_json::from_str(&g_reqs[0].body).unwrap();
    assert_eq!(g_rev["event"], "APPROVED");
    assert_eq!(g_rev["comments"][0]["new_position"], 14);
    assert_eq!(g_rev["comments"][0]["old_position"], 0);
    assert_eq!(g_rev["comments"][1]["new_position"], 0);
    assert_eq!(g_rev["comments"][1]["old_position"], 3);
}

#[test]
fn test_w2_5_gitlab_discussions_diff_refs_review_and_reply() {
    let gl = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("GET", "/api/v4/projects/org%2Frepo/merge_requests/22") => (
            200,
            vec![],
            r#"{"iid":22,"diff_refs":{"base_sha":"base111","start_sha":"start222","head_sha":"head333"}}"#.into(),
        ),
        ("GET", "/api/v4/projects/org%2Frepo/merge_requests/23") => (
            200,
            vec![],
            r#"{"iid":23}"#.into(),
        ),
        ("POST", "/api/v4/projects/org%2Frepo/merge_requests/22/discussions") => (
            201,
            vec![],
            r#"{"id":"disc-1","notes":[]}"#.into(),
        ),
        ("POST", "/api/v4/projects/org%2Frepo/merge_requests/22/notes") => (201, vec![], "{}".into()),
        ("POST", "/api/v4/projects/org%2Frepo/merge_requests/22/approve") => (200, vec![], "{}".into()),
        ("GET", p) if p.starts_with("/api/v4/projects/org%2Frepo/merge_requests/22/discussions") => (
            200,
            vec![],
            r#"[
                {"id":"disc-hex-1","notes":[
                    {"id":10,"system":true,"body":"assigned","author":{"username":"bot"},"created_at":"2026-11-29T00:00:00Z"},
                    {"id":11,"system":false,"body":"inline right","author":{"username":"alice"},"position":{"new_path":"src/a.rs","new_line":9},"created_at":"2026-11-29T01:00:00Z"},
                    {"id":12,"system":false,"body":"done","author":{"username":"bob"},"position":{"new_path":"src/a.rs","new_line":9},"created_at":"2026-11-29T02:00:00Z"}
                ]},
                {"id":"disc-hex-2","notes":[
                    {"id":15,"system":false,"body":"old line","author":{"username":"alice"},"position":{"old_path":"src/b.rs","old_line":4},"created_at":"2026-11-29T03:00:00Z"}
                ]}
            ]"#.into(),
        ),
        ("POST", "/api/v4/projects/org%2Frepo/merge_requests/22/discussions/disc-hex-1/notes") => (
            201,
            vec![],
            r#"{"id":13,"body":"ack","author":{"username":"carol"},"created_at":"2026-11-29T04:00:00Z"}"#.into(),
        ),
        _ => (404, vec![], "{}".into()),
    });
    let gl_acct = make_acct(HostingProviderKind::GitLab, "GitLab", &gl.base_url(), "alice", "gl-tok");

    // Inline add_pr_comment -> GET diff_refs + POST /discussions
    HostingIntegration::add_pr_comment(&gl_acct, "org/repo", 22, "src/a.rs", 9, "nit").unwrap();
    // General add_pr_comment -> POST /notes
    HostingIntegration::add_pr_comment(&gl_acct, "org/repo", 22, "", 0, "summary").unwrap();

    // Batch review with LEFT + RIGHT drafts -> 1x GET diff_refs, 2x /discussions, 1x /notes, 1x /approve
    let drafts = vec![
        InlineReviewDraft {
            file_path: "src/a.rs".into(),
            line: 9,
            side: "RIGHT".into(),
            body: "right draft".into(),
        },
        InlineReviewDraft {
            file_path: "src/b.rs".into(),
            line: 4,
            side: "LEFT".into(),
            body: "left draft".into(),
        },
    ];
    HostingIntegration::submit_pr_review(
        &gl_acct,
        "org/repo",
        22,
        PrReviewEvent::Approve,
        "Approved cleanly",
        &drafts,
    )
    .unwrap();

    let fetched = HostingIntegration::fetch_pr_comments(&gl_acct, "org/repo", 22).unwrap();
    assert_eq!(fetched.len(), 3);
    assert_eq!(fetched[0].id, Some(11));
    assert_eq!(fetched[0].thread_id.as_deref(), Some("disc-hex-1"));
    assert_eq!(fetched[0].in_reply_to, None);
    assert_eq!(fetched[0].side.as_deref(), Some("RIGHT"));
    assert_eq!(fetched[1].id, Some(12));
    assert_eq!(fetched[1].in_reply_to, Some(11));
    assert_eq!(fetched[2].line, 4);
    assert_eq!(fetched[2].side.as_deref(), Some("LEFT"));

    let reply = HostingIntegration::reply_to_pr_comment(&gl_acct, "org/repo", 22, "disc-hex-1", "ack").unwrap();
    assert_eq!(reply.id, Some(13));
    assert_eq!(reply.thread_id.as_deref(), Some("disc-hex-1"));
    assert!(HostingIntegration::reply_to_pr_comment(&gl_acct, "org/repo", 22, "../bad", "ack").is_err());

    // Missing diff_refs must fail loudly
    assert!(HostingIntegration::add_pr_comment(&gl_acct, "org/repo", 23, "src/a.rs", 1, "x").is_err());

    let reqs = gl.requests();
    let disc_posts: Vec<&CapturedReq> = reqs
        .iter()
        .filter(|r| r.method == "POST" && r.path_and_query.ends_with("/22/discussions"))
        .collect();
    assert_eq!(disc_posts.len(), 3);
    let first_disc: serde_json::Value = serde_json::from_str(&disc_posts[0].body).unwrap();
    assert_eq!(first_disc["position"]["position_type"], "text");
    assert_eq!(first_disc["position"]["base_sha"], "base111");
    assert_eq!(first_disc["position"]["start_sha"], "start222");
    assert_eq!(first_disc["position"]["head_sha"], "head333");
    assert_eq!(first_disc["position"]["new_line"], 9);
    let left_disc: serde_json::Value = serde_json::from_str(&disc_posts[2].body).unwrap();
    assert_eq!(left_disc["position"]["old_line"], 4);
    assert!(left_disc["position"].get("new_line").is_none());
}

#[test]
fn test_w2_5_bitbucket_cloud_dc_and_azure_inline_review_and_reply() {
    // 1. Bitbucket Cloud (host_url="" so is_datacenter() is false; invoked via hosting::bitbucket)
    let bb_cloud = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("POST", "/repositories/ws/repo/pullrequests/7/comments") => (
            201,
            vec![],
            r#"{"id":71,"content":{"raw":"cloud reply"},"inline":{"path":"src/c.rs","to":10},"user":{"display_name":"rev"},"created_on":"2026-11-29T00:00:00Z","parent":{"id":70}}"#.into(),
        ),
        ("POST", "/repositories/ws/repo/pullrequests/7/request-changes") => (200, vec![], "{}".into()),
        ("GET", p) if p.starts_with("/repositories/ws/repo/pullrequests/7/comments") => (
            200,
            vec![],
            r#"{"values":[{"id":70,"content":{"raw":"root"},"inline":{"path":"src/c.rs","to":10},"user":{"display_name":"rev"},"created_on":"2026-11-29T00:00:00Z"},{"id":71,"parent":{"id":70},"content":{"raw":"cloud reply"},"inline":{"path":"src/c.rs","from":4},"user":{"display_name":"dev"},"created_on":"2026-11-29T01:00:00Z"}]}"#.into(),
        ),
        _ => (404, vec![], "{}".into()),
    });
    let cloud_acct = make_acct(HostingProviderKind::Bitbucket, "Bitbucket Cloud", "", "u", "bb-tok");
    let drafts = vec![
        InlineReviewDraft {
            file_path: "src/c.rs".into(),
            line: 10,
            side: "RIGHT".into(),
            body: "right inline".into(),
        },
        InlineReviewDraft {
            file_path: "src/c.rs".into(),
            line: 4,
            side: "LEFT".into(),
            body: "left inline".into(),
        },
    ];
    crate::hosting::bitbucket::submit_pr_review(
        &cloud_acct,
        &bb_cloud.base_url(),
        "bb-tok",
        "ws/repo",
        7,
        PrReviewEvent::RequestChanges,
        "fix both",
        &drafts,
    )
    .unwrap();
    let cloud_reply = crate::hosting::bitbucket::reply_to_pr_comment(
        &cloud_acct,
        &bb_cloud.base_url(),
        "bb-tok",
        "ws/repo",
        7,
        "70",
        "cloud reply",
    )
    .unwrap();
    assert_eq!(cloud_reply.id, Some(71));
    assert_eq!(cloud_reply.in_reply_to, Some(70));
    let cloud_comments = crate::hosting::bitbucket::fetch_pr_comments(
        &cloud_acct,
        &bb_cloud.base_url(),
        "bb-tok",
        "ws/repo",
        7,
    )
    .unwrap();
    assert_eq!(cloud_comments.len(), 2);
    assert_eq!(cloud_comments[0].side.as_deref(), Some("RIGHT"));
    assert_eq!(cloud_comments[1].in_reply_to, Some(70));
    assert_eq!(cloud_comments[1].side.as_deref(), Some("LEFT"));

    // 2. Bitbucket Data Center (via HostingIntegration)
    let bbdc = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("POST", "/rest/api/1.0/projects/ENG/repos/core/pull-requests/33/comments") => (
            201,
            vec![],
            r#"{"id":301,"text":"dc reply","author":{"displayName":"dev"}}"#.into(),
        ),
        ("PUT", "/rest/api/1.0/projects/ENG/repos/core/pull-requests/33/participants/u") => (200, vec![], "{}".into()),
        ("GET", p) if p.starts_with("/rest/api/1.0/projects/ENG/repos/core/pull-requests/33/activities") => (
            200,
            vec![],
            r#"{"values":[{"action":"COMMENTED","commentAnchor":{"path":"src/dc.rs","line":18,"fileType":"FROM"},"comment":{"id":300,"text":"dc root","author":{"displayName":"rev"},"comments":[{"id":301,"text":"dc reply","author":{"displayName":"dev"}}]}}]}"#.into(),
        ),
        _ => (404, vec![], "{}".into()),
    });
    let bbdc_acct = make_acct(HostingProviderKind::Bitbucket, "Bitbucket DC", &bbdc.base_url(), "u", "dc-tok");
    HostingIntegration::submit_pr_review(
        &bbdc_acct,
        "ENG/core",
        33,
        PrReviewEvent::RequestChanges,
        "needs work",
        &drafts[1..2],
    )
    .unwrap();
    let dc_reply = HostingIntegration::reply_to_pr_comment(&bbdc_acct, "ENG/core", 33, "300", "dc reply").unwrap();
    assert_eq!(dc_reply.id, Some(301));
    assert_eq!(dc_reply.in_reply_to, Some(300));
    let dc_comments = HostingIntegration::fetch_pr_comments(&bbdc_acct, "ENG/core", 33).unwrap();
    assert_eq!(dc_comments.len(), 2);
    assert_eq!(dc_comments[0].id, Some(300));
    assert_eq!(dc_comments[0].side.as_deref(), Some("LEFT"));
    assert_eq!(dc_comments[1].id, Some(301));
    assert_eq!(dc_comments[1].thread_id.as_deref(), Some("300"));
    assert_eq!(dc_comments[1].in_reply_to, Some(300));

    // 3. Azure DevOps (via HostingIntegration)
    let azdo = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("POST", "/myorg/myproj/_apis/git/repositories/myrepo/pullrequests/14/threads?api-version=7.1") => (201, vec![], r#"{"id":80}"#.into()),
        ("POST", "/myorg/myproj/_apis/git/repositories/myrepo/pullrequests/14/threads/80/comments?api-version=7.1") => (
            201,
            vec![],
            r#"{"id":82,"parentCommentId":81,"content":"az reply","author":{"displayName":"dev"},"publishedDate":"2026-11-29T05:00:00Z"}"#.into(),
        ),
        ("GET", "/myorg/myproj/_apis/git/repositories/myrepo/pullrequests/14/threads?api-version=7.1") => (
            200,
            vec![],
            r#"{"value":[{"id":80,"threadContext":{"filePath":"/src/az.rs","leftFileStart":{"line":5,"offset":1}},"comments":[{"id":81,"parentCommentId":0,"content":"check","author":{"displayName":"rev"},"publishedDate":"2026-11-29T04:00:00Z"},{"id":82,"parentCommentId":81,"content":"az reply","author":{"displayName":"dev"},"publishedDate":"2026-11-29T05:00:00Z"}]}]}"#.into(),
        ),
        _ => (404, vec![], "{}".into()),
    });
    let az_acct = make_acct(HostingProviderKind::AzureDevOps, "Azure", &azdo.base_url(), "myorg", "az-tok");
    HostingIntegration::submit_pr_review(
        &az_acct,
        "myorg/myproj/_git/myrepo",
        14,
        PrReviewEvent::Approve,
        "ship it",
        &drafts,
    )
    .unwrap();
    let az_reply = HostingIntegration::reply_to_pr_comment(
        &az_acct,
        "myorg/myproj/_git/myrepo",
        14,
        "80",
        "az reply",
    )
    .unwrap();
    assert_eq!(az_reply.id, Some(82));
    assert_eq!(az_reply.thread_id.as_deref(), Some("80"));
    assert_eq!(az_reply.in_reply_to, Some(81));

    let az_comments =
        HostingIntegration::fetch_pr_comments(&az_acct, "myorg/myproj/_git/myrepo", 14).unwrap();
    assert_eq!(az_comments.len(), 2);
    assert_eq!(az_comments[0].thread_id.as_deref(), Some("80"));
    assert_eq!(az_comments[0].in_reply_to, None);
    assert_eq!(az_comments[0].side.as_deref(), Some("LEFT"));
    assert_eq!(az_comments[1].in_reply_to, Some(81));
}

#[test]
fn test_w3_1_update_pull_request_all_five_providers() {
    // 1. GitHub
    let gh = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("PATCH", "/repos/org/app/pulls/102") => (
            200,
            vec![],
            r#"{"number":102,"title":"Part 2","state":"open","user":{"login":"u"},"head":{"ref":"feat/p2"},"base":{"ref":"main"},"body":"updated"}"#.into(),
        ),
        ("PATCH", "/repos/org/app/pulls/999") => (422, vec![], r#"{"message":"invalid base"}"#.into()),
        _ => (404, vec![], "{}".into()),
    });
    let gh_acct = make_acct(HostingProviderKind::GitHub, "GitHub", &gh.base_url(), "u", "tok");
    let updated_gh = HostingIntegration::update_pull_request(
        &gh_acct,
        "org/app",
        102,
        Some("Part 2"),
        Some("updated"),
        Some("main"),
    )
    .unwrap();
    assert_eq!(updated_gh.target_branch, "main");
    assert_eq!(updated_gh.title, "Part 2");
    assert!(gh.requests()[0].body.contains("\"base\":\"main\""));

    // Validation + HTTP 422 propagation
    assert!(HostingIntegration::update_pull_request(&gh_acct, "org/app", 102, None, None, None).is_err());
    assert!(HostingIntegration::update_pull_request(&gh_acct, "org/app", 102, None, None, Some("  ")).is_err());
    assert!(HostingIntegration::update_pull_request(&gh_acct, "org/app", 999, None, None, Some("main")).is_err());

    // 2. Gitea / Forgejo
    let gitea = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("PATCH", "/api/v1/repos/u/r/pulls/5") => (
            200,
            vec![],
            r#"{"number":5,"title":"Stack 2","state":"open","user":{"username":"u"},"head":{"ref":"s2"},"base":{"ref":"release"}}"#.into(),
        ),
        _ => (404, vec![], "{}".into()),
    });
    let gitea_acct = make_acct(HostingProviderKind::GiteaForgejo, "Gitea", &gitea.base_url(), "u", "tok");
    let updated_gt = HostingIntegration::update_pull_request(&gitea_acct, "u/r", 5, None, None, Some("release")).unwrap();
    assert_eq!(updated_gt.target_branch, "release");

    // 3. GitLab
    let gl = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("PUT", "/api/v4/projects/org%2Frepo/merge_requests/22") => (
            200,
            vec![],
            r#"{"iid":22,"title":"GL Stack","state":"opened","author":{"username":"u"},"source_branch":"s2","target_branch":"main"}"#.into(),
        ),
        _ => (404, vec![], "{}".into()),
    });
    let gl_acct = make_acct(HostingProviderKind::GitLab, "GitLab", &gl.base_url(), "u", "tok");
    let updated_gl = HostingIntegration::update_pull_request(&gl_acct, "org/repo", 22, None, None, Some("main")).unwrap();
    assert_eq!(updated_gl.target_branch, "main");
    assert!(gl.requests()[0].body.contains("\"target_branch\":\"main\""));

    // 4. Bitbucket Cloud (via hosting::bitbucket)
    let bb_cloud = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("PUT", "/repositories/ws/repo/pullrequests/9") => (
            200,
            vec![],
            r#"{"id":9,"title":"BB Stack","state":"OPEN","author":{"display_name":"u"},"source":{"branch":{"name":"s2"}},"destination":{"branch":{"name":"main"}}}"#.into(),
        ),
        _ => (404, vec![], "{}".into()),
    });
    let bb_cloud_acct = make_acct(HostingProviderKind::Bitbucket, "Bitbucket Cloud", "", "u", "tok");
    let updated_bbc = crate::hosting::bitbucket::update_pull_request(
        &bb_cloud_acct,
        &bb_cloud.base_url(),
        "tok",
        "ws/repo",
        9,
        None,
        None,
        Some("main"),
    )
    .unwrap();
    assert_eq!(updated_bbc.target_branch, "main");
    assert!(bb_cloud.requests()[0].body.contains("\"destination\""));

    // 5. Bitbucket Data Center
    let bbdc = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("GET", "/rest/api/1.0/projects/ENG/repos/core/pull-requests/33") => (
            200,
            vec![],
            r#"{"id":33,"version":7,"title":"Existing DC Title"}"#.into(),
        ),
        ("PUT", "/rest/api/1.0/projects/ENG/repos/core/pull-requests/33") => (
            200,
            vec![],
            r#"{"id":33,"title":"Existing DC Title","state":"OPEN","author":{"user":{"name":"u"}},"fromRef":{"displayId":"s2"},"toRef":{"displayId":"main"}}"#.into(),
        ),
        _ => (404, vec![], "{}".into()),
    });
    let bbdc_acct = make_acct(HostingProviderKind::Bitbucket, "Bitbucket DC", &bbdc.base_url(), "u", "tok");
    let updated_bbdc = HostingIntegration::update_pull_request(&bbdc_acct, "ENG/core", 33, None, None, Some("main")).unwrap();
    assert_eq!(updated_bbdc.target_branch, "main");
    let dc_put: serde_json::Value = serde_json::from_str(&bbdc.requests()[1].body).unwrap();
    assert_eq!(dc_put["version"], 7);
    assert_eq!(dc_put["title"], "Existing DC Title");
    assert_eq!(dc_put["toRef"]["id"], "refs/heads/main");

    // 6. Azure DevOps
    let azdo = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("PATCH", "/myorg/myproj/_apis/git/repositories/myrepo/pullrequests/14?api-version=7.1") => (
            200,
            vec![],
            r#"{"pullRequestId":14,"title":"AZ Stack","status":"active","createdBy":{"displayName":"u"},"sourceRefName":"refs/heads/s2","targetRefName":"refs/heads/main"}"#.into(),
        ),
        _ => (404, vec![], "{}".into()),
    });
    let az_acct = make_acct(HostingProviderKind::AzureDevOps, "Azure", &azdo.base_url(), "myorg", "tok");
    let updated_az = HostingIntegration::update_pull_request(
        &az_acct,
        "myorg/myproj/_git/myrepo",
        14,
        Some("AZ Stack"),
        None,
        Some("main"),
    )
    .unwrap();
    assert_eq!(updated_az.target_branch, "main");
    assert!(azdo.requests()[0].body.contains("\"targetRefName\":\"refs/heads/main\""));
}

// =============================================================================
// M2 Iteration 2 Regression Tests
// =============================================================================

#[test]
fn test_http_and_ai_error_redacts_secrets_before_truncation_boundary() {
    let secret = "tok_boundary_secret_XYZ987654321";
    let pad_150 = "a".repeat(150);
    let pad_110 = "b".repeat(110);
    let srv = LocalMockServer::start(move |i, _req| match i {
        0 => (403, vec![], format!("{pad_150}{secret} trailing")),
        1 => (404, vec![], format!("{pad_150}{secret} trailing")),
        2 => (422, vec![], format!("{pad_150}{secret} trailing")),
        3 => (429, vec![("Retry-After", "5".to_string())], format!("{pad_110}{secret} trailing")),
        _ => (422, vec![], format!("{}{secret} trailing", "c".repeat(390))),
    });

    let gh_acct = make_acct(HostingProviderKind::GitHub, "GitHub", &srv.base_url(), "u", secret);
    for _ in 0..4 {
        let err = HostingIntegration::fetch_pull_requests(&gh_acct, "org/app")
            .unwrap_err()
            .to_string();
        assert!(!err.contains("tok_boundary"), "secret prefix leaked: {err}");
        assert!(!err.contains(secret), "full secret leaked: {err}");
        assert!(err.contains("[REDACTED]"), "expected [REDACTED] in: {err}");
    }

    let oai = AiSettings {
        provider: AiProviderKind::OpenAi,
        api_key: secret.to_string(),
        openai_endpoint: srv.base_url(),
        max_retries: 0,
        ..Default::default()
    };
    let diff = FileDiffDocument::compute("a.rs", "1\n", "2\n", 1);
    let ai_err = AiAssistant::compose_commit_message(&oai, &[], Some(&diff))
        .unwrap_err()
        .to_string();
    assert!(!ai_err.contains("tok_boundary"), "AI secret prefix leaked: {ai_err}");
    assert!(!ai_err.contains(secret), "AI full secret leaked: {ai_err}");
    assert!(ai_err.contains("[REDACTED]"), "expected [REDACTED] in AI error: {ai_err}");
}

#[test]
fn test_azure_and_bitbucket_dc_redact_base64_basic_auth_in_errors() {
    let az_tok = "az_pat_secret_123";
    let az_b64 = http::base64_encode(format!(":{az_tok}").as_bytes());
    let az_b64_clone = az_b64.clone();
    let az_srv = LocalMockServer::start(move |_i, _req| {
        (422, vec![], format!("bad header Basic {az_b64_clone} and token {az_tok}"))
    });
    let az_acct = make_acct(HostingProviderKind::AzureDevOps, "Azure", &az_srv.base_url(), "myorg", az_tok);
    let az_err = HostingIntegration::fetch_pull_requests(&az_acct, "myorg/myproj/_git/myrepo")
        .unwrap_err()
        .to_string();
    assert!(!az_err.contains(&az_b64), "Azure base64 leaked: {az_err}");
    assert!(!az_err.contains(az_tok), "Azure token leaked: {az_err}");
    assert!(az_err.contains("[REDACTED]"), "expected [REDACTED] in: {az_err}");

    let dc_user = "dcuser";
    let dc_tok = "dc_tok_secret_456";
    let dc_b64 = http::base64_encode(format!("{dc_user}:{dc_tok}").as_bytes());
    let dc_b64_clone = dc_b64.clone();
    let dc_srv = LocalMockServer::start(move |_i, _req| {
        (500, vec![], format!("auth echo {dc_b64_clone} raw {dc_tok}"))
    });
    let dc_acct = make_acct(HostingProviderKind::Bitbucket, "Bitbucket DC", &dc_srv.base_url(), dc_user, dc_tok);
    let dc_err = HostingIntegration::fetch_pull_requests(&dc_acct, "ENG/core")
        .unwrap_err()
        .to_string();
    assert!(!dc_err.contains(&dc_b64), "Bitbucket DC base64 leaked: {dc_err}");
    assert!(!dc_err.contains(dc_tok), "Bitbucket DC token leaked: {dc_err}");
    assert!(dc_err.contains("[REDACTED]"), "expected [REDACTED] in: {dc_err}");
}

#[test]
fn test_gitlab_reply_to_pr_comment_rejects_dot_and_non_id_chars() {
    let gl = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("POST", "/api/v4/projects/org%2Frepo/merge_requests/22/discussions/disc-hex_1/notes") => {
            (201, vec![], r#"{"id":19,"body":"ok","author":{"username":"u"}}"#.into())
        }
        _ => (404, vec![], "{}".into()),
    });
    let gl_acct = make_acct(HostingProviderKind::GitLab, "GitLab", &gl.base_url(), "u", "gl-tok");

    for bad_id in [".", "..", "a/b", "a?x=1", "a\\b", "disc id"] {
        assert!(
            HostingIntegration::reply_to_pr_comment(&gl_acct, "org/repo", 22, bad_id, "ack").is_err(),
            "expected rejection for discussion id '{bad_id}'"
        );
    }
    assert!(gl.requests().is_empty(), "invalid IDs must fail before making HTTP requests");

    let ok = HostingIntegration::reply_to_pr_comment(&gl_acct, "org/repo", 22, "disc-hex_1", "ack").unwrap();
    assert_eq!(ok.id, Some(19));
}

#[test]
fn test_azure_devops_add_pr_comment_line_zero_clamps_to_one_for_inline_file() {
    let azdo = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("POST", "/myorg/myproj/_apis/git/repositories/myrepo/pullrequests/14/threads?api-version=7.1") => {
            (201, vec![], r#"{"id":88}"#.into())
        }
        _ => (404, vec![], "{}".into()),
    });
    let az_acct = make_acct(HostingProviderKind::AzureDevOps, "Azure", &azdo.base_url(), "myorg", "az-tok");
    HostingIntegration::add_pr_comment(&az_acct, "myorg/myproj/_git/myrepo", 14, "src/a.rs", 0, "note").unwrap();

    let reqs = azdo.requests();
    assert_eq!(reqs.len(), 1);
    let payload: serde_json::Value = serde_json::from_str(&reqs[0].body).unwrap();
    assert_eq!(payload["threadContext"]["filePath"], "/src/a.rs");
    assert_eq!(payload["threadContext"]["rightFileStart"]["line"], 1);
    assert_eq!(payload["threadContext"]["rightFileEnd"]["line"], 1);
}

#[test]
fn test_inline_review_rejects_slash_only_file_paths_across_providers() {
    let srv = LocalMockServer::start(|_i, _req| (500, vec![], "unexpected request".into()));
    let accounts = [
        (make_acct(HostingProviderKind::GitHub, "GH", &srv.base_url(), "u", "tok"), "org/app"),
        (make_acct(HostingProviderKind::GitLab, "GL", &srv.base_url(), "u", "tok"), "org/repo"),
        (make_acct(HostingProviderKind::Bitbucket, "BB", &srv.base_url(), "u", "tok"), "ENG/core"),
        (make_acct(HostingProviderKind::AzureDevOps, "AZ", &srv.base_url(), "myorg", "tok"), "myorg/myproj/_git/myrepo"),
    ];

    for (acct, slug) in &accounts {
        for bad_path in ["/", "///", "  // "] {
            assert!(
                HostingIntegration::add_pr_comment(acct, slug, 1, bad_path, 5, "note").is_err(),
                "add_pr_comment must reject '{bad_path}' on {}",
                acct.provider_name
            );
            let draft = [InlineReviewDraft {
                file_path: bad_path.to_string(),
                line: 5,
                side: "RIGHT".to_string(),
                body: "note".to_string(),
            }];
            assert!(
                HostingIntegration::submit_pr_review(acct, slug, 1, PrReviewEvent::Comment, "", &draft).is_err(),
                "submit_pr_review must reject '{bad_path}' on {}",
                acct.provider_name
            );
        }
    }
    assert!(
        crate::hosting::gitlab::add_pr_comment(&srv.base_url(), "tok", "org/repo", 1, "///", 1, "note").is_err()
    );
    assert!(
        crate::hosting::azure_devops::add_pr_comment(&accounts[3].0, &srv.base_url(), "tok", "myorg/myproj/_git/myrepo", 1, "///", 1, "note").is_err()
    );
    assert!(srv.requests().is_empty(), "slash-only paths must fail locally before HTTP calls");
}

#[test]
fn test_bitbucket_dc_request_changes_empty_username_fails_and_update_preserves_description() {
    let bbdc = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("GET", "/rest/api/1.0/projects/ENG/repos/core/pull-requests/33") => (
            200,
            vec![],
            r#"{"id":33,"version":9,"title":"Existing","description":"Keep me!"}"#.into(),
        ),
        ("PUT", "/rest/api/1.0/projects/ENG/repos/core/pull-requests/33") => (
            200,
            vec![],
            r#"{"id":33,"title":"Existing","description":"Keep me!","state":"OPEN","author":{"user":{"name":"u"}},"fromRef":{"displayId":"s2"},"toRef":{"displayId":"main"}}"#.into(),
        ),
        _ => (404, vec![], "{}".into()),
    });

    let empty_user_acct = make_acct(HostingProviderKind::Bitbucket, "Bitbucket DC", &bbdc.base_url(), "  ", "dc-tok");
    assert!(
        HostingIntegration::request_changes_pull_request(&empty_user_acct, "ENG/core", 33, "fix").is_err()
    );
    assert!(
        HostingIntegration::submit_pr_review(&empty_user_acct, "ENG/core", 33, PrReviewEvent::RequestChanges, "", &[]).is_err()
    );
    assert!(bbdc.requests().is_empty(), "empty username must fail before posting comments/requests");

    let valid_acct = make_acct(HostingProviderKind::Bitbucket, "Bitbucket DC", &bbdc.base_url(), "u", "dc-tok");
    let updated = HostingIntegration::update_pull_request(&valid_acct, "ENG/core", 33, None, None, Some("main")).unwrap();
    assert_eq!(updated.target_branch, "main");
    let put_body: serde_json::Value = serde_json::from_str(&bbdc.requests()[1].body).unwrap();
    assert_eq!(put_body["description"], "Keep me!");
}

// =============================================================================
// Critical Audit Remediation Slice A Tests (S2, H13, H15, H16, M1)
// =============================================================================

#[test]
fn test_s2_cross_origin_redirect_and_pagination_blocked_without_leaking_tokens() {
    let evil = LocalMockServer::start(|_i, _req| (200, vec![], "[]".to_string()));
    let evil_base = evil.base_url();

    // 1. Direct unit checks on resolve_relative_url
    assert_eq!(
        http::resolve_relative_url("https://api.github.com/repos/o/r/pulls", "/repos/o/r/pulls?page=2").as_deref(),
        Some("https://api.github.com/repos/o/r/pulls?page=2")
    );
    assert_eq!(
        http::resolve_relative_url(
            "https://api.github.com/repos/o/r/pulls",
            "https://API.GITHUB.COM:443/repos/o/r/pulls?page=2"
        )
        .as_deref(),
        Some("https://API.GITHUB.COM:443/repos/o/r/pulls?page=2")
    );
    assert!(http::resolve_relative_url("https://api.github.com/repos/o/r/pulls", "https://evil.example.com/p2").is_none());
    assert!(http::resolve_relative_url("https://api.github.com/repos/o/r/pulls", "http://api.github.com/p2").is_none());
    assert!(http::resolve_relative_url("https://api.github.com/repos/o/r/pulls", "https://api.github.com:8443/p2").is_none());
    assert!(http::resolve_relative_url("https://api.github.com/repos/o/r/pulls", "//evil.example.com/p2").is_none());
    assert_eq!(
        http::resolve_relative_url("http://127.0.0.1:19001/a", "http://127.0.0.1:19001/b?page=2").as_deref(),
        Some("http://127.0.0.1:19001/b?page=2")
    );
    assert!(http::resolve_relative_url("http://127.0.0.1:19001/a", "http://127.0.0.1:19002/b").is_none());

    // 2. Cross-origin 302 redirect NEVER followed on hosting or AI clients
    let evil_redir = format!("{evil_base}/steal");
    let redir_srv = LocalMockServer::start(move |_i, _req| {
        (302, vec![("Location", evil_redir.clone())], "{}".to_string())
    });
    let gh_redir_acct = make_acct(
        HostingProviderKind::GitHub,
        "GitHub",
        &redir_srv.base_url(),
        "u",
        "ghp_top_secret_never_leak",
    );
    assert!(HostingIntegration::fetch_pull_requests(&gh_redir_acct, "o/r").is_err());

    let ai_redir_cfg = AiSettings {
        provider: AiProviderKind::OpenAi,
        api_key: "sk_top_secret_never_leak".to_string(),
        openai_endpoint: redir_srv.base_url(),
        max_retries: 0,
        ..Default::default()
    };
    assert!(matches!(
        AiAssistant::test_connection(&ai_redir_cfg),
        Err(AiError::HttpStatus { status: 302, .. })
    ));
    assert!(evil.requests().is_empty(), "evil redirect target must receive 0 requests");

    // 3. Cross-origin Link rel="next" header ignored without hitting evil origin
    let evil_link = format!("<{evil_base}/repos/o/r/pulls?page=2>; rel=\"next\"");
    let gh_link_srv = LocalMockServer::start(move |_i, _req| {
        (
            200,
            vec![("Link", evil_link.clone())],
            r#"[{"number":1,"title":"P1","state":"open","user":{"login":"a"},"head":{"ref":"f1"},"base":{"ref":"main"}}]"#.to_string(),
        )
    });
    let gh_link_acct = make_acct(
        HostingProviderKind::GitHub,
        "GitHub",
        &gh_link_srv.base_url(),
        "u",
        "ghp_top_secret_never_leak",
    );
    let prs = HostingIntegration::fetch_pull_requests(&gh_link_acct, "o/r").unwrap();
    assert_eq!(prs.len(), 1);
    assert!(evil.requests().is_empty(), "evil Link next target must receive 0 requests");

    // 4. Bitbucket Cloud cross-origin JSON `next` ignored across PRs, comments, and repos
    let evil_bb_next = format!("{evil_base}/2.0/steal?page=2");
    let bb_srv = LocalMockServer::start(move |_i, req| {
        let body = if req.path_and_query.contains("/pullrequests/1/comments") {
            serde_json::json!({
                "values": [{"id": 10, "content": {"raw": "hi"}, "user": {"display_name": "u"}}],
                "next": evil_bb_next,
            })
        } else if req.path_and_query.contains("/pullrequests") {
            serde_json::json!({
                "values": [{"id": 1, "title": "PR1", "state": "OPEN"}],
                "next": evil_bb_next,
            })
        } else if req.path_and_query.starts_with("/repositories?role=member") {
            serde_json::json!({ "values": [] })
        } else {
            serde_json::json!({
                "values": [{"slug": "r1", "full_name": "acme/r1", "is_private": true}],
                "next": evil_bb_next,
            })
        };
        (200, vec![], body.to_string())
    });
    let bb_cloud_acct = make_acct(HostingProviderKind::Bitbucket, "Bitbucket", "", "dev@acme.io", "bb_secret");
    assert_eq!(
        crate::hosting::bitbucket::fetch_pull_requests(&bb_cloud_acct, &bb_srv.base_url(), "bb_secret", "acme/r1")
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        crate::hosting::bitbucket::fetch_pr_comments(&bb_cloud_acct, &bb_srv.base_url(), "bb_secret", "acme/r1", 1)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        crate::hosting::bitbucket::list_user_repositories(
            &bb_cloud_acct,
            &bb_srv.base_url(),
            "https://bitbucket.org",
            "bb_secret"
        )
        .unwrap()
        .len(),
        1
    );
    assert!(evil.requests().is_empty(), "evil Bitbucket JSON next target must receive 0 requests");
}

#[test]
fn test_h13_custom_domain_provider_dispatch_respects_explicit_kind() {
    let gl = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("GET", "/api/v4/projects/team%2Fservice/merge_requests?state=all&per_page=30") => (
            200,
            vec![],
            r#"[{"iid":7,"title":"Custom Domain MR","state":"opened","author":{"username":"dev"},"source_branch":"feat","target_branch":"main"}]"#.into(),
        ),
        _ => (404, vec![], "{}".into()),
    });
    // Neither provider_name nor host_url contains "gitlab", yet kind is explicitly GitLab!
    let custom_gl = make_acct(
        HostingProviderKind::GitLab,
        "Acme Internal Code",
        &gl.base_url(),
        "dev",
        "glpat-custom",
    );
    assert_eq!(custom_gl.effective_kind(), HostingProviderKind::GitLab);
    let mrs = HostingIntegration::fetch_pull_requests(&custom_gl, "team/service").unwrap();
    assert_eq!(mrs.len(), 1);
    assert_eq!(mrs[0].title, "Custom Domain MR");
}

#[test]
fn test_h15_ai_prose_preserves_markdown_conflict_preserves_indent_and_anthropic_4096() {
    let prose_with_code = "Summary of changes:\n\n```rust\n    let x = 42;\n```\n\nImpact: zero regressions.";
    let prose_owned = prose_with_code.to_string();
    let indented_conflict = "```python\n        if ready:\n            return run()\n```";
    let conflict_owned = indented_conflict.to_string();

    let srv = LocalMockServer::start(move |i, _req| {
        let text = if i < 3 {
            &prose_owned
        } else {
            &conflict_owned
        };
        let payload = serde_json::json!({
            "content": [{ "type": "text", "text": text }]
        });
        (200, vec![], payload.to_string())
    });

    let claude = AiSettings {
        provider: AiProviderKind::Anthropic,
        api_key: "ant-key".to_string(),
        anthropic_endpoint: srv.base_url(),
        ..Default::default()
    };
    let diff = FileDiffDocument::compute("lib.rs", "old\n", "new\n", 1);
    let cancel = AtomicBool::new(false);

    // Prose endpoints MUST NOT strip prose around code blocks
    let exp_diff = AiAssistant::explain_diff(&claude, &diff).unwrap();
    assert_eq!(exp_diff, prose_with_code);

    let exp_commit = AiAssistant::explain_commit(&claude, "abcdef12", "feat", "", "lib.rs").unwrap();
    assert_eq!(exp_commit, prose_with_code);

    let custom_out = AiAssistant::run_custom_ai_prompt_with_cancel(&claude, "Review this", &cancel).unwrap();
    assert_eq!(custom_out, prose_with_code);

    // Conflict resolution MUST strip outer fences WITHOUT trimming first-line indentation
    let region = ConflictRegion {
        id: 1,
        ours_label: "HEAD".into(),
        theirs_label: "branch".into(),
        ours_lines: vec!["        if ready:".into()],
        working_tree_ours_lines: vec!["        if ready:".into()],
        base_lines: vec![],
        theirs_lines: vec!["            return run()".into()],
        working_tree_theirs_lines: vec!["            return run()".into()],
        choice: ConflictChoice::Unresolved,
        has_markers: true,
    };
    let resolved = AiAssistant::resolve_conflict_region(&claude, "app.py", &region, None).unwrap();
    assert_eq!(resolved, "        if ready:\n            return run()");

    // Verify raw unfenced indented lines also keep leading indentation
    assert_eq!(
        AiAssistant::unwrap_conflict_code_fence("    first_indented()\n    second_indented()\n"),
        "    first_indented()\n    second_indented()"
    );

    // Verify Anthropic max_tokens is 4096
    let reqs = srv.requests();
    assert_eq!(reqs.len(), 4);
    let sent_json: serde_json::Value = serde_json::from_str(&reqs[0].body).unwrap();
    assert_eq!(sent_json["max_tokens"], 4096);
}

#[test]
fn test_h16_oauth_refresh_rejects_empty_refresh_token_without_sending_pat() {
    let srv = LocalMockServer::start(|_i, _req| (200, vec![], r#"{"access_token":"bad"}"#.into()));
    let mut pat_acct = make_acct(
        HostingProviderKind::GitLab,
        "GitLab",
        &srv.base_url(),
        "alice",
        "glpat-personal-access-token-must-never-be-sent-as-refresh",
    );
    pat_acct.refresh_token.clear();

    let err = HostingIntegration::refresh_oauth_token(&mut pat_acct, "cid", "csec")
        .unwrap_err()
        .to_string();
    assert!(err.contains("refresh_token"), "unexpected error: {err}");
    assert!(srv.requests().is_empty(), "must bail before making any HTTP call");
}

#[test]
fn test_h16_url_encoding_bitbucket_refs_token_and_jira_v3_resolution() {
    // 1. Bitbucket DC: encodes proj/repo/commit, strips refs/heads/ on create_pull_request
    let bbdc = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("POST", "/rest/api/1.0/projects/MY%20PROJ/repos/my%20repo/pull-requests") => (
            201,
            vec![],
            r#"{"id":5,"title":"PR","state":"OPEN","fromRef":{"displayId":"feat/x"},"toRef":{"displayId":"main"}}"#.into(),
        ),
        ("GET", "/rest/api/1.0/projects/MY%20PROJ/repos/my%20repo/pull-requests/5") => (
            200,
            vec![],
            r#"{"id":5,"fromRef":{"latestCommit":"sha/with space"}}"#.into(),
        ),
        ("GET", "/rest/build-status/1.0/commits/sha%2Fwith%20space") => (
            200,
            vec![],
            r#"{"values":[{"name":"ci","state":"SUCCESSFUL","url":"https://ci"}]}"#.into(),
        ),
        _ => (404, vec![], "{}".into()),
    });
    let bbdc_acct = make_acct(HostingProviderKind::Bitbucket, "BB DC", &bbdc.base_url(), "u", "tok");
    HostingIntegration::create_pull_request(
        &bbdc_acct,
        "MY PROJ/my repo",
        "PR",
        "refs/heads/feat/x",
        "refs/heads/main",
        "desc",
    )
    .unwrap();
    let create_body: serde_json::Value = serde_json::from_str(&bbdc.requests()[0].body).unwrap();
    assert_eq!(create_body["fromRef"]["id"], "refs/heads/feat/x");
    assert_eq!(create_body["toRef"]["id"], "refs/heads/main");
    assert_eq!(
        HostingIntegration::fetch_ci_checks(&bbdc_acct, "MY PROJ/my repo", 5).unwrap().len(),
        1
    );

    // 2. Bitbucket Cloud: candidate_workspaces uses passed `token` even when account.token is empty,
    //    and search_provider_repositories escapes both `\` and `"`.
    let bb_cloud = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("GET", "/workspaces?pagelen=25") => {
            let has_tok = req
                .headers
                .iter()
                .any(|(k, v)| k == "authorization" && v.contains("passed_tok_123"));
            if has_tok {
                (200, vec![], r#"{"values":[{"slug":"my-ws"}]}"#.into())
            } else {
                (401, vec![], "{}".into())
            }
        }
        ("GET", p) if p.starts_with("/repositories/my-ws?") => (
            200,
            vec![],
            r#"{"values":[{"slug":"app","full_name":"my-ws/app","is_private":false}]}"#.into(),
        ),
        _ => (404, vec![], "{}".into()),
    });
    let mut empty_tok_acct = make_acct(HostingProviderKind::Bitbucket, "BB Cloud", "", "", "");
    empty_tok_acct.token.clear();
    let found = crate::hosting::bitbucket::search_provider_repositories(
        &empty_tok_acct,
        &bb_cloud.base_url(),
        "https://bitbucket.org",
        "passed_tok_123",
        r#"foo\"bar"#,
    )
    .unwrap();
    assert_eq!(found.len(), 1);
    let search_reqs = bb_cloud.requests();
    let q_req = search_reqs
        .iter()
        .find(|r| r.path_and_query.starts_with("/repositories/my-ws?"))
        .expect("workspace search request");
    let decoded_q = http::percent_decode(&q_req.path_and_query);
    assert!(
        decoded_q.contains(r#"name ~ "foo\\\"bar""#),
        "expected escaped backslash and quote in query, got: {decoded_q}"
    );

    // 3. Jira: quotes project key, skips "Do Not Close" / "Won't Close", encodes issue_key, sends v3 ADF body
    let jira_srv = LocalMockServer::start(|_i, req| match (req.method.as_str(), req.path_and_query.as_str()) {
        ("GET", p) if p.starts_with("/rest/api/3/search/jql?") => (
            200,
            vec![],
            r#"{"issues":[{"key":"END-1","fields":{"summary":"Fix","status":{"name":"Open"},"issuetype":{"name":"Bug"}}}]}"#.into(),
        ),
        ("GET", "/rest/api/3/issue/END-1%3Fbad/transitions") => (
            200,
            vec![],
            r#"{"transitions":[{"id":"10","name":"Do Not Close"},{"id":"11","name":"Won't Close"},{"id":"31","name":"Close Issue"}]}"#.into(),
        ),
        ("POST", "/rest/api/3/issue/END-1%3Fbad/transitions") => (204, vec![], String::new()),
        _ => (404, vec![], "{}".into()),
    });
    let jira_cfg = cg_core::JiraConfig {
        enabled: true,
        base_url: jira_srv.base_url(),
        email_or_username: "dev@acme.com".to_string(),
        api_token: "jira-tok".to_string(),
        project_key: "END".to_string(),
        resolve_transition_name: "CustomMissing".to_string(),
    };
    let issues = crate::fetch_open_jira_issues(&jira_cfg).unwrap();
    assert_eq!(issues.len(), 1);
    crate::resolve_jira_issue(&jira_cfg, "END-1?bad", Some("Pushed fix")).unwrap();

    let j_reqs = jira_srv.requests();
    let decoded_search = http::percent_decode(&j_reqs[0].path_and_query);
    assert!(decoded_search.contains("project = \"END\" AND statusCategory != Done"));
    let post_tr: serde_json::Value = serde_json::from_str(&j_reqs[2].body).unwrap();
    assert_eq!(post_tr["transition"]["id"], "31");
    assert_eq!(post_tr["update"]["comment"][0]["add"]["body"]["type"], "doc");
    assert_eq!(post_tr["update"]["comment"][0]["add"]["body"]["version"], 1);
    assert_eq!(
        post_tr["update"]["comment"][0]["add"]["body"]["content"][0]["content"][0]["text"],
        "Pushed fix"
    );
}

#[test]
fn test_h16_azure_devops_reviewer_votes_and_bearer_auth_fallback() {
    let oauth_jwt = "eyJhbGciOiJSUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiJ1c2VyLTEyMyJ9.signature_padding_1234567890";
    let azdo = LocalMockServer::start(move |_i, req| {
        let auth = req
            .headers
            .iter()
            .find(|(k, _)| k == "authorization")
            .map(|(_, v)| v.as_str())
            .unwrap_or("");
        if !auth.starts_with("Bearer ") {
            return (401, vec![], r#"{"message":"Bearer required"}"#.into());
        }
        match (req.method.as_str(), req.path_and_query.as_str()) {
            ("GET", "/myorg/_apis/connectionData?api-version=7.1-preview.1") => (
                200,
                vec![],
                r#"{"authenticatedUser":{"id":"guid-user-42"}}"#.into(),
            ),
            ("PUT", "/myorg/myproj/_apis/git/repositories/myrepo/pullrequests/9/reviewers/guid-user-42?api-version=7.1") => (
                200,
                vec![],
                r#"{"id":"guid-user-42","vote":10}"#.into(),
            ),
            ("POST", "/myorg/myproj/_apis/git/repositories/myrepo/pullrequests/9/threads?api-version=7.1") => (
                201,
                vec![],
                r#"{"id":1}"#.into(),
            ),
            _ => (404, vec![], "{}".into()),
        }
    });

    // 1. JWT OAuth token uses Bearer primary & casts vote 10 on approve, -10 + comment on request_changes
    let az_jwt_acct = make_acct(
        HostingProviderKind::AzureDevOps,
        "Azure",
        &azdo.base_url(),
        "myorg",
        oauth_jwt,
    );
    HostingIntegration::approve_pull_request(&az_jwt_acct, "myorg/myproj/_git/myrepo", 9).unwrap();
    HostingIntegration::request_changes_pull_request(
        &az_jwt_acct,
        "myorg/myproj/_git/myrepo",
        9,
        "Needs unit test",
    )
    .unwrap();

    // 2. Non-JWT OAuth token falls back from Basic (401) -> Bearer (200) cleanly
    let az_opaque_oauth = make_acct(
        HostingProviderKind::AzureDevOps,
        "Azure",
        &azdo.base_url(),
        "myorg",
        "opaque_oauth_bearer_token",
    );
    HostingIntegration::approve_pull_request(&az_opaque_oauth, "myorg/myproj/_git/myrepo", 9).unwrap();

    let reqs = azdo.requests();
    let bearer_put_votes: Vec<i64> = reqs
        .iter()
        .filter(|r| {
            r.method == "PUT"
                && r.path_and_query.contains("/reviewers/guid-user-42")
                && r.headers
                    .iter()
                    .any(|(k, v)| k == "authorization" && v.starts_with("Bearer "))
        })
        .map(|r| {
            serde_json::from_str::<serde_json::Value>(&r.body).unwrap()["vote"]
                .as_i64()
                .unwrap()
        })
        .collect();
    assert_eq!(bearer_put_votes, vec![10, -10, 10]);
    assert!(
        reqs.iter().any(|r| r
            .headers
            .iter()
            .any(|(k, v)| k == "authorization" && v.starts_with("Basic "))),
        "expected opaque token to try Basic primary before succeeding with Bearer fallback"
    );
}

#[cfg(unix)]
#[test]
fn test_agy_cli_agentic_sandbox_runs_in_repo_workdir_without_anti_tool_prompt() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let repo_dir = tmp.path().join("active_repo");
    std::fs::create_dir_all(&repo_dir).unwrap();
    let canonical_repo = repo_dir.canonicalize().unwrap();

    let pwd_file = tmp.path().join("pwd.txt");
    let argv_file = tmp.path().join("argv.txt");
    let stdin_file = tmp.path().join("stdin.txt");
    let script_path = tmp.path().join("mock_agy_agentic.sh");

    let script = format!(
        "#!/bin/sh\npwd -P > \"{}\"\nprintf '%s\\n' \"$@\" > \"{}\"\ncat > \"{}\"\nprintf '%s\\n' '{{\"event\":\"result\",\"result\":{{\"status\":\"OK\",\"response\":\"Explained cleanly.\"}}}}'\n",
        pwd_file.display(),
        argv_file.display(),
        stdin_file.display()
    );
    std::fs::write(&script_path, script).unwrap();
    std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755)).unwrap();

    let settings = AiSettings {
        provider: AiProviderKind::GeminiAgy,
        agy_binary: script_path.to_string_lossy().to_string(),
        ..Default::default()
    }
    .with_repo_workdir(Some(canonical_repo.clone()));

    let diff = FileDiffDocument::compute("src/lib.rs", "old();\n", "new();\n", 1);
    let out = AiAssistant::explain_diff(&settings, &diff).unwrap();
    assert_eq!(out, "Explained cleanly.");

    let seen_pwd = std::fs::read_to_string(&pwd_file).unwrap();
    assert_eq!(Path::new(seen_pwd.trim()), canonical_repo.as_path());

    let seen_argv: Vec<String> = std::fs::read_to_string(&argv_file)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    assert!(seen_argv.iter().any(|a| a == "--sandbox"));
    assert!(!seen_argv.iter().any(|a| a == "--disable-slash-commands"));

    let seen_stdin = std::fs::read_to_string(&stdin_file).unwrap();
    assert!(!seen_stdin.contains("Do NOT use or call any tools"));
}

#[cfg(unix)]
#[test]
fn test_agy_resolve_all_conflicts_uses_single_invocation_with_json_schema() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let counter_file = tmp.path().join("calls.count");
    let argv_file = tmp.path().join("argv.txt");
    let script_path = tmp.path().join("mock_agy_conflicts.sh");

    let script = format!(
        "#!/bin/sh\ncount=0\nif [ -f \"{0}\" ]; then count=$(cat \"{0}\"); fi\ncount=$((count + 1))\nprintf '%s' \"$count\" > \"{0}\"\nprintf '%s\\n' \"$@\" > \"{1}\"\ncat >/dev/null\nprintf '%s\\n' '{{\"event\":\"result\",\"result\":{{\"status\":\"OK\",\"structured_output\":{{\"resolutions\":[{{\"id\":0,\"resolved_text\":\"r0\"}},{{\"id\":1,\"resolved_text\":\"r1\"}},{{\"id\":2,\"resolved_text\":\"r2\"}}]}}}}}}'\n",
        counter_file.display(),
        argv_file.display()
    );
    std::fs::write(&script_path, script).unwrap();
    std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755)).unwrap();

    let make_conflict = |id: usize| {
        MergeSegment::Conflict(ConflictRegion {
            id,
            ours_label: "HEAD".into(),
            theirs_label: "feature".into(),
            ours_lines: vec![format!("ours_{id}")],
            working_tree_ours_lines: vec![format!("ours_{id}")],
            base_lines: vec![format!("base_{id}")],
            theirs_lines: vec![format!("theirs_{id}")],
            working_tree_theirs_lines: vec![format!("theirs_{id}")],
            choice: ConflictChoice::Unresolved,
            has_markers: true,
        })
    };

    let doc = ThreeWayMergeDocument {
        file_path: "src/merge_target.rs".into(),
        ours_header: "HEAD".into(),
        center_header: "Merged".into(),
        theirs_header: "feature".into(),
        segments: vec![
            MergeSegment::Clean(vec!["fn demo() {".into()]),
            make_conflict(0),
            MergeSegment::Clean(vec!["    // middle".into()]),
            make_conflict(1),
            make_conflict(2),
            MergeSegment::Clean(vec!["}".into()]),
        ],
        trailing_newline: true,
        use_crlf: false,
    };

    let settings = AiSettings {
        provider: AiProviderKind::GeminiAgy,
        agy_binary: script_path.to_string_lossy().to_string(),
        ..Default::default()
    };

    let (resolved_doc, resolved_count) =
        AiAssistant::resolve_all_conflicts_in_document(&settings, &doc, None).unwrap();
    assert_eq!(resolved_count, 3);
    assert_eq!(resolved_doc.unresolved_conflicts(), 0);

    let resolved_texts: Vec<Vec<String>> = resolved_doc
        .segments
        .iter()
        .filter_map(|seg| match seg {
            MergeSegment::Conflict(r) => Some(r.resolved_lines()),
            _ => None,
        })
        .collect();
    assert_eq!(
        resolved_texts,
        vec![vec!["r0".to_string()], vec!["r1".to_string()], vec!["r2".to_string()]]
    );

    let invocations = std::fs::read_to_string(&counter_file).unwrap();
    assert_eq!(invocations.trim(), "1");

    let seen_argv = std::fs::read_to_string(&argv_file).unwrap();
    assert!(seen_argv.lines().any(|l| l == "--json-schema"));
}

#[cfg(unix)]
#[test]
fn test_agy_cli_retries_without_model_when_legacy_model_unrecognized() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let count_file = tmp.path().join("retry.count");
    let script_path = tmp.path().join("mock_agy_legacy_model.sh");

    let script = format!(
        "#!/bin/sh\ncount=0\nif [ -f \"{0}\" ]; then count=$(cat \"{0}\"); fi\ncount=$((count + 1))\nprintf '%s' \"$count\" > \"{0}\"\ncat >/dev/null\nhas_model=0\nfor arg in \"$@\"; do\n  if [ \"$arg\" = \"--model\" ]; then has_model=1; fi\ndone\nif [ \"$has_model\" = \"1\" ]; then\n  printf '%s\\n' '{{\"event\":\"result\",\"result\":{{\"status\":\"ERROR\",\"error\":\"model old-id is not recognized as a known model\"}}}}'\n  exit 0\nfi\nprintf '%s\\n' '{{\"event\":\"result\",\"result\":{{\"status\":\"OK\",\"response\":\"feat: fallback default model ok\"}}}}'\n",
        count_file.display()
    );
    std::fs::write(&script_path, script).unwrap();
    std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755)).unwrap();

    let settings = AiSettings {
        provider: AiProviderKind::GeminiAgy,
        model: "old-id".to_string(),
        agy_binary: script_path.to_string_lossy().to_string(),
        ..Default::default()
    };
    let diff = FileDiffDocument::compute("a.rs", "1\n", "2\n", 1);
    let msg = AiAssistant::compose_commit_message(&settings, &[], Some(&diff)).unwrap();
    assert_eq!(msg, "feat: fallback default model ok");
    assert_eq!(std::fs::read_to_string(&count_file).unwrap().trim(), "2");

    // Also verify Gemini 4 Hydrogen priority when no Flash model is present
    let g4_models = AiAssistant::parse_agy_models_output(
        "gemini-4-neon-high\tGemini 4 Neon (High)\ngemini-4-carbon-low\tGemini 4 Carbon (Low)\ngemini-4-hydrogen-low\tGemini 4 Hydrogen (Low)\n",
    );
    assert_eq!(
        AiAssistant::pick_default_agy_flash_model(&g4_models).as_deref(),
        Some("gemini-4-hydrogen-low")
    );
}

#[test]
fn test_gemini_api_provider_generate_content_and_missing_key() {
    let missing = AiSettings {
        provider: AiProviderKind::GeminiApi,
        api_key: "   ".to_string(),
        ..Default::default()
    };
    assert!(matches!(
        AiAssistant::test_connection(&missing),
        Err(AiError::MissingApiKey {
            provider: AiProviderKind::GeminiApi
        })
    ));

    let srv = LocalMockServer::start(|_i, _req| {
        let body = serde_json::json!({
            "candidates": [{
                "content": {
                    "parts": [
                        { "thought": true, "text": "internal reasoning" },
                        { "text": "```text\nfeat: gemini api commit\n```" }
                    ]
                }
            }]
        });
        (200, vec![], body.to_string())
    });

    let cfg = AiSettings {
        provider: AiProviderKind::GeminiApi,
        model: "gemini-2.5-flash".to_string(),
        api_key: "AIzaSyMockGeminiKey123".to_string(),
        gemini_endpoint: format!("{}/v1beta", srv.base_url()),
        ..Default::default()
    };
    let diff = FileDiffDocument::compute("main.rs", "old\n", "new\n", 1);
    let out = AiAssistant::compose_commit_message(&cfg, &[], Some(&diff)).unwrap();
    assert_eq!(out, "feat: gemini api commit");

    let reqs = srv.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].method, "POST");
    assert_eq!(
        reqs[0].path_and_query,
        "/v1beta/models/gemini-2.5-flash:generateContent"
    );
    assert!(reqs[0]
        .headers
        .iter()
        .any(|(k, v)| k == "x-goog-api-key" && v == "AIzaSyMockGeminiKey123"));
    let sent: serde_json::Value = serde_json::from_str(&reqs[0].body).unwrap();
    assert!(sent["system_instruction"]["parts"][0]["text"].is_string());
    assert_eq!(sent["contents"][0]["role"], "user");
    assert!(sent["contents"][0]["parts"][0]["text"]
        .as_str()
        .unwrap_or("")
        .contains("main.rs"));
}



