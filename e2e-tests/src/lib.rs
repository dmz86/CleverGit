use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use tempfile::TempDir;

static ENV_LOCK: Mutex<()> = Mutex::new(());
static CLEVERGIT_BIN: OnceLock<Result<PathBuf, String>> = OnceLock::new();

pub fn project_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("e2e-tests lives directly inside project root")
        .to_path_buf()
}

pub fn crates_dir() -> PathBuf {
    project_root().join("crates")
}

/// Run a closure with `HOME` and `XDG_CONFIG_HOME` isolated to a fresh temporary directory,
/// serialized under `ENV_LOCK` so parallel tests never race on process environment variables.
pub fn with_isolated_xdg<F, R>(f: F) -> R
where
    F: FnOnce(&Path, &Path) -> R,
{
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp = TempDir::new().expect("create isolated XDG tempdir");
    let home = temp.path().join("home");
    let xdg = temp.path().join("xdg_config");
    fs::create_dir_all(&home).expect("create home");
    fs::create_dir_all(&xdg).expect("create xdg");

    let old_home = std::env::var_os("HOME");
    let old_xdg = std::env::var_os("XDG_CONFIG_HOME");

    // SAFETY: Protected by global `ENV_LOCK` across all threads in this test binary.
    unsafe {
        std::env::set_var("HOME", &home);
        std::env::set_var("XDG_CONFIG_HOME", &xdg);
    }

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&home, &xdg)));

    // SAFETY: Restoring original env vars while still holding `ENV_LOCK`.
    unsafe {
        match old_home {
            Some(v) => std::env::set_var("HOME", v),
            None => std::env::remove_var("HOME"),
        }
        match old_xdg {
            Some(v) => std::env::set_var("XDG_CONFIG_HOME", v),
            None => std::env::remove_var("XDG_CONFIG_HOME"),
        }
    }

    match result {
        Ok(r) => r,
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

/// Isolated temporary Git repository driven directly via the system `git` CLI oracle.
pub struct TestRepo {
    pub dir: TempDir,
}

impl TestRepo {
    pub fn init() -> Result<Self> {
        let dir = TempDir::new().context("create temp repo dir")?;
        Self::init_in(dir, &["init", "-b", "main"])
    }

    pub fn init_sha256() -> Result<Self> {
        let dir = TempDir::new().context("create temp sha256 repo dir")?;
        Self::init_in(dir, &["init", "--object-format=sha256", "-b", "main"])
    }

    pub fn init_bare() -> Result<Self> {
        let dir = TempDir::new().context("create temp bare repo dir")?;
        let repo = Self { dir };
        repo.git(&["init", "--bare", "-b", "main"])?;
        Ok(repo)
    }

    fn init_in(dir: TempDir, init_args: &[&str]) -> Result<Self> {
        let repo = Self { dir };
        repo.git(init_args)?;
        repo.git(&["config", "user.name", "E2E Tester"])?;
        repo.git(&["config", "user.email", "e2e@example.test"])?;
        repo.git(&["config", "commit.gpgsign", "false"])?;
        Ok(repo)
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    pub fn git(&self, args: &[&str]) -> Result<String> {
        run_git_raw(self.path(), args)
    }

    pub fn write_file(&self, rel: &str, bytes: &[u8]) -> Result<PathBuf> {
        let target = self.path().join(rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, bytes)?;
        Ok(target)
    }

    #[cfg(unix)]
    pub fn write_executable(&self, rel: &str, bytes: &[u8]) -> Result<PathBuf> {
        use std::os::unix::fs::PermissionsExt;
        let target = self.write_file(rel, bytes)?;
        let mut perms = fs::metadata(&target)?.permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&target, perms)?;
        Ok(target)
    }

    pub fn commit_all(&self, message: &str) -> Result<String> {
        self.git(&["add", "-A"])?;
        self.git(&["commit", "-m", message])?;
        self.head_oid()
    }

    pub fn head_oid(&self) -> Result<String> {
        Ok(self.git(&["rev-parse", "HEAD"])?.trim().to_string())
    }

    pub fn current_branch(&self) -> Result<String> {
        Ok(self
            .git(&["rev-parse", "--abbrev-ref", "HEAD"])?
            .trim()
            .to_string())
    }
}

pub fn run_git_raw(repo: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .with_context(|| format!("execute git {:?}", args))?;
    if !out.status.success() {
        bail!(
            "git {:?} failed (code {:?}): {}",
            args,
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[derive(Debug, Clone)]
pub struct CapturedHttpRequest {
    pub method: String,
    pub path: String,
    pub query: String,
    pub headers: HashMap<String, String>,
    pub body: String,
}

#[derive(Debug, Clone)]
pub struct MockHttpResponse {
    pub status: u16,
    pub content_type: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub raw_bytes: Option<Vec<u8>>,
}

impl MockHttpResponse {
    pub fn json(status: u16, body: impl Into<String>) -> Self {
        Self {
            status,
            content_type: "application/json".to_string(),
            headers: Vec::new(),
            body: body.into(),
            raw_bytes: None,
        }
    }

    pub fn text(status: u16, content_type: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            status,
            content_type: content_type.into(),
            headers: Vec::new(),
            body: body.into(),
            raw_bytes: None,
        }
    }

    pub fn bytes(status: u16, content_type: impl Into<String>, body: Vec<u8>) -> Self {
        Self {
            status,
            content_type: content_type.into(),
            headers: Vec::new(),
            body: String::new(),
            raw_bytes: Some(body),
        }
    }

    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }
}

/// Real local HTTP/1.1 mock server on `127.0.0.1:0` for testing OAuth2, GitHub, GitLab,
/// Bitbucket Cloud/DC, Gitea/Forgejo, and AI LLM providers without hitting external networks.
pub struct MockHttpServer {
    pub port: u16,
    pub captured: Arc<Mutex<Vec<CapturedHttpRequest>>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MockHttpServer {
    pub fn start<F>(handler: F) -> Result<Self>
    where
        F: Fn(&CapturedHttpRequest) -> MockHttpResponse + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").context("bind mock http server")?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let captured = Arc::new(Mutex::new(Vec::new()));
        let captured_bg = Arc::clone(&captured);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let handler = Arc::new(handler);

        let handle = thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                        if let Some(req) = read_http_request(&stream) {
                            let resp = handler(&req);
                            if let Ok(mut guard) = captured_bg.lock() {
                                guard.push(req);
                            }
                            let _ = write_http_response(stream, resp);
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            port,
            captured,
            stop,
            handle: Some(handle),
        })
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn requests(&self) -> Vec<CapturedHttpRequest> {
        self.captured
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl Drop for MockHttpServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn read_http_request(stream: &TcpStream) -> Option<CapturedHttpRequest> {
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).ok()? == 0 {
        return None;
    }
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        return None;
    }
    let method = parts[0].to_string();
    let target = parts[1];
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target.to_string(), String::new()),
    };

    let mut headers = HashMap::new();
    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "content-length" {
                content_length = val.parse().unwrap_or(0);
            }
            headers.insert(key, val);
        }
    }

    let mut body_buf = vec![0u8; content_length];
    if content_length > 0 {
        let _ = reader.read_exact(&mut body_buf);
    }
    let body = String::from_utf8_lossy(&body_buf).into_owned();

    Some(CapturedHttpRequest {
        method,
        path,
        query,
        headers,
        body,
    })
}

