use crate::grok;
use crate::intent::{self, Intent};
use crate::mood;
use crate::name::{HOTKEY, NAME};
use crate::player::Player;
use crate::tts::VoiceEngine;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize)]
pub struct View {
    pub name: String,
    pub mode: String,
    pub text: String,
    pub reaction: String,
    pub voice_down: bool,
    pub bouncing: bool,
    pub password: bool,
    pub mic_live: bool,
    pub mic_missing: bool,
    pub mic_level: f32,
    pub background: String,
    pub panel: String,
    pub accent: String,
    pub foreground: String,
    pub font: String,
}

struct Inner {
    view: View,
    history: Vec<(String, String)>,
    last_failure: Option<String>,
    previous_workspace: Option<i64>,
    mic_pick: bool,
}

pub struct Session {
    inner: Mutex<Inner>,
    pub player: Player,
    voice: Mutex<Option<VoiceEngine>>,
    mic_live: AtomicBool,
    mic_level: std::sync::atomic::AtomicU32,
    mic_missing: AtomicBool,
}

impl Session {
    pub fn new(theme: crate::theme::Theme) -> Self {
        let voice = VoiceEngine::open().ok();
        let voice_down = false;
        Self {
            inner: Mutex::new(Inner {
                view: View {
                    name: NAME.to_string(),
                    mode: "idle".into(),
                    text: if voice_down {
                        "Voice is down.\nCheck the speakers, then say try again.".into()
                    } else {
                        String::new()
                    },
                    reaction: String::new(),
                    voice_down,
                    bouncing: false,
                    password: false,
                    mic_live: false,
                    mic_missing: true,
                    mic_level: 0.0,
                    background: theme.background,
                    panel: theme.panel,
                    accent: theme.accent,
                    foreground: theme.foreground,
                    font: theme.font,
                },
                history: Vec::new(),
                last_failure: None,
                previous_workspace: crate::workspace::active_workspace().ok(),
                mic_pick: false,
            }),
            player: Player::new(),
            voice: Mutex::new(voice),
            mic_live: AtomicBool::new(false),
            mic_level: std::sync::atomic::AtomicU32::new(0),
            mic_missing: AtomicBool::new(true),
        }
    }

    pub fn view(&self) -> View {
        let mut view = self.inner.lock().expect("session").view.clone();
        if let Some((live, level)) = crate::mic::read_meter() {
            view.mic_live = live;
            view.mic_missing = !live;
            view.mic_level = level;
        } else {
            view.mic_live = self.mic_live.load(Ordering::SeqCst);
            view.mic_missing = self.mic_missing.load(Ordering::SeqCst);
            view.mic_level = self.mic_level.load(Ordering::SeqCst) as f32 / 1000.0;
        }
        let theme = crate::theme::Theme::load();
        view.background = theme.background;
        view.panel = theme.panel;
        view.accent = theme.accent;
        view.foreground = theme.foreground;
        view.font = theme.font;
        view
    }

    pub fn password_open(&self) -> bool {
        self.inner.lock().expect("session").view.password
    }

    pub fn set_mic_live(&self, live: bool) {
        self.mic_live.store(live, Ordering::SeqCst);
        self.mic_missing.store(!live, Ordering::SeqCst);
        if !live {
            self.set_mic_level(0.0);
        }
        let mut inner = self.inner.lock().expect("session");
        inner.view.mic_live = live;
        inner.view.mic_missing = !live;
    }

    pub fn set_mode(&self, mode: &str) {
        let mut inner = self.inner.lock().expect("session");
        inner.view.mode = mode.to_string();
    }

    pub fn set_mic_level(&self, level: f32) {
        let scaled = (level.clamp(0.0, 1.0) * 1000.0).round() as u32;
        self.mic_level.store(scaled, Ordering::SeqCst);
    }

    pub fn idle_tick(&self, silent_for: u64, quiet: u64) -> u64 {
        let mut inner = self.inner.lock().expect("session");
        if inner.view.mode != "idle" || !inner.view.text.is_empty() {
            if inner.view.bouncing {
                inner.view.bouncing = false;
            }
            return 0;
        }
        let silent_for = silent_for + 1;
        if silent_for >= quiet {
            inner.view.bouncing = true;
        }
        silent_for
    }

