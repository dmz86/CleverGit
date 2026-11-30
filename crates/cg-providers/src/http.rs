use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;

pub(crate) const MAX_PAGES: usize = 20;
const MAX_SAME_ORIGIN_REDIRECTS: usize = 5;

static SHARED_HTTP_AGENT: OnceLock<ureq::Agent> = OnceLock::new();

pub(crate) fn shared_http_agent() -> &'static ureq::Agent {
    SHARED_HTTP_AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .redirects(0)
            .timeout_connect(Duration::from_secs(5))
            .timeout_read(Duration::from_secs(15))
            .timeout_write(Duration::from_secs(10))
            .user_agent("CleverGit/26.1")
            .build()
    })
}

pub(crate) fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub(crate) fn redact_secrets(text: &str, secrets: &[&str]) -> String {
    cg_git::redact_secrets(text, secrets)
}

pub(crate) fn redact_secret(text: &str, secret: &str) -> String {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        redact_secrets(text, &[])
    } else {
        redact_secrets(text, &[trimmed])
    }
}

#[derive(Debug, Clone)]
pub(crate) enum AuthHeader<'a> {
    None,
    Bearer(&'a str),
    Token(&'a str),
    PrivateToken(&'a str),
    Basic(&'a str),
}

impl<'a> AuthHeader<'a> {
    pub(crate) fn secret_value(&self) -> Option<&'a str> {
        match self {
            Self::None => None,
            Self::Bearer(tok) | Self::Token(tok) | Self::PrivateToken(tok) | Self::Basic(tok) => {
                let t = tok.trim();
                if t.is_empty() { None } else { Some(t) }
            }
        }
    }

    fn apply(&self, req: ureq::Request) -> ureq::Request {
        match self {
            Self::None => req,
            Self::Bearer(tok) => req.set("Authorization", &format!("Bearer {tok}")),
            Self::Token(tok) => req.set("Authorization", &format!("token {tok}")),
            Self::PrivateToken(tok) => req.set("PRIVATE-TOKEN", tok),
            Self::Basic(b64) => req.set("Authorization", &format!("Basic {b64}")),
        }
    }
}

#[derive(Debug, Clone)]
pub struct HttpStatusError {
    pub provider: String,
    pub status: u16,
    pub message: String,
}

impl std::fmt::Display for HttpStatusError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for HttpStatusError {}

fn status_err(provider: &str, status: u16, message: String) -> anyhow::Error {
    anyhow::Error::new(HttpStatusError {
        provider: provider.to_string(),
        status,
        message,
    })
}

pub(crate) fn map_ureq_error_secrets(
    provider: &str,
    err: ureq::Error,
    secrets: &[&str],
) -> anyhow::Error {
    match err {
        ureq::Error::Status(401, _) => status_err(
            provider,
            401,
            format!(
                "401 Unauthorized on {provider}: token expired or invalid. Refresh OAuth2 session or re-authenticate."
            ),
        ),
        ureq::Error::Status(403, resp) => {
            let is_zero_remaining = resp.header("x-ratelimit-remaining") == Some("0");
            let retry_after = resp
                .header("retry-after")
                .or_else(|| resp.header("x-ratelimit-reset"))
                .map(str::to_string);
            let body = resp.into_string().unwrap_or_default();
            let short: String = redact_secrets(&body, secrets).chars().take(160).collect();
            if is_zero_remaining || retry_after.is_some() {
                let reset_info = retry_after.unwrap_or_else(|| "unknown".to_string());
                status_err(
                    provider,
                    403,
                    format!(
                        "403 Rate limit exceeded on {provider} (retry/reset: {reset_info}): {short}"
                    ),
                )
            } else {
                status_err(
                    provider,
                    403,
                    format!(
                        "403 Forbidden on {provider}: insufficient token scopes/permissions — {short}"
                    ),
                )
            }
        }
        ureq::Error::Status(404, resp) => {
            let body = resp.into_string().unwrap_or_default();
            let short: String = redact_secrets(&body, secrets).chars().take(160).collect();
            status_err(
                provider,
                404,
                format!("404 Not Found on {provider}: endpoint or repository not found ({short})"),
            )
        }
        ureq::Error::Status(429, resp) => {
            let retry = resp
                .header("retry-after")
                .or_else(|| resp.header("x-ratelimit-reset"))
                .unwrap_or("shortly")
                .to_string();
            let body = resp.into_string().unwrap_or_default();
            let short: String = redact_secrets(&body, secrets).chars().take(120).collect();
            status_err(
                provider,
                429,
                format!(
                    "429 Too Many Requests on {provider}: rate limit exceeded (retry after {retry}) {short}"
                ),
            )
        }
        ureq::Error::Status(code @ 300..=399, _) => status_err(
            provider,
            code,
            format!("{provider} API HTTP {code}: cross-origin or disallowed redirect blocked"),
        ),
        ureq::Error::Status(code, resp) => {
            let body = resp.into_string().unwrap_or_default();
            let short: String = redact_secrets(&body, secrets).chars().take(160).collect();
            status_err(provider, code, format!("{provider} API HTTP {code}: {short}"))
        }
        ureq::Error::Transport(t) => {
            let detail = redact_secrets(&t.to_string(), secrets);
            anyhow::anyhow!("{provider} network error: {detail}")
        }
    }
}

pub(crate) fn map_ureq_error(provider: &str, err: ureq::Error, secret: &str) -> anyhow::Error {
    if secret.trim().is_empty() {
        map_ureq_error_secrets(provider, err, &[])
    } else {
        map_ureq_error_secrets(provider, err, &[secret])
    }
}

pub(crate) fn parse_http_origin(url: &str) -> Option<(String, String, u16)> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\') {
        return None;
    }
    let (scheme_raw, after_scheme) = trimmed.split_once("://")?;
    let scheme = scheme_raw.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let (host_raw, port_opt) = if authority.starts_with('[') {
        let end_bracket = authority.find(']')?;
        let host_part = &authority[..=end_bracket];
        let rest = &authority[end_bracket + 1..];
        if rest.is_empty() {
            (host_part, None)
        } else if let Some(p) = rest.strip_prefix(':') {
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            (host_part, Some(p))
        } else {
            return None;
        }
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        if h.contains(':') || p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        (h, Some(p))
    } else {
        (authority, None)
    };
    let host = host_raw.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host == "[]" {
        return None;
    }
    let default_port = if scheme == "https" { 443 } else { 80 };
    let port = match port_opt {
        Some(p) => {
            let parsed = p.parse::<u16>().ok()?;
            if parsed == 0 {
                return None;
            }
            parsed
        }
        None => default_port,
    };
    Some((scheme, host, port))
}

