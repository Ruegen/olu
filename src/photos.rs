use anyhow::{Context, Result};
use std::path::PathBuf;

/// Test photos live in the project folder. These are free example photos, not the user's own.
pub fn folder() -> PathBuf {
    crate::paths::repo_root().join("photos")
}

pub fn last_five() -> Result<Vec<String>> {
    let dir = folder();
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .with_context(|| format!("photo folder {}", dir.display()))?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            matches!(
                path.extension().and_then(|ext| ext.to_str()).map(|ext| ext.to_ascii_lowercase()),
                Some(ext) if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp")
            )
        })
        .collect();
    files.sort_by_key(|path| {
        std::fs::metadata(path)
            .and_then(|meta| meta.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
    });
    let start = files.len().saturating_sub(5);
    Ok(files[start..]
        .iter()
        .map(|path| path.to_string_lossy().to_string())
        .collect())
}
