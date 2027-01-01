use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// Recent pictures from the user's pictures folder, not from the project.
pub fn last_five() -> Result<Vec<String>> {
    let dir = pictures_dir();
    let mut files = Vec::new();
    collect_images(&dir, &mut files)?;
    files.sort_by_key(|path| {
        std::fs::metadata(path)
            .and_then(|meta| meta.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
    });
    if files.is_empty() {
        anyhow::bail!("No photos in {}.", dir.display());
    }
    let start = files.len().saturating_sub(5);
    Ok(files[start..]
        .iter()
        .map(|path| path.to_string_lossy().to_string())
        .collect())
}

fn pictures_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("XDG_PICTURES_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    let home = std::env::var_os("HOME").unwrap_or_default();
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(&home).join(".config"));
    if let Ok(text) = std::fs::read_to_string(config.join("user-dirs.dirs")) {
        for line in text.lines() {
            let Some(value) = line.strip_prefix("XDG_PICTURES_DIR=") else {
                continue;
            };
            let value = value.trim().trim_matches('"');
            let expanded = value.replace("$HOME", &home.to_string_lossy());
            if !expanded.is_empty() {
                return PathBuf::from(expanded);
            }
        }
    }
    PathBuf::from(home).join("Pictures")
}

fn collect_images(dir: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    let entries = std::fs::read_dir(dir).with_context(|| format!("pictures folder {}", dir.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_images(&path, files)?;
            continue;
        }
        let image = matches!(
            path.extension().and_then(|ext| ext.to_str()).map(|ext| ext.to_ascii_lowercase()),
            Some(ext) if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp")
        );
        if image {
            files.push(path);
        }
    }
    Ok(())
}
