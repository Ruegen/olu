# Olu

Olu is a talk desktop for Omarchy. Switch to it and the ordinary desktop gives way to a quiet theme-colored field with Omi in the center. You speak, and Olu answers out loud.

![Olu talk desktop with Omi in the center](docs/olu.png)

## Why use it

- One desktop is only for talking. The other desktops stay as they are.
- Omi shows what the conversation is doing, using the mascot's own faces.
- Speech stays on the computer. Local recognition turns speech into text, and that text goes to Grok.
- You do not press Enter. Say stop to interrupt, and say clear to return to the empty talk screen.
- Super+Alt+M opens the talk desktop. Super plus the last desktop number does the same.

## Install

Olu needs Rust, Qt 6 QML, Hyprland, Grok, and the local models under `~/.local/share/olu/models`.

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
- QML and Qt Quick for the talk screen and Omi
- Hyprland for the last workspace and Super+Alt+M
- No Python in this repository

## References

- Omi, the mascot, was created by Taha Hossein Nejad (`tahayvr`): https://github.com/tahayvr/omi
- The Omi code used here is MIT licensed. The Omi design is a derivative of the Omarchy logo, owned by the Omacom Foundation. This project does not claim that the design rights are granted.
- Telegram TinyASR: https://github.com/dkaraush/tinyasr
- Kokoro-82M: https://huggingface.co/hexgrad/Kokoro-82M
- Omarchy: https://omarchy.org
