use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use cg_core::HostingProviderKind;
use regex::Regex;
use serde::{Deserialize, Serialize};

pub mod agents;
pub use agents::*;
pub mod clean_commits;
pub use clean_commits::*;
pub mod commit_ergonomics;
pub use commit_ergonomics::*;
pub mod history_query;
pub use history_query::*;
pub mod lfs_gerrit;
pub use lfs_gerrit::*;
pub mod monorepo;
pub use monorepo::*;
pub mod patch;
pub mod ssh_keys;
pub use ssh_keys::*;
pub mod stacks;
pub use stacks::*;
pub mod undo;
pub use undo::*;
pub mod workflows;
pub use workflows::*;

const DEFAULT_GIT_SSH_COMMAND: &str =
    "ssh -o BatchMode=yes -o StrictHostKeyChecking=accept-new -o ConnectTimeout=10";

pub fn shell_single_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

fn validate_ssh_key_path(key: &Path) -> Result<String> {
    let raw = key
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("SSH private key path is not valid UTF-8."))?;
    if raw.trim().is_empty() || raw.contains('\0') || raw.contains('\n') || raw.contains('\r') {
        bail!("SSH private key path contains invalid characters or is empty.");
    }
    if !key.is_file() {
        bail!("SSH private key file does not exist: {}", key.display());
    }
    Ok(raw.to_string())
}

fn build_git_ssh_command(private_key: Option<&Path>, accept_new_host_key: bool) -> Result<String> {
    let mut parts = vec![
        "ssh".to_string(),
        "-o".to_string(),
        "BatchMode=yes".to_string(),
        "-o".to_string(),
        "ConnectTimeout=10".to_string(),
    ];
    if accept_new_host_key {
        parts.push("-o".to_string());
        parts.push("StrictHostKeyChecking=accept-new".to_string());
    }
    if let Some(key) = private_key {
        let key_str = validate_ssh_key_path(key)?;
        parts.push("-i".to_string());
        parts.push(shell_single_quote(&key_str));
        parts.push("-o".to_string());
        parts.push("IdentitiesOnly=yes".to_string());
    }
    Ok(parts.join(" "))
}

pub fn validate_clone_url(url: &str) -> Result<String> {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.chars().any(char::is_control)
        || trimmed.contains("::")
    {
        bail!("Unsupported or unsafe repository URL: {}", trimmed);
    }

    let bytes = trimmed.as_bytes();
    let scheme_len = ["https://", "http://", "ssh://", "git://"]
        .iter()
        .find(|s| bytes.len() >= s.len() && bytes[..s.len()].eq_ignore_ascii_case(s.as_bytes()))
        .map(|s| s.len());

    if let Some(slen) = scheme_len {
        if trimmed.chars().any(char::is_whitespace) {
            bail!("Repository URL contains whitespace: {}", trimmed);
        }
        let after_scheme = &trimmed[slen..];
        let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
        let host = authority.rsplit('@').next().unwrap_or("");
        if host.is_empty() || host.starts_with('-') {
            bail!("Repository URL has missing or invalid host: {}", trimmed);
        }
        return Ok(trimmed.to_string());
    }

    if !trimmed.contains("://")
        && !trimmed.chars().any(char::is_whitespace)
        && let Some((lhs, rhs)) = trimmed.split_once(':')
    {
        let is_win_drive = lhs.len() == 1 && lhs.as_bytes()[0].is_ascii_alphabetic();
        if !rhs.is_empty()
            && !rhs.starts_with('\0')
            && !lhs.is_empty()
            && !lhs.contains('/')
            && !lhs.contains('\\')
            && !is_win_drive
        {
            let scp_ok = if let Some((user, host)) = lhs.split_once('@') {
                !user.is_empty() && !host.is_empty() && !host.starts_with('-')
            } else {
                lhs.contains('.') && !lhs.starts_with('-')
            };
            if scp_ok {
                return Ok(trimmed.to_string());
            }
        }
    }

    if Path::new(trimmed).is_dir() {
        return Ok(trimmed.to_string());
    }

    bail!("Unsupported or unsafe repository URL: {}", trimmed)
}

pub fn validate_ref_name(r: &str) -> Result<&str> {
    if r.is_empty()
        || r.trim().is_empty()
        || r.starts_with('-')
        || r.chars().any(|c| c.is_control() || c.is_whitespace())
        || r.contains("..")
        || r.contains(':')
        || r.contains('\\')
        || r.contains('?')
        || r.contains('*')
        || r.contains('[')
        || r.contains("//")
        || r.starts_with('/')
        || r.ends_with('/')
        || r.ends_with('.')
        || r.ends_with(".lock")
    {
        bail!("Invalid or unsafe Git ref/revision: {}", r);
    }
    Ok(r)
}

pub fn normalize_repo_rel_path(rel: &str) -> Result<PathBuf> {
    if rel.is_empty() || rel.trim().is_empty() || rel.chars().any(|c| c == '\0' || c.is_control()) {
        bail!("Invalid repository relative path: {}", rel);
    }
    let bytes = rel.as_bytes();
    if Path::new(rel).is_absolute()
        || rel.starts_with('/')
        || rel.starts_with('\\')
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
    {
        bail!("Absolute paths are not allowed inside repository: {}", rel);
    }

    let unified = rel.replace('\\', "/");
    let mut normalized = PathBuf::new();
    let mut seg_count = 0usize;
    for seg in unified.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            bail!("Parent traversal '..' is not allowed: {}", rel);
        }
        if seg.eq_ignore_ascii_case(".git") {
            bail!("Access to internal .git directory is forbidden: {}", rel);
        }
        normalized.push(seg);
        seg_count += 1;
    }
    if seg_count == 0 {
        bail!("Empty repository relative path: {}", rel);
    }
    Ok(normalized)
}

