//! Hyprland window events. The desktop waits for these instead of asking for the window list on a timer.

use anyhow::{Context, Result};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct OpenWindow {
    pub address: String,
    pub title: String,
}

struct Seen {
    by_title: HashMap<String, OpenWindow>,
    by_address: HashMap<String, String>,
    opened: HashMap<String, bool>,
}

static SEEN: OnceLock<(Mutex<Seen>, Condvar)> = OnceLock::new();

fn seen() -> &'static (Mutex<Seen>, Condvar) {
    SEEN.get_or_init(|| {
        (
            Mutex::new(Seen {
                by_title: HashMap::new(),
                by_address: HashMap::new(),
                opened: HashMap::new(),
            }),
            Condvar::new(),
        )
    })
}

pub fn start() -> Result<()> {
    let path = event_socket()?;
    let stream = UnixStream::connect(&path).with_context(|| format!("Hyprland event socket {path}"))?;
    let (lock, _) = seen();
    drop(lock.lock().expect("hypr events"));
    std::thread::Builder::new()
        .name("olu-hypr-events".into())
        .spawn(move || read_events_forever(stream))
        .context("start Hyprland event reader")?;
    Ok(())
}

fn read_events_forever(stream: UnixStream) {
    let mut stream = Some(stream);
    loop {
        if let Some(current) = stream.take() {
            read_events(current);
        }
        let Ok(path) = event_socket() else {
            std::thread::park_timeout(Duration::from_millis(200));
            continue;
        };
        match UnixStream::connect(&path) {
            Ok(next) => stream = Some(next),
            Err(_) => std::thread::park_timeout(Duration::from_millis(200)),
        }
    }
}

pub fn wait_for_title(title: &str, timeout: Duration) -> Result<OpenWindow> {
    let (lock, cv) = seen();
    let deadline = Instant::now() + timeout;
    let mut guard = lock.lock().expect("hypr events");
    loop {
        if let Some(window) = guard.by_title.get(title).cloned() {
            if guard.opened.get(&window.address).copied() == Some(true) {
                return Ok(window);
            }
        }
        let now = Instant::now();
        if now >= deadline {
            anyhow::bail!("The window {title} did not open.");
        }
        let (next, _) = cv
            .wait_timeout(guard, deadline.saturating_duration_since(now))
            .expect("hypr events");
        guard = next;
    }
}

pub fn forget(title: &str) {
    let (lock, _) = seen();
    lock.lock().expect("hypr events").by_title.remove(title);
}

