use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui;
use notify::{Config, Event, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};

fn epoch_ms_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub(crate) fn resolve_git_dir_for_watch(repo_root: &Path) -> PathBuf {
    let dot_git = repo_root.join(".git");
    if dot_git.is_dir() {
        return dot_git;
    }
    if dot_git.is_file()
        && let Ok(text) = std::fs::read_to_string(&dot_git)
        && let Some(rest) = text.lines().next().and_then(|l| l.strip_prefix("gitdir:"))
    {
        let p = PathBuf::from(rest.trim());
        return if p.is_relative() {
            repo_root.join(p)
        } else {
            p
        };
    }
    dot_git
}

#[inline]
fn is_ignored_worktree_dir_name(name: &str) -> bool {
    matches!(name, ".git" | "target" | "node_modules")
}

/// Returns `true` if `path` should trigger a repository refresh.
/// Explicitly ignores `.git/objects`, `.git/logs`, `.git/refs/remotes`, `target/`, `node_modules/`, and `*.lock` files.
pub(crate) fn is_relevant_repo_path(path: &Path, repo_root: &Path, git_dir: &Path) -> bool {
    if path
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|name| name.ends_with(".lock"))
    {
        return false;
    }

    if let Ok(rel_git) = path.strip_prefix(git_dir) {
        let mut comps = rel_git.components();
        let Some(first) = comps.next() else {
            return false;
        };
        let Component::Normal(first_os) = first else {
            return false;
        };
        let first_str = first_os.to_string_lossy();
        if first_str == "objects" || first_str == "logs" {
            return false;
        }
        if first_str == "refs" {
            if let Some(Component::Normal(second)) = comps.next()
                && second.to_string_lossy() == "remotes"
            {
                return false;
            }
            return true;
        }
        return matches!(
            first_str.as_ref(),
            "HEAD"
                | "index"
                | "packed-refs"
                | "MERGE_HEAD"
                | "REBASE_HEAD"
                | "CHERRY_PICK_HEAD"
                | "REVERT_HEAD"
                | "BISECT_LOG"
                | "rebase-merge"
                | "rebase-apply"
        );
    }

    // Any worktree path outside `.git`, `target/`, and `node_modules/` is relevant
    if let Ok(rel_root) = path.strip_prefix(repo_root) {
        return !rel_root.components().any(|c| {
            matches!(
                c,
                Component::Normal(s)
                    if s.to_str().is_some_and(is_ignored_worktree_dir_name)
            )
        });
    }

    false
}

struct WatchedState {
    repo_root: Option<PathBuf>,
    git_dir: Option<PathBuf>,
    watched_paths: Vec<PathBuf>,
}

/// Non-blocking repository filesystem watcher (`notify 9.0` with `EventKindMask::CORE`),
/// 250ms debounce, `.git/{objects,logs,refs/remotes}` + `target/` + `node_modules/` exclusions,
/// and 350ms post-mutation suppression.
pub(crate) struct FsWatcher {
    watcher: Arc<Mutex<RecommendedWatcher>>,
    watched: Arc<Mutex<WatchedState>>,
    stop_flag: Arc<AtomicBool>,
    watch_epoch: Arc<AtomicU64>,
    suppress_until_ms: Arc<AtomicU64>,
    dirty_rx: mpsc::Receiver<PathBuf>,
    worker: Option<JoinHandle<()>>,
}

impl FsWatcher {
    pub(crate) fn new(egui_ctx: egui::Context) -> notify::Result<Self> {
        Self::with_debounce(egui_ctx, Duration::from_millis(250))
    }

