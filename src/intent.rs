#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    Stop,
    Clear,
    Close,
    Hotkeys,
    Talk(String),
}

pub fn parse(text: &str) -> Intent {
    let cleaned = normalize(text);
    match cleaned.as_str() {
        "stop" | "olu stop" | "please stop" => Intent::Stop,
        "clear" | "olu clear" | "please clear" => Intent::Clear,
        "close" | "olu close" | "please close" => Intent::Close,
        "hotkeys" | "olu hotkeys" | "what are the hotkeys" | "show hotkeys" => Intent::Hotkeys,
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
    }
}
