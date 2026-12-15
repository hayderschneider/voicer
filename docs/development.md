# Developing voicer

## Layout

- `src/`: the Rust service (`voicer`). `worker.rs` records, transcribes and retains one failed recording for retry, `recent.rs` keeps three dictation sessions in memory, `dbus.rs` is the D-Bus service, `shell.rs` hands pastes to the extension, `corrections.rs` and `dict.rs` clean up the text, `models.rs` manages the model store, `stats.rs` counts words, `settings.rs` caches the settings.
- `gnome-extension/voicer@local/`: the GNOME Shell extension. `indicator.js` is the top-bar indicator and menu, `paste.js` pastes inside GNOME Shell, `prefs.js` is the Preferences window, `hotkeys.js` and `hotkeyEditor.js` the hotkeys.
- `src/worker/live.rs`: the recording/control loop, one bounded inference worker, chunk coalescing and focus-aware delivery buffer. The control loop owns capture and Silero VAD; the inference thread exclusively owns the selected recognizer and dictionary. Job cancellation flags and session generations prevent late results from entering a later recording.
- `src/transcript.rs`: the shared result for Whisper and Parakeet, with single-line sanitization and repetition filtering applied at the backend boundary. An unavailable reported language is `None`; text-based cleanup guesses do not become recognition metadata. Dictionary and D-Bus text handling reuse this module's sanitizer without depending on the audio worker.
- `src/corrections/fillers.rs` and `src/corrections/repetitions.rs`: hesitation removal and conservative unfinished-restart removal. `corrections.rs` shares quotation protection across those stages, then resolves correction commands and tidies punctuation. Both recognizers use this pipeline; dictionary replacements follow it.
- `agents/`: the headless test session and its helpers.
- `setup.sh`: install from source; `uninstall.sh` removes it again (`--purge` also deletes models, dictionary and stats).

## Build

```bash
cargo build --release                        # GPU through Vulkan, tuned for this CPU
cargo build --release --no-default-features  # CPU only
cargo test --release
bash scripts/build-parakeet.sh               # optional persistent Parakeet helper
```

The Vulkan backend is a default feature. `.cargo/config.toml` builds with `target-cpu=native`, so a binary built here may not run on an older CPU. Install stable Rust and Cargo before running `setup.sh`. On supported distributions the installer handles CMake, a C++ compiler and, for Vulkan, the Vulkan headers and loader plus `glslc`.

`setup.sh` builds and installs both backends; `--skip-parakeet` keeps a Whisper-only
installation. For a CPU-only helper, use `bash scripts/build-parakeet.sh --cpu`.
The helper is built to `target/release/voicer-parakeet` and must be installed beside
`voicer`. Its build script fetches pinned transcribe.cpp and SPIRV-Headers sources
into `target/parakeet-native/sources`; it stages headers locally, without installing
system packages. Existing pinned checkouts can be supplied through
`TRANSCRIBE_SOURCE_DIR` and `SPIRV_HEADERS_SOURCE_DIR` for an offline build.

The existing `model` setting selects the backend: `parakeet-v3-q8` (or a custom
Parakeet v3 `.gguf` path) selects Parakeet; the existing models select Whisper.
Parakeet does not accept language restrictions or vocabulary hints. Preferences
disable those controls but retain their Whisper values. Replacements and spoken
corrections are applied by the common Rust pipeline after either recognizer.
`Features` reports `fixed_language` and `recognition_prompt` for the actual loaded
engine, including after a failed switch. The loaded and requested model are both
protected from deletion. See [the helper protocol](../native/parakeet/README.md).

Recognition setting `language-mode` accepts `en` (default), `de`, or `auto`. The separate `languages` list is used only in Auto and is preserved across mode changes. Both language settings are captured when a recording starts; other settings retain their existing live behavior. Fixed modes override a retained streaming/retry language and skip the detection encoder. They do not reload the model. Settings caches predating this field use English by default.

`cleanup-language` accepts `auto` (default), `en`, or `de`, independently of recognition settings. An explicit choice overrides reported metadata only for text cleanup; Auto uses actual reported language or the conservative text heuristic when unavailable. A retained Whisper-only language setting is never treated as Parakeet metadata. Cleanup language is captured at recording start along with recognition language; retries use the current choice. Older settings caches default to Auto. The `corrections` switch controls all three cleanup stages, and recent history retains the result before those stages for recovery.

