mod asr;
mod browse;
mod checks;
mod defaults;
mod grid;
mod grok;
mod intent;
mod mic;
mod mood;
mod name;
mod noise;
mod notes;
mod paths;
mod photos;
mod place;
mod playback;
mod player;
mod session;
mod settings;
mod theme;
mod tts;
mod float;
mod hypr;
mod interaction;
mod video;
mod watch;
mod work;
mod workspace;
mod youtube_view;

use anyhow::{Context, Result};
use session::{Session, Shared};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

fn main() -> Result<()> {
    if std::env::var_os("OLU_ALLOW_CPU_VOICE").is_none() {
        reexec_with_runtime()?;
    }
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("workspace") => {
            println!("{}", workspace::last_workspace()?);
        }
        Some("grid") => {
            let started = std::time::Instant::now();
            if args.next().as_deref() == Some("check") {
                let raw = std::io::read_to_string(std::io::stdin()).unwrap_or_default();
                println!("{}", grid::check_placement(&raw));
            } else {
                println!("{}", grid::tool_json());
            }
            eprintln!("grid_ms {}", started.elapsed().as_millis());
        }
        Some("say") => {
            let text = args.collect::<Vec<_>>().join(" ");
            let session = Session::new(theme::Theme::load());
            println!("{}", session.hear(&text));
        }
        Some("settings") => {
            let rest: Vec<String> = args.collect();
            settings::run(&rest)?;
        }
        Some("hear-wav") => {
            let path = args.next().expect("wav path");
            let asr = asr::Recognizer::load()?;
            let text = asr.transcribe_wav(std::path::Path::new(&path))?;
            println!("{text}");
        }
        Some("playback-check") => {
            let path = args.next().expect("monitor wav");
            let other = args.next().unwrap_or_else(|| "skip".into());
            playback_check(std::path::Path::new(&path), &other)?;
        }
        Some("speak") => {
            let text = args.next().expect("text");
            let wav = args.next().expect("wav");
            let voice = tts::VoiceEngine::open()?;
            voice.speak_to_wav(&text, std::path::Path::new(&wav))?;
            println!("{}", voice.backend);
        }
        Some("reply-delay") => {
            let path = args.next().expect("wav path");
            reply_delay(std::path::Path::new(&path))?;
        }
        Some("bench-speak") => {
            let text = args.next().unwrap_or_else(|| "Yes, I can hear you.".into());
            let voice = tts::VoiceEngine::open()?;
            let load_note = voice.backend.clone();
            let first = std::time::Instant::now();
            let samples = voice.speak(&text)?;
            let first_ms = first.elapsed().as_millis();
            let second = std::time::Instant::now();
            let again = voice.speak(&text)?;
            let second_ms = second.elapsed().as_millis();
            println!(
                "backend {load_note} first_ms {first_ms} warm_ms {second_ms} samples {} {}",
                samples.len(),
                again.len()
            );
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
        Some("meter") => mic::meter_loop()?,
        Some("collect") => {
            let request = args.collect::<Vec<_>>().join(" ");
            let request = if request.trim().is_empty() {
                anyhow::bail!("name the site to collect");
            } else {
                request
            };
            println!("{}", browse::collect(&request)?);
        }
        Some("self-test") => self_test()?,
        Some("toggle") | None => {
            if close_running_desktop() {
                return Ok(());
            }
            desktop()?
        }
        Some(other) => anyhow::bail!("unknown command {other}"),
    }
    Ok(())
}

