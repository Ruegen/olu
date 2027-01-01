//! Hidden Chromium shows the official YouTube embed. The desktop sees only the picture.
//! The browser window stays closed. The video file is not downloaded.

use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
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
static PENDING: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
static RUNNING: AtomicBool = AtomicBool::new(false);
static CAPTURING: AtomicBool = AtomicBool::new(false);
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
    let mut hidden = start_browser(&dir, true).or_else(|_| start_browser(&dir, false))?;
    call(&mut hidden, "Network.enable", json!({}))?;
    call(
        &mut hidden,
        "Network.setExtraHTTPHeaders",
        json!({"headers": {"Referer": "https://olu.local/"}}),
    )?;
    call(&mut hidden, "Page.enable", json!({}))?;
    call(&mut hidden, "Runtime.enable", json!({}))?;
    // Headless Chromium otherwise opens a short viewport and leaves black bars.
    let _ = call(
        &mut hidden,
        "Emulation.setDeviceMetricsOverride",
        json!({
            "width": 1280,
            "height": 720,
            "deviceScaleFactor": 1,
            "mobile": false
        }),
    );
    call(&mut hidden, "Page.navigate", json!({"url": embed}))?;
    *HIDDEN.lock().expect("youtube view") = Some(hidden);
    RUNNING.store(true, Ordering::SeqCst);
    PENDING.lock().expect("youtube commands").clear();
    // Give the official player time to start, then hide its chrome.
    thread::sleep(Duration::from_millis(2500));
    let _ = command("hide");
    let _ = command("play");
    thread::spawn(capture_loop);
    Ok(())
}

fn start_browser(dir: &std::path::Path, gpu: bool) -> Result<Hidden> {
    let mut args = vec![
        "--headless=new".to_string(),
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
        "--mute-audio".to_string(),
        "--autoplay-policy=no-user-gesture-required".to_string(),
        "--window-size=1280,720".to_string(),
        "--disable-extensions".to_string(),
        format!("--user-data-dir={}", dir.display()),
        format!("--remote-debugging-port={PORT}"),
    ];
    if gpu {
        args.push("--ignore-gpu-blocklist".into());
        args.push("--enable-gpu-rasterization".into());
        args.push("--enable-accelerated-video-decode".into());
    } else {
        args.push("--disable-gpu".into());
    }
    args.push("about:blank".into());
    let child = Command::new("chromium")
        .args(&args)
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
    Ok(Hidden {
        child,
        stream,
        next_id: 0,
    })
}

fn script_for(name: &str) -> Option<&'static str> {
    Some(match name {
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
        _ => return None,
    })
}

pub fn command(name: &str) -> Result<()> {
    if script_for(name).is_none() {
        return Ok(());
    }
    if CAPTURING.load(Ordering::SeqCst) {
        PENDING
            .lock()
            .expect("youtube commands")
            .push_back(name.to_string());
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(800) {
            if PENDING.lock().expect("youtube commands").is_empty() {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(8));
        }
        return Ok(());
    }
    run_script(name)
}

fn run_script(name: &str) -> Result<()> {
    let Some(script) = script_for(name) else {
        return Ok(());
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
    CAPTURING.store(false, Ordering::SeqCst);
    PENDING.lock().expect("youtube commands").clear();
    let mut guard = HIDDEN.lock().expect("youtube view");
    if let Some(mut hidden) = guard.take() {
        let _ = hidden.child.kill();
        let _ = hidden.child.wait();
    }
    let _ = std::fs::remove_file(frame_path());
}

fn capture_loop() {
    {
        let mut guard = HIDDEN.lock().expect("youtube view");
        let Some(hidden) = guard.as_mut() else {
            return;
        };
        let _ = hidden
            .stream
            .set_read_timeout(Some(Duration::from_millis(40)));
        if call(
            hidden,
            "Page.startScreencast",
            json!({
                "format": "jpeg",
                "quality": 62,
                "maxWidth": 1280,
                "maxHeight": 720,
                "everyNthFrame": 1
            }),
        )
        .is_err()
        {
            drop(guard);
            screenshot_loop();
            return;
        }
    }
    CAPTURING.store(true, Ordering::SeqCst);
    let _ = run_script("hide");
    let mut last_hide = Instant::now();
    while RUNNING.load(Ordering::SeqCst) {
        drain_commands();
        if last_hide.elapsed() >= Duration::from_millis(400) {
            let _ = run_script("hide");
            last_hide = Instant::now();
        }
        let message = {
            let mut guard = HIDDEN.lock().expect("youtube view");
            let Some(hidden) = guard.as_mut() else {
                break;
            };
            match read_frame_wait(&mut hidden.stream) {
                Ok(Some(message)) => message,
                Ok(None) => continue,
                Err(_) => break,
            }
        };
        handle_capture_message(&message);
    }
    CAPTURING.store(false, Ordering::SeqCst);
}

fn screenshot_loop() {
    CAPTURING.store(true, Ordering::SeqCst);
    let mut last_hide = Instant::now();
    while RUNNING.load(Ordering::SeqCst) {
        drain_commands();
        let shot = {
            let mut guard = HIDDEN.lock().expect("youtube view");
            match guard.as_mut() {
                Some(hidden) => call(
                    hidden,
                    "Page.captureScreenshot",
                    json!({"format": "jpeg", "quality": 62, "optimizeForSpeed": true}),
                )
                .ok(),
                None => None,
            }
        };
        if let Some(value) = shot {
            if let Some(data) = value["data"].as_str() {
                write_jpeg(data);
            }
        }
        if last_hide.elapsed() >= Duration::from_millis(400) {
            let _ = run_script("hide");
            last_hide = Instant::now();
        }
    }
    CAPTURING.store(false, Ordering::SeqCst);
}

fn drain_commands() {
    loop {
        let next = PENDING.lock().expect("youtube commands").pop_front();
        let Some(name) = next else {
            break;
        };
        let _ = run_script(&name);
    }
}

fn handle_capture_message(message: &str) {
    let parsed: Value = serde_json::from_str(message).unwrap_or(Value::Null);
    if parsed["method"].as_str() != Some("Page.screencastFrame") {
        return;
    }
    if let Some(data) = parsed["params"]["data"].as_str() {
        write_jpeg(data);
    }
    if let Some(session) = parsed["params"]["sessionId"].as_i64() {
        let mut guard = HIDDEN.lock().expect("youtube view");
        if let Some(hidden) = guard.as_mut() {
            let _ = send(
                hidden,
                "Page.screencastFrameAck",
                json!({ "sessionId": session }),
            );
        }
    }
}

fn write_jpeg(data: &str) {
    if let Ok(bytes) = decode64(data) {
        let path = frame_path();
        let tmp = format!("{path}.tmp");
        if std::fs::write(&tmp, bytes).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
            FRAME.fetch_add(1, Ordering::SeqCst);
        }
    }
}

