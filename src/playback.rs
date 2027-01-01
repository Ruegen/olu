use std::collections::VecDeque;
use std::time::{Duration, Instant};

const RATE: usize = 16_000;
const HISTORY: usize = RATE * 2;
const MAX_DELAY: usize = RATE * 180 / 1000;
const DELAY_STEP: usize = 16;

/// Recent speaker audio, used to keep video playback out of the listen path.
pub struct Mix {
    monitor: VecDeque<f32>,
    delay: usize,
}

impl Mix {
    pub fn new() -> Self {
        Self {
            monitor: VecDeque::with_capacity(HISTORY),
            delay: RATE * 40 / 1000,
        }
    }

    pub fn push_monitor(&mut self, chunk: &[f32]) {
        for sample in chunk {
            if self.monitor.len() == HISTORY {
                self.monitor.pop_front();
            }
            self.monitor.push_back(*sample);
        }
    }

    /// Remove speaker playback from the microphone chunk.
    /// The returned flag is true when the chunk was mostly the speakers.
    pub fn clean(&mut self, mic: &[f32]) -> (Vec<f32>, bool) {
        if mic.is_empty() || self.monitor.len() < mic.len() + 8 {
            return (mic.to_vec(), false);
        }
        let history: Vec<f32> = self.monitor.iter().copied().collect();
        let (delay, corr) = best_delay(&history, mic, self.delay);
        if corr >= 0.28 {
            self.delay = delay;
        }
        let aligned = aligned_monitor(&history, mic.len(), self.delay);
        let monitor_rms = rms(&aligned);
        let mic_rms = rms(mic);
        if monitor_rms < 0.008 {
            return (mic.to_vec(), false);
        }
        let gain = fit_gain(mic, &aligned);
        let mut residual = Vec::with_capacity(mic.len());
        for (heard, played) in mic.iter().zip(aligned.iter()) {
            residual.push((heard - gain * played).clamp(-1.0, 1.0));
        }
        let residual_rms = rms(&residual);
        let from_playback = monitor_rms >= 0.012
            && corr >= 0.34
            && residual_rms <= mic_rms * 0.62
            && residual_rms < 0.045;
        if from_playback {
            residual.fill(0.0);
        }
        (residual, from_playback)
    }
}

pub fn video_playing() -> bool {
    read_flag().0
}

pub fn write_video_flag(playing: bool, muted: bool) {
    let runtime = crate::paths::runtime_dir();
    let _ = std::fs::create_dir_all(&runtime);
    let body = format!(
        "{} {}\n",
        if playing { "playing" } else { "idle" },
        if muted { "muted" } else { "sound" }
    );
    let tmp = runtime.join("video-listen.tmp");
    if std::fs::write(&tmp, body).is_ok() {
        let _ = std::fs::rename(&tmp, runtime.join("video-listen"));
    }
}

pub fn note_playback_match(text: &str) {
    let runtime = crate::paths::runtime_dir();
    let _ = std::fs::create_dir_all(&runtime);
    let body = format!("{}\n{}\n", unix_ms(), text.trim());
    let _ = std::fs::write(runtime.join("playback-heard"), body);
}

pub fn heard_from_playback(heard: &str) -> bool {
    if !video_playing() {
        return false;
    }
    let recent = std::fs::read_to_string(crate::paths::runtime_dir().join("playback-heard"))
        .unwrap_or_default();
    let mut lines = recent.lines();
    let Some(stamp) = lines.next().and_then(|line| line.trim().parse::<u128>().ok()) else {
        return false;
    };
    if unix_ms().saturating_sub(stamp) > 8_000 {
        return false;
    }
    let played = lines.collect::<Vec<_>>().join(" ");
    texts_match(heard, &played)
}

pub fn texts_match(heard: &str, other: &str) -> bool {
    let heard_n = normalize(heard);
    let other_n = normalize(other);
    if heard_n.is_empty() || other_n.is_empty() {
        return false;
    }
    if other_n.contains(&heard_n) || heard_n.contains(&other_n) {
        return true;
    }
    let heard_words: Vec<&str> = heard_n.split_whitespace().collect();
    let other_words: Vec<&str> = other_n.split_whitespace().collect();
    if heard_words.is_empty() {
        return false;
    }
    let shared = heard_words
        .iter()
        .filter(|word| other_words.iter().any(|played| played == *word))
        .count();
    shared * 2 >= heard_words.len() && shared >= 2
}

pub fn monitor_socket_path() -> std::path::PathBuf {
    crate::paths::runtime_dir().join("monitor.sock")
}

fn read_flag() -> (bool, bool) {
    let text = std::fs::read_to_string(crate::paths::runtime_dir().join("video-listen"))
        .unwrap_or_default();
    let mut parts = text.split_whitespace();
    let playing = parts.next() == Some("playing");
    let muted = parts.next() == Some("muted");
    (playing, muted)
}