fn reply_delay(path: &std::path::Path) -> Result<()> {
    grok::ensure_local();
    let asr = asr::Recognizer::load()?;
    let mut samples = asr::Recognizer::wav_samples(path)?;
    samples.extend(std::iter::repeat(0.0).take(16_000));
    let session = Session::new(theme::Theme::load());
    let mut asr_session = tinyasr::Session::new(&asr.models, &["en"], Default::default());
    let mut committed = None;
    let mut commit_at = None;
    for chunk in samples.chunks(1600) {
        for event in asr_session.push(chunk) {
            if let tinyasr::Event::Commit(words) = event {
                let text = words
                    .into_iter()
                    .map(|word| word.text)
                    .collect::<Vec<_>>()
                    .join(" ");
                if !text.trim().is_empty() {
                    committed = Some(text);
                    commit_at = Some(std::time::Instant::now());
                    break;
                }
            }
        }
        if commit_at.is_some() {
            break;
        }
    }
    if commit_at.is_none() {
        for event in asr_session.finish() {
            if let tinyasr::Event::Commit(words) = event {
                let text = words
                    .into_iter()
                    .map(|word| word.text)
                    .collect::<Vec<_>>()
                    .join(" ");
                if !text.trim().is_empty() {
                    committed = Some(text);
                    commit_at = Some(std::time::Instant::now());
                }
            }
        }
    }
    let heard = committed.context("speech was not committed")?;
    let commit_at = commit_at.context("speech was not committed")?;
    let commit_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis().saturating_sub(commit_at.elapsed().as_millis()))
        .unwrap_or(0);
    let _ = std::fs::remove_file(paths::runtime_dir().join("reply-started"));
    let session = std::sync::Arc::new(session);
    let worker = session.clone();
    let heard_for_reply = heard.clone();
    let handle = std::thread::spawn(move || worker.hear(&heard_for_reply));
    let mut shown = String::new();
    let mut audio_at = None;
    while audio_at.is_none() && !handle.is_finished() {
        if paths::runtime_dir().join("reply-started").exists() {
            if audio_at.is_none() {
                audio_at = Some(std::time::Instant::now());
            }
            shown = session.view().text;
            if !shown.is_empty() {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let reply = handle.join().unwrap_or_else(|_| String::new());
    if audio_at.is_none() && paths::runtime_dir().join("reply-started").exists() {
        shown = session.view().text;
        audio_at = Some(std::time::Instant::now());
    }
    let audio_at = audio_at.context("reply audio did not start")?;
    if shown.is_empty() {
        shown = session.view().text;
    }
    let started_ms = std::fs::read_to_string(paths::runtime_dir().join("reply-started"))
        .ok()
        .and_then(|text| text.trim().parse::<u128>().ok())
        .unwrap_or(commit_ms);
    let delay_ms = started_ms.saturating_sub(commit_ms);
    let _ = (audio_at, commit_at);
    println!("heard: {heard}\nreply: {reply}\nshown: {shown}\ndelay_ms: {delay_ms}");
    Ok(())
}

fn remove_old_browser_profiles() {
    let runtime = paths::runtime_dir();
    for name in ["youtube-chrome", "chromium-headless", "browse-dom.html", "youtube-search.html"] {
        let path = runtime.join(name);
        if path.is_dir() {
            let _ = std::fs::remove_dir_all(&path);
        } else if path.is_file() {
            let _ = std::fs::remove_file(&path);
        }
    }
}

fn close_running_desktop() -> bool {
    let runtime = paths::runtime_dir();
    let pid = std::fs::read_to_string(runtime.join("desktop-pid"))
        .ok()
        .and_then(|text| text.trim().parse::<i32>().ok())
        .filter(|pid| *pid > 1 && std::path::Path::new(&format!("/proc/{pid}")).exists())
        .or_else(live_talk_pid);
    let Some(pid) = pid else {
        return false;
    };
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).unwrap_or_default();
    let cmd = std::fs::read_to_string(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let exe_name = exe
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .trim_end_matches(" (deleted)");
    let arg0 = cmd.split('\0').next().unwrap_or("");
    let arg_name = std::path::Path::new(arg0)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    if (exe_name != "olu" && arg_name != "olu") || !cmd.contains("toggle") {
        return false;
    }
    let previous = workspace::return_workspace().or_else(|| {
        std::fs::read_to_string(runtime.join("return-workspace"))
            .ok()
            .and_then(|text| text.trim().parse().ok())
    });
    let _ = Command::new("hyprctl")
        .args(["dispatch", "hl.dsp.window.close({ window = \"title:Olu\" })"])
        .status();
    let _ = Command::new("hyprctl")
        .args(["dispatch", "hl.dsp.window.close({ window = \"title:olu-omi\" })"])
        .status();
    let _ = std::fs::write(runtime.join("quit"), "1");
    if !wait_pid_exit(pid, Duration::from_secs(4)) {
        let _ = Command::new("kill").args(["-TERM", &pid.to_string()]).status();
        let _ = wait_pid_exit(pid, Duration::from_secs(4));
    }
    if let Some(prev) = previous {
        let _ = workspace::focus(prev);
    }
    true
}

fn desktop() -> Result<()> {
    crate::interaction::write("desktop-start", "talk desktop opening");
    block_quit_signals();
    watch_quit_signal();
    if let Ok(previous) = workspace::active_workspace() {
        workspace::remember_return(previous);
        let _ = std::fs::write(paths::runtime_dir().join("return-workspace"), previous.to_string());
    }
    if let Some(name) = workspace::focused_monitor_name() {
        workspace::remember_monitor(&name);
    }
    let talk = workspace::last_workspace()?;
    workspace::remember(talk);
    workspace::focus(talk)?;
    // Focusing Olu can free the empty desktop the user was on, so the last slot is chosen again.
    if let Ok(again) = workspace::last_workspace() {
        if again != talk {
            workspace::remember(again);
            let _ = workspace::focus(again);
        }
    }
    let _ = std::fs::remove_file(paths::runtime_dir().join("quit"));
    let _ = std::fs::write(paths::runtime_dir().join("desktop-pid"), std::process::id().to_string());
    remove_old_browser_profiles();
    grok::ensure_local();
    let _ = std::fs::remove_file(paths::runtime_dir().join("speakers-ready"));
    // Omi waits until a speaker that is present can play. HDMI is not required.
    let speakers = player::SpeakerHold::start().ok();
    let mut meter_command = Command::new(std::env::current_exe()?);
    meter_command
        .arg("meter")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    std::os::unix::process::CommandExt::process_group(&mut meter_command, 0);
    let mut meter = meter_command.spawn()?;
    let session: Shared = Arc::new(Session::new(theme::Theme::load()));
    let started = (|| -> Result<(TcpListener, u16)> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        Ok((listener, port))
    })();
    let (listener, port) = match started {
        Ok(ready) => ready,
        Err(err) => {
            stop_partial(&mut meter, speakers.as_ref(), None, None);
            return Err(err);
        }
    };
    let runtime = paths::runtime_dir();
    if let Err(err) = std::fs::create_dir_all(&runtime)
        .and_then(|_| std::fs::write(runtime.join("endpoint"), format!("http://127.0.0.1:{port}")))
        .and_then(|_| std::fs::write(runtime.join("desktop-live"), "1"))
    {
        stop_partial(&mut meter, speakers.as_ref(), None, None);
        return Err(err.into());
    }
    if let Err(err) = hypr::start() {
        stop_partial(&mut meter, speakers.as_ref(), None, None);
        return Err(err);
    }
    watch_theme();
    watch_mic();
    watch::bump_state();
    float::install_rules();
    let mut omi = match float::start_omi() {
        Ok(omi) => omi,
        Err(err) => {
            stop_meter(&mut meter);
            let _ = meter.wait();
            if let Some(hold) = speakers.as_ref() {
                hold.stop();
            }
            return Err(err);
        }
    };
    let (hear_tx, hear_rx) = mpsc::channel::<HearJob>();
    let reply_session = session.clone();
    thread::spawn(move || reply_loop(reply_session, hear_rx));
    let server_session = session.clone();
    let server_tx = hear_tx.clone();
    thread::spawn(move || serve(listener, server_session, server_tx));
    let idle_session = session.clone();
    thread::spawn(move || idle_watch(idle_session));
    let mic_session = session.clone();
    let mic_tx = hear_tx.clone();
    thread::spawn(move || listen(mic_session, mic_tx));
    let mut inhibit = Command::new("systemd-inhibit")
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
        .spawn()
        .ok();
    let quit_flag = paths::runtime_dir().join("quit");
    thread::spawn(move || {
        let Some(dir) = quit_flag.parent().map(|dir| dir.to_path_buf()) else {
            return;
        };
        let Ok(watch) = watch::DirWatch::open(&dir) else {
            return;
        };
        while !quit_flag.exists() {
            if watch.wait_names().is_err() {
                break;
            }
        }
        let _ = Command::new("hyprctl")
            .args(["dispatch", "hl.dsp.window.close({ window = \"title:Olu\" })"])
            .status();
    });

    let greet_tx = hear_tx;
    thread::spawn(move || {
        if wait_until_greeting_ready() {
            let _ = greet_tx.send(HearJob::Greet);
        }
    });

    let root = paths::repo_root();
    let mut child = match Command::new("qml6")
        .arg(root.join("qml/Main.qml"))
        .arg("--")
        .arg(paths::runtime_dir())
        .env("QML_XHR_ALLOW_FILE_READ", "1")
        .env("OLU_ROOT", root.display().to_string())
        .stdin(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(err) => {
            stop_partial(&mut meter, speakers.as_ref(), Some(&mut omi), inhibit.as_mut());
            return Err(err.into());
        }
    };
    let _ = child.wait();
    if let Some(prev) = workspace::return_workspace() {
        let _ = workspace::focus(prev);
    }
    let _ = omi.kill();
    let _ = omi.wait();
    crate::youtube_view::stop();
    crate::float::clear();
    crate::float::clear_rules();
    let _ = std::fs::remove_file(paths::runtime_dir().join("desktop-live"));
    let _ = std::fs::remove_file(paths::runtime_dir().join("desktop-pid"));
    stop_meter(&mut meter);
    if let Some(inhibit) = inhibit.as_mut() {
        let _ = inhibit.kill();
        let _ = inhibit.wait();
    }
    if let Some(hold) = speakers.as_ref() {
        hold.stop();
    }
    Ok(())
}

enum HearJob {
    Greet,
    Text {
        text: String,
        reply: Option<mpsc::Sender<String>>,
    },
    Password,
}

fn reply_loop(session: Shared, jobs: mpsc::Receiver<HearJob>) {
    for job in jobs {
        match job {
            HearJob::Greet => session.greet(),
            HearJob::Password => session.clear_password(),
            HearJob::Text { text, reply } => {
                if session.password_open() {
                    if let Some(reply) = reply {
                        let _ = reply.send(String::new());
                    }
                    continue;
                }
                let answer = session.hear(&text);
                if let Some(reply) = reply {
                    let _ = reply.send(answer);
                }
            }
        }
    }
}

fn listen(session: Shared, hear_tx: mpsc::Sender<HearJob>) {
    let Ok(recognizer) = asr::Recognizer::load() else {
        return;
    };
    let speaking = session.player.speaking_flag();
    mic::start_device_watch();
    let mut known = mic::capture_sources().unwrap_or_default();
    let mut active = mic::preferred(&known, &[]);
    loop {
        let seen = mic::device_gen();
        let sources = mic::capture_sources().unwrap_or_default();
        if let Some(next) = mic::preferred(&sources, &known) {
            if active.as_deref() != Some(next.as_str()) {
                active = Some(next);
            }
        }
        known = sources.clone();
        // The corner icon means the external mic is unplugged. An onboard input does not count.
        session.set_mic_live(mic::external_present(&sources));
        let Some(device) = active.clone() else {
            mic::wait_device_change(seen);
            continue;
        };
        let _ = std::fs::write(paths::runtime_dir().join("mic"), &device);
        crate::interaction::write(
            "listen-device",
            &format!(
                "{device} external={}",
                mic::external_present(&sources)
            ),
        );
        if let Err(err) = listen_once(&session, &recognizer, &device, &speaking, &hear_tx, &known) {
            session.set_recognizing(false);
            crate::interaction::write("listen-stopped", &err.to_string());
            if mic::device_gen() == seen {
                crate::interaction::write(
                    "listen-waiting",
                    "microphone read stopped until the input device changes",
                );
                mic::wait_device_change(seen);
            }
        }
    }
}

fn listen_once(
    session: &Shared,
    recognizer: &asr::Recognizer,
    device: &str,
    speaking: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    hear_tx: &mpsc::Sender<HearJob>,
    known: &[mic::Source],
) -> anyhow::Result<()> {
    let mut pcm = mic::connect_pcm()?;
    crate::interaction::write("mic-connected", device);
    let mut monitor = mic::connect_monitor().ok();
    if monitor.is_none() {
        crate::interaction::write("monitor-missing", "speaker monitor did not connect");
    }
    let mut asr = tinyasr::Session::new(&recognizer.models, &["en"], Default::default());
    let mut playback_asr = tinyasr::Session::new(&recognizer.models, &["en"], Default::default());
    let mut playback_tail = playback::PlaybackTail::new();
    let mut playback_turn = String::new();
    let mut seen_devices = mic::device_gen();
    let mut turn = String::new();
    let mut last_voice = Instant::now();
    let mut heard_voice = false;
    let mut mix = playback::Mix::new();
    let mut stopped_for_voice = false;
    let mut speech = asr::SpeechWatch::new();
    let mut open_text = false;
    // After words are recognized, a shorter quiet ends the turn.
    // A pause inside the sentence still keeps it open while recognition continues.
    const END_SILENCE: Duration = Duration::from_millis(700);
    session.set_mode("listening");
    session.set_recognizing(false);
    loop {
        if mic::device_gen() != seen_devices {
            seen_devices = mic::device_gen();
            let sources = mic::capture_sources().unwrap_or_default();
            session.set_mic_live(mic::external_present(&sources));
            if mic::preferred(&sources, known).as_deref() != Some(device) {
                return Ok(());
            }
        }
        let chunk = match mic::read_pcm(&mut pcm, 1600) {
            Ok(chunk) => chunk,
            Err(err) => {
                crate::interaction::write("mic-read-failed", &err.to_string());
                return Err(err);
            }
        };
        let played = match monitor.as_mut() {
            Some(stream) => mic::read_pcm(stream, 1600).unwrap_or_else(|_| vec![0.0; 1600]),
            None => vec![0.0; 1600],
        };
        // Video playback stays on screen. Listening does not pause just because a clip is up.
        let video_up = playback::video_playing();
        if video_up {
            playback_tail.push(&played, mic::chunk_level(&played) > 0.04);
            for event in playback_asr.push(&played) {
                if let tinyasr::Event::Commit(words) = event {
                    let text = words
                        .into_iter()
                        .map(|word| word.text)
                        .collect::<Vec<_>>()
                        .join(" ");
                    if !text.trim().is_empty() {
                        if !playback_turn.is_empty() {
                            playback_turn.push(' ');
                        }
                        playback_turn.push_str(text.trim());
                        playback::note_playback_match(&playback_turn);
                    }
                }
            }
        }
        let speaking_now =
            speaking.load(std::sync::atomic::Ordering::SeqCst) || mic::playback_active();
        let mode = session.mode();
        let busy = speaking_now || mode == "speaking" || mode == "thinking" || mode == "working";
        mix.push_monitor(&played);
        // Olu's own speech and video sound are on the speaker monitor.
        // Remove that mix before deciding that a person started talking.
        let chunk = if speaking_now || video_up {
            mix.clean(&chunk).0
        } else {
            chunk
        };
        if mic::chunk_level(&chunk) > 0.08 {
            if !heard_voice {
                crate::interaction::write(
                    "hearing",
                    &format!("level {:.3}", mic::chunk_level(&chunk)),
                );
            }
            // Room noise can stay above this level. Once words are recognized,
            // only newer recognition may keep the turn open.
            if turn.trim().is_empty() {
                last_voice = Instant::now();
            }
            heard_voice = true;
            if !speaking_now {
                session.set_mode("listening");
            }
        }
        // The spinner follows the detector that starts decoding, not the words that come back later.
        let speaking_speech = recognizer.speech_in(&mut speech, &chunk);
        if speaking_speech {
            session.set_recognizing(true);
        }
        for event in asr.push(&chunk) {
            match event {
                tinyasr::Event::Commit(words) => {
                    let text = words
                        .into_iter()
                        .map(|word| word.text)
                        .collect::<Vec<_>>()
                        .join(" ");
                    open_text = false;
                    if !text.trim().is_empty() {
                        crate::interaction::write("recognized-words", text.trim());
                        if !turn.is_empty() {
                            turn.push(' ');
                        }
                        turn.push_str(text.trim());
                        last_voice = Instant::now();
                        heard_voice = true;
                        if busy
                            && !stopped_for_voice
                            && user_interruption(turn.trim(), &playback_turn, video_up)
                        {
                            session.interrupt();
                            stopped_for_voice = true;
                            crate::interaction::write("interrupt", turn.trim());
                        }
                    }
                }
                tinyasr::Event::Partial { open, tail } => {
                    open_text = !open.is_empty() || !tail.is_empty();
                    if open_text {
                        last_voice = Instant::now();
                        heard_voice = true;
                        let partial = open
                            .iter()
                            .chain(tail.iter())
                            .map(|word| word.text.as_str())
                            .collect::<Vec<_>>()
                            .join(" ");
                        if busy
                            && !stopped_for_voice
                            && user_interruption(partial.trim(), &playback_turn, video_up)
                        {
                            session.interrupt();
                            stopped_for_voice = true;
                            crate::interaction::write("interrupt", partial.trim());
                        }
                    }
                }
                _ => {}
            }
        }
        // Still decoding while speech is present, or while words are not final yet.
        session.set_recognizing(speaking_speech || open_text);
        // Wait until the speaker has actually stopped, then take the whole turn.
        if heard_voice && !turn.trim().is_empty() && last_voice.elapsed() >= END_SILENCE {
            let text = turn.trim().to_string();
            turn.clear();
            heard_voice = false;
            session.set_recognizing(false);
            open_text = false;
            speech.reset();
            asr = tinyasr::Session::new(&recognizer.models, &["en"], Default::default());
            if heard_own_voice(&text) || session.password_open() {
                let reason = if session.password_open() {
                    "password"
                } else {
                    "own-voice"
                };
                crate::interaction::write("ignored", &format!("{reason} {text}"));
                stopped_for_voice = false;
                continue;
            }
            if video_up && command_from_playback(recognizer, &text, &playback_turn, &playback_tail) {
                let _ = std::fs::write(paths::runtime_dir().join("heard-ignored"), &text);
                crate::interaction::write("ignored", &format!("playback {text}"));
                session.set_mode("listening");
                stopped_for_voice = false;
                continue;
            }
            let _ = std::fs::write(paths::runtime_dir().join("heard"), &text);
            crate::interaction::write("heard", &text);
            // Thinking eyes are the visible sign that the turn was accepted.
            session.set_mode("thinking");
            let _ = hear_tx.send(HearJob::Text {
                text,
                reply: None,
            });
            stopped_for_voice = false;
        }
    }
}

/// Feed a recorded speaker-monitor wav through the same reject path used while listening.
fn playback_check(path: &std::path::Path, other: &str) -> Result<()> {
    let recognizer = asr::Recognizer::load()?;
    let samples = asr::Recognizer::wav_samples(path)?;
    let played = recognizer.transcribe_samples(&samples)?;
    playback::write_video_flag(true, false);
    if !played.trim().is_empty() {
        playback::note_playback_match(&played);
    }
    let mut tail = playback::PlaybackTail::new();
    for chunk in samples.chunks(1600) {
        tail.push(chunk, mic::chunk_level(chunk) > 0.04);
    }
    let video_heard = played.trim().to_string();
    let ignored = !video_heard.is_empty()
        && command_from_playback(&recognizer, &video_heard, &video_heard, &tail);
    let other_ignored = command_from_playback(&recognizer, other, &video_heard, &tail);
    let other_intent = format!("{:?}", intent::parse(other));
    let video_intent = format!("{:?}", intent::parse(&video_heard));
    println!("monitor_heard: {video_heard}");
    println!("video_intent: {video_intent}");
    println!("video_command_ignored: {ignored}");
    println!("other_command: {other}");
    println!("other_intent: {other_intent}");
    println!("other_command_ignored: {other_ignored}");
    playback::write_video_flag(false, true);
    if video_heard.is_empty() {
        anyhow::bail!("the speaker monitor recording had no speech");
    }
    if !ignored {
        anyhow::bail!("a line spoken by the playback was not ignored");
    }
    if other_ignored {
        anyhow::bail!("the separate command was rejected as playback");
    }
    Ok(())
}

fn command_from_playback(
    recognizer: &asr::Recognizer,
    heard: &str,
    playback_turn: &str,
    tail: &playback::PlaybackTail,
) -> bool {
    if playback::heard_from_playback(heard) || playback::texts_match(heard, playback_turn) {
        return true;
    }
    if !tail.recent_voice() {
        return false;
    }
    let played = recognizer
        .transcribe_samples(&tail.samples())
        .unwrap_or_default();
    if !played.trim().is_empty() {
        playback::note_playback_match(&played);
    }
    playback::texts_match(heard, &played)
}

fn user_interruption(heard: &str, playback_turn: &str, video_up: bool) -> bool {
    let heard = heard.trim();
    if heard.is_empty() || heard_own_voice(heard) {
        return false;
    }
    // Video words are rejected from the playback transcript already collected.
    // The slower tail transcription stays on the finished turn, not on the interrupt.
    if video_up
        && (playback::heard_from_playback(heard) || playback::texts_match(heard, playback_turn))
    {
        return false;
    }
    true
}

fn heard_own_voice(heard: &str) -> bool {
    let spoken = std::fs::read_to_string(paths::runtime_dir().join("last-spoken")).unwrap_or_default();
    let heard_n = normalize_heard(heard);
    let spoken_n = normalize_heard(&spoken);
    if heard_n.is_empty() || spoken_n.is_empty() {
        return false;
    }
    spoken_n.contains(&heard_n) || heard_n.contains(&spoken_n)
}

fn normalize_heard(text: &str) -> String {
    text.chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || ch.is_ascii_whitespace())
        .flat_map(|ch| ch.to_lowercase())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn watch_mic() {
    thread::spawn(|| {
        let dir = paths::runtime_dir();
        let _ = std::fs::create_dir_all(&dir);
        let Ok(watch) = watch::DirWatch::open(&dir) else {
            return;
        };
        loop {
            let Ok(names) = watch.wait_names() else {
                break;
            };
            if names.iter().any(|name| name == "mic-level") {
                crate::watch::bump_mic();
            }
        }
    });
}

fn watch_theme() {
    thread::spawn(|| {
        let path = paths::theme_colors();
        let Some(dir) = path.parent().map(|dir| dir.to_path_buf()) else {
            return;
        };
        loop {
            let status = Command::new("inotifywait")
                .args(["-q", "-e", "close_write,moved_to,create", dir.to_str().unwrap_or("")])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if status.is_err() {
                break;
            }
            crate::watch::bump_state();
        }
    });
}

fn stop_meter(meter: &mut std::process::Child) {
    let pid = meter.id() as i32;
    if pid > 1 {
        unsafe { kill(-pid, 15) };
    }
    let _ = meter.wait();
}

unsafe extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
}

