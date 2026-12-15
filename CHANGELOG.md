# Changelog

## [0.9.0] - 2026-12-15

First public release of voicer, a local dictation app for Linux with native GNOME integration.

### Highlights

- Local Whisper and Parakeet speech recognition with CPU and Vulkan support.
- System-wide dictation, live preview, continuous pasting, hold to talk and stop-and-send shortcuts.
- Automatic language detection, speech cleanup and a personal dictionary.
- GNOME top-bar controls, window-aware pasting and configurable hotkeys.
- Recover recent dictations, correct mistakes and retry failed transcriptions.
- Download and switch models, track usage and pause media while recording.
- Installer and uninstaller for Fedora, Ubuntu, Debian and Arch Linux.

### Installation

- Verify the default Whisper model's size and SHA-256 and the Silero voice detector's SHA-256 before accepting downloads; stop without deleting an existing file if verification fails.
- Install the ALSA bridge on Fedora when PipeWire is installed and PulseAudio is absent, without switching audio backends.
- Report user-service restart failures with journal and recovery instructions.

### Privacy

- Recognition runs locally after model download.
- voicer does not save recordings or transcripts to disk.
- Recent dictations and retry audio stay in memory and are cleared when the service restarts.
- With **Paste during pauses** enabled, the recording time limit applies to each segment, not to the total session. Clipboard managers and destination apps may retain pasted text.

### Compatibility

- Native desktop integration currently targets GNOME Shell 51 on Wayland.
- On other desktops, voicer copies dictated text to the clipboard.
- Interfaces and compatibility may still change before 1.0.
