use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::{GitEngine, validate_ssh_key_path};

pub const SUPPORTED_SSH_FORGE_HOSTS: [&str; 4] =
    ["github.com", "gitlab.com", "bitbucket.org", "codeberg.org"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshKeyMetadata {
    pub name: String,
    pub private_path: PathBuf,
    pub public_path: Option<PathBuf>,
    pub key_type: String,
    pub fingerprint: String,
    pub comment: String,
    pub public_key: String,
}

/// Resolve the user's `~/.ssh` directory cross-platform using `dirs::home_dir()`.
pub fn default_ssh_dir() -> Result<PathBuf> {
    let home = dirs::home_dir()
        .ok_or_else(|| anyhow::anyhow!("Could not resolve user home directory."))?;
    Ok(home.join(".ssh"))
}

/// Strictly validate an SSH key filename (no path traversal, no flags, safe ASCII charset).
pub fn validate_ssh_key_filename(name: &str) -> Result<&str> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        bail!("SSH key name must be between 1 and 64 characters.");
    }
    if trimmed.starts_with('-')
        || trimmed.starts_with('.')
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
        || trimmed.ends_with(".pub")
    {
        bail!("Invalid SSH key filename: '{trimmed}'.");
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        bail!("SSH key filename may only contain ASCII letters, digits, '_' and '-'.");
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower == "config"
        || lower == "environment"
        || lower.starts_with("known_hosts")
        || lower.starts_with("authorized_keys")
    {
        bail!("Reserved SSH filename '{trimmed}' cannot be used as a key name.");
    }
    Ok(trimmed)
}

fn read_key_header_preview(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let mut buf = [0u8; 512];
    let n = file.read(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf[..n]).into_owned())
}

fn infer_key_type_from_name_or_header(name: &str, header: &str) -> String {
    let lower_name = name.to_ascii_lowercase();
    if lower_name.contains("ed25519_sk") {
        "ED25519-SK".to_string()
    } else if lower_name.contains("ecdsa_sk") {
        "ECDSA-SK".to_string()
    } else if lower_name.contains("ed25519") {
        "ED25519".to_string()
    } else if lower_name.contains("ecdsa") || header.contains("EC PRIVATE KEY") {
        "ECDSA".to_string()
    } else if lower_name.contains("rsa") || header.contains("RSA PRIVATE KEY") {
        "RSA".to_string()
    } else {
        "KEY".to_string()
    }
}

fn parse_ssh_keygen_fingerprint_line(line: &str) -> (String, String, String) {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return (String::new(), String::new(), String::new());
    }
    let mut iter = trimmed.splitn(3, ' ');
    let _bits = iter.next().unwrap_or("");
    let fingerprint = iter.next().unwrap_or("").trim().to_string();
    let rest = iter.next().unwrap_or("").trim();

    let mut key_type = String::new();
    let mut comment = rest.to_string();
    if let Some(open_idx) = rest.rfind('(')
        && rest.ends_with(')')
    {
        key_type = rest[open_idx + 1..rest.len() - 1].trim().to_string();
        comment = rest[..open_idx].trim().to_string();
    }
    (fingerprint, comment, key_type)
}

fn inspect_public_key_metadata(pub_path: &Path) -> (String, String, String, String) {
    let public_key = fs::read_to_string(pub_path)
        .map(|s| s.trim().to_string())
        .unwrap_or_default();

    let mut tokens = public_key.splitn(3, char::is_whitespace);
    let alg = tokens.next().unwrap_or("");
    let _blob = tokens.next().unwrap_or("");
    let fallback_comment = tokens.next().unwrap_or("").trim().to_string();
    let fallback_type = match alg {
        "ssh-ed25519" => "ED25519",
        "sk-ssh-ed25519@openssh.com" => "ED25519-SK",
        "ssh-rsa" => "RSA",
        s if s.starts_with("ecdsa-sha2-") => "ECDSA",
        s if s.starts_with("sk-ecdsa-") => "ECDSA-SK",
        _ => "KEY",
    }
    .to_string();

    if let Ok(output) = Command::new("ssh-keygen")
        .stdin(Stdio::null())
        .args(["-lf"])
        .arg(pub_path)
        .output()
        && output.status.success()
    {
        let line = String::from_utf8_lossy(&output.stdout);
        let first_line = line.lines().next().unwrap_or("");
        let (fp, comment, parsed_type) = parse_ssh_keygen_fingerprint_line(first_line);
        let final_type = if parsed_type.is_empty() {
            fallback_type
        } else {
            parsed_type
        };
        let final_comment = if comment.is_empty() || comment == "no comment" {
            fallback_comment
        } else {
            comment
        };
        return (fp, final_comment, final_type, public_key);
    }

    (String::new(), fallback_comment, fallback_type, public_key)
}

