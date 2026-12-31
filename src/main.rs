mod asr;
mod defaults;
mod grok;
mod intent;
mod mic;
mod mood;
mod name;
mod noise;
mod notes;
mod paths;
mod player;
mod session;
mod theme;
mod tts;
mod workspace;

use anyhow::Result;
use session::{Session, Shared};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

fn main() -> Result<()> {
    if std::env::var_os("OLU_ALLOW_CPU_VOICE").is_none() {
        reexec_with_runtime()?;
    }
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("workspace") => {
            println!("{}", workspace::last_workspace()?);
        }
        Some("say") => {
            let text = args.collect::<Vec<_>>().join(" ");
            let mut session = Session::new(theme::Theme::load());
            println!("{}", session.hear(&text));
        }
        Some("hear-wav") => {
            let path = args.next().expect("wav path");
            let asr = asr::Recognizer::load()?;
            let text = asr.transcribe_wav(std::path::Path::new(&path))?;
            println!("{text}");
        }
        Some("speak") => {
            let text = args.next().expect("text");
            let wav = args.next().expect("wav");
            let voice = tts::VoiceEngine::open()?;
            voice.speak_to_wav(&text, std::path::Path::new(&wav))?;
            println!("{}", voice.backend);
        }
        Some("denoise") => {
            let input = args.next().expect("wav");
            let output = args.next().expect("out wav");
            let samples = read_wav_48k(std::path::Path::new(&input))?;
            let clean = noise::denoise_48k(&samples)?;
            tts::write_wav(std::path::Path::new(&output), &clean, 48_000)?;
            println!("denoised {}", clean.len());
        }
        Some("idle-check") => {
            let quiet = std::env::var("OLU_IDLE_SECONDS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(2);
            std::thread::sleep(std::time::Duration::from_secs(quiet));
            println!("bouncing after {quiet}s");
        }
        Some("self-test") => self_test()?,
        Some("toggle") | None => desktop()?,
        Some(other) => anyhow::bail!("unknown command {other}"),
    }
    Ok(())
}

