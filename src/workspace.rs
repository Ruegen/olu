use anyhow::{Context, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::process::Command;
use std::sync::atomic::{AtomicI64, Ordering};

const SLOTS: i64 = 10;
/// The bar always shows the first five desktops of a monitor, even when they are empty.
const ALWAYS_SHOWN: i64 = 5;

static HELD: AtomicI64 = AtomicI64::new(0);
static MONITOR: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
static RETURN_TO: AtomicI64 = AtomicI64::new(0);

pub fn remember_monitor(name: &str) {
    if !name.is_empty() {
        *MONITOR.lock().expect("olu monitor") = name.to_string();
    }
}

pub fn talk_monitor() -> String {
    let held = MONITOR.lock().expect("olu monitor").clone();
    if !held.is_empty() && monitor_present(&held) {
        return held;
    }
    let next = focused_monitor_name().unwrap_or_default();
    if !next.is_empty() {
        remember_monitor(&next);
    }
    next
}

fn monitor_present(name: &str) -> bool {
    let Ok(monitors) = hypr_json(&["monitors", "-j"]) else {
        return false;
    };
    monitors.as_array().into_iter().flatten().any(|monitor| {
        monitor["name"].as_str() == Some(name)
    })
}

pub fn remember_return(id: i64) {
    if id > 0 {
        RETURN_TO.store(id, Ordering::SeqCst);
    }
}

pub fn return_workspace() -> Option<i64> {
    let id = RETURN_TO.load(Ordering::SeqCst);
    if id > 0 { Some(id) } else { None }
}

pub fn focused_monitor_name() -> Option<String> {
    let monitors = hypr_json(&["monitors", "-j"]).ok()?;
    let focused = monitors
        .as_array()
        .and_then(|items| items.iter().find(|m| m["focused"].as_bool() == Some(true)))
        .or_else(|| monitors.as_array().and_then(|items| items.first()))?;
    focused["name"].as_str().map(str::to_string)
}

pub fn last_workspace() -> Result<i64> {
    let monitors = hypr_json(&["monitors", "-j"])?;
    let held = talk_monitor();
    let focused = monitors
        .as_array()
        .and_then(|items| {
            items.iter().find(|m| m["name"].as_str() == Some(held.as_str()))
        })
        .or_else(|| {
            monitors
                .as_array()
                .and_then(|items| items.iter().find(|m| m["focused"].as_bool() == Some(true)))
        })
        .or_else(|| monitors.as_array().and_then(|items| items.first()))
        .context("no monitor")?;
    let name = focused["name"].as_str().unwrap_or("");
    let block = monitor_block(name).unwrap_or(0);
    let highest = highest_other_slot(block, name, &monitors)?;
    if let Some(slot) = slot_after(highest) {
        return Ok(block * SLOTS + slot);
    }
    // Slot 10 is the last desktop. If it is empty, Olu can stay there.
    let last = block * SLOTS + SLOTS;
    if slot_is_empty(last)? {
        return Ok(last);
    }
    // The bar has ten slots. When the tenth already holds someone else's window,
    // Olu uses a workspace past every configured monitor block.
    overflow_workspace()
}

pub fn remember(id: i64) {
    if id > 0 {
        HELD.store(id, Ordering::SeqCst);
    }
}

pub fn held() -> Option<i64> {
    let id = HELD.load(Ordering::SeqCst);
    if id > 0 { Some(id) } else { None }
}

pub fn slot_of(id: i64) -> i64 {
    (id - 1).rem_euclid(SLOTS) + 1
}

pub fn workspace_for_slot(slot: i64) -> Result<i64> {
    let monitors = hypr_json(&["monitors", "-j"])?;
    let held = talk_monitor();
    let focused = monitors
        .as_array()
        .and_then(|items| items.iter().find(|m| m["name"].as_str() == Some(held.as_str())))
        .or_else(|| {
            monitors
                .as_array()
                .and_then(|items| items.iter().find(|m| m["focused"].as_bool() == Some(true)))
        })
        .or_else(|| monitors.as_array().and_then(|items| items.first()))
        .context("no monitor")?;
    let name = focused["name"].as_str().unwrap_or("");
    let block = monitor_block(name).unwrap_or(0);
    Ok(block * SLOTS + slot)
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

pub fn is_olu_title(title: &str) -> bool {
    title == "Olu" || title == "olu-omi" || title.contains("olu-asset")
}

fn overflow_workspace() -> Result<i64> {
    let mut id = 100;
    while monitor_block_owns(id) || !slot_is_empty(id)? {
        id += 1;
        if id > 400 {
            anyhow::bail!("no desktop left after the others");
        }
    }
    Ok(id)
}

fn monitor_block_owns(id: i64) -> bool {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join(".local/state")
        })
        .join("omarchy/monitors/workspaces");
    let Ok(text) = std::fs::read_to_string(state) else {
        return id <= SLOTS;
    };
    for line in text.lines() {
        let Some(block) = line.split('\t').next().and_then(|part| part.parse::<i64>().ok()) else {
            continue;
        };
        let base = block * SLOTS;
        if id > base && id <= base + SLOTS {
            return true;
        }
    }
    false
}