/// List SSH private keys and metadata in `~/.ssh`. Never creates or modifies `~/.ssh/config`.
pub fn list_ssh_key_metadata() -> Result<Vec<SshKeyMetadata>> {
    let ssh_dir = default_ssh_dir()?;
    list_ssh_key_metadata_in_dir(&ssh_dir)
}

/// List SSH private keys and metadata inside an explicit `ssh_dir` (for hermetic testing).
pub fn list_ssh_key_metadata_in_dir(ssh_dir: &Path) -> Result<Vec<SshKeyMetadata>> {
    if !ssh_dir.exists() || !ssh_dir.is_dir() {
        return Ok(Vec::new());
    }

    let mut items = Vec::new();
    let entries = fs::read_dir(ssh_dir)
        .with_context(|| format!("Failed to read SSH directory {}", ssh_dir.display()))?;

    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_file() {
            continue;
        }
        let path = entry.path();
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if fname.starts_with('.')
            || fname.ends_with(".pub")
            || fname.starts_with("known_hosts")
            || fname == "config"
            || fname.starts_with("authorized_keys")
            || fname == "environment"
        {
            continue;
        }
        let Some(header) = read_key_header_preview(&path) else {
            continue;
        };
        if !header.contains("PRIVATE KEY") {
            continue;
        }

        let pub_candidate = PathBuf::from(format!("{}.pub", path.display()));
        if pub_candidate.is_file() {
            let (fingerprint, comment, key_type, public_key) =
                inspect_public_key_metadata(&pub_candidate);
            items.push(SshKeyMetadata {
                name: fname.to_string(),
                private_path: path,
                public_path: Some(pub_candidate),
                key_type,
                fingerprint,
                comment,
                public_key,
            });
        } else {
            let key_type = infer_key_type_from_name_or_header(fname, &header);
            let name = fname.to_string();
            items.push(SshKeyMetadata {
                name,
                private_path: path,
                public_path: None,
                key_type,
                fingerprint: String::new(),
                comment: String::new(),
                public_key: String::new(),
            });
        }
    }

    let rank = |name: &str| -> usize {
        match name {
            "id_ed25519" => 0,
            "id_rsa" => 1,
            "id_ecdsa" => 2,
            "id_ed25519_sk" => 3,
            "id_ecdsa_sk" => 4,
            _ => 5,
        }
    };
    items.sort_by(|a, b| rank(&a.name).cmp(&rank(&b.name)).then_with(|| a.name.cmp(&b.name)));
    Ok(items)
}

/// Generate a new Ed25519 SSH keypair inside `~/.ssh` without touching `~/.ssh/config`.
pub fn generate_ssh_ed25519_key(
    name: &str,
    comment: &str,
    passphrase: &str,
) -> Result<SshKeyMetadata> {
    let ssh_dir = default_ssh_dir()?;
    generate_ssh_ed25519_key_in_dir(&ssh_dir, name, comment, passphrase)
}