fn read_events(stream: UnixStream) {
    let reader = BufReader::new(stream);
    for line in reader.lines() {
        let Ok(line) = line else {
            break;
        };
        if let Some(window) = parse_open(&line) {
            let (lock, cv) = seen();
            let mut guard = lock.lock().expect("hypr events");
            guard.opened.insert(window.address.clone(), true);
            let title = guard
                .by_address
                .get(&window.address)
                .cloned()
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| window.title.clone());
            if crate::paths::runtime_dir().join("quit").exists()
                && (title == "Olu" || window.title == "Olu")
            {
                let _ = Command::new("hyprctl")
                    .args(["dispatch", "hl.dsp.window.close({ window = \"title:Olu\" })"])
                    .status();
            }
            if !title.is_empty() {
                guard.by_address.insert(window.address.clone(), title.clone());
                guard.by_title.insert(
                    title.clone(),
                    OpenWindow {
                        address: window.address.clone(),
                        title,
                    },
                );
            } else {
                guard.by_address.entry(window.address.clone()).or_default();
            }
            cv.notify_all();
        } else if let Some((address, title)) = parse_title(&line) {
            let (lock, cv) = seen();
            let mut guard = lock.lock().expect("hypr events");
            guard.by_title.retain(|_, window| window.address != address);
            guard.by_address.insert(address.clone(), title.clone());
            guard.by_title.insert(
                title.clone(),
                OpenWindow {
                    address: address.clone(),
                    title,
                },
            );
            cv.notify_all();
        } else if let Some(address) = parse_close(&line) {
            let (lock, cv) = seen();
            let mut guard = lock.lock().expect("hypr events");
            guard.by_title.retain(|_, window| window.address != address);
            guard.by_address.remove(&address);
            guard.opened.remove(&address);
            cv.notify_all();
            // A fade wait is blocked on the asset folder. A closed window has to
            // wake that wait, or close sits until the next file write.
            let closed = crate::paths::runtime_dir().join("assets").join("window-closed");
            let _ = std::fs::create_dir_all(closed.parent().unwrap_or(closed.as_path()));
            let _ = std::fs::write(closed, address.as_bytes());
        }
        if line.starts_with("openwindow>>") || line.starts_with("windowtitlev2>>") {
            crate::float::on_window_open();
            if let Some(address) = event_address(&line) {
                let title = title_for(&address);
                if crate::workspace::is_olu_title(&title) || olu_child_window(&address) {
                    let title = if title.is_empty() { "olu-asset".into() } else { title };
                    crate::float::keep_on_last_workspace(&address, &title);
                }
            }
        }
        if line.starts_with("createworkspacev2>>")
            || line.starts_with("destroyworkspacev2>>")
            || line.starts_with("workspacev2>>")
        {
            crate::float::settle_last_workspace();
        }
        if let Some((address, workspace, title)) = parse_open_place(&line) {
            let last = crate::float::talk_workspace();
            if last > 0 && workspace == last && !crate::workspace::is_olu_title(&title) {
                crate::float::settle_last_workspace();
            }
            let _ = address;
        }
        if let Some(address) = parse_pin(&line) {
            let title = title_for(&address);
            if crate::workspace::is_olu_title(&title) {
                crate::float::keep_on_last_workspace(&address, &title);
            }
        }
        if let Some((address, workspace)) = parse_move(&line) {
            let title = title_for(&address);
            let last = crate::float::talk_workspace();
            if crate::workspace::is_olu_title(&title) {
                if last > 0 && workspace != last {
                    crate::float::keep_on_last_workspace(&address, &title);
                }
            } else if last > 0 && workspace == last {
                crate::float::settle_last_workspace();
            }
        }
    }
}

fn olu_child_window(address: &str) -> bool {
    let Ok(out) = Command::new("hyprctl").args(["clients", "-j"]).output() else {
        return false;
    };
    let Ok(clients) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return false;
    };
    let Some(items) = clients.as_array() else {
        return false;
    };
    let Some(pid) = items.iter().find_map(|client| {
        let client_address = client["address"].as_str().unwrap_or("");
        if normalize(client_address) == address {
            client["pid"].as_i64()
        } else {
            None
        }
    }) else {
        return false;
    };
    let desktop = std::fs::read_to_string(crate::paths::runtime_dir().join("desktop-pid")).unwrap_or_default();
    let Ok(desktop) = desktop.trim().parse::<i64>() else {
        return false;
    };
    let mut current = pid;
    for _ in 0..6 {
        if current == desktop {
            return true;
        }
        let Ok(status) = std::fs::read_to_string(format!("/proc/{current}/status")) else {
            return false;
        };
        let Some(parent) = status.lines().find_map(|line| line.strip_prefix("PPid:")) else {
            return false;
        };
        let Ok(parent) = parent.trim().parse::<i64>() else {
            return false;
        };
        if parent <= 1 {
            return false;
        }
        current = parent;
    }
    false
}

fn event_address(line: &str) -> Option<String> {
    let rest = line
        .strip_prefix("openwindow>>")
        .or_else(|| line.strip_prefix("windowtitlev2>>"))?;
    let address = normalize(rest.split(',').next()?);
    if address.is_empty() {
        None
    } else {
        Some(address)
    }
}

