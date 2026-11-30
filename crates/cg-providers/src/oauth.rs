use std::collections::HashMap;
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use anyhow::Result;
use cg_core::{HostingAccount, HostingProviderKind};

use crate::hosting::verify_account_connection;
use crate::http::{
    HttpStatusError, base64_encode, base64url_encode_no_pad, map_ureq_error, now_unix_secs,
    percent_decode, percent_encode, sha256_bytes, shared_http_agent,
};
use crate::url_parse::open_url_in_browser;
use crate::{HostingVerifyResult, OAuthTokenBundle};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OAuthCallbackAction {
    Favicon,
    IgnoreNonCallbackPath,
    RejectCsrf(String),
    ProviderError(String),
    AuthCode(String),
}

pub(crate) fn try_generate_pkce_pair() -> Result<(String, String)> {
    let mut raw = [0u8; 32];
    getrandom::getrandom(&mut raw)
        .map_err(|e| anyhow::anyhow!("OS CSPRNG failure generating PKCE verifier: {e}"))?;
    let code_verifier = base64url_encode_no_pad(&raw);
    let challenge_hash = sha256_bytes(code_verifier.as_bytes());
    let code_challenge = base64url_encode_no_pad(&challenge_hash);
    Ok((code_verifier, code_challenge))
}

pub(crate) fn generate_pkce_pair() -> (String, String) {
    try_generate_pkce_pair().expect("OS CSPRNG unavailable for PKCE generation")
}

pub(crate) fn generate_oauth_state() -> Result<String> {
    let mut raw = [0u8; 32];
    getrandom::getrandom(&mut raw)
        .map_err(|e| anyhow::anyhow!("OS CSPRNG failure generating OAuth state: {e}"))?;
    Ok(base64url_encode_no_pad(&raw))
}

pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub(crate) fn extract_query_param(path_and_query: &str, key: &str) -> Option<String> {
    let without_fragment = path_and_query.split('#').next().unwrap_or(path_and_query);
    let query = without_fragment.split_once('?')?.1;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && percent_decode(k) == key
        {
            let decoded = percent_decode(v);
            if !decoded.is_empty() {
                return Some(decoded);
            }
        }
    }
    None
}

pub(crate) fn parse_oauth_callback_request(
    first_line: &str,
    expected_state: &str,
) -> OAuthCallbackAction {
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path_and_query = parts.next().unwrap_or("");
    let req_path = path_and_query.split(['?', '#']).next().unwrap_or("");

    if method != "GET" {
        return OAuthCallbackAction::IgnoreNonCallbackPath;
    }
    if req_path == "/favicon.ico" {
        return OAuthCallbackAction::Favicon;
    }
    if req_path != "/clevergit/oauth" {
        return OAuthCallbackAction::IgnoreNonCallbackPath;
    }

    let got_state = extract_query_param(path_and_query, "state");
    let state_ok = got_state
        .as_deref()
        .is_some_and(|s| constant_time_eq(s.as_bytes(), expected_state.as_bytes()));
    if !state_ok {
        return OAuthCallbackAction::RejectCsrf(
            "Invalid or missing OAuth state parameter (CSRF check failed)".to_string(),
        );
    }

    if let Some(err_desc) = extract_query_param(path_and_query, "error_description")
        .or_else(|| extract_query_param(path_and_query, "error"))
    {
        return OAuthCallbackAction::ProviderError(err_desc);
    }

    if let Some(code) = extract_query_param(path_and_query, "code") {
        return OAuthCallbackAction::AuthCode(code);
    }

    OAuthCallbackAction::ProviderError("Missing authorization code in OAuth callback".to_string())
}

#[cfg(test)]
pub(crate) fn accept_oauth_callback(
    listener: &TcpListener,
    provider_label: &str,
    expected_state: &str,
    redirect_uri: &str,
    timeout: Duration,
) -> Result<String> {
    accept_oauth_callback_with_cancel(
        listener,
        provider_label,
        expected_state,
        redirect_uri,
        timeout,
        None,
    )
}

pub(crate) fn accept_oauth_callback_with_cancel(
    listener: &TcpListener,
    provider_label: &str,
    expected_state: &str,
    redirect_uri: &str,
    timeout: Duration,
    cancel: Option<&AtomicBool>,
) -> Result<String> {
    use std::io::{Read, Write};
    use std::time::Instant;

    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            anyhow::bail!("OAuth authorization cancelled");
        }
        match listener.accept() {
            Ok((mut stream, _addr)) => {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    continue;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");

                match parse_oauth_callback_request(first_line, expected_state) {
                    OAuthCallbackAction::Favicon => {
                        let png_bytes = include_bytes!("../../../assets/clevergit-logo-180.png");
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            png_bytes.len()
                        );
                        let _ = stream.write_all(header.as_bytes());
                        let _ = stream.write_all(png_bytes);
                        let _ = stream.flush();
                    }
                    OAuthCallbackAction::IgnoreNonCallbackPath => {
                        let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nNot Found";
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.flush();
                    }
                    OAuthCallbackAction::RejectCsrf(msg) => {
                        let html = build_oauth_callback_html(provider_label, false, &msg);
                        let resp = format!(
                            "HTTP/1.1 400 Bad Request\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            html.len(),
                            html
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.flush();
                    }
                    OAuthCallbackAction::ProviderError(err_desc) => {
                        let html = build_oauth_callback_html(provider_label, false, &err_desc);
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            html.len(),
                            html
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.flush();
                        anyhow::bail!("OAuth authorization cancelled or declined: {err_desc}");
                    }
                    OAuthCallbackAction::AuthCode(code) => {
                        let html = build_oauth_callback_html(provider_label, true, "");
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            html.len(),
                            html
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.flush();
                        return Ok(code);
                    }
                }
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    anyhow::bail!(
        "OAuth timeout ({}s): no confirmation received from browser on {redirect_uri}",
        timeout.as_secs()
    )
}

const DEFAULT_OAUTH_BROKER_URL: &str =
    "https://clevergit-oauth-broker-365499664954.us-central1.run.app";

fn oauth_broker_base_url() -> String {
    if let Ok(v) = std::env::var("CLEVERGIT_OAUTH_BROKER_URL")
        && !v.trim().is_empty()
    {
        return v.trim().trim_end_matches('/').to_string();
    }
    option_env!("CLEVERGIT_OAUTH_BROKER_URL")
        .unwrap_or(DEFAULT_OAUTH_BROKER_URL)
        .trim_end_matches('/')
        .to_string()
}

fn broker_provider_slug(kind: HostingProviderKind) -> Option<&'static str> {
    match kind {
        HostingProviderKind::Bitbucket => Some("bitbucket"),
        HostingProviderKind::GitHub => Some("github"),
        HostingProviderKind::GitLab => Some("gitlab"),
        HostingProviderKind::Codeberg => Some("codeberg"),
        HostingProviderKind::GiteaForgejo => Some("gitea"),
        HostingProviderKind::SelfHostedGit | HostingProviderKind::AzureDevOps => None,
    }
}

