use crate::name::NAME;
use anyhow::{Context, Result};
use std::process::Command;

pub fn reply(history: &[(String, String)], user: &str) -> Result<String> {
    let mut prompt = format!(
        "You are {NAME}, a spoken desktop companion. Answer in a few short spoken sentences. No markdown, no lists, no code. The person's words come from local speech recognition.\n"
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

    let out = Command::new("grok")
        .args([
            "-p",
            &prompt,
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
