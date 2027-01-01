use crate::name::NAME;
use anyhow::{Context, Result};
use serde_json::json;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const OLLAMA: &str = "127.0.0.1:11434";
const LOCAL_MODEL: &str = "llama3.2";
const REASONING_MODEL: &str = "grok-4.7";
pub const THINK_NOTICE: &str =
    "I'm going to need to think about that, give me a moment.";

pub fn challenging(user: &str) -> bool {
    let lower = user.to_ascii_lowercase();
    let words: Vec<&str> = lower
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    if words.len() >= 28 {
        return true;
    }
    const HARD: &[&str] = &[
        "algorithm",
        "analyze",
        "analyse",
        "architecture",
        "compiler",
        "deadlock",
        "debug",
        "debugging",
        "derive",
        "implement",
        "proof",
        "prove",
        "refactor",
        "regex",
    ];
    if words.iter().any(|word| HARD.contains(word)) {
        return true;
    }
    lower.contains("step by step")
        || lower.contains("explain why")
        || lower.contains("write a program")
        || lower.contains("write a function")
        || lower.contains("lock-free")
        || lower.contains("race condition")
}

pub fn reply(history: &[(String, String)], user: &str) -> Result<String> {
    if let Ok(fixed) = std::env::var("OLU_TEST_REPLY") {
        if let Ok(ms) = std::env::var("OLU_TEST_THINK_MS") {
            if let Ok(ms) = ms.parse::<u64>() {
                thread::sleep(Duration::from_millis(ms));
            }
        }
        return Ok(fixed);
    }
    let prompt = prompt(history, user);
    if challenging(user) {
        let text = reasoning_reply(&prompt)?;
        note_route("grok-4.7 reasoning");
        return Ok(text);
    }
    match local_reply(&prompt) {
        Ok(text) => {
            note_route("local llama3.2");
            Ok(text)
        }
        Err(_) => match local_reply(&prompt) {
            Ok(text) => {
                note_route("local llama3.2");
                Ok(text)
            }
            Err(local_err) => Err(local_err),
        },
    }
}

fn note_route(route: &str) {
    let _ = std::fs::write(crate::paths::runtime_dir().join("last-route"), route);
}

pub fn ensure_local() {
    let _ = local_reply("You are Olu. Reply with exactly: Ready.");
}

fn prompt(history: &[(String, String)], user: &str) -> String {
    let mut prompt = format!(
        "You are {NAME}, a spoken desktop companion. Reply with the words to speak, in one short sentence, then one last line that only names the mood. Never say you are a language model. No markdown, no lists, no code, and do not narrate what you are doing.\n\
         The mood line is exactly Mood: name. Use one of: laughing, excited, love, wink, shy, sad, crying, angry, confused, skeptical, success, warning, party, mind-blown, sleeping, peek, idle.\n\
         A happy joke is Mood: laughing. If nothing special fits, use Mood: idle.\n"
    );
    for (who, line) in history {
        prompt.push_str(who);
        prompt.push_str(": ");
        prompt.push_str(line);
        prompt.push('\n');
    }
    prompt.push_str("Person: ");
    prompt.push_str(user);
    prompt.push('\n');
    prompt.push_str(NAME);
    prompt.push(':');
    prompt
}

fn local_reply(prompt: &str) -> Result<String> {
    ensure_ollama()?;
    let body = json!({
        "model": LOCAL_MODEL,
        "prompt": prompt,
        "stream": false,
        "keep_alive": "30m",
        "options": {
            "num_predict": 72,
            "temperature": 0.3
        }
    })
    .to_string();
    let raw = http_post("/api/generate", &body)?;
    let parsed: serde_json::Value = serde_json::from_str(&raw).context("ollama json")?;
    let text = parsed["response"].as_str().unwrap_or("").trim().to_string();
    if text.is_empty() {
        anyhow::bail!("local reply was empty");
    }
    Ok(text)
}

/// Ask Grok for one embeddable YouTube video. Web search is allowed. The file is not downloaded.
pub fn choose_youtube(request: &str) -> Result<String> {
    let prompt = format!(
        "Find one YouTube video that matches this request. Use web search. Reply with JSON only.\n\
         Rules:\n\
         - Pick a real public YouTube video that can be embedded.\n\
         - id is the 11-character YouTube video id.\n\
         - url is the normal watch address, https://www.youtube.com/watch?v= followed by that id.\n\
         - Do not download the video. Do not give a file path.\n\
         JSON shape: {{\"id\":\"M7lc1UVf-VE\",\"title\":\"title\",\"url\":\"https://www.youtube.com/watch?v=M7lc1UVf-VE\"}}\n\
         Request: {request}"
    );
    let reply = scene_reply(&prompt)?;
    note_route("grok-4.7 youtube");
    Ok(reply)
}

