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
    pub height: f32,
}

/// One thing Grok chose to show in the play area. The kind is whatever Grok asks for.
#[derive(Debug, Clone, serde::Serialize)]
pub struct SceneItem {
    pub kind: String,
    pub text: String,
    pub image: String,
    pub shape: String,
    pub motion: String,
    pub image_side: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub z: i32,
    /// Pictures, video, diagrams, and graphs. The desktop shadows these on its own.
    pub media: bool,
}

/// A placed piece is media when it is a picture or a named visual asset.
pub fn piece_is_media(kind: &str, image: &str) -> bool {
    if !image.trim().is_empty() {
        return true;
    }
    matches!(
        kind.trim().to_ascii_lowercase().as_str(),
        "image"
            | "video"
            | "diagram"
            | "graph"
            | "chart"
            | "svg"
            | "media"
            | "picture"
            | "photo"
            | "illustration"
    )
}

/// Charts and diagrams may sit over other pieces so labels and marks can land on the drawing.
pub fn piece_is_chart(kind: &str) -> bool {
    piece_is_chart_image(kind, "")
}

pub fn piece_is_chart_image(kind: &str, image: &str) -> bool {
    if matches!(
        kind.trim().to_ascii_lowercase().as_str(),
        "chart" | "graph" | "diagram" | "plot" | "svg"
    ) {
        return true;
    }
    let image = image.trim();
    image.contains("<svg") || image.to_ascii_lowercase().ends_with(".svg")
}

pub fn piece_is_mark(kind: &str, shape: &str) -> bool {
    !shape.trim().is_empty()
        || matches!(
            kind.trim().to_ascii_lowercase().as_str(),
            "shape" | "mark" | "circle" | "rect" | "line" | "cloud" | "drop" | "sun" | "moon"
        )
}

pub fn piece_is_text(kind: &str, text: &str, image: &str, shape: &str) -> bool {
    image.trim().is_empty()
        && shape.trim().is_empty()
        && !text.trim().is_empty()
        && !piece_is_chart(kind)
        && !piece_is_media(kind, image)
}

/// Motions a floating window can play. Anything else is treated as none.
pub fn known_motion(motion: &str) -> &'static str {
    match motion.trim().to_ascii_lowercase().as_str() {
        "drift" => "drift",
        "pulse" => "pulse",
        "rise" => "rise",
        "spin" => "spin",
        _ => "none",
    }
}

/// The play area is the open screen below the top marks. Placement inside it is not fixed.
pub const PLAY_TOP: f32 = 0.14;
pub const PLAY_BOTTOM: f32 = 0.92;
pub const PLAY_LEFT: f32 = 0.04;
pub const PLAY_RIGHT: f32 = 0.96;
pub const PLAY_GAP: f32 = 0.04;

/// Corner size of Olu while the play area is in use. Matches the desktop window.
pub const OLU_SIZE_PX: f32 = 108.0;
pub const OLU_MARGIN_X_PX: f32 = 42.0;
pub const OLU_MARGIN_Y_PX: f32 = 42.0;
pub const OLU_GAP_PX: f32 = 20.0;
/// Photo windows extend left of the picture for the shadow. Keep that edge off Omi.
pub const OMI_SHADOW_CLEAR_PX: f32 = 32.0;

/// Shadow falls right and a little down, so pieces leave room for that light.
pub const SHADOW_PAD_RIGHT_PX: f32 = 68.0;
pub const SHADOW_PAD_BOTTOM_PX: f32 = 60.0;

fn play_right() -> f32 {
    let width = crate::grid::current_screen().logical_w.max(1) as f32;
    (PLAY_RIGHT - SHADOW_PAD_RIGHT_PX / width).max(PLAY_LEFT + 0.08)
}

fn play_bottom() -> f32 {
    let height = crate::grid::current_screen().logical_h.max(1) as f32;
    (PLAY_BOTTOM - SHADOW_PAD_BOTTOM_PX / height).max(PLAY_TOP + 0.08)
}