pub(crate) fn send_request_raw(
    method: &str,
    url: &str,
    accept: Option<&str>,
    auth: &AuthHeader<'_>,
    json_body: Option<&serde_json::Value>,
    timeout_secs: u64,
) -> std::result::Result<ureq::Response, Box<ureq::Error>> {
    let mut cur_method = method;
    let mut cur_url = url.to_string();
    let mut cur_body = json_body;

    for hop in 0..=MAX_SAME_ORIGIN_REDIRECTS {
        let mut req = shared_http_agent()
            .request(cur_method, &cur_url)
            .timeout(Duration::from_secs(timeout_secs));
        if let Some(acc) = accept {
            req = req.set("Accept", acc);
        }
        req = auth.apply(req);
        let res = if let Some(body) = cur_body {
            req.send_json(body.clone())
        } else {
            req.call()
        };
        let resp = res.map_err(Box::new)?;
        let status = resp.status();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            if hop < MAX_SAME_ORIGIN_REDIRECTS
                && let Some(loc) = resp.header("location")
                && let Some(next_url) = resolve_relative_url(&cur_url, loc)
                && let Some((scheme, _, _)) = parse_http_origin(&next_url)
                && scheme == "https"
            {
                if status == 303
                    || ((status == 301 || status == 302)
                        && !cur_method.eq_ignore_ascii_case("GET")
                        && !cur_method.eq_ignore_ascii_case("HEAD"))
                {
                    cur_method = "GET";
                    cur_body = None;
                }
                cur_url = next_url;
                continue;
            }
            return Err(Box::new(ureq::Error::Status(status, resp)));
        }
        if status >= 300 {
            return Err(Box::new(ureq::Error::Status(status, resp)));
        }
        return Ok(resp);
    }
    unreachable!()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn send_with_auth_fallback(
    provider: &str,
    method: &str,
    url: &str,
    accept: Option<&str>,
    primary: AuthHeader<'_>,
    secondary: Option<AuthHeader<'_>>,
    json_body: Option<&serde_json::Value>,
    secret: &str,
) -> Result<ureq::Response> {
    let mut secrets: Vec<&str> = Vec::with_capacity(3);
    let trimmed_secret = secret.trim();
    if !trimmed_secret.is_empty() {
        secrets.push(trimmed_secret);
    }
    if let Some(s) = primary.secret_value() {
        secrets.push(s);
    }
    if let Some(s) = secondary.as_ref().and_then(AuthHeader::secret_value) {
        secrets.push(s);
    }
    match send_request_raw(method, url, accept, &primary, json_body, 10) {
        Ok(resp) => Ok(resp),
        Err(err) => {
            let should_retry_secondary = match err.as_ref() {
                ureq::Error::Status(401, _) => secondary.is_some(),
                ureq::Error::Status(403, _) => {
                    matches!(secondary, Some(AuthHeader::PrivateToken(_)))
                }
                _ => false,
            };
            if should_retry_secondary && let Some(sec) = secondary {
                send_request_raw(method, url, accept, &sec, json_body, 10)
                    .map_err(|e2| map_ureq_error_secrets(provider, *e2, &secrets))
            } else {
                Err(map_ureq_error_secrets(provider, *err, &secrets))
            }
        }
    }
}

