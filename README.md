# voicer

voicer is a local speech-to-text application for Linux with native GNOME integration. Press a keyboard shortcut, speak, and voicer inserts the text directly into the application you're using.

I wanted to build something with AI coding agents that I'd actually use every day. One thing I was missing on Linux was a good dictation tool, particularly for talking to the agents themselves. I find it much easier to explain a problem, describe a feature or give detailed feedback by speaking rather than typing.

I also wanted speech recognition to run locally, without sending recordings of my voice to a third-party transcription service.

I mainly use voicer with Claude Code, Codex and other coding agents, but it works just as well for writing emails, documents and messages.

![voicer previews speech in the GNOME top bar, then inserts “Write a test for this function.” into Ghostty.](docs/assets/voicer.gif)

*Recorded with synthetic speech and Parakeet running locally. Still images: [live preview](docs/assets/live-preview.png) and [inserted text](docs/assets/dictation.png).*

## Features

### Privacy and offline use

- **Local speech recognition.** Your computer processes the audio and transcribes your speech. The application you dictate into handles the inserted text according to its own privacy settings.
- **Offline use.** Once you've downloaded a model, you can dictate without an internet connection, account, subscription or API key.
- **No recording archive.** voicer keeps recent transcripts and audio for retries in memory and doesn’t save a recording history. Settings, vocabulary and usage statistics are stored locally. Pasting uses the clipboard and primary selection. Text can remain there or in a clipboard manager’s history. See [privacy and security](docs/security.md).

### Dictation

- **System-wide dictation.** Dictate directly into terminals, code editors, browsers, email clients and messaging apps.
- **Continuous dictation.** Text appears as you pause between sentences. You can dictate a long prompt without repeatedly starting and stopping the recording.
- **Live preview.** Follow a changing draft below the microphone in the top bar. Only the final text is inserted when you finish.
- **Automatic stop.** Voice activity detection lets voicer stop recording after a period of silence. You can adjust pause detection, silence thresholds and recording limits.
- **Dictate and send.** Double-tap your shortcut to finish dictating and press Enter. Particularly handy for sending prompts to coding agents.
- **Hold to talk.** Hold down a shortcut to record and release it to insert the text.

### Speech recognition models

Choose from six local models based on OpenAI's Whisper and NVIDIA's Parakeet v3.

| Model | Download size | Languages |
|---|---:|---:|
| Whisper Large v3 Turbo (Q5) — default | 574 MB | 100 |
| Whisper Large v3 Turbo (Q8) | 874 MB | 100 |
| Whisper Large v3 Turbo (Full) | 1.6 GB | 100 |
| Whisper Small | 488 MB | 100 |
| Whisper Base | 148 MB | 100 |
| NVIDIA Parakeet v3 (Q8) | 740 MB | 25 |

- **GPU acceleration.** Use Vulkan on compatible AMD, Intel and NVIDIA graphics cards, or run on CPU alone.
- **Automatic language detection.** Dictate in different languages without switching settings. With Whisper, you can limit detection to the languages you regularly use.
- **Built-in model management.** Download, switch and remove models in Preferences. Downloads run in the background without interrupting dictation.
- **Memory management.** Keep models loaded for faster recognition or unload them automatically after a period of inactivity.

### Text cleanup and spoken corrections

- **Spoken corrections.** Correct yourself mid-sentence with phrases like *sorry*, *I mean* or *no*. Say *scratch that* to withdraw the preceding sentence before it's inserted.
- **Filler word removal.** Remove hesitation sounds such as *um*, *uh*, *äh* and *ähm*.
- **False start removal.** Clean up repeated words and unfinished sentence starts while preserving common forms of intentional repetition.
- **Recognition error filtering.** Suppress repetitive transcription loops and common phrases incorrectly generated during silence.
- **Original transcript recovery.** Retrieve the transcription before automatic cleanup if you prefer the original wording.

Text cleanup supports English and German. It uses local rules without an additional language model and can be disabled in Preferences.

### Personal dictionary

- **Custom vocabulary.** Give Whisper spelling hints for names, technical terms, libraries, frameworks and project-specific vocabulary.
- **Automatic replacements.** Define words and phrases that should always be corrected. Replacements work with both Whisper and Parakeet.
- **Dictionary suggestions.** Edit your last transcription and voicer suggests dictionary entries based on your corrections. You decide which ones to save.
- **Plain-text dictionary.** Edit vocabulary and replacement rules directly in a text file. Changes apply to the next dictation.