/// Ask Grok what to show in the play area and where. The display is not a fixed layout.
pub fn choose_scene(request: &str) -> Result<String> {
    let place_rule = weather_place_rule(request);
    let _ = crate::grid::tool_json();
    let prompt = format!(
         "Place a display on Olu's grid. The grid is below. Do not search the repo. Reply with JSON only.\nGrid:\n{}\n\
         {place_rule}\
         Rules:\n\
         - Place each item on the grid with col, row, col_span, and row_span.\n\
         - Use the play area: x 0.04 to 0.96, y 0.14 to 0.92. Keep y at least 0.14.\n\
         - Space text so it can be read. Leave at least one empty cell between separate text pieces. Give text enough rows for the words.\n\
         - Do not overlap ordinary items. A chart or diagram may overlap other pieces, including labels and marks drawn on it.\n\
         - Do not cover the lower-left corner where Omi sits small.\n\
         - Keep every piece fully on the screen. Nothing may cover or clip Omi.\n\
         - The playground is not limited to articles, diagrams, or weather. Show whatever the request needs.\n\
         - You may use any kind name. Include text, an image path, or a shape when that helps.\n\
         - A written piece, such as a letter, note, or other document, can be shown as a readable text window. Write the document text into the text field. Choose a layout that is easy to read. There is no fixed letter template.\n\
         - If the request asks for a picture in that document, put the image path or picture on the same item, or beside the text. Keep the page balanced, with the picture and the words both fully visible.\n\
         - Motion on the Olu desktop is none, drift, pulse, rise, or spin. Use drift, pulse, rise, or spin on a chart mark or diagram piece when movement helps. Leave ordinary text still.\n\
         - Small marks are allowed, down to about 0.02 of the screen, as long as each item stays inside the play area.\n\
         - A picture, diagram, or other media piece should fill the open desktop. Leave only the top marks, the Olu icon, and the drop shadow. Do not leave a wide empty margin around the asset.\n\
         - Do not use a fixed layout for any subject. Invent the display that best conveys the answer.\n\
         - News articles are separate pieces. One subject, such as weather, is one organized display: keep related facts together and aligned. Do not scatter one subject like news articles.\n\
         - If you need current facts, use web search. Do not run shell commands.\n\
         - Reply with the JSON object only. Do not write any sentence before or after it.\n\
         {place_rule}\
         - Shapes the screen can draw: circle, rect, line, cloud, drop, sun, moon. Use an image path when a picture should show.\n\
         - For a diagram or chart, make your own SVG. Put the SVG markup in the image field, or a path to an SVG file. Set kind to chart, graph, or diagram. Theme colors are optional for an imported diagram. That is not a hard rule.\n\
         - Each item becomes its own floating Hyprland window over the Olu desktop. Place and resize with col, row, col_span, and row_span. The desktop maps that to the window at once.\n\
         - Windows have no title bar and no border. The desktop adds the drop shadow. Do not ask for a shadow or describe how to draw one.\n\
         - Fade in and fade out are automatic. Say next to carousel photos.\n\
         - Omi stays fully visible unless the request asked for fullscreen.\n\
         - Finish the diagram in this reply. If a lookup takes too long, draw a short labeled example instead of stopping without JSON.\n\
         JSON shape: {{\"items\":[{{\"kind\":\"text\",\"text\":\"Monday 24\",\"shape\":\"\",\"image\":\"\",\"motion\":\"none\",\"col\":1,\"row\":1,\"col_span\":3,\"row_span\":1}}]}}\n\
         Request: {request}",
        crate::grid::tool_json()
    );
    let reply = scene_reply(&prompt)?;
    note_route("grok-4.7 scene");
    Ok(reply)
}

