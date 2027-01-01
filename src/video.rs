use anyhow::{Context, Result};
use std::process::{Command, Stdio};

const SAMPLE: &str = "https://interactive-examples.mdn.mozilla.net/media/cc0-videos/flower.mp4";

/// Download a short public video into the runtime folder. No player window is opened.
pub fn pull() -> Result<String> {
    let dir = crate::paths::runtime_dir().join("video");
    std::fs::create_dir_all(&dir).context("video folder")?;
    let path = dir.join("clip.mp4");
    let status = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "30",
            "-o",
            path.to_str().context("video path")?,
            SAMPLE,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("download video")?;
    if !status.success() || !path.exists() || path.metadata().map(|m| m.len()).unwrap_or(0) < 1000 {
        anyhow::bail!("The video could not be pulled.");
    }
    Ok(path.to_string_lossy().to_string())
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
    if let Ok(raw) = crate::grok::choose_youtube(request) {
        let _ = std::fs::write(crate::paths::runtime_dir().join("youtube.json"), &raw);
        if let Some(id) = id_from_search_reply(&raw) {
            return Ok(id);
        }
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

/// Public web search for a YouTube watch link. The video file is not downloaded.
fn search_youtube_id(request: &str) -> Result<String> {
    let query = format!("{} youtube video", request.trim());
    for (name, url) in [
        ("q", "https://lite.duckduckgo.com/lite/"),
        ("query", "https://www.startpage.com/sp/search"),
    ] {
        if let Ok(html) = fetch_search(url, name, &query) {
            let _ = std::fs::write(
                crate::paths::runtime_dir().join("youtube-search.html"),
                html.as_bytes(),
            );
            if let Some(id) = first_embeddable_id(&html) {
                return Ok(id);
            }
        }
    }
    anyhow::bail!("No YouTube video was found.");
}

fn fetch_search(url: &str, param: &str, query: &str) -> Result<String> {
    let out = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "20",
            "-A",
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
            "--get",
            "--data-urlencode",
            &format!("{param}={query}"),
            url,
        ])
        .stdin(Stdio::null())
        .output()
        .context("youtube search")?;
    if !out.status.success() {
        anyhow::bail!("search failed");
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn first_embeddable_id(html: &str) -> Option<String> {
    let mut seen = Vec::new();
    let mut rest = html;
    while let Some(id) = video_id_in(rest) {
        if !seen.iter().any(|found| found == &id) {
            seen.push(id.clone());
            if confirm_embeddable(&id).is_ok() {
                return Some(id);
            }
        }
        if let Some(at) = rest.find(&id) {
            rest = &rest[at + id.len()..];
        } else {
            break;
        }
        if seen.len() >= 6 {
            break;
        }
    }
    None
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
