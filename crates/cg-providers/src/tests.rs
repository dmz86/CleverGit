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
