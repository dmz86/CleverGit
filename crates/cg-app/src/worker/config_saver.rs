#[cfg(test)]
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[cfg(test)]
use cg_core::MemorySecretStore;
use cg_core::WorkspaceConfig;
use eframe::egui;

#[derive(Debug, Clone)]
pub(crate) enum SaveTarget {
    Production,
    #[cfg(test)]
    Custom { path: PathBuf },
}

enum SaveCmd {
    Save(WorkspaceConfig),
    DeleteSecretAndSave(cg_core::HostingAccount, WorkspaceConfig),
    FlushAndExit(WorkspaceConfig, mpsc::SyncSender<Result<(), String>>),
}

fn execute_save(cfg: &WorkspaceConfig, target: &SaveTarget) -> Result<(), String> {
    match target {
        SaveTarget::Production => cfg.save().map_err(|e| e.to_string()),
        #[cfg(test)]
        SaveTarget::Custom { path } => {
            let mem = MemorySecretStore::default();
            cfg.save_to(path, &mem).map_err(|e| e.to_string())
        }
    }
}

fn execute_delete_secret(acct: &cg_core::HostingAccount, target: &SaveTarget) -> Result<(), String> {
    match target {
        SaveTarget::Production => {
            WorkspaceConfig::delete_hosting_account_secret(acct).map_err(|e| e.to_string())
        }
        #[cfg(test)]
        SaveTarget::Custom { .. } => {
            let mem = MemorySecretStore::default();
            WorkspaceConfig::delete_hosting_account_secret_with_store(acct, &mem)
                .map_err(|e| e.to_string())
        }
    }
}

/// Debounced, off-thread configuration persistence manager (`400ms` default debounce)
/// with serialized atomic `0600` writes and synchronous `flush_sync` on `on_exit`.
pub(crate) struct ConfigSaveManager {
    dirty_since: Option<Instant>,
    debounce: Duration,
    tx: Option<mpsc::Sender<SaveCmd>>,
    rx: mpsc::Receiver<Result<(), String>>,
    worker: Option<JoinHandle<()>>,
    target: SaveTarget,
    in_flight: bool,
}

impl ConfigSaveManager {
    pub(crate) fn new() -> Self {
        Self::with_target(SaveTarget::Production, Duration::from_millis(400))
    }

    #[cfg(test)]
    pub(crate) fn new_for_test(path: PathBuf, debounce: Duration) -> Self {
        Self::with_target(SaveTarget::Custom { path }, debounce)
    }

    fn with_target(target: SaveTarget, debounce: Duration) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<SaveCmd>();
        let (res_tx, res_rx) = mpsc::channel::<Result<(), String>>();
        let target_clone = target.clone();

        let handle = std::thread::Builder::new()
            .name("cg-config-saver".to_string())
            .spawn(move || {
                while let Ok(cmd) = cmd_rx.recv() {
                    match cmd {
                        SaveCmd::Save(mut latest_cfg) => {
                            let mut flush_ack: Option<mpsc::SyncSender<Result<(), String>>> = None;
                            // Coalesce any queued intermediate Save commands to the newest snapshot
                            while let Ok(next_cmd) = cmd_rx.try_recv() {
                                match next_cmd {
                                    SaveCmd::Save(newer) => latest_cfg = newer,
                                    SaveCmd::DeleteSecretAndSave(acct, newer) => {
                                        if let Err(err) = execute_delete_secret(&acct, &target_clone) {
                                            let _ = res_tx.send(Err(err));
                                        }
                                        latest_cfg = newer;
                                    }
                                    SaveCmd::FlushAndExit(newer, ack) => {
                                        latest_cfg = newer;
                                        flush_ack = Some(ack);
                                        break;
                                    }
                                }
                            }
                            let res = execute_save(&latest_cfg, &target_clone);
                            if let Some(ack) = flush_ack {
                                let _ = ack.send(res);
                                break;
                            } else {
                                let _ = res_tx.send(res);
                            }
                        }
                        SaveCmd::DeleteSecretAndSave(acct, cfg) => {
                            if let Err(err) = execute_delete_secret(&acct, &target_clone) {
                                let _ = res_tx.send(Err(err));
                            }
                            let res = execute_save(&cfg, &target_clone);
                            let _ = res_tx.send(res);
                        }
                        SaveCmd::FlushAndExit(cfg, ack) => {
                            let res = execute_save(&cfg, &target_clone);
                            let _ = ack.send(res);
                            break;
                        }
                    }
                }
            })
            .ok();

