# voicer

Speak your thoughts into the app you’re using. voicer is a local dictation app for **Linux with GNOME**.

Native desktop integration requires **GNOME Shell 51 on Wayland**. On other Linux desktops, voicer copies text to the clipboard for manual pasting.

I built voicer because I find it easier to explain a problem, describe a feature or give feedback to a coding agent by speaking than by typing. I use it mostly with Claude Code and Codex.

## Features

### Local and private

You can dictate without sending recordings to a transcription service.

- **Local recognition.** Whisper or Parakeet transcribes speech on your computer. You don’t need an account, subscription or API key.
- **Offline dictation.** Once the recognition model and voice detector are downloaded, you can keep dictating without a network connection.
- **In-memory recovery.** voicer keeps recent dictations and retry audio in memory for recovery without saving them to disk. Restarting the service clears them.

Clipboard managers and destination apps may store or sync pasted text. See [privacy and security](docs/security.md).

### Dictation

Dictate a quick reply or a longer draft without leaving the app you’re working in.

- **System-wide pasting.** The GNOME extension pastes directly into terminals, editors, browsers and chat apps without per-app plugins. On other desktops, voicer copies the text for you to paste.
- **Continuous dictation.** Dictate a whole paragraph without restarting after each sentence. Let phrases appear as you pause, or follow a live preview and paste only the final text.
- **Recording shortcuts.** Hold a shortcut and release to paste without sending. To send a prompt, double-tap the start/stop shortcut while recording. voicer pastes and presses Enter.
- **Model choice.** Save disk space with Whisper Base, which supports the same 100 languages as the larger Whisper models. Run on the CPU or use a compatible GPU with the Vulkan build.
- **Language detection.** Set Whisper to Auto or use Parakeet to dictate in different supported languages without switching settings between recordings.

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

- **Speech cleanup.** In English and German, voicer removes common fillers and short false starts, turning “I I think” into “I think”. If it removes too much, copy the version before cleanup from **Recent dictations → As spoken**.
- **Spoken corrections.** With cleanup enabled, say “scratch that” to discard the previous sentence and start over without reaching for the keyboard. Text already pasted stays in place.
- **Personal dictionary.** Turn a correction into a spelling hint for Whisper or an automatic replacement for either engine. For example, replace “Cloud Code” with “Claude Code” in future dictations.

### GNOME integration

Monitor recording from the top bar and switch windows without interrupting dictation.

- **Top-bar controls.** Choose a microphone and start recording from the menu. A red icon confirms you’re recording, and a level bar responds to your voice.
- **Window-aware pasting.** Switch windows to check a reference while speaking. voicer holds new phrases until you return or stop recording, then targets the original window by default.
- **Automatic media pause.** Keep a podcast out of your recording without losing your place. voicer pauses supported players and resumes them when you stop.
- **Clipboard restoration.** After pasting, voicer restores previously copied text when possible, so you can still paste it elsewhere. This doesn’t cover images or files.
- **Recovery.** If a paste goes astray, copy a recent dictation rather than starting over. If transcription fails, retry before recording again.
- **Configurable shortcuts.** Record, send, correct or paste again without reaching for the menu. Choose your own keys and get a warning if they conflict with GNOME shortcuts.
- **Usage statistics.** See how much you dictate each day and how much time you may have saved compared with typing.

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
