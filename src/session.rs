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
    pub background: String,
    pub accent: String,
    pub foreground: String,
}

pub struct Session {
    pub view: View,
    history: Vec<(String, String)>,
    player: Player,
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
                background: theme.background,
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
            Intent::Talk(line) => self.talk(&line),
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
                if let Some(reaction) = mood::mood_for_reply(&answer) {
                    self.view.reaction = reaction.into();
                }
                match crate::tts::speak_reply(&answer) {
                    Ok((samples, backend)) => {
                        self.view.voice_down = false;
                        let _ = std::fs::write(
                            crate::paths::runtime_dir().join("last-voice"),
                            backend,
                        );
                        if let Err(err) = self.player.play(&samples, 24_000) {
                            self.note_failure(&err.to_string());
                        }
                    }
                    Err(err) => self.note_failure(&err.to_string()),
                }
                answer
            }
            Err(err) => {
                self.view.mode = "confused".into();
                self.note_failure(&err.to_string());
                err.to_string()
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