        Self {
            dirty_since: None,
            debounce,
            tx: Some(cmd_tx),
            rx: res_rx,
            worker: handle,
            target,
            in_flight: false,
        }
    }

    pub(crate) fn mark_dirty(&mut self, ctx: &egui::Context) {
        self.dirty_since = Some(Instant::now());
        ctx.request_repaint_after(self.debounce + Duration::from_millis(20));
    }

    pub(crate) fn is_dirty(&self) -> bool {
        self.dirty_since.is_some()
    }

    pub(crate) fn save_now_async(&mut self, config: WorkspaceConfig) {
        self.dirty_since = None;
        if let Some(tx) = &self.tx {
            self.in_flight = true;
            if let Err(err) = tx.send(SaveCmd::Save(config)) {
                self.in_flight = false;
                let SaveCmd::Save(fallback_cfg) = err.0 else {
                    return;
                };
                let _ = execute_save(&fallback_cfg, &self.target);
            }
        }
    }

    pub(crate) fn delete_secret_and_save_async(
        &mut self,
        acct: cg_core::HostingAccount,
        config: WorkspaceConfig,
    ) {
        self.dirty_since = None;
        if let Some(tx) = &self.tx {
            self.in_flight = true;
            if let Err(err) = tx.send(SaveCmd::DeleteSecretAndSave(acct, config)) {
                self.in_flight = false;
                if let SaveCmd::DeleteSecretAndSave(a, c) = err.0 {
                    let _ = execute_delete_secret(&a, &self.target);
                    let _ = execute_save(&c, &self.target);
                }
            }
        }
    }

    pub(crate) fn tick(&mut self, config: &WorkspaceConfig, ctx: &egui::Context) -> Vec<String> {
        let mut errors = Vec::new();
        while let Ok(res) = self.rx.try_recv() {
            self.in_flight = false;
            if let Err(err) = res {
                errors.push(err);
            }
        }
        if let Some(since) = self.dirty_since {
            let elapsed = since.elapsed();
            if elapsed >= self.debounce {
                self.save_now_async(config.clone());
            } else {
                let rem = self.debounce.saturating_sub(elapsed);
                ctx.request_repaint_after(rem + Duration::from_millis(20));
            }
        }
        errors
    }

    /// Synchronously flush pending config edits on application shutdown (`eframe::App::on_exit`).
    pub(crate) fn flush_sync(&mut self, config: &WorkspaceConfig) -> Result<(), String> {
        self.dirty_since = None;
        if let Some(tx) = self.tx.take() {
            let (ack_tx, ack_rx) = mpsc::sync_channel(1);
            if tx.send(SaveCmd::FlushAndExit(config.clone(), ack_tx)).is_ok() {
                match ack_rx.recv_timeout(Duration::from_secs(5)) {
                    Ok(res) => {
                        if let Some(handle) = self.worker.take() {
                            let _ = handle.join();
                        }
                        return res;
                    }
                    Err(e) => {
                        // Detach worker so a stalled OS keyring / DBus call cannot hang app exit.
                        self.worker.take();
                        return Err(format!("Config flush timeout: {e}"));
                    }
                }
            }
        }
        execute_save(config, &self.target)
    }
}

impl Drop for ConfigSaveManager {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_config_saver_debounce_and_flush_sync() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let cfg_path = dir.path().join("workspace.json");
        let mut mgr = ConfigSaveManager::new_for_test(cfg_path.clone(), Duration::from_millis(25));
        let ctx = egui::Context::default();
        let mut cfg = WorkspaceConfig {
            dark_mode: false,
            ..WorkspaceConfig::default()
        };

        mgr.mark_dirty(&ctx);
        assert!(mgr.is_dirty());

        // Wait past debounce and tick to dispatch off-thread save
        std::thread::sleep(Duration::from_millis(40));
        let errs = mgr.tick(&cfg, &ctx);
        assert!(errs.is_empty());
        assert!(!mgr.is_dirty());

        // Update config and flush synchronously
        cfg.dark_mode = true;
        mgr.flush_sync(&cfg).expect("flush_sync succeeds");
        assert!(cfg_path.exists());
        let saved_raw = std::fs::read_to_string(&cfg_path).expect("read saved config");
        assert!(saved_raw.contains("\"dark_mode\": true"));
    }
}
