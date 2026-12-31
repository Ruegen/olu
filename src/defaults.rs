use std::process::Command;

pub fn browser() -> String {
    Command::new("omarchy-cmd-default-browser")
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "none".into())
}

pub fn email() -> String {
    Command::new("xdg-mime")
        .args(["query", "default", "x-scheme-handler/mailto"])
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "none".into())
}
