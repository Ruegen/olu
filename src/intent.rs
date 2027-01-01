#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    Stop,
    Clear,
    Close,
    Hotkeys,
    Settings,
    TakeNote,
    SeeNotes(String),
    Email,
    Browse(String),
    Password,
    Code,
    Talk(String),
}

pub fn parse(text: &str) -> Intent {
    let cleaned = normalize(text);
    match cleaned.as_str() {
        "stop" | "olu stop" | "please stop" => Intent::Stop,
        "clear" | "olu clear" | "please clear" => Intent::Clear,
        "close" | "olu close" | "please close" => Intent::Close,
        "hotkeys" | "olu hotkeys" | "what are the hotkeys" | "show hotkeys" => Intent::Hotkeys,
        "olu settings" | "settings" | "marvis settings" | "change my settings"
        | "change settings" | "olu change my settings" => Intent::Settings,
        "take notes" | "take a note" | "olu take notes" => Intent::TakeNote,
        "see notes" | "show notes" | "olu see notes" => Intent::SeeNotes(String::new()),
        "email" | "read email" | "check email" => Intent::Email,
        "sudo" | "password" => Intent::Password,
        "code" | "coding" => Intent::Code,
        other if other.starts_with("browse ") || crate::browse::wants_collection(other) => {
            Intent::Browse(text.trim().to_string())
        }
        other if other.starts_with("see notes ") => {
            Intent::SeeNotes(other.trim_start_matches("see notes ").to_string())
        }
        _ => Intent::Talk(text.trim().to_string()),
    }
}

fn normalize(text: &str) -> String {
    text.trim()
        .trim_matches(|c: char| !c.is_alphanumeric() && c != ' ')
        .to_ascii_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_and_clear_are_commands() {
        assert_eq!(parse("Stop."), Intent::Stop);
        assert_eq!(parse(" clear "), Intent::Clear);
        assert_eq!(parse("close"), Intent::Close);
        assert!(matches!(parse("tell me a joke"), Intent::Talk(_)));
        assert_eq!(parse("change my settings"), Intent::Settings);
        assert!(matches!(
            parse("collect the news from news.com.au"),
            Intent::Browse(_)
        ));
    }
}