### Desktop integration and recovery

- **Native GNOME integration.** Control voicer from the top bar, switch microphones, monitor audio levels and see when voicer is recording or transcribing.
- **Window-aware pasting.** Switch windows or workspaces while dictating. voicer holds new text until you return to the original window or finish speaking.
- **Custom keyboard shortcuts.** Configure shortcuts for recording, sending, correcting and pasting again. voicer checks for conflicts with known GNOME and voicer shortcuts.
- **Automatic media pause.** Pause music, videos and podcasts in compatible players while recording and resume playback when you're done.
- **Clipboard preservation.** voicer restores previously copied text after pasting a dictation. This doesn't apply to images or files.
- **Dictation recovery.** Access your last three dictations, paste the latest one again or retry a failed transcription without repeating yourself.
- **Usage statistics.** Track words dictated, daily activity and estimated time saved compared with typing.

See the [feature guide](docs/features.md) for details and configuration options.

## Screenshots

### GNOME top bar

![The voicer menu with the Super+R recording shortcut, microphone selection and recent dictations.](docs/assets/indicator.png)

### Recording preferences

![Recording settings for live preview, pasting during pauses and stopping after silence.](docs/assets/preferences.png)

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

Run the [installer](setup.sh) as your desktop user. It requests `sudo` for system packages and, on older installations, removal of a legacy voicer udev rule. It builds voicer and both recognition backends from source, downloads the default Whisper model and sets up the GNOME extension, keyboard shortcuts and a systemd user service that starts at login.

**Log out and back in** to activate the GNOME extension.

## Getting started

1. Check that the microphone in the GNOME top bar says **Ready** when you open its menu.
2. Place your cursor in a text field or terminal.
3. Press **Super+R** and start speaking. Super is usually the Windows logo key.

By default, text appears as you pause between sentences. Recording ends after eight seconds of silence. Press **Super+R** again to finish immediately.

### Keyboard shortcuts

| Action | Default shortcut |
|---|---|
| Start or stop dictation | `Super+R` |
| Stop, paste and press Enter | `Shift+Super+R` or double-tap `Super+R` while recording |
| Paste the last dictation again | `Ctrl+Super+V` |
| Hold to talk | Assign in Preferences |
| Correct the last dictation | Assign in Preferences |
| Cancel | Press `Esc` twice. Text already pasted stays in place. |

These defaults apply to new installations. Updates keep existing shortcuts. To change them, open **Preferences → Hotkeys** from the microphone menu.

### Preferences

| Section | Settings |
|---|---|
| General | Recording behavior, pasting, media playback and statistics |
| Recognition | Models, languages, vocabulary and text cleanup |
| Hotkeys | Keyboard shortcuts |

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

- [Features and configuration](docs/features.md)
- [Privacy and security](docs/security.md)
- [Development and architecture](docs/development.md)

## Contributing

Contributions are welcome. If you find a bug, have a feature suggestion or want to improve voicer, feel free to open an issue or submit a pull request.

For larger changes, please open an issue first so we can discuss the approach. See the [development guide](docs/development.md) to get started.

Please [report security issues privately](SECURITY.md).

## Acknowledgements

- [whisper.cpp](https://github.com/ggml-org/whisper.cpp) — local Whisper inference
- [OpenAI Whisper](https://github.com/openai/whisper) — multilingual speech recognition
- [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) — local Parakeet inference
- [NVIDIA Parakeet v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) — multilingual speech recognition
- [Silero VAD](https://github.com/snakers4/silero-vad) — voice activity detection

## License

voicer, including its GNOME Shell extension, is licensed under the [GNU General Public License](LICENSE), version 3 or (at your option) any later version (`GPL-3.0-or-later`).

Third-party libraries and separately downloaded models retain their own licenses. [OpenAI Whisper](https://github.com/openai/whisper#license) is licensed under MIT. [NVIDIA Parakeet v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) is licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/); voicer uses [Handy's quantized conversion](https://huggingface.co/handy-computer/parakeet-tdt-0.6b-v3-gguf).