pub fn normalize_repo_rel_posix(rel: &str) -> Result<String> {
    let pb = normalize_repo_rel_path(rel)?;
    let parts: Vec<String> = pb
        .components()
        .filter_map(|c| match c {
            Component::Normal(os) => Some(os.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    if parts.is_empty() {
        bail!("Empty repository relative path: {}", rel);
    }
    Ok(parts.join("/"))
}

fn ensure_confined_non_dot_git(canonical_repo: &Path, resolved: &Path, rel: &str) -> Result<()> {
    if !resolved.starts_with(canonical_repo) || resolved == canonical_repo {
        bail!("Path escapes repository root: {}", rel);
    }
    let stripped = resolved
        .strip_prefix(canonical_repo)
        .map_err(|_| anyhow::anyhow!("Path escapes repository root: {}", rel))?;
    if stripped.components().any(|c| match c {
        Component::Normal(seg) => seg.to_string_lossy().eq_ignore_ascii_case(".git"),
        _ => false,
    }) {
        bail!("Access to internal .git directory is forbidden: {}", rel);
    }
    Ok(())
}

pub fn resolve_repo_subpath(repo: &Path, rel: &str) -> Result<PathBuf> {
    let normalized_rel = normalize_repo_rel_path(rel)?;
    let canonical_repo = fs::canonicalize(repo)
        .with_context(|| format!("Failed to canonicalize repository path {}", repo.display()))?;
    let candidate = canonical_repo.join(&normalized_rel);

    match fs::symlink_metadata(&candidate) {
        Ok(_) => {
            let canon = fs::canonicalize(&candidate).map_err(|_| {
                anyhow::anyhow!("Refusing broken or escaping symlink: {}", rel)
            })?;
            ensure_confined_non_dot_git(&canonical_repo, &canon, rel)?;
            Ok(canon)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let mut missing_rev = Vec::new();
            let mut probe = candidate.as_path();
            while fs::symlink_metadata(probe).is_err() {
                let Some(name) = probe.file_name() else {
                    bail!("Path escapes repository root: {}", rel);
                };
                missing_rev.push(name.to_os_string());
                let Some(parent) = probe.parent() else {
                    bail!("Path escapes repository root: {}", rel);
                };
                probe = parent;
            }
            let canon_anc = fs::canonicalize(probe).map_err(|_| {
                anyhow::anyhow!("Refusing broken or escaping parent symlink: {}", rel)
            })?;
            if !canon_anc.starts_with(&canonical_repo) {
                bail!("Path parent escapes repository root: {}", rel);
            }
            let mut result = canon_anc;
            for comp in missing_rev.into_iter().rev() {
                result.push(comp);
            }
            ensure_confined_non_dot_git(&canonical_repo, &result, rel)?;
            Ok(result)
        }
        Err(e) => Err(anyhow::anyhow!("Failed to inspect path '{}': {e}", rel)),
    }
}

/// Resolve a repository-relative path by canonicalizing its parent directory (rejecting `..`,
/// absolute paths, `.git`, and escaping/broken parent symlinks) while joining the final leaf
/// `file_name` WITHOUT following a leaf symlink.
pub fn resolve_repo_leaf_no_follow(repo: &Path, rel_path: &str) -> Result<PathBuf> {
    let normalized_rel = normalize_repo_rel_path(rel_path)?;
    let canonical_repo = fs::canonicalize(repo)
        .with_context(|| format!("Failed to canonicalize repository path {}", repo.display()))?;
    let file_name = normalized_rel
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("Invalid repository relative path: {rel_path}"))?;
    let leaf_path = if let Some(parent_rel) = normalized_rel
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
    {
        let parent_posix = parent_rel
            .components()
            .filter_map(|c| match c {
                Component::Normal(os) => Some(os.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("/");
        let resolved_parent = resolve_repo_subpath(repo, &parent_posix)?;
        resolved_parent.join(file_name)
    } else {
        canonical_repo.join(file_name)
    };
    ensure_confined_non_dot_git(&canonical_repo, &leaf_path, rel_path)?;
    Ok(leaf_path)
}

pub fn redact_secrets(text: &str, extra_secrets: &[&str]) -> String {
    static HTTP_CREDS_RE: OnceLock<Regex> = OnceLock::new();
    static SSH_CREDS_RE: OnceLock<Regex> = OnceLock::new();
    static AUTH_HDR_RE: OnceLock<Regex> = OnceLock::new();

    let http_re = HTTP_CREDS_RE
        .get_or_init(|| Regex::new(r#"(?i)(https?://)([^/\s@'"]+)@"#).expect("valid http creds regex"));
    let ssh_re = SSH_CREDS_RE.get_or_init(|| {
        Regex::new(r#"(?i)((?:ssh|git)://)([^/\s:@'"]+):([^@\s'"]+)@"#)
            .expect("valid ssh creds regex")
    });
    let auth_re = AUTH_HDR_RE.get_or_init(|| {
        Regex::new(r#"(?i)(authorization:\s*(?:bearer|basic)\s+)[^\s\r\n'"]+"#)
            .expect("valid auth header regex")
    });

    let mut out = http_re.replace_all(text, "${1}[REDACTED]@").into_owned();
    out = ssh_re.replace_all(&out, "${1}[REDACTED]@").into_owned();
    out = auth_re.replace_all(&out, "${1}[REDACTED]").into_owned();

    let mut secrets_owned: Vec<String> = Vec::new();
    for &s in extra_secrets {
        let t = s.trim();
        if t.is_empty() {
            continue;
        }
        secrets_owned.push(t.to_string());
        let enc = GitEngine::url_encode_cred(t);
        if enc != t {
            secrets_owned.push(enc);
        }
    }
    secrets_owned.sort_by_key(|b| std::cmp::Reverse(b.len()));
    secrets_owned.dedup();
    for s in &secrets_owned {
        out = out.replace(s, "[REDACTED]");
    }
    out
}

struct EphemeralAskpass {
    script_path: PathBuf,
}

#[cfg(test)]
std::thread_local! {
    static TEST_ASKPASS_DIR: std::cell::RefCell<Option<PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
struct ScopedTestAskpassDir {
    prev: Option<PathBuf>,
}

#[cfg(test)]
impl ScopedTestAskpassDir {
    fn enter(dir: &Path) -> Self {
        let prev = TEST_ASKPASS_DIR.with(|slot| slot.borrow_mut().replace(dir.to_path_buf()));
        Self { prev }
    }
}

#[cfg(test)]
impl Drop for ScopedTestAskpassDir {
    fn drop(&mut self) {
        let prev = self.prev.take();
        TEST_ASKPASS_DIR.with(|slot| {
            *slot.borrow_mut() = prev;
        });
    }
}

impl EphemeralAskpass {
    fn create() -> Result<Self> {
        #[cfg(test)]
        if let Some(custom_dir) = TEST_ASKPASS_DIR.with(|slot| slot.borrow().clone()) {
            return Self::create_in_dir(&custom_dir);
        }
        Self::create_in_dir(&std::env::temp_dir())
    }

    fn create_in_dir(tmp_dir: &Path) -> Result<Self> {
        static ASKPASS_SEQ: AtomicU64 = AtomicU64::new(0);
        let pid = std::process::id();

        for _ in 0..32 {
            let seq = ASKPASS_SEQ.fetch_add(1, Ordering::Relaxed);
            #[cfg(unix)]
            let candidate = tmp_dir.join(format!("clevergit-askpass-{pid}-{seq}.sh"));
            #[cfg(windows)]
            let candidate = tmp_dir.join(format!("clevergit-askpass-{pid}-{seq}.cmd"));

            let open_res = {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .mode(0o700)
                        .open(&candidate)
                }
                #[cfg(windows)]
                {
                    fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&candidate)
                }
            };

            match open_res {
                Ok(mut file) => {
                    #[cfg(unix)]
                    let script = concat!(
                        "#!/bin/sh\n",
                        "if [ -n \"$CLEVERGIT_ASKPASS_HOST\" ]; then\n",
                        "  p_low=$(printf '%s' \"$1\" | tr '[:upper:]' '[:lower:]')\n",
                        "  h_low=$(printf '%s' \"$CLEVERGIT_ASKPASS_HOST\" | tr '[:upper:]' '[:lower:]')\n",
                        "  case \"$p_low\" in\n",
                        "    *\"'https://\"*\"'\"*) u_part=${p_low#*\\'https://} ;;\n",
                        "    *\"'http://\"*\"'\"*) u_part=${p_low#*\\'http://} ;;\n",
                        "    *) u_part=\"\" ;;\n",
                        "  esac\n",
                        "  if [ -n \"$u_part\" ]; then\n",
                        "    u_part=${u_part%%\\'*}\n",
                        "    u_auth=${u_part%%/*}\n",
                        "    u_host=${u_auth#*@}\n",
                        "    if [ \"$u_host\" != \"$h_low\" ]; then\n",
                        "      exit 1\n",
                        "    fi\n",
                        "  fi\n",
                        "fi\n",
                        "case \"$1\" in\n",
                        "  [Uu]sername*) printf '%s\\n' \"$CLEVERGIT_ASKPASS_USER\" ;;\n",
                        "  *) printf '%s\\n' \"$CLEVERGIT_ASKPASS_SECRET\" ;;\n",
                        "esac\n",
                    );
                    #[cfg(windows)]
                    let script = concat!(
                        "@echo off\r\n",
                        "setlocal EnableExtensions EnableDelayedExpansion\r\n",
                        "set \"CG_PROMPT=%~1\"\r\n",
                        "if not \"!CLEVERGIT_ASKPASS_HOST!\"==\"\" (\r\n",
                        "    if not \"!CG_PROMPT:'http=!\"==\"!CG_PROMPT!\" (\r\n",
                        "        call set \"CG_CHECK=%%CG_PROMPT:!CLEVERGIT_ASKPASS_HOST!=%%\"\r\n",
                        "        if \"!CG_CHECK!\"==\"!CG_PROMPT!\" exit /b 1\r\n",
                        "    )\r\n",
                        ")\r\n",
                        "if /I \"!CG_PROMPT:~0,8!\"==\"Username\" (\r\n",
                        "    echo(!CLEVERGIT_ASKPASS_USER!\r\n",
                        ") else (\r\n",
                        "    echo(!CLEVERGIT_ASKPASS_SECRET!\r\n",
                        ")\r\n",
                    );
                    if let Err(err) = file.write_all(script.as_bytes()).and_then(|_| file.flush()) {
                        let _ = fs::remove_file(&candidate);
                        return Err(err.into());
                    }
                    return Ok(Self {
                        script_path: candidate,
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        bail!("Failed to create unique ephemeral GIT_ASKPASS helper script")
    }

    #[cfg(test)]
    fn script_path(&self) -> &Path {
        &self.script_path
    }

    #[cfg(test)]
    fn env_pairs(&self, username: &str, secret: &str) -> Vec<(String, String)> {
        self.env_pairs_for_host(username, secret, None)
    }

    fn env_pairs_for_host(
        &self,
        username: &str,
        secret: &str,
        expected_host: Option<&str>,
    ) -> Vec<(String, String)> {
        let mut pairs = vec![
            (
                "GIT_ASKPASS".to_string(),
                self.script_path.to_string_lossy().into_owned(),
            ),
            ("SSH_ASKPASS".to_string(), "echo".to_string()),
            ("SSH_ASKPASS_REQUIRE".to_string(), "never".to_string()),
            ("GIT_TERMINAL_PROMPT".to_string(), "0".to_string()),
            ("GCM_INTERACTIVE".to_string(), "never".to_string()),
            ("GIT_CONFIG_COUNT".to_string(), "1".to_string()),
            (
                "GIT_CONFIG_KEY_0".to_string(),
                "credential.helper".to_string(),
            ),
            ("GIT_CONFIG_VALUE_0".to_string(), String::new()),
            ("CLEVERGIT_ASKPASS_USER".to_string(), username.to_string()),
            ("CLEVERGIT_ASKPASS_SECRET".to_string(), secret.to_string()),
        ];
        if let Some(host) = expected_host.map(str::trim).filter(|h| !h.is_empty()) {
            pairs.push(("CLEVERGIT_ASKPASS_HOST".to_string(), host.to_string()));
        }
        pairs
    }
}

impl Drop for EphemeralAskpass {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.script_path);
    }
}

#[derive(Default)]
struct RunGitOptions<'a> {
    stdin_data: Option<&'a str>,
    extra_env: Vec<(String, String)>,
    extra_secrets: Vec<&'a str>,
}

/// Authentication method for `GitEngine::clone_repository`.
#[derive(Clone)]
pub enum CloneAuth {
    Anonymous,
    StoredToken {
        kind: HostingProviderKind,
        username: String,
        token: String,
    },
    UsernamePassword {
        username: String,
        password: String,
    },
    Ssh {
        private_key_path: Option<PathBuf>,
        accept_new_host_key: bool,
    },
}

impl std::fmt::Debug for CloneAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Anonymous => f.write_str("Anonymous"),
            Self::StoredToken {
                kind,
                username,
                token: _,
            } => f
                .debug_struct("StoredToken")
                .field("kind", kind)
                .field("username", username)
                .field("token", &"[REDACTED]")
                .finish(),
            Self::UsernamePassword {
                username,
                password: _,
            } => f
                .debug_struct("UsernamePassword")
                .field("username", username)
                .field("password", &"[REDACTED]")
                .finish(),
            Self::Ssh {
                private_key_path,
                accept_new_host_key,
            } => f
                .debug_struct("Ssh")
                .field("private_key_path", private_key_path)
                .field("accept_new_host_key", accept_new_host_key)
                .finish(),
        }
    }
}

/// Options for `GitEngine::clone_repository`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CloneOptions {
    pub recurse_submodules: bool,
    pub branch: Option<String>,
    pub shallow_depth: Option<u32>,
    #[serde(default)]
    pub partial_clone_blobless: bool,
    #[serde(default)]
    pub sparse_cone: bool,
}

/// Record of an executed Git command for the Output Console (`dlgSgOutput`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitCommandRecord {
    pub timestamp: String,
    pub command_line: String,
    pub duration_ms: u128,
    pub exit_code: i32,
    pub stdout_preview: String,
    pub stderr_preview: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActiveGitOperation {
    None,
    Merging,
    Rebasing,
    CherryPicking,
    Reverting,
    Bisecting,
}

impl ActiveGitOperation {
    pub fn label(&self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Merging => Some("MERGING"),
            Self::Rebasing => Some("REBASING"),
            Self::CherryPicking => Some("CHERRY-PICKING"),
            Self::Reverting => Some("REVERTING"),
            Self::Bisecting => Some("BISECTING"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileChangeKind {
    Modified,
    Added,
    Deleted,
    Renamed,
    Copied,
    Untracked,
    Ignored,
    Conflicted,
    Clean,
}

impl FileChangeKind {
    pub fn badge(&self) -> &'static str {
        match self {
            Self::Modified => "M",
            Self::Added => "A",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::Copied => "C",
            Self::Untracked => "?",
            Self::Ignored => "!",
            Self::Conflicted => "U",
            Self::Clean => " ",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileStatusEntry {
    pub path: String,
    pub orig_path: Option<String>,
    pub index_status: FileChangeKind,
    pub worktree_status: FileChangeKind,
    pub is_conflicted: bool,
    pub is_submodule: bool,
}

impl FileStatusEntry {
    pub fn is_staged(&self) -> bool {
        !matches!(
            self.index_status,
            FileChangeKind::Clean | FileChangeKind::Untracked | FileChangeKind::Ignored
        )
    }

    pub fn is_unstaged(&self) -> bool {
        !matches!(self.worktree_status, FileChangeKind::Clean | FileChangeKind::Ignored)
    }

    pub fn is_unchanged(&self) -> bool {
        self.index_status == FileChangeKind::Clean
            && self.worktree_status == FileChangeKind::Clean
            && !self.is_conflicted
    }

    pub fn file_name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }

    pub fn relative_dir(&self) -> &str {
        match self.path.rsplit_once('/') {
            Some((dir, _)) => dir,
            None => "",
        }
    }

    pub fn worktree_state_label(&self) -> &'static str {
        if self.is_conflicted {
            return "Conflicted";
        }
        match self.worktree_status {
            FileChangeKind::Modified => "Modified",
            FileChangeKind::Added => "Added",
            FileChangeKind::Deleted => "Missing",
            FileChangeKind::Renamed => "Renamed",
            FileChangeKind::Copied => "Copied",
            FileChangeKind::Untracked => "Untracked",
            FileChangeKind::Ignored => "Ignored",
            FileChangeKind::Conflicted => "Conflicted",
            FileChangeKind::Clean => "Unchanged",
        }
    }

    pub fn staged_state_label(&self) -> &'static str {
        match self.index_status {
            FileChangeKind::Modified => "Staged",
            FileChangeKind::Added => "Added",
            FileChangeKind::Deleted => "Removed",
            FileChangeKind::Renamed => "Renamed",
            FileChangeKind::Copied => "Copied",
            FileChangeKind::Conflicted => "Conflicted",
            _ => "Staged",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum EolKind {
    #[default]
    Lf,
    Crlf,
    Mixed,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FileContent {
    pub text: String,
    pub raw_bytes: Vec<u8>,
    pub is_binary: bool,
    pub is_truncated: bool,
    pub byte_len: usize,
    pub eol: EolKind,
    pub has_trailing_newline: bool,
    #[serde(default)]
    pub exists: bool,
}

impl FileContent {
    pub const MAX_DIFF_BYTES: usize = 200 * 1024;
    pub const MAX_DIFF_LINES: usize = 3_000;
    pub const MAX_BINARY_BYTES: usize = 2 * 1024 * 1024;

    pub fn empty_missing() -> Self {
        Self::default()
    }

    pub fn from_bytes(bytes: Vec<u8>, exists: bool) -> Self {
        let byte_len = bytes.len();
        let is_binary = bytes.iter().take(8_192).any(|&b| b == 0);
        if is_binary {
            let is_truncated = bytes.len() > Self::MAX_BINARY_BYTES;
            let raw_bytes = if is_truncated {
                bytes[..Self::MAX_BINARY_BYTES].to_vec()
            } else {
                bytes
            };
            return Self {
                text: String::new(),
                raw_bytes,
                is_binary: true,
                is_truncated,
                byte_len,
                eol: EolKind::Lf,
                has_trailing_newline: false,
                exists,
            };
        }

        let has_trailing_newline = bytes.ends_with(b"\n");
        let has_crlf = bytes.windows(2).any(|w| w == b"\r\n");
        let has_bare_lf = bytes
            .iter()
            .enumerate()
            .any(|(i, &b)| b == b'\n' && (i == 0 || bytes[i - 1] != b'\r'));
        let eol = match (has_crlf, has_bare_lf) {
            (true, true) => EolKind::Mixed,
            (true, false) => EolKind::Crlf,
            _ => EolKind::Lf,
        };

        let mut is_truncated = false;
        let mut decoded = String::from_utf8_lossy(&bytes).into_owned();
        if decoded.len() > Self::MAX_DIFF_BYTES {
            let mut cut = Self::MAX_DIFF_BYTES;
            while cut > 0 && !decoded.is_char_boundary(cut) {
                cut -= 1;
            }
            decoded.truncate(cut);
            is_truncated = true;
        }
        let mut line_count = 0usize;
        for (idx, ch) in decoded.char_indices() {
            if ch == '\n' {
                line_count += 1;
                if line_count >= Self::MAX_DIFF_LINES && idx + 1 < decoded.len() {
                    decoded.truncate(idx + 1);
                    is_truncated = true;
                    break;
                }
            }
        }

        let raw_bytes = if bytes.len() > Self::MAX_DIFF_BYTES {
            bytes[..Self::MAX_DIFF_BYTES].to_vec()
        } else {
            bytes
        };

        Self {
            text: decoded,
            raw_bytes,
            is_binary: false,
            is_truncated,
            byte_len,
            eol,
            has_trailing_newline,
            exists,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RefBadgeKind {
    HeadBranch,
    LocalBranch,
    RemoteBranch,
    Tag,
    Stash,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommitRefBadge {
    pub name: String,
    pub full_ref: String,
    pub kind: RefBadgeKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommitNode {
    pub oid: String,
    pub short_oid: String,
    pub parents: Vec<String>,
    pub author_name: String,
    pub author_email: String,
    pub timestamp: i64,
    pub date_relative: String,
    pub subject: String,
    pub body: String,
    pub refs: Vec<CommitRefBadge>,
    pub is_head: bool,
    pub is_unpushed: bool,
    pub is_signed: bool,
}

impl CommitNode {
    pub fn author_initials(&self) -> String {
        let mut initials = String::new();
        for part in self.author_name.split_whitespace().take(2) {
            if let Some(ch) = part.chars().next() {
                initials.push(ch.to_ascii_uppercase());
            }
        }
        if initials.is_empty() {
            "CG".to_string()
        } else {
            initials
        }
    }

    pub fn formatted_timestamp(&self) -> String {
        use chrono::{Local, TimeZone};
        if let Some(dt) = Local.timestamp_opt(self.timestamp, 0).single() {
            let today = Local::now().date_naive();
            let commit_date = dt.date_naive();
            if commit_date == today {
                format!("Today {}", dt.format("%I:%M %p"))
            } else if commit_date.succ_opt() == Some(today) {
                format!("Yesterday {}", dt.format("%I:%M %p"))
            } else {
                dt.format("%m/%d/%Y %I:%M %p").to_string()
            }
        } else {
            self.date_relative.clone()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommitFileDelta {
    pub status: String,
    pub path: String,
    #[serde(default)]
    pub orig_path: Option<String>,
    pub additions: usize,
    pub deletions: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BranchInfo {
    pub name: String,
    pub full_ref: String,
    pub is_current: bool,
    pub is_remote: bool,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub head_oid: String,
    pub last_subject: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagInfo {
    pub name: String,
    pub oid: String,
    pub subject: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteInfo {
    pub name: String,
    pub fetch_url: String,
    pub push_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StashEntry {
    pub index: usize,
    pub selector: String, // e.g., stash@{0}
    pub branch: String,
    pub message: String,
    pub oid: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubmoduleEntry {
    pub path: String,
    pub oid: String,
    pub status_prefix: char,
    pub describe: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorktreeEntry {
    pub path: String,
    pub head_oid: String,
    pub branch: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResetMode {
    Soft,
    Mixed,
    Hard,
}

impl ResetMode {
    pub fn flag(&self) -> &'static str {
        match self {
            Self::Soft => "--soft",
            Self::Mixed => "--mixed",
            Self::Hard => "--hard",
        }
    }
}

/// Lightweight summary of a repository's branch, dirty count, ahead/behind, and existence.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepoQuickStatus {
    pub head_branch: String,
    pub dirty_count: usize,
    pub ahead: usize,
    pub behind: usize,
    pub is_missing: bool,
}

/// Complete snapshot of a repository's Working Tree, Index, Directories, Branches, Tags, Stashes, and Commit Log.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RepositorySnapshot {
    pub root_path: PathBuf,
    pub head_branch: String,
    pub head_oid: String,
    #[serde(default)]
    pub is_detached_head: bool,
    pub upstream_branch: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub active_operation: Option<ActiveGitOperation>,
    #[serde(default)]
    pub active_operation_detail: Option<String>,
    pub files: Vec<FileStatusEntry>,
    pub directories: Vec<String>,
    pub commits: Vec<CommitNode>,
    pub branches_local: Vec<BranchInfo>,
    pub branches_remote: Vec<BranchInfo>,
    pub tags: Vec<TagInfo>,
    pub remotes: Vec<RemoteInfo>,
    pub stashes: Vec<StashEntry>,
    pub submodules: Vec<SubmoduleEntry>,
    pub worktrees: Vec<WorktreeEntry>,
    #[serde(default)]
    pub lfs_status: LfsRepoStatus,
    #[serde(default)]
    pub gerrit_remote: Option<GerritRemoteInfo>,
    #[serde(default)]
    pub bugtraq_rules: Vec<cg_core::BugtraqRule>,
    #[serde(default)]
    pub commit_touched_files: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub submodule_files: Vec<SubmoduleFileEntry>,
}

impl RepositorySnapshot {
    pub fn staged_count(&self) -> usize {
        self.files.iter().filter(|f| f.is_staged()).count()
    }

    pub fn modified_count(&self) -> usize {
        self.files
            .iter()
            .filter(|f| f.is_unstaged() && f.worktree_status != FileChangeKind::Untracked)
            .count()
    }

    pub fn untracked_count(&self) -> usize {
        self.files
            .iter()
            .filter(|f| f.worktree_status == FileChangeKind::Untracked)
            .count()
    }

    pub fn conflicted_count(&self) -> usize {
        self.files.iter().filter(|f| f.is_conflicted).count()
    }

    pub fn unchanged_count(&self) -> usize {
        self.files.iter().filter(|f| f.is_unchanged()).count()
    }
}

pub struct GitEngine {
    git_executable: PathBuf,
    pub command_log: Vec<GitCommandRecord>,
}

impl Default for GitEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl GitEngine {
    pub(crate) fn resolve_git_executable(env_val: Option<std::ffi::OsString>) -> PathBuf {
        env_val
            .filter(|v| !v.to_string_lossy().trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("git"))
    }

    pub fn new() -> Self {
        let git_executable = Self::resolve_git_executable(std::env::var_os("CLEVERGIT_GIT_BIN"));
        Self {
            git_executable,
            command_log: Vec::new(),
        }
    }

    pub fn git_executable(&self) -> &Path {
        &self.git_executable
    }

    fn run_git_raw(
        &mut self,
        repo: &Path,
        args: &[&str],
        opts: RunGitOptions<'_>,
    ) -> Result<Vec<u8>> {
        if !repo.is_dir() {
            bail!("Repository directory does not exist: {}", repo.display());
        }
        let safe_cmd_line = redact_secrets(&args.join(" "), &opts.extra_secrets);
        let start = Instant::now();

        let mut cmd = Command::new(&self.git_executable);
        cmd.current_dir(repo)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never")
            .env("GIT_ASKPASS", "echo")
            .env("SSH_ASKPASS", "echo")
            .env("SSH_ASKPASS_REQUIRE", "never")
            .env("GIT_SSH_COMMAND", DEFAULT_GIT_SSH_COMMAND)
            .env("LC_ALL", "C")
            .env("GIT_EDITOR", "true");

        for (k, v) in &opts.extra_env {
            cmd.env(k, v);
        }
        cmd.args(args);

        let output = if let Some(stdin_data) = opts.stdin_data {
            let mut child = cmd
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| {
                    anyhow::anyhow!(
                        "Failed to spawn git {}: {}",
                        safe_cmd_line,
                        redact_secrets(&e.to_string(), &opts.extra_secrets)
                    )
                })?;
            if let Some(mut stdin) = child.stdin.take() {
                let bytes = stdin_data.as_bytes();
                std::thread::scope(|s| {
                    s.spawn(move || {
                        // Ignore EPIPE so wait_with_output() can report the actual git stderr message
                        let _ = stdin.write_all(bytes);
                    });
                    child.wait_with_output()
                })
                .map_err(|e| {
                    anyhow::anyhow!(
                        "Failed waiting on git {}: {}",
                        safe_cmd_line,
                        redact_secrets(&e.to_string(), &opts.extra_secrets)
                    )
                })?
            } else {
                child.wait_with_output().map_err(|e| {
                    anyhow::anyhow!(
                        "Failed waiting on git {}: {}",
                        safe_cmd_line,
                        redact_secrets(&e.to_string(), &opts.extra_secrets)
                    )
                })?
            }
        } else {
            cmd.stdin(Stdio::null()).output().map_err(|e| {
                anyhow::anyhow!(
                    "Failed to execute git {}: {}",
                    safe_cmd_line,
                    redact_secrets(&e.to_string(), &opts.extra_secrets)
                )
            })?
        };

        let duration_ms = start.elapsed().as_millis();
        let raw_stdout_preview = String::from_utf8_lossy(&output.stdout).replace('\0', " ");
        let raw_stderr = String::from_utf8_lossy(&output.stderr).to_string();
        let stdout_preview_redacted = redact_secrets(&raw_stdout_preview, &opts.extra_secrets);
        let stderr = redact_secrets(&raw_stderr, &opts.extra_secrets);
        let code = output.status.code().unwrap_or(-1);

        self.command_log.push(GitCommandRecord {
            timestamp: chrono::Local::now().format("%H:%M:%S").to_string(),
            command_line: format!("git {safe_cmd_line}"),
            duration_ms,
            exit_code: code,
            stdout_preview: stdout_preview_redacted
                .lines()
                .take(6)
                .collect::<Vec<_>>()
                .join("\n"),
            stderr_preview: stderr.lines().take(6).collect::<Vec<_>>().join("\n"),
        });
        if self.command_log.len() > 250 {
            self.command_log.remove(0);
        }

        if !output.status.success() {
            bail!(
                "git {} exited with {}: {}",
                safe_cmd_line,
                code,
                stderr.trim()
            );
        }
        Ok(output.stdout)
    }

    fn run_git_internal(
        &mut self,
        repo: &Path,
        args: &[&str],
        opts: RunGitOptions<'_>,
    ) -> Result<String> {
        let bytes = self.run_git_raw(repo, args, opts)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub fn run_git_bytes(&mut self, repo: &Path, args: &[&str]) -> Result<Vec<u8>> {
        self.run_git_raw(repo, args, RunGitOptions::default())
    }

    pub fn run_git(&mut self, repo: &Path, args: &[&str]) -> Result<String> {
        self.run_git_internal(repo, args, RunGitOptions::default())
    }

    pub fn run_git_with_stdin(&mut self, repo: &Path, args: &[&str], stdin_data: &str) -> Result<String> {
        self.run_git_internal(
            repo,
            args,
            RunGitOptions {
                stdin_data: Some(stdin_data),
                ..Default::default()
            },
        )
    }

    /// Execute a read-only git query strictly in-memory without logging to `command_log`
    /// or redacting `stdout` (used only internally to rewrite legacy embedded-credential URLs).
    pub(crate) fn read_git_stdout_unlogged(&self, repo: &Path, args: &[&str]) -> Option<String> {
        if !repo.is_dir() {
            return None;
        }
        let output = Command::new(&self.git_executable)
            .current_dir(repo)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never")
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .args(args)
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    /// Read a repository's remote fetch URL without logging to `command_log`
    /// or exposing embedded URL credentials.
    pub fn remote_fetch_url(&self, repo: &Path, remote: &str) -> Option<String> {
        let url = self.read_git_stdout_unlogged(repo, &["remote", "get-url", remote])?;
        let (clean, _) = Self::strip_url_credentials(&url);
        let trimmed = clean.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }

    pub(crate) fn resolve_git_dir(repo: &Path) -> PathBuf {
        let git_bin = Self::resolve_git_executable(std::env::var_os("CLEVERGIT_GIT_BIN"));
        if let Ok(output) = Command::new(git_bin)
            .current_dir(repo)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never")
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .args(["rev-parse", "--git-dir"])
            .output()
            && output.status.success()
        {
            let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !raw.is_empty() {
                let p = PathBuf::from(raw);
                return if p.is_relative() { repo.join(p) } else { p };
            }
        }
        repo.join(".git")
    }

    /// Detect ongoing merge/rebase/cherry-pick/bisect state inside the resolved git dir (worktree-safe).
    pub fn detect_active_operation(repo: &Path) -> ActiveGitOperation {
        let git_dir = Self::resolve_git_dir(repo);
        if git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists() {
            ActiveGitOperation::Rebasing
        } else if git_dir.join("MERGE_HEAD").exists() {
            ActiveGitOperation::Merging
        } else if git_dir.join("CHERRY_PICK_HEAD").exists() {
            ActiveGitOperation::CherryPicking
        } else if git_dir.join("REVERT_HEAD").exists() {
            ActiveGitOperation::Reverting
        } else if git_dir.join("BISECT_LOG").exists() {
            ActiveGitOperation::Bisecting
        } else {
            ActiveGitOperation::None
        }
    }

    fn parse_upstream_track(track: &str) -> (usize, usize) {
        let inner = track.trim().trim_start_matches('[').trim_end_matches(']');
        let mut ahead = 0usize;
        let mut behind = 0usize;
        for part in inner.split(',') {
            let p = part.trim();
            if let Some(a) = p.strip_prefix("ahead ") {
                ahead = a.trim().parse().unwrap_or(0);
            } else if let Some(b) = p.strip_prefix("behind ") {
                behind = b.trim().parse().unwrap_or(0);
            }
        }
        (ahead, behind)
    }

    /// Read lightweight branch, dirty count, and ahead/behind status using a single `git status --porcelain=v2`.
    pub fn load_repo_quick_status(&mut self, repo: &Path) -> RepoQuickStatus {
        if !repo.is_dir() {
            return RepoQuickStatus {
                is_missing: true,
                ..Default::default()
            };
        }
        let mut quick = RepoQuickStatus::default();
        let Ok(bytes) = self.run_git_bytes(
            repo,
            &[
                "--no-optional-locks",
                "-c",
                "core.quotePath=false",
                "status",
                "--porcelain=v2",
                "--branch",
                "-z",
                "-uall",
            ],
        ) else {
            return quick;
        };
        let mut records = bytes
            .split(|&b| b == 0)
            .map(|b| String::from_utf8_lossy(b).into_owned());
        while let Some(rec) = records.next() {
            if let Some(rest) = rec.strip_prefix("# branch.head ") {
                quick.head_branch = rest.trim().to_string();
            } else if let Some(rest) = rec.strip_prefix("# branch.ab ") {
                for part in rest.split_whitespace() {
                    if let Some(a) = part.strip_prefix('+') {
                        quick.ahead = a.parse().unwrap_or(0);
                    } else if let Some(b) = part.strip_prefix('-') {
                        quick.behind = b.parse().unwrap_or(0);
                    }
                }
            } else if rec.starts_with("2 ") {
                quick.dirty_count += 1;
                let _ = records.next();
            } else if rec.starts_with("1 ") || rec.starts_with("u ") || rec.starts_with("? ") {
                quick.dirty_count += 1;
            }
        }
        quick
    }

    /// Scan a full repository snapshot (Status, Branches, Tags, Remotes, Stashes, Submodules, Worktrees, Commit Graph).
    pub fn load_snapshot(&mut self, repo: &Path, max_commits: usize) -> Result<RepositorySnapshot> {
        if !repo.is_dir() {
            bail!("Repository path not found: {}", repo.display());
        }
        let mut snap = RepositorySnapshot {
            root_path: repo.to_path_buf(),
            active_operation: Some(Self::detect_active_operation(repo)),
            active_operation_detail: Self::detect_active_operation_detail(repo),
            ..Default::default()
        };

        // 1. Parse `git --no-optional-locks -c core.quotePath=false status --porcelain=v2 --branch -z -uall`
        if let Ok(status_bytes) = self.run_git_bytes(
            repo,
            &[
                "--no-optional-locks",
                "-c",
                "core.quotePath=false",
                "status",
                "--porcelain=v2",
                "--branch",
                "-z",
                "-uall",
            ],
        ) {
            let mut records = status_bytes
                .split(|&b| b == 0)
                .map(|b| String::from_utf8_lossy(b).into_owned());
            while let Some(rec) = records.next() {
                if rec.is_empty() {
                    continue;
                }
                if let Some(rest) = rec.strip_prefix("# branch.head ") {
                    let head = rest.trim();
                    if head == "(detached)" {
                        snap.is_detached_head = true;
                        snap.head_branch = "(detached)".to_string();
                    } else {
                        snap.is_detached_head = false;
                        snap.head_branch = head.to_string();
                    }
                } else if let Some(rest) = rec.strip_prefix("# branch.oid ") {
                    snap.head_oid = rest.trim().to_string();
                } else if let Some(rest) = rec.strip_prefix("# branch.upstream ") {
                    snap.upstream_branch = Some(rest.trim().to_string());
                } else if let Some(rest) = rec.strip_prefix("# branch.ab ") {
                    for part in rest.split_whitespace() {
                        if let Some(a) = part.strip_prefix('+') {
                            snap.ahead = a.parse().unwrap_or(0);
                        } else if let Some(b) = part.strip_prefix('-') {
                            snap.behind = b.parse().unwrap_or(0);
                        }
                    }
                } else if let Some(rest) = rec.strip_prefix("1 ") {
                    // Ordinary changed entry: 1 <XY> <sub> <mH> <mI> <mW> <hH> <hI> <path>
                    let mut parts = rest.splitn(8, ' ');
                    let xy = parts.next().unwrap_or("..");
                    let sub = parts.next().unwrap_or("N...");
                    let path = parts.nth(5).unwrap_or("").to_string();
                    let (idx, wt) = Self::parse_xy(xy);
                    snap.files.push(FileStatusEntry {
                        path,
                        orig_path: None,
                        index_status: idx,
                        worktree_status: wt,
                        is_conflicted: false,
                        is_submodule: sub.starts_with('S'),
                    });
                } else if let Some(rest) = rec.strip_prefix("2 ") {
                    // Renamed/copied entry under -z: 2 <XY> <sub> <mH> <mI> <mW> <hH> <hI> <X><score> <path>\0<origPath>\0
                    let mut parts = rest.splitn(9, ' ');
                    let xy = parts.next().unwrap_or("..");
                    let sub = parts.next().unwrap_or("N...");
                    let path = parts.nth(6).unwrap_or("").to_string();
                    let orig = records.next().filter(|s| !s.is_empty());
                    let (idx, wt) = Self::parse_xy(xy);
                    snap.files.push(FileStatusEntry {
                        path,
                        orig_path: orig,
                        index_status: idx,
                        worktree_status: wt,
                        is_conflicted: false,
                        is_submodule: sub.starts_with('S'),
                    });
                } else if let Some(rest) = rec.strip_prefix("u ") {
                    // Unmerged entry: u <xy> <sub> <m1> <m2> <m3> <mW> <h1> <h2> <h3> <path>
                    let mut parts = rest.splitn(10, ' ');
                    let _xy = parts.next();
                    let sub = parts.next().unwrap_or("N...");
                    let path = parts.nth(7).unwrap_or("").to_string();
                    snap.files.push(FileStatusEntry {
                        path,
                        orig_path: None,
                        index_status: FileChangeKind::Conflicted,
                        worktree_status: FileChangeKind::Conflicted,
                        is_conflicted: true,
                        is_submodule: sub.starts_with('S'),
                    });
                } else if let Some(rest) = rec.strip_prefix("? ") {
                    snap.files.push(FileStatusEntry {
                        path: rest.to_string(),
                        orig_path: None,
                        index_status: FileChangeKind::Clean,
                        worktree_status: FileChangeKind::Untracked,
                        is_conflicted: false,
                        is_submodule: false,
                    });
                }
            }
        }

        // 1b. Include all tracked Unchanged files (`git -c core.quotePath=false ls-files -z`) and build the complete directory tree
        let mut known_paths: HashSet<String> = snap.files.iter().map(|f| f.path.clone()).collect();
        let mut dir_set: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for f in &snap.files {
            Self::collect_parent_dirs(&f.path, &mut dir_set);
        }
        if let Ok(ls_bytes) =
            self.run_git_bytes(repo, &["-c", "core.quotePath=false", "ls-files", "-z"])
        {
            for raw_p in ls_bytes.split(|&b| b == 0) {
                if raw_p.is_empty() {
                    continue;
                }
                let p = String::from_utf8_lossy(raw_p).into_owned();
                Self::collect_parent_dirs(&p, &mut dir_set);
                if !known_paths.contains(&p) {
                    known_paths.insert(p.clone());
                    snap.files.push(FileStatusEntry {
                        path: p,
                        orig_path: None,
                        index_status: FileChangeKind::Clean,
                        worktree_status: FileChangeKind::Clean,
                        is_conflicted: false,
                        is_submodule: false,
                    });
                }
            }
        }
        snap.directories = dir_set.into_iter().collect();

        // 2. Collect unpushed commit OIDs if upstream exists
        let mut unpushed_oids = HashSet::new();
        if snap.upstream_branch.is_some()
            && let Ok(out) = self.run_git(repo, &["rev-list", "@{upstream}..HEAD"])
        {
            for oid in out.lines() {
                unpushed_oids.insert(oid.trim().to_string());
            }
        }

        // 3. Parse Commit Log (`git log HEAD --topo-order --decorate=full` — current branch by default)
        let max_arg = format!("-n{}", max_commits.max(50));
        let format_arg = "--format=%H%x1f%h%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%ar%x1f%D%x1fN%x1f%s";
        if !snap.head_oid.is_empty()
            && let Ok(log_out) = self.run_git(
                repo,
                &[
                    "log",
                    "HEAD",
                    "--topo-order",
                    "--decorate=full",
                    &max_arg,
                    format_arg,
                ],
            )
        {
            for line in log_out.lines() {
                if let Some(node) =
                    Self::parse_commit_log_line(line, &snap.head_oid, &unpushed_oids)
                {
                    snap.commits.push(node);
                }
            }
        }

        // 4. Branches (Local & Remote) with full `%(upstream:track)` counts
        if let Ok(br_out) = self.run_git(
            repo,
            &[
                "for-each-ref",
                "--format=%(refname)\x1f%(refname:short)\x1f%(HEAD)\x1f%(upstream:short)\x1f%(upstream:track)\x1f%(objectname:short)\x1f%(contents:subject)",
                "refs/heads",
                "refs/remotes",
            ],
        ) {
            for line in br_out.lines() {
                let cols: Vec<&str> = line.split('\x1f').collect();
                if cols.len() < 7 {
                    continue;
                }
                let full_ref = cols[0].to_string();
                let name = cols[1].to_string();
                if name.ends_with("/HEAD") {
                    continue;
                }
                let is_current = cols[2] == "*";
                let is_remote = full_ref.starts_with("refs/remotes/");
                let upstream = if cols[3].is_empty() {
                    None
                } else {
                    Some(cols[3].to_string())
                };
                let (mut ahead, mut behind) = Self::parse_upstream_track(cols[4]);
                if is_current && ahead == 0 && behind == 0 {
                    ahead = snap.ahead;
                    behind = snap.behind;
                }
                let head_oid = cols[5].to_string();
                let last_subject = cols[6].to_string();

                let info = BranchInfo {
                    name,
                    full_ref,
                    is_current,
                    is_remote,
                    upstream,
                    ahead,
                    behind,
                    head_oid,
                    last_subject,
                };
                if is_remote {
                    snap.branches_remote.push(info);
                } else {
                    snap.branches_local.push(info);
                }
            }
        }

        // 5. Tags
        if let Ok(tag_out) = self.run_git(
            repo,
            &[
                "for-each-ref",
                "--sort=-creatordate",
                "--format=%(refname:short)\x1f%(objectname:short)\x1f%(contents:subject)",
                "refs/tags",
            ],
        ) {
            for line in tag_out.lines() {
                let cols: Vec<&str> = line.split('\x1f').collect();
                if cols.len() >= 3 {
                    snap.tags.push(TagInfo {
                        name: cols[0].to_string(),
                        oid: cols[1].to_string(),
                        subject: cols[2].to_string(),
                    });
                }
            }
        }

        // 6. Remotes (preserving separate `(fetch)` and `(push)` URLs)
        if let Ok(rem_out) = self.run_git(repo, &["remote", "-v"]) {
            for line in rem_out.lines() {
                let Some((name, rest)) = line.split_once('\t') else {
                    continue;
                };
                let (url, tag) = rest
                    .trim_end()
                    .rsplit_once(' ')
                    .unwrap_or((rest.trim(), ""));
                if let Some(existing) = snap.remotes.iter_mut().find(|r| r.name == name) {
                    if tag == "(push)" {
                        existing.push_url = url.to_string();
                    } else {
                        existing.fetch_url = url.to_string();
                    }
                } else {
                    let is_push = tag == "(push)";
                    snap.remotes.push(RemoteInfo {
                        name: name.to_string(),
                        fetch_url: if is_push { String::new() } else { url.to_string() },
                        push_url: if is_push { url.to_string() } else { String::new() },
                    });
                }
            }
            for r in &mut snap.remotes {
                if r.push_url.is_empty() {
                    r.push_url = r.fetch_url.clone();
                } else if r.fetch_url.is_empty() {
                    r.fetch_url = r.push_url.clone();
                }
            }
        }

        // 7. Stashes
        if let Ok(stash_out) = self.run_git(repo, &["stash", "list", "--format=%gd%x1f%h%x1f%gs"]) {
            for (idx, line) in stash_out.lines().enumerate() {
                let cols: Vec<&str> = line.split('\x1f').collect();
                if cols.len() >= 3 {
                    let raw_msg = cols[2].trim();
                    let (branch, message) = if let Some(rest) = raw_msg
                        .strip_prefix("On ")
                        .or_else(|| raw_msg.strip_prefix("WIP on "))
                    {
                        if let Some((br, msg)) = rest.split_once(':') {
                            (br.trim().to_string(), msg.trim().to_string())
                        } else {
                            (String::new(), raw_msg.to_string())
                        }
                    } else {
                        (String::new(), raw_msg.to_string())
                    };
                    snap.stashes.push(StashEntry {
                        index: idx,
                        selector: cols[0].to_string(),
                        oid: cols[1].to_string(),
                        branch,
                        message,
                    });
                }
            }
        }

        // 8. Worktrees
        if let Ok(wt_out) = self.run_git(repo, &["worktree", "list", "--porcelain"]) {
            let mut cur_path = String::new();
            let mut cur_head = String::new();
            let mut cur_branch = String::new();
            for line in wt_out.lines().chain(std::iter::once("")) {
                if let Some(p) = line.strip_prefix("worktree ") {
                    cur_path = p.to_string();
                } else if let Some(h) = line.strip_prefix("HEAD ") {
                    cur_head = h.chars().take(8).collect();
                } else if let Some(b) = line.strip_prefix("branch ") {
                    cur_branch = b.trim_start_matches("refs/heads/").to_string();
                } else if line.is_empty() && !cur_path.is_empty() {
                    snap.worktrees.push(WorktreeEntry {
                        path: std::mem::take(&mut cur_path),
                        head_oid: std::mem::take(&mut cur_head),
                        branch: if cur_branch.is_empty() {
                            "(detached)".to_string()
                        } else {
                            std::mem::take(&mut cur_branch)
                        },
                    });
                }
            }
        }

        // 9. Submodules (`git -c core.quotePath=false submodule status --recursive`, skipped if no `.gitmodules`)
        if repo.join(".gitmodules").exists()
            && let Ok(sub_out) = self.run_git(
                repo,
                &["-c", "core.quotePath=false", "submodule", "status", "--recursive"],
            )
        {
            for line in sub_out.lines() {
                if line.is_empty() {
                    continue;
                }
                let mut chars = line.chars();
                let status_prefix = chars.next().unwrap_or(' ');
                let rest = chars.as_str().trim_start();
                let Some((oid, path_and_desc)) = rest.split_once(' ') else {
                    continue;
                };
                let (path, describe) = if path_and_desc.ends_with(')')
                    && let Some((p, d)) = path_and_desc.rsplit_once(" (")
                {
                    (p.trim().to_string(), d.trim_end_matches(')').to_string())
                } else {
                    (path_and_desc.trim().to_string(), String::new())
                };
                snap.submodules.push(SubmoduleEntry {
                    path,
                    oid: oid.to_string(),
                    status_prefix,
                    describe,
                });
            }
        }

        // 10. Extended metadata: Git LFS (local-fast), Gerrit detection, Bugtraq config,
        // Commit Overlap touched-files map, and recursive Submodule working-tree files.
        snap.lfs_status = self.load_lfs_status(repo);
        snap.gerrit_remote = self.detect_gerrit_remote(repo);
        snap.bugtraq_rules = self.load_bugtraq_config(repo);
        snap.commit_touched_files = self.load_commits_touched_files(repo, 60);
        if !snap.submodules.is_empty() {
            snap.submodule_files = self.load_submodule_working_tree_files(repo, &snap.submodules);
        }

        Ok(snap)
    }

    /// List all worktrees of `repo` via `git worktree list --porcelain`.
    pub fn load_worktrees(&mut self, repo: &Path) -> Result<Vec<WorktreeEntry>> {
        let wt_out = self.run_git(repo, &["worktree", "list", "--porcelain"])?;
        let mut out = Vec::new();
        let mut cur_path = String::new();
        let mut cur_head = String::new();
        let mut cur_branch = String::new();
        for line in wt_out.lines().chain(std::iter::once("")) {
            if let Some(p) = line.strip_prefix("worktree ") {
                cur_path = p.to_string();
            } else if let Some(h) = line.strip_prefix("HEAD ") {
                cur_head = h.chars().take(8).collect();
            } else if let Some(b) = line.strip_prefix("branch ") {
                cur_branch = b.trim_start_matches("refs/heads/").to_string();
            } else if line.is_empty() && !cur_path.is_empty() {
                out.push(WorktreeEntry {
                    path: std::mem::take(&mut cur_path),
                    head_oid: std::mem::take(&mut cur_head),
                    branch: if cur_branch.is_empty() {
                        "(detached)".to_string()
                    } else {
                        std::mem::take(&mut cur_branch)
                    },
                });
            }
        }
        Ok(out)
    }

    /// Load commits for explicit rev arguments with optional `--author` and `-- <file_path>` filters.
    pub fn load_commits_for_revs(
        &mut self,
        repo: &Path,
        rev_args: &[String],
        limit: usize,
        author_filter: Option<&str>,
        file_path_filter: Option<&str>,
    ) -> Result<Vec<CommitNode>> {
        let revs = if rev_args.is_empty() {
            vec!["HEAD".to_string()]
        } else {
            rev_args.to_vec()
        };
        self.load_commits_with_query(
            repo,
            &CommitQueryOptions {
                rev_args: revs,
                limit: Some(limit.clamp(1, 2000)),
                skip: 0,
                author: author_filter.map(str::to_string),
                file_path: file_path_filter.map(str::to_string),
                ..Default::default()
            },
        )
    }

    pub(crate) fn parse_commit_log_line(
        line: &str,
        head_oid: &str,
        unpushed_oids: &HashSet<String>,
    ) -> Option<CommitNode> {
        let fields: Vec<&str> = line.split('\x1f').collect();
        if fields.len() < 10 {
            return None;
        }
        let oid = fields[0].to_string();
        let short_oid = fields[1].to_string();
        let parents: Vec<String> = fields[2]
            .split_whitespace()
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        let author_name = fields[3].to_string();
        let author_email = fields[4].to_string();
        let timestamp = fields[5].parse::<i64>().unwrap_or(0);
        let date_relative = fields[6].to_string();
        let refs = Self::parse_decorations(fields[7]);
        let is_signed = matches!(fields[8], "G" | "U" | "X" | "Y");
        let subject = fields[9].to_string();
        let is_head =
            oid == head_oid || refs.iter().any(|r| r.kind == RefBadgeKind::HeadBranch);
        let is_unpushed = unpushed_oids.contains(&oid);

        Some(CommitNode {
            oid,
            short_oid,
            parents,
            author_name,
            author_email,
            timestamp,
            date_relative,
            subject,
            body: String::new(),
            refs,
            is_head,
            is_unpushed,
            is_signed,
        })
    }

    fn collect_parent_dirs(file_path: &str, dir_set: &mut std::collections::BTreeSet<String>) {
        let mut cur = file_path;
        while let Some((parent, _)) = cur.rsplit_once('/') {
            if !parent.is_empty() {
                dir_set.insert(parent.to_string());
                cur = parent;
            } else {
                break;
            }
        }
    }

    fn parse_xy(xy: &str) -> (FileChangeKind, FileChangeKind) {
        let mut chars = xy.chars();
        let x = chars.next().unwrap_or('.');
        let y = chars.next().unwrap_or('.');
        let map = |c: char| match c {
            'M' => FileChangeKind::Modified,
            'A' => FileChangeKind::Added,
            'D' => FileChangeKind::Deleted,
            'R' => FileChangeKind::Renamed,
            'C' => FileChangeKind::Copied,
            'U' => FileChangeKind::Conflicted,
            _ => FileChangeKind::Clean,
        };
        (map(x), map(y))
    }

    fn parse_decorations(decor: &str) -> Vec<CommitRefBadge> {
        if decor.trim().is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for raw in decor.split(',') {
            let item = raw.trim();
            if item.is_empty() || item == "HEAD" || item.ends_with("/HEAD") {
                continue;
            }
            if let Some(target) = item.strip_prefix("HEAD -> ") {
                let name = target.strip_prefix("refs/heads/").unwrap_or(target);
                let full_ref = if target.starts_with("refs/") {
                    target.to_string()
                } else {
                    format!("refs/heads/{target}")
                };
                out.push(CommitRefBadge {
                    name: name.to_string(),
                    full_ref,
                    kind: RefBadgeKind::HeadBranch,
                });
            } else if let Some(tag) = item.strip_prefix("tag: ") {
                let name = tag.strip_prefix("refs/tags/").unwrap_or(tag);
                let full_ref = if tag.starts_with("refs/") {
                    tag.to_string()
                } else {
                    format!("refs/tags/{tag}")
                };
                out.push(CommitRefBadge {
                    name: name.to_string(),
                    full_ref,
                    kind: RefBadgeKind::Tag,
                });
            } else if item == "refs/stash" {
                out.push(CommitRefBadge {
                    name: "stash".to_string(),
                    full_ref: "refs/stash".to_string(),
                    kind: RefBadgeKind::Stash,
                });
            } else if let Some(name) = item.strip_prefix("refs/heads/") {
                out.push(CommitRefBadge {
                    name: name.to_string(),
                    full_ref: item.to_string(),
                    kind: RefBadgeKind::LocalBranch,
                });
            } else if let Some(name) = item.strip_prefix("refs/remotes/") {
                out.push(CommitRefBadge {
                    name: name.to_string(),
                    full_ref: item.to_string(),
                    kind: RefBadgeKind::RemoteBranch,
                });
            } else if let Some(name) = item.strip_prefix("refs/tags/") {
                out.push(CommitRefBadge {
                    name: name.to_string(),
                    full_ref: item.to_string(),
                    kind: RefBadgeKind::Tag,
                });
            } else {
                out.push(CommitRefBadge {
                    name: item.to_string(),
                    full_ref: format!("refs/heads/{item}"),
                    kind: RefBadgeKind::LocalBranch,
                });
            }
        }
        out
    }

    // =========================================================================
    // Working Tree, Staging, Hunk/Line Patching & Index Editor
    // =========================================================================

    pub fn stage_file(&mut self, repo: &Path, path: &str) -> Result<()> {
        let git_rel = normalize_repo_rel_posix(path)?;
        self.run_git(repo, &["--literal-pathspecs", "add", "--", &git_rel])?;
        Ok(())
    }

    pub fn stage_all(&mut self, repo: &Path) -> Result<()> {
        self.run_git(repo, &["add", "-A"])?;
        Ok(())
    }

    pub fn unstage_file(&mut self, repo: &Path, path: &str) -> Result<()> {
        let git_rel = normalize_repo_rel_posix(path)?;
        if self.run_git(repo, &["rev-parse", "--verify", "HEAD"]).is_ok() {
            self.run_git(
                repo,
                &["--literal-pathspecs", "restore", "--staged", "--", &git_rel],
            )?;
        } else {
            self.run_git(repo, &["--literal-pathspecs", "rm", "--cached", "--", &git_rel])?;
        }
        Ok(())
    }

    pub fn unstage_all(&mut self, repo: &Path) -> Result<()> {
        if self.run_git(repo, &["rev-parse", "--verify", "HEAD"]).is_ok() {
            self.run_git(repo, &["reset", "HEAD"])?;
            return Ok(());
        }
        self.run_git(repo, &["rev-parse", "--git-dir"])?;
        let staged = self.run_git(repo, &["ls-files", "--cached", "--"])?;
        if !staged.trim().is_empty() {
            self.run_git(repo, &["rm", "--cached", "-f", "-r", "--", "."])?;
        }
        Ok(())
    }

    pub fn discard_file(&mut self, repo: &Path, path: &str, untracked: bool) -> Result<()> {
        let leaf_path = resolve_repo_leaf_no_follow(repo, path)?;
        if untracked {
            if let Ok(meta) = fs::symlink_metadata(&leaf_path) {
                let ft = meta.file_type();
                if ft.is_symlink() || ft.is_file() {
                    fs::remove_file(&leaf_path)?;
                } else if ft.is_dir() {
                    fs::remove_dir_all(&leaf_path)?;
                }
            }
        } else {
            let git_rel = normalize_repo_rel_posix(path)?;
            self.run_git(repo, &["--literal-pathspecs", "checkout", "--", &git_rel])?;
        }
        Ok(())
    }

    /// Apply a unified diff patch to the Git Index (`git apply --cached`) for Hunk or Line staging!
    pub fn apply_patch_to_index(&mut self, repo: &Path, patch: &str, reverse: bool) -> Result<()> {
        if reverse {
            self.run_git_with_stdin(
                repo,
                &["apply", "--cached", "--reverse", "--unidiff-zero", "--whitespace=nowarn", "-"],
                patch,
            )?;
        } else {
            self.run_git_with_stdin(
                repo,
                &["apply", "--cached", "--unidiff-zero", "--whitespace=nowarn", "-"],
                patch,
            )?;
        }
        Ok(())
    }

    /// Discard a single hunk or line from the Working Tree (`git apply --reverse`).
    pub fn discard_patch_in_worktree(&mut self, repo: &Path, patch: &str) -> Result<()> {
        self.run_git_with_stdin(
            repo,
            &["apply", "--reverse", "--unidiff-zero", "--whitespace=nowarn", "-"],
            patch,
        )?;
        Ok(())
    }

    fn read_worktree_content(path: &Path) -> FileContent {
        let Ok(meta) = fs::metadata(path) else {
            return FileContent::empty_missing();
        };
        if !meta.is_file() {
            return FileContent::empty_missing();
        }
        let full_len = meta.len() as usize;
        if full_len > FileContent::MAX_BINARY_BYTES {
            use std::io::Read;
            let Ok(file) = fs::File::open(path) else {
                return FileContent::empty_missing();
            };
            let mut buf = Vec::new();
            if file
                .take(FileContent::MAX_BINARY_BYTES as u64)
                .read_to_end(&mut buf)
                .is_err()
            {
                return FileContent::empty_missing();
            }
            let is_binary = buf.iter().take(8_192).any(|&b| b == 0);
            if !is_binary {
                buf.truncate(FileContent::MAX_DIFF_BYTES.min(buf.len()));
            }
            let mut fc = FileContent::from_bytes(buf, true);
            fc.byte_len = full_len;
            fc.is_truncated = true;
            return fc;
        }
        match fs::read(path) {
            Ok(bytes) => FileContent::from_bytes(bytes, true),
            Err(_) => FileContent::empty_missing(),
        }
    }

    fn read_git_content(&mut self, repo: &Path, spec: &str) -> FileContent {
        match self.run_git_bytes(repo, &["show", spec]) {
            Ok(bytes) => FileContent::from_bytes(bytes, true),
            Err(_) => FileContent::empty_missing(),
        }
    }

    /// Read the old and new content of a file for 2-way diffing (either Working Tree vs Index, or Index vs HEAD).
    pub fn read_file_pair(
        &mut self,
        repo: &Path,
        path: &str,
        staged: bool,
    ) -> Result<(FileContent, FileContent)> {
        let wt_path = resolve_repo_subpath(repo, path)?;
        let git_rel = normalize_repo_rel_posix(path)?;
        if staged {
            let head_content = self.read_git_content(repo, &format!("HEAD:{git_rel}"));
            let index_content = self.read_git_content(repo, &format!(":{git_rel}"));
            Ok((head_content, index_content))
        } else {
            let index_content = match self.run_git_bytes(repo, &["show", &format!(":{git_rel}")]) {
                Ok(b) => FileContent::from_bytes(b, true),
                Err(_) => self.read_git_content(repo, &format!("HEAD:{git_rel}")),
            };
            let wt_content = Self::read_worktree_content(&wt_path);
            Ok((index_content, wt_content))
        }
    }

    fn detect_git_mode(&mut self, repo: &Path, git_rel: &str, wt_path: &Path) -> &'static str {
        if let Ok(stage_out) =
            self.run_git(repo, &["--literal-pathspecs", "ls-files", "--stage", "--", git_rel])
        {
            let mut fallback_mode: Option<&'static str> = None;
            for line in stage_out.lines() {
                let Some((mode_str, rest)) = line.split_once(' ') else {
                    continue;
                };
                let parsed = match mode_str.trim() {
                    "100755" => Some("100755"),
                    "120000" => Some("120000"),
                    "100644" => Some("100644"),
                    _ => None,
                };
                if let Some(m) = parsed {
                    let stage = rest
                        .split_whitespace()
                        .nth(1)
                        .unwrap_or("0");
                    if stage == "0" || stage == "2" {
                        return m;
                    }
                    if fallback_mode.is_none() {
                        fallback_mode = Some(m);
                    }
                }
            }
            if let Some(m) = fallback_mode {
                return m;
            }
        }
        if let Ok(tree_out) =
            self.run_git(repo, &["--literal-pathspecs", "ls-tree", "HEAD", "--", git_rel])
            && let Some(mode_str) = tree_out.split_whitespace().next()
        {
            match mode_str {
                "100755" => return "100755",
                "120000" => return "120000",
                "100644" => return "100644",
                _ => {}
            }
        }
        #[cfg(unix)]
        if let Ok(meta) = fs::symlink_metadata(wt_path) {
            use std::os::unix::fs::PermissionsExt;
            if meta.file_type().is_symlink() {
                return "120000";
            }
            if meta.permissions().mode() & 0o111 != 0 {
                return "100755";
            }
        }
        #[cfg(not(unix))]
        let _ = wt_path;
        "100644"
    }

    /// SmartGit Index Editor (`dlgSgIndexEditor`): directly update the staged Index content of `path`
    /// without touching the Working Tree file, and optionally also write the Working Tree file!
    pub fn write_index_and_worktree(
        &mut self,
        repo: &Path,
        path: &str,
        index_content: &str,
        worktree_content: Option<&str>,
    ) -> Result<()> {
        let wt_path = resolve_repo_subpath(repo, path)?;
        let normalized_rel = normalize_repo_rel_path(path)?;
        let git_rel = normalize_repo_rel_posix(path)?;
        let canonical_repo = fs::canonicalize(repo)
            .with_context(|| format!("Failed to canonicalize repository path {}", repo.display()))?;
        let leaf_path = if let Some(parent_rel) = normalized_rel
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
        {
            let parent_posix = parent_rel
                .components()
                .filter_map(|c| match c {
                    Component::Normal(os) => Some(os.to_string_lossy().into_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("/");
            let resolved_parent = resolve_repo_subpath(repo, &parent_posix)?;
            let file_name = normalized_rel
                .file_name()
                .ok_or_else(|| anyhow::anyhow!("Invalid repository relative path: {path}"))?;
            resolved_parent.join(file_name)
        } else {
            canonical_repo.join(&normalized_rel)
        };

        let leaf_is_symlink = fs::symlink_metadata(&leaf_path)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        let mode = self.detect_git_mode(repo, &git_rel, &leaf_path);
        if (mode == "120000" || leaf_is_symlink) && worktree_content.is_some() {
            bail!(
                "Refusing to overwrite symlink worktree target for '{git_rel}' (mode {mode}); pass worktree_content = None to update only the index."
            );
        }

        let blob_oid = self
            .run_git_with_stdin(repo, &["hash-object", "-w", "--stdin"], index_content)?
            .trim()
            .to_string();
        let index_info_record = format!("{mode} {blob_oid}\t{git_rel}\0");
        self.run_git_with_stdin(
            repo,
            &["update-index", "-z", "--index-info"],
            &index_info_record,
        )?;

        if let Some(wt_text) = worktree_content {
            if let Some(parent) = wt_path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&wt_path, wt_text)?;
            #[cfg(unix)]
            if mode == "100755"
                && let Ok(meta) = fs::metadata(&wt_path)
            {
                use std::os::unix::fs::PermissionsExt;
                let mut perms = meta.permissions();
                perms.set_mode(perms.mode() | 0o111);
                let _ = fs::set_permissions(&wt_path, perms);
            }
        }
        Ok(())
    }

    // =========================================================================
    // Commit, History, Branch, Tag, Stash, Remote & Git-Flow Operations
    // =========================================================================

    pub fn commit(
        &mut self,
        repo: &Path,
        message: &str,
        amend: bool,
        signoff: bool,
        allow_empty: bool,
    ) -> Result<String> {
        self.commit_with_options(repo, message, amend, signoff, allow_empty, false)
    }

    pub fn commit_with_options(
        &mut self,
        repo: &Path,
        message: &str,
        amend: bool,
        signoff: bool,
        allow_empty: bool,
        gpg_sign: bool,
    ) -> Result<String> {
        self.commit_with_full_options(
            repo,
            message,
            CommitOptions {
                amend,
                signoff,
                allow_empty,
                gpg_sign,
                no_verify: false,
            },
        )
    }

    /// Check whether commit `oid` carries a valid/present GPG or SSH cryptographic signature (`%G?`).
    pub fn is_commit_signed(&mut self, repo: &Path, oid: &str) -> bool {
        let Ok(clean) = validate_ref_name(oid.trim()) else {
            return false;
        };
        self.run_git(repo, &["show", "-s", "--format=%G?", clean])
            .map(|s| matches!(s.trim(), "G" | "U" | "X" | "Y"))
            .unwrap_or(false)
    }

    pub fn undo_last_commit(&mut self, repo: &Path) -> Result<()> {
        self.run_git(repo, &["reset", "--soft", "HEAD~1", "--"])?;
        Ok(())
    }

    pub fn reset_to_commit(&mut self, repo: &Path, target_oid: &str, mode: ResetMode) -> Result<()> {
        let target_oid = validate_ref_name(target_oid)?;
        self.run_git(repo, &["reset", mode.flag(), target_oid, "--"])?;
        Ok(())
    }

    pub fn cherry_pick(&mut self, repo: &Path, oid: &str, no_commit: bool) -> Result<String> {
        let oid = validate_ref_name(oid)?;
        if no_commit {
            self.run_git(repo, &["cherry-pick", "--no-commit", "--", oid])
        } else {
            self.run_git(repo, &["cherry-pick", "--", oid])
        }
    }

    pub fn revert_commit(&mut self, repo: &Path, oid: &str) -> Result<String> {
        let oid = validate_ref_name(oid)?;
        self.run_git(repo, &["revert", "--no-edit", "--", oid])
    }

    pub fn checkout_ref(&mut self, repo: &Path, target: &str) -> Result<String> {
        let target = validate_ref_name(target)?;
        self.run_git(repo, &["checkout", target, "--"])
    }

    /// Checkout a branch or commit ref, automatically stashing any uncommitted local changes
    /// (`stash push -u -m "Auto-stash before switching from <branch> to <target>"`) if `auto_stash` is true
    /// and the working tree/index has dirty files. Returns `(checkout_out, Option<stash_label>)`.
    pub fn checkout_with_autostash(
        &mut self,
        repo: &Path,
        current_branch: &str,
        target: &str,
        auto_stash: bool,
    ) -> Result<(String, Option<String>)> {
        let target = validate_ref_name(target)?;
        let mut auto_stashed_label = None;
        if auto_stash
            && let Ok(porcelain) = self.run_git(repo, &["status", "--porcelain"])
        {
            let has_dirty = porcelain.lines().any(|l| !l.trim().is_empty());
            if has_dirty {
                let from_br = if current_branch.trim().is_empty() {
                    "HEAD"
                } else {
                    current_branch.trim()
                };
                let stash_msg =
                    format!("Auto-stash before switching from {from_br} to {target}");
                self.stash_save(repo, &stash_msg, true)?;
                auto_stashed_label = Some(stash_msg);
            }
        }
        let out = self.checkout_ref(repo, target)?;
        Ok((out, auto_stashed_label))
    }

    pub fn create_branch(&mut self, repo: &Path, name: &str, start_point: &str, checkout: bool) -> Result<()> {
        let name = validate_ref_name(name)?;
        let start_point = validate_ref_name(start_point)?;
        if checkout {
            self.run_git(repo, &["checkout", "-b", name, start_point, "--"])?;
        } else {
            self.run_git(repo, &["branch", "--", name, start_point])?;
        }
        Ok(())
    }

    pub fn delete_branch(&mut self, repo: &Path, name: &str, force: bool) -> Result<()> {
        let name = validate_ref_name(name)?;
        let flag = if force { "-D" } else { "-d" };
        self.run_git(repo, &["branch", flag, "--", name])?;
        Ok(())
    }

    pub fn rename_branch(&mut self, repo: &Path, old_name: &str, new_name: &str) -> Result<()> {
        let old_name = validate_ref_name(old_name)?;
        let new_name = validate_ref_name(new_name)?;
        self.run_git(repo, &["branch", "-m", "--", old_name, new_name])?;
        Ok(())
    }

    pub fn merge_branch(&mut self, repo: &Path, branch: &str, no_ff: bool, squash: bool) -> Result<String> {
        self.merge_with_options(
            repo,
            branch,
            MergeOptions {
                no_ff,
                squash,
                ..Default::default()
            },
        )
    }

    pub fn rebase_onto(&mut self, repo: &Path, upstream: &str) -> Result<String> {
        self.rebase_with_options(repo, upstream, RebaseOptions::default())
    }

    pub fn abort_active_operation(&mut self, repo: &Path) -> Result<()> {
        match Self::detect_active_operation(repo) {
            ActiveGitOperation::Rebasing => {
                if Self::resolve_git_dir(repo)
                    .join("rebase-apply")
                    .join("applying")
                    .exists()
                {
                    self.run_git(repo, &["am", "--abort"])?;
                } else {
                    self.run_git(repo, &["rebase", "--abort"])?;
                }
            }
            ActiveGitOperation::Merging => {
                self.run_git(repo, &["merge", "--abort"])?;
            }
            ActiveGitOperation::CherryPicking => {
                self.run_git(repo, &["cherry-pick", "--abort"])?;
            }
            ActiveGitOperation::Reverting => {
                self.run_git(repo, &["revert", "--abort"])?;
            }
            ActiveGitOperation::Bisecting => {
                self.run_git(repo, &["bisect", "reset"])?;
            }
            ActiveGitOperation::None => {}
        }
        Ok(())
    }

    pub fn continue_active_operation(&mut self, repo: &Path) -> Result<()> {
        match Self::detect_active_operation(repo) {
            ActiveGitOperation::Rebasing => {
                if Self::resolve_git_dir(repo)
                    .join("rebase-apply")
                    .join("applying")
                    .exists()
                {
                    self.run_git(repo, &["am", "--continue"])?;
                } else {
                    self.run_git(repo, &["-c", "core.editor=true", "rebase", "--continue"])?;
                }
            }
            ActiveGitOperation::Merging => {
                self.run_git(repo, &["-c", "core.editor=true", "commit", "--no-edit"])?;
            }
            ActiveGitOperation::CherryPicking => {
                self.run_git(repo, &["-c", "core.editor=true", "cherry-pick", "--continue"])?;
            }
            ActiveGitOperation::Reverting => {
                self.run_git(repo, &["-c", "core.editor=true", "revert", "--continue"])?;
            }
            _ => {}
        }
        Ok(())
    }

    pub fn create_tag(&mut self, repo: &Path, name: &str, target: &str, message: Option<&str>) -> Result<()> {
        let name = validate_ref_name(name)?;
        let target = validate_ref_name(target)?;
        if let Some(msg) = message.filter(|m| !m.trim().is_empty()) {
            self.run_git(repo, &["tag", "-a", "-m", msg, "--", name, target])?;
        } else {
            self.run_git(repo, &["tag", "--", name, target])?;
        }
        Ok(())
    }

    pub fn delete_tag(&mut self, repo: &Path, name: &str) -> Result<()> {
        let name = validate_ref_name(name)?;
        self.run_git(repo, &["tag", "-d", "--", name])?;
        Ok(())
    }

    // Stash operations (`dlgSgStashAll`, `dlgSgStashApply`, etc.)
    pub fn stash_save(&mut self, repo: &Path, message: &str, include_untracked: bool) -> Result<()> {
        let mut args = vec!["stash", "push"];
        if include_untracked {
            args.push("-u");
        }
        if !message.trim().is_empty() {
            args.push("-m");
            args.push(message.trim());
        }
        self.run_git(repo, &args)?;
        Ok(())
    }

    pub fn stash_apply(&mut self, repo: &Path, selector: &str, pop: bool) -> Result<()> {
        let selector = validate_ref_name(selector)?;
        let sub = if pop { "pop" } else { "apply" };
        self.run_git(repo, &["stash", sub, "--", selector])?;
        Ok(())
    }

    pub fn stash_drop(&mut self, repo: &Path, selector: &str) -> Result<()> {
        let selector = validate_ref_name(selector)?;
        self.run_git(repo, &["stash", "drop", "--", selector])?;
        Ok(())
    }

    pub fn stash_branch(&mut self, repo: &Path, branch_name: &str, selector: &str) -> Result<()> {
        let branch_name = validate_ref_name(branch_name)?;
        let selector = validate_ref_name(selector)?;
        self.run_git(repo, &["stash", "branch", branch_name, selector])?;
        Ok(())
    }

    /// Execute a remote Git command (`fetch`, `pull`, `push`) with automatic network stall timeouts
    /// and ephemeral `GIT_ASKPASS` + `GIT_CONFIG_COUNT` credential injection via environment variables
    /// so tokens never appear on `argv` (`ps aux`) or in `.git/config`.
    pub fn run_remote_git_with_auth(
        &mut self,
        repo: &Path,
        base_args: &[&str],
        auth: Option<&CloneAuth>,
    ) -> Result<String> {
        let is_http_url = |s: &str| -> bool {
            let b = s.trim().as_bytes();
            (b.len() >= 8 && b[..8].eq_ignore_ascii_case(b"https://"))
                || (b.len() >= 7 && b[..7].eq_ignore_ascii_case(b"http://"))
        };
        let explicit_remote = match base_args {
            ["push", rem, ..] if !rem.starts_with('-') => Some(*rem),
            ["remote", "prune", "--", rem, ..] => Some(*rem),
            _ => None,
        };
        let origin_url = explicit_remote
            .and_then(|rem| self.read_git_stdout_unlogged(repo, &["remote", "get-url", rem]))
            .filter(|s| is_http_url(s))
            .or_else(|| {
                self.read_git_stdout_unlogged(repo, &["remote", "get-url", "origin"])
                    .filter(|s| is_http_url(s))
            })
            .or_else(|| {
                let raw = self.read_git_stdout_unlogged(repo, &["remote", "-v"])?;
                raw.lines().find_map(|line| {
                    let url = line.split_whitespace().nth(1)?;
                    is_http_url(url).then(|| url.to_string())
                })
            });

        let mut owned_args = vec![
            "-c".to_string(),
            "http.lowSpeedLimit=1000".to_string(),
            "-c".to_string(),
            "http.lowSpeedTime=15".to_string(),
        ];
        for &a in base_args {
            owned_args.push(a.to_string());
        }
        let arg_refs: Vec<&str> = owned_args.iter().map(String::as_str).collect();

        let (clean_origin, embedded_creds) = match origin_url.as_deref() {
            Some(orig) => {
                let (clean, creds) = Self::strip_url_credentials(orig);
                (Some((orig.to_string(), clean)), creds)
            }
            None => (None, None),
        };
        let expected_host = clean_origin
            .as_ref()
            .and_then(|(_, clean)| Self::extract_http_host_authority(clean));

        let append_clean_url_rewrite = |env: &mut Vec<(String, String)>| {
            if let Some((orig, clean)) = &clean_origin
                && clean != orig
            {
                if let Some((_, val)) = env.iter_mut().find(|(k, _)| k == "GIT_CONFIG_COUNT") {
                    *val = "2".to_string();
                } else {
                    env.push(("GIT_CONFIG_COUNT".to_string(), "1".to_string()));
                    env.push((
                        "GIT_CONFIG_KEY_0".to_string(),
                        format!("url.{clean}.insteadOf"),
                    ));
                    env.push(("GIT_CONFIG_VALUE_0".to_string(), orig.clone()));
                    return;
                }
                env.push((
                    "GIT_CONFIG_KEY_1".to_string(),
                    format!("url.{clean}.insteadOf"),
                ));
                env.push(("GIT_CONFIG_VALUE_1".to_string(), orig.clone()));
            }
        };

        let embedded_pass = embedded_creds
            .as_ref()
            .map(|(_, p)| p.as_str())
            .filter(|p| !p.is_empty());

        match auth {
            Some(CloneAuth::UsernamePassword { username, password }) if origin_url.is_some() => {
                let askpass = EphemeralAskpass::create()?;
                let u = if username.trim().is_empty() {
                    "oauth2"
                } else {
                    username.trim()
                };
                let secret = password.trim();
                let mut extra_env =
                    askpass.env_pairs_for_host(u, secret, expected_host.as_deref());
                append_clean_url_rewrite(&mut extra_env);
                let mut extra_secrets = vec![secret];
                if let Some(emb_p) = embedded_pass {
                    extra_secrets.push(emb_p);
                }
                self.run_git_internal(
                    repo,
                    &arg_refs,
                    RunGitOptions {
                        stdin_data: None,
                        extra_env,
                        extra_secrets,
                    },
                )
            }
            Some(CloneAuth::StoredToken {
                kind,
                username,
                token,
            }) if origin_url.is_some() => {
                let askpass = EphemeralAskpass::create()?;
                let tok = token.trim();
                let u_trim = username.trim();
                let candidate_users: Vec<&str> = match kind {
                    HostingProviderKind::Bitbucket => {
                        if !u_trim.is_empty() && u_trim != "x-token-auth" {
                            vec!["x-token-auth", u_trim]
                        } else {
                            vec!["x-token-auth"]
                        }
                    }
                    HostingProviderKind::GitLab => {
                        if !u_trim.is_empty() {
                            vec!["oauth2", u_trim]
                        } else {
                            vec!["oauth2"]
                        }
                    }
                    HostingProviderKind::GitHub => {
                        if !u_trim.is_empty() {
                            vec!["x-access-token", u_trim, "oauth2"]
                        } else {
                            vec!["x-access-token", "oauth2"]
                        }
                    }
                    HostingProviderKind::AzureDevOps => {
                        if !u_trim.is_empty() {
                            vec!["pat", u_trim, "x-access-token"]
                        } else {
                            vec!["pat", "x-access-token"]
                        }
                    }
                    HostingProviderKind::Codeberg
                    | HostingProviderKind::GiteaForgejo
                    | HostingProviderKind::SelfHostedGit => {
                        if !u_trim.is_empty() {
                            vec![u_trim, "oauth2", "x-access-token"]
                        } else {
                            vec!["oauth2", "x-access-token"]
                        }
                    }
                };
                let mut last_err = None;
                for cu in candidate_users {
                    let mut extra_env =
                        askpass.env_pairs_for_host(cu, tok, expected_host.as_deref());
                    append_clean_url_rewrite(&mut extra_env);
                    let mut extra_secrets = vec![tok];
                    if let Some(emb_p) = embedded_pass {
                        extra_secrets.push(emb_p);
                    }
                    match self.run_git_internal(
                        repo,
                        &arg_refs,
                        RunGitOptions {
                            stdin_data: None,
                            extra_env,
                            extra_secrets,
                        },
                    ) {
                        Ok(out) => return Ok(out),
                        Err(e) => last_err = Some(e),
                    }
                }
                Err(last_err.unwrap_or_else(|| anyhow::anyhow!("Remote authentication failed")))
            }
            Some(CloneAuth::Ssh {
                private_key_path,
                accept_new_host_key,
            }) => {
                let ssh_cmd =
                    build_git_ssh_command(private_key_path.as_deref(), *accept_new_host_key)?;
                let mut extra_env = vec![("GIT_SSH_COMMAND".to_string(), ssh_cmd)];
                append_clean_url_rewrite(&mut extra_env);
                let extra_secrets: Vec<&str> = embedded_pass.into_iter().collect();
                self.run_git_internal(
                    repo,
                    &arg_refs,
                    RunGitOptions {
                        stdin_data: None,
                        extra_env,
                        extra_secrets,
                    },
                )
            }
            _ => {
                let mut extra_env = Vec::new();
                append_clean_url_rewrite(&mut extra_env);
                let extra_secrets: Vec<&str> = embedded_pass.into_iter().collect();
                self.run_git_internal(
                    repo,
                    &arg_refs,
                    RunGitOptions {
                        stdin_data: None,
                        extra_env,
                        extra_secrets,
                    },
                )
            }
        }
    }

    // Remote operations with SmartGit Stash-On-Demand (`dlgSgStashOnDemandConfirmation`)
    pub fn fetch_all(&mut self, repo: &Path) -> Result<String> {
        self.fetch_all_with_auth(repo, None)
    }

    pub fn fetch_all_with_auth(&mut self, repo: &Path, auth: Option<&CloneAuth>) -> Result<String> {
        self.run_remote_git_with_auth(repo, &["fetch", "--all", "--prune", "--tags"], auth)
    }

    /// Fetch all remotes with `--prune` (without `--tags` overhead), suitable for background auto-fetch polling.
    pub fn fetch_all_prune_with_auth(
        &mut self,
        repo: &Path,
        auth: Option<&CloneAuth>,
    ) -> Result<String> {
        self.run_remote_git_with_auth(repo, &["fetch", "--all", "--prune"], auth)
    }

    pub fn pull(&mut self, repo: &Path, rebase: bool, auto_stash: bool) -> Result<String> {
        self.pull_with_auth(repo, rebase, auto_stash, None)
    }

    pub fn pull_with_auth(
        &mut self,
        repo: &Path,
        rebase: bool,
        auto_stash: bool,
        auth: Option<&CloneAuth>,
    ) -> Result<String> {
        let mut args = vec!["pull"];
        if rebase {
            args.push("--rebase");
        } else {
            args.push("--no-rebase");
        }
        if auto_stash {
            args.push("--autostash");
        }
        self.run_remote_git_with_auth(repo, &args, auth)
    }

    pub fn push(&mut self, repo: &Path, force_with_lease: bool, push_tags: bool) -> Result<String> {
        self.push_with_auth(repo, force_with_lease, push_tags, None)
    }

    pub fn push_with_auth(
        &mut self,
        repo: &Path,
        force_with_lease: bool,
        push_tags: bool,
        auth: Option<&CloneAuth>,
    ) -> Result<String> {
        let mut args = vec!["push"];
        if force_with_lease {
            args.push("--force-with-lease");
        }
        if push_tags {
            args.push("--follow-tags");
        }
        self.run_remote_git_with_auth(repo, &args, auth)
    }

    // Commit Inspector Details
    pub fn inspect_commit_details(
        &mut self,
        repo: &Path,
        oid: &str,
    ) -> Result<(String, Vec<CommitFileDelta>)> {
        let oid = validate_ref_name(oid)?;
        let body = self
            .run_git(repo, &["show", "-s", "--format=%B", oid, "--"])
            .unwrap_or_default();
        let numstat_bytes = self
            .run_git_bytes(
                repo,
                &[
                    "-c",
                    "core.quotePath=false",
                    "show",
                    "-m",
                    "--first-parent",
                    "--numstat",
                    "-z",
                    "--format=",
                    oid,
                    "--",
                ],
            )
            .unwrap_or_default();
        let namestatus_bytes = self
            .run_git_bytes(
                repo,
                &[
                    "-c",
                    "core.quotePath=false",
                    "show",
                    "-m",
                    "--first-parent",
                    "--name-status",
                    "-z",
                    "--format=",
                    oid,
                    "--",
                ],
            )
            .unwrap_or_default();

        let mut status_map: std::collections::HashMap<String, (String, Option<String>)> =
            std::collections::HashMap::new();
        let mut ns_tokens = namestatus_bytes
            .split(|&b| b == 0)
            .map(|b| String::from_utf8_lossy(b).into_owned());
        while let Some(st) = ns_tokens.next() {
            if st.is_empty() {
                continue;
            }
            if st.starts_with('R') || st.starts_with('C') {
                if let (Some(old_p), Some(new_p)) = (ns_tokens.next(), ns_tokens.next()) {
                    status_map.insert(new_p, (st, Some(old_p)));
                }
            } else if let Some(p) = ns_tokens.next() {
                status_map.insert(p, (st, None));
            }
        }

        let mut files = Vec::new();
        let mut num_tokens = numstat_bytes
            .split(|&b| b == 0)
            .map(|b| String::from_utf8_lossy(b).into_owned());
        while let Some(rec) = num_tokens.next() {
            if rec.is_empty() {
                continue;
            }
            let mut cols = rec.splitn(3, '\t');
            let (Some(add_s), Some(del_s), Some(path_part)) =
                (cols.next(), cols.next(), cols.next())
            else {
                continue;
            };
            let additions = add_s.parse::<usize>().unwrap_or(0);
            let deletions = del_s.parse::<usize>().unwrap_or(0);

            let (path, mut orig_path) = if path_part.is_empty() {
                // `git show --numstat -z` emits an empty 3rd tab field before `\0old\0new\0` on renames/copies
                let Some(old_p) = num_tokens.next() else {
                    continue;
                };
                let Some(new_p) = num_tokens.next() else {
                    continue;
                };
                (new_p, Some(old_p))
            } else {
                (path_part.to_string(), None)
            };

            let (status, map_orig) = status_map
                .get(&path)
                .cloned()
                .unwrap_or_else(|| ("M".to_string(), None));
            if orig_path.is_none() {
                orig_path = map_orig;
            }
            files.push(CommitFileDelta {
                status,
                path,
                orig_path,
                additions,
                deletions,
            });
        }
        Ok((body.trim().to_string(), files))
    }

    pub fn read_commit_file_pair(
        &mut self,
        repo: &Path,
        oid: &str,
        path: &str,
    ) -> Result<(FileContent, FileContent)> {
        self.read_commit_file_pair_with_orig(repo, oid, path, None)
    }

    pub fn read_commit_file_pair_with_orig(
        &mut self,
        repo: &Path,
        oid: &str,
        path: &str,
        orig_path: Option<&str>,
    ) -> Result<(FileContent, FileContent)> {
        let oid = validate_ref_name(oid)?;
        let rel = normalize_repo_rel_posix(path)?;
        let old_rel = match orig_path {
            Some(op) if !op.trim().is_empty() => normalize_repo_rel_posix(op)?,
            _ => rel.clone(),
        };
        let old_fc = self.read_git_content(repo, &format!("{oid}^:{old_rel}"));
        let new_fc = self.read_git_content(repo, &format!("{oid}:{rel}"));
        Ok((old_fc, new_fc))
    }

    // =========================================================================
    // SmartGit Journal & History Rewrite (`smartgit.journal` / `dlgSgHistory*`)
    // =========================================================================

    /// Squash the top `count` commits on `HEAD` into a single commit with `new_message`.
    pub fn journal_squash_top_commits(
        &mut self,
        repo: &Path,
        count: usize,
        new_message: &str,
    ) -> Result<()> {
        if count < 2 {
            bail!("Select at least 2 commits to squash.");
        }
        let target = format!("HEAD~{count}");
        validate_ref_name(&target)?;
        self.run_git(repo, &["reset", "--soft", &target, "--"])?;
        self.run_git(
            repo,
            &["-c", "commit.cleanup=verbatim", "commit", "-m", new_message],
        )?;
        Ok(())
    }

    /// Reword the HEAD commit message (`dlgSgHistoryEditMessage`).
    pub fn journal_reword_head(&mut self, repo: &Path, new_message: &str) -> Result<()> {
        self.run_git(
            repo,
            &[
                "-c",
                "commit.cleanup=verbatim",
                "commit",
                "--amend",
                "-m",
                new_message,
            ],
        )?;
        Ok(())
    }

    /// Run Git Garbage Collection (`dlgSgGarbageCollector`).
    pub fn run_garbage_collector(&mut self, repo: &Path) -> Result<String> {
        self.run_git(repo, &["gc", "--prune=now"])
    }

    /// Discover private SSH keys inside `~/.ssh/` (`id_ed25519`, `id_rsa`, `id_ecdsa`, etc.).
    pub fn discover_ssh_keys() -> Vec<PathBuf> {
        crate::ssh_keys::list_ssh_key_metadata()
            .unwrap_or_default()
            .into_iter()
            .map(|k| k.private_path)
            .collect()
    }

    /// Test SSH authentication against a Git host or SSH URL (`ssh -T git@<host>`).
    pub fn test_ssh_connection(
        host_or_url: &str,
        private_key: Option<&Path>,
        accept_new_host_key: bool,
    ) -> Result<String> {
        crate::ssh_keys::test_ssh_connection_impl(host_or_url, private_key, accept_new_host_key)
    }

    fn url_encode_cred(raw: &str) -> String {
        let mut out = String::with_capacity(raw.len());
        for b in raw.bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    out.push(b as char);
                }
                _ => {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
        }
        out
    }

    fn strip_url_credentials(url: &str) -> (String, Option<(String, String)>) {
        let trimmed = url.trim();
        let bytes = trimmed.as_bytes();
        let scheme_len = ["https://", "http://"]
            .iter()
            .find(|s| bytes.len() >= s.len() && bytes[..s.len()].eq_ignore_ascii_case(s.as_bytes()))
            .map(|s| s.len());
        let Some(slen) = scheme_len else {
            return (trimmed.to_string(), None);
        };
        let scheme = &trimmed[..slen];
        let after_scheme = &trimmed[slen..];
        let split_idx = after_scheme
            .find(['/', '?', '#'])
            .unwrap_or(after_scheme.len());
        let (authority, rest) = after_scheme.split_at(split_idx);
        let Some((userinfo, host)) = authority.rsplit_once('@') else {
            return (trimmed.to_string(), None);
        };
        let (user, pass) = match userinfo.split_once(':') {
            Some((u, p)) => (u.to_string(), p.to_string()),
            None => (userinfo.to_string(), String::new()),
        };
        (format!("{scheme}{host}{rest}"), Some((user, pass)))
    }

    fn extract_http_host_authority(url: &str) -> Option<String> {
        let trimmed = url.trim();
        let bytes = trimmed.as_bytes();
        let slen = ["https://", "http://"]
            .iter()
            .find(|s| bytes.len() >= s.len() && bytes[..s.len()].eq_ignore_ascii_case(s.as_bytes()))
            .map(|s| s.len())?;
        let after_scheme = &trimmed[slen..];
        let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
        let host = authority.rsplit('@').next().unwrap_or("").trim();
        if host.is_empty() {
            None
        } else {
            Some(host.to_ascii_lowercase())
        }
    }

    /// Clone a remote repository into `target_dir` using `CloneAuth` (`Anonymous`, `StoredToken`, `UsernamePassword`, or `Ssh`)
    /// and `CloneOptions`. Uses `GIT_ASKPASS` + `GIT_CONFIG_COUNT` so tokens never appear in `argv` or `.git/config`.
    pub fn clone_repository(
        url: &str,
        target_dir: &Path,
        auth: &CloneAuth,
        opts: &CloneOptions,
    ) -> Result<String> {
        let validated_url = validate_clone_url(url)?;
        let (clean_url, embedded_creds) = Self::strip_url_credentials(&validated_url);
        let expected_host = Self::extract_http_host_authority(&clean_url);

        if let Ok(meta) = fs::symlink_metadata(target_dir) {
            if !meta.is_dir() {
                bail!(
                    "Destination directory already exists and is not empty: {}",
                    target_dir.display()
                );
            }
            if fs::read_dir(target_dir)?.next().is_some() {
                bail!(
                    "Destination directory already exists and is not empty: {}",
                    target_dir.display()
                );
            }
        }
        let existed_before = target_dir.exists();

        let engine = Self::new();
        let mut common_args: Vec<String> = vec!["clone".to_string(), "--progress".to_string()];
        if opts.recurse_submodules {
            common_args.push("--recurse-submodules".to_string());
        }
        if let Some(br) = opts
            .branch
            .as_ref()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            validate_ref_name(br)?;
            common_args.push("--branch".to_string());
            common_args.push(br.to_string());
        }
        if let Some(depth) = opts.shallow_depth.filter(|&d| d > 0) {
            if Path::new(&clean_url).is_dir() {
                common_args.push("--no-local".to_string());
            }
            common_args.push("--depth".to_string());
            common_args.push(depth.to_string());
        }
        if opts.partial_clone_blobless {
            common_args.push("--filter=blob:none".to_string());
        }
        if opts.sparse_cone {
            common_args.push("--sparse".to_string());
        }

        let ssh_cmd_override = match auth {
            CloneAuth::Ssh {
                private_key_path,
                accept_new_host_key,
            } => Some(build_git_ssh_command(
                private_key_path.as_deref(),
                *accept_new_host_key,
            )?),
            _ => None,
        };

        if let Some(parent) = target_dir.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        let run_clone_attempt = |extra_env: &[(String, String)],
                                 ssh_cmd: Option<&str>,
                                 extra_secrets: &[&str]|
         -> std::result::Result<String, String> {
            let mut cmd = Command::new(&engine.git_executable);
            cmd.stdin(Stdio::null())
                .env("GIT_TERMINAL_PROMPT", "0")
                .env("GCM_INTERACTIVE", "never")
                .env("GIT_ASKPASS", "echo")
                .env("SSH_ASKPASS", "echo")
                .env("SSH_ASKPASS_REQUIRE", "never")
                .env("LC_ALL", "C")
                .env("GIT_SSH_COMMAND", ssh_cmd.unwrap_or(DEFAULT_GIT_SSH_COMMAND));
            for (k, v) in extra_env {
                cmd.env(k, v);
            }
            cmd.args([
                "-c",
                "http.lowSpeedLimit=1000",
                "-c",
                "http.lowSpeedTime=20",
            ]);
            for a in &common_args {
                cmd.arg(a);
            }
            cmd.arg("--").arg(&clean_url).arg(target_dir);
            let out = cmd
                .output()
                .map_err(|e| redact_secrets(&e.to_string(), extra_secrets))?;
            let stdout = redact_secrets(&String::from_utf8_lossy(&out.stdout), extra_secrets);
            let stderr = redact_secrets(&String::from_utf8_lossy(&out.stderr), extra_secrets);
            if out.status.success() {
                Ok(format!("{stdout}\n{stderr}").trim().to_string())
            } else {
                Err(stderr.trim().to_string())
            }
        };

        let emb_pass = embedded_creds
            .as_ref()
            .map(|(_, p)| p.as_str())
            .filter(|p| !p.is_empty());

        let result_msg = match auth {
            CloneAuth::Anonymous => {
                if let Some((emb_u, emb_p)) = &embedded_creds {
                    let askpass = EphemeralAskpass::create()?;
                    let u = if emb_u.is_empty() { "oauth2" } else { emb_u.as_str() };
                    let extra_env =
                        askpass.env_pairs_for_host(u, emb_p, expected_host.as_deref());
                    let extra_secrets: Vec<&str> = emb_pass.into_iter().collect();
                    run_clone_attempt(&extra_env, None, &extra_secrets)
                        .map_err(|e| anyhow::anyhow!("{e}"))?
                } else {
                    run_clone_attempt(&[], None, &[])
                        .map_err(|e| anyhow::anyhow!("{e}"))?
                }
            }
            CloneAuth::UsernamePassword { username, password } => {
                let askpass = EphemeralAskpass::create()?;
                let u = if username.trim().is_empty() {
                    "oauth2"
                } else {
                    username.trim()
                };
                let secret = password.trim();
                let extra_env =
                    askpass.env_pairs_for_host(u, secret, expected_host.as_deref());
                let mut extra_secrets = vec![secret];
                if let Some(ep) = emb_pass {
                    extra_secrets.push(ep);
                }
                run_clone_attempt(&extra_env, None, &extra_secrets)
                    .map_err(|e| anyhow::anyhow!("{e}"))?
            }
            CloneAuth::StoredToken {
                kind,
                username,
                token,
            } => {
                let askpass = EphemeralAskpass::create()?;
                let tok = token.trim();
                let u_trim = username.trim();
                let candidate_users: Vec<&str> = match kind {
                    HostingProviderKind::Bitbucket => {
                        if !u_trim.is_empty() && u_trim != "x-token-auth" {
                            vec!["x-token-auth", u_trim]
                        } else {
                            vec!["x-token-auth"]
                        }
                    }
                    HostingProviderKind::GitLab => {
                        if !u_trim.is_empty() {
                            vec!["oauth2", u_trim]
                        } else {
                            vec!["oauth2"]
                        }
                    }
                    HostingProviderKind::GitHub => {
                        if !u_trim.is_empty() {
                            vec!["x-access-token", u_trim, "oauth2"]
                        } else {
                            vec!["x-access-token", "oauth2"]
                        }
                    }
                    HostingProviderKind::AzureDevOps => {
                        if !u_trim.is_empty() {
                            vec!["pat", u_trim, "x-access-token"]
                        } else {
                            vec!["pat", "x-access-token"]
                        }
                    }
                    HostingProviderKind::Codeberg
                    | HostingProviderKind::GiteaForgejo
                    | HostingProviderKind::SelfHostedGit => {
                        if !u_trim.is_empty() {
                            vec![u_trim, "oauth2", "x-access-token"]
                        } else {
                            vec!["oauth2", "x-access-token"]
                        }
                    }
                };
                let mut last_err = String::new();
                let mut ok_out = None;
                let mut extra_secrets = vec![tok];
                if let Some(ep) = emb_pass {
                    extra_secrets.push(ep);
                }
                for cu in candidate_users {
                    let extra_env =
                        askpass.env_pairs_for_host(cu, tok, expected_host.as_deref());
                    match run_clone_attempt(&extra_env, None, &extra_secrets) {
                        Ok(out) => {
                            ok_out = Some(out);
                            break;
                        }
                        Err(e) => {
                            last_err = e;
                            if !existed_before
                                && target_dir.exists()
                                && !target_dir.join(".git").exists()
                            {
                                let _ = fs::remove_dir_all(target_dir);
                            }
                        }
                    }
                }
                ok_out.ok_or_else(|| anyhow::anyhow!("{last_err}"))?
            }
            CloneAuth::Ssh { .. } => {
                let extra_secrets: Vec<&str> = emb_pass.into_iter().collect();
                run_clone_attempt(&[], ssh_cmd_override.as_deref(), &extra_secrets)
                    .map_err(|e| anyhow::anyhow!("{e}"))?
            }
        };

        // Verify `.git/config` has the clean URL without embedded credentials
        if target_dir.join(".git").exists() && clean_url != validated_url {
            let _ = Command::new(&engine.git_executable)
                .current_dir(target_dir)
                .args(["remote", "set-url", "origin", "--", &clean_url])
                .output();
        }

        Ok(result_msg)
    }

    /// Discover all Git repositories inside a root directory (up to depth 3) (`dlgSgRepositoriesSearch`).
    pub fn discover_repositories(root: &Path, max_depth: usize) -> Vec<PathBuf> {
        let mut found = Vec::new();
        Self::walk_for_repos(root, 0, max_depth, &mut found);
        found.sort();
        found
    }

    fn walk_for_repos(dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<PathBuf>) {
        if depth > max_depth {
            return;
        }
        if dir.join(".git").exists() {
            out.push(dir.to_path_buf());
            return;
        }
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
                    if !name.starts_with('.') && name != "target" && name != "node_modules" {
                        Self::walk_for_repos(&path, depth + 1, max_depth, out);
                    }
                }
            }
        }
    }

    /// Create a rich multi-branch sample repository with nested directories, tags, stashes, and working tree changes
    /// so CleverGit's Working Tree Window, Directory Tree, Side-by-Side Diff, and Journal can be explored immediately!
    #[cfg(any(test, feature = "demo"))]
    pub fn ensure_sample_repository(repo_path: &Path) -> Result<()> {
        if repo_path.join(".git").exists() && repo_path.join("tests/org.eclipse.swt.tests").exists() {
            return Ok(());
        }
        if repo_path.exists() {
            let _ = fs::remove_dir_all(repo_path);
        }
        for dir in [
            ".github/workflows",
            "binaries",
            "bundles",
            "docs",
            "examples",
            "features",
            "src",
            "tests/org.eclipse.swt.tests",
            "tests/org.eclipse.swt.tests.gtk",
            "tests/org.eclipse.swt.tests.win32",
        ] {
            fs::create_dir_all(repo_path.join(dir))?;
        }

        let mut engine = Self::new();
        engine.run_git(repo_path, &["init", "-b", "main"])?;
        engine.run_git(repo_path, &["config", "user.name", "Alex Rivera"])?;
        engine.run_git(repo_path, &["config", "user.email", "alex@clevergit.dev"])?;

        // Tracked unchanged files across nested directories
        fs::write(repo_path.join(".classpath"), "<classpath kind=\"src\" path=\"src\"/>\n")?;
        fs::write(repo_path.join(".project"), "<projectDescription><name>clevergit</name></projectDescription>\n")?;
        fs::write(repo_path.join("about.html"), "<html><body>CleverGit 26.1</body></html>\n")?;
        fs::write(repo_path.join(".github/workflows/ci.yml"), "name: Rust CI\non: [push, pull_request]\n")?;
        fs::write(repo_path.join("binaries/README.txt"), "Prebuilt native binaries\n")?;
        fs::write(repo_path.join("bundles/bundle.properties"), "bundleName=CleverGit\n")?;
        fs::write(repo_path.join("docs/architecture.md"), "# Architecture\nThree Window Styles: Working Tree, Log, Standard.\n")?;
        fs::write(repo_path.join("examples/demo.rs"), "fn main() { println!(\"CleverGit demo\"); }\n")?;
        fs::write(repo_path.join("features/feature.xml"), "<feature id=\"clevergit.feature\"/>\n")?;
        fs::write(repo_path.join("tests/org.eclipse.swt.tests.gtk/GtkTests.rs"), "pub fn test_gtk() {}\n")?;
        fs::write(repo_path.join("tests/org.eclipse.swt.tests.win32/Win32Tests.rs"), "pub fn test_win32() {}\n")?;

        // Create a 65-line file so Compact Side-by-Side Diff shows `▲ 36 lines hidden ▲ show ▼` and `▲ 11 lines hidden ▲ show ▼`!
        let mut initial_lines = Vec::new();
        for i in 1..=36 {
            initial_lines.push(format!("// Header license & imports line {i:02}"));
        }
        initial_lines.push("pub struct DPIUtilTests {".to_string());
        initial_lines.push("    device_zoom: i32,".to_string());
        initial_lines.push("}".to_string());
        initial_lines.push("".to_string());
        initial_lines.push("impl DPIUtilTests {".to_string());
        initial_lines.push("    pub fn setup(&mut self) {".to_string());
        initial_lines.push("        self.device_zoom = DPIUtil::get_device_zoom();".to_string());
        initial_lines.push("        DPIUtil::set_device_zoom(200);".to_string());
        initial_lines.push("    }".to_string());
        for i in 46..=57 {
            initial_lines.push(format!("    // Unchanged helper context line {i}"));
        }
        initial_lines.push("    pub fn verify_scaling(&self, value_at_200: f32) {".to_string());
        initial_lines.push("        let scaled = DPIUtil::auto_scale_down(value_at_200);".to_string());
        initial_lines.push("        assert_eq!(scaled, DPIUtil::get_device_zoom() as f32);".to_string());
        initial_lines.push("        let _ = DPIUtil::auto_scale_down(100.0);".to_string());
        initial_lines.push("    }".to_string());
        initial_lines.push("}".to_string());

        fs::write(
            repo_path.join("src/engine.rs"),
            initial_lines.join("\n") + "\n",
        )?;
        fs::write(
            repo_path.join("tests/org.eclipse.swt.tests/DPIUtilTests.rs"),
            initial_lines.join("\n") + "\n",
        )?;
        fs::write(
            repo_path.join("tests/org.eclipse.swt.tests/GCGraphicsTests.rs"),
            "pub fn test_gc_graphics() {\n    let zoom = 100;\n    assert_eq!(zoom, 100);\n}\n",
        )?;
        fs::write(
            repo_path.join("README.md"),
            "# CleverGit Core Engine\n\nHigh-performance multi-platform Git client in Rust.\n",
        )?;

        engine.run_git(repo_path, &["add", "-A"])?;
        engine.run_git(repo_path, &["commit", "-m", "Build: Fix formatting and types in Jenkins pipeline"])?;
        engine.run_git(repo_path, &["tag", "-a", "v0.1.0", "-m", "Initial release v0.1.0"])?;

        // Branch `develop`
        engine.run_git(repo_path, &["checkout", "-b", "develop"])?;
        fs::write(
            repo_path.join("src/graph.rs"),
            "pub fn assign_lane_color(lane: usize) -> u32 {\n    const PALETTE: [u32; 4] = [0xD99077, 0xCC9670, 0x5BA687, 0x7EBAE6];\n    PALETTE[lane % PALETTE.len()]\n}\n",
        )?;
        engine.run_git(repo_path, &["add", "-A"])?;
        engine.run_git(repo_path, &["commit", "-m", "[Build] Use Eclipse Platform Bot to commit built binaries"])?;

        // Feature branch 1: `feature/deepgit-blame`
        engine.run_git(repo_path, &["checkout", "-b", "feature/deepgit-blame"])?;
        fs::write(
            repo_path.join("src/deepgit.rs"),
            "pub struct CodeOrigin {\n    pub commit_oid: String,\n    pub confidence: f32,\n}\n\npub fn trace_origin(file: &str, start_line: usize, end_line: usize) -> CodeOrigin {\n    CodeOrigin {\n        commit_oid: format!(\"{file}:{start_line}..{end_line}\"),\n        confidence: 0.96,\n    }\n}\n",
        )?;
        engine.run_git(repo_path, &["add", "-A"])?;
        engine.run_git(repo_path, &["commit", "-m", "[GTK] Safeguard ATK to not be used on GTK 4.x"])?;

        // Advance `develop` in parallel
        engine.run_git(repo_path, &["checkout", "develop"])?;
        fs::write(
            repo_path.join("docs/architecture.md"),
            "# Architecture\nThree Window Styles: Working Tree, Log, Standard.\nIncludes 16-lane DAG Graph.\n",
        )?;
        engine.run_git(repo_path, &["add", "-A"])?;
        engine.run_git(repo_path, &["commit", "-m", "Streamline SnippetLauncher and Working Tree filters"])?;

        // Merge `feature/deepgit-blame` into `develop` with `--no-ff`
        engine.run_git(
            repo_path,
            &["merge", "--no-ff", "feature/deepgit-blame", "-m", "Use Maven 3.9.10 in GHAs"],
        )?;
        engine.run_git(repo_path, &["tag", "build-261057"])?;

        // Feature branch 2: `feature/T-6_New_Branch`
        engine.run_git(repo_path, &["checkout", "-b", "feature/T-6_New_Branch"])?;
        fs::write(
            repo_path.join("src/ai.rs"),
            "pub enum AiProvider {\n    OpenAi,\n    Anthropic,\n    Mistral,\n    Ollama,\n}\n",
        )?;
        engine.run_git(repo_path, &["add", "-A"])?;
        engine.run_git(repo_path, &["commit", "-m", "README.md: add sample changes"])?;

        // Switch back to `develop`, create a Stash, Stage files, and leave multi-hunk unstaged changes
        engine.run_git(repo_path, &["checkout", "develop"])?;
        fs::write(
            repo_path.join("src/stash_experiment.rs"),
            "// Experimental GPU shader cache for commit graph\npub const SHADER_CACHE_MB: usize = 64;\n",
        )?;
        engine.run_git(repo_path, &["add", "src/stash_experiment.rs"])?;
        engine.run_git(repo_path, &["stash", "push", "-m", "WIP: GPU shader cache experiment"])?;

        // Stage a modification in `README.md`
        fs::write(
            repo_path.join("README.md"),
            "# CleverGit Core Engine\n\nHigh-performance multi-platform Git client in Rust.\n\n## Highlights\n- 16-color topological DAG Commit Graph\n- Interactive Hunk & Line Staging + Index Editor\n- 3-Way Conflict Solver & DeepGit Code Archaeology\n",
        )?;
        engine.run_git(repo_path, &["add", "README.md"])?;

        // Modify `src/engine.rs` and `tests/org.eclipse.swt.tests/DPIUtilTests.rs` at lines 40, 44, and 60 so Side-by-Side shows 2 hunks with 36 hidden lines on top and 11 hidden lines in the middle!
        let mut modified_lines = Vec::new();
        for i in 1..=36 {
            modified_lines.push(format!("// Header license & imports line {i:02}"));
        }
        modified_lines.push("pub struct DPIUtilTests {".to_string());
        modified_lines.push("    device_zoom: i32,".to_string());
        modified_lines.push("    pub const ZOOM_200: i32 = 200;".to_string());
        modified_lines.push("}".to_string());
        modified_lines.push("".to_string());
        modified_lines.push("impl DPIUtilTests {".to_string());
        modified_lines.push("    pub fn setup(&mut self) {".to_string());
        modified_lines.push("        self.device_zoom = DPIUtil::get_device_zoom();".to_string());
        modified_lines.push("        DPIUtil::set_device_zoom(Self::ZOOM_200);".to_string());
        modified_lines.push("    }".to_string());
        for i in 46..=57 {
            modified_lines.push(format!("    // Unchanged helper context line {i}"));
        }
        modified_lines.push("    pub fn verify_scaling(&self, value_at_200: f32) {".to_string());
        modified_lines.push("        let scaled = DPIUtil::auto_scale_down(value_at_200);".to_string());
        modified_lines.push("        assert_eq!(scaled, Self::ZOOM_200 as f32);".to_string());
        modified_lines.push("        let _ = DPIUtil::auto_scale_down(100.0);".to_string());
        modified_lines.push("    }".to_string());
        modified_lines.push("}".to_string());

        fs::write(
            repo_path.join("src/engine.rs"),
            modified_lines.join("\n") + "\n",
        )?;
        fs::write(
            repo_path.join("tests/org.eclipse.swt.tests/DPIUtilTests.rs"),
            modified_lines.join("\n") + "\n",
        )?;
        fs::write(
            repo_path.join("tests/org.eclipse.swt.tests/GCGraphicsTests.rs"),
            "pub fn test_gc_graphics() {\n    let zoom = 200;\n    assert_eq!(zoom, 200);\n}\n",
        )?;

        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use cg_core::GitFlowConfig;

    #[test]
    fn test_sample_repo_and_snapshot() {
        let tmp = std::env::temp_dir().join(format!("clevergit_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        GitEngine::ensure_sample_repository(&tmp).expect("create sample repo");

        let mut engine = GitEngine::new();
        let snap = engine.load_snapshot(&tmp, 100).expect("load snapshot");
        assert_eq!(snap.head_branch, "develop");
        assert!(snap.commits.len() >= 5);
        assert!(snap.staged_count() >= 1);
        assert!(snap.modified_count() >= 1);
        assert_eq!(snap.stashes.len(), 1);
        let _ = fs::remove_dir_all(&tmp);
    }

    pub(crate) fn init_temp_git_repo(dir: &Path) -> GitEngine {
        let mut engine = GitEngine::new();
        engine.run_git(dir, &["init", "-b", "main"]).expect("git init");
        engine
            .run_git(dir, &["config", "user.name", "Test User"])
            .expect("config user.name");
        engine
            .run_git(dir, &["config", "user.email", "test@example.com"])
            .expect("config user.email");
        fs::write(dir.join("README.md"), "hello\n").expect("write README");
        engine.run_git(dir, &["add", "README.md"]).expect("git add");
        engine
            .run_git(dir, &["commit", "-m", "initial"])
            .expect("git commit");
        engine
    }

    #[test]
    fn test_git_engine_binary_resolution() {
        let engine = GitEngine::new();
        let exe_str = engine.git_executable().to_string_lossy();
        assert!(
            !exe_str.contains(concat!("/home/", "dmz")),
            "unexpected dev path: {exe_str}"
        );

        assert_eq!(
            GitEngine::resolve_git_executable(None),
            PathBuf::from("git")
        );
        assert_eq!(
            GitEngine::resolve_git_executable(Some(std::ffi::OsString::from("   "))),
            PathBuf::from("git")
        );
        assert_eq!(
            GitEngine::resolve_git_executable(Some(std::ffi::OsString::from("/custom/bin/git"))),
            PathBuf::from("/custom/bin/git")
        );
    }

    #[test]
    fn test_shell_single_quote_and_ssh_command_injection() {
        let payload = "/tmp/a'b $(id) `uname` $HOME";
        let quoted = shell_single_quote(payload);
        assert_eq!(quoted, "'/tmp/a'\\''b $(id) `uname` $HOME'");

        #[cfg(unix)]
        {
            let dir = tempfile::TempDir::new().expect("tempdir");
            let marker = dir.path().join("pwned");
            let inj = format!("foo' $(touch {}) `touch {}`", marker.display(), marker.display());
            let sh_cmd = format!("printf '%s' {}", shell_single_quote(&inj));
            let out = Command::new("sh")
                .arg("-c")
                .arg(&sh_cmd)
                .output()
                .expect("run sh");
            assert!(out.status.success());
            assert_eq!(String::from_utf8_lossy(&out.stdout), inj);
            assert!(!marker.exists(), "command injection marker was created!");
        }

        // Reject missing/empty/newline key paths
        assert!(build_git_ssh_command(Some(Path::new("")), true).is_err());
        assert!(build_git_ssh_command(Some(Path::new("/tmp/a\nb")), true).is_err());
        assert!(build_git_ssh_command(Some(Path::new("/nonexistent/id_ed25519")), true).is_err());

        let dir = tempfile::TempDir::new().expect("tempdir");
        let key_path = dir.path().join("id_test'$(id)");
        fs::write(&key_path, "dummy key").expect("write dummy key");
        let ssh_cmd = build_git_ssh_command(Some(&key_path), true).expect("build_git_ssh_command");
        assert!(ssh_cmd.contains("IdentitiesOnly=yes"));
        assert!(ssh_cmd.contains("'\\''$(id)'"));
    }

    #[test]
    fn test_validate_clone_url() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        for valid in [
            "https://github.com/org/repo.git",
            "HTTPS://GITHUB.COM/org/repo.git",
            "http://127.0.0.1:8080/repo.git",
            "ssh://git@github.com/org/repo.git",
            "git://example.com/repo.git",
            "git@github.com:org/repo.git",
            "http://€",
            "http://é",
            "https://é",
            "git@€xample.com:org/repo.git",
            dir.path().to_str().unwrap(),
        ] {
            assert!(
                validate_clone_url(valid).is_ok(),
                "expected valid clone URL: {valid}"
            );
        }

        for invalid in [
            "",
            "€€€",
            "éééé",
            "€https://example.com",
            "ftp://€",
            "--upload-pack=touch /tmp/pwn",
            "-c core.sshCommand=id",
            concat!("ext::sh ", "-c id"),
            "fd::1",
            "file:///etc/passwd",
            "https://\n",
            "https://",
            "https:///path",
            "foo:bar",
        ] {
            assert!(
                validate_clone_url(invalid).is_err(),
                "expected rejection for clone URL: {invalid:?}"
            );
        }
    }

    #[test]
    fn test_validate_ref_name_and_argument_injection() {
        for valid in [
            "main",
            "feature/foo-1_2",
            "HEAD~1",
            "HEAD^",
            "stash@{0}",
            "v1.0.0",
            "0123456789abcdef0123456789abcdef01234567",
        ] {
            assert!(validate_ref_name(valid).is_ok(), "expected valid ref: {valid}");
        }

        for invalid in [
            "",
            "   ",
            "--exec=id",
            "-D",
            "main..other",
            "a b",
            "a:b",
            "a\nb",
            "a*b",
            "foo.lock",
        ] {
            assert!(
                validate_ref_name(invalid).is_err(),
                "expected invalid ref rejection: {invalid:?}"
            );
        }

        // Integration test against temp git repo
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        // Create branch + second commit + tag + stash
        engine
            .create_branch(repo, "feature/foo", "HEAD", true)
            .expect("create_branch checkout");
        fs::write(repo.join("README.md"), "hello v2\n").expect("update README");
        engine.run_git(repo, &["add", "README.md"]).expect("add");
        engine.commit(repo, "second", false, false, false).expect("commit");
        let head_oid = engine
            .run_git(repo, &["rev-parse", "HEAD"])
            .expect("rev-parse")
            .trim()
            .to_string();
        engine
            .create_tag(repo, "v1.0.0", &head_oid, Some("release"))
            .expect("create_tag");
        let (_body, files) = engine
            .inspect_commit_details(repo, &head_oid)
            .expect("inspect_commit_details");
        assert_eq!(files.len(), 1);
        let (_old_fc, new_fc) = engine
            .read_commit_file_pair(repo, &head_oid, "README.md")
            .expect("read_commit_file_pair");
        assert!(new_fc.text.contains("hello v2"));

        engine.checkout_ref(repo, "main").expect("checkout main");
        engine
            .merge_branch(repo, "feature/foo", true, false)
            .expect("merge_branch");
        engine
            .rename_branch(repo, "feature/foo", "feature/bar")
            .expect("rename_branch");
        engine
            .delete_branch(repo, "feature/bar", true)
            .expect("delete_branch");
        engine.delete_tag(repo, "v1.0.0").expect("delete_tag");

        // Stash workflow
        fs::write(repo.join("README.md"), "stashed edit\n").expect("dirty README");
        engine.stash_save(repo, "wip", false).expect("stash_save");
        engine
            .stash_apply(repo, "stash@{0}", false)
            .expect("stash_apply");
        engine
            .discard_file(repo, "README.md", false)
            .expect("discard_file before stash_branch");
        engine
            .stash_branch(repo, "from-stash", "stash@{0}")
            .expect("stash_branch");
        fs::write(repo.join("README.md"), "another stash\n").expect("dirty README 2");
        engine.stash_save(repo, "wip2", false).expect("stash_save 2");
        engine
            .stash_drop(repo, "stash@{0}")
            .expect("stash_drop");
        engine.checkout_ref(repo, "main").expect("checkout main");
        engine
            .create_branch(repo, "base-reset", "HEAD~1", false)
            .expect("create_branch no checkout");
        engine
            .reset_to_commit(repo, "HEAD", ResetMode::Soft)
            .expect("reset_to_commit");
        engine.rebase_onto(repo, "main").expect("rebase_onto");

        // Reject option injections BEFORE running git
        assert!(engine.checkout_ref(repo, "--exec=evil").is_err());
        assert!(engine.reset_to_commit(repo, "--exec=evil", ResetMode::Hard).is_err());
        assert!(engine.create_branch(repo, "--exec=evil", "HEAD", false).is_err());
        assert!(engine.delete_branch(repo, "--exec=evil", true).is_err());
        assert!(engine.rename_branch(repo, "--exec=evil", "x").is_err());
        assert!(engine.merge_branch(repo, "--exec=evil", false, false).is_err());
        assert!(engine.rebase_onto(repo, "--exec=evil").is_err());
        assert!(engine.cherry_pick(repo, "--exec=evil", false).is_err());
        assert!(engine.revert_commit(repo, "--exec=evil").is_err());
        assert!(engine.create_tag(repo, "--exec=evil", "HEAD", None).is_err());
        assert!(engine.delete_tag(repo, "--exec=evil").is_err());
        assert!(engine.stash_apply(repo, "--exec=evil", false).is_err());
        assert!(engine.stash_drop(repo, "--exec=evil").is_err());
        assert!(engine.stash_branch(repo, "--exec=evil", "stash@{0}").is_err());
        assert!(engine.inspect_commit_details(repo, "--exec=evil").is_err());
        assert!(engine.read_commit_file_pair(repo, "--exec=evil", "README.md").is_err());
    }

    #[test]
    fn test_clone_repository_askpass_no_token_in_git_config_and_redacted_errors() {
        use std::io::Read;
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        let auth_dbg_1 = format!(
            "{:?}",
            CloneAuth::StoredToken {
                kind: HostingProviderKind::GitHub,
                username: "alice".to_string(),
                token: "s3cr3t_tok_99".to_string(),
            }
        );
        let auth_dbg_2 = format!(
            "{:?}",
            CloneAuth::UsernamePassword {
                username: "alice".to_string(),
                password: "pw_secret_77".to_string(),
            }
        );
        assert!(auth_dbg_1.contains("[REDACTED]") && !auth_dbg_1.contains("s3cr3t_tok_99"));
        assert!(auth_dbg_2.contains("[REDACTED]") && !auth_dbg_2.contains("pw_secret_77"));

        // 1. Ephemeral HTTP 401 server to prove GIT_ASKPASS delivers credentials without argv exposure
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind 401 server");
        let port = listener.local_addr().unwrap().port();
        let captured_headers: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let headers_clone = Arc::clone(&captured_headers);

        let handle = std::thread::spawn(move || {
            for _ in 0..8 {
                if let Ok((mut stream, _)) = listener.accept() {
                    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let has_auth = req.to_ascii_lowercase().contains("authorization:");
                    headers_clone.lock().unwrap().push(req);
                    let resp = "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"clevergit\"\r\nContent-Length: 12\r\nConnection: close\r\n\r\nUnauthorized";
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                    if has_auth {
                        // Continue serving remaining retries from candidate_users
                    }
                }
            }
        });

        let dir = tempfile::TempDir::new().expect("tempdir");
        let askpass_dir = dir.path().join("askpass_scope");
        fs::create_dir_all(&askpass_dir).expect("mkdir askpass_scope");
        let _askpass_guard = ScopedTestAskpassDir::enter(&askpass_dir);
        let clone_target = dir.path().join("cloned_http");
        let res = GitEngine::clone_repository(
            &format!("http://127.0.0.1:{port}/org/repo.git"),
            &clone_target,
            &CloneAuth::StoredToken {
                kind: HostingProviderKind::GitHub,
                username: "alice".to_string(),
                token: "s3cr3t_tok_99".to_string(),
            },
            &CloneOptions::default(),
        );
        // Connect briefly to wake any remaining accept iteration if needed
        let _ = std::net::TcpStream::connect(("127.0.0.1", port));
        drop(handle);

        let err_msg = res.expect_err("401 clone should fail").to_string();
        assert!(!err_msg.contains("s3cr3t_tok_99"), "token leaked in err: {err_msg}");

        // Verify Authorization: Basic header was sent (GIT_ASKPASS worked)
        let reqs = captured_headers.lock().unwrap();
        let saw_basic = reqs.iter().any(|r| {
            r.lines()
                .any(|l| l.to_ascii_lowercase().starts_with("authorization: basic "))
        });
        assert!(saw_basic, "expected GIT_ASKPASS to supply Authorization: Basic header, got: {reqs:?}");

        // 2. Local bare repo clone verifies .git/config has no embedded credentials
        let bare_dir = dir.path().join("bare.git");
        fs::create_dir_all(&bare_dir).expect("mkdir bare");
        let mut engine = GitEngine::new();
        engine.run_git(&bare_dir, &["init", "--bare"]).expect("init bare");

        let work_src = dir.path().join("src_repo");
        fs::create_dir_all(&work_src).expect("mkdir src");
        let mut src_eng = init_temp_git_repo(&work_src);
        src_eng
            .run_git(
                &work_src,
                &["remote", "add", "origin", bare_dir.to_str().unwrap()],
            )
            .expect("remote add");
        src_eng
            .run_git(&work_src, &["push", "origin", "HEAD"])
            .expect("push to bare");

        let cloned_local = dir.path().join("cloned_local");
        GitEngine::clone_repository(
            bare_dir.to_str().unwrap(),
            &cloned_local,
            &CloneAuth::UsernamePassword {
                username: "alice".to_string(),
                password: "s3cr3t_tok_99".to_string(),
            },
            &CloneOptions::default(),
        )
        .expect("clone local bare");
        let git_cfg = fs::read_to_string(cloned_local.join(".git/config")).expect("read .git/config");
        assert!(!git_cfg.contains("s3cr3t_tok_99"));

        // Verify zero leftover askpass scripts inside this test's isolated askpass directory
        let leftover: Vec<String> = fs::read_dir(&askpass_dir)
            .expect("read askpass_dir")
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            leftover.is_empty(),
            "leftover askpass files in isolated test dir: {leftover:?}"
        );
    }

    #[test]
    fn test_ephemeral_askpass_drop_cleans_up_script() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let askpass = EphemeralAskpass::create_in_dir(dir.path()).expect("create askpass");
        let path = askpass.script_path().to_path_buf();
        assert!(path.starts_with(dir.path()));
        assert!(path.is_file(), "expected askpass script to exist while alive");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).expect("meta").permissions().mode() & 0o777;
            assert_eq!(mode, 0o700, "expected 0700 permissions on askpass script");
        }

        let pairs = askpass.env_pairs("alice", "secret_val");
        let git_askpass = pairs
            .iter()
            .find(|(k, _)| k == "GIT_ASKPASS")
            .map(|(_, v)| v.as_str());
        assert_eq!(git_askpass, Some(path.to_string_lossy().as_ref()));

        drop(askpass);
        assert!(
            !path.exists(),
            "expected EphemeralAskpass Drop to delete script at {}",
            path.display()
        );
    }

    #[test]
    fn test_redact_secrets_in_run_git_and_run_git_with_stdin() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let mut engine = init_temp_git_repo(dir.path());

        let err1 = engine
            .run_git(
                dir.path(),
                &["ls-remote", "https://user:supersecret@127.0.0.1:1/repo.git"],
            )
            .expect_err("should fail");
        let s1 = err1.to_string();
        assert!(s1.contains("[REDACTED]") && !s1.contains("supersecret"));
        let log1 = engine.command_log.last().unwrap();
        assert!(log1.command_line.contains("[REDACTED]") && !log1.command_line.contains("supersecret"));
        assert!(!log1.stderr_preview.contains("supersecret"));

        let err2 = engine
            .run_git_with_stdin(
                dir.path(),
                &["apply", "https://ghp_token123@example.com/repo.git"],
                "invalid patch",
            )
            .expect_err("should fail");
        let s2 = err2.to_string();
        assert!(s2.contains("[REDACTED]") && !s2.contains("ghp_token123"));
        let log2 = engine.command_log.last().unwrap();
        assert!(log2.command_line.contains("[REDACTED]") && !log2.command_line.contains("ghp_token123"));
        assert!(!log2.stderr_preview.contains("ghp_token123"));

        let custom = redact_secrets(
            "Authorization: Bearer tok_abc\nurl=https://my_pat@host/x.git\nraw=my_extra_secret",
            &["my_extra_secret"],
        );
        assert!(!custom.contains("tok_abc"));
        assert!(!custom.contains("my_pat"));
        assert!(!custom.contains("my_extra_secret"));
        assert!(custom.contains("[REDACTED]"));
    }

    #[test]
    fn test_resolve_repo_subpath_and_traversal_guards() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path().join("repo");
        let outside = dir.path().join("outside.txt");
        fs::create_dir_all(&repo).expect("mkdir repo");
        fs::write(&outside, "secret outside").expect("write outside");
        let mut engine = init_temp_git_repo(&repo);

        // Valid relative paths
        assert!(resolve_repo_subpath(&repo, "README.md").is_ok());
        assert!(resolve_repo_subpath(&repo, "./README.md").is_ok());
        assert!(resolve_repo_subpath(&repo, ".github/workflows/ci.yml").is_ok());
        assert!(resolve_repo_subpath(&repo, "new_dir/new_file.txt").is_ok());

        // Rejected traversal / internal / absolute paths
        for bad in [
            "",
            "/etc/passwd",
            "../outside.txt",
            "sub/../../outside.txt",
            "..\\outside.txt",
            ".git/config",
            ".GIT/hooks/pre-commit",
            "sub/.git/HEAD",
            "C:\\Windows\\win.ini",
        ] {
            assert!(
                resolve_repo_subpath(&repo, bad).is_err(),
                "expected traversal rejection for {bad:?}"
            );
        }

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, repo.join("escape_link")).expect("symlink");
            assert!(resolve_repo_subpath(&repo, "escape_link").is_err());
        }

        // Integration: engine methods reject traversal without touching outside.txt
        assert!(engine.discard_file(&repo, "../outside.txt", true).is_err());
        assert!(engine.discard_file(&repo, ".git/config", true).is_err());
        assert!(
            engine
                .write_index_and_worktree(&repo, "../outside.txt", "pwn", Some("pwn"))
                .is_err()
        );
        assert!(engine.read_file_pair(&repo, "../outside.txt", false).is_err());
        assert_eq!(fs::read_to_string(&outside).unwrap(), "secret outside");
    }

    #[cfg(unix)]
    #[test]
    fn test_resolve_repo_subpath_blocks_dot_git_symlinks() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo).expect("mkdir repo");
        let mut engine = init_temp_git_repo(&repo);

        let cfg_before = fs::read_to_string(repo.join(".git/config")).expect("read .git/config");
        std::os::unix::fs::symlink(repo.join(".git/config"), repo.join("innocent_cfg_link"))
            .expect("symlink cfg");
        std::os::unix::fs::symlink(repo.join(".git/hooks"), repo.join("innocent_hooks_link"))
            .expect("symlink hooks");
        std::os::unix::fs::symlink(repo.join(".git"), repo.join("innocent_dotgit_link"))
            .expect("symlink .git");

        assert!(resolve_repo_subpath(&repo, "innocent_cfg_link").is_err());
        assert!(resolve_repo_subpath(&repo, "innocent_hooks_link").is_err());
        assert!(resolve_repo_subpath(&repo, "innocent_hooks_link/pre-commit").is_err());
        assert!(resolve_repo_subpath(&repo, "innocent_dotgit_link").is_err());
        assert!(resolve_repo_subpath(&repo, "innocent_dotgit_link/HEAD").is_err());

        assert!(
            engine
                .write_index_and_worktree(
                    &repo,
                    "innocent_hooks_link/pre-commit",
                    "#!/bin/sh\nid\n",
                    Some("#!/bin/sh\nid\n"),
                )
                .is_err()
        );
        assert!(!repo.join(".git/hooks/pre-commit").exists());
        assert!(engine.read_file_pair(&repo, "innocent_cfg_link", false).is_err());
        assert!(
            engine
                .discard_file(&repo, "innocent_hooks_link/pre-commit", true)
                .is_err()
        );
        engine
            .discard_file(&repo, "innocent_cfg_link", true)
            .expect("discarding untracked leaf symlink must unlink symlink without touching .git/config");
        assert!(!repo.join("innocent_cfg_link").exists());
        assert!(repo.join(".git/config").is_file());
        assert_eq!(
            fs::read_to_string(repo.join(".git/config")).expect("read .git/config after"),
            cfg_before
        );
    }

    #[test]
    fn test_remote_git_instead_of_overrides_legacy_embedded_credentials() {
        use std::io::Read;
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        fn decode_b64_ascii(input: &str) -> Option<String> {
            fn val(b: u8) -> Option<u8> {
                match b {
                    b'A'..=b'Z' => Some(b - b'A'),
                    b'a'..=b'z' => Some(b - b'a' + 26),
                    b'0'..=b'9' => Some(b - b'0' + 52),
                    b'+' => Some(62),
                    b'/' => Some(63),
                    _ => None,
                }
            }
            let bytes: Vec<u8> = input
                .trim()
                .bytes()
                .take_while(|&b| b != b'=')
                .collect();
            let mut out = Vec::new();
            let mut i = 0;
            while i + 1 < bytes.len() {
                let a = val(bytes[i])?;
                let b = val(bytes[i + 1])?;
                out.push((a << 2) | (b >> 4));
                if i + 2 < bytes.len() {
                    let c = val(bytes[i + 2])?;
                    out.push((b << 4) | (c >> 2));
                    if i + 3 < bytes.len() {
                        let d = val(bytes[i + 3])?;
                        out.push((c << 6) | d);
                    }
                    i += 4;
                } else {
                    break;
                }
            }
            String::from_utf8(out).ok()
        }

        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind http server");
        let port = listener.local_addr().unwrap().port();
        let captured_auth: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let auth_clone = Arc::clone(&captured_auth);

        let handle = std::thread::spawn(move || {
            for _ in 0..10 {
                if let Ok((mut stream, _)) = listener.accept() {
                    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    for line in req.lines() {
                        if let Some(rest) = line
                            .strip_prefix("Authorization: Basic ")
                            .or_else(|| line.strip_prefix("authorization: basic "))
                            && let Some(decoded) = decode_b64_ascii(rest)
                        {
                            auth_clone.lock().unwrap().push(decoded);
                        }
                    }
                    let resp = "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"clevergit\"\r\nContent-Length: 12\r\nConnection: close\r\n\r\nUnauthorized";
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                }
            }
        });

        let askpass_dir = tempfile::TempDir::new().expect("askpass tempdir");
        let _askpass_guard = ScopedTestAskpassDir::enter(askpass_dir.path());
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);
        let legacy_url = format!("http://u:OLD_CFG_PASS@127.0.0.1:{port}/org/repo.git");
        engine
            .run_git(repo, &["remote", "add", "origin", &legacy_url])
            .expect("remote add origin");
        let log_len_before_fetch = engine.command_log.len();

        let err = engine
            .fetch_all_with_auth(
                repo,
                Some(&CloneAuth::StoredToken {
                    kind: HostingProviderKind::GitHub,
                    username: "alice".to_string(),
                    token: "NEW_TOKEN_123".to_string(),
                }),
            )
            .expect_err("401 fetch should fail");

        let _ = std::net::TcpStream::connect(("127.0.0.1", port));
        drop(handle);

        let auths = captured_auth.lock().unwrap();
        assert!(
            auths.iter().any(|a| a.ends_with(":NEW_TOKEN_123")),
            "expected NEW_TOKEN_123 via GIT_ASKPASS + insteadOf rewrite, got: {auths:?}"
        );
        assert!(
            auths.iter().all(|a| !a.contains("OLD_CFG_PASS")),
            "legacy OLD_CFG_PASS must be overridden by insteadOf, got: {auths:?}"
        );

        let err_msg = err.to_string();
        assert!(!err_msg.contains("OLD_CFG_PASS"), "leaked OLD_CFG_PASS in err: {err_msg}");
        assert!(!err_msg.contains("NEW_TOKEN_123"), "leaked NEW_TOKEN_123 in err: {err_msg}");
        for rec in &engine.command_log[log_len_before_fetch..] {
            assert!(!rec.command_line.contains("OLD_CFG_PASS"));
            assert!(!rec.command_line.contains("NEW_TOKEN_123"));
            assert!(!rec.stdout_preview.contains("OLD_CFG_PASS"));
            assert!(!rec.stderr_preview.contains("OLD_CFG_PASS"));
            assert!(!rec.stderr_preview.contains("NEW_TOKEN_123"));
        }
    }

    #[test]
    fn test_git_flow_validates_config_branches_and_handles_develop_or_main() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        let bad_develop = GitFlowConfig {
            develop_branch: "--help".to_string(),
            ..GitFlowConfig::default()
        };
        assert!(engine.git_flow_start_feature(repo, &bad_develop, "login").is_err());
        assert!(
            engine
                .git_flow_finish_feature(repo, &bad_develop, "feature/login")
                .is_err()
        );

        let bad_main = GitFlowConfig {
            main_branch: "--exec=id".to_string(),
            ..GitFlowConfig::default()
        };
        assert!(
            engine
                .git_flow_finish_feature(repo, &bad_main, "feature/login")
                .is_err()
        );

        // Valid Git-Flow feature start & finish
        let cfg = GitFlowConfig::default();
        engine.create_branch(repo, &cfg.develop_branch, "HEAD", true).expect("create develop");
        engine.git_flow_start_feature(repo, &cfg, "auth").expect("start feature");
        fs::write(repo.join("auth.txt"), "ok\n").expect("write auth");
        engine.run_git(repo, &["add", "auth.txt"]).expect("add auth");
        engine.commit(repo, "feat: auth", false, false, false).expect("commit auth");
        engine
            .git_flow_finish_feature(repo, &cfg, "feature/auth")
            .expect("finish feature");
        assert!(repo.join("auth.txt").exists());
    }

    #[test]
    fn test_strip_url_credentials_and_uppercase_origin_utf8_safe() {
        assert_eq!(
            GitEngine::strip_url_credentials("€€€"),
            ("€€€".to_string(), None)
        );
        assert_eq!(
            GitEngine::strip_url_credentials("éééé"),
            ("éééé".to_string(), None)
        );
        assert_eq!(
            GitEngine::strip_url_credentials("http://€"),
            ("http://€".to_string(), None)
        );
        assert_eq!(
            GitEngine::strip_url_credentials("http://é"),
            ("http://é".to_string(), None)
        );
        assert_eq!(
            GitEngine::strip_url_credentials("https://é"),
            ("https://é".to_string(), None)
        );
        assert_eq!(
            GitEngine::strip_url_credentials("git@€xample.com:org/repo.git"),
            ("git@€xample.com:org/repo.git".to_string(), None)
        );
        assert_eq!(
            GitEngine::strip_url_credentials("http://alice:p4ss@€xample.com/org/repo.git"),
            (
                "http://€xample.com/org/repo.git".to_string(),
                Some(("alice".to_string(), "p4ss".to_string()))
            )
        );
        assert_eq!(
            GitEngine::strip_url_credentials("HTTPS://u:OLD_PASS@example.com/org/repo.git"),
            (
                "HTTPS://example.com/org/repo.git".to_string(),
                Some(("u".to_string(), "OLD_PASS".to_string()))
            )
        );

        let askpass_dir = tempfile::TempDir::new().expect("askpass tempdir");
        let _askpass_guard = ScopedTestAskpassDir::enter(askpass_dir.path());
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        // Multi-byte UTF-8 IDN origin URLs must not panic in run_remote_git_with_auth
        for utf8_origin in ["http://€", "http://é"] {
            let _ = engine.run_git(repo, &["remote", "remove", "origin"]);
            engine
                .run_git(repo, &["remote", "add", "origin", utf8_origin])
                .expect("remote add utf8 origin");
            let res = engine.fetch_all_with_auth(repo, None);
            assert!(res.is_err(), "expected git fetch error for {utf8_origin}");
        }

        // Uppercase scheme origin must still trigger credential override & redaction
        let _ = engine.run_git(repo, &["remote", "remove", "origin"]);
        engine
            .run_git(
                repo,
                &[
                    "remote",
                    "add",
                    "origin",
                    "HTTPS://u:OLD_CFG_PASS@127.0.0.1:1/org/repo.git",
                ],
            )
            .expect("remote add uppercase https origin");
        let log_len_before = engine.command_log.len();
        let err = engine
            .fetch_all_with_auth(
                repo,
                Some(&CloneAuth::StoredToken {
                    kind: HostingProviderKind::GitHub,
                    username: "alice".to_string(),
                    token: "NEW_TOKEN_UPPER".to_string(),
                }),
            )
            .expect_err("fetch against closed port should fail");
        let err_msg = err.to_string();
        assert!(!err_msg.contains("OLD_CFG_PASS"), "leaked OLD_CFG_PASS: {err_msg}");
        assert!(!err_msg.contains("NEW_TOKEN_UPPER"), "leaked NEW_TOKEN_UPPER: {err_msg}");
        for rec in &engine.command_log[log_len_before..] {
            assert!(!rec.command_line.contains("OLD_CFG_PASS"));
            assert!(!rec.command_line.contains("NEW_TOKEN_UPPER"));
            assert!(!rec.stderr_preview.contains("OLD_CFG_PASS"));
            assert!(!rec.stderr_preview.contains("NEW_TOKEN_UPPER"));
        }

        // clone_repository with invalid non-ASCII inputs returns Err without panicking
        assert!(
            GitEngine::clone_repository("€€€", &repo.join("c1"), &CloneAuth::Anonymous, &CloneOptions::default())
                .is_err()
        );
        assert!(
            GitEngine::clone_repository("éééé", &repo.join("c2"), &CloneAuth::Anonymous, &CloneOptions::default())
                .is_err()
        );
    }

    #[test]
    fn test_status_and_ls_files_nul_and_non_ascii_and_no_2000_cap() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        // Create >2,100 tracked files to verify no 2000-entry truncation
        let bulk_dir = repo.join("bulk");
        fs::create_dir_all(&bulk_dir).expect("mkdir bulk");
        for i in 0..2105 {
            fs::write(bulk_dir.join(format!("f_{i:04}.txt")), "ok\n").expect("write bulk");
        }
        let special_name = "café \"quoted\".txt";
        fs::write(repo.join(special_name), "utf8 content\n").expect("write special");
        fs::write(repo.join("old name.txt"), "rename me\n").expect("write old name");
        engine.run_git(repo, &["add", "-A"]).expect("git add");
        engine.commit(repo, "bulk and special", false, false, false).expect("commit");

        // Stage a rename with spaces
        engine
            .run_git(repo, &["mv", "old name.txt", "new name.txt"])
            .expect("git mv");

        let snap = engine.load_snapshot(repo, 50).expect("load_snapshot");
        assert!(
            snap.files.len() >= 2105,
            "expected >= 2105 files without 2000 cap, got {}",
            snap.files.len()
        );
        assert!(
            snap.files.iter().any(|f| f.path == special_name),
            "expected unquoted exact filename {special_name:?}"
        );
        let renamed = snap
            .files
            .iter()
            .find(|f| f.path == "new name.txt")
            .expect("renamed entry");
        assert_eq!(renamed.orig_path.as_deref(), Some("old name.txt"));
    }

    #[test]
    fn test_decorate_full_slash_local_branch() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let bare = dir.path().join("bare.git");
        fs::create_dir_all(&bare).expect("mkdir bare");
        let mut engine = GitEngine::new();
        engine.run_git(&bare, &["init", "--bare", "-b", "main"]).expect("init bare");

        let repo = dir.path().join("work");
        fs::create_dir_all(&repo).expect("mkdir work");
        let mut engine = init_temp_git_repo(&repo);
        engine
            .run_git(&repo, &["remote", "add", "origin", bare.to_str().unwrap()])
            .expect("remote add");
        engine.run_git(&repo, &["push", "-u", "origin", "main"]).expect("push main");

        engine
            .create_branch(&repo, "feature/foo/bar", "HEAD", false)
            .expect("create branch with slashes");

        let snap = engine.load_snapshot(&repo, 50).expect("load_snapshot");
        let head_commit = snap.commits.first().expect("head commit");
        let slash_badge = head_commit
            .refs
            .iter()
            .find(|r| r.full_ref == "refs/heads/feature/foo/bar")
            .expect("feature/foo/bar badge with full_ref");
        assert_eq!(slash_badge.kind, RefBadgeKind::LocalBranch);
        assert_eq!(slash_badge.name, "feature/foo/bar");

        let remote_badge = head_commit
            .refs
            .iter()
            .find(|r| r.full_ref == "refs/remotes/origin/main")
            .expect("origin/main badge");
        assert_eq!(remote_badge.kind, RefBadgeKind::RemoteBranch);
    }

    #[test]
    fn test_detect_active_operation_worktree_and_detached_head() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path().join("main_repo");
        fs::create_dir_all(&repo).expect("mkdir main_repo");
        let mut engine = init_temp_git_repo(&repo);

        // Create two conflicting branches
        engine.create_branch(&repo, "side", "HEAD", true).expect("side");
        fs::write(repo.join("README.md"), "side change\n").expect("write side");
        engine.run_git(&repo, &["add", "README.md"]).expect("add side");
        engine.commit(&repo, "side commit", false, false, false).expect("commit side");

        engine.checkout_ref(&repo, "main").expect("checkout main");
        fs::write(repo.join("README.md"), "main change\n").expect("write main");
        engine.run_git(&repo, &["add", "README.md"]).expect("add main");
        engine.commit(&repo, "main commit", false, false, false).expect("commit main");

        // Linked worktree on `side`
        let wt_path = dir.path().join("wt_side");
        engine
            .run_git(&repo, &["worktree", "add", wt_path.to_str().unwrap(), "side"])
            .expect("worktree add");
        assert!(wt_path.join(".git").is_file(), "worktree .git must be gitdir file");

        // Trigger conflicting merge inside the linked worktree
        let merge_res = engine.merge_branch(&wt_path, "main", false, false);
        assert!(merge_res.is_err(), "expected merge conflict in worktree");
        assert_eq!(
            GitEngine::detect_active_operation(&wt_path),
            ActiveGitOperation::Merging
        );
        engine.abort_active_operation(&wt_path).expect("abort merge");
        assert_eq!(
            GitEngine::detect_active_operation(&wt_path),
            ActiveGitOperation::None
        );

        // Detached HEAD check on main repo
        let head_oid = engine
            .run_git(&repo, &["rev-parse", "HEAD"])
            .expect("rev-parse")
            .trim()
            .to_string();
        engine
            .run_git(&repo, &["checkout", "--detach", &head_oid])
            .expect("checkout detach");
        let snap = engine.load_snapshot(&repo, 50).expect("load_snapshot");
        assert!(snap.is_detached_head);
    }

    #[test]
    fn test_branch_ahead_behind_all_branches_and_separate_push_url() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let bare = dir.path().join("bare.git");
        fs::create_dir_all(&bare).expect("mkdir bare");
        let mut bare_eng = GitEngine::new();
        bare_eng.run_git(&bare, &["init", "--bare", "-b", "main"]).expect("init bare");

        // Seed remote from repo_a
        let repo_a = dir.path().join("repo_a");
        fs::create_dir_all(&repo_a).expect("mkdir repo_a");
        let mut eng_a = init_temp_git_repo(&repo_a);
        eng_a
            .run_git(&repo_a, &["remote", "add", "origin", bare.to_str().unwrap()])
            .expect("remote add");
        eng_a.run_git(&repo_a, &["push", "-u", "origin", "main"]).expect("push main");
        eng_a.create_branch(&repo_a, "topic", "HEAD", true).expect("topic");
        fs::write(repo_a.join("t0.txt"), "0\n").expect("write t0");
        eng_a.run_git(&repo_a, &["add", "t0.txt"]).expect("add t0");
        eng_a.commit(&repo_a, "t0", false, false, false).expect("commit t0");
        eng_a.run_git(&repo_a, &["push", "-u", "origin", "topic"]).expect("push topic");

        // Advance `origin/topic` by 1 commit from a second clone
        let repo_b = dir.path().join("repo_b");
        GitEngine::clone_repository(
            bare.to_str().unwrap(),
            &repo_b,
            &CloneAuth::Anonymous,
            &CloneOptions::default(),
        )
        .expect("clone repo_b");
        let mut eng_b = GitEngine::new();
        eng_b.run_git(&repo_b, &["config", "user.name", "B"]).expect("user.name");
        eng_b.run_git(&repo_b, &["config", "user.email", "b@example.com"]).expect("user.email");
        eng_b.run_git(&repo_b, &["checkout", "topic"]).expect("checkout topic");
        fs::write(repo_b.join("remote.txt"), "r\n").expect("write remote");
        eng_b.run_git(&repo_b, &["add", "remote.txt"]).expect("add remote");
        eng_b.commit(&repo_b, "remote 1", false, false, false).expect("commit remote");
        eng_b.run_git(&repo_b, &["push", "origin", "topic"]).expect("push remote");

        // Make `topic` ahead by 2 locally, fetch origin, then checkout `main` so `topic` is non-current!
        fs::write(repo_a.join("l1.txt"), "1\n").expect("write l1");
        eng_a.run_git(&repo_a, &["add", "l1.txt"]).expect("add l1");
        eng_a.commit(&repo_a, "local 1", false, false, false).expect("commit l1");
        fs::write(repo_a.join("l2.txt"), "2\n").expect("write l2");
        eng_a.run_git(&repo_a, &["add", "l2.txt"]).expect("add l2");
        eng_a.commit(&repo_a, "local 2", false, false, false).expect("commit l2");

        eng_a.run_git(&repo_a, &["fetch", "origin"]).expect("fetch origin");
        eng_a.checkout_ref(&repo_a, "main").expect("checkout main");

        let push_url = dir.path().join("push_bare.git");
        eng_a
            .run_git(
                &repo_a,
                &["remote", "set-url", "--push", "origin", push_url.to_str().unwrap()],
            )
            .expect("set-url --push");

        let snap = eng_a.load_snapshot(&repo_a, 50).expect("load_snapshot");
        let topic_br = snap
            .branches_local
            .iter()
            .find(|b| b.name == "topic")
            .expect("topic branch");
        assert!(!topic_br.is_current);
        assert_eq!(topic_br.ahead, 2);
        assert_eq!(topic_br.behind, 1);

        let origin = snap.remotes.iter().find(|r| r.name == "origin").expect("origin");
        assert_ne!(origin.fetch_url, origin.push_url);
        assert_eq!(origin.push_url, push_url.to_str().unwrap());
    }

    #[test]
    fn test_submodule_status_populated() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let sub_src = dir.path().join("sub_src");
        fs::create_dir_all(&sub_src).expect("mkdir sub_src");
        let _ = init_temp_git_repo(&sub_src);

        let repo = dir.path().join("parent");
        fs::create_dir_all(&repo).expect("mkdir parent");
        let mut engine = init_temp_git_repo(&repo);

        engine
            .run_git(
                &repo,
                &[
                    "-c",
                    "protocol.file.allow=always",
                    "submodule",
                    "add",
                    sub_src.to_str().unwrap(),
                    "vendor/sub",
                ],
            )
            .expect("submodule add");
        engine
            .commit(&repo, "add submodule", false, false, false)
            .expect("commit submodule");

        let snap = engine.load_snapshot(&repo, 50).expect("load_snapshot");
        assert_eq!(snap.submodules.len(), 1);
        assert_eq!(snap.submodules[0].path, "vendor/sub");
        assert!(!snap.submodules[0].oid.is_empty());
    }

    #[test]
    fn test_inspect_commit_details_rename_numstat_z() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        fs::write(repo.join("a b.txt"), "hello rename\n").expect("write a b.txt");
        engine.run_git(repo, &["add", "a b.txt"]).expect("add");
        engine.commit(repo, "add a b", false, false, false).expect("commit");

        engine
            .run_git(repo, &["mv", "a b.txt", "c d é.txt"])
            .expect("git mv");
        engine.commit(repo, "rename file", false, false, false).expect("commit rename");

        let head_oid = engine
            .run_git(repo, &["rev-parse", "HEAD"])
            .expect("rev-parse")
            .trim()
            .to_string();
        let (_body, files) = engine
            .inspect_commit_details(repo, &head_oid)
            .expect("inspect_commit_details");
        assert_eq!(files.len(), 1);
        assert!(files[0].status.starts_with('R'));
        assert_eq!(files[0].path, "c d é.txt");
        assert_eq!(files[0].orig_path.as_deref(), Some("a b.txt"));
    }

    #[test]
    fn test_read_file_pair_structured_binary_and_truncated_no_italian() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        let bin_bytes: Vec<u8> = vec![0x89, 0x50, 0x4E, 0x47, 0x00, 0x01, 0x02, 0x03];
        fs::write(repo.join("img.bin"), &bin_bytes).expect("write binary");
        let big_text = "x".repeat(220 * 1024);
        fs::write(repo.join("big.txt"), &big_text).expect("write big text");
        engine.run_git(repo, &["add", "-A"]).expect("add");
        engine.commit(repo, "bin and big", false, false, false).expect("commit");

        let mut bin_bytes_v2 = bin_bytes.clone();
        bin_bytes_v2.push(0x99);
        fs::write(repo.join("img.bin"), &bin_bytes_v2).expect("modify binary");
        fs::write(repo.join("big.txt"), format!("{big_text}tail")).expect("modify big text");

        let (old_bin, new_bin) = engine
            .read_file_pair(repo, "img.bin", false)
            .expect("read_file_pair bin");
        assert!(old_bin.is_binary);
        assert!(new_bin.is_binary);
        assert!(old_bin.text.is_empty());
        assert!(new_bin.text.is_empty());
        assert_eq!(old_bin.raw_bytes, bin_bytes);
        assert_eq!(new_bin.raw_bytes, bin_bytes_v2);

        let (old_big, new_big) = engine
            .read_file_pair(repo, "big.txt", false)
            .expect("read_file_pair big");
        assert!(!old_big.is_binary);
        assert!(old_big.is_truncated);
        assert!(new_big.is_truncated);
        assert!(!old_big.text.contains("File troncato"));
        assert!(!new_big.text.contains("File troncato"));
        assert!(!new_big.text.contains("File di grandi dimensioni"));
    }

    #[test]
    fn test_write_index_and_worktree_preserves_100755_mode() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        let script = repo.join("script.sh");
        fs::write(&script, "#!/bin/sh\necho hi\n").expect("write script");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod 755");
        }
        engine.run_git(repo, &["add", "script.sh"]).expect("add script");
        engine
            .run_git(repo, &["update-index", "--chmod=+x", "script.sh"])
            .expect("chmod +x in index");
        engine.commit(repo, "add executable script", false, false, false).expect("commit");

        engine
            .write_index_and_worktree(
                repo,
                "script.sh",
                "#!/bin/sh\necho index\n",
                Some("#!/bin/sh\necho wt\n"),
            )
            .expect("write_index_and_worktree");

        let stage_out = engine
            .run_git(repo, &["ls-files", "--stage", "--", "script.sh"])
            .expect("ls-files --stage");
        assert!(
            stage_out.starts_with("100755 "),
            "expected 100755 mode preserved, got: {stage_out}"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&script).expect("meta").permissions().mode();
            assert_ne!(mode & 0o111, 0, "expected +x bit preserved on worktree");
        }
    }

    #[cfg(unix)]
    #[test]
    fn test_write_index_and_worktree_rejects_120000_symlink_worktree_overwrite() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        fs::write(repo.join("sym_target.txt"), "ORIGINAL_TARGET\n").expect("write target");
        std::os::unix::fs::symlink("sym_target.txt", repo.join("sym_link.txt"))
            .expect("create symlink");
        fs::write(repo.join("regular.txt"), "reg\n").expect("write regular");
        engine.run_git(repo, &["add", "-A"]).expect("git add");
        engine
            .commit(repo, "commit symlink and target", false, false, false)
            .expect("commit");

        // 1. Passing worktree_content = Some(...) on a 120000 symlink must fail and leave target & index untouched
        let err = engine
            .write_index_and_worktree(
                repo,
                "sym_link.txt",
                "new_target",
                Some("OVERWRITTEN_THROUGH_SYMLINK"),
            )
            .expect_err("must reject worktree write through 120000 symlink");
        assert!(
            err.to_string().contains("symlink"),
            "unexpected error message: {err}"
        );
        assert_eq!(
            fs::read_to_string(repo.join("sym_target.txt")).expect("read sym_target"),
            "ORIGINAL_TARGET\n"
        );
        assert!(
            fs::symlink_metadata(repo.join("sym_link.txt"))
                .expect("lstat sym_link")
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            engine
                .run_git(repo, &["show", ":sym_link.txt"])
                .expect("show :sym_link.txt")
                .trim(),
            "sym_target.txt"
        );

        // 2. Passing worktree_content = None (index-only 120000 update) must succeed cleanly
        engine
            .write_index_and_worktree(repo, "sym_link.txt", "other_target.txt", None)
            .expect("index-only 120000 update must succeed");
        let stage_out = engine
            .run_git(repo, &["ls-files", "--stage", "--", "sym_link.txt"])
            .expect("ls-files --stage");
        assert!(
            stage_out.starts_with("120000 "),
            "expected 120000 mode preserved, got: {stage_out}"
        );
        assert_eq!(
            engine
                .run_git(repo, &["show", ":sym_link.txt"])
                .expect("show updated :sym_link.txt")
                .trim(),
            "other_target.txt"
        );
        assert_eq!(
            fs::read_to_string(repo.join("sym_target.txt")).expect("read sym_target"),
            "ORIGINAL_TARGET\n"
        );

        // 3. Even if index still records 100644, replacing the worktree leaf with a symlink must be rejected
        fs::remove_file(repo.join("regular.txt")).expect("rm regular.txt");
        std::os::unix::fs::symlink("sym_target.txt", repo.join("regular.txt"))
            .expect("replace regular.txt with symlink");
        let err_leaf = engine
            .write_index_and_worktree(repo, "regular.txt", "idx", Some("CORRUPT"))
            .expect_err("must reject worktree write when worktree leaf is a symlink");
        assert!(
            err_leaf.to_string().contains("symlink"),
            "unexpected error message: {err_leaf}"
        );
        assert_eq!(
            fs::read_to_string(repo.join("sym_target.txt")).expect("read sym_target"),
            "ORIGINAL_TARGET\n"
        );
        assert_eq!(
            engine
                .run_git(repo, &["show", ":regular.txt"])
                .expect("show :regular.txt"),
            "reg\n"
        );
    }

    #[test]
    fn test_write_index_and_worktree_special_and_quoted_paths_nul() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        let paths = ["café \"quoted\".txt", "\"leading_quote\".txt"];
        for p in paths {
            fs::write(repo.join(p), "v1\n").expect("write v1");
        }
        engine.run_git(repo, &["add", "-A"]).expect("git add");
        engine
            .commit(repo, "initial special paths", false, false, false)
            .expect("commit");

        for p in paths {
            engine
                .write_index_and_worktree(repo, p, "staged v2\n", Some("worktree v2\n"))
                .unwrap_or_else(|e| panic!("write_index_and_worktree failed for {p:?}: {e}"));
            let staged = engine
                .run_git(repo, &["show", &format!(":{p}")])
                .expect("git show staged");
            assert_eq!(staged, "staged v2\n");
            assert_eq!(
                fs::read_to_string(repo.join(p)).expect("read worktree"),
                "worktree v2\n"
            );
        }
    }

    #[test]
    fn test_inspect_commit_details_stash_uses_first_parent_single_status() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        fs::write(repo.join("app.rs"), "fn main() { println!(\"v1\"); }\n").unwrap();
        engine.run_git(repo, &["add", "-A"]).unwrap();
        engine.commit(repo, "init", false, false, false).unwrap();

        fs::write(repo.join("app.rs"), "fn main() { println!(\"v2\"); }\n").unwrap();
        fs::write(repo.join("untracked.txt"), "hello\n").unwrap();
        engine
            .run_git(repo, &["stash", "push", "-u", "-m", "wip"])
            .unwrap();
        let stash_oid = engine
            .run_git(repo, &["rev-parse", "stash@{0}"])
            .unwrap()
            .trim()
            .to_string();

        let (_body, files) = engine.inspect_commit_details(repo, &stash_oid).unwrap();
        let app = files
            .iter()
            .find(|f| f.path == "app.rs")
            .expect("app.rs in stash diff");
        assert_eq!(
            app.status, "M",
            "expected clean single-parent status 'M', got '{}'",
            app.status
        );
    }

    #[test]
    fn test_fetch_all_prune_with_auth_bare_and_no_remotes() {
        let local_only = tempfile::TempDir::new().expect("local");
        let mut engine = init_temp_git_repo(local_only.path());
        engine
            .fetch_all_prune_with_auth(local_only.path(), None)
            .expect("0-remote fetch should be clean noop");

        let bare = tempfile::TempDir::new().expect("bare");
        let mut bare_eng = GitEngine::new();
        bare_eng
            .run_git(bare.path(), &["init", "--bare", "-b", "main"])
            .expect("bare init");

        let seed = tempfile::TempDir::new().expect("seed");
        let mut seed_eng = init_temp_git_repo(seed.path());
        seed_eng
            .run_git(
                seed.path(),
                &["remote", "add", "origin", bare.path().to_str().expect("utf8")],
            )
            .expect("remote");
        seed_eng
            .run_git(seed.path(), &["push", "-u", "origin", "main"])
            .expect("push main");

        let clone_dir = tempfile::TempDir::new().expect("clone");
        GitEngine::clone_repository(
            bare.path().to_str().expect("utf8"),
            clone_dir.path(),
            &CloneAuth::Anonymous,
            &CloneOptions::default(),
        )
        .expect("clone");

        seed_eng
            .create_branch(seed.path(), "feat/prune-me", "main", false)
            .expect("branch");
        seed_eng
            .run_git(seed.path(), &["push", "origin", "feat/prune-me"])
            .expect("push branch");

        let mut clone_eng = GitEngine::new();
        clone_eng
            .fetch_all_prune_with_auth(clone_dir.path(), None)
            .expect("fetch new branch");
        let r1 = clone_eng
            .run_git(clone_dir.path(), &["branch", "-r"])
            .expect("r1");
        assert!(r1.contains("origin/feat/prune-me"));

        seed_eng
            .run_git(seed.path(), &["push", "origin", "--delete", "feat/prune-me"])
            .expect("delete remote branch");
        clone_eng
            .fetch_all_prune_with_auth(clone_dir.path(), None)
            .expect("fetch prune");
        let r2 = clone_eng
            .run_git(clone_dir.path(), &["branch", "-r"])
            .expect("r2");
        assert!(!r2.contains("origin/feat/prune-me"));
    }

    #[test]
    fn load_repo_quick_status_reports_dirty_ahead_behind_and_missing() {
        let mut engine = GitEngine::new();
        let missing = std::env::temp_dir().join("cg-missing-repo-quick-status-check");
        let _ = std::fs::remove_dir_all(&missing);
        let missing_status = engine.load_repo_quick_status(&missing);
        assert!(missing_status.is_missing);
        assert_eq!(missing_status.dirty_count, 0);

        let bare = tempfile::TempDir::new().expect("bare");
        engine
            .run_git(bare.path(), &["init", "--bare", "-b", "main"])
            .expect("bare init");

        let seed = tempfile::TempDir::new().expect("seed");
        let mut seed_eng = init_temp_git_repo(seed.path());
        seed_eng
            .run_git(
                seed.path(),
                &["remote", "add", "origin", bare.path().to_str().expect("utf8")],
            )
            .expect("remote");
        seed_eng
            .run_git(seed.path(), &["push", "-u", "origin", "main"])
            .expect("push main");

        let clone_dir = tempfile::TempDir::new().expect("clone");
        GitEngine::clone_repository(
            bare.path().to_str().expect("utf8"),
            clone_dir.path(),
            &CloneAuth::Anonymous,
            &CloneOptions::default(),
        )
        .expect("clone");

        // Advance upstream by 1 commit (clone becomes behind=1 after fetch)
        std::fs::write(seed.path().join("up.txt"), "up\n").expect("write up");
        seed_eng
            .run_git(seed.path(), &["add", "up.txt"])
            .expect("add");
        seed_eng
            .run_git(seed.path(), &["commit", "-m", "upstream"])
            .expect("commit");
        seed_eng
            .run_git(seed.path(), &["push", "origin", "main"])
            .expect("push up");

        // Local commit ahead by 2 + 2 dirty files on clone
        let mut clone_eng = GitEngine::new();
        clone_eng
            .fetch_all_prune_with_auth(clone_dir.path(), None)
            .expect("fetch");
        for i in 0..2 {
            std::fs::write(clone_dir.path().join(format!("loc{i}.txt")), "loc\n").expect("loc");
            clone_eng
                .run_git(clone_dir.path(), &["add", "."])
                .expect("add loc");
            clone_eng
                .run_git(clone_dir.path(), &["commit", "-m", "loc"])
                .expect("commit loc");
        }
        std::fs::write(clone_dir.path().join("dirty_a.txt"), "a").expect("dirty a");
        std::fs::write(clone_dir.path().join("dirty_b.txt"), "b").expect("dirty b");

        let qs = clone_eng.load_repo_quick_status(clone_dir.path());
        assert!(!qs.is_missing);
        assert_eq!(qs.head_branch, "main");
        assert_eq!(qs.ahead, 2);
        assert_eq!(qs.behind, 1);
        assert_eq!(qs.dirty_count, 2);
    }

    #[test]
    fn test_clone_repository_refuses_non_empty_target_dir_without_wiping_user_files() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let existing_user_dir = dir.path().join("important_docs");
        fs::create_dir_all(&existing_user_dir).expect("mkdir");
        let precious_file = existing_user_dir.join("notes.txt");
        fs::write(&precious_file, "NEVER WIPE ME\n").expect("write precious");

        let err = GitEngine::clone_repository(
            "http://127.0.0.1:1/org/repo.git",
            &existing_user_dir,
            &CloneAuth::StoredToken {
                kind: HostingProviderKind::GitHub,
                username: "alice".to_string(),
                token: "tok_test_123".to_string(),
            },
            &CloneOptions::default(),
        )
        .expect_err("clone into non-empty directory must fail immediately");
        assert!(
            err.to_string()
                .contains("Destination directory already exists and is not empty"),
            "unexpected error: {err}"
        );
        assert_eq!(
            fs::read_to_string(&precious_file).expect("precious file must survive"),
            "NEVER WIPE ME\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn test_discard_untracked_symlink_to_tracked_dir_unlinks_symlink_without_wiping_target() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        fs::create_dir_all(repo.join("src")).expect("mkdir src");
        fs::write(repo.join("src/main.rs"), "fn main() {}\n").expect("write main.rs");
        engine.stage_file(repo, "src/main.rs").expect("stage");
        engine
            .commit(repo, "add src/main.rs", false, false, false)
            .expect("commit");

        std::os::unix::fs::symlink(repo.join("src"), repo.join("link_to_src"))
            .expect("symlink link_to_src");
        std::os::unix::fs::symlink(repo.join("src"), repo.join("batch_link_to_src"))
            .expect("symlink batch_link_to_src");

        engine
            .discard_file(repo, "link_to_src", true)
            .expect("discard_file untracked symlink");
        assert!(fs::symlink_metadata(repo.join("link_to_src")).is_err());
        assert!(repo.join("src/main.rs").is_file());

        engine
            .discard_files(repo, &[("batch_link_to_src".to_string(), true)])
            .expect("discard_files untracked symlink");
        assert!(fs::symlink_metadata(repo.join("batch_link_to_src")).is_err());
        assert_eq!(
            fs::read_to_string(repo.join("src/main.rs")).expect("src/main.rs intact"),
            "fn main() {}\n"
        );
    }

    #[test]
    fn test_askpass_host_scoping_and_non_origin_https_remote_auth() {
        use std::io::Read;
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        // 1. Direct verification of host-scoped EphemeralAskpass script
        #[cfg(unix)]
        {
            let ask_dir = tempfile::TempDir::new().expect("askpass dir");
            let askpass = EphemeralAskpass::create_in_dir(ask_dir.path()).expect("askpass");
            let pairs =
                askpass.env_pairs_for_host("oauth2", "PRIMARY_SECRET", Some("github.com"));

            let ok_out = Command::new(askpass.script_path())
                .arg("Password for 'https://oauth2@github.com': ")
                .envs(pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())))
                .output()
                .expect("run matching host");
            assert!(ok_out.status.success());
            assert_eq!(String::from_utf8_lossy(&ok_out.stdout).trim(), "PRIMARY_SECRET");

            for evil_prompt in [
                "Password for 'https://evil.example': ",
                "Password for 'https://github.com.evil.example': ",
                "Password for 'https://evil.example/github.com': ",
            ] {
                let denied = Command::new(askpass.script_path())
                    .arg(evil_prompt)
                    .envs(pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())))
                    .output()
                    .expect("run mismatched host");
                assert!(
                    !denied.status.success(),
                    "must deny credential for mismatched prompt {evil_prompt}"
                );
                assert!(
                    !String::from_utf8_lossy(&denied.stdout).contains("PRIMARY_SECRET"),
                    "must never echo secret to evil host!"
                );
            }
        }

        // 2. Repo with ONLY an `upstream` remote (no `origin`) must still authenticate via GIT_ASKPASS
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        let port = listener.local_addr().unwrap().port();
        let saw_auth = Arc::new(Mutex::new(false));
        let saw_clone = Arc::clone(&saw_auth);
        let handle = std::thread::spawn(move || {
            for _ in 0..6 {
                if let Ok((mut stream, _)) = listener.accept() {
                    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    if req.to_ascii_lowercase().contains("authorization: basic ") {
                        *saw_clone.lock().unwrap() = true;
                    }
                    let resp = "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"cg\"\r\nContent-Length: 4\r\nConnection: close\r\n\r\ndeny";
                    let _ = stream.write_all(resp.as_bytes());
                }
            }
        });

        let dir = tempfile::TempDir::new().expect("tempdir");
        let mut engine = init_temp_git_repo(dir.path());
        engine
            .run_git(
                dir.path(),
                &[
                    "remote",
                    "add",
                    "upstream",
                    &format!("http://127.0.0.1:{port}/org/private.git"),
                ],
            )
            .expect("add upstream remote");
        let _ = engine.fetch_all_with_auth(
            dir.path(),
            Some(&CloneAuth::StoredToken {
                kind: HostingProviderKind::GitLab,
                username: "bob".to_string(),
                token: "UPSTREAM_TOK_42".to_string(),
            }),
        );
        let _ = std::net::TcpStream::connect(("127.0.0.1", port));
        drop(handle);
        assert!(
            *saw_auth.lock().unwrap(),
            "expected GIT_ASKPASS authentication even when remote is named 'upstream' instead of 'origin'"
        );
    }

    #[test]
    fn test_run_git_preserves_stdout_urls_and_supports_literal_pathspecs() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        // 1. Source content containing example Basic-Auth URL / Bearer header must NOT be corrupted in stdout
        let sample = "Example: https://demo:pass@example.com/api\nAuthorization: Bearer sample_doc_tok\n";
        let magic_name = ":(exclude)[magic].txt";
        fs::write(repo.join(magic_name), sample).expect("write magic file");
        engine.stage_file(repo, magic_name).expect("stage literal pathspec");
        engine.unstage_file(repo, magic_name).expect("unstage literal pathspec");
        engine.stage_file(repo, magic_name).expect("re-stage literal pathspec");
        engine
            .commit(repo, "commit magic file", false, false, false)
            .expect("commit");

        let shown = engine
            .run_git(repo, &["show", &format!("HEAD:{magic_name}")])
            .expect("git show");
        assert_eq!(shown, sample, "run_git stdout must not corrupt repository file content");
        let last_log = engine.command_log.last().expect("command_log");
        assert!(
            last_log.stdout_preview.contains("[REDACTED]"),
            "command_log preview must still redact credentials"
        );
    }

    #[test]
    fn test_load_snapshot_defaults_to_head_while_query_all_returns_all_branches() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        engine
            .run_git(repo, &["checkout", "-b", "feature"])
            .expect("checkout -b feature");
        fs::write(repo.join("feature.txt"), "side branch\n").expect("write feature.txt");
        engine.stage_file(repo, "feature.txt").expect("stage feature.txt");
        engine
            .commit(repo, "feat: side branch commit", false, false, false)
            .expect("commit on feature");

        engine
            .run_git(repo, &["checkout", "main"])
            .expect("checkout main");

        let snap = engine.load_snapshot(repo, 50).expect("load_snapshot on main");
        assert_eq!(snap.head_branch, "main");
        assert_eq!(snap.commits.len(), 1);
        assert_eq!(snap.commits[0].subject, "initial");

        let all_commits = engine
            .load_commits_with_query(
                repo,
                &CommitQueryOptions {
                    rev_args: vec!["--all".into()],
                    ..Default::default()
                },
            )
            .expect("load_commits_with_query --all");
        assert_eq!(all_commits.len(), 2);
    }
}