/// Generate a new Ed25519 SSH keypair inside an explicit `ssh_dir` without touching `config`.
pub fn generate_ssh_ed25519_key_in_dir(
    ssh_dir: &Path,
    name: &str,
    comment: &str,
    passphrase: &str,
) -> Result<SshKeyMetadata> {
    let name = validate_ssh_key_filename(name)?;
    if comment.chars().any(|c| c == '\0' || c == '\n' || c == '\r') {
        bail!("SSH key comment contains invalid control characters.");
    }
    if passphrase.contains('\0') {
        bail!("SSH key passphrase contains invalid NUL character.");
    }

    if !ssh_dir.exists() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(ssh_dir)?;
        }
        #[cfg(not(unix))]
        {
            fs::create_dir_all(ssh_dir)?;
        }
    }

    let private_path = ssh_dir.join(name);
    let public_path = ssh_dir.join(format!("{name}.pub"));
    if fs::symlink_metadata(&private_path).is_ok() || fs::symlink_metadata(&public_path).is_ok() {
        bail!("SSH key '{name}' already exists; refusing to overwrite.");
    }

    let out = Command::new("ssh-keygen")
        .stdin(Stdio::null())
        .args([
            "-q",
            "-t",
            "ed25519",
            "-N",
            passphrase,
            "-C",
            comment.trim(),
            "-f",
        ])
        .arg(&private_path)
        .output()
        .context("Failed to execute ssh-keygen")?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("ssh-keygen failed: {}", stderr.trim());
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&private_path, fs::Permissions::from_mode(0o600))?;
    }

    let (fingerprint, parsed_comment, key_type, public_key) =
        inspect_public_key_metadata(&public_path);
    Ok(SshKeyMetadata {
        name: name.to_string(),
        private_path,
        public_path: Some(public_path),
        key_type,
        fingerprint,
        comment: if parsed_comment.is_empty() {
            comment.trim().to_string()
        } else {
            parsed_comment
        },
        public_key,
    })
}

fn validate_ssh_host_part(host: &str) -> Result<&str> {
    let trimmed = host.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '@' || c == '/' || c == '\\')
    {
        bail!("Invalid or unsafe SSH host: '{trimmed}'");
    }
    Ok(trimmed)
}

fn validate_ssh_user_part(user: &str) -> Result<&str> {
    let trimmed = user.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '@' || c == '/' || c == '\\')
    {
        bail!("Invalid or unsafe SSH username: '{trimmed}'");
    }
    Ok(trimmed)
}

pub(crate) fn parse_ssh_target_and_port(host_or_url: &str) -> Result<(String, Option<String>)> {
    let trimmed = host_or_url.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        bail!("SSH target host or URL cannot be empty or contain control characters.");
    }
    if trimmed.starts_with('-') {
        bail!("Invalid SSH host or URL starting with '-': '{trimmed}'");
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("ssh://") {
        let rest = &trimmed["ssh://".len()..];
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        let (user, host_port) = match authority.rsplit_once('@') {
            Some((u, hp)) => (validate_ssh_user_part(u)?, hp),
            None => ("git", authority),
        };
        let (host, port) = if let Some(after_open) = host_port.strip_prefix('[') {
            let Some((bracketed_host, after_close)) = after_open.split_once(']') else {
                bail!("Unclosed IPv6 bracket in SSH target: '{trimmed}'");
            };
            let port = if let Some(p) = after_close.strip_prefix(':') {
                let port_num: u16 = p
                    .parse()
                    .map_err(|_| anyhow::anyhow!("Invalid SSH port '{p}' in '{trimmed}'"))?;
                if port_num == 0 {
                    bail!("SSH port must be between 1 and 65535");
                }
                Some(port_num.to_string())
            } else if after_close.is_empty() {
                None
            } else {
                bail!("Invalid host/port suffix '{after_close}' in '{trimmed}'");
            };
            (validate_ssh_host_part(bracketed_host)?, port)
        } else {
            match host_port.rsplit_once(':') {
                Some((h, p)) => {
                    let port_num: u16 = p
                        .parse()
                        .map_err(|_| anyhow::anyhow!("Invalid SSH port '{p}' in '{trimmed}'"))?;
                    if port_num == 0 {
                        bail!("SSH port must be between 1 and 65535");
                    }
                    (validate_ssh_host_part(h)?, Some(port_num.to_string()))
                }
                None => (validate_ssh_host_part(host_port)?, None),
            }
        };
        return Ok((format!("{user}@{host}"), port));
    }

    if !trimmed.contains("://")
        && let Some((lhs, _rhs)) = trimmed.split_once(':')
        && let Some((user, host)) = lhs.split_once('@')
        && !lhs.contains('/')
        && !lhs.contains('\\')
    {
        let user = validate_ssh_user_part(user)?;
        let host = validate_ssh_host_part(host)?;
        return Ok((format!("{user}@{host}"), None));
    }

    let stripped = if lower.starts_with("https://") {
        &trimmed["https://".len()..]
    } else if lower.starts_with("http://") {
        &trimmed["http://".len()..]
    } else {
        trimmed
    };
    let authority = stripped.split(['/', '?', '#']).next().unwrap_or("");
    let host_only = authority.rsplit('@').next().unwrap_or(authority);
    let host = host_only.split(':').next().unwrap_or("");
    let host = validate_ssh_host_part(host)?;
    Ok((format!("git@{host}"), None))
}