    pub fn clear_password(&self) {
        let mut inner = self.inner.lock().expect("session");
        inner.view.password = false;
        inner.view.mode = "idle".into();
    }

    pub fn greet(&self) {
        let line = "Hi, I'm ready.".to_string();
        {
            let mut inner = self.inner.lock().expect("session");
            inner.view.mode = "idle".into();
            inner.view.text.clear();
        }
        self.player.begin_talk();
        self.speak_answer(&line);
        self.player.end_talk();
        let voice_down = self.inner.lock().expect("session").view.voice_down;
        if !voice_down {
            let backend = std::fs::read_to_string(crate::paths::runtime_dir().join("last-voice"))
                .unwrap_or_default();
            let _ = std::fs::write(crate::paths::runtime_dir().join("greeted"), backend.trim());
            let mut inner = self.inner.lock().expect("session");
            // Keep the greeting on screen until the next line arrives.
            inner.view.mode = "listening".into();
        }
    }

    fn speak_lines(&self, answer: &str) {
        let lines = spoken_lines(answer);
        self.player.begin_talk();
        if lines.is_empty() {
            self.speak_answer(answer);
            self.player.end_talk();
            return;
        }
        for index in 0..lines.len() {
            let line = current_spoken_line(answer, index);
            self.speak_answer(&line);
            if self.player_stopped() {
                break;
            }
        }
        self.player.end_talk();
    }

    fn player_stopped(&self) -> bool {
        self.player.stop_flag().load(std::sync::atomic::Ordering::SeqCst)
    }

    fn speak_answer(&self, line: &str) {
        {
            let mut inner = self.inner.lock().expect("session");
            inner.view.voice_down = false;
            inner.view.mode = "speaking".into();
            inner.view.text = line.to_string();
        }
        let _ = std::fs::write(crate::paths::runtime_dir().join("last-spoken"), line);
        let spoken = {
            let voice = self.voice.lock().expect("voice");
            match voice.as_ref() {
                Some(engine) => engine
                    .speak(line)
                    .map(|samples| (samples, engine.backend.clone())),
                None => crate::tts::speak_reply(line),
            }
        };
        let spoken = match spoken {
            Ok(ready) => Ok(ready),
            Err(_) => crate::tts::speak_reply(line),
        };
        match spoken {
            Ok((samples, backend)) => {
                {
                    let mut inner = self.inner.lock().expect("session");
                    inner.view.voice_down = false;
                    inner.view.mode = "speaking".into();
                    inner.view.text = line.to_string();
                }
                let _ = std::fs::write(crate::paths::runtime_dir().join("last-voice"), &backend);
                let played = self.player.play_with_progress(&samples, 24_000, |_progress| {});
                if let Err(err) = played {
                    self.note_failure(&err.to_string());
                    let mut inner = self.inner.lock().expect("session");
                    inner.view.voice_down = true;
                    inner.view.mode = "idle".into();
                    inner.view.text = "Voice is down.\nCheck the speakers, then say try again.".into();
                } else {
                    let mut inner = self.inner.lock().expect("session");
                    inner.view.text = line.to_string();
                }
            }
            Err(err) => {
                self.note_failure(&err.to_string());
                let mut inner = self.inner.lock().expect("session");
                inner.view.voice_down = true;
                inner.view.mode = "idle".into();
                inner.view.text = "Voice is down.\nCheck the speakers, then say try again.".into();
            }
        }
    }

