use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

#[cfg(test)]
use cg_git::CloneAuth;
use cg_git::{GitCommandRecord, GitEngine, RepoQuickStatus};
use eframe::egui;

use crate::app::CleverGitApp;
use crate::state::caches_repo_rows::paths_refer_to_same_repo;
use crate::worker::git_ops_workflows::run_git_op_with_account_refresh;
use crate::worker::{FsWatcher, JobSlot};

pub(crate) struct AutoFetchOutcome {
    pub(crate) repo: PathBuf,
    pub(crate) result: Result<String, String>,
    pub(crate) command_records: Vec<GitCommandRecord>,
    pub(crate) refreshed_account: Option<cg_core::HostingAccount>,
}

pub(crate) struct BulkFetchOutcome {
    pub(crate) repos_total: usize,
    pub(crate) succeeded: usize,
    pub(crate) failed: Vec<(PathBuf, String)>,
    pub(crate) statuses: HashMap<PathBuf, RepoQuickStatus>,
    pub(crate) command_records: Vec<GitCommandRecord>,
    pub(crate) scope_label: String,
    pub(crate) refreshed_accounts: Vec<cg_core::HostingAccount>,
}

pub(crate) struct WorkspaceStatusOutcome {
    pub(crate) statuses: HashMap<PathBuf, RepoQuickStatus>,
}

pub(crate) const WEDGED_AUTO_FETCH_TIMEOUT: Duration = Duration::from_secs(90);

pub(crate) struct AutoFetchManager {
    pub(super) tx: mpsc::Sender<AutoFetchOutcome>,
    rx: mpsc::Receiver<AutoFetchOutcome>,
    pub(super) in_flight: bool,
    pub(super) in_flight_started_at: Option<Instant>,
    last_attempt_at: Instant,
    last_success_hhmm: Option<String>,
    last_error: Option<String>,
    pub(super) bulk_tx: mpsc::Sender<BulkFetchOutcome>,
    bulk_rx: mpsc::Receiver<BulkFetchOutcome>,
    pub(super) bulk_in_flight: bool,
    pub(super) bulk_started_at: Option<Instant>,
    bulk_scope_label: Option<String>,
    status_tx: mpsc::Sender<WorkspaceStatusOutcome>,
    status_rx: mpsc::Receiver<WorkspaceStatusOutcome>,
    status_probe_in_flight: bool,
    last_status_probe_at: Option<Instant>,
    last_repo_list_hash: u64,
    pub(crate) repo_statuses: HashMap<PathBuf, RepoQuickStatus>,
    pub(crate) repo_pr_counts: HashMap<PathBuf, usize>,
    pub(crate) repo_statuses_gen: u64,
}

fn deduplicate_repo_paths(repos: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(repos.len());
    for p in repos {
        let key = p.canonicalize().unwrap_or_else(|_| p.clone());
        if seen.insert(key) {
            out.push(p);
        }
    }
    out
}

fn hash_repo_list(repos: &[cg_core::RepositoryEntry]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for r in repos {
        r.path.hash(&mut h);
    }
    repos.len().hash(&mut h);
    h.finish()
}

pub(crate) fn resolve_repo_bulk_fetch_account(
    engine: &GitEngine,
    repo: &std::path::Path,
    hosting_accounts: &[cg_core::HostingAccount],
) -> Option<(usize, cg_core::HostingAccount)> {
    if hosting_accounts.is_empty() {
        return None;
    }
    let origin_url = engine.remote_fetch_url(repo, "origin")?;
    let b = origin_url.as_bytes();
    let is_http = (b.len() >= 8 && b[..8].eq_ignore_ascii_case(b"https://"))
        || (b.len() >= 7 && b[..7].eq_ignore_ascii_case(b"http://"));
    if !is_http {
        return None;
    }
    let (idx, acct) =
        cg_providers::HostingIntegration::find_matching_account(&origin_url, hosting_accounts)?;
    (acct.use_for_git_https && !acct.token.trim().is_empty()).then(|| (idx, acct.clone()))
}