fn desktop() -> Result<()> {
    let talk = std::env::var("OLU_WORKSPACE")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(workspace::last_workspace()?);
    workspace::focus(talk)?;
    let session: Shared = Arc::new(Mutex::new(Session::new(theme::Theme::load())));
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let runtime = paths::runtime_dir();
    std::fs::create_dir_all(&runtime)?;
    std::fs::write(runtime.join("endpoint"), format!("http://127.0.0.1:{port}"))?;
    let server_session = session.clone();
    thread::spawn(move || serve(listener, server_session));
    let idle_session = session.clone();
    thread::spawn(move || idle_watch(idle_session));
    let mic_session = session.clone();
    thread::spawn(move || listen(mic_session));
    let _inhibit = Command::new("systemd-inhibit")
        .args([
            "--what=idle",
            "--who=Olu",
            "--why=talk desktop",
            "--mode=block",
            "sleep",
            "infinity",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();

    let greet_session = session.clone();
    thread::spawn(move || {
        thread::sleep(std::time::Duration::from_millis(700));
        greet_session.lock().expect("session").greet();
    });

    let root = paths::repo_root();
    let mut child = Command::new("qml6")
        .arg(root.join("qml/Main.qml"))
        .env("QML_XHR_ALLOW_FILE_READ", "1")
        .env("OLU_ROOT", root.display().to_string())
        .stdin(Stdio::null())
        .spawn()?;
    let _ = child.wait();
    Ok(())
}

fn listen(session: Shared) {
    let Ok(recognizer) = asr::Recognizer::load() else {
        return;
    };
    let speaking = session
        .lock()
        .expect("session")
        .player
        .speaking_flag();
    let mut known = mic::capture_sources().unwrap_or_default();
    let mut active = mic::preferred(&known, &[]);
    loop {
        let sources = mic::capture_sources().unwrap_or_default();
        if let Some(next) = mic::preferred(&sources, &known) {
            if active.as_deref() != Some(next.as_str()) {
                active = Some(next);
            }
        }
        known = sources;
        let Some(device) = active.clone() else {
            thread::sleep(std::time::Duration::from_secs(1));
            continue;
        };
        let _ = std::fs::write(paths::runtime_dir().join("mic"), &device);
        if let Err(_err) = listen_once(&session, &recognizer, &device, &speaking) {
            thread::sleep(std::time::Duration::from_millis(400));
        }
    }
}

fn listen_once(
    session: &Shared,
    recognizer: &asr::Recognizer,
    device: &str,
    speaking: &std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> anyhow::Result<()> {
    let mut child = mic::start(device)?;
    let mut asr = tinyasr::Session::new(&recognizer.models, &["en"], Default::default());
    let mut was_speaking = false;
    loop {
        let sources = mic::capture_sources().unwrap_or_default();
        if mic::preferred(&sources, &[]).as_deref() != Some(device) {
            let _ = child.kill();
            return Ok(());
        }
        let chunk = mic::read_chunk(&mut child, 1600)?;
        if speaking.load(std::sync::atomic::Ordering::SeqCst) {
            was_speaking = true;
            continue;
        }
        if was_speaking {
            // Drop the speaker tail still in the room after playback ends.
            for _ in 0..8 {
                let _ = mic::read_chunk(&mut child, 1600)?;
            }
            asr = tinyasr::Session::new(&recognizer.models, &["en"], Default::default());
            was_speaking = false;
        }
        for event in asr.push(&chunk) {
            if let tinyasr::Event::Commit(words) = event {
                let text = words
                    .into_iter()
                    .map(|word| word.text)
                    .collect::<Vec<_>>()
                    .join(" ");
                if text.trim().is_empty() {
                    continue;
                }
                let _ = std::fs::write(paths::runtime_dir().join("heard"), text.trim());
                let mut guard = session.lock().expect("session");
                if guard.view.password {
                    continue;
                }
                guard.hear(text.trim());
            }
        }
    }
}

fn idle_watch(session: Shared) {
    let quiet = idle_seconds();
    let mut silent_for = 0u64;
    loop {
        thread::sleep(std::time::Duration::from_secs(1));
        silent_for += 1;
        let mut guard = session.lock().expect("session");
        if guard.view.mode != "idle" || !guard.view.text.is_empty() {
            silent_for = 0;
            if guard.view.bouncing {
                guard.view.bouncing = false;
            }
            continue;
        }
        if silent_for >= quiet {
            guard.view.bouncing = true;
        }
    }
}

fn idle_seconds() -> u64 {
    if let Ok(value) = std::env::var("OLU_IDLE_SECONDS") {
        if let Ok(seconds) = value.parse() {
            return seconds;
        }
    }
    let path = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
        })
        .join("omarchy/shell.json");
    let Ok(text) = std::fs::read_to_string(path) else {
        return 150;
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
        return 150;
    };
    json["idle"]["screensaver"].as_u64().unwrap_or(150)
}

fn serve(listener: TcpListener, session: Shared) {
    for stream in listener.incoming().flatten() {
        let mut stream = stream;
        let mut buf = [0u8; 8192];
        let Ok(n) = stream.read(&mut buf) else { continue };
        let req = String::from_utf8_lossy(&buf[..n]);
        let (status, body) = if req.starts_with("GET /state") {
            let view = session.lock().expect("session").view.clone();
            ("200 OK", serde_json::to_string(&view).unwrap_or_else(|_| "{}".into()))
        } else if req.starts_with("POST /hear") {
            let text = req.split("\r\n\r\n").nth(1).unwrap_or("").trim().to_string();
            let reply = session.lock().expect("session").hear(&text);
            ("200 OK", reply)
        } else if req.starts_with("POST /password") {
            // The password is accepted and then dropped. It is not stored or spoken.
            session.lock().expect("session").clear_password();
            ("200 OK", "ok".into())
        } else {
            ("404 Not Found", "no".into())
        };
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes());
    }
}

