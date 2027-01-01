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
    let (x, y, w, h) = crate::float::video_content_rect(fullscreen);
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
        format!("--input-ipc-server={}", socket.display()),
        format!("--geometry={w}x{h}+{x}+{y}"),
    ];
    if muted {
        args.push("--mute=yes".into());
        args.push("--volume=0".into());
    }
    if source.contains("youtube.com") || source.contains("youtu.be") {
        args.push("--ytdl=yes".into());
        args.push(watch_url(source));
    } else {
        args.push(source.to_string());
    }
    let child = Command::new("mpv")
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("start video window")?;
    let pid = child.id();
    let address = crate::float::wait_for_pid(pid, TITLE)?;
    crate::float::dress(&address)?;
    let (sx, sy, sw, sh) = if fullscreen {
        crate::float::video_content_rect(true)
    } else {
        (x, y, w, h)
    };
    crate::float::place(&address, sx, sy, sw, sh)?;
    if !fullscreen {
        let _ = crate::float::show_shadow_plate(sx, sy, sw, sh);
        let _ = crate::float::place(&address, sx, sy, sw, sh);
        crate::float::raise(&address);
    }
    crate::float::raise_all();
    crate::float::raise(&address);
    crate::float::fade_address(&address, false);
    wait_for_socket(&socket)?;
    *PLAYER.lock().expect("video window") = Some(PlayerWin {
        child,
        address,
        socket,
    });
    let _ = command("play");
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
    let (x, y, w, h) = crate::float::video_content_rect(true);
    crate::float::place(&player.address, x, y, w, h)?;
    crate::float::raise(&player.address);
    Ok(())
}

pub fn stop() {
    let mut guard = PLAYER.lock().expect("video window");
    if let Some(mut player) = guard.take() {
        crate::float::fade_address(&player.address, true);
        let _ = ipc_to(&player.socket, &["quit"]);
        thread::sleep(Duration::from_millis(80));
        let _ = player.child.kill();
        let _ = player.child.wait();
        let _ = std::fs::remove_file(&player.socket);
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
    for _ in 0..50 {
        if socket.exists() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(40));
    }
    anyhow::bail!("The video window did not open a control socket.")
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
    let mut stream = UnixStream::connect(socket).context("video control")?;
    let body = serde_json::json!({ "command": command });
    writeln!(stream, "{body}")?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let _ = reader.read_line(&mut line);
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
