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
    match local_reply(&prompt) {
        Ok(text) => Ok(text),
        Err(local_err) => cloud_reply(&prompt).with_context(|| format!("local reply failed: {local_err}")),
    }
}

pub fn ensure_local() {
    let _ = local_reply("You are Olu. Reply with exactly: Ready.");
}

fn prompt(history: &[(String, String)], user: &str) -> String {
    let mut prompt = format!(
        "You are {NAME}, a spoken desktop companion. Reply with only the words to speak, in one or two short sentences. No markdown, no lists, no code, and do not narrate what you are doing.\n"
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
            "num_predict": 48,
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

fn cloud_reply(prompt: &str) -> Result<String> {
    let out = Command::new("grok")
        .args([
            "-p",
            prompt,
            "--disable-web-search",
            "--output-format",
            "plain",
        ])
        .output()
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
    stream.set_read_timeout(Some(Duration::from_secs(8)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(req.as_bytes())?;
    read_http_body(&mut stream)
}

fn read_http_body(stream: &mut TcpStream) -> Result<String> {
    let mut buf = String::new();
    stream.read_to_string(&mut buf)?;
    let body = buf.split("\r\n\r\n").nth(1).unwrap_or("").trim().to_string();
    if body.is_empty() {
        anyhow::bail!("empty ollama response");
    }
    Ok(body)
}
