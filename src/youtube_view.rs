//! YouTube and local video play in a real mpv window on the Olu desktop.
//! The window shows the picture only. Frames are not copied from a hidden browser.

use anyhow::{Context, Result};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

const TITLE: &str = "olu-asset-video";

struct PlayerWin {
    child: Child,
    address: String,
    _shadow: String,
    socket: std::path::PathBuf,
}

static PLAYER: Mutex<Option<PlayerWin>> = Mutex::new(None);

pub fn frame_path() -> String {
    String::new()
}

pub fn frame_seq() -> u64 {
    0
}

pub fn show(source: &str, muted: bool, fullscreen: bool) -> Result<()> {
    if !crate::paths::runtime_dir().join("desktop-live").exists() {
        return Ok(());
    }
    stop();
    crate::float::clear();
    let socket = crate::paths::runtime_dir().join("mpv.sock");
    let _ = std::fs::remove_file(&socket);
    let watch = if source.contains("youtube.com") || source.contains("youtu.be") {
        watch_url(source)
    } else {
        source.to_string()
    };
    let picture = probe_picture(&watch).unwrap_or((0, 0));
    let (x, y, w, h) = crate::float::video_picture_rect(fullscreen, picture.0, picture.1);
    let mut args = vec![
        "--wayland-app-id=olu-asset".into(),
        format!("--title={TITLE}"),
        "--no-border".into(),
        "--osc=no".into(),
        "--osd-level=0".into(),
        "--osd-bar=no".into(),
        "--no-input-default-bindings".into(),
        "--keep-open=yes".into(),
        "--force-window=yes".into(),
        "--really-quiet".into(),
        "--keepaspect=yes".into(),
        "--hwdec=auto".into(),
        format!("--input-ipc-server={}", socket.display()),
        format!("--geometry={w}x{h}+{x}+{y}"),
    ];
    if muted {
        args.push("--mute=yes".into());
        args.push("--volume=0".into());
    }
    if source.contains("youtube.com") || source.contains("youtu.be") {
        args.push("--ytdl=yes".into());
        args.push(watch);
    } else {
        args.push(watch);
    }
    crate::hypr::forget(TITLE);
    let child = Command::new("mpv")
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("start video window")?;
    let mut child = child;
    let pid = child.id();
    let address = match crate::float::wait_for_pid(pid, TITLE) {
        Ok(address) => address,
        Err(err) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
    };
    if let Err(err) = crate::float::dress(&address) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(err);
    }
    let (sx, sy, sw, sh) = crate::float::video_picture_rect(fullscreen, picture.0, picture.1);
    if let Err(err) = crate::float::place(&address, sx, sy, sw, sh) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(err);
    }
    let mut shadow = String::new();
    if !fullscreen {
        shadow = crate::float::show_shadow_plate(sx, sy, sw, sh).unwrap_or_default();
        let _ = crate::float::place(&address, sx, sy, sw, sh);
        crate::float::raise(&address);
    }
    crate::float::raise_all();
    crate::float::raise(&address);
    crate::float::fade_address(&address, false);
    if let Err(err) = wait_for_socket(&socket) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(err);
    }
    *PLAYER.lock().expect("video window") = Some(PlayerWin {
        child,
        address: address.clone(),
        _shadow: shadow.clone(),
        socket: socket.clone(),
    });
    let _ = command("play");
    if !fullscreen {
        let _ = fit_open_picture(&address, &shadow, &socket);
        crate::float::keep_olu_focused();
    }
    Ok(())
}

pub fn command(name: &str) -> Result<()> {
    match name {
        "play" => ipc(&["set_property", "pause", "no"]),
        "pause" => ipc(&["set_property", "pause", "yes"]),
        "skip" => ipc(&["seek", "10"]),
        "stop" => {
            let _ = ipc(&["quit"]);
            stop();
            Ok(())
        }
        "fullscreen" => fullscreen(),
        _ => Ok(()),
    }
}

pub fn fullscreen() -> Result<()> {
    let guard = PLAYER.lock().expect("video window");
    let Some(player) = guard.as_ref() else {
        anyhow::bail!("nothing is playing");
    };
    let (x, y, w, h) = crate::float::video_picture_rect(true, 0, 0);
    crate::float::place(&player.address, x, y, w, h)?;
    crate::float::raise(&player.address);
    Ok(())
}

pub fn stop() {
    let mut guard = PLAYER.lock().expect("video window");
    if let Some(mut player) = guard.take() {
        crate::float::fade_address(&player.address, true);
        let _ = ipc_to(&player.socket, &["quit"]);
        let _ = player.child.wait();
        let _ = std::fs::remove_file(&player.socket);
        if !player._shadow.is_empty() {
            crate::float::close_address(&player._shadow);
        }
    }
}