fn weather_place_rule(request: &str) -> String {
    let lower = request.to_ascii_lowercase();
    if !lower.contains("weather")
        && !lower.contains("forecast")
        && !lower.contains("rain")
    {
        return String::new();
    }
    let place = crate::place::computer_place();
    let _ = std::fs::write(crate::paths::runtime_dir().join("place"), &place);
    if place == "unknown" {
        "The place for this computer is unknown. Say the place is unknown. Do not invent a place from the username, home path, or hostname.\n".into()
    } else {
        format!(
            "The place for this computer is {place}. Use that place. Do not choose a place from the username, home path, or hostname.\n"
        )
    }
}

fn local_reply_layout(prompt: &str) -> Result<String> {
    ensure_ollama()?;
    let body = json!({
        "model": LOCAL_MODEL,
        "prompt": prompt,
        "stream": false,
        "keep_alive": "30m",
        "options": {
            "num_predict": 400,
            "temperature": 0.1
        }
    })
    .to_string();
    let raw = http_post("/api/generate", &body)?;
    let parsed: serde_json::Value = serde_json::from_str(&raw).context("ollama json")?;
    let text = parsed["response"].as_str().unwrap_or("").trim().to_string();
    if text.is_empty() {
        anyhow::bail!("local reply was empty");
    }
    Ok(text)
}

/// Place the last photos with the small local model. Overlap is allowed for a photo stack.
pub fn choose_photo_layout(photos: &[String]) -> Result<String> {
    choose_photo_layout_retry(photos, "")
}

pub fn choose_photo_layout_retry(photos: &[String], problem: &str) -> Result<String> {
    let grid = crate::grid::tool_json();
    let mut prompt = format!(
        "Place these photos on Olu's grid. The grid is below. Do not search the repo. Reply with JSON only.\n\
         Grid:\n{grid}\n\
         Overlap is allowed. Fill the open desktop with each photo. Leave only the top marks, the Olu icon, and the drop shadow.\n\
         Each photo is its own floating Hyprland window. Place and resize with col, row, col_span, and row_span. Next brings the next photo forward.\n\
         Each photo must span at least 8 columns or at least 5 rows, so it covers most of the desktop width or height after its shape is fitted.\n\
         Do not leave a wide empty margin around the photos. Offset the photos a little so more than one photo stays visible.\n\
         Keep every photo fully on the screen. Do not cover or clip Olu. Leave columns 0-1 and rows 6-7 empty.\n\
         JSON shape: {{\"items\":[{{\"kind\":\"image\",\"image\":\"/path.jpg\",\"col\":1,\"row\":0,\"col_span\":10,\"row_span\":6}}]}}\n\
         Photos:\n",
    );
    if !problem.is_empty() {
        prompt.push_str("The previous place was rejected: ");
        prompt.push_str(problem);
        prompt.push('\n');
    }
    for (index, photo) in photos.iter().enumerate() {
        prompt.push_str(&format!(
            "{index}: {}\n",
            crate::session::image_facts(photo)
        ));
    }
    // The small model keeps returning spans too small for the open desktop.
    // The layout model that already places articles chooses the photo places.
    let reply = reasoning_with_tools(&prompt)?;
    note_route("grok photos");
    Ok(reply)
}

/// Ask Grok which articles to show and where they go. The caller checks the rules.
pub fn choose_article_layout(articles: &[crate::browse::Article]) -> Result<String> {
    let _ = crate::grid::tool_json();
    let mut prompt = format!(
        "Place articles on Olu's grid. The grid is below. Do not search the repo. Reply with JSON only.\nGrid:\n{}\n\
         Rules:\n",
        crate::grid::tool_json()
    );
    prompt.push_str(
        "- Choose 3 or 4 articles from the list, by index.\n\
         - Place each one on the grid with col, row, col_span, and row_span.\n\
         - An article with an image should span enough cells for the picture to stay clear and large, at least 8 columns by 4 rows when the article has a picture.\n\
         - Keep y at least 0.14 so nothing sits against the top marks.\n\
         - Keep every item inside x 0.04 to 0.96 and y 0.14 to 0.92.\n\
         - Leave clear space between items. Do not overlap them.\n\
         - Do not place an item over the lower-left corner, where Omi sits small: x under 0.20 and y over 0.78.\n\
         - image_side is left or right: the corner of the text where the image sits. Text wraps beside the image and continues under it.\n\
         - Use the image facts in the list. If an image is missing or marked blurry, set use_image to false and still show that article as text.\n\
         - Do not leave an article out because its image is bad. Leave out the image only.\n\
         JSON shape: {\"articles\":[{\"index\":0,\"col\":0,\"row\":0,\"col_span\":6,\"row_span\":4,\"image_side\":\"left\",\"use_image\":true}]}\n\
         Articles:\n",
    );
    for (index, article) in articles.iter().enumerate() {
        prompt.push_str(&format!(
            "{index}: image={} text={}\n",
            crate::session::image_facts(&article.image),
            article.text
        ));
    }
    let text = reasoning_with_tools(&prompt)?;
    note_route("grok-4.7 layout");
    Ok(text)
}