/// Keep-out box for the Olu icon, as fractions of the current logical screen.
pub fn olu_keepout() -> (f32, f32, f32, f32) {
    let screen = crate::grid::current_screen();
    let width = screen.logical_w.max(1) as f32;
    let height = screen.logical_h.max(1) as f32;
    let left = ((OLU_MARGIN_X_PX - OLU_GAP_PX) / width).max(0.0);
    let top = ((height - OLU_SIZE_PX - OLU_MARGIN_Y_PX - OLU_GAP_PX - SHADOW_PAD_BOTTOM_PX) / height)
        .max(PLAY_TOP);
    let right = ((OLU_MARGIN_X_PX + OLU_SIZE_PX + OLU_GAP_PX + OMI_SHADOW_CLEAR_PX) / width).min(1.0);
    (left, top, (right - left).max(0.04), (1.0 - top).max(0.04))
}

fn overlaps(ax: f32, ay: f32, aw: f32, ah: f32, bx: f32, by: f32, bw: f32, bh: f32) -> bool {
    ax < bx + bw && bx < ax + aw && ay < by + bh && by < ay + ah
}

/// Fit a piece fully on the screen and clear of Olu. Returns nothing if it cannot fit.
pub fn clamp_piece(x: f32, y: f32, width: f32, height: f32) -> Option<(f32, f32, f32, f32)> {
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let right = play_right();
    let bottom = play_bottom();
    let mut width = width.min(right - PLAY_LEFT);
    let mut height = height.min(bottom - PLAY_TOP);
    if width < 0.04 || height < 0.04 {
        return None;
    }
    let mut x = x.max(PLAY_LEFT);
    let mut y = y.max(PLAY_TOP);
    if x + width > right {
        x = (right - width).max(PLAY_LEFT);
    }
    if y + height > bottom {
        y = (bottom - height).max(PLAY_TOP);
    }
    width = width.min(right - x);
    height = height.min(bottom - y);
    if width < 0.04 || height < 0.04 {
        return None;
    }
    let (olu_x, olu_y, olu_w, olu_h) = olu_keepout();
    if overlaps(x, y, width, height, olu_x, olu_y, olu_w, olu_h) {
        if y < olu_y {
            let shrunk = (olu_y - y).min(height);
            if shrunk >= 0.04 {
                height = shrunk;
            }
        }
        if overlaps(x, y, width, height, olu_x, olu_y, olu_w, olu_h) {
            x = x.max(olu_x + olu_w);
            width = width.min(right - x);
        }
    }
    if width < 0.04 || height < 0.04 || x + width > right + 0.001 || y + height > bottom + 0.001 {
        return None;
    }
    if overlaps(x, y, width, height, olu_x, olu_y, olu_w, olu_h) {
        return None;
    }
    Some((x, y, width, height))
}

/// Open desktop a photo, diagram, or other media piece may fill.
/// Leaves the top marks, the Olu icon, and the drop shadow clear.
pub fn media_canvas() -> (f32, f32, f32, f32) {
    let right = play_right();
    let bottom = play_bottom();
    let (_, olu_y, _, _) = olu_keepout();
    let (olu_x, _, olu_w, _) = olu_keepout();
    let above = (
        PLAY_LEFT,
        PLAY_TOP,
        (right - PLAY_LEFT).max(0.08),
        (olu_y - PLAY_TOP).max(0.08),
    );
    let beside_x = (olu_x + olu_w).max(PLAY_LEFT);
    let beside = (
        beside_x,
        PLAY_TOP,
        (right - beside_x).max(0.08),
        (bottom - PLAY_TOP).max(0.08),
    );
    if beside.2 * beside.3 >= above.2 * above.3 {
        beside
    } else {
        above
    }
}

/// Grow one media piece to the open desktop. Later pieces in a stack shift a little so more than one stays visible.
pub fn fill_media_rect(index: usize) -> (f32, f32, f32, f32) {
    let (cx, cy, cw, ch) = media_canvas();
    let step = 0.018;
    let shift = (index % 5) as f32;
    let x = cx + shift * step;
    let y = cy + (shift % 2.0) * step * 0.5;
    let width = (cw - shift * step - 0.008).max(0.20);
    let height = (ch - (shift % 2.0) * step * 0.5 - 0.008).max(0.20);
    clamp_piece(x, y, width, height).unwrap_or((cx, cy, cw, ch))
}