After changing the extension, install it with `setup.sh` and log out and in (Wayland can't reload extensions). Setup removes the old extension directory before copying the new files. For a manual update, never overwrite the installed `schemas/gschemas.compiled` in place while GNOME is running: stage the new compiled file and rename it over the old one so the running shell retains its original mapped file. Overwriting it in place can make existing settings reads abort GNOME Shell when the service reconnects. After changing only the service, install the binary to `~/.local/bin/voicer` and run `systemctl --user restart voicer`.

## Testing the extension without logging out

`agents/test-extension.sh` starts a headless nested GNOME Shell on a private bus with in-memory settings, loads the extension from the working tree, and checks settings import and sync, pasting, clipboard restore, return to the original window (also across workspaces), the menu header, hotkeys, Escape twice, recent-dictation copying, the correction shortcut and dictionary choices, and retry/discard UI against a stand-in service (`agents/fake-service.py`). Everything the session starts, including the Preferences window, uses in-memory settings and never touches the real ones. `agents/session.sh` and `agents/ns.sh` are the building blocks for ad-hoc tests and screenshots. Rust unit tests cover recent-session grouping, snapshot validation, dictionary choices and the retry lifecycle with an injected transcription result, without opening a microphone or loading a GPU model.

Logs: `journalctl --user -u voicer -f`

The live processing interval (`processing-interval-secs`, 0–10 s, default 1.5) limits the
frequency of completed chunk recognition. Zero handles every natural pause. A busy worker
leaves subsequent audio in the capture buffer; there is no queue of old updates. Final stop
closes capture immediately and processes the remaining audio as soon as the current job
finishes, bypassing the interval. Cancellation invalidates the session and signals its job;
late replies cannot paste or become retryable. Whisper may finish its native call before
releasing the worker; the recording controls do not wait for that call.

The ignored `native_live_audio_matches_complete_recordings` test compares serial recognition
with the actual background worker on synthetic WAVs. Supply `VOICER_CLIPS`, `VOICER_VAD_MODEL`
and either `VOICER_PARAKEET_MODEL` or `VOICER_WHISPER_MODEL`, plus `VOICER_TEST_GPU=1` for Vulkan.
It verifies full input preservation and exact normalized words for Parakeet and clean Whisper
clips. Noisy Whisper clips are observations: repeated serial baseline calls can already
produce different words, so their word comparisons are reported alongside completeness
checks. It does not measure microphone or desktop delivery latency.

## D-Bus API

The service: session bus `dev.voicer.Daemon`, path `/dev/voicer/Daemon`.

- Methods: `Toggle`, `ToggleSend`, `Hold(pressed: b)`, `Cancel`, `Repaste`, `RetryAvailable() -> b`, `Retry`, `DiscardRetry`, `Status`, `Level`, `Info`, `Features` (`vad`, `vulkan`), `Languages`, `Settings` and `Configure(a{sv})` (settings by GNOME settings key), `Models` (folder, source, per model name/label/bytes/state/done/in_use), `DownloadModel(name)`, `CancelDownload(name)`, `RemoveModel(name)`, `DictionaryPath`, `LastText`, `RecentDictations() -> a(us)` (session ID and text, newest first, maximum three), `SpokenDictations() -> a(us)` (the same sessions before filler removal and spoken corrections; like the other methods that return dictated text, restricted to GNOME Shell), `CorrectDictation(id, original, text) -> a(ss)` (validates the latest snapshot), `RememberChoices(as spellings, a(ss) replacements) -> u`. Legacy `Correct(text)` and `Remember(entries)` remain supported. Also `Stats` (words and seconds dictating per day), `ClearStats`, `Attach`.
- Signals: `Changed(state, message)`, `ModelsChanged`, `DownloadProgress(name, done, total)`, `DownloadFinished(name, error)`.

The optional `Preview(s)` signal carries the rolling draft only to the unique bus name authenticated by Attach. It never uses the broadcast Changed message. The inference worker serializes draft, final, warm-up and unload work. Draft replies cannot consume capture samples, commit context or update history. The delivery mode is selected at the start of preview; final recognition owns the full capture.

The extension exports `org.gnome.Shell.Extensions.Voicer` at `/org/gnome/Shell/Extensions/Voicer`: `Paste(text, enter, refocus) -> "pasted" | "copied" | "cancelled"`, `PasteLive(text) -> "pasted" | "deferred"`, `Enter(refocus) -> b`, `Copy(text)`. `PasteLive` never activates a window and checks origin focus before clipboard changes and again immediately before insertion. Shell also invalidates pending paste/Enter operations immediately on Cancel or a new recording. Deferred text remains in the service. An older or disconnected extension defers live chunks until normal final delivery.

Which calls are open and which only GNOME Shell may make: [security.md](security.md).
