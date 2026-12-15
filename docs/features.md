# voicer features in detail

How each feature behaves. The overview is in the [README](../README.md).

## Top bar and menu

On GNOME, voicer runs as a background service and shows up as a **microphone in the top bar** (extension `voicer@local`):

| Top bar | Meaning |
|---|---|
| grey mic | ready (dimmed: loading or service not running) |
| red mic + level bar + `0:07` | recording, the bar follows your voice |
| amber mic + sweeping bars | transcribing (after 5 s a counter appears, e.g. `0:06`) |
| green check | pasted |
| green check + message | done, with a note ("Copied – Ctrl+V", "Nothing heard", ...) |

The menu header shows the state, GPU or CPU, and the time you saved today ("Ready · GPU · about 21 min saved today").

**Click** the icon (any button, mouse or trackpad) to open the menu, in workflow order: **record** (start/stop, cancel, the input microphone), **correct and recover** (paste last again, recent dictations, fix the last dictation, retry a failed transcription, edit the dictionary), **configure** (Preferences…). Every action that has a hotkey shows it on the right (the first key set in Preferences); while recording, **Stop and send** joins Stop and paste and Cancel, so all three ways to end a recording are listed with their keys. The menu holds actions only; every setting is in Preferences. The input picker sets the system default microphone, which voicer opens fresh at every recording start.

While recording, the level bars follow your voice. If they stay flat, the mic is muted or the wrong input is selected.

## Hotkeys

The extension registers them; the `pkill` signals are the way to use voicer on other desktops, which get no on-screen indicator.

| Action | Effect |
|---|---|
| **Super+R** / `pkill -USR1 -x voicer` | start / stop recording |
| the same key **again within 0.6 s** of stopping | send: press Enter after the pasted text |
| **Shift** + the same key / `pkill --signal RTMIN+1 -x voicer` | stop, paste and send in one go |
| **Ctrl+Super+V** / `pkill -USR2 -x voicer` | paste the last dictation again |
| **Fix last dictation** (assign in Preferences → Hotkeys; none preset) | open the correction dialog and review spelling hints or replacements |
| **Escape twice** (within 0.5 s, while recording or transcribing) | cancel; text already pasted stays in place |

On a fresh install, `setup.sh` assigns **Super+R** to start and stop dictation, **Shift+Super+R** to stop and send, and **Ctrl+Super+V** to paste again. Super is usually the Windows logo key. Updates preserve existing shortcuts. To override the defaults, set `VOICER_HOTKEY` (a space-separated list of shortcuts, each with a matching Shift variant for send) or `VOICER_HOTKEY_REPASTE`, e.g. `VOICER_HOTKEY='F6' ./setup.sh`.

In **Preferences → Hotkeys**, **Add hotkey…** captures the combination you press (a plain letter is refused), and a clash with a GNOME shortcut, a custom shortcut or another voicer action is shown with the option to take the key over, as in GNOME Settings. Shortcuts of other extensions and inside apps can't be checked.

Escape is only intercepted while a recording runs or is being transcribed (a cancel then discards the text once Whisper finishes), and a single press still reaches the app you're in (voicer passes it on), so closing a dialog mid-dictation keeps working.

**Hold to talk** is a separate, unassigned shortcut. Hold it to record and release to paste once, without Enter. While held, pauses do not stop the recording or insert text. The time limit and double Escape still apply. Releasing after cancellation does nothing.

## Sending (Enter)

You decide when you stop, per dictation. A plain hotkey press stops and pastes, no Enter: right for documents and emails. To send a chat message or a prompt, either tap the hotkey **again within 0.6 s** (the text is pasted at once, the second tap presses Enter), or hold **Shift** while stopping. Both wait briefly after pasting before pressing Enter, so the app can finish reading the clipboard. Auto-stop, the end of a paste-while-speaking session, the time limit and re-paste never press Enter. One catch of the double tap: starting a new dictation within 0.6 s of stopping sends Enter instead.

## Pasting

