use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, mpsc::Sender};
use std::time::Duration;

use cg_core::I18n;
use cg_git::{
    FsMonitorStatus, GitCommandRecord, GitEngine, MaintenanceStatus, SparseCheckoutStatus,
    SshKeyMetadata,
};
use eframe::egui;

use crate::app::CleverGitApp;
use crate::worker::FsWatcher;

#[derive(Debug, Clone)]
pub(crate) enum SshKeyJobOp {
    ListKeys,
    GenerateEd25519 {
        name: String,
        comment: String,
        passphrase: String,
    },
    TestConnection {
        host_or_url: String,
        private_key: Option<PathBuf>,
        accept_new_host_key: bool,
    },
}

pub(crate) enum SshKeyJobOutput {
    KeysListed(Result<Vec<SshKeyMetadata>, String>),
    Generated(Result<SshKeyMetadata, String>),
    TestCompleted { ok: bool, message: String },
}

#[derive(Debug, Clone)]
pub(crate) enum MonorepoJobOp {
    LoadStatus { repo: PathBuf },
    SparseInitCone { repo: PathBuf },
    SparseSet { repo: PathBuf, dirs: Vec<String> },
    SparseAdd { repo: PathBuf, dirs: Vec<String> },
    SparseDisable { repo: PathBuf },
    MaintenanceSetEnabled { repo: PathBuf, enabled: bool },
    MaintenanceRun { repo: PathBuf, tasks: Vec<String> },
    FsMonitorSetEnabled { repo: PathBuf, enabled: bool },
}

pub(crate) enum MonorepoJobOutput {
    StatusLoaded {
        repo: PathBuf,
        sparse: Result<SparseCheckoutStatus, String>,
        maintenance: Result<MaintenanceStatus, String>,
        fsmonitor: Result<FsMonitorStatus, String>,
    },
    MutationDone {
        repo: PathBuf,
        refresh_repo_tree: bool,
        result: Result<String, String>,
        sparse: Option<SparseCheckoutStatus>,
        maintenance: Option<MaintenanceStatus>,
        fsmonitor: Option<FsMonitorStatus>,
        command_records: Vec<GitCommandRecord>,
    },
}

pub(crate) fn spawn_ssh_key_job(
    ctx: &egui::Context,
    tx: Sender<SshKeyJobOutput>,
    op: SshKeyJobOp,
) {
    let ctx = ctx.clone();
    std::thread::Builder::new()
        .name("cg-ssh-key-job".to_string())
        .spawn(move || {
            let out = match op {
                SshKeyJobOp::ListKeys => {
                    SshKeyJobOutput::KeysListed(GitEngine::list_ssh_key_metadata().map_err(|e| e.to_string()))
                }
                SshKeyJobOp::GenerateEd25519 {
                    name,
                    comment,
                    passphrase,
                } => SshKeyJobOutput::Generated(
                    GitEngine::generate_ssh_ed25519_key(&name, &comment, &passphrase)
                        .map_err(|e| e.to_string()),
                ),
                SshKeyJobOp::TestConnection {
                    host_or_url,
                    private_key,
                    accept_new_host_key,
                } => match GitEngine::test_ssh_connection(
                    &host_or_url,
                    private_key.as_deref(),
                    accept_new_host_key,
                ) {
                    Ok(msg) => SshKeyJobOutput::TestCompleted {
                        ok: true,
                        message: msg,
                    },
                    Err(e) => SshKeyJobOutput::TestCompleted {
                        ok: false,
                        message: e.to_string(),
                    },
                },
            };
            let _ = tx.send(out);
            ctx.request_repaint();
        })
        .ok();
}

pub(crate) fn spawn_monorepo_job(
    ctx: &egui::Context,
    tx: Sender<MonorepoJobOutput>,
    fs_suppress: Arc<AtomicU64>,
    op: MonorepoJobOp,
    tr: &'static I18n,
) {
    let ctx = ctx.clone();
    std::thread::Builder::new()
        .name("cg-monorepo-job".to_string())
        .spawn(move || {
            let mut engine = GitEngine::new();
            let is_mutation = !matches!(op, MonorepoJobOp::LoadStatus { .. });
            if is_mutation {
                FsWatcher::suppress_handle_for(&fs_suppress, Duration::from_millis(350));
            }
            let out = execute_monorepo_job(&mut engine, op, tr);
            if is_mutation {
                FsWatcher::suppress_handle_for(&fs_suppress, Duration::from_millis(350));
            }
            let _ = tx.send(out);
            ctx.request_repaint();
        })
        .ok();
}

