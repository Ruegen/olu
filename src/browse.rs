use anyhow::{bail, Context, Result};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36";

/// Collect readable article text from a website with a headless browser.
/// A normal browser window is never opened.
pub fn collect(request: &str) -> Result<String> {
    Ok(collect_articles(request)?
        .into_iter()
        .map(|card| card.text)
        .collect::<Vec<_>>()
        .join("\n"))
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Article {
    pub text: String,
    pub image: String,
    pub image_side: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
}

/// One thing Grok chose to show in the play area. The kind is whatever Grok asks for.
#[derive(Debug, Clone, serde::Serialize)]
pub struct SceneItem {
    pub kind: String,
    pub text: String,
    pub image: String,
    pub shape: String,
    pub motion: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// The play area is the open screen below the top marks. Placement inside it is not fixed.
pub const PLAY_TOP: f32 = 0.14;
pub const PLAY_BOTTOM: f32 = 0.92;
pub const PLAY_LEFT: f32 = 0.04;
pub const PLAY_RIGHT: f32 = 0.96;
pub const PLAY_GAP: f32 = 0.04;

/// One short piece of article text per card, so the desktop can space them apart.
pub fn collect_articles(request: &str) -> Result<Vec<Article>> {
    let url = page_url(request);
    let home = dump_dom(&url)?;
    if access_denied(&home) {
        bail!("The website refused the headless browser.");
    }
    let headlines = headlines(&home, &url);
    if headlines.is_empty() {
        bail!("No articles were found on {url}.");
    }
    let mut pictured = Vec::new();
    let mut plain = Vec::new();
    for (text, _) in headlines {
        let text: String = text.chars().take(160).collect();
        if let Some(src) = image_for(&home, &text) {
            pictured.push((text, src));
        } else {
            plain.push(text);
        }
    }
    let mut cards = Vec::new();
    for (index, (text, src)) in pictured.into_iter().take(8).enumerate() {
        let image = save_image(&src, index).unwrap_or_default();
        cards.push(Article {
            text,
            image,
            image_side: String::new(),
            x: 0.0,
            y: 0.0,
            width: 0.0,
        });
    }
    for text in plain {
        if cards.len() >= 8 {
            break;
        }
        cards.push(Article {
            text,
            image: String::new(),
            image_side: String::new(),
            x: 0.0,
            y: 0.0,
            width: 0.0,
        });
    }
    let text = cards
        .iter()
        .map(|card| card.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    if text.trim().len() < 40 {
        bail!("The website returned no article text.");
    }
    Ok(cards)
}

pub fn wants_collection(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("news.com.au")
        || lower.contains("collect")
            && (lower.contains("news") || lower.contains("website") || lower.contains("article"))
        || lower.starts_with("browse ")
        || lower.contains("browse the web")
        || lower.contains("from a website")
        || lower.contains("news from")
}

fn page_url(request: &str) -> String {
    let lower = request.to_ascii_lowercase();
    if let Some(start) = lower.find("http://").or_else(|| lower.find("https://")) {
        let rest = request[start..].split_whitespace().next().unwrap_or(request);
        return rest.trim_matches(|ch: char| !ch.is_ascii_alphanumeric() && ch != '/' && ch != ':' && ch != '.' && ch != '-').to_string();
    }
    if let Some(start) = lower.find("news.com.au") {
        let _ = start;
        return "https://www.news.com.au/".into();
    }
    if let Some(host) = lower.split_whitespace().find(|word| word.contains('.') && !word.contains(' ')) {
        let host = host.trim_matches(|ch: char| !ch.is_ascii_alphanumeric() && ch != '.' && ch != '-');
        if host.contains('.') {
            return format!("https://{host}/");
        }
    }
    "https://www.news.com.au/".into()
}

fn dump_dom(url: &str) -> Result<String> {
    let profile = crate::paths::runtime_dir().join("chromium-headless");
    std::fs::create_dir_all(&profile)?;
    let dump = crate::paths::runtime_dir().join("browse-dom.html");
    let log = std::fs::File::create(&dump).context("create headless dump")?;
    let mut child = Command::new("chromium")
        .args([
            "--headless=new",
            "--disable-gpu",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--virtual-time-budget=12000",
            &format!("--user-agent={USER_AGENT}"),
            &format!("--user-data-dir={}", profile.display()),
            "--dump-dom",
            url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::null())
        .spawn()
        .context("start headless chromium")?;
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            let html = std::fs::read_to_string(&dump).unwrap_or_default();
            if !status.success() && html.trim().is_empty() {
                bail!("Headless browser failed for {url}");
            }
            return Ok(html);
        }
        if started.elapsed() > Duration::from_secs(25) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Headless browser timed out for {url}");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn access_denied(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    lower.contains("access denied") && html.len() < 2000
}

fn headlines(html: &str, base: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let lower = html.to_ascii_lowercase();
    let mut cursor = 0;
    while let Some(rel) = lower[cursor..].find("<a ") {
        let start = cursor + rel;
        let Some(tag_end) = lower[start..].find('>') else { break };
        let tag = &html[start..start + tag_end];
        let Some(close) = lower[start + tag_end..].find("</a>") else {
            cursor = start + tag_end + 1;
            continue;
        };
        let inner = &html[start + tag_end + 1..start + tag_end + close];
        let text = visible_text(inner);
        let href = attr(tag, "href").unwrap_or_default();
        cursor = start + tag_end + close + 4;
        if text.len() < 28 || href.is_empty() {
            continue;
        }
        let absolute = absolutize(base, &href);
        if !absolute.contains("news.com.au") && !absolute.starts_with(base) {
            continue;
        }
        let key = text.to_ascii_lowercase();
        if !seen.insert(key) {
            continue;
        }
        found.push((text, absolute));
        if found.len() >= 12 {
            break;
        }
    }
    found
}

fn image_for(html: &str, headline: &str) -> Option<String> {
    let needle = headline.chars().take(28).collect::<String>().to_ascii_lowercase();
    let lower = html.to_ascii_lowercase();
    let mut cursor = 0;
    while let Some(rel) = lower[cursor..].find("<img") {
        let start = cursor + rel;
        let Some(end) = lower[start..].find('>') else { break };
        let tag = &html[start..start + end];
        cursor = start + end + 1;
        let alt = attr(tag, "alt").unwrap_or_default().to_ascii_lowercase();
        if alt.is_empty() || !alt.contains(&needle) && !needle.contains(&alt) {
            continue;
        }
        let src = attr(tag, "src").unwrap_or_default();
        if src.starts_with("http") && !src.contains("logo") {
            return Some(src);
        }
    }
    None
}

fn save_image(url: &str, index: usize) -> Option<String> {
    let dir = crate::paths::runtime_dir().join("article-images");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!("article-{index}.jpg"));
    let status = Command::new("curl")
        .args([
            "-fsSL",
            "-A",
            USER_AGENT,
            "--max-time",
            "8",
            "-o",
            path.to_str()?,
            url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()?;
    if status.success() && path.metadata().ok()?.len() > 1000 {
        Some(path.display().to_string())
    } else {
        None
    }
}

fn first_paragraph(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut cursor = 0;
    while let Some(rel) = lower[cursor..].find("<p") {
        let start = cursor + rel;
        let Some(tag_end) = lower[start..].find('>') else { break };
        let Some(close) = lower[start + tag_end..].find("</p>") else { break };
        let text = visible_text(&html[start + tag_end + 1..start + tag_end + close]);
        cursor = start + tag_end + close + 4;
        let lower_text = text.to_ascii_lowercase();
        if text.len() >= 80
            && !lower_text.contains("sign up")
            && !lower_text.contains("breaking news")
            && !lower_text.contains("my account")
        {
            return Some(text.chars().take(280).collect());
        }
    }
    None
}

fn visible_text(html: &str) -> String {
    let mut text = String::new();
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => text.push(ch),
            _ => {}
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let key = format!("{name}=");
    let start = lower.find(&key)? + key.len();
    let rest = tag[start..].trim_start();
    let quote = rest.chars().next()?;
    if quote == '"' || quote == '\'' {
        let body = &rest[1..];
        let end = body.find(quote)?;
        Some(body[..end].to_string())
    } else {
        Some(rest.split_whitespace().next()?.trim_end_matches('>').to_string())
    }
}

fn absolutize(base: &str, href: &str) -> String {
    if href.starts_with("http://") || href.starts_with("https://") {
        href.to_string()
    } else if href.starts_with("//") {
        format!("https:{href}")
    } else if href.starts_with('/') {
        let origin = base.split('/').take(3).collect::<Vec<_>>().join("/");
        format!("{origin}{href}")
    } else {
        format!("{}/{}", base.trim_end_matches('/'), href)
    }
}

pub fn looks_like_refusal(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "not capable",
        "can't browse",
        "cannot browse",
        "unable to browse",
        "can't collect",
        "cannot collect",
        "unable to collect",
        "can't access",
        "cannot access",
        "i can't",
        "i cannot",
        "i am unable",
        "i'm unable",
        "not able to",
    ]
    .iter()
    .any(|phrase| lower.contains(phrase))
}

#[cfg(test)]
mod tests {
    use super::{collect, looks_like_refusal, wants_collection};

    #[test]
    fn news_request_is_a_collection_request() {
        assert!(wants_collection(
            "collect the news from news.com.au"
        ));
        assert!(wants_collection("Are you able to browse the web?"));
    }

    #[test]
    fn news_com_au_collection_returns_article_text() {
        let text = collect("collect the news from news.com.au").expect("headless collection");
        assert!(
            !looks_like_refusal(&text),
            "collection refused instead of returning articles: {text}"
        );
        assert!(
            text.lines().count() >= 2,
            "collection returned too little article text: {text}"
        );
        assert!(
            text.len() > 80,
            "collection returned no article text: {text}"
        );
        assert!(
            !text.to_ascii_lowercase().contains("access denied"),
            "collection was blocked: {text}"
        );
    }

    #[test]
    fn news_articles_include_a_downloaded_image() {
        let cards = super::collect_articles("collect the news from news.com.au")
            .expect("headless collection");
        let pictured = cards.iter().filter(|card| {
            !card.image.is_empty() && std::path::Path::new(&card.image).exists()
        });
        assert!(
            pictured.count() >= 1,
            "no article image was downloaded: {cards:?}"
        );
    }
}