fn write_http_response(mut stream: TcpStream, resp: MockHttpResponse) -> Result<()> {
    let reason = match resp.status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        429 => "Too Many Requests",
        _ => "Internal Server Error",
    };
    let bytes: &[u8] = resp.raw_bytes.as_deref().unwrap_or(resp.body.as_bytes());
    let mut header_block = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
        resp.status,
        reason,
        resp.content_type,
        bytes.len()
    );
    for (k, v) in resp.headers {
        header_block.push_str(&format!("{k}: {v}\r\n"));
    }
    header_block.push_str("\r\n");
    stream.write_all(header_block.as_bytes())?;
    stream.write_all(bytes)?;
    stream.flush()?;
    Ok(())
}

/// Build (once per test run) and return path to the compiled `clevergit` binary.
pub fn ensure_clevergit_binary() -> Result<PathBuf> {
    let res = CLEVERGIT_BIN.get_or_init(|| {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
        let root = project_root();
        let out = Command::new(&cargo)
            .current_dir(&root)
            .args(["build", "--bin", "clevergit"])
            .output()
            .map_err(|e| format!("failed to run cargo build --bin clevergit: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "cargo build --bin clevergit failed:\n{}",
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        let bin = root.join("target").join("debug").join("clevergit");
        if !bin.is_file() {
            return Err(format!("expected binary not found at {}", bin.display()));
        }
        Ok(bin)
    });
    match res {
        Ok(p) => Ok(p.clone()),
        Err(msg) => bail!("{msg}"),
    }
}

pub struct GuiCaptureResult {
    pub screenshot_path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub non_uniform_pixels: bool,
    pub stderr: String,
    pub cmdline_seen: Option<String>,
}

/// Launch `clevergit` headless under `xvfb-run` at the requested resolution (`1024x640` or `1520x920`),
/// pointing its isolated `XDG_CONFIG_HOME` at `repo_path`, capture a PNG via ImageMagick `import`,
/// verify it runs cleanly without panicking, and terminate it cleanly.
pub fn run_headless_gui_capture(
    repo_path: Option<&Path>,
    width: u32,
    height: u32,
    config_json_override: Option<&str>,
) -> Result<GuiCaptureResult> {
    let bin = ensure_clevergit_binary()?;
    let temp = TempDir::new()?;
    let home = temp.path().join("home");
    let xdg = temp.path().join("xdg");
    let app_cfg_dir = xdg.join("clevergit");
    fs::create_dir_all(&home)?;
    fs::create_dir_all(&app_cfg_dir)?;

    let cfg_path = app_cfg_dir.join("config.json");
    if let Some(raw_json) = config_json_override {
        fs::write(&cfg_path, raw_json)?;
    } else if let Some(repo) = repo_path {
        let canonical = repo.canonicalize().unwrap_or_else(|_| repo.to_path_buf());
        let name = canonical
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("repo");
        let cfg = serde_json::json!({
            "dark_mode": true,
            "language": "English",
            "active_perspective": "WorkingTree",
            "repositories": [{
                "name": name,
                "path": canonical,
                "group": null,
                "favorite": false
            }],
            "active_repo_path": canonical
        });
        fs::write(&cfg_path, serde_json::to_string_pretty(&cfg)?)?;
    }

    let screenshot_path = temp.path().join(format!("gui_{width}x{height}.png"));
    let stderr_log = temp.path().join("stderr.log");
    let cmdline_log = temp.path().join("cmdline.txt");

    // Inner script launched under xvfb-run so clevergit and `import` share the exact Xvfb DISPLAY.
    let script = format!(
        r#"
set -e
"{bin}" 2>"{stderr}" &
APP_PID=$!
sleep 2.2
if ! kill -0 "$APP_PID" 2>/dev/null; then
  echo "CLEVERGIT_EXITED_EARLY" >> "{stderr}"
  wait "$APP_PID" || true
  exit 1
fi
if [ -r "/proc/$APP_PID/cmdline" ]; then
  tr '\0' ' ' < "/proc/$APP_PID/cmdline" > "{cmdline}" || true
fi
import -window root "{shot}" || true
kill -TERM "$APP_PID" 2>/dev/null || true
sleep 0.3
kill -KILL "$APP_PID" 2>/dev/null || true
wait "$APP_PID" 2>/dev/null || true
"#,
        bin = bin.display(),
        stderr = stderr_log.display(),
        cmdline = cmdline_log.display(),
        shot = screenshot_path.display(),
    );

    let screen_arg = format!("-screen 0 {width}x{height}x24");
    let output = Command::new("xvfb-run")
        .args(["-a", "-s", &screen_arg, "bash", "-c", &script])
        .env_remove("WAYLAND_DISPLAY")
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", &xdg)
        .env("WINIT_UNIX_BACKEND", "x11")
        .env("LIBGL_ALWAYS_SOFTWARE", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .context("launch xvfb-run")?;

    let stderr_content = fs::read_to_string(&stderr_log).unwrap_or_default();
    let xvfb_err = String::from_utf8_lossy(&output.stderr);
    let combined_stderr = format!("{stderr_content}\n{xvfb_err}");

    if !output.status.success() || combined_stderr.contains("CLEVERGIT_EXITED_EARLY") {
        bail!(
            "clevergit exited abnormally under Xvfb ({width}x{height}):\n{combined_stderr}"
        );
    }

    if !screenshot_path.is_file() {
        bail!("screenshot was not captured at {}", screenshot_path.display());
    }

    let decoder = png::Decoder::new(fs::File::open(&screenshot_path)?);
    let mut reader = decoder.read_info()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf)?;
    let sample_step = (buf.len() / 2000).max(4);
    let first_px = buf.get(0..3).unwrap_or(&[0, 0, 0]);
    let mut distinct_pixels = false;
    for chunk in buf.chunks(sample_step) {
        if chunk.len() >= 3 && &chunk[0..3] != first_px {
            distinct_pixels = true;
            break;
        }
    }

    // Persist screenshot into target/e2e-screenshots if needed by caller, before TempDir drops:
    let persist_dir = project_root().join("target").join("e2e-screenshots");
    fs::create_dir_all(&persist_dir)?;
    let persisted = persist_dir.join(format!("gui_{width}x{height}.png"));
    fs::copy(&screenshot_path, &persisted)?;

    let cmdline_seen = fs::read_to_string(&cmdline_log).ok();
    Ok(GuiCaptureResult {
        screenshot_path: persisted,
        width: info.width,
        height: info.height,
        non_uniform_pixels: distinct_pixels,
        stderr: combined_stderr,
        cmdline_seen,
    })
}

/// Recursively collect all `.rs` files under a directory.
pub fn collect_rs_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    if !dir.exists() {
        return Ok(out);
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            out.extend(collect_rs_files(&path)?);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

/// Count top-level / impl `fn` lengths in a Rust source file (line-brace heuristic).
pub fn max_function_loc_in_source(src: &str) -> Vec<(String, usize, usize)> {
    let mut violations = Vec::new();
    let lines: Vec<&str> = src.lines().collect();
    let mut i = 0usize;
    while i < lines.len() {
        let trimmed = lines[i].trim_start();
        let is_fn_decl = (trimmed.starts_with("fn ")
            || trimmed.starts_with("pub fn ")
            || trimmed.starts_with("pub(crate) fn ")
            || trimmed.starts_with("pub(super) fn ")
            || trimmed.starts_with("async fn ")
            || trimmed.starts_with("pub async fn "))
            && !trimmed.ends_with(';');

        if is_fn_decl {
            let start = i;
            let fn_name = trimmed
                .split('(')
                .next()
                .unwrap_or("fn")
                .trim()
                .to_string();
            let mut brace_depth = 0isize;
            let mut opened = false;
            let mut j = i;
            while j < lines.len() {
                for ch in lines[j].chars() {
                    if ch == '{' {
                        brace_depth += 1;
                        opened = true;
                    } else if ch == '}' {
                        brace_depth -= 1;
                    }
                }
                if opened && brace_depth <= 0 {
                    break;
                }
                j += 1;
            }
            if opened {
                let len = j.saturating_sub(start) + 1;
                violations.push((fn_name, start + 1, len));
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    violations
}

pub fn check_url_contains_no_secret(text: &str, secret: &str) -> bool {
    !text.contains(secret)
}

pub fn wait_until<F>(timeout: Duration, mut pred: F) -> bool
where
    F: FnMut() -> bool,
{
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pred() {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
    false
}

/// Construct a `cg_core::HostingAccount` resiliently across M1-M5 struct field additions.
pub fn make_hosting_account(
    kind: cg_core::HostingProviderKind,
    provider_name: &str,
    host_url: &str,
    username: &str,
    token: &str,
    use_for_git_https: bool,
) -> cg_core::HostingAccount {
    let mut acct: cg_core::HostingAccount = serde_json::from_value(serde_json::json!({
        "kind": kind,
        "provider_name": provider_name,
        "host_url": host_url,
        "username": username,
        "verified": true,
        "last_status": "OK",
        "use_for_git_https": use_for_git_https
    }))
    .expect("deserialize HostingAccount with serde defaults");
    acct.token = token.to_string();
    acct
}

pub struct GuiCliCaptureResult {
    pub screenshot_path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub non_uniform_pixels: bool,
    pub stderr: String,
    pub cmdline_seen: Option<String>,
    pub x11_window_info: String,
    pub config_json_after: Option<String>,
}

fn shell_single_quote(raw: &str) -> String {
    let mut quoted = String::with_capacity(raw.len() + 2);
    quoted.push('\'');
    for ch in raw.chars() {
        if ch == '\'' {
            quoted.push_str("'\"'\"'");
        } else {
            quoted.push(ch);
        }
    }
    quoted.push('\'');
    quoted
}

/// Launch `clevergit` headless under `xvfb-run` with explicit CLI arguments and optional
/// working directory, capturing X11 window title info (`xwininfo`/`xprop`), screenshot PNG,
/// stderr, `/proc/<pid>/cmdline`, and the resulting `config.json`.
pub fn run_headless_gui_with_cli_args(
    args: &[&str],
    working_dir: Option<&Path>,
    width: u32,
    height: u32,
    initial_config_json: Option<&str>,
) -> Result<GuiCliCaptureResult> {
    let bin = ensure_clevergit_binary()?;
    let temp = TempDir::new()?;
    let home = temp.path().join("home");
    let xdg = temp.path().join("xdg");
    let app_cfg_dir = xdg.join("clevergit");
    fs::create_dir_all(&home)?;
    fs::create_dir_all(&app_cfg_dir)?;

    let cfg_path = app_cfg_dir.join("config.json");
    if let Some(raw_json) = initial_config_json {
        fs::write(&cfg_path, raw_json)?;
    }

    let screenshot_path = temp.path().join(format!("gui_cli_{width}x{height}.png"));
    let stderr_log = temp.path().join("stderr.log");
    let cmdline_log = temp.path().join("cmdline.txt");
    let xwin_log = temp.path().join("xwininfo.txt");

    let quoted_args: String = args
        .iter()
        .map(|a| shell_single_quote(a))
        .collect::<Vec<_>>()
        .join(" ");
    let cd_stmt = match working_dir {
        Some(wd) => format!("cd {}", shell_single_quote(&wd.to_string_lossy())),
        None => String::new(),
    };

    let script = format!(
        r#"
set -e
{cd_stmt}
{bin_q} {quoted_args} 2>{stderr_q} &
APP_PID=$!
sleep 2.2
if ! kill -0 "$APP_PID" 2>/dev/null; then
  echo "CLEVERGIT_EXITED_EARLY" >> {stderr_q}
  wait "$APP_PID" || true
  exit 1
fi
if [ -r "/proc/$APP_PID/cmdline" ]; then
  tr '\0' ' ' < "/proc/$APP_PID/cmdline" > {cmdline_q} || true
fi
if command -v xwininfo >/dev/null 2>&1; then
  xwininfo -root -tree > {xwin_q} 2>&1 || true
fi
if command -v xprop >/dev/null 2>&1; then
  for wid in $(grep -oE '0x[0-9a-f]+' {xwin_q} 2>/dev/null | head -n 8); do
    xprop -id "$wid" _NET_WM_NAME WM_NAME >> {xwin_q} 2>&1 || true
  done
fi
import -window root {shot_q} || true
kill -TERM "$APP_PID" 2>/dev/null || true
sleep 0.3
kill -KILL "$APP_PID" 2>/dev/null || true
wait "$APP_PID" 2>/dev/null || true
"#,
        cd_stmt = cd_stmt,
        bin_q = shell_single_quote(&bin.to_string_lossy()),
        quoted_args = quoted_args,
        stderr_q = shell_single_quote(&stderr_log.to_string_lossy()),
        cmdline_q = shell_single_quote(&cmdline_log.to_string_lossy()),
        xwin_q = shell_single_quote(&xwin_log.to_string_lossy()),
        shot_q = shell_single_quote(&screenshot_path.to_string_lossy()),
    );

    let screen_arg = format!("-screen 0 {width}x{height}x24");
    let output = Command::new("xvfb-run")
        .args(["-a", "-s", &screen_arg, "bash", "-c", &script])
        .env_remove("WAYLAND_DISPLAY")
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", &xdg)
        .env("WINIT_UNIX_BACKEND", "x11")
        .env("LIBGL_ALWAYS_SOFTWARE", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .context("launch xvfb-run for CLI args test")?;

    let stderr_content = fs::read_to_string(&stderr_log).unwrap_or_default();
    let xvfb_err = String::from_utf8_lossy(&output.stderr);
    let combined_stderr = format!("{stderr_content}\n{xvfb_err}");

    if !output.status.success() || combined_stderr.contains("CLEVERGIT_EXITED_EARLY") {
        bail!(
            "clevergit exited abnormally under Xvfb ({width}x{height}):\n{combined_stderr}"
        );
    }

    if !screenshot_path.is_file() {
        bail!("screenshot was not captured at {}", screenshot_path.display());
    }

    let decoder = png::Decoder::new(fs::File::open(&screenshot_path)?);
    let mut reader = decoder.read_info()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf)?;
    let sample_step = (buf.len() / 2000).max(4);
    let first_px = buf.get(0..3).unwrap_or(&[0, 0, 0]);
    let mut distinct_pixels = false;
    for chunk in buf.chunks(sample_step) {
        if chunk.len() >= 3 && &chunk[0..3] != first_px {
            distinct_pixels = true;
            break;
        }
    }

    let persist_dir = project_root().join("target").join("e2e-screenshots");
    fs::create_dir_all(&persist_dir)?;
    let persisted = persist_dir.join(format!("gui_cli_{width}x{height}.png"));
    fs::copy(&screenshot_path, &persisted)?;

    let cmdline_seen = fs::read_to_string(&cmdline_log).ok();
    let x11_window_info = fs::read_to_string(&xwin_log).unwrap_or_default();
    let config_json_after = fs::read_to_string(&cfg_path).ok();
    Ok(GuiCliCaptureResult {
        screenshot_path: persisted,
        width: info.width,
        height: info.height,
        non_uniform_pixels: distinct_pixels,
        stderr: combined_stderr,
        cmdline_seen,
        x11_window_info,
        config_json_after,
    })
}

/// Read all `.rs` files under a directory into `(PathBuf, String)` pairs.
pub fn read_rs_sources(dir: &Path) -> Result<Vec<(PathBuf, String)>> {
    let files = collect_rs_files(dir)?;
    let mut out = Vec::with_capacity(files.len());
    for path in files {
        let content = fs::read_to_string(&path)
            .with_context(|| format!("read Rust source {}", path.display()))?;
        out.push((path, content));
    }
    Ok(out)
}

/// Concatenate all `.rs` sources under `crates/<crate_name>/src`.
pub fn read_crate_rs_combined(crate_name: &str) -> Result<String> {
    let sources = read_rs_sources(&crates_dir().join(crate_name).join("src"))?;
    Ok(sources
        .into_iter()
        .map(|(_, s)| s)
        .collect::<Vec<_>>()
        .join("\n"))
}

/// Encode an RGBA PNG buffer of `width x height` pixels using the provided pixel generator.
pub fn make_rgba_png_bytes<F>(width: u32, height: u32, pixel_fn: F) -> Result<Vec<u8>>
where
    F: Fn(u32, u32) -> [u8; 4],
{
    let mut buf = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut buf, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        let mut data = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                data.extend_from_slice(&pixel_fn(x, y));
            }
        }
        writer.write_image_data(&data)?;
    }
    Ok(buf)
}


