//! Live checks for the talk desktop. A missing capability fails the check.

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    const RODE: &str = "alsa_input.usb-RODE_Microphones_RODE_NT-USB-00.analog-stereo";
    const HDMI: &str = "alsa_output.pci-0000_26_00.1.hdmi-stereo-extra4";

    #[test]
    fn fade_rules_keep_the_line_until_the_next_line() {
        let qml = std::fs::read_to_string(crate::paths::repo_root().join("qml/Main.qml"))
            .expect("Main.qml");
        assert!(
            qml.contains("Stay fully visible"),
            "fade code no longer keeps the current line visible"
        );
        assert!(
            qml.contains("root.leavingLine = root.shownLine"),
            "fade code no longer fades the old line out when the next line arrives"
        );
        assert!(
            qml.matches("duration: 900").count() >= 2,
            "fade in and fade out are no longer both 900 ms"
        );
    }

    #[test]
    fn live_line_stays_then_fades_when_the_next_line_arrives() {
        let runtime = crate::paths::runtime_dir();
        let silent = runtime.join("silent");
        std::fs::write(&silent, "1").unwrap();
        let endpoint = std::fs::read_to_string(runtime.join("endpoint")).expect("olu endpoint");
        let endpoint = endpoint.trim().trim_start_matches("http://");
        let _ = Command::new("hyprctl")
            .args(["dispatch", &format!("hl.dsp.focus({{ workspace = \"{}\" }})", crate::float::talk_workspace())])
            .status();
        hear(endpoint, "clear");
        std::thread::sleep(Duration::from_millis(1100));
        hear(endpoint, "hotkeys");
        std::thread::sleep(Duration::from_millis(1100));
        let stayed = capture_peak("fade-stay");
        std::thread::sleep(Duration::from_millis(700));
        let stayed_again = capture_peak("fade-stay-later");
        assert!(
            stayed > 180.0 && (stayed - stayed_again).abs() < 8.0,
            "current line did not stay fully visible: {stayed} then {stayed_again}"
        );

        hear(endpoint, "change my settings");
        let out = crate::paths::repo_root().join("dest/live-checks");
        std::fs::create_dir_all(&out).unwrap();
        let mut peaks = Vec::new();
        for index in 0..8 {
            let path = out.join(format!("handoff{index}.png"));
            let status = Command::new("grim")
                .args(["-o", "DP-3", path.to_str().unwrap()])
                .status()
                .expect("grim");
            assert!(status.success(), "could not capture the live window");
            peaks.push(image_peak(&path));
        }
        let _ = std::fs::remove_file(&silent);
        let partial = peaks.iter().any(|peak| *peak > 40.0 && *peak < 190.0);
        assert!(
            partial,
            "handoff never showed a partly faded line: {peaks:?}"
        );
    }

    fn hear(endpoint: &str, text: &str) {
        let mut child = Command::new("curl")
            .args([
                "-sS",
                "-X",
                "POST",
                &format!("http://{endpoint}/hear"),
                "--data",
                text,
            ])
            .stdout(Stdio::null())
            .status()
            .expect("hear");
        assert!(child.success(), "hear {text} failed");
    }

    fn capture_peak(name: &str) -> f32 {
        let path = crate::paths::repo_root()
            .join("dest/live-checks")
            .join(format!("{name}.png"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let status = Command::new("grim")
            .args(["-o", "DP-3", path.to_str().unwrap()])
            .status()
            .expect("grim");
        assert!(status.success(), "could not capture {name}");
        image_peak(&path)
    }

    fn image_peak(path: &std::path::Path) -> f32 {
        // PNG decode without a new crate: ask Python only if needed. Use grim raw? 
        // The live window is checked by brightness of the reading area via a tiny decoder.
        let output = Command::new("python3")
            .args([
                "-c",
                "import sys; from PIL import Image; im=Image.open(sys.argv[1]).convert('RGB'); c=im.crop((1700,980,2900,1300)); vals=sorted(sum(p)/3 for p in c.getdata()); print(vals[int(len(vals)*0.995)])",
                path.to_str().unwrap(),
            ])
            .output()
            .expect("measure fade frame");
        assert!(output.status.success(), "could not measure {}", path.display());
        String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse()
            .expect("brightness")
    }

    #[test]
    fn mic_meter_keeps_updating_while_the_rode_is_unplugged() {
        let path = crate::paths::runtime_dir().join("mic-level");
        let meter_running = Command::new("pgrep")
            .args(["-f", "target/release/olu meter"])
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
        assert!(meter_running, "the mic meter process is not running");
        let mut updates = 0;
        let mut previous = None;
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(500) {
            let modified = std::fs::metadata(&path).expect("mic-level").modified().ok();
            if previous.is_some() && modified != previous {
                updates += 1;
            }
            previous = modified;
            std::thread::sleep(Duration::from_millis(30));
        }
        assert!(
            updates >= 5,
            "mic meter updated only {updates} times in 500 ms"
        );
        let choice = std::fs::read_to_string(crate::paths::runtime_dir().join("mic-choice"))
            .unwrap_or_default();
        assert_eq!(
            choice.trim(),
            RODE,
            "saved microphone is not the RODE: {choice}"
        );
    }

    #[test]
    fn reply_returns_to_listening_after_thinking() {
        unsafe {
            std::env::set_var("OLU_TEST_REPLY", "Ready.");
            std::env::set_var("OLU_SILENT", "1");
        }
        let session = crate::session::Session::new(crate::theme::Theme::load());
        let reply = session.hear("Can you hear me?");
        unsafe {
            std::env::remove_var("OLU_TEST_REPLY");
            std::env::remove_var("OLU_SILENT");
        }
        assert_eq!(reply, "Ready.");
        assert_eq!(session.view().mode, "listening");
    }

    #[test]
    fn hdmi_speakers_stay_awake() {
        let hold = crate::player::SpeakerHold::start().expect("speaker hold");
        std::thread::sleep(Duration::from_millis(1600));
        let state = sink_state();
        hold.stop();
        assert!(
            state.contains("RUNNING"),
            "HDMI sink did not stay awake: {state}"
        );
    }

    #[test]
    fn first_word_reaches_the_hdmi_monitor() {
        let hold = crate::player::SpeakerHold::start().expect("speaker hold");
        std::thread::sleep(Duration::from_millis(800));
        assert!(
            sink_state().contains("RUNNING"),
            "HDMI sink was asleep before playback: {}",
            sink_state()
        );

        let wav = crate::paths::repo_root().join("dest/first-word-check.wav");
        std::fs::create_dir_all(wav.parent().unwrap()).unwrap();
        // Short tone, not a spoken sentence. About 400 ms.
        let rate = 16_000u32;
        let samples: Vec<f32> = (0..rate / 2)
            .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.2)
            .collect();
        crate::tts::write_wav(&wav, &samples, rate).expect("wav");

        let raw = crate::paths::repo_root().join("dest/first-word-check.raw");
        let mut recorder = Command::new("parec")
            .args([
                "--device",
                &format!("{HDMI}.monitor"),
                "--raw",
                "--format",
                "s16le",
                "--rate",
                "16000",
                "--channels",
                "1",
                "--latency-msec",
                "30",
                raw.to_str().unwrap(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("record hdmi monitor");
        std::thread::sleep(Duration::from_millis(250));
        let play_started = Instant::now();
        let mut player = Command::new("pw-play")
            .args(["--target", HDMI, wav.to_str().unwrap()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("play short tone");
        let _ = player.wait();
        std::thread::sleep(Duration::from_millis(200));
        // parec buffers until it is asked to stop, so interrupt it instead of killing it.
        let _ = Command::new("kill")
            .args(["-INT", &recorder.id().to_string()])
            .status();
        let _ = recorder.wait();
        hold.stop();

        let bytes = std::fs::read(&raw).expect("monitor recording");
        let samples: Vec<i16> = bytes
            .chunks_exact(2)
            .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        assert!(
            samples.len() > 1600,
            "HDMI monitor recording was empty"
        );
        let window = 320; // 20 ms
        let mut first = None;
        for (index, chunk) in samples.chunks(window).enumerate() {
            let rms = (chunk.iter().map(|s| (*s as f32) * (*s as f32)).sum::<f32>()
                / chunk.len() as f32)
                .sqrt();
            if rms > 400.0 {
                first = Some(index);
                break;
            }
        }
        let first = first.expect("the HDMI monitor never heard the tone");
        // The recording starts 200 ms before playback. The tone must arrive promptly,
        // not after a long HDMI wake gap.
        let arrived_ms = first as u64 * 20;
        assert!(
            arrived_ms < 700,
            "first sound arrived late on the HDMI monitor at {arrived_ms} ms; play started after {:?}",
            play_started.elapsed()
        );
    }

    fn sink_state() -> String {
        let out = Command::new("pactl")
            .args(["list", "short", "sinks"])
            .output()
            .expect("pactl sinks");
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .find(|line| line.contains(HDMI) && !line.contains("monitor"))
            .unwrap_or("")
            .to_string()
    }
}