fn unix_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn normalize(text: &str) -> String {
    text.chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || ch.is_ascii_whitespace())
        .flat_map(|ch| ch.to_lowercase())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let mean = samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32;
    mean.sqrt()
}

fn fit_gain(mic: &[f32], monitor: &[f32]) -> f32 {
    let mut num = 0.0;
    let mut den = 0.0;
    for (heard, played) in mic.iter().zip(monitor.iter()) {
        num += heard * played;
        den += played * played;
    }
    if den < 1e-8 {
        0.0
    } else {
        (num / den).clamp(0.0, 2.5)
    }
}

fn best_delay(history: &[f32], mic: &[f32], previous: usize) -> (usize, f32) {
    let max_delay = MAX_DELAY.min(history.len().saturating_sub(mic.len()));
    let mut best_delay = previous.min(max_delay);
    let mut best_corr = -1.0;
    let mut delay = 0;
    while delay <= max_delay {
        let aligned = aligned_monitor(history, mic.len(), delay);
        let corr = correlation(mic, &aligned);
        if corr > best_corr {
            best_corr = corr;
            best_delay = delay;
        }
        delay += DELAY_STEP;
    }
    (best_delay, best_corr.max(0.0))
}

fn aligned_monitor(history: &[f32], len: usize, delay: usize) -> Vec<f32> {
    if history.len() < len {
        return vec![0.0; len];
    }
    let end = history.len().saturating_sub(delay);
    let start = end.saturating_sub(len);
    let mut out = history[start..end].to_vec();
    if out.len() < len {
        let mut padded = vec![0.0; len - out.len()];
        padded.append(&mut out);
        return padded;
    }
    out
}

fn correlation(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let mut dot = 0.0;
    let mut aa = 0.0;
    let mut bb = 0.0;
    for i in 0..n {
        dot += a[i] * b[i];
        aa += a[i] * a[i];
        bb += b[i] * b[i];
    }
    if aa < 1e-8 || bb < 1e-8 {
        0.0
    } else {
        (dot / (aa.sqrt() * bb.sqrt())).clamp(-1.0, 1.0)
    }
}

/// Keep a short tail of monitor samples for the command check.
pub struct PlaybackTail {
    samples: VecDeque<f32>,
    last_voice: Instant,
}

impl PlaybackTail {
    pub fn new() -> Self {
        Self {
            samples: VecDeque::with_capacity(RATE * 4),
            last_voice: Instant::now() - Duration::from_secs(10),
        }
    }

    pub fn push(&mut self, chunk: &[f32], voiced: bool) {
        for sample in chunk {
            if self.samples.len() == RATE * 4 {
                self.samples.pop_front();
            }
            self.samples.push_back(*sample);
        }
        if voiced {
            self.last_voice = Instant::now();
        }
    }

    pub fn recent_voice(&self) -> bool {
        self.last_voice.elapsed() < Duration::from_millis(2500)
    }

    pub fn samples(&self) -> Vec<f32> {
        self.samples.iter().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Mix, texts_match};

    #[test]
    fn playback_words_are_treated_as_the_video() {
        assert!(texts_match("pause the video", "please pause the video now"));
        assert!(texts_match("stop", "stop"));
        assert!(!texts_match("can you hear me", "once upon a time in a garden"));
    }

    #[test]
    fn speaker_playback_is_removed_from_the_microphone() {
        let mut mix = Mix::new();
        let mut monitor = Vec::new();
        let mut mic = Vec::new();
        for i in 0..1600 {
            let sample = ((i as f32) * 0.07).sin() * 0.2;
            monitor.push(sample);
            mic.push(sample * 0.6);
        }
        mix.push_monitor(&vec![0.0; 800]);
        mix.push_monitor(&monitor);
        let (clean, from_playback) = mix.clean(&mic);
        let energy: f32 = clean.iter().map(|sample| sample * sample).sum::<f32>() / clean.len() as f32;
        assert!(from_playback, "matched speaker audio was kept as user speech");
        assert!(energy.sqrt() < 0.02, "playback remained in the listen path");
    }

    #[test]
    fn a_person_speaking_over_playback_stays_audible() {
        let mut mix = Mix::new();
        let mut monitor = Vec::new();
        let mut mic = Vec::new();
        for i in 0..1600 {
            let played = ((i as f32) * 0.07).sin() * 0.18;
            let spoken = ((i as f32) * 0.19).sin() * 0.16;
            monitor.push(played);
            mic.push(played * 0.5 + spoken);
        }
        mix.push_monitor(&vec![0.0; 800]);
        mix.push_monitor(&monitor);
        let (clean, from_playback) = mix.clean(&mic);
        let energy: f32 = clean.iter().map(|sample| sample * sample).sum::<f32>() / clean.len() as f32;
        assert!(!from_playback, "the person's speech was dropped as playback");
        assert!(energy.sqrt() > 0.04, "the person's speech was cancelled away");
    }
}