When recording stops, the GNOME extension puts the text on the clipboard and the primary selection and presses **Shift+Insert** on GNOME Shell's own virtual keyboard (the API GNOME's on-screen keyboard uses). No helper program is involved, so the target window keeps focus: no flicker, no focus events in terminals. About 0.4 s after a paste, it puts back what you had copied before (text only; an image or copied files stay replaced by the dictation), so dictating doesn't cost you your clipboard. If you copy something else in that moment, it leaves that alone. It pastes rather than types, because typing assumes a keyboard layout and garbles y/z and umlauts on a German keyboard.

Whisper sometimes loops when audio trails off ("URL URL URL …"). A word or phrase repeated 6 or more times in a row is collapsed to one copy before pasting; normal repetition like "no, no, no" stays.

voicer keeps the **last three dictations in memory**. **Paste last dictation** uses the latest one. **Recent dictations** in the menu lists all three, newest first; choosing one copies its text for manual pasting. When cleanup removed fillers or applied a spoken correction, an indented **As spoken** line below it copies the text before that cleanup (dictionary fixes stay applied), and **Fix last dictation** offers **Use as spoken**. A paste-while-speaking session counts as one dictation, updated as chunks arrive. Corrections update that same entry. Nothing is written to disk, and restarting the service clears the list. Clipboard managers may keep their own longer history.

## Retry failed transcription

If recognition returns a processing error, voicer retains the failed audio in memory and offers **Retry failed transcription** and **Discard failed recording** in the menu. Retry uses the current recognition settings and copies the recovered text for manual pasting; it never auto-pastes or presses Enter. When paste while I speak was active, it retries only the failed chunk and speech captured while it was processing. Earlier successful chunks are not copied again, and the recovered tail is added to the same recent dictation.

One failed recording is retained at a time. Another failure during retry keeps it available. Successful recognition, cancellation, explicit discard, starting a new recording, or restarting the service discards it. "Nothing heard" and intentional cancellation do not create retry recordings. Retry is unavailable while recording, transcribing or loading a model. After recognition succeeds, a clipboard error still leaves the text in Recent dictations.

## Return to the original window

On by default (Preferences → General → Pasting). The text goes into the window you started the recording in, even if you switched windows while speaking or transcribing. GNOME brings that window back first, which can also switch you back to its workspace; the paste waits until the switch has finished. If that window was closed in the meantime, the text is only copied ("Copied – Ctrl+V"), so it never lands in a window you didn't mean. Switch it off to paste into whatever window has focus when the text is ready.

## Live preview

Enable **Preferences → General → Recording → Live preview** to see a temporary draft below the microphone. This takes precedence over live paste without changing its saved setting. Choose a mode before starting a recording. The caption doesn't take focus, and it can be seen in screen shares. Opening the menu hides it.

Both engines periodically re-recognize up to the latest 12 seconds of audio. The caption shows at most the last 150 characters and can change. Preview uses the shared processing interval (at least 0.75 s) and session-end silence timeout (8 s by default with voice detection). Hold-to-talk still waits for release. At stop the caption disappears and Voicer recognizes the whole recording, so a long recording may take longer to finish. Only the final result counts toward statistics and history. Cancel drops the draft and audio. The time limit applies to the whole recording and copies rather than pastes.

## Paste during pauses

On by default. You don't have to stop: at every pause of about 0.6 s, voicer pastes what you said so far while the microphone keeps running, so a long text appears piece by piece; the top-bar timer shows `∞`. The session ends:

