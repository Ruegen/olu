//! Durable Olu settings. Integrations are MCP servers and CLIs the person adds.
//! Nothing is preinstalled here. The agent changes this store through `olu settings`.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Integration {
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
struct Store {
    #[serde(default)]
    integrations: Vec<Integration>,
}

pub fn settings_path() -> PathBuf {
    crate::paths::config_dir().join("settings.json")
}

pub fn integrations() -> Vec<Integration> {
    load().integrations
}

pub fn integration_names() -> String {
    let names: Vec<String> = integrations()
        .into_iter()
        .map(|item| item.name)
        .filter(|name| !name.trim().is_empty())
        .collect();
    if names.is_empty() {
        "none".into()
    } else {
        names.join(", ")
    }
}

pub fn show() -> Result<String> {
    let store = load();
    Ok(serde_json::to_string_pretty(&store)?)
}

pub fn add_integration(item: Integration) -> Result<Integration> {
    let item = validate(item)?;
    let mut store = load();
    if let Some(existing) = store
        .integrations
        .iter_mut()
        .find(|entry| entry.name.eq_ignore_ascii_case(&item.name))
    {
        *existing = item.clone();
    } else {
        store.integrations.push(item.clone());
    }
    save(&store)?;
    Ok(item)
}

pub fn remove_integration(name: &str) -> Result<()> {
    let mut store = load();
    let before = store.integrations.len();
    store
        .integrations
        .retain(|entry| !entry.name.eq_ignore_ascii_case(name.trim()));
    if store.integrations.len() == before {
        bail!("no integration named {name}");
    }
    save(&store)
}

pub fn help() -> &'static str {
    "Olu settings\n\
     \n\
     Integrations are MCP servers and CLIs. None are built in.\n\
     Change them only with this command. Do not edit the settings file by hand.\n\
     \n\
     olu settings\n\
     olu settings --help\n\
     olu settings integrations\n\
     olu settings integrations add --name NAME --kind cli --command COMMAND [--arg ARG]...\n\
     olu settings integrations add --name NAME --kind mcp --command COMMAND [--arg ARG]...\n\
     olu settings integrations add --name NAME --kind mcp --url URL\n\
     olu settings integrations remove --name NAME\n\
     olu settings integrations run --name NAME -- ARG...\n\
     \n\
     A CLI or MCP command must already exist on this computer, as a path or on PATH.\n\
     Run uses only the stored command. It refuses to send mail.\n\
     The settings file is under the Olu config directory."
}

pub fn run(args: &[String]) -> Result<()> {
    match args {
        [] => {
            println!("{}", show()?);
            Ok(())
        }
        [flag] if flag == "--help" || flag == "-h" || flag == "help" => {
            println!("{}", help());
            Ok(())
        }
        [section] if section == "integrations" => {
            println!("{}", serde_json::to_string_pretty(&integrations())?);
            Ok(())
        }
        [section, action, rest @ ..] if section == "integrations" && action == "add" => {
            let item = parse_add(rest)?;
            let saved = add_integration(item)?;
            println!("{}", serde_json::to_string_pretty(&saved)?);
            Ok(())
        }
        [section, action, rest @ ..] if section == "integrations" && action == "remove" => {
            let name = flag_value(rest, "--name").context("remove needs --name")?;
            remove_integration(&name)?;
            println!("removed {name}");
            Ok(())
        }
        [section, action, rest @ ..] if section == "integrations" && action == "run" => {
            let name = flag_value(rest, "--name").context("run needs --name")?;
            let args = run_args(rest);
            let output = run_integration(&name, &args)?;
            print!("{output}");
            Ok(())
        }
        _ => bail!("unknown settings command. Run olu settings --help"),
    }
}

fn parse_add(args: &[String]) -> Result<Integration> {
    let name = flag_value(args, "--name").context("add needs --name")?;
    let kind = flag_value(args, "--kind").context("add needs --kind")?;
    let command = flag_value(args, "--command").unwrap_or_default();
    let url = flag_value(args, "--url").unwrap_or_default();
    let mut command_args = Vec::new();
    let mut index = 0;
    while index < args.len() {
        if args[index] == "--arg" {
            let value = args
                .get(index + 1)
                .context("--arg needs a value")?
                .clone();
            command_args.push(value);
            index += 2;
            continue;
        }
        index += 1;
    }
    Ok(Integration {
        name,
        kind,
        command,
        args: command_args,
        url,
    })
}

fn run_args(args: &[String]) -> Vec<String> {
    if let Some(index) = args.iter().position(|arg| arg == "--") {
        return args[index + 1..].to_vec();
    }
    let mut kept = Vec::new();
    let mut skip_next = false;
    for arg in args {
        if skip_next {
            skip_next = false;
            continue;
        }
        if arg == "--name" {
            skip_next = true;
            continue;
        }
        kept.push(arg.clone());
    }
    kept
}

