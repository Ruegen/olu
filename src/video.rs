use anyhow::{Context, Result};
use std::process::{Command, Stdio};

const SAMPLE: &str = "https://interactive-examples.mdn.mozilla.net/media/cc0-videos/flower.mp4";

/// Download a short public video into the runtime folder. No player window is opened.
pub fn pull() -> Result<String> {
    let dir = crate::paths::runtime_dir().join("video");
    std::fs::create_dir_all(&dir).context("video folder")?;
    let path = dir.join("clip.mp4");
    let status = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "30",
            "-o",
            path.to_str().context("video path")?,
            SAMPLE,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("download video")?;
    if !status.success() || !path.exists() || path.metadata().map(|m| m.len()).unwrap_or(0) < 1000 {
        anyhow::bail!("The video could not be pulled.");
    }
    Ok(path.to_string_lossy().to_string())
}
