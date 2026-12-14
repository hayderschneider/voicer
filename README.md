# voicer

voicer is a local dictation app for Linux with native GNOME integration. Press a shortcut, speak, and the text appears in the application you're using.

I built it primarily for talking to coding agents such as Claude Code and Codex, where speaking is often easier than typing a detailed prompt. Recognition runs locally, without sending recordings to a transcription service.

![voicer previews speech in the GNOME top bar, then inserts “Write a test for this function.” into Ghostty.](docs/assets/voicer.gif)

*Recorded with synthetic speech and Parakeet running locally. Still images: [live preview](docs/assets/live-preview.png) and [inserted text](docs/assets/dictation.png).*

## Features

### Local and private

- **Local recognition.** Audio is transcribed on your computer with Whisper or Parakeet.
- **Offline use.** Once a model is downloaded, voicer needs no account, subscription or API key.
- **No recording archive.** Audio and recent transcripts stay in memory and are cleared when the service restarts. Settings and dictionary entries remain local. See [privacy and security](docs/security.md).

### Dictation

- **System-wide dictation.** Dictate into terminals, editors, browsers, email and messaging apps.
- **Continuous dictation.** Paste completed phrases as you pause, or show a live draft and paste only the final text.
- **Flexible controls.** Stop automatically, hold to talk, or stop and press Enter with one shortcut.
- **Local models.** Choose between six Whisper and Parakeet models, with optional Vulkan acceleration and automatic language detection.

| Model | Download size | Languages |
|---|---:|---:|
| Whisper Large v3 Turbo (Q5) — default | 574 MB | 100 |
| Whisper Large v3 Turbo (Q8) | 874 MB | 100 |
| Whisper Large v3 Turbo (Full) | 1.6 GB | 100 |
| Whisper Small | 488 MB | 100 |
| Whisper Base | 148 MB | 100 |
| NVIDIA Parakeet v3 (Q8) | 740 MB | 25 |

### Cleanup and vocabulary

- **Speech cleanup.** Remove fillers and false starts, handle spoken corrections, or recover the original text. Cleanup supports English and German.
- **Personal dictionary.** Add recognition hints and automatic replacements, or create entries by correcting a dictation.

### GNOME integration

- **Native controls.** Use the top-bar indicator to record, choose a microphone and monitor progress.
- **Window-aware pasting.** Switch windows while speaking; voicer waits until you return before pasting.
- **Recovery.** Access recent dictations, paste the latest again or retry a failed transcription.
- **Configurable shortcuts.** Set shortcuts for recording, sending, correcting and pasting again.

See the [feature guide](docs/features.md) for all features, settings and edge cases.

## Requirements

- GNOME Shell 51 on Wayland for desktop integration. On [other desktops](docs/features.md#other-desktops), voicer copies the text to your clipboard for manual pasting.
- A microphone and a systemd user session.
- Git and a current stable [Rust toolchain](https://www.rust-lang.org/tools/install) with Cargo.
- Optional: a GPU with Vulkan support.

The installer handles the remaining system dependencies on Fedora, Ubuntu, Debian and Arch Linux.

## Installation

Clone the repository:

```bash
git clone https://github.com/hayderschneider/voicer.git
cd voicer
```

Run the installer with GPU acceleration:

```bash
./setup.sh
```

For a CPU-only build, run this **instead**:

```bash
./setup.sh --cpu
```

Run the [installer](setup.sh) as your desktop user. It builds voicer, downloads the default model, installs the GNOME extension and creates a systemd user service. It may request `sudo` to install system packages.

**Log out and back in** to activate the GNOME extension.

## Getting started

1. Check that the microphone in the GNOME top bar says **Ready** when you open its menu.
2. Place your cursor in a text field or terminal.
3. Press **Super+R** and start speaking. Super is usually the Windows logo key.

By default, voicer pastes completed phrases as you pause and stops after eight seconds of silence. Press **Super+R** again to stop immediately.

### Keyboard shortcuts

| Action | Default shortcut |
|---|---|
| Start or stop dictation | `Super+R` |
| Stop, paste and press Enter | `Shift+Super+R` or double-tap `Super+R` while recording |
| Paste the last dictation | `Ctrl+Super+V` |
| Hold to talk | Assign in Preferences |
| Fix the last dictation | Assign in Preferences |
| Cancel | Press `Esc` twice. Text already pasted stays in place. |

These defaults apply to new installations. Updates keep existing shortcuts. To change them, open **Preferences → Hotkeys** from the microphone menu.

### Preferences

| Section | Settings |
|---|---|
| General | Recording behavior, pasting, media playback and statistics |
| Recognition | Models, languages, vocabulary and text cleanup |
| Hotkeys | Keyboard shortcuts |

## Screenshots

### GNOME top bar

![The voicer menu with the Super+R recording shortcut, microphone selection and recent dictations.](docs/assets/indicator.png)

### Recording preferences

![Recording settings for live preview, pasting during pauses and stopping after silence.](docs/assets/preferences.png)

## Uninstallation

To remove voicer and keep your models, dictionary, preferences and statistics:

```bash
./uninstall.sh
```

To remove your voicer data as well, run this instead:

```bash
./uninstall.sh --purge
```

Log out and back in to remove the top-bar indicator. Both options leave system packages and the Rust toolchain installed.

## Documentation

- [Changelog](CHANGELOG.md)
- [Features and configuration](docs/features.md)
- [Privacy and security](docs/security.md)
- [Development and architecture](docs/development.md)

## Contributing

Issues and pull requests are welcome. For larger changes, please open an issue first and read the [development guide](docs/development.md).

Report security issues through the instructions in [SECURITY.md](SECURITY.md).

## Acknowledgements

- [whisper.cpp](https://github.com/ggml-org/whisper.cpp) — local Whisper inference
- [OpenAI Whisper](https://github.com/openai/whisper) — multilingual speech recognition
- [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) — local Parakeet inference
- [NVIDIA Parakeet v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) — multilingual speech recognition
- [Silero VAD](https://github.com/snakers4/silero-vad) — voice activity detection

## License

voicer, including its GNOME Shell extension, is licensed under the [GNU General Public License](LICENSE), version 3 or (at your option) any later version (`GPL-3.0-or-later`).

Third-party libraries and separately downloaded models retain their own licenses. [OpenAI Whisper](https://github.com/openai/whisper#license) is licensed under MIT. [NVIDIA Parakeet v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) is licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/); voicer uses [Handy's quantized conversion](https://huggingface.co/handy-computer/parakeet-tdt-0.6b-v3-gguf).
