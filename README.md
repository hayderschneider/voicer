# voicer

voicer is a local dictation app for Linux with native GNOME integration. Press a shortcut, speak, and the text appears in the application you're using.

I built voicer because I find it much easier to explain a problem, describe a feature or give feedback to a coding agent by speaking than by typing.

I mainly use it with Claude Code and Codex, but it works anywhere you can paste text. voicer transcribes my speech locally, without sending recordings to a third-party service.

![voicer inserts a coding prompt one sentence at a time: Retry failed payments up to three times. Use exponential backoff between attempts. Add a test to prevent duplicate charges.](docs/assets/voicer.gif)

[Watch with sound](docs/assets/voicer.mp4) · [View the completed prompt](docs/assets/dictation.png)

*Parakeet transcribes synthetic speech locally. The agent prompt is a demo; nothing is sent. The shortcut and waveform are video overlays.*

## Features

### Local and private

- **Local recognition.** Audio is transcribed on your computer with Whisper or Parakeet.
- **Offline use.** Once a model is downloaded, voicer needs no account, subscription or API key.
- **No recording archive.** voicer keeps recent dictations and retry audio in memory, not on disk. Clipboard managers and destination apps may retain pasted text. See [privacy and security](docs/security.md).

### Dictation

- **System-wide dictation.** Dictate into terminals, editors, browsers, email and messaging apps.
- **Continuous dictation.** Paste completed phrases as you pause, or show a live draft and paste only the final text.
- **Recording shortcuts.** Hold a shortcut to dictate, or double-tap while recording to stop, paste and press Enter.
- **Local models.** Choose from six Whisper and Parakeet models, with optional Vulkan acceleration and automatic language detection.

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
- **Spoken corrections.** Say “scratch that” to discard the previous sentence before it’s pasted.
- **Personal dictionary.** Add spelling hints for Whisper and automatic replacements for both engines, or create entries by correcting a dictation.

### GNOME integration

- **GNOME top-bar controls.** Start recording, choose a microphone and monitor progress.
- **Window-aware pasting.** Switch windows while dictating. voicer holds new text until you return or finish recording.
- **Automatic media pause.** Pause music and videos while recording and resume them afterwards.
- **Clipboard preservation.** Restore previously copied text after pasting when possible.
- **Recovery.** Recover your last three dictations or retry a failed transcription.
- **Configurable shortcuts.** Set shortcuts for recording, sending, correcting and pasting again.
- **Usage statistics.** Track words dictated and estimated time saved.

See the [feature guide](docs/features.md) for details and configuration options.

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

By default it also builds the optional Parakeet backend, which downloads and builds [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) from GitHub and, in the default Vulkan build (not `--cpu`), Khronos SPIRV-Headers, each at a pinned commit. Add `--skip-parakeet` to build only the Whisper backend and skip those downloads.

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