fn is_canonical_cloud_host(kind: HostingProviderKind, base: &str) -> bool {
    let host = cg_core::extract_url_host(base);
    match kind {
        HostingProviderKind::Bitbucket => host == "bitbucket.org",
        HostingProviderKind::GitHub => host == "github.com",
        HostingProviderKind::GitLab => host == "gitlab.com",
        HostingProviderKind::Codeberg => host == "codeberg.org",
        HostingProviderKind::GiteaForgejo => host == "gitea.com",
        HostingProviderKind::SelfHostedGit | HostingProviderKind::AzureDevOps => false,
    }
}

fn should_use_oauth_broker(
    kind: HostingProviderKind,
    base: &str,
    custom_client_id: &str,
    client_secret: &str,
) -> bool {
    client_secret.is_empty()
        && custom_client_id.trim().is_empty()
        && broker_provider_slug(kind).is_some()
        && base.starts_with("https://")
        && is_canonical_cloud_host(kind, base)
}

pub(crate) fn resolve_oauth_client_credentials(
    kind: HostingProviderKind,
    custom_client_id: &str,
    custom_client_secret: &str,
) -> Result<(String, String)> {
    let cid_trimmed = custom_client_id.trim();
    let csec_trimmed = custom_client_secret.trim();
    let using_custom_full = !cid_trimmed.is_empty() && !csec_trimmed.is_empty();

    match kind {
        HostingProviderKind::Bitbucket => {
            if using_custom_full {
                Ok((cid_trimmed.to_string(), csec_trimmed.to_string()))
            } else {
                Ok((
                    option_env!("CLEVERGIT_BITBUCKET_CLIENT_ID")
                        .unwrap_or("1q6SPueptZMtcSbsvFsqwXvYiOTYQ7lo")
                        .to_string(),
                    option_env!("CLEVERGIT_BITBUCKET_CLIENT_SECRET")
                        .unwrap_or("")
                        .to_string(),
                ))
            }
        }
        HostingProviderKind::GitHub => {
            if using_custom_full {
                Ok((cid_trimmed.to_string(), csec_trimmed.to_string()))
            } else {
                Ok((
                    option_env!("CLEVERGIT_GITHUB_CLIENT_ID")
                        .unwrap_or("Ov23li4JklNJl0HmlZv2")
                        .to_string(),
                    option_env!("CLEVERGIT_GITHUB_CLIENT_SECRET")
                        .unwrap_or("")
                        .to_string(),
                ))
            }
        }
        HostingProviderKind::GitLab => {
            if using_custom_full {
                Ok((cid_trimmed.to_string(), csec_trimmed.to_string()))
            } else {
                Ok((
                    option_env!("CLEVERGIT_GITLAB_CLIENT_ID")
                        .unwrap_or("358e2bd39103733381eb8908f2b88019740c05245e07622f8416f0d1f11b5008")
                        .to_string(),
                    option_env!("CLEVERGIT_GITLAB_CLIENT_SECRET")
                        .unwrap_or("")
                        .to_string(),
                ))
            }
        }
        HostingProviderKind::Codeberg => {
            if !cid_trimmed.is_empty() {
                Ok((cid_trimmed.to_string(), csec_trimmed.to_string()))
            } else {
                Ok((
                    option_env!("CLEVERGIT_CODEBERG_CLIENT_ID")
                        .unwrap_or("c3f5ec06-2b34-4d78-baf0-a9b35b2f403d")
                        .to_string(),
                    option_env!("CLEVERGIT_CODEBERG_CLIENT_SECRET")
                        .unwrap_or("")
                        .to_string(),
                ))
            }
        }
        HostingProviderKind::GiteaForgejo => {
            if !cid_trimmed.is_empty() {
                Ok((cid_trimmed.to_string(), csec_trimmed.to_string()))
            } else {
                Ok((
                    option_env!("CLEVERGIT_GITEA_CLIENT_ID")
                        .unwrap_or("0c468596-f41c-4791-b3f4-a39ac957f4bb")
                        .to_string(),
                    option_env!("CLEVERGIT_GITEA_CLIENT_SECRET")
                        .unwrap_or("")
                        .to_string(),
                ))
            }
        }
        HostingProviderKind::SelfHostedGit | HostingProviderKind::AzureDevOps => {
            if !cid_trimmed.is_empty() {
                Ok((cid_trimmed.to_string(), csec_trimmed.to_string()))
            } else {
                anyhow::bail!(
                    "OAuth2 / SSO flow is not available for generic self-hosted Git without custom Client ID: use Token Creation Page."
                )
            }
        }
    }
}