fn stop_partial(
    meter: &mut std::process::Child,
    speakers: Option<&player::SpeakerHold>,
    omi: Option<&mut std::process::Child>,
    inhibit: Option<&mut std::process::Child>,
) {
    if let Some(omi) = omi {
        let _ = omi.kill();
        let _ = omi.wait();
    }
    crate::youtube_view::stop();
    crate::float::clear();
    crate::float::clear_rules();
    let _ = std::fs::remove_file(paths::runtime_dir().join("desktop-live"));
    let _ = std::fs::remove_file(paths::runtime_dir().join("desktop-pid"));
    stop_meter(meter);
    if let Some(inhibit) = inhibit {
        let _ = inhibit.kill();
        let _ = inhibit.wait();
    }
    if let Some(hold) = speakers {
        hold.stop();
    }
}

fn live_talk_pid() -> Option<i32> {
    let live = paths::runtime_dir().join("desktop-live").exists();
    let window = hypr_has_olu_window();
    if !live && !window {
        return None;
    }
    let me = std::process::id() as i32;
    let parent = parent_pid(me);
    let entries = std::fs::read_dir("/proc").ok()?;
    for entry in entries.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<i32>() else {
            continue;
        };
        // The runtime re-exec leaves a parent `olu toggle` waiting on this process.
        if pid == me || pid == parent || pid <= 1 {
            continue;
        }
        let cmd = std::fs::read_to_string(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        let arg0 = cmd.split('\0').next().unwrap_or("");
        let arg_name = std::path::Path::new(arg0)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        if arg_name == "olu" && cmd.contains("toggle") {
            return Some(pid);
        }
    }
    None
}