/// Switch to a slot on the talk monitor. The last slot follows Olu when it had to sit past slot 10.
pub fn focus_slot(slot: i64) -> Result<()> {
    if slot == 10 {
        if let Some(held) = held() {
            if !monitor_block_owns(held) {
                return focus(held);
            }
        }
    }
    focus(workspace_for_slot(slot)?)
}

fn slot_is_empty(id: i64) -> Result<bool> {
    let clients = hypr_json(&["clients", "-j"])?;
    let Some(items) = clients.as_array() else {
        return Ok(true);
    };
    Ok(!items.iter().any(|client| {
        client["workspace"]["id"].as_i64() == Some(id)
            && !client["title"].as_str().unwrap_or("").is_empty()
            && !is_olu_title(client["title"].as_str().unwrap_or(""))
    }))
}

fn slot_after(highest_other: i64) -> Option<i64> {
    let highest = highest_other.max(ALWAYS_SHOWN);
    if highest >= SLOTS {
        None
    } else {
        Some(highest + 1)
    }
}

fn highest_other_slot(block: i64, monitor: &str, monitors: &Value) -> Result<i64> {
    let base = block * SLOTS;
    let workspaces = hypr_json(&["workspaces", "-j"])?;
    let clients = hypr_json(&["clients", "-j"])?;
    let mut titles: HashMap<i64, Vec<String>> = HashMap::new();
    if let Some(items) = clients.as_array() {
        for client in items {
            let Some(id) = client["workspace"]["id"].as_i64() else {
                continue;
            };
            let title = client["title"].as_str().unwrap_or("").to_string();
            titles.entry(id).or_default().push(title);
        }
    }
    let mut active = Vec::new();
    if let Some(items) = monitors.as_array() {
        for item in items {
            if let Some(id) = item["activeWorkspace"]["id"].as_i64() {
                active.push(id);
            }
        }
    }
    let mut highest = ALWAYS_SHOWN;
    let Some(items) = workspaces.as_array() else {
        return Ok(highest);
    };
    for workspace in items {
        let Some(id) = workspace["id"].as_i64() else {
            continue;
        };
        if id <= base || id > base + SLOTS {
            continue;
        }
        if workspace["monitor"].as_str() != Some(monitor) && workspace["monitor"].as_str().is_some() {
            continue;
        }
        let here = titles.get(&id).map(Vec::as_slice).unwrap_or(&[]);
        // A window can map before its title is set. An untitled window is not
        // someone else's desktop.
        let named: Vec<&String> = here.iter().filter(|title| !title.is_empty()).collect();
        if !named.is_empty() && named.iter().all(|title| is_olu_title(title)) {
            continue;
        }
        if named.is_empty() && !here.is_empty() {
            continue;
        }
        if held().is_some_and(|held_id| held_id == id) {
            continue;
        }
        let slot = id - base;
        let empty = here.is_empty();
        if empty && !active.contains(&id) && slot > ALWAYS_SHOWN {
            continue;
        }
        if slot > highest {
            highest = slot;
        }
    }
    Ok(highest)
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
    fn olu_is_the_desktop_after_the_others() {
        assert_eq!(slot_after(2), Some(6));
        assert_eq!(slot_after(5), Some(6));
        assert_eq!(slot_after(7), Some(8));
        assert_eq!(slot_after(9), Some(10));
        assert_eq!(slot_after(10), None);
        assert_eq!(2 * SLOTS + 6, 26);
        assert_eq!(slot_of(26), 6);
        assert_eq!(slot_of(30), 10);
    }
}
