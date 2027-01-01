use anyhow::{Context, Result};
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
            "--latency-msec",
            "30",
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

/// Quiet room stays near the bottom. Ordinary speech should lift the bars.
pub fn chunk_level(chunk: &[f32]) -> f32 {
    if chunk.is_empty() {
        return 0.0;
    }
    let mean = chunk.iter().map(|sample| sample * sample).sum::<f32>() / chunk.len() as f32;
    let rms = mean.sqrt();
    if rms < 0.006 {
        return 0.0;
    }
    ((rms - 0.006) * 18.0).clamp(0.0, 1.0)
}

pub fn write_meter(live: bool, level: f32) {
    let runtime = crate::paths::runtime_dir();
    let _ = std::fs::create_dir_all(&runtime);
    let body = format!("{} {:.3}\n", if live { 1 } else { 0 }, level.clamp(0.0, 1.0));
    let tmp = runtime.join("mic-level.tmp");
    if std::fs::write(&tmp, body).is_ok() {
        let _ = std::fs::rename(&tmp, runtime.join("mic-level"));
    }
}

pub fn read_meter() -> Option<(bool, f32)> {
    let text = std::fs::read_to_string(crate::paths::runtime_dir().join("mic-level")).ok()?;
    let mut parts = text.split_whitespace();
    let live = parts.next()? == "1";
    let level = parts.next()?.parse().ok()?;
    Some((live, level))
}

pub fn playback_active() -> bool {
    std::fs::read_to_string(crate::paths::runtime_dir().join("speaking"))
        .map(|text| text.trim() == "1")
        .unwrap_or(false)
}

pub fn pcm_socket_path() -> std::path::PathBuf {
    crate::paths::runtime_dir().join("mic.sock")
}

pub fn connect_pcm() -> Result<UnixStream> {
    let path = pcm_socket_path();
    let started = Instant::now();
    loop {
        match UnixStream::connect(&path) {
            Ok(stream) => {
                stream.set_read_timeout(Some(Duration::from_secs(2)))?;
                return Ok(stream);
            }
            Err(_) if started.elapsed() < Duration::from_secs(3) => {
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(err) => return Err(err).context("connect mic meter"),
        }
    }
}

pub fn read_pcm(stream: &mut UnixStream, frames: usize) -> Result<Vec<f32>> {
    let mut bytes = vec![0u8; frames * 2];
    stream.read_exact(&mut bytes)?;
    Ok(bytes
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
        .collect())
}

/// Own process: one microphone capture, live bars, and PCM for recognition.
pub fn meter_loop() -> Result<()> {
    let runtime = crate::paths::runtime_dir();
    std::fs::create_dir_all(&runtime)?;
    let sock = pcm_socket_path();
    let _ = std::fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock).context("bind mic socket")?;
    listener.set_nonblocking(true)?;
    let clients: Arc<Mutex<Vec<UnixStream>>> = Arc::new(Mutex::new(Vec::new()));
    let accept_clients = clients.clone();
    std::thread::spawn(move || {
        loop {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    accept_clients.lock().expect("mic clients").push(stream);
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(40));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(80)),
            }
        }
    });
    let (pcm_tx, pcm_rx) = mpsc::sync_channel::<Vec<u8>>(48);
    let writer_clients = clients.clone();
    std::thread::spawn(move || pcm_writer(pcm_rx, writer_clients));

    let mut known = capture_sources().unwrap_or_default();
    let mut active = preferred(&known, &[]);
    loop {
        let sources = capture_sources().unwrap_or_default();
        if let Some(next) = preferred(&sources, &known) {
            active = Some(next);
        }
        known = sources.clone();
        let live = external_present(&sources);
        let Some(device) = active.clone() else {
            write_meter(false, 0.0);
            std::thread::sleep(Duration::from_millis(200));
            continue;
        };
        let _ = std::fs::write(runtime.join("mic"), &device);
        if let Err(_err) = meter_once(&device, live, &known, &pcm_tx) {
            write_meter(live, 0.0);
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

fn pcm_writer(rx: mpsc::Receiver<Vec<u8>>, clients: Arc<Mutex<Vec<UnixStream>>>) {
    for bytes in rx {
        let mut keep = Vec::new();
        let mut list = clients.lock().expect("mic clients");
        for mut stream in list.drain(..) {
            match stream.write_all(&bytes) {
                Ok(()) => keep.push(stream),
                Err(_) => {}
            }
        }
        *list = keep;
    }
}

fn meter_once(
    device: &str,
    live: bool,
    known: &[Source],
    pcm_tx: &SyncSender<Vec<u8>>,
) -> Result<()> {
    let mut child = start(device)?;
    let mut checked = Instant::now();
    let mut last_playback = Instant::now() - Duration::from_secs(5);
    loop {
        // Device checks stay off the 30 ms bar path so pactl cannot freeze the meter.
        if checked.elapsed() >= Duration::from_secs(2) {
            let sources = capture_sources().unwrap_or_default();
            if preferred(&sources, known).as_deref() != Some(device) {
                let _ = child.kill();
                let _ = child.wait();
                return Ok(());
            }
            checked = Instant::now();
        }
        // 30 ms frames keep the bars in time with speech, including while Olu is busy.
        let samples = read_chunk(&mut child, 480)?;
        // Bars follow the user. Olu's own speakers must not drive them.
        if playback_active() {
            last_playback = Instant::now();
        }
        let gated = playback_active() || last_playback.elapsed() < Duration::from_millis(1600);
        let level = if gated { 0.0 } else { chunk_level(&samples) };
        write_meter(live, level);
        let mut bytes = Vec::with_capacity(samples.len() * 2);
        for sample in &samples {
            let value = (sample.clamp(-1.0, 1.0) * 32767.0) as i16;
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let _ = pcm_tx.try_send(bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::chunk_level;

    #[test]
    fn speech_moves_the_meter_more_than_room_noise() {
        let quiet = vec![0.004f32; 480];
        let speech = vec![0.05f32; 480];
        assert_eq!(chunk_level(&quiet), 0.0);
        assert!(chunk_level(&speech) > 0.4);
    }
}