fn scene_reply(prompt: &str) -> Result<String> {
    let started = Instant::now();
    let out = crate::work::output(
        Command::new("grok").args([
            "-m",
            REASONING_MODEL,
            "--reasoning-effort",
            "low",
            "-p",
            prompt,
            "--output-format",
            "plain",
            "--max-turns",
            "8",
            "--permission-mode",
            "dontAsk",
            "--no-memory",
            "--no-subagents",
        ]),
    )
    .context("start grok")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!("grok failed: {err}");
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() {
        anyhow::bail!("grok returned no text");
    }
    let _ = std::fs::write(
        crate::paths::runtime_dir().join("place-ms"),
        started.elapsed().as_millis().to_string(),
    );
    Ok(text)
}

fn reasoning_with_tools(prompt: &str) -> Result<String> {
    let started = Instant::now();
    let out = crate::work::output(
        Command::new("grok").args([
            "-m",
            REASONING_MODEL,
            "--reasoning-effort",
            "low",
            "-p",
            prompt,
            "--disable-web-search",
            "--output-format",
            "plain",
            "--max-turns",
            "8",
            "--permission-mode",
            "dontAsk",
            "--no-memory",
            "--no-subagents",
        ]),
    )
    .context("start grok")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!("grok failed: {err}");
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() {
        anyhow::bail!("grok returned no text");
    }
    let _ = std::fs::write(
        crate::paths::runtime_dir().join("place-ms"),
        started.elapsed().as_millis().to_string(),
    );
    Ok(text)
}

/// Let the agent change Olu settings. It must find the integration on this computer
/// and add it through `olu settings`. No app is named here.
/// Settings changes use the small local model. Grok is not called.
pub fn change_settings_locally(request: &str) -> Result<String> {
    if let Ok(fixed) = std::env::var("OLU_TEST_SETTINGS") {
        return Ok(fixed);
    }
    let found = find_local_commands(request);
    if found.is_empty() {
        anyhow::bail!("no matching command is on this computer");
    }
    let listed = found
        .iter()
        .map(|(name, path)| format!("{name} {path}"))
        .collect::<Vec<_>>()
        .join("\n");
    let prompt = format!(
        "Choose one command that matches the request. Reply with JSON only.\n\
         Use only a command from this list. Do not invent a name or path.\n\
         If none fit, reply {{\"name\":\"\",\"command\":\"\"}}.\n\
         JSON shape: {{\"name\":\"short name\",\"command\":\"command\"}}\n\
         Request: {request}\n\
         Commands:\n{listed}"
    );
    let raw = local_reply_long(&prompt)?;
    note_route("local llama3.2 settings");
    let json = raw
        .find('{')
        .and_then(|start| raw.rfind('}').map(|end| raw[start..=end].to_string()))
        .unwrap_or(raw);
    let parsed: serde_json::Value = serde_json::from_str(&json).context("settings choice")?;
    let name = parsed["name"].as_str().unwrap_or("").trim();
    let command = parsed["command"].as_str().unwrap_or("").trim();
    if name.is_empty() || command.is_empty() {
        anyhow::bail!("the local model did not choose a command");
    }
    let command = found
        .iter()
        .find(|(found_name, found_path)| {
            command == found_path
                || command == found_name
                || command.contains(found_path)
                || command.split_whitespace().any(|part| part == found_name || part == found_path)
        })
        .map(|(_, path)| path.clone())
        .ok_or_else(|| anyhow::anyhow!("the local model chose a command that was not found"))?;
    crate::settings::add_integration(crate::settings::Integration {
        name: name.to_string(),
        kind: "cli".into(),
        command,
        args: Vec::new(),
        url: String::new(),
    })?;
    Ok(format!("Added {name}."))
}