pub(crate) fn parse_next_link_header(link: &str, current_url: &str) -> Option<String> {
    for part in link.split(',') {
        let mut segments = part.split(';');
        let raw_url = segments.next()?.trim();
        if !raw_url.starts_with('<') || !raw_url.ends_with('>') {
            continue;
        }
        let target = &raw_url[1..raw_url.len() - 1];
        let is_next = segments.any(|seg| {
            let s = seg.trim().to_ascii_lowercase();
            s == "rel=\"next\"" || s == "rel='next'" || s == "rel=next"
        });
        if is_next && !target.is_empty() {
            return resolve_relative_url(current_url, target);
        }
    }
    None
}

/// Resolve a pagination or redirect `target` against `base_url`, strictly enforcing
/// same-origin (`scheme + lowercase host + effective port`) when `target` is absolute
/// and rejecting scheme-relative (`//...`) or non-HTTP(S) URLs so credentials are never
/// exfiltrated cross-origin.
pub(crate) fn resolve_relative_url(base_url: &str, target: &str) -> Option<String> {
    let target = target.trim();
    if target.is_empty()
        || target.starts_with("//")
        || target.chars().any(|c| c.is_control() || c == '\\')
    {
        return None;
    }
    let base_origin = parse_http_origin(base_url)?;
    let lower_target = target.to_ascii_lowercase();
    if lower_target.starts_with("http://") || lower_target.starts_with("https://") {
        let target_origin = parse_http_origin(target)?;
        return (target_origin == base_origin).then(|| target.to_string());
    }
    if target.contains("://")
        || (!target.starts_with('/')
            && target
                .split(['/', '?', '#'])
                .next()
                .unwrap_or("")
                .contains(':'))
    {
        return None;
    }
    let base_trimmed = base_url.trim();
    let scheme_idx = base_trimmed.find("://")?;
    let after = &base_trimmed[scheme_idx + 3..];
    let auth_len = after.find(['/', '?', '#']).unwrap_or(after.len());
    let origin = &base_trimmed[..scheme_idx + 3 + auth_len];
    if target.starts_with('/') {
        Some(format!("{origin}{target}"))
    } else {
        Some(format!("{origin}/{target}"))
    }
}

pub(crate) fn encode_url_path_segment(seg: &str) -> String {
    match seg {
        "." => "%2E".to_string(),
        ".." => "%2E%2E".to_string(),
        _ => percent_encode(seg),
    }
}

pub(crate) fn encode_url_path_segments(path: &str) -> String {
    path.trim()
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .map(encode_url_path_segment)
        .collect::<Vec<_>>()
        .join("/")
}

pub(crate) fn append_or_replace_query_param(url: &str, key: &str, val: &str) -> String {
    let (base, query_opt) = url.split_once('?').unwrap_or((url, ""));
    let mut pairs: Vec<String> = Vec::new();
    let mut replaced = false;
    if !query_opt.is_empty() {
        for pair in query_opt.split('&') {
            if pair.is_empty() {
                continue;
            }
            if let Some((k, _)) = pair.split_once('=')
                && k == key
            {
                pairs.push(format!("{key}={val}"));
                replaced = true;
            } else {
                pairs.push(pair.to_string());
            }
        }
    }
    if !replaced {
        pairs.push(format!("{key}={val}"));
    }
    format!("{base}?{}", pairs.join("&"))
}

pub(crate) fn extract_x_next_page(resp: &ureq::Response, current_url: &str) -> Option<String> {
    let next = resp.header("x-next-page")?.trim();
    if next.is_empty() {
        return None;
    }
    let page_num: u64 = next.parse().ok()?;
    if page_num == 0 {
        return None;
    }
    Some(append_or_replace_query_param(
        current_url,
        "page",
        &page_num.to_string(),
    ))
}

pub(crate) fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// URL-safe Base64 encoding without `=` padding (RFC 4648 §5 / RFC 7636 PKCE).
pub(crate) fn base64url_encode_no_pad(input: &[u8]) -> String {
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((input.len() * 4).div_ceil(3));
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        }
    }
    out
}

pub(crate) fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push('%');
                out.push(
                    char::from_digit((b >> 4) as u32, 16)
                        .unwrap_or('0')
                        .to_ascii_uppercase(),
                );
                out.push(
                    char::from_digit((b & 0x0F) as u32, 16)
                        .unwrap_or('0')
                        .to_ascii_uppercase(),
                );
            }
        }
    }
    out
}

pub(crate) fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push(((h << 4) | l) as u8);
                i += 3;
                continue;
            }
            out.push(bytes[i]);
            i += 1;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Pure-Rust SHA-256 (FIPS 180-4) for OAuth 2.0 PKCE `S256` code_challenge generation.
pub(crate) fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64) * 8;
    let mut padded = data.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0x00);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let mut a = h[0];
        let mut b = h[1];
        let mut c = h[2];
        let mut d = h[3];
        let mut e = h[4];
        let mut f = h[5];
        let mut g = h[6];
        let mut hh = h[7];

        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}