fn post_oauth_broker_json(
    endpoint: &str,
    payload: &serde_json::Value,
    secret_to_redact: &str,
) -> Result<serde_json::Value> {
    let url = format!("{}{endpoint}", oauth_broker_base_url());
    let resp = shared_http_agent()
        .post(&url)
        .set("Accept", "application/json")
        .set("Content-Type", "application/json")
        .timeout(Duration::from_secs(12))
        .send_json(payload.clone())
        .map_err(|e| map_ureq_error("CleverGit OAuth Broker", e, secret_to_redact))?;
    if !(200..300).contains(&resp.status()) {
        return Err(map_ureq_error(
            "CleverGit OAuth Broker",
            ureq::Error::Status(resp.status(), resp),
            secret_to_redact,
        ));
    }
    Ok(resp.into_json()?)
}

fn post_oauth_form(
    _provider: &str,
    url: &str,
    basic_auth: Option<&str>,
    form_body: &str,
    secret_to_redact: &str,
) -> std::result::Result<ureq::Response, Box<ureq::Error>> {
    let mut req = shared_http_agent()
        .post(url)
        .set("Accept", "application/json")
        .set("Content-Type", "application/x-www-form-urlencoded")
        .timeout(Duration::from_secs(10));
    if let Some(basic) = basic_auth {
        req = req.set("Authorization", &format!("Basic {basic}"));
    }
    let _ = secret_to_redact;
    let resp = req.send_string(form_body).map_err(Box::new)?;
    if !(200..300).contains(&resp.status()) {
        return Err(Box::new(ureq::Error::Status(resp.status(), resp)));
    }
    Ok(resp)
}

