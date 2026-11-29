use anyhow::Result;
use cg_core::{HostingAccount, HostingProviderKind};

pub(crate) fn strip_port_from_authority(authority: &str) -> (&str, Option<&str>) {
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, h)| h)
        .unwrap_or(authority)
        .trim();
    if host_port.starts_with('[') {
        if let Some(end_bracket) = host_port.find(']') {
            let after_bracket = &host_port[end_bracket + 1..];
            if let Some(port) = after_bracket.strip_prefix(':')
                && !port.is_empty()
                && port.chars().all(|c| c.is_ascii_digit())
            {
                return (&host_port[..=end_bracket], Some(port));
            }
            return (&host_port[..=end_bracket], None);
        }
        return (host_port, None);
    }
    if let Some((host, port)) = host_port.rsplit_once(':')
        && !port.is_empty()
        && port.chars().all(|c| c.is_ascii_digit())
    {
        return (host, Some(port));
    }
    (host_port, None)
}

pub(crate) struct ParsedRemoteUrl<'a> {
    pub(crate) scheme: Option<&'a str>,
    pub(crate) host: &'a str,
    pub(crate) port: Option<&'a str>,
    pub(crate) path: &'a str,
}

pub(crate) fn parse_remote_url_parts(url: &str) -> Option<ParsedRemoteUrl<'_>> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(scheme_idx) = trimmed.find("://") {
        let scheme = &trimmed[..scheme_idx];
        let after_scheme = &trimmed[scheme_idx + 3..];
        let (authority, path) = after_scheme.split_once('/').unwrap_or((after_scheme, ""));
        let (host, port) = strip_port_from_authority(authority);
        return Some(ParsedRemoteUrl {
            scheme: Some(scheme),
            host,
            port,
            path,
        });
    }

    // Bracketed SCP-like: `[git@host:2222]:org/repo.git` or `[git@[::1]:2222]:org/repo.git`
    if trimmed.starts_with('[') {
        let mut depth = 0usize;
        for (idx, ch) in trimmed.char_indices() {
            match ch {
                '[' => depth += 1,
                ']' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        if let Some(path) = trimmed[idx + 1..].strip_prefix(':') {
                            let authority = &trimmed[1..idx];
                            let (host, port) = strip_port_from_authority(authority);
                            return Some(ParsedRemoteUrl {
                                scheme: None,
                                host,
                                port,
                                path,
                            });
                        }
                        break;
                    }
                }
                _ => {}
            }
        }
    }

    // Standard SCP-like: `git@host:org/repo.git` or `git@[::1]:org/repo.git`
    let mut bracket_depth = 0usize;
    let mut split_colon = None;
    for (idx, ch) in trimmed.char_indices() {
        match ch {
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            ':' if bracket_depth == 0 => {
                split_colon = Some(idx);
                break;
            }
            _ => {}
        }
    }
    if let Some(colon_idx) = split_colon {
        let authority = &trimmed[..colon_idx];
        let path = &trimmed[colon_idx + 1..];
        let (host, port) = strip_port_from_authority(authority);
        return Some(ParsedRemoteUrl {
            scheme: None,
            host,
            port,
            path,
        });
    }

    None
}

pub(crate) fn classify_provider_by_host(host: &str, full_url: &str) -> HostingProviderKind {
    let target = if host.trim().is_empty() {
        full_url.to_ascii_lowercase()
    } else {
        host.to_ascii_lowercase()
    };
    if target.contains("github") {
        HostingProviderKind::GitHub
    } else if target.contains("gitlab") {
        HostingProviderKind::GitLab
    } else if target.contains("bitbucket") {
        HostingProviderKind::Bitbucket
    } else if target.contains("dev.azure.com") || target.contains("visualstudio.com") {
        HostingProviderKind::AzureDevOps
    } else if target.contains("codeberg.org") {
        HostingProviderKind::Codeberg
    } else if target.contains("gitea") || target.contains("forgejo") {
        HostingProviderKind::GiteaForgejo
    } else {
        HostingProviderKind::SelfHostedGit
    }
}

pub(crate) fn detect_from_remote_url(url: &str) -> (HostingProviderKind, String) {
    let parsed = parse_remote_url_parts(url);
    let host = parsed.as_ref().map(|p| p.host).unwrap_or("");
    let kind = classify_provider_by_host(host, url);

    let raw_path = parsed.as_ref().map(|p| p.path).unwrap_or(url);
    let mut slug = raw_path
        .split(['?', '#'])
        .next()
        .unwrap_or(raw_path)
        .trim()
        .trim_matches('/');
    if let Some(stripped) = slug.strip_suffix(".git") {
        slug = stripped.trim_end_matches('/');
    }

    (
        kind,
        if slug.is_empty() {
            "clevergit/core".to_string()
        } else {
            slug.to_string()
        },
    )
}

pub(crate) fn detect_host_url_from_remote(url: &str) -> Option<String> {
    let parsed = parse_remote_url_parts(url)?;
    let host = parsed.host.trim();
    if host.is_empty() {
        return None;
    }
    match parsed.scheme {
        Some(scheme) => {
            let lower_scheme = scheme.to_ascii_lowercase();
            if lower_scheme == "http" || lower_scheme == "https" {
                let keep_port = parsed.port.filter(|p| {
                    !((lower_scheme == "http" && *p == "80")
                        || (lower_scheme == "https" && *p == "443"))
                });
                if let Some(port) = keep_port {
                    Some(format!("{lower_scheme}://{host}:{port}"))
                } else {
                    Some(format!("{lower_scheme}://{host}"))
                }
            } else {
                // Non-HTTP transport (e.g. ssh://git@gitlab.corp.local:2222/...): normalize to HTTPS without SSH port
                Some(format!("https://{host}"))
            }
        }
        None => Some(format!("https://{host}")),
    }
}

