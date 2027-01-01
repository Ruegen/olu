use anyhow::{Context, Result};
use std::process::{Command, Stdio};

/// Play a video the request actually named. Do not substitute a sample clip.
pub fn named_video(request: &str) -> Result<String> {
    for word in request.split_whitespace() {
        let cleaned = word.trim_matches(|ch: char| "\"'.,".contains(ch));
        if cleaned.starts_with("http://") || cleaned.starts_with("https://") {
            return Ok(cleaned.to_string());
        }
        let path = std::path::Path::new(cleaned);
        if path.is_file() {
            return Ok(path.display().to_string());
        }
    }
    anyhow::bail!("No video file or address was named.")
}

pub fn wants_youtube(request: &str) -> bool {
    request.to_ascii_lowercase().contains("youtube")
}

/// Find a YouTube video and return the official embed address. The video file is not downloaded.
pub fn youtube_embed(request: &str, muted: bool) -> Result<String> {
    let id = match video_id_in(request) {
        Some(id) => id,
        None => find_youtube_id(request)?,
    };
    confirm_embeddable(&id)?;
    Ok(embed_url(&id, muted))
}

pub fn embed_url(id: &str, muted: bool) -> String {
    let mute = if muted { 1 } else { 0 };
    format!(
        "https://www.youtube.com/embed/{id}?autoplay=1&mute={mute}&rel=0&playsinline=1&enablejsapi=1&controls=0&iv_load_policy=3&fs=0&origin=https://olu.local"
    )
}

pub fn video_id_in(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    for marker in [
        "youtube.com/embed/",
        "youtube.com/shorts/",
        "youtube.com/watch?v=",
        "youtu.be/",
        "youtube.com/v/",
    ] {
        if let Some(at) = lower.find(marker) {
            let rest = &text[at + marker.len()..];
            let id: String = rest
                .chars()
                .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_' || *ch == '-')
                .collect();
            if is_video_id(&id) {
                return Some(id);
            }
        }
    }
    None
}

fn find_youtube_id(request: &str) -> Result<String> {
    if let Ok(fixed) = std::env::var("OLU_TEST_YOUTUBE") {
        let id = video_id_in(&fixed).or_else(|| {
            let trimmed = fixed.trim().to_string();
            is_video_id(&trimmed).then_some(trimmed)
        });
        return id.ok_or_else(|| anyhow::anyhow!("The test YouTube video id is not valid."));
    }
    search_youtube_id(request)
}

fn id_from_search_reply(raw: &str) -> Option<String> {
    if let Some(id) = video_id_in(raw) {
        return Some(id);
    }
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    let parsed: serde_json::Value = serde_json::from_str(&raw[start..=end]).ok()?;
    if let Some(id) = parsed["id"].as_str() {
        if is_video_id(id) {
            return Some(id.to_string());
        }
    }
    parsed["url"].as_str().and_then(video_id_in)
}

/// Ask yt-dlp for one YouTube result. The video file is not downloaded.
fn search_youtube_id(request: &str) -> Result<String> {
    let query = format!("ytsearch1:{}", request.trim());
    let out = Command::new("yt-dlp")
        .args(["--skip-download", "--no-warnings", "--print", "id", &query])
        .stdin(Stdio::null())
        .output()
        .context("search YouTube")?;
    if !out.status.success() {
        anyhow::bail!("No YouTube video was found.");
    }
    let id = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if is_video_id(&id) {
        Ok(id)
    } else {
        anyhow::bail!("No YouTube video was found.");
    }
}

fn confirm_embeddable(id: &str) -> Result<()> {
    let url = format!("https://www.youtube.com/oembed?url=https://www.youtube.com/watch?v={id}&format=json");
    let out = Command::new("curl")
        .args(["-fsSL", "--max-time", "20", &url])
        .stdin(Stdio::null())
        .output()
        .context("youtube oembed")?;
    if !out.status.success() {
        anyhow::bail!("That YouTube video cannot be played here.");
    }
    let parsed: serde_json::Value =
        serde_json::from_slice(&out.stdout).context("youtube oembed json")?;
    if parsed["type"].as_str() != Some("video") {
        anyhow::bail!("That YouTube video cannot be played here.");
    }
    let html = parsed["html"].as_str().unwrap_or("");
    if !html.contains("/embed/") {
        anyhow::bail!("That YouTube video cannot be played here.");
    }
    Ok(())
}

fn is_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
}

#[cfg(test)]
mod tests {
    use super::{embed_url, video_id_in, wants_youtube};

    #[test]
    fn youtube_requests_are_recognized() {
        assert!(wants_youtube("pull me a wedding video of YouTube"));
        assert!(!wants_youtube("play a video"));
    }

    #[test]
    fn official_embed_address_is_used() {
        let url = embed_url("M7lc1UVf-VE", true);
        assert!(url.starts_with("https://www.youtube.com/embed/M7lc1UVf-VE?"));
        assert!(url.contains("mute=1"));
        assert!(url.contains("origin=https://olu.local"));
        assert!(url.contains("controls=0"));
        assert!(!url.contains("watch?v="));
    }

    #[test]
    fn a_watch_link_yields_the_video_id() {
        assert_eq!(
            video_id_in("https://www.youtube.com/watch?v=M7lc1UVf-VE").as_deref(),
            Some("M7lc1UVf-VE")
        );
        assert_eq!(
            video_id_in("https://youtu.be/M7lc1UVf-VE").as_deref(),
            Some("M7lc1UVf-VE")
        );
    }
}