#[cfg(test)]
pub(crate) fn resolve_repo_bulk_fetch_auth(
    engine: &GitEngine,
    repo: &std::path::Path,
    hosting_accounts: &[cg_core::HostingAccount],
) -> Option<CloneAuth> {
    resolve_repo_bulk_fetch_account(engine, repo, hosting_accounts).map(|(_, acct)| {
        CloneAuth::StoredToken {
            kind: acct.effective_kind(),
            username: acct.username,
            token: acct.token,
        }
    })
}

impl AutoFetchManager {
    pub(crate) fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let (bulk_tx, bulk_rx) = mpsc::channel();
        let (status_tx, status_rx) = mpsc::channel();
        Self {
            tx,
            rx,
            in_flight: false,
            in_flight_started_at: None,
            last_attempt_at: Instant::now(),
            last_success_hhmm: None,
            last_error: None,
            bulk_tx,
            bulk_rx,
            bulk_in_flight: false,
            bulk_started_at: None,
            bulk_scope_label: None,
            status_tx,
            status_rx,
            status_probe_in_flight: false,
            last_status_probe_at: None,
            last_repo_list_hash: 0,
            repo_statuses: HashMap::new(),
            repo_pr_counts: HashMap::new(),
            repo_statuses_gen: 1,
        }
    }

    pub(crate) fn reset_timer(&mut self) {
        self.last_attempt_at = Instant::now();
    }

    pub(crate) fn is_fetching(&self) -> bool {
        self.in_flight
    }

    pub(crate) fn is_bulk_fetching(&self) -> bool {
        self.bulk_in_flight
    }

    pub(crate) fn last_success_label(&self) -> Option<&str> {
        self.last_success_hhmm.as_deref()
    }

    pub(crate) fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub(crate) fn drain_completed(&mut self) -> Vec<AutoFetchOutcome> {
        let mut outcomes = Vec::new();
        while let Ok(outcome) = self.rx.try_recv() {
            self.in_flight = false;
            self.in_flight_started_at = None;
            match &outcome.result {
                Ok(_) => {
                    self.last_success_hhmm =
                        Some(chrono::Local::now().format("%H:%M").to_string());
                    self.last_error = None;
                }
                Err(err) => {
                    self.last_error = Some(err.clone());
                }
            }
            outcomes.push(outcome);
        }
        if self.in_flight
            && self
                .in_flight_started_at
                .is_some_and(|t| t.elapsed() > WEDGED_AUTO_FETCH_TIMEOUT)
        {
            self.in_flight = false;
            self.in_flight_started_at = None;
            self.last_error = Some("Auto-fetch timed out after 90s".to_string());
            let (tx, rx) = mpsc::channel();
            self.tx = tx;
            self.rx = rx;
        }
        outcomes
    }

    pub(crate) fn drain_bulk_completed(&mut self) -> Vec<BulkFetchOutcome> {
        let mut outcomes = Vec::new();
        while let Ok(outcome) = self.bulk_rx.try_recv() {
            self.bulk_in_flight = false;
            self.bulk_started_at = None;
            self.bulk_scope_label = None;
            if outcome.failed.is_empty() && outcome.succeeded > 0 {
                self.last_success_hhmm =
                    Some(chrono::Local::now().format("%H:%M").to_string());
                self.last_error = None;
            } else if let Some((_, first_err)) = outcome.failed.first() {
                self.last_error = Some(first_err.clone());
            }
            outcomes.push(outcome);
        }
        if self.bulk_in_flight
            && self
                .bulk_started_at
                .is_some_and(|t| t.elapsed() > WEDGED_AUTO_FETCH_TIMEOUT)
        {
            self.bulk_in_flight = false;
            self.bulk_started_at = None;
            self.bulk_scope_label = None;
            self.last_error = Some("Bulk fetch timed out after 90s".to_string());
            let (bulk_tx, bulk_rx) = mpsc::channel();
            self.bulk_tx = bulk_tx;
            self.bulk_rx = bulk_rx;
        }
        outcomes
    }

    pub(crate) fn drain_status_completed(&mut self) -> Vec<WorkspaceStatusOutcome> {
        let mut outcomes = Vec::new();
        while let Ok(outcome) = self.status_rx.try_recv() {
            self.status_probe_in_flight = false;
            outcomes.push(outcome);
        }
        if self.status_probe_in_flight
            && self
                .last_status_probe_at
                .is_some_and(|t| t.elapsed() > WEDGED_AUTO_FETCH_TIMEOUT)
        {
            self.status_probe_in_flight = false;
            let (status_tx, status_rx) = mpsc::channel();
            self.status_tx = status_tx;
            self.status_rx = status_rx;
        }
        outcomes
    }

    pub(crate) fn spawn_fetch(
        &mut self,
        ctx: &egui::Context,
        repo: PathBuf,
        acct: Option<cg_core::HostingAccount>,
        fs_suppress: Arc<AtomicU64>,
    ) {
        if self.in_flight {
            return;
        }
        let now = Instant::now();
        self.in_flight = true;
        self.in_flight_started_at = Some(now);
        self.last_attempt_at = now;
        let tx = self.tx.clone();
        let ctx_clone = ctx.clone();
        let spawn_res = std::thread::Builder::new()
            .name("cg-auto-fetch".to_string())
            .spawn(move || {
                let mut engine = GitEngine::new();
                FsWatcher::suppress_handle_for(&fs_suppress, Duration::from_millis(350));
                let (res, refreshed_account) =
                    run_git_op_with_account_refresh(&mut engine, acct, |eng, auth| {
                        eng.fetch_all_prune_with_auth(&repo, auth)
                    });
                let result = res.map_err(|e| e.to_string());
                FsWatcher::suppress_handle_for(&fs_suppress, Duration::from_millis(350));
                let command_records = std::mem::take(&mut engine.command_log);
                let _ = tx.send(AutoFetchOutcome {
                    repo,
                    result,
                    command_records,
                    refreshed_account,
                });
                ctx_clone.request_repaint();
            })
            .map(|_| ());
        self.apply_spawn_result(spawn_res);
    }

    pub(crate) fn spawn_bulk_fetch(
        &mut self,
        ctx: &egui::Context,
        repos: Vec<PathBuf>,
        scope_label: String,
        mut hosting_accounts: Vec<cg_core::HostingAccount>,
        fs_suppress: Arc<AtomicU64>,
    ) {
        let unique = deduplicate_repo_paths(repos);
        if self.bulk_in_flight || unique.is_empty() {
            return;
        }
        self.bulk_in_flight = true;
        self.bulk_started_at = Some(Instant::now());
        self.bulk_scope_label = Some(scope_label.clone());
        let tx = self.bulk_tx.clone();
        let ctx_clone = ctx.clone();
        let spawn_res = std::thread::Builder::new()
            .name("cg-bulk-fetch".to_string())
            .spawn(move || {
                let mut engine = GitEngine::new();
                let mut succeeded = 0usize;
                let mut failed = Vec::new();
                let mut statuses = HashMap::new();
                let mut refreshed_accounts = Vec::new();
                let repos_total = unique.len();
                FsWatcher::suppress_handle_for(&fs_suppress, Duration::from_millis(500));
                for p in unique {
                    if !p.is_dir() {
                        statuses.insert(
                            p.clone(),
                            RepoQuickStatus {
                                is_missing: true,
                                ..Default::default()
                            },
                        );
                        failed.push((p, "directory not found".to_string()));
                        continue;
                    }
                    let matched = resolve_repo_bulk_fetch_account(&engine, &p, &hosting_accounts);
                    let matched_idx = matched.as_ref().map(|(i, _)| *i);
                    let acct = matched.map(|(_, a)| a);
                    let (res, refreshed) =
                        run_git_op_with_account_refresh(&mut engine, acct, |eng, auth| {
                            eng.fetch_all_prune_with_auth(&p, auth)
                        });
                    if let (Some(idx), Some(ref_acct)) = (matched_idx, refreshed) {
                        hosting_accounts[idx] = ref_acct.clone();
                        refreshed_accounts.push(ref_acct);
                    }
                    match res {
                        Ok(_) => succeeded += 1,
                        Err(err) => failed.push((p.clone(), err.to_string())),
                    }
                    let qs = engine.load_repo_quick_status(&p);
                    statuses.insert(p, qs);
                }
                FsWatcher::suppress_handle_for(&fs_suppress, Duration::from_millis(500));
                let command_records = std::mem::take(&mut engine.command_log);
                let _ = tx.send(BulkFetchOutcome {
                    repos_total,
                    succeeded,
                    failed,
                    statuses,
                    command_records,
                    scope_label,
                    refreshed_accounts,
                });
                ctx_clone.request_repaint();
            })
            .map(|_| ());
        if let Err(err) = spawn_res {
            self.bulk_in_flight = false;
            self.bulk_started_at = None;
            self.bulk_scope_label = None;
            self.last_error = Some(err.to_string());
        }
    }

    pub(crate) fn spawn_workspace_status_probe(
        &mut self,
        ctx: &egui::Context,
        repos: Vec<PathBuf>,
    ) {
        let unique = deduplicate_repo_paths(repos);
        if self.status_probe_in_flight || unique.is_empty() {
            return;
        }
        self.status_probe_in_flight = true;
        self.last_status_probe_at = Some(Instant::now());
        let tx = self.status_tx.clone();
        let ctx_clone = ctx.clone();
        let spawn_res = std::thread::Builder::new()
            .name("cg-repo-status-probe".to_string())
            .spawn(move || {
                let mut engine = GitEngine::new();
                let mut statuses = HashMap::with_capacity(unique.len());
                for p in unique {
                    let qs = engine.load_repo_quick_status(&p);
                    statuses.insert(p, qs);
                }
                let _ = tx.send(WorkspaceStatusOutcome { statuses });
                ctx_clone.request_repaint();
            })
            .map(|_| ());
        if spawn_res.is_err() {
            self.status_probe_in_flight = false;
        }
    }

    pub(super) fn apply_spawn_result(&mut self, res: std::io::Result<()>) {
        if let Err(err) = res {
            self.in_flight = false;
            self.in_flight_started_at = None;
            self.last_error = Some(err.to_string());
        }
    }
}

