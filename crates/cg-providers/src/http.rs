use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;

pub(crate) const MAX_PAGES: usize = 20;

static SHARED_HTTP_AGENT: OnceLock<ureq::Agent> = OnceLock::new();

pub(crate) fn shared_http_agent() -> &'static ureq::Agent {
    SHARED_HTTP_AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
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

pub(crate) fn redact_secret(text: &str, secret: &str) -> String {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        cg_git::redact_secrets(text, &[])
    } else {
        cg_git::redact_secrets(text, &[trimmed])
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

pub(crate) fn map_ureq_error(provider: &str, err: ureq::Error, secret: &str) -> anyhow::Error {
    match err {
        ureq::Error::Status(401, _) => anyhow::anyhow!(
            "401 Unauthorized on {provider}: token expired or invalid. Refresh OAuth2 session or re-authenticate."
        ),
        ureq::Error::Status(403, resp) => {
            let is_zero_remaining = resp.header("x-ratelimit-remaining") == Some("0");
            let retry_after = resp
                .header("retry-after")
                .or_else(|| resp.header("x-ratelimit-reset"))
                .map(str::to_string);
            let body = resp.into_string().unwrap_or_default();
            let short = redact_secret(&body.chars().take(160).collect::<String>(), secret);
            if is_zero_remaining || retry_after.is_some() {
                let reset_info = retry_after.unwrap_or_else(|| "unknown".to_string());
                anyhow::anyhow!(
                    "403 Rate limit exceeded on {provider} (retry/reset: {reset_info}): {short}"
                )
            } else {
                anyhow::anyhow!(
                    "403 Forbidden on {provider}: insufficient token scopes/permissions — {short}"
                )
            }
        }
        ureq::Error::Status(404, resp) => {
            let body = resp.into_string().unwrap_or_default();
            let short = redact_secret(&body.chars().take(160).collect::<String>(), secret);
            anyhow::anyhow!("404 Not Found on {provider}: endpoint or repository not found ({short})")
        }
        ureq::Error::Status(429, resp) => {
            let retry = resp
                .header("retry-after")
                .or_else(|| resp.header("x-ratelimit-reset"))
                .unwrap_or("shortly")
                .to_string();
            let body = resp.into_string().unwrap_or_default();
            let short = redact_secret(&body.chars().take(120).collect::<String>(), secret);
            anyhow::anyhow!(
                "429 Too Many Requests on {provider}: rate limit exceeded (retry after {retry}) {short}"
            )
        }
        ureq::Error::Status(code, resp) => {
            let body = resp.into_string().unwrap_or_default();
            let short = redact_secret(&body.chars().take(160).collect::<String>(), secret);
            anyhow::anyhow!("{provider} API HTTP {code}: {short}")
        }
        ureq::Error::Transport(t) => {
            let detail = redact_secret(&t.to_string(), secret);
            anyhow::anyhow!("{provider} network error: {detail}")
        }
    }
}

pub(crate) fn send_request_raw(
    method: &str,
    url: &str,
    accept: Option<&str>,
    auth: &AuthHeader<'_>,
    json_body: Option<&serde_json::Value>,
    timeout_secs: u64,
) -> std::result::Result<ureq::Response, Box<ureq::Error>> {
    let mut req = shared_http_agent()
        .request(method, url)
        .timeout(Duration::from_secs(timeout_secs));
    if let Some(acc) = accept {
        req = req.set("Accept", acc);
    }
    req = auth.apply(req);
    let res = if let Some(body) = json_body {
        req.send_json(body.clone())
    } else {
        req.call()
    };
    res.map_err(Box::new)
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
                    .map_err(|e2| map_ureq_error(provider, *e2, secret))
            } else {
                Err(map_ureq_error(provider, *err, secret))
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
            return Some(resolve_relative_url(target, current_url));
        }
    }
    None
}

pub(crate) fn resolve_relative_url(target: &str, current_url: &str) -> String {
    if target.starts_with("http://") || target.starts_with("https://") {
        return target.to_string();
    }
    if let Some(scheme_idx) = current_url.find("://") {
        let after = &current_url[scheme_idx + 3..];
        let origin_len = scheme_idx + 3 + after.find('/').unwrap_or(after.len());
        let origin = &current_url[..origin_len];
        if target.starts_with('/') {
            return format!("{origin}{target}");
        }
        return format!("{origin}/{target}");
    }
    target.to_string()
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
