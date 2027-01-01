use anyhow::{Context, Result};
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

struct DeviceGate {
    generation: AtomicU64,
    lock: Mutex<()>,
    cv: Condvar,
}

static DEVICES: DeviceGate = DeviceGate {
    generation: AtomicU64::new(0),
    lock: Mutex::new(()),
    cv: Condvar::new(),
};
static WATCH: OnceLock<()> = OnceLock::new();

/// PipeWire reports plug, unplug, and sink sleep. Listeners wait for that, instead of asking again.
pub fn start_device_watch() {
    WATCH.get_or_init(|| {
        std::thread::spawn(device_watch_loop);
    });
}

pub fn device_gen() -> u64 {
    DEVICES.generation.load(Ordering::SeqCst)
}

pub fn wait_device_change(seen: u64) {
    let guard = DEVICES.lock.lock().expect("devices");
    if DEVICES.generation.load(Ordering::SeqCst) != seen {
        return;
    }
    drop(DEVICES.cv.wait(guard).expect("devices"));
}

pub fn note_stop_wake() {
    note_device_change();
}

fn note_device_change() {
    DEVICES.generation.fetch_add(1, Ordering::SeqCst);
    let _guard = DEVICES.lock.lock().expect("devices");
    DEVICES.cv.notify_all();
}

fn device_watch_loop() {
    die_with_parent();
    loop {
        let mut command = Command::new("pactl");
        command
            .arg("subscribe")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        unsafe {
            std::os::unix::process::CommandExt::pre_exec(&mut command, || {
                die_with_parent();
                Ok(())
            });
        }
        let mut child = match command.spawn()
        {
            Ok(child) => child,
            Err(_) => {
                std::thread::park();
                continue;
            }
        };
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            continue;
        };
        let reader = std::io::BufReader::new(stdout);
        for line in std::io::BufRead::lines(reader) {
            let Ok(line) = line else {
                break;
            };
            if line.contains(" on source ") || line.contains(" on sink ") || line.contains(" on card ")
            {
                note_device_change();
            }
        }
        let _ = child.wait();
    }
}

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
    // Bars care about the shown height, not every thousandth of the room level.
    let shown = (level.clamp(0.0, 1.0) * 24.0).round() / 24.0;
    let body = format!("{} {:.3}\n", if live { 1 } else { 0 }, shown);
    let tmp = runtime.join("mic-level.tmp");
    let previous = std::fs::read_to_string(runtime.join("mic-level")).unwrap_or_default();
    if previous == body {
        return;
    }
    if std::fs::write(&tmp, &body).is_ok() {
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
    connect_socket(&pcm_socket_path(), "connect mic meter")
}

pub fn connect_monitor() -> Result<UnixStream> {
    connect_socket(&crate::playback::monitor_socket_path(), "connect playback monitor")
}