impl CleverGitApp {
    pub(crate) fn poll_auto_fetch(&mut self, ctx: &egui::Context) {
        let completed = self.auto_fetch.drain_completed();
        for outcome in completed {
            self.apply_refreshed_hosting_account(outcome.refreshed_account);
            self.append_command_records(outcome.command_records);
            if outcome.result.is_ok()
                && self
                    .config
                    .active_repo_path
                    .as_ref()
                    .is_some_and(|a| paths_refer_to_same_repo(a, &outcome.repo))
                && !self.jobs.is_slot_busy(JobSlot::RepoRefresh)
            {
                self.request_refresh_repository(ctx);
            }
        }
        self.poll_bulk_fetch_and_status(ctx);

        if !self.config.auto_fetch_enabled
            || self.auto_fetch.is_fetching()
            || self.jobs.is_remote_busy()
        {
            return;
        }
        let Some(repo) = self.config.active_repo_path.as_ref() else {
            return;
        };
        if !repo.is_dir()
            || !paths_refer_to_same_repo(&self.snapshot.root_path, repo)
            || self.snapshot.remotes.is_empty()
        {
            return;
        }

        let mins = self.config.auto_fetch_interval_mins.clamp(
            cg_core::MIN_AUTO_FETCH_INTERVAL_MINS,
            cg_core::MAX_AUTO_FETCH_INTERVAL_MINS,
        );
        let interval = Duration::from_secs(u64::from(mins) * 60);
        let elapsed = self.auto_fetch.last_attempt_at.elapsed();
        if elapsed < interval {
            if !cfg!(test) {
                ctx.request_repaint_after((interval - elapsed).min(Duration::from_secs(30)));
            }
            return;
        }

        let acct = self.resolve_remote_hosting_account_for(None);
        self.auto_fetch.spawn_fetch(
            ctx,
            repo.clone(),
            acct,
            Arc::clone(&self.jobs.fs_suppress_handle),
        );
    }

