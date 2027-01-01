#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    Stop,
    Clear,
    Close,
    Hotkeys,
    Settings,
    Integration(String),
    UseIntegration(String),
    TakeNote,
    SeeNotes(String),
    Browse(String),
    Scene(String),
    Video(String),
    Photos(String),
    NextPhoto,
    Pause,
    Resume,
    Skip,
    Fullscreen,
    Password,
    Code,
    Talk(String),
}

pub fn parse(text: &str) -> Intent {
    let cleaned = normalize(text);
    match cleaned.as_str() {
        "stop" | "olu stop" | "please stop" | "stop playback" | "stop the video" | "stop video" => {
            Intent::Stop
        }
        "pause" | "pause playback" | "pause the video" | "pause video" => Intent::Pause,
        "resume" | "continue" | "play" | "resume playback" | "play the video" | "press play"
        | "hit play" | "start the video" => Intent::Resume,
        "skip" | "skip ahead" | "skip forward" | "skip the video" | "press skip" => Intent::Skip,
        "fullscreen" | "full screen" | "play fullscreen" | "play full screen"
        | "play it fullscreen" | "play it full screen" => Intent::Fullscreen,
        "clear" | "olu clear" | "please clear" => Intent::Clear,
        "next" | "next photo" | "show the next photo" => Intent::NextPhoto,
        "close" | "olu close" | "please close" => Intent::Close,
        "hotkeys" | "olu hotkeys" | "what are the hotkeys" | "show hotkeys" => Intent::Hotkeys,
        "olu settings" | "settings" | "marvis settings" | "change my settings"
        | "change settings" | "olu change my settings" => Intent::Settings,
        "take notes" | "take a note" | "olu take notes" => Intent::TakeNote,
        "see notes" | "show notes" | "olu see notes" => Intent::SeeNotes(String::new()),
        "sudo" | "password" => Intent::Password,
        "code" | "coding" => Intent::Code,
        other if wants_integration_change(other) => Intent::Integration(text.trim().to_string()),
        other if wants_integration_use(other) => Intent::UseIntegration(text.trim().to_string()),
        other if wants_fullscreen(other) => Intent::Fullscreen,
        other if wants_photos(other) && !wants_written_piece(other) => {
            Intent::Photos(text.trim().to_string())
        }
        other if wants_video(other) => Intent::Video(text.trim().to_string()),
        other if wants_display(other) => Intent::Scene(text.trim().to_string()),
        other if other.starts_with("browse ") || crate::browse::wants_collection(other) => {
            Intent::Browse(text.trim().to_string())
        }
        other if other.starts_with("see notes ") => {
            Intent::SeeNotes(other.trim_start_matches("see notes ").to_string())
        }
        _ => Intent::Talk(text.trim().to_string()),
    }
}

/// A request to add or change an integration in Olu settings.
/// The subject is not a fixed app list.
fn wants_integration_change(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let mentions = lower.contains("integration")
        || lower.contains("mcp server")
        || lower.contains("mcp servers");
    if !mentions {
        return false;
    }
    [
        "add ",
        "install ",
        "enable ",
        "remove ",
        "disable ",
        "delete ",
        "change ",
        "set up ",
        "setup ",
    ]
    .iter()
    .any(|verb| lower.contains(verb) || lower.starts_with(verb.trim()))
}

/// A request to use an added integration. Mail is a request, not a built-in client.
fn wants_integration_use(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let words: Vec<&str> = lower
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    if words.iter().any(|word| matches!(*word, "mail" | "email" | "inbox")) {
        return true;
    }
    crate::settings::integrations().iter().any(|item| {
        let name = item.name.trim().to_ascii_lowercase();
        !name.is_empty() && lower.contains(&name)
    })
}

fn wants_fullscreen(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("fullscreen") || lower.contains("full screen")
}

fn wants_photos(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let asks = lower.contains("photo") || lower.contains("picture");
    let mine = lower.contains("my ")
        || lower.contains("last photo")
        || lower.contains("last picture")
        || lower.contains("recent photo")
        || lower.contains("recent picture");
    asks && mine
}

