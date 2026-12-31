use crate::paths;
use std::fs;

#[derive(Debug, Clone)]
pub struct Theme {
    pub background: String,
    pub panel: String,
    pub accent: String,
    pub foreground: String,
}

impl Theme {
    pub fn load() -> Self {
        let text = fs::read_to_string(paths::theme_colors()).unwrap_or_default();
        Self {
            background: color(&text, "background").unwrap_or_else(|| "#131918".into()),
            panel: color(&text, "lighter_background").unwrap_or_else(|| "#202927".into()),
            accent: color(&text, "accent").unwrap_or_else(|| "#d6b779".into()),
            foreground: color(&text, "foreground").unwrap_or_else(|| "#ddd6bf".into()),
        }
    }
}

fn color(text: &str, key: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        if name.trim() != key {
            continue;
        }
        let value = value.split('#').nth(1)?;
        let hex: String = value.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
        if hex.len() == 6 {
            return Some(format!("#{hex}"));
        }
    }
    None
}
