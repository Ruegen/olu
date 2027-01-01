//! Local record of one talk turn: hearing, recognition, the reply, and speech.
//! The file stays on this computer. It does not store microphone audio.

use std::fs::OpenOptions;
use std::io::Write;
use std::sync::Mutex;

static LOCK: Mutex<()> = Mutex::new(());

pub fn path() -> std::path::PathBuf {
    crate::paths::state_dir().join("interaction.log")
}

pub fn write(event: &str, detail: &str) {
    let line = format!("{} {event} {}\n", stamp(), one_line(detail));
    let _guard = LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let path = path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(line.as_bytes());
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn stamp() -> String {
    let output = std::process::Command::new("date")
        .args(["+%Y-%m-%d %H:%M:%S %z"])
        .output();
    match output {
        Ok(output) if output.status.success() => {
            String::from_utf8_lossy(&output.stdout).trim().to_string()
        }
        _ => "unknown-time".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static ENV: Mutex<()> = Mutex::new(());

    #[test]
    fn writes_one_local_line_without_audio() {
        let _guard = ENV.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("olu-interaction-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let previous = std::env::var_os("XDG_STATE_HOME");
        unsafe { std::env::set_var("XDG_STATE_HOME", &dir) };
        write("recognized", "how are you\nagain");
        let text = std::fs::read_to_string(path()).unwrap();
        match previous {
            Some(value) => unsafe { std::env::set_var("XDG_STATE_HOME", value) },
            None => unsafe { std::env::remove_var("XDG_STATE_HOME") },
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(text.contains("recognized how are you again"), "{text}");
        assert!(!text.contains(".wav"), "{text}");
        assert_eq!(text.lines().count(), 1);
    }
}
