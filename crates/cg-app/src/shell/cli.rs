use std::ffi::OsString;
use std::path::{Path, PathBuf};

use cg_core::WorkspaceConfig;

pub(crate) enum CliDirectExit {
    Help,
    Version,
}

pub(crate) fn check_direct_cli_flag(args: &[OsString]) -> Option<CliDirectExit> {
    for arg in args {
        let s = arg.to_string_lossy();
        if s == "--help" || s == "-h" {
            return Some(CliDirectExit::Help);
        }
        if s == "--version" || s == "-V" {
            return Some(CliDirectExit::Version);
        }
    }
    None
}

pub(crate) fn handle_direct_cli_exit(exit: CliDirectExit, app_title: &str) {
    match exit {
        CliDirectExit::Help => {
            println!(
                "{app_title}\nUsage: clevergit [OPTIONS] [REPO_PATH]\n  -h, --help        Print help\n  -V, --version     Print version\n  --smoke-test      Launch GUI smoke test"
            );
        }
        CliDirectExit::Version => {
            println!("{app_title}");
        }
    }
}

pub(crate) fn parse_cli_repo_arg(args: impl IntoIterator<Item = OsString>) -> Option<PathBuf> {
    for arg in args {
        let lossy = arg.to_string_lossy();
        if lossy.is_empty()
            || lossy.starts_with("-psn_")
            || matches!(lossy.as_ref(), "--smoke-test" | "--help" | "-h" | "--version" | "-V")
        {
            continue;
        }
        return Some(PathBuf::from(arg));
    }
    None
}

pub(crate) fn resolve_cli_repo_toplevel(raw_arg: &Path) -> Result<PathBuf, String> {
    let abs = if raw_arg.is_relative() {
        std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(raw_arg)
    } else {
        raw_arg.to_path_buf()
    };
    if !abs.is_dir() {
        return Err(format!("Not a directory: {}", abs.display()));
    }
    let canon = std::fs::canonicalize(&abs).map_err(|e| e.to_string())?;
    let mut engine = cg_git::GitEngine::new();
    let inside = engine
        .run_git(
            &canon,
            &["-c", "core.quotePath=false", "rev-parse", "--is-inside-work-tree"],
        )
        .map_err(|e| e.to_string())?;
    if inside.trim() != "true" {
        return Err(format!("Not inside a git work tree: {}", canon.display()));
    }
    let top = engine
        .run_git(
            &canon,
            &["-c", "core.quotePath=false", "rev-parse", "--show-toplevel"],
        )
        .map_err(|e| e.to_string())?;
    let root = std::fs::canonicalize(PathBuf::from(top.trim())).map_err(|e| e.to_string())?;
    if !root.is_dir() {
        return Err(format!("Resolved toplevel is not a directory: {}", root.display()));
    }
    Ok(root)
}

pub(crate) fn apply_cli_repo_arg(
    raw_args: Vec<OsString>,
    startup_cfg: &mut WorkspaceConfig,
) -> Option<PathBuf> {
    let arg_path = parse_cli_repo_arg(raw_args)?;
    match resolve_cli_repo_toplevel(&arg_path) {
        Ok(root) => {
            startup_cfg.select_or_insert_repository_in_memory(&root);
            let _ = startup_cfg.save();
            None
        }
        Err(_) => Some(arg_path),
    }
}

#[cfg(test)]
mod cli_tests {
    use super::*;

    #[test]
    fn parse_cli_repo_arg_skips_psn_and_flags() {
        let parsed = parse_cli_repo_arg([
            OsString::from("-psn_0_12345"),
            OsString::from("--smoke-test"),
            OsString::from("/tmp/my_repo"),
        ]);
        assert_eq!(parsed, Some(PathBuf::from("/tmp/my_repo")));
        assert_eq!(
            parse_cli_repo_arg([OsString::from("-psn_0_999"), OsString::from("--smoke-test")]),
            None
        );
    }

    #[test]
    fn resolve_cli_repo_toplevel_finds_root_from_subdir_and_rejects_regular_file() {
        let tmp = tempfile::TempDir::new().expect("tempdir");
        let repo = tmp.path().join("repo");
        let sub = repo.join("crates/sub");
        std::fs::create_dir_all(&sub).expect("mkdir");
        let mut engine = cg_git::GitEngine::new();
        engine.run_git(&repo, &["init", "-b", "main"]).expect("init");
        let canon_repo = std::fs::canonicalize(&repo).expect("canon");
        assert_eq!(resolve_cli_repo_toplevel(&sub).expect("sub resolves"), canon_repo);

        let file = tmp.path().join("not_a_dir.txt");
        std::fs::write(&file, "hi").expect("write");
        assert!(resolve_cli_repo_toplevel(&file).is_err());
        assert!(resolve_cli_repo_toplevel(&tmp.path().join("missing")).is_err());
    }
}