fn watch_url(source: &str) -> String {
    if let Some(id) = crate::video::video_id_in(source) {
        format!("https://www.youtube.com/watch?v={id}")
    } else {
        source.to_string()
    }
}

fn wait_for_socket(socket: &std::path::Path) -> Result<()> {
    let dir = socket.parent().unwrap_or(socket);
    let deadline = std::time::Instant::now() + Duration::from_secs(4);
    while !socket.exists() {
        if std::time::Instant::now() >= deadline {
            anyhow::bail!("The video window did not open a control socket.");
        }
        let status = Command::new("inotifywait")
            .args([
                "-q",
                "-t",
                "4",
                "-e",
                "create,close_write,moved_to",
                dir.to_str().unwrap_or(""),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if status.is_err() {
            anyhow::bail!("The video window did not open a control socket.");
        }
    }
    Ok(())
}

fn ipc(command: &[&str]) -> Result<()> {
    let socket = {
        let guard = PLAYER.lock().expect("video window");
        guard
            .as_ref()
            .map(|player| player.socket.clone())
            .ok_or_else(|| anyhow::anyhow!("nothing is playing"))?
    };
    ipc_to(&socket, command)
}

fn ipc_to(socket: &std::path::Path, command: &[&str]) -> Result<()> {
    let _ = ipc_reply(socket, command)?;
    Ok(())
}

fn ipc_reply(socket: &std::path::Path, command: &[&str]) -> Result<serde_json::Value> {
    let mut stream = UnixStream::connect(socket).context("video control")?;
    let body = serde_json::json!({ "command": command });
    writeln!(stream, "{body}")?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let parsed: serde_json::Value = serde_json::from_str(line.trim()).unwrap_or(serde_json::Value::Null);
    Ok(parsed)
}

fn probe_picture(source: &str) -> Option<(i32, i32)> {
    let output = Command::new("timeout")
        .args([
            "8",
            "ffprobe",
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=p=0:s=x",
            source,
        ])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut parts = text.trim().split('x');
    let width = parts.next()?.parse().ok()?;
    let height = parts.next()?.parse().ok()?;
    if width > 0 && height > 0 {
        Some((width, height))
    } else {
        None
    }
}

fn picture_from_player(socket: &std::path::Path) -> Option<(i32, i32)> {
    let mut stream = UnixStream::connect(socket).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(4)));
    for (id, name) in [(1, "dwidth"), (2, "dheight"), (3, "width"), (4, "height")] {
        let body = serde_json::json!({ "command": ["observe_property", id, name] });
        writeln!(stream, "{body}").ok()?;
    }
    let mut reader = BufReader::new(stream);
    let mut width = None;
    let mut height = None;
    let deadline = std::time::Instant::now() + Duration::from_secs(4);
    while std::time::Instant::now() < deadline {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            break;
        }
        let parsed: serde_json::Value = serde_json::from_str(line.trim()).unwrap_or(serde_json::Value::Null);
        let name = parsed["name"].as_str().unwrap_or("");
        let value = parsed.get("data").and_then(|value| {
            value
                .as_i64()
                .or_else(|| value.as_f64().map(|number| number.round() as i64))
        });
        if matches!(name, "dwidth" | "width") {
            if let Some(value) = value {
                if value > 0 {
                    width = Some(value as i32);
                }
            }
        }
        if matches!(name, "dheight" | "height") {
            if let Some(value) = value {
                if value > 0 {
                    height = Some(value as i32);
                }
            }
        }
        if let (Some(width), Some(height)) = (width, height) {
            return Some((width, height));
        }
    }
    None
}

fn ipc_number(socket: &std::path::Path, name: &str) -> Option<i32> {
    let reply = ipc_reply(socket, &["get_property", name]).ok()?;
    reply.get("data").and_then(|value| {
        value
            .as_i64()
            .or_else(|| value.as_f64().map(|number| number.round() as i64))
            .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
    }).map(|number| number as i32)
}

fn fit_open_picture(address: &str, shadow: &str, socket: &std::path::Path) -> Result<()> {
    let Some((picture_w, picture_h)) = picture_from_player(socket) else {
        return Ok(());
    };
    let (x, y, w, h) = crate::float::video_picture_rect(false, picture_w, picture_h);
    if !shadow.is_empty() {
        let (px, py, pw, ph) = crate::float::shadow_around(x, y, w, h);
        let _ = crate::float::place(shadow, px, py, pw, ph);
    }
    crate::float::place(address, x, y, w, h)?;
    crate::float::raise(address);
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn youtube_opens_the_watch_picture_not_the_page() {
        let url = super::watch_url(
            "https://www.youtube.com/embed/M7lc1UVf-VE?autoplay=1&mute=1",
        );
        assert_eq!(url, "https://www.youtube.com/watch?v=M7lc1UVf-VE");
        assert!(!url.contains("/embed/"));
    }
}
