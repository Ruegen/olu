use crate::paths;
use anyhow::Result;
use std::fs;
use std::path::PathBuf;

fn dir() -> PathBuf {
    paths::data_dir().join("notes")
}

pub fn save(text: &str) -> Result<()> {
    fs::create_dir_all(dir())?;
    let name = format!(
        "{}.txt",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs()
    );
    fs::write(dir().join(name), text.trim())?;
    Ok(())
}

pub fn closest(query: &str) -> Result<Vec<String>> {
    let mut hits = Vec::new();
    let Ok(entries) = fs::read_dir(dir()) else {
        return Ok(hits);
    };
    let needle = query.to_ascii_lowercase();
    for entry in entries.flatten() {
        let text = fs::read_to_string(entry.path()).unwrap_or_default();
        if needle.is_empty() || text.to_ascii_lowercase().contains(&needle) {
            hits.push(text.trim().to_string());
        }
    }
    hits.truncate(5);
    Ok(hits)
}