fn find_local_commands(request: &str) -> Vec<(String, String)> {
    let words: Vec<String> = request
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .map(|word| word.to_ascii_lowercase())
        .filter(|word| word.len() >= 3)
        .filter(|word| {
            !matches!(
                word.as_str(),
                "add" | "the" | "and" | "for" | "with" | "from" | "this" | "that" | "please" | "settings" | "integration" | "integrations"
            )
        })
        .collect();
    let mut found = Vec::new();
    let path = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&path) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let lower = name.to_ascii_lowercase();
            if words.iter().any(|word| lower.contains(word)) {
                let path = entry.path();
                if path.is_file() && !found.iter().any(|(_, existing)| existing == &path.display().to_string()) {
                    found.push((name, path.display().to_string()));
                }
            }
        }
        if found.len() >= 12 {
            break;
        }
    }
    found.truncate(12);
    found
}

fn local_reply_long(prompt: &str) -> Result<String> {
    ensure_ollama()?;
    let body = json!({
        "model": LOCAL_MODEL,
        "prompt": prompt,
        "stream": false,
        "keep_alive": "30m",
        "options": {
            "num_predict": 80,
            "temperature": 0.1
        }
    })
    .to_string();
    let raw = http_post("/api/generate", &body)?;
    let parsed: serde_json::Value = serde_json::from_str(&raw).context("ollama json")?;
    let text = parsed["response"].as_str().unwrap_or("").trim().to_string();
    if text.is_empty() {
        anyhow::bail!("local reply was empty");
    }
    Ok(text)
}


/// Use an integration the person already added, then return a desktop display.
/// The integrations come from settings. No app is named here.
pub fn use_integration(request: &str, installed: &[crate::settings::Integration]) -> Result<String> {
    let exe = std::env::current_exe().context("olu path")?;
    let exe = exe.display();
    let grid = crate::grid::tool_json();
    let listed = serde_json::to_string_pretty(installed).unwrap_or_else(|_| "[]".into());
    let work = prepare_integration_workspace(installed)?;
    let system = format!(
        "You use an Olu integration that is already added. Finish the request in this run. Do not stop to ask for approval.\n\
         Use only these added integrations:\n{listed}\n\
         For a CLI, run it only with:\n\
         {exe} settings integrations run --name NAME -- ARG...\n\
         Read that command's help if you need the arguments. Do not invent a command or path.\n\
         For an MCP server, use the MCP tools from that added server.\n\
         Do not use any other MCP server or app.\n\
         Read only. Do not send mail. Do not archive, trash, or change messages.\n\
         Put the real result on Olu's grid. Reply with JSON only.\n\
         Grid: {grid}\n\
         Rules:\n\
         - Place each item with col, row, col_span, and row_span.\n\
         - Keep y at least 0.14. Keep every piece fully on the screen. Do not cover Omi.\n\
         - Show the retrieved result as readable text. Do not invent messages or documents.\n\
         - If no added integration fits, reply with JSON that has an empty items list and say so in spoken.\n\
         JSON shape: {{\"spoken\":\"Here it is.\",\"items\":[{{\"kind\":\"text\",\"text\":\"retrieved text\",\"shape\":\"\",\"image\":\"\",\"motion\":\"none\",\"col\":1,\"row\":1,\"col_span\":8,\"row_span\":4}}]}}\n"
    );
    let prompt = format!("Request: {request}");
    let mut cmd = Command::new("grok");
    cmd.args([
        "-m",
        REASONING_MODEL,
        "--reasoning-effort",
        "low",
        "--system-prompt-override",
        &system,
        "-p",
        &prompt,
        "--output-format",
        "plain",
        "--max-turns",
        "16",
        "--permission-mode",
        "bypassPermissions",
        "--always-approve",
        "--no-memory",
        "--no-subagents",
        "--disable-web-search",
        "--cwd",
        work.to_str().unwrap_or("/"),
    ]);
    let out = crate::work::output(&mut cmd).context("start grok")?;
    let _ = std::fs::remove_dir_all(&work);
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!("grok failed: {err}");
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() {
        anyhow::bail!("grok returned no text");
    }
    note_route("grok-4.7 integration");
    Ok(text)
}