    pub(crate) fn with_debounce(
        egui_ctx: egui::Context,
        debounce: Duration,
    ) -> notify::Result<Self> {
        let (raw_tx, raw_rx) = mpsc::channel::<notify::Result<Event>>();
        let (dirty_tx, dirty_rx) = mpsc::channel::<PathBuf>();

        let cfg = Config::default().with_event_kinds(EventKindMask::CORE);
        let watcher = RecommendedWatcher::new(raw_tx, cfg)?;
        let watcher = Arc::new(Mutex::new(watcher));
        let watched = Arc::new(Mutex::new(WatchedState {
            repo_root: None,
            git_dir: None,
            watched_paths: Vec::new(),
        }));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let watch_epoch = Arc::new(AtomicU64::new(0));
        let suppress_until_ms = Arc::new(AtomicU64::new(0));

        let watcher_for_thread = Arc::clone(&watcher);
        let watched_for_thread = Arc::clone(&watched);
        let stop_for_thread = Arc::clone(&stop_flag);
        let epoch_for_thread = Arc::clone(&watch_epoch);
        let suppress_for_thread = Arc::clone(&suppress_until_ms);

        let worker = std::thread::Builder::new()
            .name("cg-fs-watcher".to_string())
            .spawn(move || {
                let mut pending_deadline: Option<Instant> = None;
                let mut first_event_at: Option<Instant> = None;
                let mut last_seen_epoch = 0u64;
                let max_wait = Duration::from_millis(1000);

                loop {
                    if stop_for_thread.load(Ordering::Relaxed) {
                        break;
                    }
                    let cur_epoch = epoch_for_thread.load(Ordering::Acquire);
                    if cur_epoch != last_seen_epoch {
                        last_seen_epoch = cur_epoch;
                        pending_deadline = None;
                        first_event_at = None;
                    }

                    let wait_dur = match pending_deadline {
                        Some(dl) => dl.saturating_duration_since(Instant::now()),
                        None => Duration::from_millis(200),
                    };

                    match raw_rx.recv_timeout(wait_dur) {
                        Ok(Ok(ev)) => {
                            let cur_ev_epoch = epoch_for_thread.load(Ordering::Acquire);
                            if cur_ev_epoch != last_seen_epoch {
                                last_seen_epoch = cur_ev_epoch;
                                pending_deadline = None;
                                first_event_at = None;
                                continue;
                            }
                            let now_ms = epoch_ms_now();
                            if now_ms < suppress_for_thread.load(Ordering::Relaxed) {
                                continue;
                            }

                            let (repo_opt, git_opt) = {
                                if let Ok(st) = watched_for_thread.lock() {
                                    (st.repo_root.clone(), st.git_dir.clone())
                                } else {
                                    (None, None)
                                }
                            };
                            let (Some(repo_root), Some(git_dir)) = (repo_opt, git_opt) else {
                                continue;
                            };

                            // If a new top-level worktree directory was created, watch it recursively
                            if matches!(ev.kind, notify::EventKind::Create(_)) {
                                for p in &ev.paths {
                                    if p.is_dir()
                                        && p.parent() == Some(repo_root.as_path())
                                        && p.file_name()
                                            .and_then(|s| s.to_str())
                                            .is_some_and(|name| !is_ignored_worktree_dir_name(name))
                                        && let Ok(mut w) = watcher_for_thread.lock()
                                        && w.watch(p, RecursiveMode::Recursive).is_ok()
                                        && let Ok(mut st) = watched_for_thread.lock()
                                        && !st.watched_paths.contains(p)
                                    {
                                        st.watched_paths.push(p.clone());
                                    }
                                }
                            }

                            let relevant = ev.need_rescan()
                                || ev.paths.iter().any(|p| {
                                    is_relevant_repo_path(p, &repo_root, &git_dir)
                                });

                            if relevant {
                                let now = Instant::now();
                                if first_event_at.is_none() {
                                    first_event_at = Some(now);
                                }
                                let cap_deadline =
                                    first_event_at.map(|f| f + max_wait).unwrap_or(now + debounce);
                                pending_deadline = Some((now + debounce).min(cap_deadline));
                            }
                        }
                        Ok(Err(_)) => {}
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if epoch_for_thread.load(Ordering::Acquire) != last_seen_epoch {
                                last_seen_epoch = epoch_for_thread.load(Ordering::Acquire);
                                pending_deadline = None;
                                first_event_at = None;
                                continue;
                            }
                            if let Some(dl) = pending_deadline
                                && Instant::now() >= dl
                            {
                                pending_deadline = None;
                                first_event_at = None;
                                if epoch_ms_now() >= suppress_for_thread.load(Ordering::Relaxed)
                                    && let Ok(st) = watched_for_thread.lock()
                                    && let Some(repo) = &st.repo_root
                                {
                                    let _ = dirty_tx.send(repo.clone());
                                    egui_ctx.request_repaint();
                                }
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .ok();

        Ok(Self {
            watcher,
            watched,
            stop_flag,
            watch_epoch,
            suppress_until_ms,
            dirty_rx,
            worker,
        })
    }

    pub(crate) fn suppress_handle(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.suppress_until_ms)
    }

    #[cfg(test)]
    pub(crate) fn suppress_for(&self, duration: Duration) {
        Self::suppress_handle_for(&self.suppress_until_ms, duration);
    }

    pub(crate) fn suppress_handle_for(handle: &AtomicU64, duration: Duration) {
        let target = epoch_ms_now().saturating_add(duration.as_millis() as u64);
        handle.fetch_max(target, Ordering::Relaxed);
    }

    pub(crate) fn unwatch_all(&self) {
        self.watch_epoch.fetch_add(1, Ordering::Release);
        let old_paths = if let Ok(mut st) = self.watched.lock() {
            st.repo_root = None;
            st.git_dir = None;
            std::mem::take(&mut st.watched_paths)
        } else {
            Vec::new()
        };
        if let Ok(mut w) = self.watcher.lock() {
            for p in old_paths {
                let _ = w.unwatch(&p);
            }
        }
        while self.dirty_rx.try_recv().is_ok() {}
    }

    pub(crate) fn watch_repo(&self, repo_root: &Path) -> Result<(), String> {
        let canonical_root = repo_root
            .canonicalize()
            .unwrap_or_else(|_| repo_root.to_path_buf());
        let already_watching = self
            .watched
            .lock()
            .ok()
            .is_some_and(|st| st.repo_root.as_ref() == Some(&canonical_root));
        if already_watching {
            return Ok(());
        }

        self.unwatch_all();

        if !canonical_root.is_dir() {
            return Ok(());
        }

        let git_dir = resolve_git_dir_for_watch(&canonical_root);
        let mut new_paths = Vec::new();

        if let Ok(mut w) = self.watcher.lock() {
            // Watch repository root non-recursively so `.git/objects` is NEVER watched
            if let Err(err) = w.watch(&canonical_root, RecursiveMode::NonRecursive) {
                return Err(format!("Watch repo root failed: {err}"));
            }
            new_paths.push(canonical_root.clone());

            // Watch each non-ignored (`.git`, `target`, `node_modules`) top-level directory recursively
            if let Ok(entries) = std::fs::read_dir(&canonical_root) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_dir()
                        && p.file_name()
                            .and_then(|s| s.to_str())
                            .is_some_and(|name| !is_ignored_worktree_dir_name(name))
                    {
                        if let Err(err) = w.watch(&p, RecursiveMode::Recursive) {
                            // Do not crash on MaxFilesWatch or transient permission error
                            let _ = err;
                        } else {
                            new_paths.push(p);
                        }
                    }
                }
            }

            // Watch `git_dir` non-recursively (`HEAD`, `index`, `MERGE_HEAD`, `REBASE_HEAD`, ...)
            if git_dir.is_dir() {
                if w.watch(&git_dir, RecursiveMode::NonRecursive).is_ok() {
                    new_paths.push(git_dir.clone());
                }
                for sub in ["refs/heads", "refs/tags", "rebase-merge", "rebase-apply"] {
                    let sub_path = git_dir.join(sub);
                    if sub_path.is_dir() && w.watch(&sub_path, RecursiveMode::Recursive).is_ok() {
                        new_paths.push(sub_path);
                    }
                }
            }
        }

        if let Ok(mut st) = self.watched.lock() {
            st.repo_root = Some(canonical_root);
            st.git_dir = Some(git_dir);
            st.watched_paths = new_paths;
        }
        Ok(())
    }

    pub(crate) fn poll_dirty_repo(&self) -> Option<PathBuf> {
        let mut latest = None;
        while let Ok(path) = self.dirty_rx.try_recv() {
            latest = Some(path);
        }
        latest
    }
}

impl Drop for FsWatcher {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        self.unwatch_all();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_fs_watcher_path_filtering_ignores_git_noise_and_locks() {
        let root = PathBuf::from("/tmp/example-repo");
        let git_dir = root.join(".git");

        assert!(!is_relevant_repo_path(
            &git_dir.join("objects/ab/cdef0123"),
            &root,
            &git_dir
        ));
        assert!(!is_relevant_repo_path(
            &git_dir.join("logs/HEAD"),
            &root,
            &git_dir
        ));
        assert!(!is_relevant_repo_path(
            &git_dir.join("refs/remotes/origin/main"),
            &root,
            &git_dir
        ));
        assert!(!is_relevant_repo_path(
            &git_dir.join("index.lock"),
            &root,
            &git_dir
        ));

        assert!(!is_relevant_repo_path(
            &root.join("target/debug/clevergit"),
            &root,
            &git_dir
        ));
        assert!(!is_relevant_repo_path(
            &root.join("node_modules/pkg/index.js"),
            &root,
            &git_dir
        ));

        assert!(is_relevant_repo_path(&git_dir.join("HEAD"), &root, &git_dir));
        assert!(is_relevant_repo_path(&git_dir.join("index"), &root, &git_dir));
        assert!(is_relevant_repo_path(
            &git_dir.join("refs/heads/main"),
            &root,
            &git_dir
        ));
        assert!(is_relevant_repo_path(&root.join("src/lib.rs"), &root, &git_dir));
    }

    #[test]
    fn test_fs_watcher_suppression_window_sets_future_deadline() {
        let ctx = egui::Context::default();
        if let Ok(watcher) = FsWatcher::new(ctx) {
            let before = epoch_ms_now();
            watcher.suppress_for(Duration::from_millis(350));
            let stored = watcher.suppress_handle().load(Ordering::Relaxed);
            assert!(stored >= before + 250);
        }
    }

    #[test]
    fn test_fs_watcher_real_os_watch_filters_and_suppression() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path().to_path_buf();
        std::fs::create_dir_all(repo.join("src")).expect("create src");
        std::fs::create_dir_all(repo.join(".git/objects/ab")).expect("create .git/objects");
        std::fs::create_dir_all(repo.join(".git/logs")).expect("create .git/logs");
        std::fs::create_dir_all(repo.join(".git/refs/heads")).expect("create .git/refs/heads");
        std::fs::create_dir_all(repo.join("target/debug")).expect("create target");
        std::fs::create_dir_all(repo.join("node_modules/pkg")).expect("create node_modules");

        let canonical_repo = repo.canonicalize().expect("canonicalize repo");
        let ctx = egui::Context::default();
        let watcher = FsWatcher::with_debounce(ctx, Duration::from_millis(40))
            .expect("create FsWatcher");
        watcher.watch_repo(&repo).expect("watch_repo");
        assert!(watcher.poll_dirty_repo().is_none());

        // (a) Real OS worktree write triggers poll_dirty_repo() == Some(canonical_repo)
        std::fs::write(repo.join("src/lib.rs"), "pub fn a() {}\n").expect("write src/lib.rs");
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut dirty = None;
        while Instant::now() < deadline {
            if let Some(p) = watcher.poll_dirty_repo() {
                dirty = Some(p);
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(dirty, Some(canonical_repo.clone()));

        // (b) `.git/objects/` (plus `target/` & `node_modules/`) writes must NOT trigger
        std::fs::write(repo.join(".git/objects/ab/deadbeef"), b"blob").expect("write git object");
        std::fs::write(repo.join("target/debug/app.d"), b"dep").expect("write target");
        std::fs::write(repo.join("node_modules/pkg/index.js"), b"module.exports={}")
            .expect("write node_modules");
        std::thread::sleep(Duration::from_millis(160));
        assert!(
            watcher.poll_dirty_repo().is_none(),
            "ignored .git/objects, target, or node_modules write unexpectedly triggered dirty repo"
        );

        // (c) `suppress_for(...)` drops writes during suppression window (even after expiry)
        watcher.suppress_for(Duration::from_millis(300));
        std::fs::write(repo.join("src/suppressed.rs"), "pub fn b() {}\n")
            .expect("write suppressed.rs");
        std::thread::sleep(Duration::from_millis(160));
        assert!(watcher.poll_dirty_repo().is_none());
        std::thread::sleep(Duration::from_millis(200));
        assert!(
            watcher.poll_dirty_repo().is_none(),
            "suppressed event should be dropped rather than delayed past suppression window"
        );

        // Post-suppression write triggers normally again
        std::fs::write(repo.join("src/after.rs"), "pub fn c() {}\n").expect("write after.rs");
        let deadline2 = Instant::now() + Duration::from_secs(2);
        let mut dirty2 = None;
        while Instant::now() < deadline2 {
            if let Some(p) = watcher.poll_dirty_repo() {
                dirty2 = Some(p);
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(dirty2, Some(canonical_repo));
    }
}
