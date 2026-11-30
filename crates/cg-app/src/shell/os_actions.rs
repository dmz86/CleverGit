use std::path::{Path, PathBuf};
use std::process::Command;

use crate::app::CleverGitApp;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsQuickAction {
    OpenInTerminal,
    RevealInFileManager,
    OpenInDefaultEditor,
}

pub fn resolve_os_action_target(
    repo_root: &Path,
    rel_subpath: Option<&str>,
) -> anyhow::Result<PathBuf> {
    match rel_subpath {
        Some(rel) => cg_git::resolve_repo_subpath(repo_root, rel),
        None => {
            let canon = std::fs::canonicalize(repo_root)?;
            anyhow::ensure!(canon.is_dir(), "Repository path is not a directory");
            Ok(canon)
        }
    }
}

pub fn open_in_terminal(target: &Path) -> anyhow::Result<()> {
    let dir_candidate = if target.is_file() {
        target.parent().unwrap_or(target)
    } else {
        target
    };
    let dir = std::fs::canonicalize(dir_candidate)?;
    anyhow::ensure!(dir.is_dir(), "Terminal target is not a directory");

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg("-a")
            .arg("Terminal")
            .arg(&dir)
            .spawn()?;
        return Ok(());
    }

    #[cfg(target_os = "windows")]
    {
        if Command::new("wt.exe").arg("-d").arg(&dir).spawn().is_ok() {
            return Ok(());
        }
        Command::new("powershell.exe").current_dir(&dir).spawn()?;
        return Ok(());
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(term_env) = std::env::var_os("TERMINAL")
            && !term_env.is_empty()
            && Command::new(&term_env).current_dir(&dir).spawn().is_ok()
        {
            return Ok(());
        }
        let candidates: &[(&str, &[&str])] = &[
            ("x-terminal-emulator", &[]),
            ("gnome-terminal", &["--working-directory"]),
            ("konsole", &["--workdir"]),
            ("xfce4-terminal", &["--working-directory"]),
            ("alacritty", &["--working-directory"]),
            ("kitty", &["--directory"]),
            ("wezterm", &["start", "--cwd"]),
            ("ghostty", &[]),
            ("foot", &["--working-directory"]),
            ("xterm", &[]),
        ];
        for &(bin, args) in candidates {
            let mut cmd = Command::new(bin);
            if args.is_empty() {
                cmd.current_dir(&dir);
            } else {
                cmd.args(args).arg(&dir);
            }
            if cmd.spawn().is_ok() {
                return Ok(());
            }
        }
        anyhow::bail!("No supported terminal emulator found in PATH")
    }
}

pub fn reveal_in_file_manager(target: &Path) -> anyhow::Result<()> {
    let canon = std::fs::canonicalize(target)?;

    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("open");
        if canon.is_file() {
            cmd.arg("-R");
        }
        cmd.arg(&canon).spawn()?;
        return Ok(());
    }

    #[cfg(target_os = "windows")]
    {
        if canon.is_file() {
            Command::new("explorer.exe")
                .arg(format!("/select,{}", canon.display()))
                .spawn()?;
        } else {
            open::that_detached(&canon)?;
        }
        return Ok(());
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if canon.is_file() {
            for bin in ["nautilus", "dolphin"] {
                if Command::new(bin)
                    .arg("--select")
                    .arg(&canon)
                    .spawn()
                    .is_ok()
                {
                    return Ok(());
                }
            }
            let parent = canon.parent().unwrap_or(&canon);
            open::that_detached(parent)?;
        } else {
            open::that_detached(&canon)?;
        }
        Ok(())
    }
}

pub fn open_in_default_editor(target: &Path) -> anyhow::Result<()> {
    let canon = std::fs::canonicalize(target)?;
    open::that_detached(&canon)?;
    Ok(())
}

impl CleverGitApp {
    pub(crate) fn trigger_os_quick_action(
        &mut self,
        repo: &Path,
        rel_subpath: Option<&str>,
        action: OsQuickAction,
    ) {
        let tr = self.config.i18n();
        let res = resolve_os_action_target(repo, rel_subpath).and_then(|target| match action {
            OsQuickAction::OpenInTerminal => open_in_terminal(&target),
            OsQuickAction::RevealInFileManager => reveal_in_file_manager(&target),
            OsQuickAction::OpenInDefaultEditor => open_in_default_editor(&target),
        });
        if let Err(err) = res {
            self.report_engine_error(tr.err_os_action_failed, err);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_os_action_target_confines_subpaths_and_rejects_traversal() {
        let tmp = tempfile::TempDir::new().expect("tempdir");
        let repo = tmp.path();
        std::fs::create_dir_all(repo.join("src")).expect("mkdir");
        std::fs::write(repo.join("src/main.rs"), "fn main() {}\n").expect("write");

        let root_resolved = resolve_os_action_target(repo, None).expect("repo root ok");
        assert!(root_resolved.is_dir());

        let file_resolved =
            resolve_os_action_target(repo, Some("src/main.rs")).expect("subpath ok");
        assert!(file_resolved.starts_with(&root_resolved));

        assert!(resolve_os_action_target(repo, Some("../../etc/passwd")).is_err());
        assert!(resolve_os_action_target(repo, Some("src/\0bad")).is_err());
        assert!(resolve_os_action_target(repo, Some("/etc/passwd")).is_err());
    }
}