pub(crate) fn test_ssh_connection_impl(
    host_or_url: &str,
    private_key: Option<&Path>,
    accept_new_host_key: bool,
) -> Result<String> {
    let (target, port) = parse_ssh_target_and_port(host_or_url)?;

    let mut cmd = Command::new("ssh");
    cmd.stdin(Stdio::null())
        .arg("-T")
        .arg("-o")
        .arg("BatchMode=yes")
        .arg("-o")
        .arg("ConnectTimeout=8");
    if let Some(port_str) = port.as_deref() {
        cmd.arg("-p").arg(port_str);
    }
    if accept_new_host_key {
        cmd.arg("-o").arg("StrictHostKeyChecking=accept-new");
    }
    if let Some(key) = private_key {
        validate_ssh_key_path(key)?;
        cmd.arg("-i").arg(key).arg("-o").arg("IdentitiesOnly=yes");
    }
    cmd.arg("--").arg(&target);

    let output = cmd
        .output()
        .with_context(|| format!("Failed to execute ssh to {target}"))?;
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout).trim(),
        String::from_utf8_lossy(&output.stderr).trim()
    )
    .trim()
    .to_string();
    let lower = combined.to_lowercase();
    if output.status.success()
        || lower.contains("successfully authenticated")
        || lower.contains("welcome to gitlab")
        || lower.contains("authenticated via ssh")
        || lower.contains("logged in as")
        || (lower.contains("hi ") && lower.contains("does not provide shell access"))
    {
        Ok(if combined.is_empty() {
            format!("SSH connection to {target} succeeded!")
        } else {
            combined
        })
    } else {
        bail!("SSH connection to {target} failed: {combined}");
    }
}

impl GitEngine {
    pub fn list_ssh_key_metadata() -> Result<Vec<SshKeyMetadata>> {
        list_ssh_key_metadata()
    }

    pub fn generate_ssh_ed25519_key(
        name: &str,
        comment: &str,
        passphrase: &str,
    ) -> Result<SshKeyMetadata> {
        generate_ssh_ed25519_key(name, comment, passphrase)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_list_ssh_key_metadata_missing_or_nonkey_dir() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let missing = dir.path().join("nonexistent_ssh");
        assert!(
            list_ssh_key_metadata_in_dir(&missing)
                .expect("missing dir ok")
                .is_empty()
        );

        let ssh_dir = dir.path().join(".ssh");
        fs::create_dir_all(&ssh_dir).expect("mkdir");
        fs::write(ssh_dir.join("known_hosts"), "github.com ssh-ed25519 AAA\n").expect("kh");
        fs::write(ssh_dir.join("config"), "Host github.com\n  User git\n").expect("cfg");
        fs::write(ssh_dir.join("authorized_keys"), "ssh-ed25519 AAA\n").expect("ak");
        fs::write(ssh_dir.join("orphan.pub"), "ssh-ed25519 AAA orphan\n").expect("pub");

        assert!(
            list_ssh_key_metadata_in_dir(&ssh_dir)
                .expect("non-key dir ok")
                .is_empty()
        );
    }

    #[test]
    fn test_generate_ssh_ed25519_key_and_list_metadata() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let ssh_dir = dir.path().join(".ssh");

        let meta = generate_ssh_ed25519_key_in_dir(
            &ssh_dir,
            "id_ed25519_test",
            "dev@clevergit.test (work)",
            "",
        )
        .expect("generate ed25519");

