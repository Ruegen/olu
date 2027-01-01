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
    pub articles: Vec<crate::browse::Article>,
    pub scene: Vec<crate::browse::SceneItem>,
    pub video: String,
    pub video_state: String,
    pub video_muted: bool,
    pub video_fullscreen: bool,
    pub video_command: String,
    pub video_command_seq: u64,
    pub video_frame: String,
    pub video_frame_seq: u64,
    pub place_x: f32,
    pub place_y: f32,
    pub place_width: f32,
    pub reaction: String,
    pub voice_down: bool,
    pub bouncing: bool,
    pub password: bool,
    pub mic_live: bool,
    pub mic_missing: bool,
    pub mic_level: f32,
    pub recognizing: bool,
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
    settings_open: bool,
    photo_index: usize,
    last_video_request: String,
    idle_since: Option<std::time::Instant>,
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
                    articles: Vec::new(),
                    scene: Vec::new(),
                    video: String::new(),
                    video_state: String::new(),
                    video_muted: false,
                    video_fullscreen: false,
                    video_command: String::new(),
                    video_command_seq: 0,
                    video_frame: String::new(),
                    video_frame_seq: 0,
                    place_x: 0.0,
                    place_y: 0.0,
                    place_width: 0.0,
                    reaction: String::new(),
                    voice_down,
                    bouncing: false,
                    password: false,
                    mic_live: false,
                    mic_missing: true,
                    mic_level: 0.0,
                    recognizing: false,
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
                settings_open: false,
                photo_index: 0,
                last_video_request: String::new(),
                idle_since: Some(std::time::Instant::now()),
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
        let playing = !view.video.is_empty() && view.video_state == "playing";
        crate::playback::write_video_flag(playing, view.video_muted);
        view
    }

    pub fn password_open(&self) -> bool {
        self.inner.lock().expect("session").view.password
    }

    pub fn set_mic_live(&self, live: bool) {
        let changed = self.mic_live.swap(live, Ordering::SeqCst) != live;
        self.mic_missing.store(!live, Ordering::SeqCst);
        if !live {
            self.set_mic_level(0.0);
        }
        if !changed {
            return;
        }
        let mut inner = self.inner.lock().expect("session");
        inner.view.mic_live = live;
        inner.view.mic_missing = !live;
        drop(inner);
        crate::watch::bump_state();
    }

    pub fn mode(&self) -> String {
        self.inner.lock().expect("session").view.mode.clone()
    }

    pub fn set_mode(&self, mode: &str) {
        let mut inner = self.inner.lock().expect("session");
        if inner.view.mode == mode {
            return;
        }
        inner.view.mode = mode.to_string();
        drop(inner);
        crate::watch::bump_state();
    }

    /// True while speech audio is being decoded into text.
    pub fn set_recognizing(&self, recognizing: bool) {
        let mut inner = self.inner.lock().expect("session");
        if inner.view.recognizing == recognizing {
            return;
        }
        inner.view.recognizing = recognizing;
        drop(inner);
        crate::watch::bump_state();
    }

    pub fn set_mic_level(&self, level: f32) {
        let scaled = (level.clamp(0.0, 1.0) * 1000.0).round() as u32;
        self.mic_level.store(scaled, Ordering::SeqCst);
    }

    /// How long idle bounce should wait. None means the desktop is busy, so wait for the next state change.
    pub fn idle_wait(&self, quiet: std::time::Duration) -> Option<std::time::Duration> {
        let mut inner = self.inner.lock().expect("session");
        if inner.view.mode != "idle" || !inner.view.text.is_empty() {
            inner.idle_since = None;
            if inner.view.bouncing {
                inner.view.bouncing = false;
                drop(inner);
                crate::watch::bump_state();
            }
            return None;
        }
        let since = *inner.idle_since.get_or_insert_with(std::time::Instant::now);
        let elapsed = since.elapsed();
        if elapsed >= quiet {
            if !inner.view.bouncing {
                inner.view.bouncing = true;
                drop(inner);
                crate::watch::bump_state();
            }
            return None;
        }
        Some(quiet - elapsed)
    }

    pub fn clear_password(&self) {
        let mut inner = self.inner.lock().expect("session");
        inner.view.password = false;
        inner.view.mode = "idle".into();
        drop(inner);
        crate::watch::bump_state();
    }

    pub fn voice_ready(&self) -> bool {
        self.voice.lock().expect("voice").is_some()
            || std::env::var_os("OLU_ALLOW_CPU_VOICE").is_some()
    }

    pub fn greet(&self) {
        crate::work::begin();
        self.player.clear_stop();
        if !crate::paths::runtime_dir().join("speakers-ready").exists() {
            return;
        }
        if !self.voice_ready() {
            let mut inner = self.inner.lock().expect("session");
            inner.view.voice_down = true;
            inner.view.mode = "idle".into();
            inner.view.text = "Voice is down.\nCheck the speakers, then say try again.".into();
            drop(inner);
            crate::watch::bump_state();
            return;
        }
        let line = "Hi, I'm ready.".to_string();
        {
            let inner = self.inner.lock().expect("session");
            // A request can arrive before the greeting. Do not wipe photos or
            // other pieces that are already on the desktop.
            if !inner.view.scene.is_empty()
                || !inner.view.articles.is_empty()
                || !inner.view.video.is_empty()
            {
                return;
            }
        }
        {
            let mut inner = self.inner.lock().expect("session");
            inner.view.mode = "idle".into();
            inner.view.text.clear();
            inner.view.articles.clear();
            inner.view.scene.clear();
            inner.view.video.clear();
            inner.view.video_state.clear();
            inner.view.video_frame.clear();
            inner.view.video_fullscreen = false;
        }
        crate::youtube_view::stop();
        crate::float::clear();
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
        crate::watch::bump_state();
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
            if self.abandoned() {
                break;
            }
            let line = current_spoken_line(answer, index);
            self.speak_answer(&line);
            if self.abandoned() {
                break;
            }
        }
        self.player.end_talk();
    }

    fn player_stopped(&self) -> bool {
        self.player.stop_flag().load(std::sync::atomic::Ordering::SeqCst)
    }

    fn speak_answer(&self, line: &str) {
        if self.abandoned() {
            return;
        }
        {
            let mut inner = self.inner.lock().expect("session");
            inner.view.voice_down = false;
            inner.view.mode = "speaking".into();
            inner.view.text = line.to_string();
        }
        let _ = std::fs::write(crate::paths::runtime_dir().join("last-spoken"), line);
        crate::interaction::write("speech-start", line);
        let spoken = {
            let voice = self.voice.lock().expect("voice");
            match voice.as_ref() {
                Some(engine) => engine
                    .speak(line)
                    .or_else(|_| engine.speak(line))
                    .map(|samples| (samples, engine.backend.clone())),
                None if std::env::var_os("OLU_ALLOW_CPU_VOICE").is_some() => crate::tts::speak_reply(line),
                None => Err(anyhow::anyhow!("The voice is not loaded.")),
            }
        };
        match spoken {
            Ok((samples, backend)) => {
                if self.abandoned() {
                    return;
                }
                {
                    let mut inner = self.inner.lock().expect("session");
                    inner.view.voice_down = false;
                    inner.view.mode = "speaking".into();
                    inner.view.text = line.to_string();
                }
                let _ = std::fs::write(crate::paths::runtime_dir().join("last-voice"), &backend);
                let played = self.player.play_with_progress(&samples, 24_000, |_progress| {});
                if let Err(err) = played {
                    crate::interaction::write("speech-failed", &err.to_string());
                    self.note_failure(&err.to_string());
                    let mut inner = self.inner.lock().expect("session");
                    inner.view.voice_down = true;
                    inner.view.mode = "idle".into();
                    inner.view.text = "Voice is down.\nCheck the speakers, then say try again.".into();
                } else {
                    crate::interaction::write("speech-done", line);
                    let mut inner = self.inner.lock().expect("session");
                    inner.view.text = line.to_string();
                }
            }
            Err(err) => {
                crate::interaction::write("speech-failed", &err.to_string());
                self.note_failure(&err.to_string());
                let mut inner = self.inner.lock().expect("session");
                inner.view.voice_down = true;
                inner.view.mode = "idle".into();
                inner.view.text = "Voice is down.\nCheck the speakers, then say try again.".into();
            }
        }
        crate::watch::bump_state();
    }

    pub fn hear(&self, text: &str) -> String {
        crate::work::begin();
        self.player.clear_stop();
        crate::interaction::write("reply-start", text);
        let reply = self.hear_now(text);
        if crate::work::cancelled() {
            crate::interaction::write("interrupted", text);
            crate::watch::bump_state();
            return String::new();
        }
        crate::interaction::write("reply", &reply);
        crate::watch::bump_state();
        reply
    }

    /// A new voice stops the current speech or command so the new words can be heard.
    pub fn interrupt(&self) {
        if !crate::work::cancelled() {
            crate::work::interrupt();
        }
        self.player.cut();
        self.set_mode("listening");
    }

    fn abandoned(&self) -> bool {
        crate::work::cancelled() || self.player_stopped()
    }

    fn hear_now(&self, text: &str) -> String {
        match intent::parse(text) {
            Intent::Stop => {
                self.player.cut();
                let mut inner = self.inner.lock().expect("session");
                inner.view.mode = "listening".into();
                inner.view.reaction.clear();
                if !inner.view.video.is_empty() {
                    inner.view.video.clear();
                    inner.view.video_state.clear();
                    inner.view.video_fullscreen = false;
                    Self::note_video_command(&mut inner.view, "stop");
                    inner.view.video_frame.clear();
                    crate::youtube_view::stop();
                    crate::float::clear();
                }
                "stopped".into()
            }
            Intent::Pause => {
                let mut inner = self.inner.lock().expect("session");
                if inner.view.video.is_empty() {
                    return "nothing is playing".into();
                }
                inner.view.video_state = "paused".into();
                Self::note_video_command(&mut inner.view, "pause");
                let _ = crate::youtube_view::command("pause");
                "paused".into()
            }
            Intent::Resume => {
                let mut inner = self.inner.lock().expect("session");
                if inner.view.video.is_empty() {
                    let request = inner.last_video_request.clone();
                    drop(inner);
                    return self.play_video(&request);
                }
                inner.view.video_state = "playing".into();
                Self::note_video_command(&mut inner.view, "play");
                let _ = crate::youtube_view::command("play");
                "playing".into()
            }
            Intent::Skip => {
                let mut inner = self.inner.lock().expect("session");
                if inner.view.video.is_empty() || inner.view.video_state == "stopped" {
                    return "nothing is playing".into();
                }
                Self::note_video_command(&mut inner.view, "skip");
                let _ = crate::youtube_view::command("skip");
                "skipped".into()
            }
            Intent::Video(request) => self.play_video(&request),
            Intent::Fullscreen => {
                let mut inner = self.inner.lock().expect("session");
                let video_up = !inner.view.video.is_empty() && inner.view.video_state != "stopped";
                let asset_up = !inner.view.scene.is_empty() || !inner.view.articles.is_empty();
                if !video_up && !asset_up {
                    return "nothing to show".into();
                }
                inner.view.video_fullscreen = true;
                drop(inner);
                if video_up {
                    let _ = crate::youtube_view::fullscreen();
                } else {
                    let _ = crate::float::fullscreen();
                }
                "fullscreen".into()
            }
            Intent::Photos(request) => self.show_photos(&request),
            Intent::NextPhoto => self.next_photo(),
            Intent::Clear => {
                self.player.cut();
                let mut inner = self.inner.lock().expect("session");
                inner.history.clear();
                inner.view.mode = "idle".into();
                inner.view.reaction.clear();
                inner.view.bouncing = false;
                inner.view.password = false;
                inner.settings_open = false;
                inner.mic_pick = false;
                inner.view.articles.clear();
                inner.view.scene.clear();
                inner.view.video.clear();
                inner.view.video_state.clear();
                inner.view.video_frame.clear();
                inner.view.video_fullscreen = false;
                Self::note_video_command(&mut inner.view, "stop");
                crate::youtube_view::stop();
                crate::float::clear();
                inner.view.text = if inner.view.voice_down {
                    "Voice is down.\nCheck the speakers, then say try again.".into()
                } else {
                    String::new()
                };
                "cleared".into()
            }
            Intent::Close => {
                self.player.cut();
                let previous = crate::workspace::return_workspace()
                    .or(self.inner.lock().expect("session").previous_workspace);
                crate::youtube_view::stop();
                crate::float::clear();
                let _ = std::fs::write(crate::paths::runtime_dir().join("quit"), "1");
                if let Some(prev) = previous {
                    let _ = crate::workspace::focus(prev);
                }
                "closed".into()
            }
            Intent::Hotkeys => {
                let mut inner = self.inner.lock().expect("session");
                let slot = crate::workspace::held()
                    .map(crate::workspace::slot_of)
                    .unwrap_or(0);
                let last_key = if slot == 10 {
                    "Super+0".to_string()
                } else if slot > 0 {
                    format!("Super+{slot}")
                } else {
                    "the last desktop".to_string()
                };
                inner.view.text = format!("{NAME}\n{HOTKEY}\nLast desktop  {last_key}");
                inner.view.mode = "idle".into();
                inner.view.text.clone()
            }
            Intent::Settings => self.open_settings(),
            Intent::Integration(request) => self.change_integrations(&request),
            Intent::UseIntegration(request) => self.use_integration(&request),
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
            Intent::Scene(query) => self.show_scene(&query),
            Intent::Browse(query) => self.collect_page(&query),
            Intent::Talk(line) => {
                if self.inner.lock().expect("session").settings_open {
                    return self.change_setting(&line);
                }
                if crate::browse::wants_collection(&line) {
                    return self.collect_page(&line);
                }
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

    fn show_photos(&self, text: &str) -> String {
        {
            let mut inner = self.inner.lock().expect("session");
            inner.view.mode = "thinking".into();
            inner.view.text = crate::grok::THINK_NOTICE.into();
        }
        let photos = match crate::photos::find_for(text) {
            Ok(photos) if !photos.is_empty() => photos,
            Ok(_) => return self.photo_error("No pictures matched that request."),
            Err(err) => return self.photo_error(&err.to_string()),
        };
        match place_last_photos(&photos) {
            Ok(items) => {
                let mut inner = self.inner.lock().expect("session");
                inner.view.mode = "listening".into();
                inner.view.text.clear();
                inner.view.articles.clear();
                inner.view.video.clear();
                inner.view.video_state.clear();
                inner.view.video_fullscreen = false;
                inner.view.scene = items.clone();
                inner.photo_index = 0;
                drop(inner);
                crate::youtube_view::stop();
                if let Err(err) = crate::float::show_scene(&items) {
                    return self.photo_error(&err.to_string());
                }
                "photos".into()
            }
            Err(err) => self.photo_error(&err.to_string()),
        }
    }

    fn next_photo(&self) -> String {
        let mut inner = self.inner.lock().expect("session");
        if inner.view.scene.is_empty() || inner.view.scene.iter().all(|item| item.image.is_empty()) {
            return "no photos".into();
        }
        inner.photo_index = (inner.photo_index + 1) % inner.view.scene.len();
        let front = inner.photo_index;
        for (index, item) in inner.view.scene.iter_mut().enumerate() {
            item.z = if index == front { 2 } else { 1 };
        }
        drop(inner);
        let _ = crate::float::next_photo();
        "next".into()
    }

    fn photo_error(&self, message: &str) -> String {
        let mut inner = self.inner.lock().expect("session");
        inner.view.mode = "confused".into();
        inner.view.text = message.to_string();
        message.to_string()
    }

    fn note_video_command(view: &mut View, command: &str) {
        view.video_command = command.to_string();
        view.video_command_seq = view.video_command_seq.saturating_add(1);
    }

    fn play_video(&self, request: &str) -> String {
        {
            let mut inner = self.inner.lock().expect("session");
            inner.view.mode = "working".into();
            inner.view.text = "Pulling the video.".into();
            if !request.trim().is_empty() {
                inner.last_video_request = request.to_string();
            }
        }
        let muted = std::env::var_os("OLU_SILENT").is_some()
            || crate::paths::runtime_dir().join("silent").exists();
        let pulled = if crate::video::wants_youtube(request) {
            crate::video::youtube_embed(request, muted)
        } else {
            crate::video::named_video(request)
        };
        if self.abandoned() {
            return String::new();
        }
        match pulled {
            Ok(path) => {
                let fullscreen = request.to_ascii_lowercase().contains("full screen")
                    || request.to_ascii_lowercase().contains("fullscreen");
                if let Err(err) = crate::youtube_view::show(&path, muted, fullscreen) {
                    let message = err.to_string();
                    let mut inner = self.inner.lock().expect("session");
                    inner.view.mode = "confused".into();
                    inner.view.text = message.clone();
                    return message;
                }
                let mut inner = self.inner.lock().expect("session");
                inner.view.mode = "listening".into();
                inner.view.text.clear();
                inner.view.articles.clear();
                inner.view.scene.clear();
                inner.view.video = path;
                inner.view.video_frame.clear();
                inner.view.video_state = "playing".into();
                inner.view.video_muted = muted;
                inner.view.video_fullscreen = fullscreen;
                Self::note_video_command(&mut inner.view, "play");
                "playing".into()
            }
            Err(err) => {
                let message = err.to_string();
                let mut inner = self.inner.lock().expect("session");
                inner.view.mode = "confused".into();
                inner.view.text = message.clone();
                message
            }
        }
    }

    fn show_scene(&self, request: &str) -> String {
        {
            let mut inner = self.inner.lock().expect("session");
            inner.view.mode = "thinking".into();
            inner.view.text = crate::grok::THINK_NOTICE.into();
        }
        if std::env::var_os("OLU_TEST_REPLY").is_none() {
            self.speak_answer(crate::grok::THINK_NOTICE);
        }
        match crate::grok::choose_scene(request).and_then(|raw| parse_scene(&raw)) {
            Ok(items) => {
                if self.abandoned() {
                    return String::new();
                }
                let spoken = "Here it is.";
                self.speak_answer(spoken);
                let mut inner = self.inner.lock().expect("session");
                inner.view.mode = "listening".into();
                inner.view.text.clear();
                inner.view.articles.clear();
                inner.view.scene = items.clone();
                drop(inner);
                crate::youtube_view::stop();
                if let Err(err) = crate::float::show_scene(&items) {
                    let message = err.to_string();
                    let mut inner = self.inner.lock().expect("session");
                    inner.view.mode = "confused".into();
                    inner.view.text = message.clone();
                    return message;
                }
                spoken.into()
            }
            Err(err) => {
                if self.abandoned() {
                    return String::new();
                }
                let message = err.to_string();
                let mut inner = self.inner.lock().expect("session");
                inner.view.mode = "confused".into();
                inner.view.text = message.clone();
                message
            }
        }
    }

    fn collect_page(&self, request: &str) -> String {
        {
            let mut inner = self.inner.lock().expect("session");
            inner.view.mode = "working".into();
            inner.view.text = "Collecting.".into();
        }
        match crate::browse::collect_articles(request) {
            Ok(cards) => {
                if self.abandoned() {
                    return String::new();
                }
                if std::env::var_os("OLU_TEST_REPLY").is_none() {
                    self.speak_answer(crate::grok::THINK_NOTICE);
                }
                match Self::place_articles(&cards) {
                    Ok(placed) => {
                        let text = placed
                            .iter()
                            .map(|card| card.text.as_str())
                            .collect::<Vec<_>>()
                            .join("\n");
                        let spoken = "Here is the news.";
                        self.speak_answer(spoken);
                        let mut inner = self.inner.lock().expect("session");
                        inner.view.mode = "listening".into();
                        inner.view.text.clear();
                        inner.view.scene.clear();
                        inner.view.articles = placed.clone();
                        drop(inner);
                        crate::youtube_view::stop();
                        if let Err(err) = crate::float::show_articles(&placed) {
                            let message = err.to_string();
                            let mut inner = self.inner.lock().expect("session");
                            inner.view.mode = "confused".into();
                            inner.view.text = message.clone();
                            return message;
                        }
                        text
                    }
                    Err(err) => {
                        let message = err.to_string();
                        let mut inner = self.inner.lock().expect("session");
                        inner.view.mode = "confused".into();
                        inner.view.text = message.clone();
                        message
                    }
                }
            }
            Err(err) => {
                let message = err.to_string();
                let mut inner = self.inner.lock().expect("session");
                inner.view.mode = "confused".into();
                inner.view.text = message.clone();
                message
            }
        }
    }

    fn place_reply(&self, text: &str) -> anyhow::Result<()> {
        if std::env::var_os("OLU_TEST_REPLY").is_some() {
            return Ok(());
        }
        let (x, y, width, height) = place_measured_reply(text)?;
        let (x, y, width, height) = fit_piece(x, y, width, height)?;
        check_visible(x, y, width, height)?;
        let mut inner = self.inner.lock().expect("session");
        inner.view.place_x = x;
        inner.view.place_y = y;
        inner.view.place_width = width;
        Ok(())
    }

    fn place_articles(cards: &[crate::browse::Article]) -> anyhow::Result<Vec<crate::browse::Article>> {
        let raw = crate::grok::choose_article_layout(cards)?;
        let _ = std::fs::write(crate::paths::runtime_dir().join("layout.json"), &raw);
        let json = extract_json(&raw)?;
        let parsed: serde_json::Value = serde_json::from_str(&json)?;
        let chosen = parsed["articles"]
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("Grok did not choose articles."))?;
        if !(3..=4).contains(&chosen.len()) {
            anyhow::bail!("Grok must choose 3 or 4 articles.");
        }
        let mut used_index = std::collections::HashSet::new();
        let mut placed = Vec::new();
        for item in chosen {
            let index = item["index"].as_u64().ok_or_else(|| anyhow::anyhow!("Grok left out an article index."))? as usize;
            let side = item["image_side"].as_str().unwrap_or("left").to_string();
            let use_image = item["use_image"].as_bool().unwrap_or(false);
            let (x, y, width, height) = scene_rect(item);
            let need = height.max(article_height(width));
            let y = if y + need > crate::browse::PLAY_BOTTOM {
                (crate::browse::PLAY_BOTTOM - need).max(crate::browse::PLAY_TOP)
            } else {
                y
            };
            let (x, y, width, height) = fit_piece(x, y, width, need)?;
            if index >= cards.len() || !used_index.insert(index) {
                anyhow::bail!("Grok chose an article that is not available.");
            }
            if side != "left" && side != "right" {
                anyhow::bail!("Grok chose an image corner that is not allowed.");
            }
            check_place(x, y, width, &placed)?;
            let mut article = cards[index].clone();
            article.image_side = side;
            article.x = x;
            article.y = y;
            article.width = width;
            article.height = height;
            if !use_image || image_too_small(&article.image) {
                article.image.clear();
            }
            placed.push(article);
        }
        Ok(placed)
    }

    fn open_settings(&self) -> String {
        let list = settings_list();
        {
            let mut inner = self.inner.lock().expect("session");
            inner.settings_open = true;
            inner.mic_pick = false;
            inner.view.mode = "listening".into();
            inner.view.text = list.clone();
        }
        let spoken = "Which setting?";
        self.speak_answer(spoken);
        self.inner.lock().expect("session").view.text = list;
        spoken.into()
    }

    fn use_integration(&self, request: &str) -> String {
        let installed = crate::settings::integrations();
        if installed.is_empty() {
            let spoken = "No integration is added.";
            {
                let mut inner = self.inner.lock().expect("session");
                inner.view.mode = "listening".into();
                inner.view.text = spoken.into();
            }
            self.speak_answer(spoken);
            return spoken.into();
        }
        {
            let mut inner = self.inner.lock().expect("session");
            inner.view.mode = "working".into();
            inner.view.text = "Looking.".into();
        }
        if std::env::var_os("OLU_TEST_REPLY").is_none() {
            self.speak_answer("I will use the added integration.");
        }
        match crate::grok::use_integration(request, &installed).and_then(|raw| parse_scene(&raw)) {
            Ok(items) => {
                if self.abandoned() {
                    return String::new();
                }
                let spoken = "Here it is.";
                self.speak_answer(spoken);
                let mut inner = self.inner.lock().expect("session");
                inner.view.mode = "listening".into();
                inner.view.text.clear();
                inner.view.articles.clear();
                inner.view.scene = items.clone();
                drop(inner);
                crate::youtube_view::stop();
                if let Err(err) = crate::float::show_scene(&items) {
                    let message = err.to_string();
                    let mut inner = self.inner.lock().expect("session");
                    inner.view.mode = "confused".into();
                    inner.view.text = message.clone();
                    return message;
                }
                spoken.into()
            }
            Err(err) => {
                let message = err.to_string();
                let mut inner = self.inner.lock().expect("session");
                inner.view.mode = "confused".into();
                inner.view.text = message.clone();
                message
            }
        }
    }

    fn change_integrations(&self, request: &str) -> String {
        {
            let mut inner = self.inner.lock().expect("session");
            inner.settings_open = false;
            inner.view.mode = "working".into();
            inner.view.text = "Looking.".into();
        }
        if std::env::var_os("OLU_TEST_REPLY").is_none() {
            self.speak_answer("I will look for that integration.");
        }
        let before = crate::settings::integrations();
        let agent = crate::grok::change_settings_locally(request);
        let after = crate::settings::integrations();
        let spoken = integration_change_reply(&before, &after, agent.as_ref().err().map(|err| err.to_string()));
        {
            let mut inner = self.inner.lock().expect("session");
            inner.view.mode = "listening".into();
            inner.view.text = spoken.clone();
        }
        self.speak_answer(&spoken);
        spoken
    }

    fn change_setting(&self, line: &str) -> String {
        let lower = line.to_ascii_lowercase();
        let Some((from, to)) = split_change(&lower) else {
            let list = settings_list();
            self.inner.lock().expect("session").view.text = list.clone();
            return list;
        };
        let result = if from.contains("mic") {
            apply_mic_change(&to)
        } else if from.contains("voice") {
            apply_voice_change(&to)
        } else {
            Err(format!("I do not have a setting called {from}."))
        };
        let spoken = match result {
            Ok(message) => message,
            Err(message) => message,
        };
        {
            let mut inner = self.inner.lock().expect("session");
            inner.settings_open = false;
            inner.view.mode = "listening".into();
            inner.view.text = spoken.clone();
        }
        self.speak_answer(&spoken);
        spoken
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
            inner.view.articles.clear();
            inner.view.scene.clear();
            let keep = inner.history.len().saturating_sub(8);
            inner.history.drain(..keep);
            inner.history.clone()
        };
        crate::youtube_view::stop();
        crate::float::clear();
        match grok::reply(&history, line) {
            Ok(answer) => {
                if self.abandoned() {
                    return String::new();
                }
                let (spoken, mood) = mood::split_reply(&answer);
                let answer = spoken_text(&spoken);
                if let Err(err) = self.place_reply(&answer) {
                    let message = err.to_string();
                    let mut inner = self.inner.lock().expect("session");
                    inner.view.mode = "confused".into();
                    inner.view.text = message.clone();
                    return message;
                }
                {
                    let mut inner = self.inner.lock().expect("session");
                    inner.history.push(("Person".into(), line.to_string()));
                    inner.history.push((NAME.into(), answer.clone()));
                    inner.view.mode = "thinking".into();
                    if let Some(reaction) = mood {
                        if reaction != "idle" {
                            inner.view.reaction = reaction.into();
                        }
                    }
                }
                self.speak_lines(&answer);
                if self.abandoned() {
                    return String::new();
                }
                let mut inner = self.inner.lock().expect("session");
                inner.view.mode = "listening".into();
                answer
            }
            Err(err) => {
                if self.abandoned() {
                    return String::new();
                }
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

pub fn image_facts(path: &str) -> String {
    if path.is_empty() {
        return "none".into();
    }
    let aspect = photo_aspect(path);
    let small = image_too_small(path);
    let blur = image_blur(path);
    format!(
        "path={path} aspect={aspect:.2} {} {}",
        if small { "too small or unreadable" } else { "usable" },
        blur
    )
}

fn image_blur(path: &str) -> String {
    let output = std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-i",
            path,
            "-vf",
            "scale=64:64,format=gray",
            "-f",
            "rawvideo",
            "-",
        ])
        .stdin(std::process::Stdio::null())
        .output();
    let Ok(output) = output else {
        return "blur unknown".into();
    };
    if !output.status.success() || output.stdout.len() < 64 * 64 {
        return "blur unknown".into();
    }
    let pixels = &output.stdout[..64 * 64];
    let mut sum = 0.0;
    let mut sum_sq = 0.0;
    let mut count = 0.0;
    for y in 1..63 {
        for x in 1..63 {
            let at = |dx: isize, dy: isize| {
                pixels[((y as isize + dy) * 64 + (x as isize + dx)) as usize] as f32
            };
            let lap = 4.0 * at(0, 0) - at(-1, 0) - at(1, 0) - at(0, -1) - at(0, 1);
            sum += lap;
            sum_sq += lap * lap;
            count += 1.0;
        }
    }
    let mean = sum / count;
    let variance = (sum_sq / count) - mean * mean;
    if variance < 18.0 {
        "blurry".into()
    } else {
        "sharp enough".into()
    }
}

fn image_too_small(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    let Ok(data) = std::fs::read(path) else {
        return true;
    };
    let Some((width, height)) = jpeg_size(&data) else {
        return data.len() < 12_000;
    };
    width < 240 || height < 160
}

fn jpeg_size(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return None;
    }
    let mut i = 2;
    while i + 8 < data.len() {
        if data[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = data[i + 1];
        if matches!(marker, 0xC0 | 0xC1 | 0xC2) {
            let height = u16::from_be_bytes([data[i + 5], data[i + 6]]) as u32;
            let width = u16::from_be_bytes([data[i + 7], data[i + 8]]) as u32;
            return Some((width, height));
        }
        if marker == 0xD8 || marker == 0xD9 {
            i += 2;
            continue;
        }
        let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
        i += 2 + len;
    }
    None
}

fn scene_image(raw: &str, index: usize) -> String {
    let text = raw.trim();
    if !text.contains("<svg") {
        return text.to_string();
    }
    let dir = crate::paths::runtime_dir().join("diagrams");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("diagram-{index}.svg"));
    if std::fs::write(&path, text).is_ok() {
        path.to_string_lossy().to_string()
    } else {
        String::new()
    }
}

fn item_is_image(item: &serde_json::Value) -> bool {
    item["kind"].as_str() == Some("image")
        || item["image"]
            .as_str()
            .map(|path| !path.is_empty())
            .unwrap_or(false)
}

fn scene_rect(item: &serde_json::Value) -> (f32, f32, f32, f32) {
    let image = item_is_image(item);
    if let Some(col) = item["col"].as_f64() {
        let row = item["row"].as_f64().unwrap_or(0.0) as f32;
        let col_span = item["col_span"].as_f64().unwrap_or(if image {
            crate::grid::IMAGE_PREF_COLS as f64
        } else {
            3.0
        }) as f32;
        let row_span = item["row_span"].as_f64().unwrap_or(if image {
            crate::grid::IMAGE_PREF_ROWS as f64
        } else {
            1.0
        }) as f32;
        return crate::grid::cell_rect(col as f32, row, col_span, row_span);
    }
    let default_w = if image { 0.74 } else { 0.16 };
    let default_h = if image { 0.56 } else { 0.10 };
    (
        item["x"].as_f64().unwrap_or(-1.0) as f32,
        item["y"].as_f64().unwrap_or(-1.0) as f32,
        item["width"].as_f64().unwrap_or(default_w) as f32,
        item["height"].as_f64().unwrap_or(default_h) as f32,
    )
}

fn sized_image_rect(item: &serde_json::Value) -> (f32, f32, f32, f32) {
    let (x, y, width, height) = scene_rect(item);
    if item_is_image(item) {
        crate::grid::enlarge_image(x, y, width, height)
    } else {
        (x, y, width, height)
    }
}

fn parse_scene(raw: &str) -> anyhow::Result<Vec<crate::browse::SceneItem>> {
    let _ = std::fs::write(crate::paths::runtime_dir().join("scene.json"), raw);
    let json = extract_json(raw)?;
    let parsed: serde_json::Value = serde_json::from_str(&json)?;
    let items = parsed["items"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("Grok did not choose a display."))?;
    if items.is_empty() {
        anyhow::bail!("Grok chose an empty display.");
    }
    let mut scene = Vec::new();
    for item in items {
        let media = item_is_image(item)
            || crate::browse::piece_is_media(
                item["kind"].as_str().unwrap_or(""),
                item["image"].as_str().unwrap_or(""),
            );
        // A lone picture fills the open desktop. A chart that also has labels
        // must keep its grid place, or the enlarged chart covers the labels.
        let written = !item["text"].as_str().unwrap_or("").trim().is_empty();
        let (x, y, width, height) = sized_image_rect(item);
        let _ = (media, written);
        let (x, y, width, height) = fit_piece(x, y, width, height)?;
        let kind = item["kind"].as_str().unwrap_or("text").to_string();
        let text = item["text"].as_str().unwrap_or("").to_string();
        let shape = item["shape"].as_str().unwrap_or("").to_string();
        let image = scene_image(item["image"].as_str().unwrap_or(""), scene.len());
        check_scene_item(x, y, width, height, &kind, &text, &image, &shape, &scene)?;
        if item_is_image(item)
            && !crate::browse::piece_is_chart_image(&kind, &image)
            && item["text"].as_str().unwrap_or("").trim().is_empty()
        {
            check_image_size(width, height)?;
        }
        let z = if crate::browse::piece_is_chart_image(&kind, &image) {
            1
        } else if crate::browse::piece_is_text(&kind, &text, &image, &shape)
            || crate::browse::piece_is_mark(&kind, &shape)
        {
            3
        } else {
            2
        };
        scene.push(crate::browse::SceneItem {
            media: crate::browse::piece_is_media(&kind, &image),
            kind,
            text,
            image,
            shape,
            motion: crate::browse::known_motion(item["motion"].as_str().unwrap_or("none")).to_string(),
            image_side: item["image_side"].as_str().unwrap_or("left").to_string(),
            x,
            y,
            width,
            height,
            z,
        });
    }
    Ok(scene)
}

fn local_photos_requested() -> bool {
    std::env::var_os("OLU_LOCAL_PHOTOS").is_some()
        || crate::paths::runtime_dir().join("local-photos").exists()
}

/// Place the last photos on the grid without asking Grok. Each photo stays large, and the stack stays offset.
fn local_photo_layout(photos: &[String]) -> String {
    // Start at column 2 or later so a tall photo stays clear of Olu without being shortened.
    let cols = [2.0, 4.0, 3.0, 2.0, 4.0];
    let mut items = Vec::new();
    for (index, photo) in photos.iter().enumerate() {
        let col = cols[index % cols.len()];
        items.push(format!(
            "{{\"kind\":\"image\",\"image\":{},\"col\":{col},\"row\":0,\"col_span\":{},\"row_span\":{}}}",
            serde_json::to_string(photo).unwrap_or_else(|_| "\"\"".into()),
            crate::grid::IMAGE_MIN_COLS,
            crate::grid::IMAGE_MIN_ROWS
        ));
    }
    format!("{{\"items\":[{}]}}", items.join(","))
}

fn place_last_photos(photos: &[String]) -> anyhow::Result<Vec<crate::browse::SceneItem>> {
    let raw = crate::grok::choose_photo_layout(photos)?;
    match parse_photos(&raw, photos) {
        Ok(scene) => Ok(scene),
        Err(err) => {
            let again = crate::grok::choose_photo_layout_retry(photos, &err.to_string())?;
            parse_photos(&again, photos)
        }
    }
}

fn photo_paths_json(photos: &[String]) -> String {
    let items: Vec<String> = photos
        .iter()
        .map(|photo| {
            format!(
                "{{\"kind\":\"image\",\"image\":{}}}",
                serde_json::to_string(photo).unwrap_or_else(|_| "\"\"".into())
            )
        })
        .collect();
    format!("{{\"items\":[{}]}}", items.join(","))
}

fn parse_photos(raw: &str, photos: &[String]) -> anyhow::Result<Vec<crate::browse::SceneItem>> {
    let _ = std::fs::write(crate::paths::runtime_dir().join("photos.json"), raw);
    let json = extract_json(raw)?;
    let parsed: serde_json::Value = serde_json::from_str(&json)?;
    let items = parsed["items"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("Grok did not place the photos."))?;
    if items.is_empty() {
        anyhow::bail!("Grok placed no photos.");
    }
    let mut scene = Vec::new();
    let images = photos.to_vec();
    if items.len() < images.len() {
        anyhow::bail!("The photo layout left a picture out.");
    }
    for (index, image) in images.into_iter().enumerate() {
        let item = items.get(index).cloned().unwrap_or(serde_json::Value::Null);
        let (x, y, width, height) = sized_image_rect(&item);
        let aspect = photo_aspect(&image);
        let (width, height) = fit_photo_aspect(width, height, aspect);
        let (x, y, width, height) = fit_piece(x, y, width, height)?;
        check_visible(x, y, width, height)?;
        check_photo_fill(width, height)?;
        scene.push(crate::browse::SceneItem {
            kind: "image".into(),
            text: String::new(),
            media: crate::browse::piece_is_media("image", &image),
            image,
            shape: String::new(),
            motion: String::new(),
            image_side: String::new(),
            x,
            y,
            width,
            height,
            z: if index == 0 { 2 } else { 1 },
        });
    }
    Ok(scene)
}

fn place_measured_reply(text: &str) -> anyhow::Result<(f32, f32, f32, f32)> {
    let screen = crate::grid::current_screen();
    let font = crate::theme::Theme::load().font;
    // The centered Omi is 300 px. The reply sits in the space to its right,
    // and the wrap width is that remaining space.
    let omi_right = 0.5 + 150.0 / screen.logical_w as f32;
    let gap = 28.0 / screen.logical_w as f32;
    let right = 0.96 - 68.0 / screen.logical_w as f32;
    let x = omi_right + gap;
    let max_width = ((right - x) * screen.logical_w as f32).floor() as i32;
    if max_width < 120 {
        anyhow::bail!("There is no room beside Omi for the reply.");
    }
    let (text_w, text_h) = measure_text(text, &font, 28, max_width)?;
    let width = (text_w as f32 / screen.logical_w as f32).clamp(0.08, (right - x).max(0.08));
    let height = (text_h as f32 / screen.logical_h as f32).clamp(0.06, 0.28);
    let y = ((1.0 - height) / 2.0).max(0.16);
    if y + height > 0.92 || x + width > right + 0.001 {
        anyhow::bail!("The reply does not fit beside Omi.");
    }
    Ok((x, y, width, height))
}

fn measure_text(text: &str, font: &str, px: i32, max_width: i32) -> anyhow::Result<(i32, i32)> {
    let font_path = std::process::Command::new("fc-match")
        .args(["-f", "%{file}", font])
        .output()
        .map_err(|err| anyhow::anyhow!("find the reply font: {err}"))?;
    if !font_path.status.success() {
        anyhow::bail!("The reply font could not be found.");
    }
    let font_file = String::from_utf8_lossy(&font_path.stdout).trim().to_string();
    let script = r#"
import sys
from PIL import ImageFont
font = ImageFont.truetype(sys.argv[1], int(sys.argv[2]))
text = sys.argv[3]
limit = int(sys.argv[4])
words = text.split()
lines = []
current = ""
for word in words:
    trial = word if not current else current + " " + word
    width = font.getlength(trial)
    if width <= limit or not current:
        current = trial
    else:
        lines.append(current)
        current = word
if current:
    lines.append(current)
if not lines:
    lines = [""]
width = max(font.getlength(line) for line in lines)
ascent, descent = font.getmetrics()
height = (ascent + descent) * len(lines)
print(int(round(width)), int(round(height)))
"#;
    let out = std::process::Command::new("python3")
        .args(["-c", script, &font_file, &px.to_string(), text, &max_width.to_string()])
        .output()
        .map_err(|err| anyhow::anyhow!("measure the reply: {err}"))?;
    if !out.status.success() {
        anyhow::bail!("The reply could not be measured.");
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut parts = text.split_whitespace();
    let width = parts.next().and_then(|value| value.parse().ok()).unwrap_or(0);
    let height = parts.next().and_then(|value| value.parse().ok()).unwrap_or(0);
    if width <= 0 || height <= 0 {
        anyhow::bail!("The reply measurement was empty.");
    }
    Ok((width, height))
}

fn fit_piece(x: f32, y: f32, width: f32, height: f32) -> anyhow::Result<(f32, f32, f32, f32)> {
    crate::browse::clamp_piece(x, y, width, height)
        .ok_or_else(|| anyhow::anyhow!("A piece would be cut off or cover Olu."))
}

fn check_visible(x: f32, y: f32, width: f32, height: f32) -> anyhow::Result<()> {
    if !crate::browse::piece_is_clear(x, y, width, height) {
        anyhow::bail!("A piece would be cut off or cover Olu.");
    }
    Ok(())
}

fn png_size(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 24 || &data[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let width = u32::from_be_bytes(data[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(data[20..24].try_into().ok()?);
    Some((width, height))
}

fn webp_size(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 30 || &data[..4] != b"RIFF" || &data[8..12] != b"WEBP" {
        return None;
    }
    match &data[12..16] {
        b"VP8X" if data.len() >= 30 => {
            let width = 1 + u32::from_le_bytes([data[24], data[25], data[26], 0]);
            let height = 1 + u32::from_le_bytes([data[27], data[28], data[29], 0]);
            Some((width, height))
        }
        b"VP8 " if data.len() >= 30 => {
            let width = u16::from_le_bytes([data[26], data[27]]) as u32 & 0x3fff;
            let height = u16::from_le_bytes([data[28], data[29]]) as u32 & 0x3fff;
            Some((width, height))
        }
        b"VP8L" if data.len() >= 25 => {
            let bits = u32::from_le_bytes([data[21], data[22], data[23], data[24]]);
            let width = (bits & 0x3fff) + 1;
            let height = ((bits >> 14) & 0x3fff) + 1;
            Some((width, height))
        }
        _ => None,
    }
}

fn fit_photo_aspect(width: f32, height: f32, aspect: f32) -> (f32, f32) {
    if aspect <= 0.05 || width <= 0.0 || height <= 0.0 {
        return (width, height);
    }
    let screen = crate::grid::current_screen();
    let pixel_aspect = aspect * screen.logical_h.max(1) as f32 / screen.logical_w.max(1) as f32;
    if width / height > pixel_aspect {
        (height * pixel_aspect, height)
    } else {
        (width, width / pixel_aspect)
    }
}

fn photo_aspect(path: &str) -> f32 {
    let Ok(mut file) = std::fs::File::open(path) else {
        return 1.0;
    };
    let mut data = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let Ok(read) = std::io::Read::read(&mut file, &mut chunk) else {
            return 1.0;
        };
        if read == 0 {
            break;
        }
        data.extend_from_slice(&chunk[..read]);
        if jpeg_size(&data).is_some() || png_size(&data).is_some() || webp_size(&data).is_some() {
            break;
        }
        if data.len() > 8 * 1024 * 1024 {
            break;
        }
    }
    let Some((width, height)) = jpeg_size(&data).or_else(|| png_size(&data)).or_else(|| webp_size(&data)) else {
        return 1.0;
    };
    if height == 0 {
        1.0
    } else {
        width as f32 / height as f32
    }
}

/// Give each photo its own shape, as tall as the open desktop, and spread the stack across that width.
fn spread_photo_rects(photos: &[String]) -> Vec<(f32, f32, f32, f32)> {
    let (cx, cy, cw, ch) = crate::browse::media_canvas();
    let screen = crate::grid::current_screen();
    let sw = screen.logical_w.max(1) as f32;
    let sh = screen.logical_h.max(1) as f32;
    let mut sizes = Vec::new();
    for photo in photos {
        let aspect = photo_aspect(photo).max(0.2);
        let mut height = ch;
        let mut width = height * aspect * sh / sw;
        if width > cw {
            width = cw;
            height = (width * sw / (aspect * sh)).min(ch);
        }
        sizes.push((width, height));
    }
    let count = sizes.len();
    sizes
        .into_iter()
        .enumerate()
        .map(|(index, (width, height))| {
            let x = if count <= 1 {
                cx + (cw - width) * 0.5
            } else {
                cx + (cw - width) * (index as f32) / ((count - 1) as f32)
            };
            let y = cy + (ch - height) * 0.5;
            (x, y, width, height)
        })
        .collect()
}

fn check_photo_fill(width: f32, height: f32) -> anyhow::Result<()> {
    let (_, _, canvas_w, canvas_h) = crate::browse::media_canvas();
    if height + 0.02 < canvas_h * 0.85 && width + 0.02 < canvas_w * 0.85 {
        anyhow::bail!("A photo was too small for the open desktop.");
    }
    Ok(())
}

fn check_image_size(width: f32, height: f32) -> anyhow::Result<()> {
    let (min_w, min_h) = crate::grid::image_min_size();
    if width + 0.01 < min_w || height + 0.01 < min_h {
        anyhow::bail!("A picture was too small for the play area.");
    }
    Ok(())
}

fn check_scene_item(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    kind: &str,
    text: &str,
    image: &str,
    shape: &str,
    placed: &[crate::browse::SceneItem],
) -> anyhow::Result<()> {
    check_visible(x, y, width, height)?;
    if x < crate::browse::PLAY_LEFT
        || y < crate::browse::PLAY_TOP
        || width < 0.02
        || height < 0.02
        || x + width > crate::browse::PLAY_RIGHT
        || y + height > crate::browse::PLAY_BOTTOM
    {
        anyhow::bail!("Grok placed an item outside the play area.");
    }
        let chart = crate::browse::piece_is_chart_image(kind, image)
            || crate::browse::piece_is_mark(kind, shape);
    let text_piece = crate::browse::piece_is_text(kind, text, image, shape);
    for other in placed {
        let overlap_x = x < other.x + other.width && other.x < x + width;
        let overlap_y = y < other.y + other.height && other.y < y + height;
        let other_chart = crate::browse::piece_is_chart_image(&other.kind, &other.image)
            || crate::browse::piece_is_mark(&other.kind, &other.shape);
        if overlap_x && overlap_y {
            // A chart, and the labels or marks that belong on it, may share space.
            if chart || other_chart {
                continue;
            }
            anyhow::bail!("Grok placed items too close together.");
        }
        let other_text =
            crate::browse::piece_is_text(&other.kind, &other.text, &other.image, &other.shape);
        if text_piece && other_text && text_gap_too_small(x, y, width, height, other) {
            anyhow::bail!("Text needs more space to stay readable.");
        }
    }
    Ok(())
}

fn text_gap_too_small(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    other: &crate::browse::SceneItem,
) -> bool {
    let gap = 0.018;
    let apart_x = x + width + gap <= other.x || other.x + other.width + gap <= x;
    let apart_y = y + height + gap <= other.y || other.y + other.height + gap <= y;
    !apart_x && !apart_y
}

fn article_height(width: f32) -> f32 {
    (width * 0.48).clamp(0.20, 0.42)
}

fn check_place(x: f32, y: f32, width: f32, placed: &[crate::browse::Article]) -> anyhow::Result<()> {
    if width < 0.18 {
        anyhow::bail!("Grok placed an item outside the play area.");
    }
    check_visible(x, y, width, article_height(width))?;
    if x < crate::browse::PLAY_LEFT
        || y < crate::browse::PLAY_TOP
        || x + width > crate::browse::PLAY_RIGHT
        || y + article_height(width) > crate::browse::PLAY_BOTTOM
    {
        anyhow::bail!("Grok placed an item outside the play area.");
    }
    for other in placed {
        let overlap_x = x < other.x + other.width && other.x < x + width;
        let overlap_y = y < other.y + article_height(other.width) && other.y < y + article_height(width);
        if overlap_x && overlap_y {
            anyhow::bail!("Grok placed items too close together.");
        }
    }
    Ok(())
}

fn extract_json(raw: &str) -> anyhow::Result<String> {
    let start = raw.find('{').ok_or_else(|| anyhow::anyhow!("Grok did not return a layout."))?;
    let end = raw.rfind('}').ok_or_else(|| anyhow::anyhow!("Grok did not return a layout."))?;
    Ok(raw[start..=end].to_string())
}

fn settings_list() -> String {
    let mic = current_mic_label();
    let voice = current_voice_label();
    let integrations = crate::settings::integration_names();
    format!("Microphone: {mic}\nVoice: {voice}\nIntegrations: {integrations}")
}

fn integration_change_reply(
    before: &[crate::settings::Integration],
    after: &[crate::settings::Integration],
    agent_error: Option<String>,
) -> String {
    let before_names: Vec<&str> = before.iter().map(|item| item.name.as_str()).collect();
    let after_names: Vec<&str> = after.iter().map(|item| item.name.as_str()).collect();
    let added: Vec<&str> = after_names
        .iter()
        .copied()
        .filter(|name| !before_names.iter().any(|old| old.eq_ignore_ascii_case(name)))
        .collect();
    let removed: Vec<&str> = before_names
        .iter()
        .copied()
        .filter(|name| !after_names.iter().any(|new| new.eq_ignore_ascii_case(name)))
        .collect();
    if !added.is_empty() {
        return format!("Added {}.", added.join(", "));
    }
    if !removed.is_empty() {
        return format!("Removed {}.", removed.join(", "));
    }
    if before != after {
        return format!("Integrations are now {}.", crate::settings::integration_names());
    }
    if let Some(err) = agent_error {
        return format!("I could not change integrations. {err}");
    }
    "I could not add that integration.".into()
}

fn current_mic_label() -> String {
    let sources = crate::mic::capture_sources().unwrap_or_default();
    let chosen = crate::mic::chosen_name();
    sources
        .iter()
        .find(|source| chosen.as_deref() == Some(source.name.as_str()))
        .or_else(|| sources.iter().find(|source| !source.name.contains("monitor")))
        .map(|source| short_label(&source.label))
        .unwrap_or_else(|| "none".into())
}

fn current_voice_label() -> String {
    let chosen = std::fs::read_to_string(crate::paths::runtime_dir().join("voice-choice"))
        .unwrap_or_else(|_| crate::name::VOICE.to_string());
    voice_name(chosen.trim())
}

fn voice_name(id: &str) -> String {
    match id {
        "af_heart" | "heart" => "Heart".into(),
        other => other.to_string(),
    }
}

fn short_label(label: &str) -> String {
    label
        .replace("Analog Stereo", "Analog")
        .split(" Controller ")
        .last()
        .unwrap_or(label)
        .trim()
        .to_string()
}

fn split_change(line: &str) -> Option<(String, String)> {
    let cleaned = line
        .trim()
        .trim_start_matches("please ")
        .trim_start_matches("change ");
    let (from, to) = cleaned.split_once(" to ")?;
    let from = from.trim().trim_start_matches("the ").trim_start_matches("my ");
    let to = to.trim();
    if from.is_empty() || to.is_empty() {
        None
    } else {
        Some((from.to_string(), to.to_string()))
    }
}

fn apply_mic_change(wanted: &str) -> Result<String, String> {
    let sources = crate::mic::capture_sources().map_err(|err| err.to_string())?;
    let found = sources.iter().find(|source| {
        let label = source.label.to_ascii_lowercase();
        let short = short_label(&source.label).to_ascii_lowercase();
        label.contains(wanted) || short.contains(wanted) || wanted.contains(&short)
    });
    let Some(source) = found else {
        return Err(format!("No microphone matches {wanted}."));
    };
    crate::mic::choose(&source.name).map_err(|err| err.to_string())?;
    Ok(format!("Microphone is {}.", short_label(&source.label)))
}

fn apply_voice_change(wanted: &str) -> Result<String, String> {
    let id = if wanted.contains("heart") {
        "af_heart"
    } else {
        wanted
    };
    let pack = crate::paths::model_dir().join(format!("kokoro/voices/{id}.bin"));
    if !pack.exists() {
        return Err(format!("Voice {wanted} is not installed."));
    }
    std::fs::create_dir_all(crate::paths::runtime_dir()).map_err(|err| err.to_string())?;
    std::fs::write(crate::paths::runtime_dir().join("voice-choice"), id)
        .map_err(|err| err.to_string())?;
    Ok(format!("Voice is {}.", voice_name(id)))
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
    fn news_collection_does_not_refuse_and_shows_article_text() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|err| err.into_inner());
        unsafe {
            std::env::set_var("OLU_SILENT", "1");
        }
        let session = Session::new(crate::theme::Theme::load());
        let reply = session.hear("Collect the news from news.com.au.");
        let shown = session
            .view()
            .articles
            .iter()
            .map(|card| card.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        unsafe {
            std::env::remove_var("OLU_SILENT");
        }
        assert!(
            !crate::browse::looks_like_refusal(&reply),
            "Olu refused the news request: {reply}"
        );
        assert!(
            !crate::browse::looks_like_refusal(&shown),
            "the reading area showed a refusal: {shown}"
        );
        assert!(
            session.view().articles.len() >= 3 && shown.len() > 80,
            "news collection returned no article text: {shown}"
        );
        let mut cells = std::collections::HashSet::new();
        for article in session.view().articles {
            assert!(article.y >= crate::browse::PLAY_TOP, "article was placed against the top");
            assert!(article.x >= crate::browse::PLAY_LEFT && article.x + article.width <= crate::browse::PLAY_RIGHT);
            assert!(cells.insert(format!("{:.2},{:.2}", article.x, article.y)), "two articles share a place");
        }
    }

    #[test]
    fn change_my_settings_lists_choices_and_accepts_a_change() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|err| err.into_inner());
        unsafe {
            std::env::set_var("OLU_SILENT", "1");
        }
        let choice_path = crate::paths::runtime_dir().join("mic-choice");
        let previous = std::fs::read_to_string(&choice_path).ok();
        let session = Session::new(crate::theme::Theme::load());
        let prompt = session.hear("change my settings");
        assert_eq!(prompt, "Which setting?");
        let list = session.view().text.clone();
        assert!(list.contains("Microphone:"), "settings list missing microphone: {list}");
        assert!(list.contains("Voice:"), "settings list missing voice: {list}");
        assert!(
            list.contains("Integrations:"),
            "settings list missing integrations: {list}"
        );
        let mic = list
            .lines()
            .find(|line| line.starts_with("Microphone:"))
            .unwrap()
            .trim_start_matches("Microphone:")
            .trim()
            .to_string();
        assert_ne!(mic, "none", "no microphone was available to change");
        let changed = session.hear(&format!("change microphone to {mic}"));
        let stored = std::fs::read_to_string(&choice_path).unwrap_or_default();
        // A test must not leave the live microphone on Analog.
        match &previous {
            Some(previous) => {
                let _ = std::fs::write(&choice_path, previous);
            }
            None => {
                let _ = std::fs::remove_file(&choice_path);
            }
        }
        unsafe {
            std::env::remove_var("OLU_SILENT");
        }
        assert!(
            changed.to_ascii_lowercase().contains("microphone"),
            "setting change did not apply: {changed}"
        );
        assert!(!stored.trim().is_empty(), "microphone choice was not saved");
        assert_eq!(
            std::fs::read_to_string(&choice_path).ok(),
            previous,
            "settings test left the microphone choice changed"
        );
    }

    #[test]
    fn a_chart_label_may_sit_on_the_chart_and_text_keeps_a_gap() {
        let chart = super::parse_scene(
            r#"{"items":[
                {"kind":"image","image":"<svg xmlns='http://www.w3.org/2000/svg' width='40' height='20'><rect width='40' height='20' fill='#d6b779'/></svg>","col":0,"row":0,"col_span":12,"row_span":6},
                {"kind":"text","text":"March","col":4,"row":2,"col_span":2,"row_span":1},
                {"kind":"shape","shape":"rect","motion":"pulse","col":6,"row":1,"col_span":1,"row_span":4}
            ]}"#,
        )
        .expect("chart label may overlap the chart");
        assert_eq!(chart.len(), 3);
        assert_eq!(chart[2].motion, "pulse");
        let spaced = super::parse_scene(
            r#"{"items":[
                {"kind":"text","text":"Monday","col":2,"row":0,"col_span":3,"row_span":1},
                {"kind":"text","text":"Tuesday","col":2,"row":2,"col_span":3,"row_span":1}
            ]}"#,
        );
        assert!(spaced.is_ok(), "spaced text should place: {spaced:?}");
        let tight = super::parse_scene(
            r#"{"items":[
                {"kind":"text","text":"Monday","col":2,"row":0,"col_span":3,"row_span":1},
                {"kind":"text","text":"Tuesday","col":2,"row":1,"col_span":3,"row_span":1}
            ]}"#,
        );
        assert!(tight.is_err(), "touching text should be refused");
    }

    #[test]
    fn local_photo_stack_stays_large_and_offset() {
        let photos = vec![
            "/tmp/a.jpg".into(),
            "/tmp/b.jpg".into(),
            "/tmp/c.jpg".into(),
            "/tmp/d.jpg".into(),
            "/tmp/e.jpg".into(),
        ];
        let scene = super::parse_photos(&super::photo_paths_json(&photos), &photos)
            .expect("local photo stack");
        assert_eq!(scene.len(), 5);
        let (canvas_x, _, canvas_w, canvas_h) = crate::browse::media_canvas();
        let mut places = std::collections::HashSet::new();
        let mut left = f32::MAX;
        let mut right = f32::MIN;
        for item in &scene {
            assert!(
                item.height > canvas_h * 0.85 || item.width > canvas_w * 0.85,
                "photo left too much empty desktop: {}x{}",
                item.width,
                item.height
            );
            assert!(crate::browse::piece_is_clear(item.x, item.y, item.width, item.height));
            places.insert(format!("{:.3},{:.3}", item.x, item.y));
            left = left.min(item.x);
            right = right.max(item.x + item.width);
        }
        assert!(places.len() >= 3, "photo stack collapsed onto one place: {places:?}");
        assert!(left <= canvas_x + 0.02, "stack did not start at the open left edge: {left}");
        assert!(right >= canvas_x + canvas_w - 0.02, "stack did not reach the open right edge: {right}");
    }

    #[test]
    fn mic_level_and_unplugged_state_are_visible() {
        let meter = crate::paths::runtime_dir().join("mic-level");
        let previous = std::fs::read_to_string(&meter).ok();
        let session = Session::new(crate::theme::Theme::load());
        // The live meter owns this file. Drive the same file the view reads.
        std::fs::write(&meter, "0 0").unwrap();
        assert!(session.view().mic_missing);
        std::fs::write(&meter, "1 0.42").unwrap();
        let live = session.view();
        assert!(live.mic_live);
        assert!(!live.mic_missing);
        assert!((live.mic_level - 0.42).abs() < 0.01);
        std::fs::write(&meter, "0 0").unwrap();
        let gone = session.view();
        assert!(!gone.mic_live);
        assert!(gone.mic_missing);
        assert_eq!(gone.mic_level, 0.0);
        if let Some(previous) = previous {
            let _ = std::fs::write(&meter, previous);
        }
    }
}
