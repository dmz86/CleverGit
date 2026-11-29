use std::path::{Path, PathBuf};

use cg_git::RepositorySnapshot;

use crate::state::caches::stable_hash;

pub(crate) fn snapshot_cache_dir() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("clevergit")
        .join("snapshots")
}

pub(crate) fn snapshot_cache_path(repo: &Path) -> PathBuf {
    let key = stable_hash(&repo.to_string_lossy());
    snapshot_cache_dir().join(format!("{key:016x}.json"))
}

pub(crate) fn load_cached_snapshot_from_path(
    cache_path: &Path,
    expected_repo: &Path,
) -> Option<RepositorySnapshot> {
    let bytes = std::fs::read(cache_path).ok()?;
    let snap: RepositorySnapshot = serde_json::from_slice(&bytes).ok()?;
    if snap.root_path == expected_repo {
        Some(snap)
    } else {
        None
    }
}

pub(crate) fn load_cached_snapshot(repo: &Path) -> Option<RepositorySnapshot> {
    let path = snapshot_cache_path(repo);
    load_cached_snapshot_from_path(&path, repo)
}

pub(crate) fn save_cached_snapshot_to_path(
    cache_path: &Path,
    snap: &RepositorySnapshot,
) -> std::io::Result<()> {
    if let Some(parent) = cache_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec(snap).map_err(std::io::Error::other)?;
    let tmp = cache_path.with_extension(format!("tmp.{}", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, cache_path)?;
    Ok(())
}

/// Persist the last known `RepositorySnapshot` asynchronously so startup and tab switches
/// render immediately while live Git refresh runs in the background.
pub(crate) fn save_cached_snapshot_async(snap: RepositorySnapshot) {
    if cfg!(test) || snap.root_path.as_os_str().is_empty() {
        return;
    }
    let path = snapshot_cache_path(&snap.root_path);
    std::thread::spawn(move || {
        let _ = save_cached_snapshot_to_path(&path, &snap);
    });
}