fn execute_monorepo_job(
    engine: &mut GitEngine,
    op: MonorepoJobOp,
    tr: &'static I18n,
) -> MonorepoJobOutput {
    match op {
        MonorepoJobOp::LoadStatus { repo } => MonorepoJobOutput::StatusLoaded {
            sparse: engine.sparse_checkout_status(&repo).map_err(|e| e.to_string()),
            maintenance: engine.maintenance_status(&repo).map_err(|e| e.to_string()),
            fsmonitor: engine.fsmonitor_status(&repo).map_err(|e| e.to_string()),
            repo,
        },
        MonorepoJobOp::SparseInitCone { repo } => {
            let res = engine.sparse_checkout_init_cone(&repo);
            finish_monorepo_mutation(engine, repo, true, res, tr)
        }
        MonorepoJobOp::SparseSet { repo, dirs } => {
            let res = engine.sparse_checkout_set(&repo, &dirs);
            finish_monorepo_mutation(engine, repo, true, res, tr)
        }
        MonorepoJobOp::SparseAdd { repo, dirs } => {
            let res = engine.sparse_checkout_add(&repo, &dirs);
            finish_monorepo_mutation(engine, repo, true, res, tr)
        }
        MonorepoJobOp::SparseDisable { repo } => {
            let res = engine.sparse_checkout_disable(&repo);
            finish_monorepo_mutation(engine, repo, true, res, tr)
        }
        MonorepoJobOp::MaintenanceSetEnabled { repo, enabled } => {
            let res = engine.maintenance_set_enabled(&repo, enabled);
            finish_monorepo_mutation(engine, repo, false, res, tr)
        }
        MonorepoJobOp::MaintenanceRun { repo, tasks } => {
            let refs: Vec<&str> = tasks.iter().map(String::as_str).collect();
            let res = engine.maintenance_run(&repo, &refs);
            finish_monorepo_mutation(engine, repo, false, res, tr)
        }
        MonorepoJobOp::FsMonitorSetEnabled { repo, enabled } => {
            let res = engine.fsmonitor_set_enabled(&repo, enabled);
            finish_monorepo_mutation(engine, repo, false, res, tr)
        }
    }
}

fn finish_monorepo_mutation(
    engine: &mut GitEngine,
    repo: PathBuf,
    refresh_repo_tree: bool,
    res: anyhow::Result<String>,
    tr: &'static I18n,
) -> MonorepoJobOutput {
    let sparse = engine.sparse_checkout_status(&repo).ok();
    let maintenance = engine.maintenance_status(&repo).ok();
    let fsmonitor = engine.fsmonitor_status(&repo).ok();
    let result = match res {
        Ok(msg) if !msg.trim().is_empty() => Ok(msg),
        Ok(_) => Ok(tr.job_mono_updated.to_string()),
        Err(e) => Err(format!("{}: {e}", tr.job_mono_failed)),
    };
    MonorepoJobOutput::MutationDone {
        repo,
        refresh_repo_tree,
        result,
        sparse,
        maintenance,
        fsmonitor,
        command_records: std::mem::take(&mut engine.command_log),
    }
}

