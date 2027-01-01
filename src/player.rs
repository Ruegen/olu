use anyhow::Result;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct Player {
    stop: Arc<AtomicBool>,
    speaking: Arc<AtomicBool>,
    hold: Arc<AtomicBool>,
}

impl Player {
    pub fn new() -> Self {
        Self {
            stop: Arc::new(AtomicBool::new(false)),
            speaking: Arc::new(AtomicBool::new(false)),
            hold: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn begin_talk(&self) {
        self.hold.store(true, Ordering::SeqCst);
        self.set_speaking(true);
    }

    pub fn end_talk(&self) {
        self.hold.store(false, Ordering::SeqCst);
        // Keep the gate up while the speakers finish in the room.
        std::thread::sleep(std::time::Duration::from_millis(1600));
        self.set_speaking(false);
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
    }

    pub fn play_with_progress(
        &self,
        samples: &[f32],
        rate: u32,
        mut on_progress: impl FnMut(f32),
    ) -> Result<()> {
        self.stop.store(false, Ordering::SeqCst);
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
        mark_reply_started();
        let started = Instant::now();
        on_progress(0.0);
        loop {
            if self.stop.load(Ordering::SeqCst) {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            if child.try_wait()?.is_some() {
                break;
            }
            let progress = if duration <= 0.0 {
                1.0
            } else {
                (started.elapsed().as_secs_f32() / duration).min(1.0)
            };
            on_progress(progress);
            std::thread::sleep(Duration::from_millis(40));
        }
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
        spawn_silent_stream(&child)?;
        let watch_stop = stop.clone();
        let watch_child = child.clone();
        std::thread::spawn(move || {
            while !watch_stop.load(Ordering::SeqCst) {
                let dead = {
                    let mut slot = watch_child.lock().expect("speaker hold");
                    match slot.as_mut() {
                        Some(proc) => proc.try_wait().ok().flatten().is_some(),
                        None => true,
                    }
                };
                if dead && !watch_stop.load(Ordering::SeqCst) {
                    let _ = spawn_silent_stream(&watch_child);
                }
                let target = desktop_sink();
                let state = pactl(&["list", "short", "sinks"]).unwrap_or_default();
                let sleeping = state.lines().any(|line| {
                    line.contains(&target) && line.contains("SUSPENDED")
                });
                if sleeping {
                    wake_sink(&target);
                    let _ = spawn_silent_stream(&watch_child);
                }
                std::thread::sleep(Duration::from_millis(400));
            }
        });
        Ok(Self { stop, child })
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(mut child) = self.child.lock().expect("speaker hold").take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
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

pub fn playback_sink() -> String {
    desktop_sink()
}

fn desktop_sink() -> String {
    let default = pactl(&["get-default-sink"]).unwrap_or_default();
    let default = default.trim().to_string();
    // A headset jack is a poor desk speaker. If the default sink belongs to the
    // same device as a capture source, use another sink that does not.
    if sink_shares_capture_device(&default) {
        if let Ok(sinks) = pactl(&["list", "short", "sinks"]) {
            if let Some(other) = sinks.lines().find_map(|line| {
                let name = line.split('\t').nth(1)?.trim().to_string();
                if name != default && !sink_shares_capture_device(&name) {
                    Some(name)
                } else {
                    None
                }
            }) {
                return other;
            }
        }
    }
    default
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