    pub fn hear(&self, text: &str) -> String {
        match intent::parse(text) {
            Intent::Stop => {
                self.player.cut();
                let mut inner = self.inner.lock().expect("session");
                inner.view.mode = "listening".into();
                inner.view.reaction.clear();
                "stopped".into()
            }
            Intent::Clear => {
                self.player.cut();
                let mut inner = self.inner.lock().expect("session");
                inner.history.clear();
                inner.view.mode = "idle".into();
                inner.view.reaction.clear();
                inner.view.bouncing = false;
                inner.view.password = false;
                inner.view.text = if inner.view.voice_down {
                    "Voice is down.\nCheck the speakers, then say try again.".into()
                } else {
                    String::new()
                };
                "cleared".into()
            }
            Intent::Close => {
                self.player.cut();
                let previous = self.inner.lock().expect("session").previous_workspace;
                if let Some(prev) = previous {
                    let _ = crate::workspace::focus(prev);
                }
                "closed".into()
            }
            Intent::Hotkeys => {
                let mut inner = self.inner.lock().expect("session");
                inner.view.text = format!("{NAME}\n{HOTKEY}\nLast desktop  Super+0");
                inner.view.mode = "idle".into();
                inner.view.text.clone()
            }
            Intent::Settings => self.offer_mics(),
            Intent::TakeNote => {
                let mut inner = self.inner.lock().expect("session");
                inner.view.mode = "listening".into();
                inner.view.text = "Note".into();
                let _ = std::fs::create_dir_all(crate::paths::runtime_dir());
                let _ = std::fs::write(crate::paths::runtime_dir().join("note-wait"), "1");
                "note".into()
            }
            Intent::SeeNotes(query) => {
                let hits = crate::notes::closest(&query).unwrap_or_default();
                let mut inner = self.inner.lock().expect("session");
                inner.view.mode = "working".into();
                inner.view.text = if hits.is_empty() {
                    "No notes.".into()
                } else {
                    hits.join("\n")
                };
                inner.view.text.clone()
            }
            Intent::Email => self.email(),
            Intent::Password => {
                let mut inner = self.inner.lock().expect("session");
                inner.view.password = true;
                inner.view.mode = "sudo".into();
                "password".into()
            }
            Intent::Code => {
                {
                    let mut inner = self.inner.lock().expect("session");
                    inner.view.mode = "working".into();
                    inner.view.text = "Working.".into();
                }
                let reply = self.talk("Say only: I'm done.");
                self.inner.lock().expect("session").view.text.clear();
                reply
            }
            Intent::Browse(query) => {
                self.talk(&format!("Summarize this for reading aloud, briefly: {query}"))
            }
            Intent::Talk(line) => {
                if self.inner.lock().expect("session").mic_pick {
                    return self.choose_mic(&line);
                }
                if wants_mic_change(&line) {
                    return self.offer_mics();
                }
                let waiting = crate::paths::runtime_dir().join("note-wait");
                let taking_note = {
                    let inner = self.inner.lock().expect("session");
                    inner.view.text == "Note" || waiting.exists()
                };
                if taking_note {
                    let _ = std::fs::remove_file(&waiting);
                    let _ = crate::notes::save(&line);
                    let mut inner = self.inner.lock().expect("session");
                    inner.view.text = line.clone();
                    inner.view.mode = "idle".into();
                    return "saved".into();
                }
                self.talk(&line)
            }
        }
    }

    fn offer_mics(&self) -> String {
        let sources = crate::mic::capture_sources().unwrap_or_default();
        let names: Vec<String> = sources.iter().map(|source| source.label.clone()).collect();
        let list = if names.is_empty() {
            "No microphone.".into()
        } else {
            names.join("\n")
        };
        {
            let mut inner = self.inner.lock().expect("session");
            inner.mic_pick = !names.is_empty();
            inner.view.mode = "idle".into();
            inner.view.text = list.clone();
        }
        let spoken = if names.is_empty() {
            "No microphone is plugged in.".to_string()
        } else {
            "Which microphone?".to_string()
        };
        self.speak_answer(&spoken);
        self.inner.lock().expect("session").view.text = list;
        spoken
    }

    fn choose_mic(&self, line: &str) -> String {
        let sources = crate::mic::capture_sources().unwrap_or_default();
        let wanted = line.trim().to_ascii_lowercase();
        let found = sources.iter().find(|source| {
            source.label.to_ascii_lowercase() == wanted
                || source.label.to_ascii_lowercase().contains(&wanted)
                || wanted.contains(&source.label.to_ascii_lowercase())
        });
        let Some(source) = found else {
            return self.offer_mics();
        };
        let _ = crate::mic::choose(&source.name);
        {
            let mut inner = self.inner.lock().expect("session");
            inner.mic_pick = false;
            inner.view.text = source.label.clone();
        }
        let spoken = format!("Using {}.", source.label);
        self.speak_answer(&spoken);
        spoken
    }