fn parse_oauth_token_json(
    kind: HostingProviderKind,
    json: &serde_json::Value,
) -> Result<OAuthTokenBundle> {
    let access_token = json
        .get("access_token")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| anyhow::anyhow!("{} OAuth response missing access_token", kind.label()))?;

    let refresh_token = json
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let expires_at = json
        .get("expires_in")
        .and_then(|v| v.as_i64())
        .filter(|&secs| secs > 0)
        .map(|secs| now_unix_secs() + secs);

    let scopes = json
        .get("scope")
        .or_else(|| json.get("scopes"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    Ok(OAuthTokenBundle {
        access_token,
        refresh_token,
        expires_at,
        scopes,
    })
}

pub(crate) fn run_oauth_browser_flow_with_tokens(
    kind: HostingProviderKind,
    host_url: &str,
    custom_client_id: &str,
    custom_client_secret: &str,
) -> Result<(OAuthTokenBundle, HostingVerifyResult)> {
    run_oauth_browser_flow_with_tokens_cancel(
        kind,
        host_url,
        custom_client_id,
        custom_client_secret,
        None,
    )
}

pub(crate) fn run_oauth_browser_flow_with_tokens_cancel(
    kind: HostingProviderKind,
    host_url: &str,
    custom_client_id: &str,
    custom_client_secret: &str,
    cancel: Option<&AtomicBool>,
) -> Result<(OAuthTokenBundle, HostingVerifyResult)> {
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        anyhow::bail!("OAuth authorization cancelled");
    }
    let mut listener_and_port = None;
    for port in 60013..=60045u16 {
        if let Ok(l) = TcpListener::bind(("127.0.0.1", port)) {
            listener_and_port = Some((l, port));
            break;
        }
    }
    let (listener, port) = listener_and_port.ok_or_else(|| {
        anyhow::anyhow!("Unable to start local OAuth callback server on 127.0.0.1:60013..60045")
    })?;
    let _ = listener.set_nonblocking(true);

    if !kind.supports_oauth_sso() {
        anyhow::bail!(
            "Automatic OAuth2 / SSO flow is not available for {}: use 'Open Token Creation Page'.",
            kind.label()
        );
    }

    let (client_id, client_secret) =
        resolve_oauth_client_credentials(kind, custom_client_id, custom_client_secret)?;

    let redirect_uri = format!("http://127.0.0.1:{port}/clevergit/oauth");
    let encoded_redirect_uri = percent_encode(&redirect_uri);
    let (pkce_verifier, pkce_challenge) = try_generate_pkce_pair()?;
    let expected_state = generate_oauth_state()?;
    let encoded_state = percent_encode(&expected_state);

    let base = host_url.trim().trim_end_matches('/');
    let base = if base.is_empty() {
        kind.default_host_url()
    } else {
        base
    };

    let encoded_cid = percent_encode(&client_id);
    let authorize_url = match kind {
        HostingProviderKind::Bitbucket => {
            if cg_core::is_bitbucket_cloud_url(base) || base == kind.default_host_url() {
                format!(
                    "https://bitbucket.org/site/oauth2/authorize?client_id={encoded_cid}&response_type=code&state={encoded_state}"
                )
            } else {
                format!(
                    "{base}/site/oauth2/authorize?client_id={encoded_cid}&response_type=code&state={encoded_state}"
                )
            }
        }
        HostingProviderKind::GitHub => {
            format!(
                "{base}/login/oauth/authorize?scope=repo,user,workflow,gist,read:org&client_id={encoded_cid}&redirect_uri={encoded_redirect_uri}&state={encoded_state}"
            )
        }
        HostingProviderKind::GitLab => {
            format!(
                "{base}/oauth/authorize?client_id={encoded_cid}&redirect_uri={encoded_redirect_uri}&response_type=code&state={encoded_state}&code_challenge={pkce_challenge}&code_challenge_method=S256&scope=api+read_user+read_repository+write_repository"
            )
        }
        HostingProviderKind::Codeberg | HostingProviderKind::GiteaForgejo => {
            format!(
                "{base}/login/oauth/authorize?client_id={encoded_cid}&redirect_uri={encoded_redirect_uri}&response_type=code&state={encoded_state}&code_challenge={pkce_challenge}&code_challenge_method=S256"
            )
        }
        HostingProviderKind::SelfHostedGit | HostingProviderKind::AzureDevOps => unreachable!(),
    };

    open_url_in_browser(&authorize_url)?;

    let code = accept_oauth_callback_with_cancel(
        &listener,
        kind.label(),
        &expected_state,
        &redirect_uri,
        Duration::from_secs(120),
        cancel,
    )?;
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        anyhow::bail!("OAuth authorization cancelled");
    }

    let encoded_code = percent_encode(&code);
    let encoded_csec = percent_encode(&client_secret);
    let encoded_verifier = percent_encode(&pkce_verifier);

    let bundle = if should_use_oauth_broker(kind, base, custom_client_id, &client_secret)
        && let Some(slug) = broker_provider_slug(kind)
    {
        let payload = serde_json::json!({
            "provider": slug,
            "code": code,
            "redirect_uri": redirect_uri,
            "code_verifier": pkce_verifier,
            "host_url": base,
        });
        let json = post_oauth_broker_json("/oauth/exchange", &payload, &code)?;
        parse_oauth_token_json(kind, &json)?
    } else {
        match kind {
        HostingProviderKind::Bitbucket => {
            let basic = base64_encode(format!("{client_id}:{client_secret}").as_bytes());
            let body_primary = format!("grant_type=authorization_code&code={encoded_code}");
            let token_url = if cg_core::is_bitbucket_cloud_url(base) || base == kind.default_host_url() {
                "https://bitbucket.org/site/oauth2/access_token".to_string()
            } else {
                format!("{base}/site/oauth2/access_token")
            };
            let resp = match post_oauth_form(
                "Bitbucket OAuth",
                &token_url,
                Some(&basic),
                &body_primary,
                &client_secret,
            ) {
                Ok(r) => r,
                Err(_) => {
                    let body_fallback = format!(
                        "grant_type=authorization_code&code={encoded_code}&redirect_uri={encoded_redirect_uri}"
                    );
                    post_oauth_form(
                        "Bitbucket OAuth",
                        &token_url,
                        Some(&basic),
                        &body_fallback,
                        &client_secret,
                    )
                    .map_err(|e| map_ureq_error("Bitbucket OAuth", *e, &client_secret))?
                }
            };
            let json: serde_json::Value = resp.into_json()?;
            parse_oauth_token_json(kind, &json)?
        }
        HostingProviderKind::GitHub => {
            let body = format!(
                "client_id={encoded_cid}&client_secret={encoded_csec}&code={encoded_code}&redirect_uri={encoded_redirect_uri}"
            );
            let token_url = format!("{base}/login/oauth/access_token");
            let resp = post_oauth_form("GitHub OAuth", &token_url, None, &body, &client_secret)
                .map_err(|e| map_ureq_error("GitHub OAuth", *e, &client_secret))?;
            let json: serde_json::Value = resp.into_json()?;
            parse_oauth_token_json(kind, &json)?
        }
        HostingProviderKind::GitLab => {
            let body = format!(
                "client_id={encoded_cid}&client_secret={encoded_csec}&code={encoded_code}&grant_type=authorization_code&redirect_uri={encoded_redirect_uri}&code_verifier={encoded_verifier}"
            );
            let token_url = format!("{base}/oauth/token");
            let resp = post_oauth_form("GitLab OAuth", &token_url, None, &body, &client_secret)
                .map_err(|e| map_ureq_error("GitLab OAuth", *e, &client_secret))?;
            let json: serde_json::Value = resp.into_json()?;
            parse_oauth_token_json(kind, &json)?
        }
        HostingProviderKind::Codeberg | HostingProviderKind::GiteaForgejo => {
            let token_url = format!("{base}/login/oauth/access_token");
            let body_with_secret = if client_secret.is_empty() {
                format!(
                    "client_id={encoded_cid}&code={encoded_code}&grant_type=authorization_code&redirect_uri={encoded_redirect_uri}&code_verifier={encoded_verifier}"
                )
            } else {
                format!(
                    "client_id={encoded_cid}&client_secret={encoded_csec}&code={encoded_code}&grant_type=authorization_code&redirect_uri={encoded_redirect_uri}&code_verifier={encoded_verifier}"
                )
            };
            let body_public_pkce = format!(
                "client_id={encoded_cid}&code={encoded_code}&grant_type=authorization_code&redirect_uri={encoded_redirect_uri}&code_verifier={encoded_verifier}"
            );
            let resp = match post_oauth_form(
                kind.label(),
                &token_url,
                None,
                &body_with_secret,
                &client_secret,
            ) {
                Ok(r) => r,
                Err(_) => post_oauth_form(
                    kind.label(),
                    &token_url,
                    None,
                    &body_public_pkce,
                    &client_secret,
                )
                .map_err(|e| map_ureq_error(kind.label(), *e, &client_secret))?,
            };
            let json: serde_json::Value = resp.into_json()?;
            parse_oauth_token_json(kind, &json)?
        }
        HostingProviderKind::SelfHostedGit | HostingProviderKind::AzureDevOps => unreachable!(),
        }
    };

    let temp_account = HostingAccount {
        account_id: String::new(),
        kind,
        provider_name: kind.label().to_string(),
        host_url: base.to_string(),
        username: String::new(),
        token: bundle.access_token.clone(),
        refresh_token: bundle.refresh_token.clone().unwrap_or_default(),
        expires_at: bundle.expires_at,
        verified: false,
        last_status: String::new(),
        use_for_git_https: true,
    };
    let verify_res = match verify_account_connection(&temp_account) {
        Ok(mut r) => {
            if !bundle.scopes.is_empty() {
                r.scopes_or_info = bundle.scopes.clone();
            }
            r
        }
        Err(verify_err) => {
            if is_unauthorized_error(&verify_err) {
                return Err(verify_err);
            }
            HostingVerifyResult {
                verified: false,
                username: String::new(),
                display_name: format!("{} OAuth2", kind.label()),
                scopes_or_info: bundle.scopes.clone(),
                summary_message: format!(
                    "OAuth2 token received for {}, but API verification failed: {verify_err}",
                    kind.label()
                ),
            }
        }
    };
    Ok((bundle, verify_res))
}