fn connect_socket(path: &std::path::Path, label: &str) -> Result<UnixStream> {
    let dir = path.parent().unwrap_or(path);
    loop {
        if path.exists() {
            match UnixStream::connect(path) {
                Ok(stream) => {
                    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
                    return Ok(stream);
                }
                Err(_) => {}
            }
        }
        let status = Command::new("inotifywait")
            .args([
                "-q",
                "-e",
                "create,close_write,moved_to",
                dir.to_str().unwrap_or(""),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .context(label.to_string())?;
        if !status.success() && !path.exists() {
            anyhow::bail!("{label}");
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
    die_with_parent();
    let runtime = crate::paths::runtime_dir();
    std::fs::create_dir_all(&runtime)?;
    let sock = pcm_socket_path();
    let _ = std::fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock).context("bind mic socket")?;
    listener.set_nonblocking(false)?;
    let clients: Arc<Mutex<Vec<UnixStream>>> = Arc::new(Mutex::new(Vec::new()));
    let accept_clients = clients.clone();
    std::thread::spawn(move || accept_loop(listener, accept_clients));
    let monitor_sock = crate::playback::monitor_socket_path();
    let _ = std::fs::remove_file(&monitor_sock);
    let monitor_listener = UnixListener::bind(&monitor_sock).context("bind playback monitor")?;
    monitor_listener.set_nonblocking(false)?;
    let monitor_clients: Arc<Mutex<Vec<UnixStream>>> = Arc::new(Mutex::new(Vec::new()));
    let accept_monitor = monitor_clients.clone();
    std::thread::spawn(move || accept_loop(monitor_listener, accept_monitor));
    let (pcm_tx, pcm_rx) = mpsc::sync_channel::<Vec<u8>>(48);
    let writer_clients = clients.clone();
    std::thread::spawn(move || pcm_writer(pcm_rx, writer_clients));
    let (monitor_tx, monitor_rx) = mpsc::sync_channel::<Vec<u8>>(48);
    let writer_monitor = monitor_clients.clone();
    std::thread::spawn(move || pcm_writer(monitor_rx, writer_monitor));

    start_device_watch();
    let mut known = capture_sources().unwrap_or_default();
    let mut active = preferred(&known, &[]);
    loop {
        let seen = device_gen();
        let sources = capture_sources().unwrap_or_default();
        if let Some(next) = preferred(&sources, &known) {
            active = Some(next);
        }
        known = sources.clone();
        let live = external_present(&sources);
        let Some(device) = active.clone() else {
            write_meter(false, 0.0);
            wait_device_change(seen);
            continue;
        };
        let _ = std::fs::write(runtime.join("mic"), &device);
        crate::interaction::write("meter-device", &format!("{device} external={live}"));
        if let Err(err) = meter_once(&device, live, &known, &pcm_tx, &monitor_tx) {
            crate::interaction::write("meter-stopped", &err.to_string());
            write_meter(live, 0.0);
            if device_gen() == seen {
                wait_device_change(seen);
            }
        }
    }
}

fn accept_loop(listener: UnixListener, clients: Arc<Mutex<Vec<UnixStream>>>) {
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nonblocking(false);
                clients.lock().expect("pcm clients").push(stream);
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::park();
            }
            Err(_) => std::thread::sleep(Duration::from_millis(80)),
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
    monitor_tx: &SyncSender<Vec<u8>>,
) -> Result<()> {
    let mut child = start(device)?;
    let mut monitor_sink = speaker_monitor();
    let mut monitor = start_monitor().ok();
    let mut mix = crate::playback::Mix::new();
    let mut seen = device_gen();
    loop {
        // A plug or unplug is a PipeWire event. The bar path does not ask pactl.
        if device_gen() != seen {
            seen = device_gen();
            let sources = capture_sources().unwrap_or_default();
            if preferred(&sources, known).as_deref() != Some(device) {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(monitor) = monitor.as_mut() {
                    let _ = monitor.kill();
                    let _ = monitor.wait();
                }
                return Ok(());
            }
            let next_monitor = speaker_monitor();
            if next_monitor != monitor_sink {
                if let Some(old) = monitor.as_mut() {
                    let _ = old.kill();
                    let _ = old.wait();
                }
                monitor_sink = next_monitor;
                monitor = start_monitor().ok();
            }
        }
        // 30 ms frames keep the bars in time with speech, including while Olu is busy.
        let samples = match read_chunk(&mut child, 480) {
            Ok(samples) => samples,
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(monitor) = monitor.as_mut() {
                    let _ = monitor.kill();
                    let _ = monitor.wait();
                }
                return Err(err);
            }
        };
        let played = match monitor.as_mut() {
            Some(monitor_child) => match read_chunk(monitor_child, 480) {
                Ok(played) => played,
                Err(_) => {
                    let _ = monitor_child.kill();
                    let _ = monitor_child.wait();
                    monitor = start_monitor().ok();
                    monitor_sink = speaker_monitor();
                    vec![0.0; 480]
                }
            },
            None => vec![0.0; 480],
        };
        mix.push_monitor(&played);
        // Stay listening while a video is on screen. Only the speaker mix is removed.
        let (listen, from_playback) = if crate::playback::video_playing() {
            mix.clean(&samples)
        } else {
            (samples.clone(), false)
        };
        // Listening and thinking show the live mic. While Olu is speaking, its own
        // HISENSE playback must not drive the bars. Video sound is kept off the bars too.
        let level = if playback_active() || from_playback {
            0.0
        } else {
            chunk_level(&listen)
        };
        write_meter(live, level);
        let _ = pcm_tx.try_send(pack_pcm(&listen));
        let _ = monitor_tx.try_send(pack_pcm(&played));
    }
}

fn die_with_parent() {
    unsafe extern "C" {
        fn prctl(option: i32, arg2: u64, arg3: u64, arg4: u64, arg5: u64) -> i32;
        fn sigemptyset(set: *mut SigSet) -> i32;
        fn sigaddset(set: *mut SigSet, signum: i32) -> i32;
        fn pthread_sigmask(how: i32, set: *const SigSet, old: *mut SigSet) -> i32;
    }
    #[repr(C)]
    struct SigSet {
        bits: [u64; 16],
    }
    const PR_SET_PDEATHSIG: i32 = 1;
    const SIGTERM: i32 = 15;
    const SIG_UNBLOCK: i32 = 1;
    // The talk process blocks SIGTERM. A child that inherits that mask never exits.
    unsafe {
        let mut set = SigSet { bits: [0; 16] };
        sigemptyset(&mut set);
        sigaddset(&mut set, SIGTERM);
        pthread_sigmask(SIG_UNBLOCK, &set, std::ptr::null_mut());
        prctl(PR_SET_PDEATHSIG, SIGTERM as u64, 0, 0, 0);
    }
}

fn pack_pcm(samples: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(samples.len() * 2);
    for sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * 32767.0) as i16;
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

fn start_monitor() -> Result<Child> {
    let monitor = speaker_monitor();
    start(&monitor)
}

fn speaker_monitor() -> String {
    let sink = crate::player::playback_sink();
    if sink.ends_with(".monitor") {
        sink
    } else {
        format!("{sink}.monitor")
    }
}

fn pactl_line(args: &[&str]) -> String {
    Command::new("pactl")
        .args(args)
        .output()
        .ok()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .unwrap_or_default()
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