pub fn piece_is_clear(x: f32, y: f32, width: f32, height: f32) -> bool {
    clamp_piece(x, y, width, height)
        .map(|(cx, cy, cw, ch)| {
            (cx - x).abs() < 0.002 && (cy - y).abs() < 0.002 && (cw - width).abs() < 0.002 && (ch - height).abs() < 0.002
        })
        .unwrap_or(false)
}

/// One short piece of article text per card, so the desktop can space them apart.
pub fn collect_articles(request: &str) -> Result<Vec<Article>> {
    let url = page_url(request);
    if url.is_empty() {
        bail!("Name the website to collect.");
    }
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
            height: 0.0,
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
            height: 0.0,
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

fn host_of(url: &str) -> String {
    url.split('/').nth(2).unwrap_or("").to_ascii_lowercase()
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
    String::new()
}

fn dump_dom(url: &str) -> Result<String> {
    let fetched = Command::new("curl")
        .args(["-fsSL", "--max-time", "12", url])
        .stdin(Stdio::null())
        .output();
    if let Ok(out) = fetched {
        if out.status.success() {
            let html = String::from_utf8_lossy(&out.stdout).into_owned();
            if html.len() > 400 {
                return Ok(html);
            }
        }
    }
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
        if !absolute.starts_with(base) && host_of(&absolute) != host_of(base) {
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

    #[test]
    fn media_pieces_are_recognized_without_a_shadow_request() {
        assert!(super::piece_is_media("text", "/tmp/chart.svg"));
        assert!(super::piece_is_media("diagram", ""));
        assert!(super::piece_is_media("graph", ""));
        assert!(!super::piece_is_media("text", ""));
        assert!(!super::piece_is_media("shape", ""));
    }

    #[test]
    fn pieces_stay_on_screen_and_clear_of_olu() {
        let clear = super::clamp_piece(0.30, 0.20, 0.28, 0.22).expect("open play area");
        assert!(super::piece_is_clear(clear.0, clear.1, clear.2, clear.3));

        let large = super::clamp_piece(0.10, 0.16, 0.70, 0.52).expect("large picture");
        assert!(super::piece_is_clear(large.0, large.1, large.2, large.3));
        assert!(large.2 > 0.60 && large.3 > 0.45, "large picture was shrunk: {large:?}");
        let filled = super::fill_media_rect(0);
        assert!(super::piece_is_clear(filled.0, filled.1, filled.2, filled.3));
        assert!(filled.2 > 0.68 && filled.3 > 0.58, "filled media still left a wide margin: {filled:?}");
        let shifted = super::fill_media_rect(1);
        assert!(super::piece_is_clear(shifted.0, shifted.1, shifted.2, shifted.3));
        assert!((shifted.0 - filled.0).abs() > 0.01 || (shifted.1 - filled.1).abs() > 0.01);
        assert!(super::piece_is_clear(0.18, 0.16, 0.72, 0.54));
        assert!(!super::piece_is_clear(0.04, 0.62, 0.40, 0.28));

        let over_olu = super::clamp_piece(0.04, 0.70, 0.22, 0.22).expect("shift off Olu");
        assert!(
            super::piece_is_clear(over_olu.0, over_olu.1, over_olu.2, over_olu.3),
            "clamped piece still covers Olu: {over_olu:?}"
        );
        assert!(!super::piece_is_clear(0.04, 0.70, 0.22, 0.22));

        let cut_off = super::clamp_piece(0.80, 0.80, 0.30, 0.30).expect("pull back on screen");
        assert!(cut_off.0 + cut_off.2 <= super::PLAY_RIGHT + 0.001);
        assert!(cut_off.1 + cut_off.3 <= super::PLAY_BOTTOM + 0.001);
        assert!(!super::piece_is_clear(0.80, 0.80, 0.30, 0.30));
    }
}