        assert_eq!(meta.name, "id_ed25519_test");
        assert_eq!(meta.key_type, "ED25519");
        assert!(meta.public_key.starts_with("ssh-ed25519 "));
        assert!(meta.fingerprint.starts_with("SHA256:"));
        assert_eq!(meta.comment, "dev@clevergit.test (work)");
        assert!(!ssh_dir.join("config").exists());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&meta.private_path)
                .expect("meta")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        let listed = list_ssh_key_metadata_in_dir(&ssh_dir).expect("list");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "id_ed25519_test");
        assert_eq!(listed[0].fingerprint, meta.fingerprint);
        assert_eq!(listed[0].comment, "dev@clevergit.test (work)");
    }

    #[test]
    fn test_generate_ssh_ed25519_key_blocks_traversal_and_overwrite() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let ssh_dir = dir.path().join(".ssh");

        for bad in [
            "",
            "../evil",
            "a/b",
            "a\\b",
            "-oProxyCommand=id",
            "foo.pub",
            "a\0b",
            ".hidden",
            "config",
            "Config",
            "known_hosts",
            "known_hosts2",
            "authorized_keys",
            "authorized_keys2",
            "environment",
        ] {
            assert!(
                generate_ssh_ed25519_key_in_dir(&ssh_dir, bad, "c", "").is_err(),
                "expected invalid name '{bad}' to be rejected"
            );
        }

        generate_ssh_ed25519_key_in_dir(&ssh_dir, "id_ed25519_dup", "first", "").expect("first");
        assert!(
            generate_ssh_ed25519_key_in_dir(&ssh_dir, "id_ed25519_dup", "second", "").is_err(),
            "duplicate key generation must refuse overwrite"
        );
    }

    #[cfg(unix)]
    #[test]
    fn test_generate_ssh_ed25519_key_rejects_dangling_symlink() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let ssh_dir = dir.path().join(".ssh");
        fs::create_dir_all(&ssh_dir).expect("mkdir");

        let outside_target = dir.path().join("outside_secret_target");
        let dangling_link = ssh_dir.join("id_broken");
        std::os::unix::fs::symlink(&outside_target, &dangling_link).expect("symlink");

        let err = generate_ssh_ed25519_key_in_dir(&ssh_dir, "id_broken", "c", "")
            .expect_err("dangling symlink must be rejected");
        assert!(err.to_string().contains("already exists"));
        assert!(!outside_target.exists());
    }

    #[test]
    fn test_ssh_test_host_validation_rejects_flag_and_control_injection() {
        assert!(GitEngine::test_ssh_connection("-oProxyCommand=id", None, true).is_err());
        assert!(GitEngine::test_ssh_connection("git@github.com\nid", None, true).is_err());
        assert!(GitEngine::test_ssh_connection("ssh://git@-evil.com/u/r", None, true).is_err());

        for host in SUPPORTED_SSH_FORGE_HOSTS {
            let (target, port) = parse_ssh_target_and_port(host).expect("valid forge host");
            assert_eq!(target, format!("git@{host}"));
            assert_eq!(port, None);
        }

        let (target, port) =
            parse_ssh_target_and_port("ssh://git@codeberg.org:2222/org/repo.git")
                .expect("ssh url with port");
        assert_eq!(target, "git@codeberg.org");
        assert_eq!(port.as_deref(), Some("2222"));
    }

    #[test]
    fn test_parse_ssh_target_ipv6_scp_user_and_case_insensitive_scheme() {
        let (t1, p1) =
            parse_ssh_target_and_port("ssh://git@[::1]:2222/org/repo.git").expect("ipv6+port");
        assert_eq!(t1, "git@::1");
        assert_eq!(p1.as_deref(), Some("2222"));

        let (t2, p2) =
            parse_ssh_target_and_port("ssh://git@[::1]/org/repo.git").expect("ipv6 no port");
        assert_eq!(t2, "git@::1");
        assert_eq!(p2, None);

        let (t3, p3) =
            parse_ssh_target_and_port("alice@git.example.com:org/repo.git").expect("scp user");
        assert_eq!(t3, "alice@git.example.com");
        assert_eq!(p3, None);

        let (t4, p4) =
            parse_ssh_target_and_port("SSH://git@github.com:2222/org/repo.git").expect("SSH://");
        assert_eq!(t4, "git@github.com");
        assert_eq!(p4.as_deref(), Some("2222"));

        assert!(parse_ssh_target_and_port("ssh://git@[::1:2222/org/repo.git").is_err());
        assert!(parse_ssh_target_and_port("ssh://git@host:0/org/repo.git").is_err());
    }
}
