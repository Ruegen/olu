# Olu

Olu is a talk desktop for Omarchy. Switch to it and the ordinary desktop gives way to a quiet theme-colored field with Omi in the center. You speak, and Olu answers out loud.

![Olu talk desktop with Omi in the center](docs/olu.png)

## What it does

Olu uses the last workspace on the focused monitor. The other desktops stay as they are.

Omi sits on the talk screen and shows whether Olu is listening, thinking, or speaking. Speech is recognized on this computer. The recognized text goes to Grok, and Grok's reply is spoken with the Heart voice.

You do not press Enter. Say stop to interrupt a reply. Say clear to close what is on the screen and return to the empty talk desktop.

When you ask to see something, Olu opens it in a floating window over the talk desktop: photos, a diagram, a chart, or a video. The video plays in its own window. The windows have no title bar and no border. Say next to bring the next photo forward. Olu stays visible in the corner unless you ask for fullscreen.

Super+Alt+M opens the talk desktop. Super plus the last desktop number does the same.

## Install

Olu needs Rust, Qt 6 QML, Hyprland, Grok, mpv, and the local models under `~/.local/share/olu/models`. YouTube playback also needs yt-dlp.

```bash
cargo build --release
install -Dm755 target/release/olu ~/.local/bin/olu
```

Bind Super+Alt+M to `olu toggle`. The talk desktop is always the last workspace on the focused monitor.

Speech models: Telegram TinyASR `en-fa` and Silero VAD. Spoken voice: Kokoro Heart (`af_heart`). The voice tries the GPU first. If that GPU path cannot run the model, Heart still speaks from a CPU fallback so a reply is heard.

Tests that do not need a microphone:

```bash
olu self-test
olu say "hello"
olu hear-wav fixtures/hello-heart.wav
```

## Tech

- Rust for the conversation, local speech, Grok, and the Heart voice path
- QML and Qt Quick for the talk screen, Omi, and floating image and diagram windows
- Hyprland for the last workspace, Super+Alt+M, and the floating windows
- mpv for video and YouTube playback

## References

- Omi, the mascot, was created by Taha Hossein Nejad (`tahayvr`): https://github.com/tahayvr/omi
- The Omi code used here is MIT licensed. The Omi design is a derivative of the Omarchy logo, owned by the Omacom Foundation. This project does not claim that the design rights are granted.
- Telegram TinyASR: https://github.com/dkaraush/tinyasr
- Kokoro-82M: https://huggingface.co/hexgrad/Kokoro-82M
- Omarchy: https://omarchy.org
