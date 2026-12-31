use crate::grok;
use crate::intent::{self, Intent};
use crate::mood;
use crate::name::{HOTKEY, NAME};
use crate::player::Player;
use crate::tts::VoiceEngine;
use serde::Serialize;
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
    pub background: String,
    pub panel: String,
    pub accent: String,
    pub foreground: String,
}

pub struct Session {
    pub view: View,
    history: Vec<(String, String)>,
    pub player: Player,
    #[allow(dead_code)]
    voice: Option<VoiceEngine>,
    last_failure: Option<String>,
    previous_workspace: Option<i64>,
}

impl Session {
    pub fn new(theme: crate::theme::Theme) -> Self {
        let voice = VoiceEngine::open().ok();
        let voice_down = false;
        Self {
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
                background: theme.background,
                panel: theme.panel,
                accent: theme.accent,
                foreground: theme.foreground,
            },
            history: Vec::new(),
            player: Player::new(),
            voice,
            last_failure: None,
            previous_workspace: crate::workspace::active_workspace().ok(),
        }
    }

    pub fn clear_password(&mut self) {
        self.view.password = false;
        self.view.mode = "idle".into();
    }

    pub fn greet(&mut self) {
        let line = format!("Hello. {} is ready.", crate::name::NAME);
        self.view.text = line.clone();
        self.speak_answer(&line);
        if !self.view.voice_down {
            let backend = std::fs::read_to_string(crate::paths::runtime_dir().join("last-voice"))
                .unwrap_or_default();
            let _ = std::fs::write(crate::paths::runtime_dir().join("greeted"), backend.trim());
            self.view.text.clear();
        }
    }

    fn speak_answer(&mut self, line: &str) {
        let spoken = match self.voice.as_ref() {
            Some(engine) => engine
                .speak(line)
                .map(|samples| (samples, engine.backend.clone())),
            None => crate::tts::speak_reply(line),
        };
        let spoken = match spoken {
            Ok(ready) => Ok(ready),
            Err(_) => crate::tts::speak_reply(line),
        };
        match spoken {
            Ok((samples, backend)) => {
                self.view.voice_down = false;
                let _ = std::fs::write(crate::paths::runtime_dir().join("last-voice"), &backend);
                if let Err(err) = self.player.play(&samples, 24_000) {
                    self.note_failure(&err.to_string());
                    self.view.voice_down = true;
                    self.view.text = "Voice is down.\nCheck the speakers, then say try again.".into();
                }
            }
            Err(err) => {
                self.note_failure(&err.to_string());
                self.view.voice_down = true;
                self.view.text = "Voice is down.\nCheck the speakers, then say try again.".into();
            }
        }
    }

    pub fn hear(&mut self, text: &str) -> String {
        match intent::parse(text) {
            Intent::Stop => {
                self.player.cut();
                self.view.mode = "listening".into();
                self.view.reaction.clear();
                "stopped".into()
            }
            Intent::Clear => {
                self.player.cut();
                self.history.clear();
                self.view.mode = "idle".into();
                self.view.reaction.clear();
                self.view.bouncing = false;
                self.view.password = false;
                self.view.text = if self.view.voice_down {
                    "Voice is down.\nCheck the speakers, then say try again.".into()
                } else {
                    String::new()
                };
                "cleared".into()
            }
            Intent::Close => {
                self.player.cut();
                if let Some(prev) = self.previous_workspace {
                    let _ = crate::workspace::focus(prev);
                }
                "closed".into()
            }
            Intent::Hotkeys => {
                self.view.text = format!("{NAME}\n{HOTKEY}\nLast desktop  Super+0");
                self.view.mode = "idle".into();
                self.view.text.clone()
            }
            Intent::Settings => {
                let browser = crate::defaults::browser();
                let email = crate::defaults::email();
                self.view.text = format!("Heart\nMichael\n{browser}\n{email}");
                "Would you like setting suggestions?".into()
            }
            Intent::TakeNote => {
                self.view.mode = "listening".into();
                self.view.text = "Note".into();
                let _ = std::fs::create_dir_all(crate::paths::runtime_dir());
                let _ = std::fs::write(crate::paths::runtime_dir().join("note-wait"), "1");
                "note".into()
            }
            Intent::SeeNotes(query) => {
                self.view.mode = "working".into();
                let hits = crate::notes::closest(&query).unwrap_or_default();
                self.view.text = if hits.is_empty() {
                    "No notes.".into()
                } else {
                    hits.join("\n")
                };
                self.view.text.clone()
            }
            Intent::Email => self.email(),
            Intent::Password => {
                self.view.password = true;
                self.view.mode = "sudo".into();
                "password".into()
            }
            Intent::Code => {
                self.view.mode = "working".into();
                self.view.text = "Working.".into();
                let reply = self.talk("Say only: I'm done.");
                self.view.text.clear();
                reply
            }
            Intent::Browse(query) => self.talk(&format!("Summarize this for reading aloud, briefly: {query}")),
            Intent::Talk(line) => {
                let waiting = crate::paths::runtime_dir().join("note-wait");
                if self.view.text == "Note" || waiting.exists() {
                    let _ = std::fs::remove_file(&waiting);
                    let _ = crate::notes::save(&line);
                    self.view.text = line.clone();
                    self.view.mode = "idle".into();
                    return "saved".into();
                }
                self.talk(&line)
            }
        }
    }

    fn talk(&mut self, line: &str) -> String {
        self.view.mode = "thinking".into();
        self.view.text.clear();
        match grok::reply(&self.history, line) {
            Ok(answer) => {
                self.history.push(("Person".into(), line.to_string()));
                self.history.push((NAME.into(), answer.clone()));
                self.view.mode = "idle".into();
                self.view.text = answer.clone();
                if let Some(reaction) = mood::mood_for_reply(&answer) {
                    self.view.reaction = reaction.into();
                }
                self.speak_answer(&answer);
                answer
            }
            Err(err) => {
                self.view.mode = "confused".into();
                self.note_failure(&err.to_string());
                err.to_string()
            }
        }
    }

    fn email(&mut self) -> String {
        self.view.mode = "working".into();
        let cli = "/home/ruegen/.local/share/omamail/bin/omamail";
        if !std::path::Path::new(cli).exists() {
            self.view.text = "Would you like to choose an email client?".into();
            return self.view.text.clone();
        }
        let out = std::process::Command::new(cli)
            .args(["list", "--json"])
            .output();
        match out {
            Ok(out) if out.status.success() => {
                let text = String::from_utf8_lossy(&out.stdout);
                self.view.text = text.chars().take(280).collect();
                let spoken = "Here is the mail.";
                let _ = crate::tts::speak_reply(spoken);
                self.view.mode = "idle".into();
                spoken.into()
            }
            _ => {
                self.view.text = "Would you like to choose an email client?".into();
                self.view.text.clone()
            }
        }
    }

    fn note_failure(&mut self, key: &str) {
        if self.last_failure.as_deref() == Some(key) {
            return;
        }
        self.last_failure = Some(key.to_string());
        if key == "voice" || self.voice.is_none() {
            self.view.voice_down = true;
            self.view.text = "Voice is down.\nCheck the speakers, then say try again.".into();
        }
    }
}

pub type Shared = Arc<Mutex<Session>>;