const HIDE_SCRIPT: &str = r#"(() => {
  const video = document.querySelector("video");
  if (!video) return false;
  video.muted = true;
  video.setAttribute("playsinline", "true");
  let style = document.getElementById("olu-bare-picture");
  if (!style) {
    style = document.createElement("style");
    style.id = "olu-bare-picture";
    document.documentElement.appendChild(style);
  }
  style.textContent = "html,body{margin:0!important;padding:0!important;width:100%!important;height:100%!important;overflow:hidden!important;background:#000!important} video{position:fixed!important;inset:0!important;width:100vw!important;height:100vh!important;object-fit:cover!important;background:#000!important;z-index:2147483647!important}";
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

fn send(hidden: &mut Hidden, method: &str, params: Value) -> Result<u64> {
    hidden.next_id += 1;
    let id = hidden.next_id;
    let payload = json!({"id": id, "method": method, "params": params}).to_string();
    write_frame(&mut hidden.stream, payload.as_bytes())?;
    Ok(id)
}

fn call(hidden: &mut Hidden, method: &str, params: Value) -> Result<Value> {
    let id = send(hidden, method, params)?;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(8) {
        let message = match read_frame_wait(&mut hidden.stream)? {
            Some(message) => message,
            None => continue,
        };
        let parsed: Value = serde_json::from_str(&message).unwrap_or(Value::Null);
        if parsed["method"].as_str() == Some("Page.screencastFrame") {
            handle_screencast_locked(hidden, &parsed);
            continue;
        }
        if parsed["id"].as_u64() == Some(id) {
            if parsed.get("error").is_some() {
                anyhow::bail!("The hidden YouTube browser could not {method}.");
            }
            return Ok(parsed["result"].clone());
        }
    }
    anyhow::bail!("The hidden YouTube browser did not answer.");
}

fn handle_screencast_locked(hidden: &mut Hidden, parsed: &Value) {
    if let Some(data) = parsed["params"]["data"].as_str() {
        write_jpeg(data);
    }
    if let Some(session) = parsed["params"]["sessionId"].as_i64() {
        let _ = send(
            hidden,
            "Page.screencastFrameAck",
            json!({ "sessionId": session }),
        );
    }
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

fn read_frame_wait(stream: &mut TcpStream) -> Result<Option<String>> {
    match read_frame(stream) {
        Ok(message) => Ok(Some(message)),
        Err(err) => {
            let timeout = err
                .downcast_ref::<std::io::Error>()
                .map(|io| matches!(io.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut))
                .unwrap_or(false)
                || err.to_string().contains("timed out")
                || err.to_string().contains("WouldBlock");
            if timeout {
                Ok(None)
            } else {
                Err(err)
            }
        }
    }
}

fn read_exact_retry(stream: &mut TcpStream, buf: &mut [u8]) -> Result<()> {
    let mut filled = 0;
    while filled < buf.len() {
        match stream.read(&mut buf[filled..]) {
            Ok(0) => anyhow::bail!("The hidden YouTube browser closed the picture connection."),
            Ok(n) => filled += n,
            Err(err)
                if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
                    && filled > 0 =>
            {
                continue;
            }
            Err(err) => return Err(err.into()),
        }
    }
    Ok(())
}

fn read_frame(stream: &mut TcpStream) -> Result<String> {
    let mut header = [0u8; 2];
    read_exact_retry(stream, &mut header)?;
    let mut len = (header[1] & 0x7f) as usize;
    if len == 126 {
        let mut ext = [0u8; 2];
        read_exact_retry(stream, &mut ext)?;
        len = u16::from_be_bytes(ext) as usize;
    } else if len == 127 {
        let mut ext = [0u8; 8];
        read_exact_retry(stream, &mut ext)?;
        len = u64::from_be_bytes(ext) as usize;
    }
    let masked = header[1] & 0x80 != 0;
    let mut mask = [0u8; 4];
    if masked {
        read_exact_retry(stream, &mut mask)?;
    }
    let mut payload = vec![0u8; len];
    read_exact_retry(stream, &mut payload)?;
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
