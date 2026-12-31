pub fn mood_for_reply(text: &str) -> Option<&'static str> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("haha") || lower.contains("joke") || lower.contains("funny") {
        return Some("laughing");
    }
    if lower.contains("thank") || lower.contains("love") || lower.contains("glad") {
        return Some("love");
    }
    if lower.contains("sorry") && (lower.contains("lost") || lower.contains("gone")) {
        return Some("sad");
    }
    if lower.contains("done") || lower.contains("finished") {
        return Some("success");
    }
    None
}