fn wants_written_piece(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("create")
        || lower.contains("write")
        || lower.contains("document")
        || lower.contains("draft")
}

fn wants_video(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    (lower.contains("video")
        && (lower.contains("play")
            || lower.contains("show")
            || lower.contains("pull")
            || lower.contains("watch")))
        || (lower.contains("youtube")
            && (lower.contains("play")
                || lower.contains("show")
                || lower.contains("pull")
                || lower.contains("watch")
                || lower.contains("video")))
}

/// A request to put something on the playground. The subject is not limited.
fn wants_display(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let words: Vec<&str> = lower.split_whitespace().collect();
    let starts = words.first().copied().unwrap_or("");
    matches!(starts, "show" | "display" | "draw" | "paint" | "write" | "draft" | "compose")
        || lower.starts_with("put ")
        || lower.contains(" on the screen")
        || lower.contains(" on screen")
        || lower.contains("weather")
        || lower.contains("forecast")
        || lower.contains("diagram")
        || lower.contains("chart")
        || lower.contains("create")
        || lower.contains("write ")
        || lower.contains("document")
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
        assert_eq!(parse("pause"), Intent::Pause);
        assert_eq!(parse("stop playback"), Intent::Stop);
        assert_eq!(parse("play a video"), Intent::Video("play a video".into()));
        assert_eq!(
            parse("pull me a wedding video of YouTube"),
            Intent::Video("pull me a wedding video of YouTube".into())
        );
        assert_eq!(parse("fullscreen"), Intent::Fullscreen);
        assert_eq!(parse("full screen"), Intent::Fullscreen);
        assert_eq!(parse("full screen the YouTube"), Intent::Fullscreen);
        assert_eq!(parse("fullscreen the photo"), Intent::Fullscreen);
        assert_eq!(parse("press play"), Intent::Resume);
        assert_eq!(parse("skip"), Intent::Skip);
        assert_eq!(parse("skip ahead"), Intent::Skip);
        assert_eq!(
            parse("show me my last photos"),
            Intent::Photos("show me my last photos".into())
        );
        assert!(matches!(parse("draw a picture of a cat"), Intent::Scene(_)));
        assert_eq!(parse("next"), Intent::NextPhoto);
        assert_eq!(parse(" clear "), Intent::Clear);
        assert_eq!(parse("close"), Intent::Close);
        assert!(matches!(parse("tell me a joke"), Intent::Talk(_)));
        assert!(matches!(parse("how are you"), Intent::Talk(_)));
        assert_eq!(parse("change my settings"), Intent::Settings);
        assert_eq!(
            parse("add the mail integration"),
            Intent::Integration("add the mail integration".into())
        );
        assert_eq!(
            parse("Add the document integration."),
            Intent::Integration("Add the document integration.".into())
        );
        assert_eq!(
            parse("check email"),
            Intent::UseIntegration("check email".into())
        );
        assert_eq!(
            parse("read my mail"),
            Intent::UseIntegration("read my mail".into())
        );
        assert!(matches!(parse("tell me a joke"), Intent::Talk(_)));
        assert!(matches!(
            parse("collect the news from news.com.au"),
            Intent::Browse(_)
        ));
        assert!(matches!(parse("what's the weather"), Intent::Scene(_)));
        assert!(matches!(
            parse("show a diagram of statistics"),
            Intent::Scene(_)
        ));
        assert!(matches!(parse("draw a map of the coast"), Intent::Scene(_)));
        assert!(matches!(
            parse("show the recipe steps"),
            Intent::Scene(_)
        ));
        assert!(matches!(
            parse("make a diagram of rainfall"),
            Intent::Scene(_)
        ));
        assert!(matches!(
            parse("hey I want you to create me a letter"),
            Intent::Scene(_)
        ));
        assert!(matches!(
            parse("create me a letter and put this photo in the document"),
            Intent::Scene(_)
        ));
        assert!(matches!(parse("tell me a joke"), Intent::Talk(_)));
    }
}