pub fn run_integration(name: &str, args: &[String]) -> Result<String> {
    if args.iter().any(|arg| arg.eq_ignore_ascii_case("send")) {
        bail!("sending is not allowed");
    }
    let item = integrations()
        .into_iter()
        .find(|entry| entry.name.eq_ignore_ascii_case(name.trim()))
        .with_context(|| format!("no integration named {name}"))?;
    if item.kind != "cli" {
        bail!("{} is an MCP server. Use that server, not a CLI run.", item.name);
    }
    if item.command.is_empty() {
        bail!("{} has no command", item.name);
    }
    let out = crate::work::output(
        std::process::Command::new(&item.command)
            .args(&item.args)
            .args(args),
    )
    .with_context(|| format!("start {}", item.command))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        bail!(
            "{} failed: {}{}",
            item.name,
            err.trim(),
            if stdout.trim().is_empty() {
                String::new()
            } else {
                format!(" {}", stdout.trim())
            }
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn flag_value(args: &[String], flag: &str) -> Option<String> {
    args.windows(2)
        .find(|pair| pair[0] == flag)
        .map(|pair| pair[1].clone())
        .filter(|value| !value.starts_with("--"))
}

fn validate(mut item: Integration) -> Result<Integration> {
    item.name = item.name.trim().to_string();
    item.kind = item.kind.trim().to_ascii_lowercase();
    item.command = item.command.trim().to_string();
    item.url = item.url.trim().to_string();
    if item.name.is_empty() {
        bail!("integration name is empty");
    }
    match item.kind.as_str() {
        "cli" => {
            let resolved = resolve_command(&item.command)
                .with_context(|| format!("command {} is not on this computer", item.command))?;
            item.command = resolved.display().to_string();
            item.url.clear();
        }
        "mcp" => {
            if !item.url.is_empty() {
                if !(item.url.starts_with("https://") || item.url.starts_with("http://")) {
                    bail!("MCP url must be http or https");
                }
                if !item.command.is_empty() {
                    let resolved = resolve_command(&item.command).with_context(|| {
                        format!("command {} is not on this computer", item.command)
                    })?;
                    item.command = resolved.display().to_string();
                }
            } else {
                let resolved = resolve_command(&item.command)
                    .with_context(|| format!("command {} is not on this computer", item.command))?;
                item.command = resolved.display().to_string();
            }
        }
        other => bail!("kind must be cli or mcp, not {other}"),
    }
    Ok(item)
}

fn resolve_command(command: &str) -> Option<PathBuf> {
    if command.is_empty() {
        return None;
    }
    let path = Path::new(command);
    if path.is_absolute() || command.contains('/') {
        return path.is_file().then(|| path.to_path_buf());
    }
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(command);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn load() -> Store {
    let path = settings_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Store::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

fn save(store: &Store) -> Result<()> {
    let dir = crate::paths::config_dir();
    std::fs::create_dir_all(&dir)?;
    let path = settings_path();
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(store)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static LOCK: Mutex<()> = Mutex::new(());

    fn with_temp_config(test: impl FnOnce()) {
        let _guard = LOCK.lock().unwrap_or_else(|err| err.into_inner());
        let dir = crate::paths::repo_root().join("dest/settings-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let previous = std::env::var_os("XDG_CONFIG_HOME");
        unsafe {
            std::env::set_var("XDG_CONFIG_HOME", &dir);
        }
        test();
        match previous {
            Some(value) => unsafe {
                std::env::set_var("XDG_CONFIG_HOME", value);
            },
            None => unsafe {
                std::env::remove_var("XDG_CONFIG_HOME");
            },
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_store_has_no_integrations() {
        with_temp_config(|| {
            assert!(integrations().is_empty());
            assert_eq!(integration_names(), "none");
        });
    }

    #[test]
    fn add_refuses_a_command_that_is_not_here() {
        with_temp_config(|| {
            let err = add_integration(Integration {
                name: "Example".into(),
                kind: "cli".into(),
                command: "olu-missing-integration-command".into(),
                args: Vec::new(),
                url: String::new(),
            })
            .unwrap_err()
            .to_string();
            assert!(err.contains("not on this computer"), "{err}");
            assert!(integrations().is_empty());
        });
    }

    #[test]
    fn add_keeps_a_command_that_exists() {
        with_temp_config(|| {
            let saved = add_integration(Integration {
                name: "True".into(),
                kind: "cli".into(),
                command: "true".into(),
                args: Vec::new(),
                url: String::new(),
            })
            .expect("true is on PATH");
            assert!(Path::new(&saved.command).is_file(), "{}", saved.command);
            assert_eq!(integration_names(), "True");
            remove_integration("True").unwrap();
            assert!(integrations().is_empty());
        });
    }

    #[test]
    fn run_uses_the_stored_command_and_refuses_send() {
        with_temp_config(|| {
            add_integration(Integration {
                name: "Echo".into(),
                kind: "cli".into(),
                command: "echo".into(),
                args: Vec::new(),
                url: String::new(),
            })
            .expect("echo is on PATH");
            let out = run_integration("Echo", &["hello".into()]).expect("run stored command");
            assert!(out.contains("hello"), "{out}");
            let err = run_integration("Echo", &["send".into()])
                .unwrap_err()
                .to_string();
            assert!(err.contains("sending is not allowed"), "{err}");
        });
    }
}