pub(crate) fn run_oauth_browser_flow(
    kind: HostingProviderKind,
    host_url: &str,
    custom_client_id: &str,
    custom_client_secret: &str,
) -> Result<(String, HostingVerifyResult)> {
    let (bundle, verify) =
        run_oauth_browser_flow_with_tokens(kind, host_url, custom_client_id, custom_client_secret)?;
    Ok((bundle.access_token, verify))
}

struct RotatedTokenSnapshot {
    consumed_refresh_token: String,
    access_token: String,
    new_refresh_token: String,
    expires_at: Option<i64>,
}

static REFRESH_LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
static ROTATED_TOKENS: OnceLock<Mutex<HashMap<String, RotatedTokenSnapshot>>> = OnceLock::new();

fn account_refresh_lock_key(account: &HostingAccount) -> String {
    if !account.account_id.trim().is_empty() {
        format!("id:{}", account.account_id.trim())
    } else {
        format!(
            "{:?}:{}:{}",
            account.effective_kind(),
            account.host_url.trim().to_ascii_lowercase(),
            account.username.trim().to_ascii_lowercase()
        )
    }
}

fn acquire_account_refresh_mutex(key: &str) -> Arc<Mutex<()>> {
    let map = REFRESH_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    Arc::clone(
        guard
            .entry(key.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(()))),
    )
}

pub(crate) fn refresh_oauth_token(
    account: &mut HostingAccount,
    client_id: &str,
    client_secret: &str,
) -> Result<String> {
    if account.refresh_token.trim().is_empty() {
        anyhow::bail!(
            "No OAuth2 refresh_token available for {}",
            account.provider_name
        );
    }

    let lock_key = account_refresh_lock_key(account);
    let acct_mutex = acquire_account_refresh_mutex(&lock_key);
    let _acct_guard = acct_mutex.lock().unwrap_or_else(|e| e.into_inner());

    let refresh_tok = account.refresh_token.trim().to_string();
    if refresh_tok.is_empty() {
        anyhow::bail!(
            "No OAuth2 refresh_token available for {}",
            account.provider_name
        );
    }

    // Deduplicate concurrent refresh attempts holding the same single-use rotating refresh_token
    if let Some(cache) = ROTATED_TOKENS.get()
        && let Ok(guard) = cache.lock()
        && let Some(snap) = guard.get(&lock_key)
        && snap.consumed_refresh_token == refresh_tok
        && snap.expires_at.is_none_or(|exp| now_unix_secs() < exp - 30)
    {
        account.token = snap.access_token.clone();
        account.refresh_token = snap.new_refresh_token.clone();
        if snap.expires_at.is_some() {
            account.expires_at = snap.expires_at;
        }
        return Ok(snap.access_token.clone());
    }

    let kind = account.effective_kind();
    let (cid, csec) = resolve_oauth_client_credentials(kind, client_id, client_secret)?;

    let base = account.host_url.trim().trim_end_matches('/');
    let base = if base.is_empty() {
        kind.default_host_url()
    } else {
        base
    };

    let bundle = if should_use_oauth_broker(kind, base, client_id, &csec)
        && let Some(slug) = broker_provider_slug(kind)
    {
        let payload = serde_json::json!({
            "provider": slug,
            "refresh_token": refresh_tok,
            "host_url": base,
        });
        let json = post_oauth_broker_json("/oauth/refresh", &payload, &refresh_tok)?;
        parse_oauth_token_json(kind, &json)?
    } else {
        let enc_refresh = percent_encode(&refresh_tok);
        let enc_cid = percent_encode(&cid);
        let enc_csec = percent_encode(&csec);

        let (token_url, basic_auth, body) = match kind {
            HostingProviderKind::Bitbucket => {
                let url =
                    if cg_core::is_bitbucket_cloud_url(base) || base == kind.default_host_url() {
                        "https://bitbucket.org/site/oauth2/access_token".to_string()
                    } else {
                        format!("{base}/site/oauth2/access_token")
                    };
                let basic = base64_encode(format!("{cid}:{csec}").as_bytes());
                (
                    url,
                    Some(basic),
                    format!("grant_type=refresh_token&refresh_token={enc_refresh}"),
                )
            }
            HostingProviderKind::GitLab => {
                let url = format!("{base}/oauth/token");
                (
                    url,
                    None,
                    format!(
                        "client_id={enc_cid}&client_secret={enc_csec}&grant_type=refresh_token&refresh_token={enc_refresh}"
                    ),
                )
            }
            HostingProviderKind::GitHub
            | HostingProviderKind::Codeberg
            | HostingProviderKind::GiteaForgejo
            | HostingProviderKind::SelfHostedGit
            | HostingProviderKind::AzureDevOps => {
                let url = format!("{base}/login/oauth/access_token");
                let form = if csec.is_empty() {
                    format!(
                        "client_id={enc_cid}&grant_type=refresh_token&refresh_token={enc_refresh}"
                    )
                } else {
                    format!(
                        "client_id={enc_cid}&client_secret={enc_csec}&grant_type=refresh_token&refresh_token={enc_refresh}"
                    )
                };
                (url, None, form)
            }
        };

        let resp = post_oauth_form(
            kind.label(),
            &token_url,
            basic_auth.as_deref(),
            &body,
            &refresh_tok,
        )
        .map_err(|e| map_ureq_error(kind.label(), *e, &refresh_tok))?;

        let json: serde_json::Value = resp.into_json()?;
        parse_oauth_token_json(kind, &json)?
    };
    account.token = bundle.access_token.clone();
    if let Some(new_ref) = bundle.refresh_token {
        account.refresh_token = new_ref;
    }
    if bundle.expires_at.is_some() {
        account.expires_at = bundle.expires_at;
    }
    let cache = ROTATED_TOKENS.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = cache.lock() {
        guard.insert(
            lock_key,
            RotatedTokenSnapshot {
                consumed_refresh_token: refresh_tok,
                access_token: account.token.clone(),
                new_refresh_token: account.refresh_token.clone(),
                expires_at: account.expires_at,
            },
        );
    }
    Ok(bundle.access_token)
}