fn self_test() -> Result<()> {
    let mut failed = Vec::new();
    let mut passed = Vec::new();

    match workspace::last_workspace() {
        Ok(id) => passed.push(format!("last workspace {id}")),
        Err(err) => failed.push(format!("last workspace: {err}")),
    }

    let theme = theme::Theme::load();
    if theme.background.starts_with('#') && theme.accent.starts_with('#') {
        passed.push("theme colors".into());
    } else {
        failed.push("theme colors".into());
    }

    assert_eq!(intent::parse("stop"), intent::Intent::Stop);
    assert_eq!(intent::parse("clear"), intent::Intent::Clear);
    passed.push("stop and clear commands".into());

    match grok::reply(&[], "Reply with exactly: olu-ok") {
        Ok(text) if text.to_ascii_lowercase().contains("olu-ok") => passed.push("grok typed turn".into()),
        Ok(text) => failed.push(format!("grok unexpected: {text}")),
        Err(err) => failed.push(format!("grok: {err}")),
    }

    let fixture = paths::repo_root().join("fixtures/hello-heart.wav");
    let opened = std::panic::catch_unwind(tts::VoiceEngine::open);
    match opened.unwrap_or_else(|_| Err(anyhow::anyhow!("GPU voice runtime failed to load"))) {
        Ok(voice) => match voice.speak_to_wav("Hello from Olu.", &fixture) {
            Ok(()) => passed.push(format!("heart voice {}", voice.backend)),
            Err(err) => failed.push(format!("heart voice: {err}")),
        },
        Err(err) => failed.push(format!("heart gpu: {err}")),
    }

    if !fixture.exists() {
        let status = std::process::Command::new(std::env::current_exe()?)
            .args(["speak", "Hello from Olu.", &fixture.display().to_string()])
            .env("OLU_ALLOW_CPU_VOICE", "1")
            .env(
                "ORT_DYLIB_PATH",
                paths::data_dir().join("runtime/onnxruntime-linux-x64-1.22.0/lib/libonnxruntime.so"),
            )
            .status()?;
        if status.success() && fixture.exists() {
            passed.push("cpu fixture wav for speech test".into());
        } else {
            failed.push("could not make a speech fixture".into());
        }
    }

    if fixture.exists() {
        match asr::Recognizer::load() {
            Ok(asr) => match asr.transcribe_wav(&fixture) {
                Ok(text) if !text.trim().is_empty() => {
                    passed.push(format!("local speech fixture: {text}"));
                }
                Ok(_) => failed.push("local speech fixture empty".into()),
                Err(err) => failed.push(format!("local speech: {err}")),
            },
            Err(err) => failed.push(format!("speech model: {err}")),
        }
    }

    println!("passed:");
    for item in &passed {
        println!("  {item}");
    }
    println!("failed:");
    for item in &failed {
        println!("  {item}");
    }
    if failed.is_empty() {
        Ok(())
    } else {
        anyhow::bail!("{} checks failed", failed.len())
    }
}

fn read_wav_48k(path: &std::path::Path) -> Result<Vec<f32>> {
    let mut reader = hound::WavReader::open(path)?;
    let spec = reader.spec();
    let mut samples: Vec<f32> = reader
        .samples::<i16>()
        .map(|s| s.unwrap_or(0) as f32 / i16::MAX as f32)
        .collect();
    if spec.channels > 1 {
        samples = samples
            .chunks(spec.channels as usize)
            .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
            .collect();
    }
    if spec.sample_rate != 48_000 {
        let ratio = 48_000f32 / spec.sample_rate as f32;
        let out_len = (samples.len() as f32 * ratio) as usize;
        let mut out = Vec::with_capacity(out_len);
        for i in 0..out_len {
            let src = i as f32 / ratio;
            let idx = src.floor() as usize;
            let a = samples.get(idx).copied().unwrap_or(0.0);
            let b = samples.get(idx + 1).copied().unwrap_or(a);
            out.push(a + (b - a) * (src - idx as f32));
        }
        samples = out;
    }
    Ok(samples)
}

fn reexec_with_runtime() -> Result<()> {
    if std::env::var_os("OLU_RUNTIME_READY").is_some() {
        return Ok(());
    }
    let Ok(lib) = tts::find_runtime() else {
        return Ok(());
    };
    let mut paths = Vec::new();
    if let Some(dir) = lib.parent() {
        paths.push(dir.display().to_string());
    }
    paths.push("/opt/rocm/lib".into());
    if let Some(home) = std::env::var_os("HOME") {
        let torch = std::path::PathBuf::from(home)
            .join(".local/share/aloud/venv-gpu/lib/python3.12/site-packages");
        paths.push(torch.join("_rocm_sdk_libraries/lib").display().to_string());
        paths.push(torch.join("_rocm_sdk_core/lib").display().to_string());
    }
    if let Ok(existing) = std::env::var("LD_LIBRARY_PATH") {
        paths.push(existing);
    }
    let exe = std::env::current_exe()?;
    let err = Command::new(exe)
        .args(std::env::args().skip(1))
        .env("OLU_RUNTIME_READY", "1")
        .env("ORT_DYLIB_PATH", &lib)
        .env("LD_LIBRARY_PATH", paths.join(":"))
        .status()?;
    std::process::exit(err.code().unwrap_or(1));
}