fn prepare_integration_workspace(installed: &[crate::settings::Integration]) -> Result<std::path::PathBuf> {
    let dir = crate::paths::repo_root().join("dest/integration-run");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(".grok"))?;
    let mcp: Vec<&crate::settings::Integration> = installed
        .iter()
        .filter(|item| item.kind == "mcp")
        .collect();
    if !mcp.is_empty() {
        let mut toml = String::new();
        for item in mcp {
            let key = mcp_key(&item.name);
            toml.push_str(&format!("[mcp_servers.{key}]\n"));
            if !item.url.is_empty() {
                toml.push_str(&format!("url = \"{}\"\n", toml_escape(&item.url)));
            }
            if !item.command.is_empty() {
                toml.push_str(&format!("command = \"{}\"\n", toml_escape(&item.command)));
            }
            if !item.args.is_empty() {
                let args = item
                    .args
                    .iter()
                    .map(|arg| format!("\"{}\"", toml_escape(arg)))
                    .collect::<Vec<_>>()
                    .join(", ");
                toml.push_str(&format!("args = [{args}]\n"));
            }
            toml.push_str("enabled = true\n\n");
        }
        std::fs::write(dir.join(".grok/config.toml"), toml)?;
    }
    Ok(dir)
}

fn mcp_key(name: &str) -> String {
    let key: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    if key.is_empty() {
        "integration".into()
    } else {
        key
    }
}

fn toml_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn reasoning_reply(prompt: &str) -> Result<String> {
    let out = crate::work::output(
        Command::new("grok").args([
            "-m",
            REASONING_MODEL,
            "--reasoning-effort",
            "high",
            "-p",
            prompt,
            "--disable-web-search",
            "--output-format",
            "plain",
            "--max-turns",
            "1",
            "--no-memory",
            "--no-subagents",
        ]),
    )
    .context("start grok")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!("grok failed: {err}");
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() {
        anyhow::bail!("grok returned no text");
    }
    Ok(text)
}

fn ensure_ollama() -> Result<()> {
    if http_get("/api/tags").is_ok() {
        return Ok(());
    }
    Command::new("ollama")
        .arg("serve")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("start ollama")?;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(4) {
        if http_get("/api/tags").is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(50));
    }
    anyhow::bail!("ollama did not start")
}

fn http_get(path: &str) -> Result<String> {
    let mut stream = TcpStream::connect(OLLAMA).context("connect ollama")?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let req = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes())?;
    read_http_body(&mut stream)
}

fn http_post(path: &str, body: &str) -> Result<String> {
    let mut stream = TcpStream::connect(OLLAMA).context("connect ollama")?;
    stream.set_read_timeout(Some(Duration::from_millis(200)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(req.as_bytes())?;
    read_http_body(&mut stream)
}

fn read_http_body(stream: &mut TcpStream) -> Result<String> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let started = Instant::now();
    loop {
        if crate::work::cancelled() {
            anyhow::bail!("interrupted");
        }
        if started.elapsed() > Duration::from_secs(25) {
            anyhow::bail!("ollama reply timed out");
        }
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(err)
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || err.kind() == std::io::ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(err) => return Err(err.into()),
        }
    }
    let buf = String::from_utf8_lossy(&buf);
    let (head, body) = buf.split_once("\r\n\r\n").unwrap_or(("", ""));
    let body = if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
        decode_chunked(body)?
    } else {
        body.trim().to_string()
    };
    if body.is_empty() {
        anyhow::bail!("empty ollama response");
    }
    Ok(body)
}

fn decode_chunked(body: &str) -> Result<String> {
    let mut rest = body;
    let mut out = String::new();
    loop {
        let Some((size_line, after)) = rest.split_once("\r\n") else {
            break;
        };
        let size = usize::from_str_radix(size_line.trim(), 16).unwrap_or(0);
        if size == 0 {
            break;
        }
        if after.len() < size {
            anyhow::bail!("ollama json");
        }
        out.push_str(&after[..size]);
        rest = after[size..].strip_prefix("\r\n").unwrap_or(&after[size..]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::challenging;

    #[test]
    fn ordinary_talk_stays_off_the_hard_path() {
        assert!(!challenging("Can you hear me?"));
        assert!(!challenging("What time is it?"));
        assert!(!challenging("Tell me a joke."));
    }

    #[test]
    fn challenging_asks_use_the_slower_path() {
        assert!(challenging(
            "Write a program that finds a race condition in a lock-free queue."
        ));
        assert!(challenging("Explain why this deadlock happens, step by step."));
    }
}