pub(crate) fn check_or_refresh_token(account: &mut HostingAccount) -> Result<bool> {
    if account.refresh_token.trim().is_empty() {
        return Ok(false);
    }
    let Some(exp) = account.expires_at else {
        return Ok(false);
    };
    if now_unix_secs() >= exp - 60 {
        refresh_oauth_token(account, "", "")?;
        Ok(true)
    } else {
        Ok(false)
    }
}

pub(crate) fn is_unauthorized_error(err: &anyhow::Error) -> bool {
    if let Some(http_err) = err.downcast_ref::<HttpStatusError>() {
        return http_err.status == 401;
    }
    let msg = err.to_string();
    msg.contains("401 Unauthorized") || msg.contains("HTTP 401")
}

pub(crate) fn is_git_auth_error(err_msg: &str) -> bool {
    let lower = err_msg.to_ascii_lowercase();
    lower.contains("authentication failed")
        || lower.contains("access denied")
        || lower.contains("invalid username or password")
        || lower.contains("invalid username or token")
        || lower.contains("token expired")
        || lower.contains("could not read username")
        || lower.contains("http 401")
        || lower.contains("returned error: 401")
        || lower.contains("401 unauthorized")
}

/// Verify a hosting account's API credentials, proactively refreshing an expiring OAuth2 token
/// and retrying once with `refresh_oauth_token` when a `401 Unauthorized` response is returned
/// while a `refresh_token` is available.
pub(crate) fn verify_or_refresh_account(
    account: &mut HostingAccount,
) -> Result<(HostingVerifyResult, bool)> {
    let mut refreshed = check_or_refresh_token(account).unwrap_or(false);
    match verify_account_connection(account) {
        Ok(res) => Ok((res, refreshed)),
        Err(err) => {
            if !refreshed
                && is_unauthorized_error(&err)
                && !account.refresh_token.trim().is_empty()
                && refresh_oauth_token(account, "", "").is_ok()
            {
                refreshed = true;
                let res = verify_account_connection(account)?;
                return Ok((res, refreshed));
            }
            Err(err)
        }
    }
}

fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn escape_js_string(input: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '"' => out.push_str("\\u0022"),
            '\'' => out.push_str("\\u0027"),
            '<' => out.push_str("\\u003C"),
            '>' => out.push_str("\\u003E"),
            '&' => out.push_str("\\u0026"),
            '/' => out.push_str("\\u002F"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04X}", c as u32);
            }
            _ => out.push(ch),
        }
    }
    out
}