fn parent_pid(pid: i32) -> i32 {
    let Ok(status) = std::fs::read_to_string(format!("/proc/{pid}/status")) else {
        return 0;
    };
    status
        .lines()
        .find_map(|line| line.strip_prefix("PPid:"))
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0)
}

fn hypr_has_olu_window() -> bool {
    let Ok(out) = Command::new("hyprctl").args(["clients", "-j"]).output() else {
        return false;
    };
    let Ok(clients) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return false;
    };
    clients.as_array().into_iter().flatten().any(|client| {
        let title = client["title"].as_str().unwrap_or("");
        title == "Olu" || title == "olu-omi" || title.contains("olu-asset")
    })
}

fn wait_until_greeting_ready() -> bool {
    let runtime = paths::runtime_dir();
    let ready = runtime.join("speakers-ready");
    while !ready.exists() {
        let status = Command::new("inotifywait")
            .args([
                "-q",
                "-e",
                "create,close_write,moved_to",
                runtime.to_str().unwrap_or(""),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if status.is_err() {
            return false;
        }
    }
    crate::hypr::wait_for_title("Olu", Duration::from_secs(8)).is_ok()
}

fn wait_pid_exit(pid: i32, timeout: Duration) -> bool {
    let fd = unsafe { pidfd_open(pid, 0) };
    if fd < 0 {
        return !std::path::Path::new(&format!("/proc/{pid}")).exists();
    }
    let mut poll = PollFd {
        fd,
        events: 1,
        revents: 0,
    };
    let ms = timeout.as_millis().min(i32::MAX as u128) as i32;
    let ready = unsafe { libc_poll(&mut poll, 1, ms) };
    unsafe {
        libc_close(fd);
    }
    ready > 0 || !std::path::Path::new(&format!("/proc/{pid}")).exists()
}

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

#[repr(C)]
struct SigSet {
    bits: [u64; 16],
}

fn block_quit_signals() {
    unsafe {
        let mut set = SigSet { bits: [0; 16] };
        sigemptyset(&mut set);
        sigaddset(&mut set, 2);
        sigaddset(&mut set, 15);
        pthread_sigmask(0, &set, std::ptr::null_mut());
    }
}

fn watch_quit_signal() {
    thread::spawn(|| {
        unsafe {
            let mut set = SigSet { bits: [0; 16] };
            sigemptyset(&mut set);
            sigaddset(&mut set, 2);
            sigaddset(&mut set, 15);
            let mut caught = 0;
            if sigwait(&set, &mut caught) == 0 {
                let _ = std::fs::write(paths::runtime_dir().join("quit"), "1");
                let _ = Command::new("hyprctl")
                    .args(["dispatch", "hl.dsp.window.close({ window = \"title:Olu\" })"])
                    .status();
            }
        }
    });
}

unsafe extern "C" {
    fn pidfd_open(pid: i32, flags: u32) -> i32;
    #[link_name = "poll"]
    fn libc_poll(fds: *mut PollFd, nfds: u64, timeout: i32) -> i32;
    #[link_name = "close"]
    fn libc_close(fd: i32) -> i32;
    fn sigemptyset(set: *mut SigSet) -> i32;
    fn sigaddset(set: *mut SigSet, sig: i32) -> i32;
    fn pthread_sigmask(how: i32, set: *const SigSet, old: *mut SigSet) -> i32;
    fn sigwait(set: *const SigSet, sig: *mut i32) -> i32;
}

fn idle_watch(session: Shared) {
    let quiet = Duration::from_secs(idle_seconds());
    loop {
        let seen = watch::state_seq();
        match session.idle_wait(quiet) {
            Some(left) => {
                let _ = watch::wait_state_for(seen, left);
            }
            None => {
                let _ = watch::wait_state(seen);
            }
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

fn serve(listener: TcpListener, session: Shared, hear_tx: mpsc::Sender<HearJob>) {
    for stream in listener.incoming().flatten() {
        let session = session.clone();
        let hear_tx = hear_tx.clone();
        thread::spawn(move || handle_http(stream, session, hear_tx));
    }
}

fn handle_http(
    mut stream: std::net::TcpStream,
    session: Shared,
    hear_tx: mpsc::Sender<HearJob>,
) {
    let mut buf = [0u8; 8192];
    let Ok(n) = stream.read(&mut buf) else { return };
    let req = String::from_utf8_lossy(&buf[..n]);
    let mut reply_seq = None;
    let (status, body) = if req.starts_with("GET /state") {
        if let Some(seen) = query_u64(&req, "after") {
            if seen == watch::state_seq() {
                let _ = watch::wait_state(seen);
            }
        }
        let mut view = serde_json::to_value(session.view()).unwrap_or_else(|_| serde_json::json!({}));
        view["seq"] = serde_json::json!(watch::state_seq());
        if let Some(id) = workspace::held() {
            view["last_slot"] = serde_json::json!(workspace::slot_of(id));
        }
        view["speakers_ready"] = serde_json::json!(
            paths::runtime_dir().join("speakers-ready").exists()
        );
        reply_seq = Some(watch::state_seq());
        (
            "200 OK",
            serde_json::to_string(&view).unwrap_or_else(|_| "{}".into()),
        )
    } else if req.starts_with("GET /mic") {
        if let Some(seen) = query_u64(&req, "after") {
            if seen == watch::mic_seq() {
                let _ = watch::wait_mic(seen);
            }
        }
        let (live, level) = crate::mic::read_meter().unwrap_or((false, 0.0));
        reply_seq = Some(watch::mic_seq());
        (
            "200 OK",
            format!(
                "{{\"seq\":{},\"live\":{},\"level\":{}}}",
                watch::mic_seq(),
                live,
                level
            ),
        )
    } else if req.starts_with("GET /asset") {
        if let Some(seen) = query_u64(&req, "after") {
            if seen == watch::asset_seq() {
                let _ = watch::wait_asset(seen);
            }
        }
        let name = query_value(&req, "name").unwrap_or_default();
        let path = paths::runtime_dir().join("assets").join(format!("{name}.json"));
        let spec = std::fs::read_to_string(path).unwrap_or_else(|_| "{}".into());
        let mut body = serde_json::from_str::<serde_json::Value>(&spec).unwrap_or_else(|_| serde_json::json!({}));
        body["seq"] = serde_json::json!(watch::asset_seq());
        reply_seq = Some(watch::asset_seq());
        (
            "200 OK",
            serde_json::to_string(&body).unwrap_or_else(|_| "{}".into()),
        )
    } else if req.starts_with("GET /omi-place") {
        if let Some(seen) = query_u64(&req, "after") {
            if seen == watch::omi_seq() {
                let _ = watch::wait_omi(seen);
            }
        }
        let place = std::fs::read_to_string(paths::runtime_dir().join("omi-place.json"))
            .unwrap_or_else(|_| "{}".into());
        let mut body = serde_json::from_str::<serde_json::Value>(&place).unwrap_or_else(|_| serde_json::json!({}));
        body["seq"] = serde_json::json!(watch::omi_seq());
        reply_seq = Some(watch::omi_seq());
        (
            "200 OK",
            serde_json::to_string(&body).unwrap_or_else(|_| "{}".into()),
        )
    } else if req.starts_with("POST /hear") {
        let text = req.split("\r\n\r\n").nth(1).unwrap_or("").trim().to_string();
        let (reply_tx, reply_rx) = mpsc::channel();
        let sent = hear_tx.send(HearJob::Text {
            text,
            reply: Some(reply_tx),
        });
        let reply = if sent.is_ok() {
            reply_rx.recv().unwrap_or_default()
        } else {
            String::new()
        };
        ("200 OK", reply)
    } else if req.starts_with("POST /workspace") {
        let slot = req
            .split("\r\n\r\n")
            .nth(1)
            .unwrap_or("")
            .trim()
            .parse::<i64>()
            .unwrap_or(0);
        if (1..=10).contains(&slot) {
            let _ = workspace::focus_slot(slot);
        }
        ("200 OK", "ok".into())
    } else if req.starts_with("POST /omi-place") {
        let body = req.split("\r\n\r\n").nth(1).unwrap_or("").trim();
        if !body.is_empty() {
            let previous = std::fs::read_to_string(paths::runtime_dir().join("omi-place.json")).unwrap_or_default();
            let _ = std::fs::write(paths::runtime_dir().join("omi-place.json"), body);
            if previous != body {
                float::follow_omi();
                watch::bump_omi();
            }
        }
        ("200 OK", "ok".into())
    } else if req.starts_with("POST /fade-done") {
        let body = req.split("\r\n\r\n").nth(1).unwrap_or("").trim();
        let name = body.split_whitespace().next().unwrap_or("");
        if !name.is_empty() && name.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-') {
            let path = float::fade_done_file(name);
            let _ = std::fs::write(path, body);
        }
        ("200 OK", "ok".into())
    } else if req.starts_with("POST /password") {
        // The password is accepted and then dropped. It is not stored or spoken.
        let _ = hear_tx.send(HearJob::Password);
        ("200 OK", "ok".into())
    } else {
        ("404 Not Found", "no".into())
    };
    let seq_header = reply_seq
        .map(|seq| format!("X-Olu-Seq: {seq}\r\n"))
        .unwrap_or_default();
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{seq_header}Connection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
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

fn query_value(req: &str, key: &str) -> Option<String> {
    let line = req.lines().next()?;
    let path = line.split_whitespace().nth(1)?;
    let query = path.split_once('?')?.1;
    for pair in query.split('&') {
        let (name, value) = pair.split_once('=')?;
        if name == key {
            return Some(value.to_string());
        }
    }
    None
}

fn query_u64(req: &str, key: &str) -> Option<u64> {
    query_value(req, key)?.parse().ok()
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
        let lib_root = std::path::PathBuf::from(home).join(".local/share/aloud/venv-gpu/lib");
        if let Ok(entries) = std::fs::read_dir(&lib_root) {
            for entry in entries.flatten() {
                let site = entry.path().join("site-packages");
                if site.is_dir() {
                    paths.push(site.join("_rocm_sdk_libraries/lib").display().to_string());
                    paths.push(site.join("_rocm_sdk_core/lib").display().to_string());
                }
            }
        }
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
