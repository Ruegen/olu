//! Hidden Chromium shows the official YouTube embed. The desktop sees only the picture.
//! The browser window stays closed. The video file is not downloaded.

use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

const PORT: u16 = 9333;

struct Hidden {
    child: Child,
    stream: TcpStream,
    next_id: u64,
}

static HIDDEN: Mutex<Option<Hidden>> = Mutex::new(None);
static RUNNING: AtomicBool = AtomicBool::new(false);
static FRAME: AtomicU64 = AtomicU64::new(0);

pub fn frame_path() -> String {
    crate::paths::runtime_dir()
        .join("youtube-frame.jpg")
        .to_string_lossy()
        .to_string()
}

pub fn frame_seq() -> u64 {
    FRAME.load(Ordering::SeqCst)
}

/// Open the official embed in a hidden browser and start painting frames.
pub fn show(embed: &str) -> Result<()> {
    stop();
    let dir = crate::paths::runtime_dir().join("youtube-chrome");
    std::fs::create_dir_all(&dir).context("youtube browser profile")?;
    let child = Command::new("chromium")
        .args([
            "--headless=new",
            "--disable-gpu",
            "--no-first-run",
            "--no-default-browser-check",
            "--mute-audio",
            "--autoplay-policy=no-user-gesture-required",
            "--window-size=1280,720",
            &format!("--user-data-dir={}", dir.display()),
            &format!("--remote-debugging-port={PORT}"),
            "about:blank",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("start hidden youtube browser")?;
    let socket = match wait_for_debugger() {
        Ok(socket) => socket,
        Err(err) => {
            let mut child = child;
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
    };
    let stream = connect_ws(&socket)?;
    let mut hidden = Hidden {
        child,
        stream,
        next_id: 0,
    };
    call(&mut hidden, "Network.enable", json!({}))?;
    call(
        &mut hidden,
        "Network.setExtraHTTPHeaders",
        json!({"headers": {"Referer": "https://olu.local/"}}),
    )?;
    call(&mut hidden, "Page.enable", json!({}))?;
    call(&mut hidden, "Runtime.enable", json!({}))?;
    call(&mut hidden, "Page.navigate", json!({"url": embed}))?;
    *HIDDEN.lock().expect("youtube view") = Some(hidden);
    RUNNING.store(true, Ordering::SeqCst);
    // Give the official player time to start, then hide its chrome.
    thread::sleep(Duration::from_millis(2500));
    let _ = command("hide");
    let _ = command("play");
    thread::spawn(capture_loop);
    Ok(())
}

pub fn command(name: &str) -> Result<()> {
    let script = match name {
        "hide" => HIDE_SCRIPT,
        "play" => {
            "(() => { const v = document.querySelector('video'); if (v) { v.play(); } return !!v; })()"
        }
        "pause" => {
            "(() => { const v = document.querySelector('video'); if (v) { v.pause(); } return !!v; })()"
        }
        "stop" => {
            "(() => { const v = document.querySelector('video'); if (v) { v.pause(); v.currentTime = 0; } return !!v; })()"
        }
        "skip" => {
            "(() => { const v = document.querySelector('video'); if (v) { v.currentTime = Math.min((v.duration||0), v.currentTime + 10); } return !!v; })()"
        }
        _ => return Ok(()),
    };
    let mut guard = HIDDEN.lock().expect("youtube view");
    let Some(hidden) = guard.as_mut() else {
        return Ok(());
    };
    call(
        hidden,
        "Runtime.evaluate",
        json!({"expression": script, "returnByValue": true}),
    )?;
    Ok(())
}

pub fn stop() {
    RUNNING.store(false, Ordering::SeqCst);
    let mut guard = HIDDEN.lock().expect("youtube view");
    if let Some(mut hidden) = guard.take() {
        let _ = hidden.child.kill();
        let _ = hidden.child.wait();
    }
    let _ = std::fs::remove_file(frame_path());
}

fn capture_loop() {
    while RUNNING.load(Ordering::SeqCst) {
        let shot = {
            let mut guard = HIDDEN.lock().expect("youtube view");
            match guard.as_mut() {
                Some(hidden) => call(
                    hidden,
                    "Page.captureScreenshot",
                    json!({"format": "jpeg", "quality": 70}),
                )
                .ok(),
                None => None,
            }
        };
        if let Some(value) = shot {
            if let Some(data) = value["data"].as_str() {
                if let Ok(bytes) = decode64(data) {
                    let path = frame_path();
                    let tmp = format!("{path}.tmp");
                    if std::fs::write(&tmp, bytes).is_ok() {
                        let _ = std::fs::rename(&tmp, &path);
                        FRAME.fetch_add(1, Ordering::SeqCst);
                    }
                }
            }
        }
        let _ = command("hide");
        thread::sleep(Duration::from_millis(80));
    }
}

const HIDE_SCRIPT: &str = r#"(() => {
  const video = document.querySelector("video");
  if (!video) return false;
  video.muted = true;
  video.setAttribute("playsinline", "true");
  video.style.cssText = "position:fixed;inset:0;width:100vw;height:100vh;object-fit:cover;background:#000;z-index:2147483647;";
  for (const node of Array.from(document.body.querySelectorAll("*"))) {
    if (node === video || node.contains(video)) continue;
    node.style.setProperty("display", "none", "important");
    node.style.setProperty("visibility", "hidden", "important");
  }
  return true;
})()"#;

fn wait_for_debugger() -> Result<String> {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(8) {
        if let Ok(list) = http_get("/json/list") {
            if let Ok(parsed) = serde_json::from_str::<Value>(&list) {
                if let Some(page) = parsed.as_array().and_then(|items| {
                    items.iter().find(|item| item["type"].as_str() == Some("page"))
                }) {
                    if let Some(url) = page["webSocketDebuggerUrl"].as_str() {
                        return Ok(url.to_string());
                    }
                }
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
    anyhow::bail!("The hidden YouTube browser did not start.");
}

fn http_get(path: &str) -> Result<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", PORT)).context("youtube debugger")?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
    )?;
    let mut raw = Vec::new();
    let mut buf = [0u8; 2048];
    loop {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
        if let Some(body) = http_body(&raw) {
            return Ok(body);
        }
    }
    http_body(&raw).ok_or_else(|| anyhow::anyhow!("The hidden YouTube browser gave no debugger list."))
}

fn http_body(raw: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(raw);
    let (head, body) = text.split_once("\r\n\r\n")?;
    let length = head.lines().find_map(|line| {
        line.to_ascii_lowercase()
            .strip_prefix("content-length:")
            .and_then(|value| value.trim().parse::<usize>().ok())
    })?;
    if body.len() < length {
        return None;
    }
    Some(body[..length].to_string())
}

fn connect_ws(url: &str) -> Result<TcpStream> {
    let path = url.split("://").nth(1).and_then(|rest| rest.find('/').map(|at| &rest[at..])).unwrap_or("/");
    let mut stream = TcpStream::connect(("127.0.0.1", PORT)).context("youtube websocket")?;
    stream.set_read_timeout(Some(Duration::from_secs(8)))?;
    let key = "dGhlIHNhbXBsZSBub25jZQ==";
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
    )?;
    let mut buf = [0u8; 1024];
    let n = stream.read(&mut buf)?;
    let text = String::from_utf8_lossy(&buf[..n]);
    if !text.contains("101") {
        anyhow::bail!("The hidden YouTube browser refused the control connection.");
    }
    Ok(stream)
}

fn call(hidden: &mut Hidden, method: &str, params: Value) -> Result<Value> {
    hidden.next_id += 1;
    let id = hidden.next_id;
    let payload = json!({"id": id, "method": method, "params": params}).to_string();
    write_frame(&mut hidden.stream, payload.as_bytes())?;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(8) {
        let message = read_frame(&mut hidden.stream)?;
        let parsed: Value = serde_json::from_str(&message).unwrap_or(Value::Null);
        if parsed["id"].as_u64() == Some(id) {
            if parsed.get("error").is_some() {
                anyhow::bail!("The hidden YouTube browser could not {method}.");
            }
            return Ok(parsed["result"].clone());
        }
    }
    anyhow::bail!("The hidden YouTube browser did not answer.");
}

fn write_frame(stream: &mut TcpStream, payload: &[u8]) -> Result<()> {
    let mut frame = vec![0x81];
    let mask = [1u8, 2, 3, 4];
    if payload.len() < 126 {
        frame.push(0x80 | payload.len() as u8);
    } else if payload.len() < 65536 {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    } else {
        frame.push(0x80 | 127);
        frame.extend_from_slice(&(payload.len() as u64).to_be_bytes());
    }
    frame.extend_from_slice(&mask);
    for (index, byte) in payload.iter().enumerate() {
        frame.push(byte ^ mask[index % 4]);
    }
    stream.write_all(&frame)?;
    Ok(())
}

fn read_frame(stream: &mut TcpStream) -> Result<String> {
    let mut header = [0u8; 2];
    stream.read_exact(&mut header)?;
    let mut len = (header[1] & 0x7f) as usize;
    if len == 126 {
        let mut ext = [0u8; 2];
        stream.read_exact(&mut ext)?;
        len = u16::from_be_bytes(ext) as usize;
    } else if len == 127 {
        let mut ext = [0u8; 8];
        stream.read_exact(&mut ext)?;
        len = u64::from_be_bytes(ext) as usize;
    }
    let masked = header[1] & 0x80 != 0;
    let mut mask = [0u8; 4];
    if masked {
        stream.read_exact(&mut mask)?;
    }
    let mut payload = vec![0u8; len];
    stream.read_exact(&mut payload)?;
    if masked {
        for (index, byte) in payload.iter_mut().enumerate() {
            *byte ^= mask[index % 4];
        }
    }
    Ok(String::from_utf8_lossy(&payload).to_string())
}

fn decode64(input: &str) -> Result<Vec<u8>> {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut values = [0u8; 256];
    for (index, byte) in TABLE.iter().enumerate() {
        values[*byte as usize] = index as u8;
    }
    let clean: Vec<u8> = input.bytes().filter(|b| *b != b'\n' && *b != b'\r').collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 3 < clean.len() {
        let a = values[clean[i] as usize];
        let b = values[clean[i + 1] as usize];
        let c = if clean[i + 2] == b'=' { 0 } else { values[clean[i + 2] as usize] };
        let d = if clean[i + 3] == b'=' { 0 } else { values[clean[i + 3] as usize] };
        out.push((a << 2) | (b >> 4));
        if clean[i + 2] != b'=' {
            out.push((b << 4) | (c >> 2));
        }
        if clean[i + 3] != b'=' {
            out.push((c << 6) | d);
        }
        i += 4;
    }
    Ok(out)
}

static START: OnceLock<()> = OnceLock::new();

pub fn mark_started() {
    let _ = START.set(());
}