fn parse_open(line: &str) -> Option<OpenWindow> {
    let rest = line.strip_prefix("openwindow>>")?;
    let mut parts = rest.splitn(4, ',');
    let address = normalize(parts.next()?);
    let _workspace = parts.next()?;
    let _class = parts.next()?;
    let title = parts.next().unwrap_or("").to_string();
    if address.is_empty() {
        return None;
    }
    Some(OpenWindow {
        address,
        title,
    })
}

fn title_for(address: &str) -> String {
    let (lock, _) = seen();
    lock.lock()
        .expect("hypr events")
        .by_address
        .get(address)
        .cloned()
        .unwrap_or_default()
}

fn parse_open_place(line: &str) -> Option<(String, i64, String)> {
    let rest = line.strip_prefix("openwindow>>")?;
    let mut parts = rest.splitn(4, ',');
    let address = normalize(parts.next()?);
    let workspace = parts.next()?.trim().parse().ok()?;
    let _class = parts.next()?;
    let title = parts.next()?.to_string();
    if address.is_empty() {
        None
    } else {
        Some((address, workspace, title))
    }
}

fn parse_pin(line: &str) -> Option<String> {
    let rest = line.strip_prefix("pin>>")?;
    let (address, state) = rest.split_once(',')?;
    if state.trim() != "1" {
        return None;
    }
    let address = normalize(address);
    if address.is_empty() {
        None
    } else {
        Some(address)
    }
}

fn parse_move(line: &str) -> Option<(String, i64)> {
    let rest = line.strip_prefix("movewindowv2>>")?;
    let mut parts = rest.splitn(3, ',');
    let address = normalize(parts.next()?);
    let workspace = parts.next()?.trim().parse().ok()?;
    if address.is_empty() {
        None
    } else {
        Some((address, workspace))
    }
}

fn parse_title(line: &str) -> Option<(String, String)> {
    let rest = line.strip_prefix("windowtitlev2>>")?;
    let (address, title) = rest.split_once(',')?;
    let address = normalize(address);
    let title = title.trim().to_string();
    if address.is_empty() || title.is_empty() {
        None
    } else {
        Some((address, title))
    }
}

fn parse_close(line: &str) -> Option<String> {
    let rest = line.strip_prefix("closewindow>>")?;
    let address = normalize(rest.trim());
    if address.is_empty() {
        None
    } else {
        Some(address)
    }
}

fn normalize(address: &str) -> String {
    let trimmed = address.trim();
    if trimmed.starts_with("0x") {
        trimmed.to_string()
    } else if trimmed.is_empty() {
        String::new()
    } else {
        format!("0x{trimmed}")
    }
}

fn event_socket() -> Result<String> {
    let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| {
        let uid = Command::new("id").arg("-u").output().ok();
        let uid = uid
            .and_then(|out| String::from_utf8(out.stdout).ok())
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| "0".into());
        format!("/run/user/{uid}")
    });
    let signature = std::env::var("HYPRLAND_INSTANCE_SIGNATURE")
        .context("Hyprland is not running, so window events are unavailable")?;
    Ok(format!("{runtime}/hypr/{signature}/.socket2.sock"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_event_keeps_the_window_title() {
        let window = parse_open("openwindow>>55aa,26,olu-asset,olu-asset-0").unwrap();
        assert_eq!(window.address, "0x55aa");
        assert_eq!(window.title, "olu-asset-0");
        assert_eq!(parse_close("closewindow>>55aa").as_deref(), Some("0x55aa"));
        let renamed = parse_title("windowtitlev2>>55aa,olu-asset-0").unwrap();
        assert_eq!(renamed, ("0x55aa".into(), "olu-asset-0".into()));
        assert_eq!(
            parse_move("movewindowv2>>55aa,22,22"),
            Some(("0x55aa".into(), 22))
        );
        assert_eq!(parse_pin("pin>>55aa,1").as_deref(), Some("0x55aa"));
        assert_eq!(parse_pin("pin>>55aa,0"), None);
    }
}
