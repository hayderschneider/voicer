# voicer

![Voicer — local dictation for Linux with GNOME.](docs/assets/voicer-social-preview.png)

[![CI](https://github.com/hayderschneider/voicer/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hayderschneider/voicer/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/hayderschneider/voicer)](https://github.com/hayderschneider/voicer/releases/latest)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)

voicer is a local dictation app for Linux with GNOME. Press a shortcut, speak, and your words appear at the cursor.

I built voicer because I wasn’t happy with the dictation options available on GNOME. I mostly use it to dictate prompts for my coding agents.

## Features

### Local and private

You can dictate without sending recordings to a transcription service.

- **Local recognition.** Speech recognition runs entirely on your computer. No account, subscription or API key required.
- **Offline dictation.** After installation, you can dictate without an internet connection.
- **No recording archive.** voicer keeps recent dictations in memory without saving recordings or transcript history to disk.

### Dictation

Dictate a quick reply or a longer draft without leaving the app you’re working in.

- **System-wide pasting.** Use the same shortcut in terminals, editors, browsers and chat apps without installing a plugin for each one.
- **Continuous dictation.** Dictate a whole paragraph without restarting after each sentence. Let phrases appear as you pause, or follow a live preview and paste only the final text.
- **Flexible recording.** Hold a shortcut to talk, toggle recording on and off, or stop and send a message in one step.
- **Model choice.** Choose from six speech recognition models to suit your hardware, storage and language needs.
- **Automatic language detection.** Dictate in different supported languages without switching settings between recordings.

| Model | Download size | Languages |
|---|---:|---:|
| Whisper Large v3 Turbo (Q5) — default | 574 MB | 100 |
| Whisper Large v3 Turbo (Q8) | 874 MB | 100 |
| Whisper Large v3 Turbo (Full) | 1.6 GB | 100 |
| Whisper Small | 488 MB | 100 |
| Whisper Base | 148 MB | 100 |
| NVIDIA Parakeet v3 (Q8) | 740 MB | 25 |

### Cleanup and vocabulary

Spend less time editing out hesitations and fixing the same names.

- **Speech cleanup.** In English and German, voicer removes common fillers and false starts, turning “I I think” into “I think”. If it removes too much, you can recover the text from before cleanup.
- **Spoken corrections.** With cleanup enabled, say “scratch that” to discard the previous sentence and start over without reaching for the keyboard. Text already pasted stays in place.
- **Personal dictionary.** Save spellings and replacements for names and technical terms you use often. For example, automatically replace “Cloud Code” with “Claude Code”.

### GNOME integration

Monitor recording from the top bar and switch windows without interrupting dictation.

- **Top-bar controls.** Choose a microphone and start recording from the menu. A red icon confirms you’re recording, and a level bar responds to your voice.
- **Window-aware pasting.** Switch windows to check a reference while speaking. voicer holds new phrases until you return or stop recording, then targets the original window by default.
- **Automatic media pause.** Keep a podcast out of your recording without losing your place. voicer pauses supported players and resumes them when you stop.
- **Clipboard restoration.** After pasting, voicer restores previously copied text when possible, so you can still paste it elsewhere.
- **Recovery.** Recover recent dictations or retry a failed transcription without having to repeat yourself.
- **Configurable shortcuts.** Assign your own keys to record, send, correct and paste again without opening a menu.
- **Usage statistics.** See how much you dictate each day and how much time you may have saved compared with typing.

See the [feature guide](docs/features.md) for details and configuration options.

## Requirements

- GNOME Shell 51 on Wayland.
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

The installer includes both Whisper and Parakeet by default. Add `--skip-parakeet` to install only Whisper and skip the additional downloads.

Parakeet requires [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) and, for Vulkan builds, Khronos SPIRV-Headers. The installer downloads each required dependency from GitHub at a pinned commit.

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