    fn talk(&self, line: &str) -> String {
        let notice = crate::paths::runtime_dir().join("think-notice");
        let _ = std::fs::remove_file(&notice);
        if grok::challenging(line) {
            let _ = std::fs::create_dir_all(crate::paths::runtime_dir());
            let _ = std::fs::write(&notice, grok::THINK_NOTICE);
            if std::env::var_os("OLU_TEST_REPLY").is_none() {
                self.speak_answer(grok::THINK_NOTICE);
            }
        }
        let history = {
            let mut inner = self.inner.lock().expect("session");
            // The turn is finished. Thinking eyes stay up until speech starts.
            inner.view.mode = "thinking".into();
            inner.view.reaction.clear();
            inner.history.clone()
        };
        match grok::reply(&history, line) {
            Ok(answer) => {
                let answer = spoken_text(&answer);
                {
                    let mut inner = self.inner.lock().expect("session");
                    inner.history.push(("Person".into(), line.to_string()));
                    inner.history.push((NAME.into(), answer.clone()));
                    inner.view.mode = "thinking".into();
                    if let Some(reaction) = mood::mood_for_reply(&answer) {
                        inner.view.reaction = reaction.into();
                    }
                }
                self.speak_lines(&answer);
                let mut inner = self.inner.lock().expect("session");
                inner.view.mode = "listening".into();
                answer
            }
            Err(err) => {
                let message = err.to_string();
                {
                    let mut inner = self.inner.lock().expect("session");
                    inner.view.mode = "confused".into();
                    inner.view.text = message.clone();
                }
                self.note_failure(&message);
                message
            }
        }
    }

    fn email(&self) -> String {
        {
            let mut inner = self.inner.lock().expect("session");
            inner.view.mode = "working".into();
        }
        let cli = "/home/ruegen/.local/share/omamail/bin/omamail";
        if !std::path::Path::new(cli).exists() {
            let mut inner = self.inner.lock().expect("session");
            inner.view.text = "Would you like to choose an email client?".into();
            return inner.view.text.clone();
        }
        let out = std::process::Command::new(cli)
            .args(["list", "--json"])
            .output();
        match out {
            Ok(out) if out.status.success() => {
                let text = String::from_utf8_lossy(&out.stdout);
                {
                    let mut inner = self.inner.lock().expect("session");
                    inner.view.text = text.chars().take(280).collect();
                }
                let spoken = "Here is the mail.";
                self.speak_answer(spoken);
                self.inner.lock().expect("session").view.mode = "idle".into();
                spoken.into()
            }
            _ => {
                let mut inner = self.inner.lock().expect("session");
                inner.view.text = "Would you like to choose an email client?".into();
                inner.view.text.clone()
            }
        }
    }

    fn note_failure(&self, key: &str) {
        let mut inner = self.inner.lock().expect("session");
        if inner.last_failure.as_deref() == Some(key) {
            return;
        }
        inner.last_failure = Some(key.to_string());
        let voice_missing = self.voice.lock().expect("voice").is_none();
        if key == "voice" || voice_missing {
            inner.view.voice_down = true;
            inner.view.text = "Voice is down.\nCheck the speakers, then say try again.".into();
        }
    }
}

pub fn spoken_lines(text: &str) -> Vec<String> {
    let cleaned = spoken_text(text);
    let mut lines = Vec::new();
    let mut current = String::new();
    for ch in cleaned.chars() {
        current.push(ch);
        if matches!(ch, '.' | '!' | '?') {
            let line = current.trim().to_string();
            if !line.is_empty() {
                lines.push(line);
            }
            current.clear();
        } else if current.len() >= 72 && ch == ' ' {
            let line = current.trim().to_string();
            if !line.is_empty() {
                lines.push(line);
            }
            current.clear();
        }
    }
    let tail = current.trim();
    if !tail.is_empty() {
        lines.push(tail.to_string());
    }
    lines
}

pub fn current_spoken_line(text: &str, line_index: usize) -> String {
    spoken_lines(text)
        .get(line_index)
        .cloned()
        .unwrap_or_default()
}

fn spoken_text(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .filter(|line| !is_process_line(line))
        .collect::<Vec<_>>()
        .join(" ")
}

fn wants_mic_change(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.contains("change the mic")
        || lower.contains("change mic")
        || lower.contains("mic input")
        || lower.contains("microphone")
}

fn is_process_line(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.starts_with("i'll check")
        || lower.starts_with("i will check")
        || lower.starts_with("the person asked")
        || lower.starts_with("let me ")
}

pub type Shared = Arc<Session>;

