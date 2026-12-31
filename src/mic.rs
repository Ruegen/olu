use anyhow::{Context, Result};
use std::io::Read;
use std::process::{Child, Command, Stdio};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub name: String,
    pub label: String,
}

pub fn capture_sources() -> Result<Vec<Source>> {
    let out = Command::new("pactl")
        .args(["list", "sources"])
        .output()
        .context("pactl sources")?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut sources = Vec::new();
    let mut name = String::new();
    let mut label = String::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("Source #") {
            push_source(&mut sources, &mut name, &mut label);
        } else if let Some(value) = trimmed.strip_prefix("Name:") {
            name = value.trim().to_string();
        } else if let Some(value) = trimmed.strip_prefix("Description:") {
            label = value.trim().to_string();
        }
    }
    push_source(&mut sources, &mut name, &mut label);
    Ok(sources)
}

fn push_source(sources: &mut Vec<Source>, name: &mut String, label: &mut String) {
    if name.is_empty() || name.ends_with(".monitor") {
        name.clear();
        label.clear();
        return;
    }
    let shown = if label.is_empty() {
        name.clone()
    } else {
        label.clone()
    };
    sources.push(Source {
        name: std::mem::take(name),
        label: shown,
    });
    label.clear();
}

pub fn chosen_name() -> Option<String> {
    let text = std::fs::read_to_string(crate::paths::runtime_dir().join("mic-choice")).ok()?;
    let name = text.trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

pub fn choose(name: &str) -> Result<()> {
    std::fs::create_dir_all(crate::paths::runtime_dir())?;
    std::fs::write(crate::paths::runtime_dir().join("mic-choice"), name)?;
    Ok(())
}

pub fn preferred(sources: &[Source], previous: &[Source]) -> Option<String> {
    let fresh: Vec<_> = sources
        .iter()
        .filter(|s| !previous.iter().any(|p| p.name == s.name))
        .collect();
    // A mic that was just plugged in becomes the input, even if another was chosen earlier.
    if let Some(source) = fresh.iter().find(|s| is_external(&s.name)) {
        return Some(source.name.clone());
    }
    if let Some(chosen) = chosen_name() {
        if sources.iter().any(|source| source.name == chosen) {
            return Some(chosen);
        }
    }
    if let Ok(forced) = std::env::var("OLU_MIC_SOURCE") {
        if sources.iter().any(|s| s.name == forced) {
            return Some(forced);
        }
    }
    if let Some(source) = sources.iter().find(|s| is_external(&s.name)) {
        return Some(source.name.clone());
    }
    sources.first().map(|s| s.name.clone())
}

pub fn external_present(sources: &[Source]) -> bool {
    sources.iter().any(|source| is_external(&source.name))
}

fn is_external(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("usb")
        || lower.contains("headset")
        || lower.contains("mic")
        || lower.contains("olu_mic")
}

pub fn start(device: &str) -> Result<Child> {
    Command::new("parec")
        .args([
            "--device",
            device,
            "--rate",
            "16000",
            "--channels",
            "1",
            "--format",
            "s16le",
            "--raw",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("parec {device}"))
}

pub fn read_chunk(child: &mut Child, frames: usize) -> Result<Vec<f32>> {
    let stdout = child.stdout.as_mut().context("parec stdout")?;
    let mut bytes = vec![0u8; frames * 2];
    stdout.read_exact(&mut bytes)?;
    Ok(bytes
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
        .collect())
}