pub(crate) fn is_ssh_url(url: &str) -> bool {
    let t = url.trim();
    t.starts_with("git@") || t.starts_with("ssh://") || t.starts_with("[git@")
}

pub(crate) fn extract_repo_name_from_url(url: &str) -> String {
    let cleaned = url.trim().trim_end_matches('/');
    let cleaned = cleaned.strip_suffix(".git").unwrap_or(cleaned);
    cleaned
        .rsplit(['/', ':'])
        .find(|s| !s.trim().is_empty())
        .unwrap_or("repository")
        .to_string()
}

pub(crate) fn convert_url_https_ssh(url: &str, to_ssh: bool) -> String {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if to_ssh {
        if is_ssh_url(trimmed) {
            return trimmed.to_string();
        }
        if let Some(parsed) = parse_remote_url_parts(trimmed)
            && !parsed.host.is_empty()
            && !parsed.path.trim_matches('/').is_empty()
        {
            let clean_path = parsed.path.trim_matches('/');
            let suffix = if clean_path.ends_with(".git") {
                ""
            } else {
                ".git"
            };
            return format!("git@{}:{}{}", parsed.host, clean_path, suffix);
        }
        trimmed.to_string()
    } else {
        if !is_ssh_url(trimmed) {
            return trimmed.to_string();
        }
        if let Some(parsed) = parse_remote_url_parts(trimmed)
            && !parsed.host.is_empty()
        {
            let clean_path = parsed.path.trim_matches('/');
            if clean_path.is_empty() {
                return format!("https://{}", parsed.host);
            }
            let suffix = if clean_path.ends_with(".git") {
                ""
            } else {
                ".git"
            };
            return format!("https://{}/{}{}", parsed.host, clean_path, suffix);
        }
        trimmed.to_string()
    }
}

pub(crate) fn normalize_host(input: &str) -> String {
    let s = input.trim().to_ascii_lowercase();
    if s.is_empty() {
        return String::new();
    }
    if let Some((scheme, after_scheme)) = s.split_once("://") {
        let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
        let (host_part, port_opt) = strip_port_from_authority(authority);
        if host_part.is_empty() {
            return String::new();
        }
        let port_part = port_opt.unwrap_or("");
        if scheme == "ssh"
            || scheme == "git"
            || (scheme == "http" && port_part == "80")
            || (scheme == "https" && port_part == "443")
            || port_part.is_empty()
        {
            host_part.to_string()
        } else {
            format!("{host_part}:{port_part}")
        }
    } else {
        if s.contains('@')
            && let Some(parsed) = parse_remote_url_parts(&s)
            && !parsed.host.is_empty()
        {
            return parsed.host.to_string();
        }
        let before_slash = s.split(['/', '?', '#']).next().unwrap_or("");
        let without_user = before_slash.rsplit('@').next().unwrap_or("");
        without_user.trim_end_matches('/').to_string()
    }
}

pub(crate) fn find_matching_account<'a>(
    url: &str,
    accounts: &'a [HostingAccount],
) -> Option<(usize, &'a HostingAccount)> {
    let target_host = normalize_host(url);
    if target_host.is_empty() {
        return None;
    }
    for (idx, acct) in accounts.iter().enumerate() {
        if !acct.use_for_git_https || acct.token.trim().is_empty() {
            continue;
        }
        let acct_host = normalize_host(&acct.host_url);
        if !acct_host.is_empty() && acct_host == target_host {
            return Some((idx, acct));
        }
    }
    None
}

pub(crate) fn validate_browser_url(url: &str) -> Result<&str> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        anyhow::bail!("Browser URL cannot be empty");
    }
    if trimmed
        .chars()
        .any(|c| c.is_ascii_control() || c.is_whitespace())
    {
        anyhow::bail!("Browser URL contains forbidden whitespace or control characters");
    }
    const FORBIDDEN_CHARS: &[char] = &['"', '\'', '`', '$', '<', '>', '|', ';', '\\', '^'];
    if trimmed.chars().any(|c| FORBIDDEN_CHARS.contains(&c)) {
        anyhow::bail!("Browser URL contains forbidden shell metacharacters");
    }
    let bytes = trimmed.as_bytes();
    let after_scheme = if bytes.len() >= 8 && bytes[..8].eq_ignore_ascii_case(b"https://") {
        &trimmed[8..]
    } else if bytes.len() >= 7 && bytes[..7].eq_ignore_ascii_case(b"http://") {
        &trimmed[7..]
    } else {
        anyhow::bail!("Browser URL must use http:// or https:// scheme");
    };
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.starts_with('-') {
        anyhow::bail!("Browser URL has an invalid host/authority");
    }
    Ok(trimmed)
}

pub(crate) fn open_url_in_browser(url: &str) -> Result<()> {
    let validated = validate_browser_url(url)?;
    open::that_detached(validated)
        .map_err(|e| anyhow::anyhow!("Failed to open browser for URL: {e}"))?;
    Ok(())
}