#[cfg(test)]
mod tests {
    use super::{current_spoken_line, spoken_lines, Session};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn only_the_current_spoken_line_is_shown() {
        let reply = "Yes, I can hear you. What do you need?";
        let lines = spoken_lines(reply);
        assert_eq!(lines, vec!["Yes, I can hear you.", "What do you need?"]);
        assert_eq!(current_spoken_line(reply, 0), "Yes, I can hear you.");
        assert_ne!(current_spoken_line(reply, 0), reply);
        assert_eq!(current_spoken_line(reply, 1), "What do you need?");
    }

    #[test]
    fn fixture_speech_is_heard_and_answered() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|err| err.into_inner());
        unsafe {
            std::env::set_var("OLU_SILENT", "1");
            std::env::remove_var("OLU_TEST_REPLY");
        }
        let asr = crate::asr::Recognizer::load().expect("asr");
        let heard = asr
            .transcribe_wav(&crate::paths::repo_root().join("fixtures/hello-heart.wav"))
            .expect("transcript");
        assert!(!heard.trim().is_empty(), "fixture speech was not heard");
        let session = Session::new(crate::theme::Theme::load());
        let reply = session.hear(&heard);
        assert!(!reply.trim().is_empty(), "heard speech produced no reply");
        let lines = spoken_lines(&reply);
        assert!(!lines.is_empty());
        assert_eq!(session.view().text, lines.last().cloned().unwrap_or_default());
        if lines.len() > 1 {
            assert_ne!(session.view().text, reply, "screen showed the whole reply");
        }
        unsafe {
            std::env::remove_var("OLU_SILENT");
        }
    }

    #[test]
    fn heard_speech_produces_a_reply_without_stalling_thinking() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|err| err.into_inner());
        unsafe {
            std::env::set_var("OLU_TEST_REPLY", "Yes, I can hear you. What do you need?");
            std::env::set_var("OLU_TEST_THINK_MS", "400");
            std::env::set_var("OLU_SILENT", "1");
        }
        let session = Arc::new(Session::new(crate::theme::Theme::load()));
        let worker = session.clone();
        let handle = thread::spawn(move || worker.hear("Can you hear me?"));
        thread::sleep(Duration::from_millis(40));
        let started = Instant::now();
        let view = session.view();
        let waited = started.elapsed();
        assert!(
            waited < Duration::from_millis(150),
            "thinking stalled the view for {waited:?}"
        );
        assert_eq!(view.mode, "thinking");
        let reply = handle.join().expect("hear thread");
        assert_eq!(reply, "Yes, I can hear you. What do you need?");
        let shown = session.view().text;
        assert_eq!(shown, "What do you need?");
        unsafe {
            std::env::remove_var("OLU_TEST_REPLY");
            std::env::remove_var("OLU_TEST_THINK_MS");
            std::env::remove_var("OLU_SILENT");
        }
    }

    #[test]
    fn challenging_talk_announces_before_thinking() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|err| err.into_inner());
        unsafe {
            std::env::set_var("OLU_TEST_REPLY", "Start by reproducing the race.");
            std::env::set_var("OLU_SILENT", "1");
        }
        let notice = crate::paths::runtime_dir().join("think-notice");
        let _ = std::fs::remove_file(&notice);
        let session = Session::new(crate::theme::Theme::load());
        let reply = session.hear("Write a program that finds a race condition.");
        assert_eq!(reply, "Start by reproducing the race.");
        let said = std::fs::read_to_string(&notice).unwrap_or_default();
        assert_eq!(
            said,
            "I'm going to need to think about that, give me a moment."
        );
        unsafe {
            std::env::remove_var("OLU_TEST_REPLY");
            std::env::remove_var("OLU_SILENT");
        }
    }

    #[test]
    fn mic_level_and_unplugged_state_are_visible() {
        let _ = std::fs::remove_file(crate::paths::runtime_dir().join("mic-level"));
        let session = Session::new(crate::theme::Theme::load());
        assert!(session.view().mic_missing);
        session.set_mic_live(true);
        session.set_mic_level(0.42);
        let live = session.view();
        assert!(live.mic_live);
        assert!(!live.mic_missing);
        assert!((live.mic_level - 0.42).abs() < 0.01);
        session.set_mic_live(false);
        let gone = session.view();
        assert!(!gone.mic_live);
        assert!(gone.mic_missing);
        assert_eq!(gone.mic_level, 0.0);
    }
}
