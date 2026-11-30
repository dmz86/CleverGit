use std::fs;
use std::path::Path;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::{GitEngine, normalize_repo_rel_posix};

const VALID_MAINTENANCE_TASKS: [&str; 6] = [
    "gc",
    "commit-graph",
    "prefetch",
    "loose-objects",
    "incremental-repack",
    "pack-refs",
];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SparseCheckoutStatus {
    pub enabled: bool,
    pub cone_mode: bool,
    pub patterns: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaintenanceStatus {
    pub enabled: bool,
    pub auto_enabled: bool,
    pub registered: bool,
    pub strategy: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsMonitorStatus {
    pub enabled: bool,
    pub raw_value: Option<String>,
}

impl GitEngine {
    /// Inspect sparse-checkout status (`core.sparseCheckout`, `core.sparseCheckoutCone`, and patterns).
    pub fn sparse_checkout_status(&mut self, repo: &Path) -> Result<SparseCheckoutStatus> {
        if !repo.is_dir() {
            bail!("Repository path not found: {}", repo.display());
        }
        let enabled = self
            .read_git_stdout_unlogged(repo, &["config", "--bool", "--get", "core.sparseCheckout"])
            .as_deref()
            == Some("true");
        let cone_mode = self
            .read_git_stdout_unlogged(
                repo,
                &["config", "--bool", "--get", "core.sparseCheckoutCone"],
            )
            .as_deref()
            == Some("true");

        let patterns = if enabled {
            self.run_git(repo, &["sparse-checkout", "list"])
                .unwrap_or_default()
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(String::from)
                .collect()
        } else {
            Vec::new()
        };

        Ok(SparseCheckoutStatus {
            enabled,
            cone_mode,
            patterns,
        })
    }

    /// Initialize cone-mode sparse-checkout on `repo`.
    pub fn sparse_checkout_init_cone(&mut self, repo: &Path) -> Result<String> {
        self.run_git(repo, &["sparse-checkout", "init", "--cone"])
    }

    /// Set cone-mode sparse-checkout directories, validating each path with `normalize_repo_rel_posix`.
    pub fn sparse_checkout_set(&mut self, repo: &Path, dirs: &[String]) -> Result<String> {
        if dirs.is_empty() {
            bail!("Provide at least one directory for sparse-checkout set.");
        }
        let normalized: Vec<String> = dirs
            .iter()
            .map(|d| normalize_repo_rel_posix(d))
            .collect::<Result<Vec<_>>>()?;

        let mut args = vec!["sparse-checkout", "set", "--cone", "--"];
        for d in &normalized {
            args.push(d.as_str());
        }
        self.run_git(repo, &args)
    }

    /// Add cone-mode sparse-checkout directories, validating each path with `normalize_repo_rel_posix`.
    pub fn sparse_checkout_add(&mut self, repo: &Path, dirs: &[String]) -> Result<String> {
        if dirs.is_empty() {
            bail!("Provide at least one directory for sparse-checkout add.");
        }
        let normalized: Vec<String> = dirs
            .iter()
            .map(|d| normalize_repo_rel_posix(d))
            .collect::<Result<Vec<_>>>()?;

        let mut args = vec!["sparse-checkout", "add", "--"];
        for d in &normalized {
            args.push(d.as_str());
        }
        self.run_git(repo, &args)
    }

    /// Disable sparse-checkout (clean no-op if repository is already full checkout).
    pub fn sparse_checkout_disable(&mut self, repo: &Path) -> Result<String> {
        self.run_git(repo, &["sparse-checkout", "disable"])
    }

    /// Inspect `git maintenance` configuration and global registration status for `repo`.
    pub fn maintenance_status(&mut self, repo: &Path) -> Result<MaintenanceStatus> {
        self.maintenance_status_with_global_config(repo, None)
    }

    pub fn maintenance_status_with_global_config(
        &mut self,
        repo: &Path,
        global_cfg: Option<&Path>,
    ) -> Result<MaintenanceStatus> {
        if !repo.is_dir() {
            bail!("Repository path not found: {}", repo.display());
        }
        let auto_enabled = self
            .read_git_stdout_unlogged(repo, &["config", "--bool", "--get", "maintenance.auto"])
            .as_deref()
            == Some("true");
        let strategy = self
            .read_git_stdout_unlogged(repo, &["config", "--get", "maintenance.strategy"])
            .filter(|s| !s.is_empty());

        let canon_repo = fs::canonicalize(repo).unwrap_or_else(|_| repo.to_path_buf());
        let registered_raw = if let Some(cfg) = global_cfg {
            let cfg_str = cfg.to_string_lossy().into_owned();
            self.read_git_stdout_unlogged(
                repo,
                &["config", "--file", &cfg_str, "--get-all", "maintenance.repo"],
            )
        } else {
            self.read_git_stdout_unlogged(
                repo,
                &["config", "--global", "--get-all", "maintenance.repo"],
            )
        }
        .unwrap_or_default();

        let registered = registered_raw.lines().any(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                return false;
            }
            let p = Path::new(trimmed);
            fs::canonicalize(p)
                .map(|c| c == canon_repo)
                .unwrap_or_else(|_| p == repo || p == canon_repo)
        });

        Ok(MaintenanceStatus {
            enabled: registered || auto_enabled,
            auto_enabled,
            registered,
            strategy,
        })
    }

    /// Enable or disable `git maintenance` for `repo` (configures `maintenance.auto`, `maintenance.strategy`,
    /// and registers/unregisters in global git config without failing on headless cron/systemd).
    pub fn maintenance_set_enabled(&mut self, repo: &Path, enabled: bool) -> Result<String> {
        self.maintenance_set_enabled_with_global_config(repo, enabled, None)
    }

    pub fn maintenance_set_enabled_with_global_config(
        &mut self,
        repo: &Path,
        enabled: bool,
        global_cfg: Option<&Path>,
    ) -> Result<String> {
        if !repo.is_dir() {
            bail!("Repository path not found: {}", repo.display());
        }
        let cfg_arg = global_cfg.map(|p| p.to_string_lossy().into_owned());
        if enabled {
            let mut reg_args = vec!["maintenance", "register"];
            if let Some(ref cfg) = cfg_arg {
                reg_args.push("--config-file");
                reg_args.push(cfg.as_str());
            }
            let out = self.run_git(repo, &reg_args)?;
            self.run_git(repo, &["config", "maintenance.auto", "true"])?;
            self.run_git(repo, &["config", "maintenance.strategy", "incremental"])?;
            Ok(out)
        } else {
            self.run_git(repo, &["config", "maintenance.auto", "false"])?;
            let mut unreg_args = vec!["maintenance", "unregister", "--force"];
            if let Some(ref cfg) = cfg_arg {
                unreg_args.push("--config-file");
                unreg_args.push(cfg.as_str());
            }
            match self.run_git(repo, &unreg_args) {
                Ok(out) => Ok(out),
                Err(_) => Ok("Maintenance disabled locally.".to_string()),
            }
        }
    }

    /// Run `git maintenance run` for allowlisted maintenance tasks (defaults to `gc`).
    pub fn maintenance_run(&mut self, repo: &Path, tasks: &[&str]) -> Result<String> {
        if !repo.is_dir() {
            bail!("Repository path not found: {}", repo.display());
        }
        let mut owned_args = vec!["maintenance".to_string(), "run".to_string()];
        if tasks.is_empty() {
            owned_args.push("--task=gc".to_string());
        } else {
            for &task in tasks {
                let trimmed = task.trim();
                if !VALID_MAINTENANCE_TASKS.contains(&trimmed) {
                    bail!("Unsupported git maintenance task: '{trimmed}'");
                }
                owned_args.push(format!("--task={trimmed}"));
            }
        }
        let arg_refs: Vec<&str> = owned_args.iter().map(String::as_str).collect();
        self.run_git(repo, &arg_refs)
    }

    /// Inspect `core.fsmonitor` status for `repo`.
    pub fn fsmonitor_status(&mut self, repo: &Path) -> Result<FsMonitorStatus> {
        if !repo.is_dir() {
            bail!("Repository path not found: {}", repo.display());
        }
        let raw_value = self
            .read_git_stdout_unlogged(repo, &["config", "--get", "core.fsmonitor"])
            .filter(|s| !s.is_empty());
        let enabled = matches!(
            raw_value.as_deref().map(str::trim),
            Some(v) if !v.is_empty() && !v.eq_ignore_ascii_case("false") && v != "0"
        );
        Ok(FsMonitorStatus { enabled, raw_value })
    }

    /// Enable or disable `core.fsmonitor` locally in `repo`.
    pub fn fsmonitor_set_enabled(&mut self, repo: &Path, enabled: bool) -> Result<String> {
        self.run_git(
            repo,
            &[
                "config",
                "core.fsmonitor",
                if enabled { "true" } else { "false" },
            ],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::init_temp_git_repo;
    use crate::{CloneAuth, CloneOptions};

    #[test]
    fn test_sparse_checkout_cone_lifecycle_and_spaces_in_dir() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        fs::create_dir_all(repo.join("packages/my app")).expect("mkdir1");
        fs::create_dir_all(repo.join("packages/other")).expect("mkdir2");
        fs::write(repo.join("packages/my app/index.js"), "console.log(1);\n").expect("w1");
        fs::write(repo.join("packages/other/index.js"), "console.log(2);\n").expect("w2");
        engine
            .stage_files(
                repo,
                &[
                    "packages/my app/index.js".to_string(),
                    "packages/other/index.js".to_string(),
                ],
            )
            .expect("stage");
        engine.commit(repo, "monorepo", false, false, false).expect("commit");

        let st0 = engine.sparse_checkout_status(repo).expect("st0");
        assert!(!st0.enabled);

        engine.sparse_checkout_init_cone(repo).expect("init cone");
        engine
            .sparse_checkout_set(repo, &["packages/my app".to_string()])
            .expect("set cone");

        let st1 = engine.sparse_checkout_status(repo).expect("st1");
        assert!(st1.enabled);
        assert!(st1.cone_mode);
        assert!(st1.patterns.iter().any(|p| p == "packages/my app"));
        assert!(repo.join("packages/my app/index.js").is_file());
        assert!(!repo.join("packages/other/index.js").exists());

        engine
            .sparse_checkout_add(repo, &["packages/other".to_string()])
            .expect("add cone");
        assert!(repo.join("packages/other/index.js").is_file());

        engine.sparse_checkout_disable(repo).expect("disable 1");
        engine.sparse_checkout_disable(repo).expect("disable 2 noop");
        let st2 = engine.sparse_checkout_status(repo).expect("st2");
        assert!(!st2.enabled);
    }

    #[test]
    fn test_sparse_checkout_rejects_traversal_and_dot_git() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        for bad in ["../etc", "/etc/passwd", ".git/hooks", "a\0b"] {
            assert!(
                engine
                    .sparse_checkout_set(repo, &[bad.to_string()])
                    .is_err(),
                "expected sparse_checkout_set to reject '{bad}'"
            );
        }
        assert!(engine.sparse_checkout_set(repo, &[]).is_err());
    }

    #[test]
    fn test_clone_options_partial_clone_blobless_and_sparse_cone() {
        let bare = tempfile::TempDir::new().expect("bare");
        let mut bare_eng = GitEngine::new();
        bare_eng
            .run_git(bare.path(), &["init", "--bare", "-b", "main"])
            .expect("bare init");

        let seed = tempfile::TempDir::new().expect("seed");
        let mut seed_eng = init_temp_git_repo(seed.path());
        fs::create_dir_all(seed.path().join("apps/web")).expect("mkdir");
        fs::write(seed.path().join("apps/web/app.ts"), "export {};\n").expect("write");
        seed_eng
            .stage_file(seed.path(), "apps/web/app.ts")
            .expect("stage");
        seed_eng
            .commit(seed.path(), "seed monorepo", false, false, false)
            .expect("commit");
        seed_eng
            .run_git(
                seed.path(),
                &["remote", "add", "origin", bare.path().to_str().expect("utf8")],
            )
            .expect("remote");
        seed_eng
            .run_git(seed.path(), &["push", "-u", "origin", "main"])
            .expect("push");

        let dest = tempfile::TempDir::new().expect("dest");
        let target_dir = dest.path().join("cloned");
        let url = bare.path().to_str().expect("utf8");
        GitEngine::clone_repository(
            url,
            &target_dir,
            &CloneAuth::Anonymous,
            &CloneOptions {
                partial_clone_blobless: true,
                sparse_cone: true,
                ..Default::default()
            },
        )
        .expect("partial + sparse clone");

        let cfg = fs::read_to_string(target_dir.join(".git/config")).expect("read config");
        assert!(cfg.contains("partialclonefilter = blob:none"));

        let mut eng = GitEngine::new();
        let status = eng.sparse_checkout_status(&target_dir).expect("status");
        assert!(status.enabled);
        assert!(status.cone_mode);
        assert!(!target_dir.join("apps/web/app.ts").exists());
    }

    #[test]
    fn test_maintenance_and_fsmonitor_lifecycle() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let repo = dir.path();
        let mut engine = init_temp_git_repo(repo);

        let fs0 = engine.fsmonitor_status(repo).expect("fs0");
        assert!(!fs0.enabled);

        engine.fsmonitor_set_enabled(repo, true).expect("fs on");
        assert!(engine.fsmonitor_status(repo).expect("fs1").enabled);

        engine.fsmonitor_set_enabled(repo, false).expect("fs off");
        assert!(!engine.fsmonitor_status(repo).expect("fs2").enabled);

        engine.maintenance_run(repo, &["gc"]).expect("gc");
        assert!(
            engine
                .maintenance_run(repo, &["--upload-pack=id"])
                .is_err()
        );

        let global_cfg_dir = tempfile::TempDir::new().expect("cfgdir");
        let global_cfg = global_cfg_dir.path().join("gitconfig");
        fs::write(&global_cfg, "").expect("touch");

        engine
            .maintenance_set_enabled_with_global_config(repo, true, Some(&global_cfg))
            .expect("maint enable");
        let st_on = engine
            .maintenance_status_with_global_config(repo, Some(&global_cfg))
            .expect("st on");
        assert!(st_on.enabled);
        assert!(st_on.auto_enabled);
        assert!(st_on.registered);
        assert_eq!(st_on.strategy.as_deref(), Some("incremental"));

        engine
            .maintenance_set_enabled_with_global_config(repo, false, Some(&global_cfg))
            .expect("maint disable");
        let st_off = engine
            .maintenance_status_with_global_config(repo, Some(&global_cfg))
            .expect("st off");
        assert!(!st_off.enabled);
        assert!(!st_off.auto_enabled);
        assert!(!st_off.registered);
    }
}
