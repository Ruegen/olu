use anyhow::Result;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct Player {
    stop: Arc<AtomicBool>,
    speaking: Arc<AtomicBool>,
    hold: Arc<AtomicBool>,
    play_pid: Arc<std::sync::atomic::AtomicU32>,
}

impl Player {
    pub fn new() -> Self {
        Self {
            stop: Arc::new(AtomicBool::new(false)),
            speaking: Arc::new(AtomicBool::new(false)),
            hold: Arc::new(AtomicBool::new(false)),
            play_pid: Arc::new(std::sync::atomic::AtomicU32::new(0)),
        }
    }

    pub fn begin_talk(&self) {
        self.hold.store(true, Ordering::SeqCst);
        self.set_speaking(true);
    }

    pub fn end_talk(&self) {
        self.hold.store(false, Ordering::SeqCst);
        // Keep the gate up while the speakers finish in the room.
        // A new voice cuts this wait instead of holding the talk closed.
        for _ in 0..32 {
            if self.stop.load(Ordering::SeqCst) || crate::work::cancelled() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        self.set_speaking(false);
    }

    pub fn clear_stop(&self) {
        self.stop.store(false, Ordering::SeqCst);
    }

    fn set_speaking(&self, speaking: bool) {
        self.speaking.store(speaking, Ordering::SeqCst);
        let runtime = crate::paths::runtime_dir();
        let _ = std::fs::create_dir_all(&runtime);
        let _ = std::fs::write(runtime.join("speaking"), if speaking { "1" } else { "0" });
    }

    pub fn speaking_flag(&self) -> Arc<AtomicBool> {
        self.speaking.clone()
    }

    pub fn stop_flag(&self) -> Arc<AtomicBool> {
        self.stop.clone()
    }

    pub fn cut(&self) {
        self.stop.store(true, Ordering::SeqCst);
        let pid = self.play_pid.load(Ordering::SeqCst);
        if pid > 1 {
            let _ = std::process::Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .status();
        }
    }

    pub fn play_with_progress(
        &self,
        samples: &[f32],
        rate: u32,
        mut on_progress: impl FnMut(f32),
    ) -> Result<()> {
        if self.stop.load(Ordering::SeqCst) || crate::work::cancelled() {
            return Ok(());
        }
        self.set_speaking(true);
        let played = self.play_on_speakers(samples, rate, &mut on_progress);
        if !self.hold.load(Ordering::SeqCst) {
            self.set_speaking(false);
        }
        played
    }

    fn play_on_speakers(
        &self,
        samples: &[f32],
        rate: u32,
        on_progress: &mut impl FnMut(f32),
    ) -> Result<()> {
        let target = desktop_sink();
        let wav = crate::paths::runtime_dir().join("reply-play.wav");
        std::fs::create_dir_all(crate::paths::runtime_dir())?;
        // HDMI stays suspended until audio starts, and the first words were lost.
        // Keep a short lead so the first word is not in that wake gap.
        wake_sink(&target);
        let mut lead = vec![0.0f32; (rate as usize) / 8];
        lead.extend_from_slice(samples);
        crate::tts::write_wav(&wav, &lead, rate)?;
        let _ = std::fs::write(crate::paths::runtime_dir().join("last-sink"), &target);
        let duration = if rate == 0 {
            0.0
        } else {
            samples.len() as f32 / rate as f32
        };
        if std::env::var_os("OLU_SILENT").is_some()
            || crate::paths::runtime_dir().join("silent").exists()
        {
            mark_reply_started();
            on_progress(1.0);
            return Ok(());
        }
        let mut child = std::process::Command::new("pw-play")
            .args([
                "--target",
                &target,
                "--latency",
                "20ms",
                &wav.display().to_string(),
            ])
            .spawn()?;
        self.play_pid.store(child.id(), Ordering::SeqCst);
        mark_reply_started();
        on_progress(0.0);
        let _ = duration;
        let _ = child.wait();
        self.play_pid.store(0, Ordering::SeqCst);
        on_progress(1.0);
        Ok(())
    }
}

fn mark_reply_started() {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let _ = std::fs::write(crate::paths::runtime_dir().join("reply-started"), ms.to_string());
}

fn wake_sink(target: &str) {
    let _ = pactl(&["suspend-sink", target, "0"]);
}

/// Holds the HISENSE speakers awake for as long as Olu is on the talk desktop.
/// A one-time unsuspend is not enough: HDMI goes back to sleep, and the first
/// word of the next reply is lost.
pub struct SpeakerHold {
    stop: Arc<AtomicBool>,
    child: Arc<std::sync::Mutex<Option<std::process::Child>>>,
}

impl SpeakerHold {
    pub fn start() -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let child = Arc::new(std::sync::Mutex::new(None));
        crate::mic::start_device_watch();
        wait_until_speakers_ready(&child)?;
        let watch_stop = stop.clone();
        let watch_child = child.clone();
        let death_child = child.clone();
        let death_stop = stop.clone();
        std::thread::spawn(move || {
            while !death_stop.load(Ordering::SeqCst) {
                let pid = death_child
                    .lock()
                    .expect("speaker hold")
                    .as_ref()
                    .map(|proc| proc.id())
                    .unwrap_or(0);
                if pid == 0 {
                    crate::mic::wait_device_change(crate::mic::device_gen());
                    continue;
                }
                wait_pid_exit(pid);
                if death_stop.load(Ordering::SeqCst) {
                    break;
                }
                crate::mic::note_stop_wake();
                let seen = crate::mic::device_gen();
                while !death_stop.load(Ordering::SeqCst) {
                    let now = death_child
                        .lock()
                        .expect("speaker hold")
                        .as_ref()
                        .map(|proc| proc.id())
                        .unwrap_or(0);
                    if now != pid {
                        break;
                    }
                    crate::mic::wait_device_change(seen);
                }
            }
        });
        std::thread::spawn(move || {
            while !watch_stop.load(Ordering::SeqCst) {
                let seen = crate::mic::device_gen();
                let dead = {
                    let mut slot = watch_child.lock().expect("speaker hold");
                    match slot.as_mut() {
                        Some(proc) => proc.try_wait().ok().flatten().is_some(),
                        None => true,
                    }
                };
                let target = desktop_sink();
                if target.is_empty() {
                    crate::mic::wait_device_change(seen);
                    continue;
                }
                if sink_needs_hold(&target) && dead && !watch_stop.load(Ordering::SeqCst) {
                    let _ = spawn_silent_stream(&watch_child);
                    crate::mic::note_stop_wake();
                }
                let state = pactl(&["list", "short", "sinks"]).unwrap_or_default();
                let sleeping = state.lines().any(|line| {
                    line.contains(&target) && line.contains("SUSPENDED")
                });
                if sink_needs_hold(&target) && sleeping {
                    wake_sink(&target);
                    let _ = spawn_silent_stream(&watch_child);
                }
                if !sink_suspended(&target) {
                    let _ = std::fs::write(crate::paths::runtime_dir().join("speakers-ready"), "1");
                }
                if watch_stop.load(Ordering::SeqCst) {
                    break;
                }
                crate::mic::wait_device_change(seen);
            }
        });
        Ok(Self { stop, child })
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        crate::mic::note_stop_wake();
        if let Some(mut child) = self.child.lock().expect("speaker hold").take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn sink_suspended(target: &str) -> bool {
    let state = pactl(&["list", "short", "sinks"]).unwrap_or_default();
    state.lines().any(|line| line.contains(target) && line.contains("SUSPENDED"))
}

fn stream_alive(slot: &Arc<std::sync::Mutex<Option<std::process::Child>>>) -> bool {
    let mut guard = slot.lock().expect("speaker hold");
    match guard.as_mut() {
        Some(proc) => proc.try_wait().ok().flatten().is_none(),
        None => false,
    }
}

/// Wait until a speaker that is actually present can play. HDMI is used only
/// while it is the sink that remains. The wait is the sink event, not a timer.
pub fn wait_until_speakers_ready(
    slot: &Arc<std::sync::Mutex<Option<std::process::Child>>>,
) -> Result<()> {
    crate::mic::start_device_watch();
    loop {
        let seen = crate::mic::device_gen();
        let target = desktop_sink();
        if target.is_empty() {
            crate::mic::wait_device_change(seen);
            continue;
        }
        if sink_needs_hold(&target) && (sink_suspended(&target) || !stream_alive(slot)) {
            wake_sink(&target);
            if !stream_alive(slot) {
                let _ = spawn_silent_stream(slot);
            }
        }
        if !sink_suspended(&target) && (!sink_needs_hold(&target) || stream_alive(slot)) {
            let _ = std::fs::write(crate::paths::runtime_dir().join("speakers-ready"), "1");
            crate::watch::bump_state();
            return Ok(());
        }
        crate::mic::wait_device_change(seen);
    }
}

fn sink_needs_hold(target: &str) -> bool {
    target.contains("hdmi") || target.contains("HDMI")
}

fn spawn_silent_stream(
    slot: &Arc<std::sync::Mutex<Option<std::process::Child>>>,
) -> Result<()> {
    let target = desktop_sink();
    wake_sink(&target);
    if let Some(mut old) = slot.lock().expect("speaker hold").take() {
        let _ = old.kill();
        let _ = old.wait();
    }
    let mut child = std::process::Command::new("pw-play")
        .args([
            "--target",
            &target,
            "--raw",
            "--rate",
            "48000",
            "--channels",
            "2",
            "--format",
            "s16",
            "--volume",
            "0",
            "--latency",
            "20ms",
            "-",
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        std::thread::spawn(move || {
            let zeros = [0u8; 4800];
            loop {
                if stdin.write_all(&zeros).is_err() {
                    break;
                }
            }
        });
    }
    *slot.lock().expect("speaker hold") = Some(child);
    Ok(())
}

fn wait_pid_exit(pid: u32) {
    let fd = unsafe { pidfd_open(pid as i32, 0) };
    if fd < 0 {
        return;
    }
    let mut poll = PollFd {
        fd,
        events: 1,
        revents: 0,
    };
    unsafe {
        libc_poll(&mut poll, 1, -1);
        libc_close(fd);
    }
}

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

unsafe extern "C" {
    fn pidfd_open(pid: i32, flags: u32) -> i32;
    #[link_name = "poll"]
    fn libc_poll(fds: *mut PollFd, nfds: u64, timeout: i32) -> i32;
    #[link_name = "close"]
    fn libc_close(fd: i32) -> i32;
}

pub fn playback_sink() -> String {
    desktop_sink()
}

fn listed_sinks() -> Vec<String> {
    let Ok(sinks) = pactl(&["list", "short", "sinks"]) else {
        return Vec::new();
    };
    sinks
        .lines()
        .filter_map(|line| {
            let name = line.split('\t').nth(1)?.trim().to_string();
            if name.is_empty() || name.ends_with(".monitor") {
                None
            } else {
                Some(name)
            }
        })
        .collect()
}

fn desktop_sink() -> String {
    let sinks = listed_sinks();
    let default = pactl(&["get-default-sink"]).unwrap_or_default();
    let default = default.trim().to_string();
    let present = |name: &str| sinks.iter().any(|sink| sink == name);
    // A headset jack is a poor desk speaker. If the default sink belongs to the
    // same device as a capture source, use another sink that does not.
    if present(&default) && sink_shares_capture_device(&default) {
        if let Some(other) = sinks.iter().find(|name| {
            name.as_str() != default && !sink_shares_capture_device(name)
        }) {
            return other.clone();
        }
    }
    if present(&default) {
        return default;
    }
    sinks.into_iter().next().unwrap_or_default()
}

fn sink_shares_capture_device(sink: &str) -> bool {
    let Ok(sources) = crate::mic::capture_sources() else {
        return false;
    };
    let sink_key = device_key(sink);
    sources.iter().any(|source| device_key(&source.name) == sink_key && !sink_key.is_empty())
}

fn device_key(name: &str) -> String {
    let trimmed = name
        .trim_start_matches("alsa_output.")
        .trim_start_matches("alsa_input.");
    trimmed
        .split('.')
        .next()
        .unwrap_or(trimmed)
        .to_string()
}

fn pactl(args: &[&str]) -> Result<String> {
    let out = std::process::Command::new("pactl").args(args).output()?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
