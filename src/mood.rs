/// Kit animation for a mood the model named. The model does not choose the drawing.
pub fn animation_for(mood: &str) -> Option<&'static str> {
    let name = normalize(mood);
    if name.is_empty() {
        return None;
    }
    Some(match name.as_str() {
        "logo" => "logo",
        "idle" | "calm" | "neutral" => "idle",
        "thinking" | "thoughtful" => "thinking",
        "thinking dots" | "thinking-dots" => "thinking-dots",
        "download" => "download",
        "download falling" | "download-falling" => "download-falling",
        "upload" => "upload",
        "upload rising" | "upload-rising" => "upload-rising",
        "working" | "busy" => "working",
        "success" | "done" | "finished" => "success",
        "warning" | "careful" => "warning",
        "low battery" | "low-battery" | "tired" => "low-battery",
        "sleeping" | "sleep" | "sleepy" => "sleeping",
        "typing" => "typing",
        "listening" => "listening",
        "laughing" | "laugh" | "joke" | "happy joke" | "funny" | "haha" => "laughing",
        "excited" | "happy" => "excited",
        "love" | "glad" | "thank" | "thanks" | "grateful" => "love",
        "wink" => "wink",
        "shy" => "shy",
        "confused" => "confused",
        "skeptical" | "doubt" | "unsure" => "skeptical",
        "sad" | "sorry" => "sad",
        "crying" | "cry" => "crying",
        "angry" | "mad" => "angry",
        "sudo" | "password" => "sudo",
        "peek" => "peek",
        "party" | "celebrate" => "party",
        "tiling" => "tiling",
        "mind blown" | "mind-blown" | "amazed" | "wow" => "mind-blown",
        _ => return None,
    })
}

/// Split a model reply into the words to speak and the mood it named.
pub fn split_reply(reply: &str) -> (String, Option<&'static str>) {
    let mut spoken = Vec::new();
    let mut mood = None;
    for line in reply.lines() {
        let trimmed = line.trim();
        if let Some(named) = mood_line(trimmed) {
            mood = animation_for(named);
            continue;
        }
        if !trimmed.is_empty() {
            spoken.push(trimmed);
        }
    }
    (spoken.join(" "), mood)
}

fn mood_line(line: &str) -> Option<&str> {
    let lower = line.to_ascii_lowercase();
    let rest = lower.strip_prefix("mood:")?;
    let start = line.len() - rest.len();
    Some(line[start..].trim())
}

fn normalize(mood: &str) -> String {
    mood.trim()
        .trim_matches(|ch: char| !ch.is_ascii_alphanumeric() && ch != '-' && ch != ' ')
        .to_ascii_lowercase()
        .replace('_', " ")
}
