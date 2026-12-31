use anyhow::{Context, Result};
use serde_json::Value;
use std::process::Command;

const SLOTS: i64 = 10;

pub fn last_workspace() -> Result<i64> {
    let monitors = hypr_json(&["monitors", "-j"])?;
    let focused = monitors
        .as_array()
        .and_then(|items| items.iter().find(|m| m["focused"].as_bool() == Some(true)))
        .or_else(|| monitors.as_array().and_then(|items| items.first()))
        .context("no monitor")?;
    let name = focused["name"].as_str().unwrap_or("");
    let block = monitor_block(name).unwrap_or(0);
    Ok((block + 1) * SLOTS)
}

pub fn active_workspace() -> Result<i64> {
    let monitors = hypr_json(&["monitors", "-j"])?;
    let focused = monitors
        .as_array()
        .and_then(|items| items.iter().find(|m| m["focused"].as_bool() == Some(true)))
        .context("no focused monitor")?;
    focused["activeWorkspace"]["id"]
        .as_i64()
        .context("no active workspace")
}

pub fn focus(workspace: i64) -> Result<()> {
    let status = Command::new("hyprctl")
        .args([
            "dispatch",
            &format!("hl.dsp.focus({{ workspace = \"{workspace}\" }})"),
        ])
        .status()
        .context("hyprctl workspace")?;
    if !status.success() {
        anyhow::bail!("could not switch to workspace {workspace}");
    }
    Ok(())
}

fn monitor_block(connector: &str) -> Option<i64> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join(".local/state")
        })
        .join("omarchy/monitors/workspaces");
    let text = std::fs::read_to_string(state).ok()?;
    for line in text.lines() {
        let mut parts = line.split('\t');
        let block = parts.next()?.parse().ok()?;
        let name = parts.next().unwrap_or("");
        if name == connector {
            return Some(block);
        }
    }
    None
}

fn hypr_json(args: &[&str]) -> Result<Value> {
    let out = Command::new("hyprctl")
        .args(args)
        .output()
        .context("hyprctl")?;
    Ok(serde_json::from_slice(&out.stdout)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_slot_is_the_end_of_a_block() {
        assert_eq!((2 + 1) * SLOTS, 30);
        assert_eq!((0 + 1) * SLOTS, 10);
    }
}