| You do | Result |
|---|---|
| press the **hotkey** | the rest is pasted (tap again, or use Shift, to send it with Enter) |
| **Escape twice** | stops at once, no Enter; only what wasn't pasted yet is dropped |
| nothing | ends after 8 s without speech, no Enter (also right after the start, if you don't say anything) |

Live chunks appear only while the window you started in is focused. Switch windows or workspaces and recognition continues, with new text held in memory and your clipboard left alone. While text is held, the top bar adds "· waiting" to the recording time and the menu says why. Returning yourself inserts the pending text once. When the recording ends, the remaining text is delivered using **Return to the original window**; with that setting on, this is the point when Voicer can bring you back. Double-tapping to stop inserts all remaining text before pressing Enter. Closing the original window leaves the remainder on the clipboard for recovery.

**Preferences → General → Recording → Paste during pauses** contains the pause and session-end settings and **Processing interval** (default 1.5 s). This is the minimum time between recognizing completed chunks. Closely spaced pauses can be combined into one larger chunk; speech is never cut in the middle of a word to meet the interval. Zero normally processes every completed pause. If two successive updates take longer than the new audio they cover, Voicer temporarily spaces updates farther apart (up to 30 seconds). This applies to previews too. The extra delay halves with each update that keeps up. Shorter intervals can produce more frequent text and use more computation. Only one recognition job runs at once, and stopping always processes the remainder without waiting for the interval. Stop and cancel remain responsive while recognition runs.

Only complete chunks are pasted. Recognition keeps the entire recorded chunk, including its trailing silence; speculative prefix results and silence trimming are not used. Pasted text is never revised by simulated deletion or replacement. Timing logs contain job counts, recognition time, final waiting time and delivery time, without recordings or transcripts.

With Whisper, the first chunk sets the language for the session. Chunks of 3 s or more get their language detected again; shorter ones keep the session language. Whisper receives the previous text as context. Parakeet automatically recognizes its supported languages on each chunk and does not use context prompts. Both engines track your loudness: speech clearly quieter than yours, like someone across the room, isn't pasted and doesn't keep the session going (works best with a close microphone). Your clipboard is saved once at the start and put back after every chunk. **Paste last dictation** and "Fix last dictation" use the whole session; a correction made with "Fix last dictation" while a session is still running is kept, and later chunks are added after it.

Switch it off for the classic behaviour: one recording, one paste, with auto-stop. The switch needs the Silero VAD model; without it, voicer works the classic way.

## Automatic stop

Turn off **Live preview** and **Paste during pauses** to use **Automatic stop**. By default, voicer stops and pastes after two seconds of silence. The timer only starts once you speak.

## Recording limit

The default limit is 300 seconds. With **Paste during pauses**, the timer resets when voicer starts transcribing each completed segment. Otherwise, the limit applies to the whole recording. At the limit, voicer stops and copies the remaining text instead of pasting it.

## Languages

Choose **Language: English / German / Auto** in the Voicer menu or **Preferences → Recognition → Language**. English is the default. English and German use that language directly, skipping detection. The choice is saved and applies to the next recording; switching during a streaming dictation does not change its later chunks. It needs no model reload. A retry uses the current choice.

**Auto** detects among the languages checked under **Preferences → Recognition → Languages to detect** (none checked: any of Whisper's 100 languages). English and German are checked by default. Switching to a fixed language preserves this list, ready for the next time you choose Auto. With a fixed language, switch manually before speaking the other language; use Auto for recordings that change language. Spoken corrections and the phantom-phrase filter currently know English and German.

## Spoken corrections

With **Clean up text** enabled, the same cleanup pipeline runs after Whisper or Parakeet, before dictionary replacements and pasting. It removes hesitation fillers such as English "um" and "uh" and German "äh" and "ähm", including elongated spellings such as "ummmmm" and "ähhhmmm". Quoted text, code in backticks and uppercase acronyms are preserved by filler and repetition cleanup. Words misrecognized as ordinary words (for example, "arms") cannot safely be removed by these rules.

**Preferences → Recognition → Cleanup language** is independent of recognition language and works with either model. **Auto** (the default) uses the language reported by the recognizer. Native Parakeet supplies no language label, so Auto removes ambiguous "um" only when the chunk has at least two distinct English markers and no German markers; "um" before a number or a mid-sentence capitalized word is also kept. Short or mixed dictations can retain "um". Choose **English** for English dictation to remove it even in "Um, let's start." Choose **German** to preserve the preposition "um" while removing "äh" and "ähm". The cleanup language applies to the next recording, remains selected when switching models, and does not restrict Parakeet's automatic recognition.

Cleanup also removes short unfinished restarts: "I I think" becomes "I think", "we should, we should start" becomes "we should start", and "ich ich denke" becomes "ich denke". This is deliberately conservative: emphasis ("no, no", "very, very"), grammatical repetitions ("had had", "das das"), complete repeated sentences, and repetitions across sentence boundaries remain. **As spoken** in Recent dictations retains the text before all of this cleanup. Disabling the cleanup switch disables filler removal, restart removal and spoken corrections together; the separate recognition-loop safeguard remains active.

On by default (Preferences → Recognition). A correction you say while dictating is resolved by fixed rules, no AI. "the chart from Monday, sorry, the table from Tuesday" becomes "the table from Tuesday", "um 5, nein, um 6 Uhr" becomes "um 6 Uhr", and "scratch that" / "streich das" on its own deletes the sentence before it. Triggers (sorry, no, nein, I mean, ich meine, Entschuldigung, pardon) count only between commas, the words after them must restart what you are correcting (same first word, or a number for a number), and the correction can't be much longer than what it replaces, so "I like the design, I mean, the colors are great", "Sorry, I'm late" or "Streich das Wort" stay as they are. It works within the piece being pasted; with Paste during pauses, a sentence already pasted can't be taken back.

## Dictionary

`~/.config/voicer/dictionary.txt`, opened from the top-bar menu ("Edit dictionary…"; created with examples on first use). One entry per line:

```text
Cloud Code => Claude Code     # replace it: whole words, any case, after every dictation
Sophie                        # just a word to know: helps Whisper spell it
```

**Fix last dictation…** (menu, or your shortcut from Preferences → Hotkeys) shows the last dictation and lets you correct it. The corrected text becomes the text used by **Paste last dictation**, so you can select the original dictated passage in your app and press Ctrl+Super+V. Existing text in the app is not automatically changed. If a newer dictation or another chunk arrives while the dialog is open, voicer asks you to reopen it rather than overwrite newer text.

With Whisper, **Remember spelling** is selected by default. A hint like `Claude` helps recognition without changing every mention of “cloud”. **Always replace** changes every matching phrase, for example `Cloud Code => Claude Code`. Leave both unchecked to skip a suggestion. Choose **Save** to update the dictionary. Cancelling leaves the corrected transcript available to paste.

Every replacement target and word to know is also passed to Whisper as a spelling hint (after the vocabulary hint in Preferences), so it gets them right more often in the first place. Saved changes apply to the next dictation, no restart needed.

Parakeet has no spelling hints. Its dialog offers only **Always replace**, selected by default.
Uncheck any replacements you don’t want. Saved replacements work with both engines.
Your spelling hints are still available when you switch back to Whisper.

## Pause media while recording

On by default (Preferences → General → Recording). When a recording starts, every media player that is playing (Spotify, a video in the browser, a podcast app; anything that speaks MPRIS) is paused, and exactly those are resumed when it ends, however it ends. A player you had paused yourself stays paused. With Paste during pauses, the music stays paused for the whole session.

## Models

**Preferences → Recognition → Advanced → Unload model when idle** defaults to **Never**. Choose immediately or after 5, 15, or 60 idle minutes to release the recognizer. The lightweight voice detector stays available. Voicer opens the microphone before reloading the model, so initial speech is buffered. Both engines warm up with a second of synthetic silence, not microphone audio. Recording, transcription and retry work prevent unloading.

Managed by the voicer service; Preferences → Recognition → **Manage models** shows and controls them.

| Model | Size | Notes |
|---|---|---|
| Large v3 Turbo | 574 MB | default, best for German and English |
| Large v3 Turbo q8 | 874 MB | |
| Large v3 Turbo full | 1.6 GB | |
| Small | 488 MB | faster, weaker |
| Base | 148 MB | fastest, weakest |
| Parakeet v3 (Q8) | 740 MB | fast; automatically detects 25 European languages, including English and German |

- Sources: Hugging Face, [`ggerganov/whisper.cpp`](https://huggingface.co/ggerganov/whisper.cpp/tree/main) and [`handy-computer/parakeet-tdt-0.6b-v3-gguf`](https://huggingface.co/handy-computer/parakeet-tdt-0.6b-v3-gguf). Stored in `~/.local/share/voicer/models`.
- A model is downloaded only when you press Download, in the background with progress (dictation keeps working, and closing the window doesn't stop it). Each file is checked against its pinned size and SHA-256 before it gets its final name and again before loading; a file that doesn't match is never used.
- The Model choice lists only downloaded models; a finished download isn't selected for you. Remove frees the space (not for the model in use). Switching the model or the GPU setting reloads the model (a few seconds, "Loading model…" in the menu).
- `setup.sh` downloads the default Whisper model and the Silero VAD, checking the Whisper model against its pinned size and SHA-256 and the Silero VAD against its pinned SHA-256 (no size is pinned for it) before giving each its final name, and stops if an existing file does not match (it never deletes it). Only the Silero VAD (0.9 MB) is fetched by the service itself if missing.

To switch backend, download Parakeet in **Manage models**, then choose **Parakeet v3
(Q8)** in **Model**. Choose a Whisper model to switch back. The selected engine stays
loaded between dictations. A failed switch keeps the previous engine available;
**Model** then says which one is still in use, and the language and vocabulary
controls follow that engine rather than the selection.
Language selection and vocabulary hints are Whisper-only; Parakeet detects language
automatically. Recording, pause-based pasting, corrections and recovery work with both.

Silero VAD (`ggml-silero-v5.1.2.bin`) skips silence and stops Whisper inventing text when nothing was said: a recording with no speech never reaches Whisper ("Nothing heard"), and a transcript that is only a known phantom phrase ("Thank you.", "Vielen Dank.", "Untertitel im Auftrag des ZDF") is dropped when under 1 s of speech was heard. A real, spoken "Vielen Dank!" still gets pasted.

## Statistics

The service counts, per day, the words of every pasted dictation and the seconds it took: the recorded audio, plus the wait for the text after you stop. They are kept in `~/.local/state/voicer/stats.tsv` (one line per day, counts only, never text). The time saved is how long typing the words would take at 40 words per minute, a typical speed while composing, minus the seconds spent dictating. With paste while I speak, the silence that ends a session isn't counted, as the text is already there; cancelled recordings aren't counted either. Fixing a dictation afterwards happens in other apps and can't be counted, so the figure is an estimate ("about"). Days from before seconds were counted get their dictation time estimated at 140 spoken words per minute. Preferences → General → Words dictated opens the details: today, the last 7 days, all time, a bar per day for the last week, and a button to clear them.

## Settings storage

Settings live in GNOME's settings (`org.gnome.shell.extensions.voicer`), and the extension passes them to the service. The service keeps a copy of the last ones in `~/.local/state/voicer/settings.toml`, so it starts with the right model before the extension connects; that file isn't meant for editing. An old `~/.config/voicer/config.toml` is imported once and renamed to `config.toml.bak`.

## Troubleshooting

| Problem | Try this |
|---|---|
| No microphone in the top bar | Log out and back in after installation. Check that voicer is enabled in the GNOME Extensions app. |
| The shortcut doesn't start recording | Open **Preferences → Hotkeys** to check the assigned key. Updates keep existing shortcuts. |
| Nothing heard | Check the microphone selection and watch the input level while speaking. |
| Copied – Ctrl+V | Paste manually. The original window may have closed. |
| Text went to the wrong place | Open **Recent dictations** and copy the text you need. |
| Transcription failed | Choose **Retry failed transcription** before starting another recording. The recovered text goes to the clipboard. |
| Transcription is slow | Check whether the menu shows CPU or GPU. A CPU-only build needs to be rebuilt with Vulkan support to use the GPU. |

To follow the service log, run `journalctl --user -u voicer -f`.

## Other desktops

Without the GNOME extension (KDE, Hyprland, X11, or the extension disabled) the text is only copied to the clipboard: press Ctrl+V. A normal successful copy shows no notification; errors and the time limit still do. Bind a key to the signals above:

- **KDE:** System Settings → Shortcuts → Custom Shortcuts → New → Command: `pkill -USR1 -x voicer`
- **Hyprland** (`hyprland.conf`):
  ```
  bind = SUPER CTRL, space, exec, pkill -USR1 -x voicer
  ```
