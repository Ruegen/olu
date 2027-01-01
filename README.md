# Olu

Olu is a talk desktop for Omarchy. It is the desktop the agent uses: a quiet theme-colored field on its own workspace, with floating windows for whatever the answer needs.

Omi is the character on that desktop. Omi is who you talk to. The desktop is Olu. The character represents the agent, and shows whether it is listening, thinking, or speaking.

![Olu talk desktop with Omi in the center](docs/olu.png)

## What it does

Olu uses the desktop after the others on the focused monitor. The bar always shows desktops 1 through 5, so Olu starts on 6. If another desktop 7 is open, Olu moves to 8. The other desktops stay as they are.

You speak, and the reply is spoken with the Heart voice. Speech is recognized on this computer. The recognized text goes to Grok.

You do not press Enter. Say stop to interrupt a reply. Say clear to close what is on the screen and return to the empty talk desktop.

Say a request such as "add the mail integration" and the agent looks on this computer for a matching MCP server or CLI, then adds it under Settings, Integrations. None are built in. Change those settings with `olu settings`. After that, a request such as "check email" uses the added integration, and Olu shows the result on the desktop.

When you ask to see something, Olu opens it in a floating window over the talk desktop: photos, a diagram, a chart, a video, or a written piece such as a letter. The video plays in its own window. The windows have no title bar and no border. Say next to bring the next photo forward. A written page can also hold a picture when that belongs with the words. The layout is chosen for the request, not from a fixed template.

Text is spaced so it can be read. A chart or diagram may overlap other pieces, including labels and marks drawn on it. Those marks can drift, pulse, rise, or spin when the movement helps the diagram. Omi stays in its own window above those pieces, in the corner, unless you ask for fullscreen. Omi and the photo, video, chart, and other asset windows stay only on the Olu desktop.

Super+Alt+M opens the talk desktop. Super plus the last desktop number does the same.

## Install

Olu needs Rust, Qt 6 QML, Hyprland, Grok, mpv, and the local models under `~/.local/share/olu/models`. YouTube playback also needs yt-dlp.

```bash
cargo build --release
install -Dm755 target/release/olu ~/.local/bin/olu
```

Bind Super+Alt+M to `olu toggle`. The talk desktop stays the last workspace on the focused monitor.

Speech models: Telegram TinyASR `en-fa` and Silero VAD. Spoken voice: Kokoro Heart (`af_heart`). The voice tries the GPU first. If that GPU path cannot run the model, Heart still speaks from a CPU fallback so a reply is heard.

Each talk turn is appended on this computer to `~/.local/state/olu/interaction.log`: the microphone in use, recognized words, the reply, and whether speech started. The log does not store microphone audio.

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