impl CleverGitApp {
    pub(crate) fn poll_ssh_key_jobs(&mut self, ctx: &egui::Context) {
        let tr = self.config.i18n();
        while let Ok(out) = self.modals.ssh_keys.job_rx.try_recv() {
            self.modals.ssh_keys.loading = false;
            match out {
                SshKeyJobOutput::KeysListed(Ok(list)) => {
                    self.clone_wizard.clone_ssh_keys =
                        list.iter().map(|k| k.private_path.clone()).collect();
                    self.modals.ssh_keys.keys = list;
                    if self.modals.ssh_keys.keys.is_empty() {
                        self.modals.ssh_keys.selected_key_idx = None;
                    } else if self
                        .modals
                        .ssh_keys
                        .selected_key_idx
                        .is_none_or(|i| i >= self.modals.ssh_keys.keys.len())
                    {
                        self.modals.ssh_keys.selected_key_idx = Some(0);
                    }
                }
                SshKeyJobOutput::KeysListed(Err(err)) => {
                    self.modals.ssh_keys.status = Some((true, err.clone()));
                    self.modals.status_toast = err;
                    self.modals.toast_is_error = true;
                }
                SshKeyJobOutput::Generated(Ok(meta)) => {
                    let msg = format!("{} ({})", tr.job_ssh_key_generated, meta.name);
                    self.modals.ssh_keys.status = Some((false, msg.clone()));
                    self.modals.status_toast = msg;
                    self.modals.toast_is_error = false;
                    self.modals.ssh_keys.loading = true;
                    spawn_ssh_key_job(
                        ctx,
                        self.modals.ssh_keys.job_tx.clone(),
                        SshKeyJobOp::ListKeys,
                    );
                }
                SshKeyJobOutput::Generated(Err(err)) => {
                    let msg = format!("{}: {err}", tr.job_ssh_key_failed);
                    self.modals.ssh_keys.status = Some((true, msg.clone()));
                    self.modals.status_toast = msg;
                    self.modals.toast_is_error = true;
                }
                SshKeyJobOutput::TestCompleted { ok, message } => {
                    self.modals.ssh_keys.status = Some((!ok, message.clone()));
                    self.modals.status_toast = message;
                    self.modals.toast_is_error = !ok;
                }
            }
        }
    }

    pub(crate) fn poll_monorepo_jobs(&mut self, ctx: &egui::Context) {
        while let Ok(out) = self.modals.monorepo_scale.job_rx.try_recv() {
            match out {
                MonorepoJobOutput::StatusLoaded {
                    repo,
                    sparse,
                    maintenance,
                    fsmonitor,
                } => {
                    let is_active = self.config.active_repo_path.as_ref().is_some_and(|a| {
                        crate::state::caches_repo_rows::paths_refer_to_same_repo(a, &repo)
                    });
                    if !is_active {
                        continue;
                    }
                    self.modals.monorepo_scale.busy = false;
                    if let Ok(s) = sparse {
                        self.modals.monorepo_scale.sparse_status = s;
                    }
                    if let Ok(m) = maintenance {
                        self.modals.monorepo_scale.maintenance_status = m;
                    }
                    if let Ok(f) = fsmonitor {
                        self.modals.monorepo_scale.fsmonitor_status = f;
                    }
                }
                MonorepoJobOutput::MutationDone {
                    repo,
                    refresh_repo_tree,
                    result,
                    sparse,
                    maintenance,
                    fsmonitor,
                    command_records,
                } => {
                    self.append_command_records(command_records);
                    let is_active = self.config.active_repo_path.as_ref().is_some_and(|a| {
                        crate::state::caches_repo_rows::paths_refer_to_same_repo(a, &repo)
                    });
                    if !is_active {
                        continue;
                    }
                    self.modals.monorepo_scale.busy = false;
                    if let Some(s) = sparse {
                        self.modals.monorepo_scale.sparse_status = s;
                    }
                    if let Some(m) = maintenance {
                        self.modals.monorepo_scale.maintenance_status = m;
                    }
                    if let Some(f) = fsmonitor {
                        self.modals.monorepo_scale.fsmonitor_status = f;
                    }
                    match result {
                        Ok(msg) => {
                            self.modals.monorepo_scale.status = Some((false, msg.clone()));
                            self.modals.status_toast = msg;
                            self.modals.toast_is_error = false;
                            if refresh_repo_tree {
                                self.request_refresh_repository(ctx);
                            }
                        }
                        Err(err) => {
                            self.modals.monorepo_scale.status = Some((true, err.clone()));
                            self.modals.status_toast = err;
                            self.modals.toast_is_error = true;
                        }
                    }
                }
            }
        }
    }
}
