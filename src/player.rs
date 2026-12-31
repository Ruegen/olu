use anyhow::Result;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub struct Player {
    stop: Arc<AtomicBool>,
    speaking: Arc<AtomicBool>,
}

impl Player {
    pub fn new() -> Self {
        Self {
            stop: Arc::new(AtomicBool::new(false)),
            speaking: Arc::new(AtomicBool::new(false)),
        }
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

    pub fn play(&self, samples: &[f32], rate: u32) -> Result<()> {
        self.stop.store(false, Ordering::SeqCst);
        self.speaking.store(true, Ordering::SeqCst);
        let played = self.play_on_speakers(samples, rate);
        self.speaking.store(false, Ordering::SeqCst);
        played
    }

    fn play_on_speakers(&self, samples: &[f32], rate: u32) -> Result<()> {
        let target = desktop_sink();
        let wav = crate::paths::runtime_dir().join("reply-play.wav");
        std::fs::create_dir_all(crate::paths::runtime_dir())?;
        crate::tts::write_wav(&wav, samples, rate)?;
        let _ = std::fs::write(crate::paths::runtime_dir().join("last-sink"), &target);
        let mut child = std::process::Command::new("pw-play")
            .args(["--target", &target, &wav.display().to_string()])
            .spawn()?;
        loop {
            if self.stop.load(Ordering::SeqCst) {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            if child.try_wait()?.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        Ok(())
    }
}

fn desktop_sink() -> String {
    let default = pactl(&["get-default-sink"]).unwrap_or_default();
    let default = default.trim().to_string();
    // The RODE jack is a headphone monitor. Desk speakers are the HDMI display.
    if default.contains("usb-RODE") {
        if let Ok(sinks) = pactl(&["list", "short", "sinks"]) {
            if let Some(hdmi) = sinks.lines().find_map(|line| {
                let name = line.split('\t').nth(1)?.trim();
                name.contains("hdmi").then(|| name.to_string())
            }) {
                return hdmi;
            }
        }
    }
    default
}

fn pactl(args: &[&str]) -> Result<String> {
    let out = std::process::Command::new("pactl").args(args).output()?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