    fn poll_bulk_fetch_and_status(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        for bulk in self.auto_fetch.drain_bulk_completed() {
            for ref_acct in bulk.refreshed_accounts {
                self.apply_refreshed_hosting_account(Some(ref_acct));
            }
            self.append_command_records(bulk.command_records);
            let active_touched = self
                .config
                .active_repo_path
                .as_ref()
                .is_some_and(|a| {
                    bulk.statuses
                        .keys()
                        .any(|k| paths_refer_to_same_repo(k, a))
                });
            for (p, st) in bulk.statuses {
                self.auto_fetch.repo_statuses.insert(p, st);
            }
            self.auto_fetch.repo_statuses_gen =
                self.auto_fetch.repo_statuses_gen.wrapping_add(1);
            if bulk.failed.is_empty() {
                self.modals.status_toast = format!(
                    "{}: {} ({}/{})",
                    tr.job_bulk_fetch_done, bulk.scope_label, bulk.succeeded, bulk.repos_total
                );
                self.modals.toast_is_error = false;
            } else {
                let first_err = bulk
                    .failed
                    .first()
                    .map(|(p, e)| format!("{}: {e}", p.display()))
                    .unwrap_or_default();
                self.modals.status_toast = format!(
                    "{}: {} ({}/{}) — {first_err}",
                    tr.job_bulk_fetch_done, bulk.scope_label, bulk.succeeded, bulk.repos_total
                );
                self.modals.toast_is_error = true;
            }
            if active_touched && !self.jobs.is_slot_busy(JobSlot::RepoRefresh) {
                self.request_refresh_repository(ctx);
            }
        }

        for probe in self.auto_fetch.drain_status_completed() {
            for (p, st) in probe.statuses {
                self.auto_fetch.repo_statuses.insert(p, st);
            }
            self.auto_fetch.repo_statuses_gen =
                self.auto_fetch.repo_statuses_gen.wrapping_add(1);
        }

        if cfg!(test) || self.config.repositories.is_empty() || self.auto_fetch.status_probe_in_flight {
            return;
        }
        let repo_hash = hash_repo_list(&self.config.repositories);
        let due = self.auto_fetch.last_repo_list_hash != repo_hash
            || self
                .auto_fetch
                .last_status_probe_at
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(30));
        if due {
            self.auto_fetch.last_repo_list_hash = repo_hash;
            let paths = self.config.repositories.iter().map(|r| r.path.clone()).collect();
            self.auto_fetch.spawn_workspace_status_probe(ctx, paths);
        }
    }

    pub(crate) fn trigger_auto_fetch_now(&mut self, ctx: &egui::Context) {
        if self.auto_fetch.is_fetching() || self.jobs.is_remote_busy() {
            return;
        }
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        if !repo.is_dir() || self.snapshot.remotes.is_empty() {
            return;
        }
        let acct = self.resolve_remote_hosting_account_for(None);
        self.auto_fetch.spawn_fetch(
            ctx,
            repo,
            acct,
            Arc::clone(&self.jobs.fs_suppress_handle),
        );
    }

    pub(crate) fn trigger_bulk_fetch_repos(
        &mut self,
        ctx: &egui::Context,
        group_filter: Option<&str>,
    ) {
        if self.auto_fetch.is_bulk_fetching() {
            return;
        }
        let repos: Vec<PathBuf> = if let Some(group_name) = group_filter {
            self.config
                .repositories_in_group(Some(group_name))
                .into_iter()
                .map(|r| r.path.clone())
                .collect()
        } else {
            self.config
                .repositories
                .iter()
                .map(|r| r.path.clone())
                .collect()
        };
        if repos.is_empty() {
            return;
        }
        let tr = self.config.i18n();
        let scope_label = group_filter
            .map(str::to_string)
            .unwrap_or_else(|| tr.dock_repositories.to_string());
        let hosting_accounts: Vec<cg_core::HostingAccount> = self
            .config
            .hosting_accounts
            .iter()
            .filter(|a| a.use_for_git_https && !a.token.trim().is_empty())
            .cloned()
            .collect();
        self.modals.status_toast = format!("{} ({})...", tr.sb_fetch_all_repos, repos.len());
        self.modals.toast_is_error = false;
        self.auto_fetch.spawn_bulk_fetch(
            ctx, repos, scope_label, hosting_accounts, Arc::clone(&self.jobs.fs_suppress_handle),
        );
    }
}