/// Build a modern, glassmorphic, multilingual (`EN` / `IT` / `ES` / `FR` / `DE` / `JA`) OAuth2 callback HTML page
/// with the embedded **CleverGit Studio Logo**.
pub(crate) fn build_oauth_callback_html(
    provider_label: &str,
    success: bool,
    detail: &str,
) -> String {
    let logo_b64 = base64_encode(include_bytes!("../../../assets/clevergit-logo-180.png"));
    let logo_data_uri = format!("data:image/png;base64,{logo_b64}");
    let accent = if success { "#10B981" } else { "#F43F5E" };
    let accent_glow = if success {
        "rgba(16, 185, 129, 0.24)"
    } else {
        "rgba(244, 63, 94, 0.24)"
    };
    let badge_icon = if success { "✓" } else { "✕" };
    let mode_str = if success { "success" } else { "error" };
    let safe_detail = escape_html(detail);
    let safe_provider_html = escape_html(provider_label);
    let safe_provider_js = escape_js_string(provider_label);

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>CleverGit — OAuth 2.0 / SSO</title>
  <link rel="icon" type="image/png" href="{logo_data_uri}">
  <style>
    :root {{
      --accent: {accent};
      --accent-glow: {accent_glow};
    }}
    * {{ box-sizing: border-box; margin: 0; padding: 0; }}
    body {{
      min-height: 100vh;
      display: flex;
      align-items: center;
      justify-content: center;
      font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Inter, Roboto, "Hiragino Kaku Gothic ProN", "Noto Sans JP", "Yu Gothic", Meiryo, Helvetica, Arial, sans-serif;
      background-color: #070A12;
      background-image:
        radial-gradient(circle at 50% 18%, rgba(56, 189, 248, 0.14), transparent 46%),
        radial-gradient(circle at 80% 82%, rgba(99, 102, 241, 0.12), transparent 45%),
        radial-gradient(circle at 20% 78%, var(--accent-glow), transparent 45%);
      color: #F1F5F9;
      padding: 24px;
      -webkit-font-smoothing: antialiased;
    }}
    .card {{
      position: relative;
      width: 100%;
      max-width: 480px;
      background: linear-gradient(165deg, rgba(22, 29, 45, 0.88) 0%, rgba(13, 18, 29, 0.94) 100%);
      border: 1px solid rgba(148, 163, 184, 0.16);
      border-radius: 24px;
      padding: 42px 38px 34px;
      text-align: center;
      box-shadow:
        0 25px 60px -15px rgba(0, 0, 0, 0.75),
        0 0 0 1px rgba(255, 255, 255, 0.04) inset,
        0 0 48px -12px var(--accent-glow);
      backdrop-filter: blur(20px);
    }}
    .lang-bar {{
      position: absolute;
      top: 16px;
      right: 18px;
      display: inline-flex;
      gap: 4px;
      background: rgba(15, 23, 42, 0.75);
      border: 1px solid rgba(148, 163, 184, 0.16);
      border-radius: 999px;
      padding: 3px;
    }}
    .lang-btn {{
      background: transparent;
      border: none;
      color: #94A3B8;
      font-size: 11px;
      font-weight: 600;
      padding: 4px 8px;
      border-radius: 999px;
      cursor: pointer;
      transition: all 0.15s ease;
    }}
    .lang-btn:hover {{ color: #F8FAFC; }}
    .lang-btn.active {{
      background: rgba(56, 189, 248, 0.18);
      color: #38BDF8;
    }}
    .logo-wrap {{
      position: relative;
      width: 104px;
      height: 104px;
      margin: 6px auto 22px;
    }}
    .logo-img {{
      width: 104px;
      height: 104px;
      border-radius: 24px;
      box-shadow: 0 14px 32px rgba(0, 0, 0, 0.55);
      display: block;
    }}
    .status-badge {{
      position: absolute;
      bottom: -4px;
      right: -4px;
      width: 34px;
      height: 34px;
      border-radius: 50%;
      background: var(--accent);
      color: #06130E;
      font-size: 18px;
      font-weight: 800;
      display: flex;
      align-items: center;
      justify-content: center;
      border: 3px solid #0E1320;
      box-shadow: 0 4px 14px var(--accent-glow);
    }}
    .pill {{
      display: inline-flex;
      align-items: center;
      gap: 8px;
      padding: 6px 14px;
      border-radius: 999px;
      background: rgba(30, 41, 59, 0.72);
      border: 1px solid rgba(148, 163, 184, 0.18);
      font-size: 12.5px;
      font-weight: 600;
      color: #CBD5E1;
      margin-bottom: 16px;
    }}
    .dot {{
      width: 8px;
      height: 8px;
      border-radius: 50%;
      background: var(--accent);
      box-shadow: 0 0 10px var(--accent);
    }}
    h1 {{
      font-size: 22px;
      font-weight: 700;
      letter-spacing: -0.02em;
      color: #F8FAFC;
      margin-bottom: 10px;
    }}
    p.desc {{
      font-size: 14.5px;
      line-height: 1.55;
      color: #94A3B8;
      margin-bottom: 22px;
    }}
    .err-box {{
      background: rgba(244, 63, 94, 0.12);
      border: 1px solid rgba(244, 63, 94, 0.35);
      color: #FDA4AF;
      font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
      font-size: 12.5px;
      padding: 10px 14px;
      border-radius: 10px;
      margin-bottom: 20px;
      word-break: break-word;
    }}
    .btn-close {{
      display: inline-flex;
      align-items: center;
      justify-content: center;
      gap: 8px;
      width: 100%;
      padding: 12px 20px;
      border-radius: 12px;
      border: 1px solid rgba(56, 189, 248, 0.35);
      background: linear-gradient(135deg, rgba(56, 189, 248, 0.18), rgba(99, 102, 241, 0.18));
      color: #F8FAFC;
      font-size: 14px;
      font-weight: 600;
      cursor: pointer;
      transition: all 0.18s ease;
    }}
    .btn-close:hover {{
      background: linear-gradient(135deg, rgba(56, 189, 248, 0.28), rgba(99, 102, 241, 0.28));
      border-color: rgba(56, 189, 248, 0.6);
      transform: translateY(-1px);
    }}
    .hint {{
      margin-top: 16px;
      font-size: 12px;
      color: #64748B;
    }}
  </style>
</head>
<body>
  <div class="card">
    <div class="lang-bar">
      <button class="lang-btn" onclick="setLang('en')" id="btn-en">EN</button>
      <button class="lang-btn" onclick="setLang('it')" id="btn-it">IT</button>
      <button class="lang-btn" onclick="setLang('es')" id="btn-es">ES</button>
      <button class="lang-btn" onclick="setLang('fr')" id="btn-fr">FR</button>
      <button class="lang-btn" onclick="setLang('de')" id="btn-de">DE</button>
      <button class="lang-btn" onclick="setLang('ja')" id="btn-ja">JA</button>
    </div>

    <div class="logo-wrap">
      <img class="logo-img" src="{logo_data_uri}" alt="CleverGit Logo">
      <div class="status-badge">{badge_icon}</div>
    </div>

    <div class="pill">
      <span class="dot"></span>
      <span>CleverGit &nbsp;⇄&nbsp; <strong>{safe_provider_html}</strong></span>
    </div>

    <h1 id="t-title">Authorization Successful</h1>
    <p class="desc" id="t-desc">
      CleverGit has securely received your authorization token from <strong>{safe_provider_html}</strong>.
    </p>
    {err_block}
    <button class="btn-close" onclick="window.close()">
      <span id="t-btn">Return to CleverGit</span>
    </button>
    <div class="hint" id="t-hint">You can safely close this browser tab now.</div>
  </div>

  <script>
    const MODE = "{mode_str}";
    const PROVIDER = "{safe_provider_js}";
    const I18N = {{
      en: {{
        title_ok: "Authorization Completed",
        desc_ok: ["CleverGit has securely received your OAuth 2.0 token from ", "."],
        title_err: "Authorization Declined",
        desc_err: ["", " did not complete the OAuth 2.0 request."],
        btn: "Close Tab & Return to CleverGit",
        hint: "You can safely close this browser tab and switch back to the CleverGit window."
      }},
      it: {{
        title_ok: "Autorizzazione Completata",
        desc_ok: ["CleverGit ha ricevuto in modo sicuro il token OAuth 2.0 da ", "."],
        title_err: "Autorizzazione Rifiutata",
        desc_err: ["", " non ha completato la richiesta OAuth 2.0."],
        btn: "Chiudi Scheda e Torna a CleverGit",
        hint: "Ora puoi chiudere questa scheda del browser e tornare alla finestra di CleverGit."
      }},
      es: {{
        title_ok: "Autorización Completada",
        desc_ok: ["CleverGit ha recibido de forma segura tu token OAuth 2.0 de ", "."],
        title_err: "Autorización Rechazada",
        desc_err: ["", " no completó la solicitud OAuth 2.0."],
        btn: "Cerrar Pestaña y Volver a CleverGit",
        hint: "Ya puedes cerrar esta pestaña del navegador y volver a CleverGit."
      }},
      fr: {{
        title_ok: "Autorisation Réussie",
        desc_ok: ["CleverGit a bien reçu votre jeton OAuth 2.0 de ", "."],
        title_err: "Autorisation Refusée",
        desc_err: ["", " n'a pas finalisé la demande OAuth 2.0."],
        btn: "Fermer l'onglet et revenir à CleverGit",
        hint: "Vous pouvez maintenant fermer cet onglet et retourner dans CleverGit."
      }},
      de: {{
        title_ok: "Autorisierung Abgeschlossen",
        desc_ok: ["CleverGit hat Ihr OAuth 2.0-Token sicher von ", " erhalten."],
        title_err: "Autorisierung Abgelehnt",
        desc_err: ["", " hat die OAuth 2.0-Anfrage nicht abgeschlossen."],
        btn: "Tab schließen & zurück zu CleverGit",
        hint: "Sie können diesen Browser-Tab jetzt schließen und zu CleverGit wechseln."
      }},
      ja: {{
        title_ok: "認証が完了しました",
        desc_ok: ["CleverGit は ", " から OAuth 2.0 トークンを安全に受信しました。"],
        title_err: "認証が拒否されました",
        desc_err: ["", " は OAuth 2.0 リクエストを完了しませんでした。"],
        btn: "タブを閉じて CleverGit に戻る",
        hint: "このブラウザタブを閉じて CleverGit ウィンドウに戻ることができます。"
      }}
    }};

    function setLang(code) {{
      const t = I18N[code] || I18N.en;
      document.documentElement.lang = code;
      document.getElementById("t-title").textContent = MODE === "success" ? t.title_ok : t.title_err;
      const descEl = document.getElementById("t-desc");
      descEl.textContent = "";
      const parts = MODE === "success" ? t.desc_ok : t.desc_err;
      if (parts[0]) descEl.appendChild(document.createTextNode(parts[0]));
      const strong = document.createElement("strong");
      strong.textContent = PROVIDER;
      descEl.appendChild(strong);
      if (parts[1]) descEl.appendChild(document.createTextNode(parts[1]));
      document.getElementById("t-btn").textContent = t.btn;
      document.getElementById("t-hint").textContent = t.hint;
      ["en", "it", "es", "fr", "de", "ja"].forEach(l => {{
        const b = document.getElementById("btn-" + l);
        if (b) b.classList.toggle("active", l === code);
      }});
    }}

    let navLang = (navigator.language || "en").slice(0, 2).toLowerCase();
    if (navLang === "jp") navLang = "ja";
    setLang(I18N[navLang] ? navLang : "en");
  </script>
</body>
</html>"#,
        err_block = if !safe_detail.is_empty() {
            format!(r#"<div class="err-box">{safe_detail}</div>"#)
        } else {
            String::new()
        }
    )
}
