use crate::shell::{self, Outcome};
use crate::transcript::Transcript;
use crate::{Cmd, Config, Hub, State, inject};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState,
    WhisperVadContext, WhisperVadContextParams,
};

// Menu switches, mirrored from the settings (`apply_flags`) for cheap reads in hot paths.
/// Auto-stop on silence (when paste while I speak is off).
pub static AUTO_STOP: AtomicBool = AtomicBool::new(true);
/// Before pasting, the GNOME extension gives focus back to the window the recording was
/// started from.
pub static PASTE_ORIGIN: AtomicBool = AtomicBool::new(true);
/// Tap again to send: a second hotkey press this soon after a manual stop presses Enter instead
/// of starting a new recording.
const SEND_TAP: Duration = Duration::from_millis(600);
/// Paste while I speak: every pause of `chunk_pause_secs` pastes what was said so far while the
/// mic keeps running; `session_end_secs` without speech ends the recording. Off: one recording,
/// one paste (auto-stop after `auto_stop_secs`). Needs the VAD model.
pub static STREAM: AtomicBool = AtomicBool::new(true);
/// Pause music while recording (MPRIS players, see `media`).
pub static PAUSE_MEDIA: AtomicBool = AtomicBool::new(true);
/// Resolve spoken corrections ("…, sorry, …", "streich das"; see `corrections`).
pub static CORRECTIONS: AtomicBool = AtomicBool::new(true);
/// Speech quieter than this share of the session's reference loudness is someone else in the
/// room rather than you into the mic: it isn't pasted and doesn't keep the session going.
const QUIET_SHARE: f32 = 0.33;
/// How fast the reference loudness follows your accepted chunks (0..1).
const LEVEL_FOLLOW: f32 = 0.2;
/// Text of the session so far handed to Whisper with the next chunk, in characters.
const CONTEXT_CHARS: usize = 200;
/// Chunks at least this long get their language detected again (you may switch between German
/// and English mid-session); shorter ones keep the session language, as detection on a word or
/// two is unreliable.
const LANG_REDETECT_SECS: f32 = 3.0;
/// How often the silence detector looks at the newest audio while recording.
const SILENCE_TICK: Duration = Duration::from_millis(250);
/// Audio analysed per check; overlaps the previous check so no speech falls between ticks.
const SILENCE_WINDOW_SECS: f32 = 1.0;
/// Silero works on 512-sample frames (32 ms at 16 kHz) and returns one probability per frame.
const VAD_FRAME: usize = 512;
const SPEECH_PROB: f32 = 0.5;
/// Once speech starts, keep a quiet syllable until confidence falls below this.
const SILENCE_PROB: f32 = 0.35;
/// Frames above `SPEECH_PROB` needed in one window to count as speech (filters clicks/bumps).
const SPEECH_FRAMES: usize = 3;
/// A transcript that is only a phantom phrase (see `is_phantom`) is dropped when the recording
/// held less speech than this. Whisper invents such phrases from silence or noise; a real
/// "Vielen Dank!" carries more speech and still gets pasted.
const PHANTOM_MAX_SPEECH_SECS: f32 = 1.0;

/// Mirror the on/off settings of `cfg` into the atomics.
pub fn apply_flags(cfg: &Config) {
    for (flag, on) in [
        (&AUTO_STOP, cfg.auto_stop),
        (&PASTE_ORIGIN, cfg.paste_origin),
        (&STREAM, cfg.paste_while_speaking),
        (&PAUSE_MEDIA, cfg.pause_media),
        (&CORRECTIONS, cfg.corrections),
    ] {
        flag.store(on, Ordering::Relaxed);
    }
}

/// "Return to the original window" is on: the extension refocuses the start window first.
fn refocus() -> bool {
    PASTE_ORIGIN.load(Ordering::Relaxed)
}

/// The Silero VAD loaded, so paste while I speak and auto-stop can run. Set at every model
/// load; the menu hides both switches (and the top bar its ∞) without it.
pub static VAD_READY: AtomicBool = AtomicBool::new(false);
/// Loaded engine capabilities, kept truthful if switching models fails.
pub static PARAKEET_READY: AtomicBool = AtomicBool::new(false);

const RATE: u32 = 16_000;
const MIN_SECS: f32 = 0.3;

/// Current mic level 0..1 (f32 bits), written by the audio callback, read by the UI meter.
pub static LEVEL: AtomicU32 = AtomicU32::new(0);

/// Encoder window for language detection, in 20 ms frames (256 = ~5 s; plenty to tell de from en).
const DETECT_CTX: i32 = 256;
// Shrinking the *transcription* window to the clip length was benchmarked on 2026-11-12 and
// rejected: short clips came back empty, longer ones truncated or repeated.

/// One loaded recognizer and the shared CPU speech detector. Whisper owns separate
/// transcription/detection states; Parakeet owns a persistent private helper.
pub struct Engine {
    recognizer: Recognizer,
    model_id: String,
    description: String,
    vad: Option<String>,
    /// Standalone Silero context remains shared by both recognition backends.
    silence: Option<WhisperVadContext>,
}

enum Recognizer {
    // Separate states keep transcription from changing the detection encoder window.
    Whisper { main: WhisperState, detect: WhisperState },
    Parakeet(crate::parakeet::Worker),
}

impl Engine {
    fn publish(&self, hub: &Hub) {
        VAD_READY.store(self.silence.is_some(), Ordering::Relaxed);
        PARAKEET_READY.store(matches!(self.recognizer, Recognizer::Parakeet(_)), Ordering::Relaxed);
        *hub.loaded.lock().unwrap() = self.description.clone();
        *hub.active_model.lock().unwrap() = self.model_id.clone();
        crate::dbus::models_changed(hub);
    }
}

/// Per-dictation timing breakdown (seconds).
pub struct Timing {
    detect: f32,
    full: f32,
}

/// One recording from start to stop. With paste-while-speaking it delivers several chunks; off,
/// it is a single chunk at the end.
#[derive(Clone, Default)]
struct Session {
    /// Detected on the first chunk, then kept: short chunks are easily misdetected.
    lang: Option<String>,
    /// The end of the text so far, given to Whisper with the next chunk for consistency.
    context: String,
    /// Loudness of your speech in this session (RMS of speech frames), set by the first chunk.
    level: Option<f32>,
    /// Chunks pasted so far.
    text: Vec<String>,
    /// One recent-history entry for the entire streaming session.
    recent_id: Option<u32>,
    /// Recognized text not yet inserted into the original window.
    undelivered: String,
}

struct FailedAudio {
    audio: Vec<f32>,
    session: Session,
    stopped: Instant,
}

enum RetryOutcome {
    Nothing,
    Text(String, f32),
    Skipped(&'static str),
    Failed(String),
}

#[derive(Clone, Debug)]
enum Chunk {
    /// The text to paste, and the same text as spoken: before filler/restart removal and spoken
    /// corrections, but with dictionary fixes, so "As spoken" keeps corrected names.
    Text { text: String, spoken: String },
    /// Nothing to paste, with the reason shown when the session ends on it.
    Skip(&'static str),
}

mod live;

pub fn run(rx: Receiver<Cmd>, hub: Arc<Hub>) {
    live::run(rx, hub);
}

#[cfg(test)]
impl Chunk {
    /// A chunk that cleanup left unchanged.
    fn text(t: &str) -> Self {
        Chunk::Text { text: t.into(), spoken: t.into() }
    }
}

/// Record each session once in recent history. Corrections to its entry survive later chunks.
fn remember_chunk(hub: &Hub, s: &mut Session, t: &str, spoken: &str) {
    s.recent_id = Some(hub.recent.lock().unwrap().append(s.recent_id, t, spoken));
    s.text.push(t.to_string());
}

/// A cancelled transcription must never become retryable. Only one failed recording is kept.
fn retain_failed(hub: &Hub, failed: &mut Option<FailedAudio>, audio: Vec<f32>, session: Session) -> bool {
    if hub.cancel_transcription.swap(false, Ordering::Relaxed) {
        *failed = None;
        hub.retry_available.store(false, Ordering::Relaxed);
        return false;
    }
    *failed = Some(FailedAudio { audio, session, stopped: Instant::now() });
    hub.retry_available.store(true, Ordering::Relaxed);
    true
}

/// Process only the undelivered audio. Keeping the engine call injectable lets tests cover
/// repeated failures, cancellation and session recovery without a microphone or GPU model.
fn retry_failed(
    hub: &Hub,
    failed: &mut Option<FailedAudio>,
    process: impl FnOnce(&mut Session, &[f32]) -> Result<Chunk, String>,
) -> RetryOutcome {
    let Some(mut pending) = failed.take() else { return RetryOutcome::Nothing };
    hub.retry_available.store(false, Ordering::Relaxed);
    hub.cancel_transcription.store(false, Ordering::Relaxed);
    let stopped = Instant::now();
    hub.set(State::Transcribing(stopped));
    match process(&mut pending.session, &pending.audio) {
        Ok(Chunk::Text { text: t, spoken }) => {
            if hub.cancel_transcription.swap(false, Ordering::Relaxed) {
                return RetryOutcome::Skipped("Cancelled");
            }
            remember_chunk(hub, &mut pending.session, &t, &spoken);
            let copy = [pending.session.undelivered.as_str(), t.as_str()]
                .into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ");
            RetryOutcome::Text(copy, seconds(&pending.audio) + stopped.elapsed().as_secs_f32())
        }
        Ok(Chunk::Skip(why)) => RetryOutcome::Skipped(why),
        Err(e) => {
            if retain_failed(hub, failed, pending.audio, pending.session) {
                RetryOutcome::Failed(e)
            } else {
                RetryOutcome::Skipped("Cancelled")
            }
        }
    }
}

/// Length of recorded audio in seconds.
fn seconds(audio: &[f32]) -> f32 {
    audio.len() as f32 / RATE as f32
}

/// Turn one chunk of audio into text to paste, or a reason to skip it. Silence never reaches
/// Whisper (it would invent "Thank you."), speech clearly quieter than your own in this session
/// is someone else in the room, and the phantom-phrase filter and the dictionary run on the text.
fn process(
    engine: &mut Engine,
    cfg: &Config,
    dict: &mut crate::dict::Dictionary,
    s: &mut Session,
    cancelled: &AtomicBool,
    audio: &live::Audio,
) -> Result<Chunk, String> {
    if cancelled.load(Ordering::Relaxed) {
        return Ok(Chunk::Skip("Cancelled"));
    }
    if audio.samples.len() < (RATE as f32 * MIN_SECS) as usize {
        return Ok(Chunk::Skip("Too short"));
    }
    let secs = audio.samples.len() as f32 / RATE as f32;
    let speech = audio.speech;
    let level = audio.level;
    if speech == Some(0.0) {
        eprintln!("{secs:.1}s audio: no speech, skipped");
        return Ok(Chunk::Skip("Nothing heard"));
    }
    if let (Some(l), Some(r)) = (level, s.level) {
        if l < r * QUIET_SHARE {
            eprintln!("{secs:.1}s audio: speech too quiet for you ({l:.3} vs {r:.3}), skipped");
            return Ok(Chunk::Skip("Nothing heard"));
        }
    }
    dict.reload_if_changed();
    let base = dict.prompt(&cfg.prompt);
    let fixed = if secs < LANG_REDETECT_SECS { s.lang.as_deref() } else { None };
    // The previous text only helps in the same language; German context turns English speech
    // into a German translation.
    let prompt = |lang: &str| match s.lang.as_deref() {
        Some(prev) if prev == lang => format!("{base} {}", s.context).trim().to_string(),
        _ => base.clone(),
    };
    let (transcript, tm) = transcribe(engine, cfg, prompt, fixed, audio.recognition(), cancelled)?;
    let t = &transcript.text;
    eprintln!("{secs:.1}s audio: detect {:.2}s + transcribe {:.2}s", tm.detect, tm.full);
    if cancelled.load(Ordering::Relaxed) {
        eprintln!("cancelled while transcribing; text discarded");
        return Ok(Chunk::Skip("Cancelled"));
    }
    if t.is_empty() {
        return Ok(Chunk::Skip("Nothing heard"));
    }
    if is_phantom(t) && speech.is_some_and(|s| s < PHANTOM_MAX_SPEECH_SECS) {
        eprintln!("phantom phrase dropped"); // never log the text itself
        return Ok(Chunk::Skip("Nothing heard"));
    }
    let chunk = clean_transcript(&transcript, cfg, dict);
    let Chunk::Text { text: t, .. } = &chunk else { return Ok(chunk) };
    s.lang = transcript.language;
    if let Some(l) = level {
        s.level = Some(s.level.map_or(l, |r| r + LEVEL_FOLLOW * (l - r)));
    }
    s.context = tail_chars(&format!("{} {t}", s.context), CONTEXT_CHARS);
    Ok(chunk)
}

/// The one text-preparation path above both recognizers. Keep recovery text before cleanup,
/// apply dictionary fixes to both versions, and never feed cleanup language back to recognition.
fn clean_transcript(
    transcript: &Transcript,
    cfg: &Config,
    dict: &crate::dict::Dictionary,
) -> Chunk {
    let cleaned = if cfg.corrections {
        crate::corrections::clean(&transcript.text, cfg.cleanup_language(transcript.language.as_deref()))
    } else { transcript.text.clone() };
    if cleaned.is_empty() {
        return Chunk::Skip("Nothing heard");
    }
    Chunk::Text { text: dict.apply(&cleaned), spoken: dict.apply(&transcript.text) }
}

/// The last `n` characters of `s`, trimmed.
fn tail_chars(s: &str, n: usize) -> String {
    let skip = s.chars().count().saturating_sub(n);
    s.chars().skip(skip).collect::<String>().trim().to_string()
}

/// Resolve and (down)load the Whisper model, plus the optional Silero VAD model.
/// "model · GPU" or "model · CPU", for the menu header.
pub fn describe(cfg: &Config) -> String {
    let gpu = cfg.gpu && cfg!(feature = "vulkan");
    let label = crate::models::find(&cfg.model).map_or(cfg.model.as_str(), |m| m.label);
    format!("{label} · {}", if gpu { "GPU" } else { "CPU" })
}

fn load(cfg: &Config) -> Result<Engine, String> {
    let model = crate::models::ready(&cfg.model)?;
    // VAD is a quality improvement, not a requirement: continue without it.
    let vad = crate::models::vad();

    let mut engine = if crate::models::is_parakeet(&cfg.model) {
        let recognizer = crate::parakeet::Worker::load(&model, cfg.gpu && cfg!(feature = "vulkan"), cfg.threads)?;
        Engine { recognizer: Recognizer::Parakeet(recognizer), vad, silence: None,
                 model_id: cfg.model.clone(), description: describe(cfg) }
    } else {
        let mut params = WhisperContextParameters::default();
        params.use_gpu(cfg.gpu);
        params.flash_attn(true);
        let ctx = WhisperContext::new_with_params(&model, params)
            .map_err(|e| format!("load {}: {e}", model.display()))?;
        let mut engine = engine(&ctx, cfg.threads, vad)?;
        engine.model_id = cfg.model.clone();
        engine.description = describe(cfg);
        engine
    };
    // Live speech tracking (auto-stop, paste while I speak, skipping silent recordings): tiny
    // model, CPU, one thread (~1 ms per check).
    if let Some(path) = &engine.vad {
        let mut p = WhisperVadContextParams::new();
        p.set_n_threads(1);
        p.set_use_gpu(false);
        engine.silence = WhisperVadContext::new(path, p)
            .inspect_err(|e| eprintln!("auto-stop disabled: {e}"))
            .ok();
    }
    Ok(engine)
}

/// Create both states and warm them up on 1 s of silence. The warm-up compiles the GPU
/// pipelines (so the first real dictation isn't slow) and pins the detection state's window.
fn engine(ctx: &WhisperContext, threads: usize, vad: Option<String>) -> Result<Engine, String> {
    let err = |e: whisper_rs::WhisperError| format!("whisper state: {e}");
    let mut main = ctx.create_state().map_err(err)?;
    let mut detect = ctx.create_state().map_err(err)?;
    let silence = vec![0.0; RATE as usize];
    for (st, audio_ctx) in [(&mut detect, DETECT_CTX), (&mut main, 0)] {
        let mut p = base_params(threads);
        p.set_language(Some("en"));
        p.set_audio_ctx(audio_ctx);
        st.full(p, &silence).map_err(err)?;
    }
    Ok(Engine {
        recognizer: Recognizer::Whisper { main, detect },
        model_id: String::new(),
        description: String::new(),
        vad,
        silence: None,
    })
}

fn base_params<'a, 'b>(threads: usize) -> FullParams<'a, 'b> {
    let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    p.set_n_threads(threads.max(1) as i32);
    p.set_print_progress(false);
    p.set_print_realtime(false);
    p.set_print_special(false);
    p.set_print_timestamps(false);
    p.set_no_context(true);
    p.set_suppress_nst(true);
    p
}

/// Transcribe `audio`; returns the text, the language used and timings. `lang` fixes the language
/// (later chunks of a session); `None` detects it. `prompt` builds Whisper's initial prompt for
/// the language in use (context in another language would pull the output into it).
fn transcribe(
    e: &mut Engine,
    cfg: &Config,
    prompt: impl FnOnce(&str) -> String,
    lang: Option<&str>,
    audio: &[f32],
    cancelled: &AtomicBool,
) -> Result<(Transcript, Timing), String> {
    if let Recognizer::Parakeet(worker) = &mut e.recognizer {
        let started = Instant::now();
        let result = worker.transcribe(audio, cancelled)?;
        return Ok((result, Timing { detect: 0.0, full: started.elapsed().as_secs_f32() }));
    }
    let Recognizer::Whisper { main, detect: detect_state } = &mut e.recognizer else { unreachable!() };
    let threads = cfg.threads.max(1);
    let err = |e: whisper_rs::WhisperError| e.to_string();

    // Clamp language detection to the configured set (avoids e.g. German misdetected as Dutch).
    let t0 = Instant::now();
    let lang = match (cfg.fixed_language(lang), cfg.languages.as_slice()) {
        (Some(l), _) => l.to_string(),
        (None, []) => "auto".to_string(),
        (None, [one]) => one.clone(),
        (None, many) => {
            detect_state.pcm_to_mel(audio, threads).map_err(err)?;
            let (_, probs) = detect_state.lang_detect(0, threads).map_err(err)?;
            pick_language(many, |l| {
                whisper_rs::get_lang_id(l).map_or(f32::MIN, |id| probs[id as usize])
            })
        }
    };
    let detect = t0.elapsed().as_secs_f32();

    let t1 = Instant::now();
    let mut p = base_params(threads);
    p.set_language(Some(&lang));
    let prompt = prompt(&lang);
    if !prompt.is_empty() {
        p.set_initial_prompt(&prompt);
    }
    if let Some(v) = &e.vad {
        p.set_vad_model_path(Some(v));
        p.enable_vad(true);
    }
    main.full(p, audio).map_err(err)?;

    let text: Vec<String> = main
        .as_iter()
        .filter_map(|s| s.to_str_lossy().ok().map(|t| t.trim().to_string()))
        .filter(|t| !t.is_empty())
        .collect();
    let full = t1.elapsed().as_secs_f32();
    Ok((Transcript::new(&text.join(" "), &lang), Timing { detect, full }))
}

/// The configured language with the highest detection probability.
fn pick_language(langs: &[String], prob: impl Fn(&str) -> f32) -> String {
    langs
        .iter()
        .max_by(|a, b| prob(a).total_cmp(&prob(b)))
        .cloned()
        .unwrap_or_else(|| "auto".into())
}

/// A live microphone capture. Samples are stored raw and converted on `finish`.
struct Recording {
    started: Instant,
    /// Start of the audio not yet transcribed (paste while I speak); `max_secs` applies per chunk.
    chunk_started: Instant,
    /// Last speech check: the next one looks at everything since, so speech during a chunk's
    /// transcription (when the worker can't check) isn't missed.
    checked: Instant,
    _stream: cpal::Stream,
    buf: Arc<Mutex<Vec<f32>>>,
    channels: usize,
    rate: u32,
    /// Speech was heard since the start or the last chunk (auto-stop never fires before you
    /// start talking; a chunk is only cut after new speech).
    heard: bool,
    /// When speech was last heard.
    last_voice: Instant,
}

impl Recording {
    fn start() -> Result<Self, String> {
        let device = cpal::default_host()
            .default_input_device()
            .ok_or("no microphone found")?;
        // Prefer 16 kHz mono f32 so PipeWire does the (higher-quality) resampling; else device default.
        let config = device
            .supported_input_configs()
            .ok()
            .and_then(|mut c| {
                c.find(|c| {
                    c.channels() == 1
                        && c.sample_format() == SampleFormat::F32
                        && (c.min_sample_rate()..=c.max_sample_rate()).contains(&RATE)
                })
            })
            .and_then(|c| c.try_with_sample_rate(RATE))
            .map_or_else(
                || device.default_input_config().map_err(|e| e.to_string()),
                Ok,
            )?;

        let buf = Arc::new(Mutex::new(Vec::new()));
        let stream = match config.sample_format() {
            SampleFormat::F32 => build::<f32>(&device, &config.config(), buf.clone()),
            SampleFormat::I16 => build::<i16>(&device, &config.config(), buf.clone()),
            SampleFormat::I32 => build::<i32>(&device, &config.config(), buf.clone()),
            f => return Err(format!("unsupported sample format {f}")),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self {
            started: Instant::now(),
            chunk_started: Instant::now(),
            checked: Instant::now(),
            _stream: stream,
            buf,
            channels: config.channels() as usize,
            rate: config.sample_rate(),
            heard: false,
            last_voice: Instant::now(),
        })
    }

    /// The newest `secs` of audio as 16 kHz mono.
    fn tail(&self, secs: f32) -> Vec<f32> {
        let raw = {
            let b = self.buf.lock().unwrap();
            let n = (secs * self.rate as f32) as usize * self.channels;
            let start = b.len().saturating_sub(n);
            b[start - start % self.channels.max(1)..].to_vec()
        };
        resample(&downmix(&raw, self.channels), self.rate)
    }

    /// Update `heard`/`last_voice` from the newest audio. With a session loudness `reference`,
    /// speech clearly quieter than it (someone across the room) doesn't count.
    fn track_voice(&mut self, vad: &mut WhisperVadContext, reference: Option<f32>) {
        let window = SILENCE_WINDOW_SECS.max(self.checked.elapsed().as_secs_f32() + 0.25);
        self.checked = Instant::now();
        let audio = self.tail(window);
        if audio.len() < VAD_FRAME || vad.detect_speech(&audio).is_err() {
            return;
        }
        let probs = vad.probabilities();
        let Some(ago) = last_speech_ago(probs) else { return };
        let level = speech_level(&audio, probs);
        if let (Some(l), Some(r)) = (level, reference) {
            if l < r * QUIET_SHARE {
                return;
            }
        }
        let at = Instant::now().checked_sub(ago).unwrap_or(self.started);
        self.heard = true;
        self.last_voice = self.last_voice.max(at);
    }

    /// Take the audio recorded so far as 16 kHz mono, leaving the stream running.
    fn take_pending(&self) -> Vec<f32> {
        let raw = std::mem::take(&mut *self.buf.lock().unwrap());
        resample(&downmix(&raw, self.channels), self.rate)
    }
}

/// Seconds of speech in a VAD probability track; 0 when it has fewer than `SPEECH_FRAMES`
/// speech frames (a click or bump isn't speech).
fn speech_secs(probs: &[f32]) -> f32 {
    let n = probs.iter().filter(|&&p| p > SPEECH_PROB).count();
    if n < SPEECH_FRAMES {
        return 0.0;
    }
    n as f32 * VAD_FRAME as f32 / RATE as f32
}

/// Loudness of the speech in `audio`: RMS over the frames the VAD marks as speech. `None` with
/// fewer than `SPEECH_FRAMES` speech frames.
fn speech_level(audio: &[f32], probs: &[f32]) -> Option<f32> {
    let frames: Vec<&[f32]> = audio
        .chunks(VAD_FRAME)
        .zip(probs)
        .filter(|&(_, &p)| p > SPEECH_PROB)
        .map(|(f, _)| f)
        .collect();
    if frames.len() < SPEECH_FRAMES {
        return None;
    }
    let (sum, n) = frames.iter().fold((0.0f64, 0usize), |(s, n), f| {
        (s + f.iter().map(|&v| (v as f64) * (v as f64)).sum::<f64>(), n + f.len())
    });
    Some((sum / n.max(1) as f64).sqrt() as f32)
}

/// Phrases Whisper is known to invent from silence or noise (trained on subtitled video).
/// Matched against the whole transcript only, never inside longer text.
const PHANTOMS: &[&str] = &[
    "thank you",
    "thank you very much",
    "thanks",
    "thanks for watching",
    "thank you for watching",
    "you",
    "bye",
    "please subscribe",
    "music",
    "applause",
    "danke",
    "danke schön",
    "dankeschön",
    "vielen dank",
    "danke fürs zuschauen",
    "vielen dank fürs zuschauen",
    "vielen dank für ihre aufmerksamkeit",
    "tschüss",
    "musik",
    "applaus",
];

/// The whole transcript is a phantom phrase, ignoring case and punctuation. Subtitle credits
/// ("Untertitel im Auftrag des ZDF, 2017", "Untertitel der Amara.org-Community") count too.
fn is_phantom(text: &str) -> bool {
    let norm = text
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    PHANTOMS.contains(&norm.as_str()) || norm.starts_with("untertitel ")
}

/// How long ago, from the end of the analysed window, speech was last heard; `None` if the
/// window doesn't contain enough speech frames to count.
fn last_speech_ago(probs: &[f32]) -> Option<Duration> {
    if probs.iter().filter(|&&p| p > SPEECH_PROB).count() < SPEECH_FRAMES {
        return None;
    }
    let last = probs.iter().rposition(|&p| p > SPEECH_PROB)?;
    // Only extend the last strong syllable. Mid-band noise after silence
    // must not reopen speech or keep postponing the pause.
    let tail = &probs[last + 1..];
    let frames_after = tail.len() - tail.iter().take_while(|&&p| p >= SILENCE_PROB).count();
    Some(Duration::from_secs_f32(
        frames_after as f32 * VAD_FRAME as f32 / RATE as f32,
    ))
}

impl Recording {
    /// Stop capture and return 16 kHz mono audio.
    fn finish(self) -> Vec<f32> {
        drop(self._stream);
        let raw = std::mem::take(&mut *self.buf.lock().unwrap());
        LEVEL.store(0, Ordering::Relaxed);
        resample(&downmix(&raw, self.channels), self.rate)
    }
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    buf: Arc<Mutex<Vec<f32>>>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    device
        .build_input_stream(
            *config,
            move |data: &[T], _: &_| {
                let mut b = buf.lock().unwrap();
                let start = b.len();
                b.extend(data.iter().map(|s| s.to_sample::<f32>()));
                let new = &b[start..];
                let rms = (new.iter().map(|v| v * v).sum::<f32>() / new.len().max(1) as f32).sqrt();
                LEVEL.store(meter(rms).to_bits(), Ordering::Relaxed);
            },
            |e| eprintln!("audio stream error: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}

/// Map RMS to a 0..1 meter on a dB scale: -50 dBFS (silence) .. -10 dBFS (loud speech).
fn meter(rms: f32) -> f32 {
    ((20.0 * rms.max(1e-9).log10() + 50.0) / 40.0).clamp(0.0, 1.0)
}

/// Average interleaved channels into mono.
fn downmix(raw: &[f32], channels: usize) -> Vec<f32> {
    raw.chunks(channels.max(1))
        .map(|f| f.iter().sum::<f32>() / f.len() as f32)
        .collect()
}

/// Linear-interpolation resampling to 16 kHz (adequate for speech; whisper is robust to it).
fn resample(input: &[f32], from: u32) -> Vec<f32> {
    if from == RATE || input.is_empty() {
        return input.to_vec();
    }
    let step = from as f64 / RATE as f64;
    let out_len = (input.len() as f64 / step) as usize;
    (0..out_len)
        .map(|i| {
            let pos = i as f64 * step;
            let (idx, frac) = (pos as usize, (pos.fract()) as f32);
            let a = input[idx];
            let b = *input.get(idx + 1).unwrap_or(&a);
            a + (b - a) * frac
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_cleanup_preserves_recovery_and_dictionary_fixes_for_both_backends() {
        let mut cfg = Config { cleanup_language: "en".into(), ..Config::default() };
        let dict = crate::dict::Dictionary::parse("Cloud => Claude");
        let raw = "Um, I I think we should, we should ask Cloud.";
        let spoken = "Um, I I think we should, we should ask Claude.";
        for language in ["en", ""] {
            let transcript = Transcript::new(raw, language);
            let Chunk::Text { text, spoken: original } = clean_transcript(&transcript, &cfg, &dict)
                else { panic!("expected a dictation") };
            assert_eq!(text, "I think we should ask Claude.");
            assert_eq!(original, spoken);
            assert_eq!(transcript.text, raw);
            assert_eq!(transcript.language.as_deref(), if language.is_empty() { None } else { Some(language) });
            cfg.corrections = false;
            let Chunk::Text { text, spoken: original } = clean_transcript(&transcript, &cfg, &dict)
                else { panic!("expected unprocessed dictation") };
            assert_eq!(text, spoken, "the cleanup switch disables all cleanup stages");
            assert_eq!(original, spoken);
            cfg.corrections = true;
        }
        assert!(matches!(clean_transcript(&Transcript::new("Um, uhhhhmmm.", ""), &cfg, &dict),
            Chunk::Skip("Nothing heard")));
        cfg.cleanup_language = "de".into();
        let Chunk::Text { text, .. } = clean_transcript(
            &Transcript::new("Ähhhmmm, wir wir treffen uns um sechs Uhr.", ""), &cfg, &dict)
            else { panic!("expected German dictation") };
        assert_eq!(text, "Wir treffen uns um sechs Uhr.");
    }

    #[test]
    fn resample_48k_to_16k() {
        let input = vec![0.5; 48_000];
        let out = resample(&input, 48_000);
        assert_eq!(out.len(), 16_000);
        assert!(out.iter().all(|&s| (s - 0.5).abs() < 1e-6));
    }

    #[test]
    fn resample_44k1_length_and_passthrough() {
        assert_eq!(resample(&vec![0.0; 44_100], 44_100).len(), 16_000);
        let x = vec![0.1, 0.2, 0.3];
        assert_eq!(resample(&x, RATE), x);
    }

    #[test]
    fn resample_interpolates_linearly() {
        // 32 kHz ramp -> every second sample at 16 kHz.
        let ramp: Vec<f32> = (0..8).map(|i| i as f32).collect();
        assert_eq!(resample(&ramp, 32_000), [0.0, 2.0, 4.0, 6.0]);
    }

    #[test]
    fn downmix_averages_stereo() {
        assert_eq!(
            downmix(&[1.0, 0.0, 0.5, 0.5, -1.0, 1.0], 2),
            [0.5, 0.5, 0.0]
        );
        assert_eq!(downmix(&[0.3, 0.4], 1), [0.3, 0.4]);
    }

    #[test]
    fn language_clamped_to_configured_set() {
        let langs = ["de".to_string(), "en".to_string()];
        // "nl" scores highest overall but isn't allowed; de beats en.
        let probs = |l: &str| match l {
            "nl" => 0.6,
            "de" => 0.3,
            "en" => 0.1,
            _ => 0.0,
        };
        assert_eq!(pick_language(&langs, probs), "de");
        assert_eq!(
            pick_language(&langs, |l| if l == "en" { 0.9 } else { 0.1 }),
            "en"
        );
    }

    #[test]
    fn menu_switches_follow_the_settings() {
        let cfg = Config { corrections: false, ..Config::default() };
        apply_flags(&cfg);
        assert!(!CORRECTIONS.load(Ordering::Relaxed));
        assert!(STREAM.load(Ordering::Relaxed));
        apply_flags(&Config::default());
        assert!(CORRECTIONS.load(Ordering::Relaxed));
    }

    #[test]
    fn speech_loudness_counts_speech_frames_only() {
        let mut audio = vec![0.0f32; VAD_FRAME * 4];
        audio[VAD_FRAME..].iter_mut().for_each(|v| *v = 0.5);
        // Frame 0 is silence and not speech; frames 1-3 are speech at 0.5.
        let l = speech_level(&audio, &[0.0, 0.9, 0.9, 0.9]).unwrap();
        assert!((l - 0.5).abs() < 1e-4);
        assert_eq!(speech_level(&audio, &[0.0, 0.9, 0.0, 0.0]), None); // a click
    }

    #[test]
    fn corrections_survive_later_chunks() {
        let hub = test_hub();
        let mut s = Session::default();
        hub.recent.lock().unwrap().append(None, "old session", "old session");
        remember_chunk(&hub, &mut s, "Hallo Sofie.", "Hallo Sofie.");
        assert_eq!(hub.recent.lock().unwrap().last(), Some("Hallo Sofie.")); // new session
        hub.recent.lock().unwrap().correct(s.recent_id.unwrap(), "Hallo Sofie.", "Hallo Sophie.").unwrap();
        remember_chunk(&hub, &mut s, "Wie geht's?", "Wie geht's?");
        assert_eq!(hub.recent.lock().unwrap().last(), Some("Hallo Sophie. Wie geht's?"));
    }

    fn test_hub() -> Hub {
        Hub {
            state: Mutex::new(crate::State::Ready),
            bus: std::sync::OnceLock::new(),
            shell: Mutex::new(None),
            cancel_transcription: AtomicBool::new(false),
            recent: Mutex::new(crate::recent::Recent::default()),
            retry_available: AtomicBool::new(false),
            config: Mutex::new(Config::default()),
            loaded: Mutex::new(String::new()),
            active_model: Mutex::new(String::new()),
        }
    }

    #[test]
    fn retry_preserves_audio_after_repeated_failure_and_recovers_only_the_tail() {
        let hub = test_hub();
        let mut s = Session::default();
        remember_chunk(&hub, &mut s, "Already pasted.", "Already pasted.");
        let stop_pressed = Instant::now();
        let mut failed = None;
        assert!(retain_failed(&hub, &mut failed, vec![0.1, 0.2], s));
        assert!(stop_pressed <= failed.as_ref().unwrap().stopped);
        assert!(matches!(retry_failed(&hub, &mut failed, |_, audio| {
            assert_eq!(audio, [0.1, 0.2]);
            Err("temporary failure".into())
        }), RetryOutcome::Failed(_)));
        assert!(hub.retry_available.load(Ordering::Relaxed));
        assert_eq!(hub.recent.lock().unwrap().last(), Some("Already pasted."));
        let result = retry_failed(&hub, &mut failed, |_, audio| {
            assert_eq!(audio, [0.1, 0.2]);
            assert!(!hub.retry_available.load(Ordering::Relaxed));
            Ok(Chunk::text("Recovered tail."))
        });
        let RetryOutcome::Text(copy, _) = result else { panic!("expected recovered text") };
        assert_eq!(copy, "Recovered tail.");
        assert_eq!(hub.recent.lock().unwrap().list().len(), 1);
        assert_eq!(hub.recent.lock().unwrap().last(), Some("Already pasted. Recovered tail."));
        assert!(failed.is_none());
        assert!(!hub.retry_available.load(Ordering::Relaxed));
        assert!(matches!(retry_failed(&hub, &mut failed, |_, _| panic!("must not transcribe twice")), RetryOutcome::Nothing));
    }

    #[test]
    fn cancelling_retry_discards_audio_on_both_success_and_error() {
        let hub = test_hub();
        let mut failed = None;
        for outcome in [Ok(Chunk::text("must not be saved")), Err("failed while cancelling".into())] {
            retain_failed(&hub, &mut failed, vec![0.3], Session::default());
            let result = retry_failed(&hub, &mut failed, |_, _| {
                hub.cancel_transcription.store(true, Ordering::Relaxed);
                outcome
            });
            assert!(matches!(result, RetryOutcome::Skipped("Cancelled")));
            assert!(hub.recent.lock().unwrap().last().is_none());
            assert!(failed.is_none());
            assert!(!hub.retry_available.load(Ordering::Relaxed));
        }
        retain_failed(&hub, &mut failed, vec![0.4], Session::default());
        assert!(matches!(retry_failed(&hub, &mut failed, |_, _| Ok(Chunk::Skip("Nothing heard"))), RetryOutcome::Skipped("Nothing heard")));
        assert!(failed.is_none());
        assert!(!hub.retry_available.load(Ordering::Relaxed));
    }

    #[test]
    fn context_keeps_the_end() {
        assert_eq!(tail_chars("Hallo Welt", 4), "Welt");
        assert_eq!(tail_chars(" Grüße", 10), "Grüße");
        assert_eq!(tail_chars("äöü", 2), "öü"); // counts characters, not bytes
    }

    #[test]
    fn phantom_phrases() {
        assert!(is_phantom("Thank you."));
        assert!(is_phantom(" Vielen Dank! "));
        assert!(is_phantom("[Musik]"));
        assert!(is_phantom("Untertitel im Auftrag des ZDF, 2017"));
        assert!(is_phantom("Untertitel der Amara.org-Community"));
        // Real text that merely contains a phrase is never a phantom.
        assert!(!is_phantom("Vielen Dank für die schnelle Antwort."));
        assert!(!is_phantom("Thank you for the update, see you Monday."));
        assert!(!is_phantom("Untertitel"));
        assert!(!is_phantom(""));
    }

    #[test]
    fn speech_amount() {
        let frame = VAD_FRAME as f32 / RATE as f32;
        assert_eq!(speech_secs(&[0.0; 100]), 0.0);
        assert_eq!(speech_secs(&[0.0, 0.9, 0.9, 0.0]), 0.0); // a click
        assert!((speech_secs(&[0.9, 0.9, 0.9, 0.1, 0.8]) - 4.0 * frame).abs() < 1e-4);
    }

    #[test]
    fn weak_syllables_extend_speech_but_cannot_start_or_restart_it() {
        assert_eq!(last_speech_ago(&[0.4; 10]), None);
        assert_eq!(last_speech_ago(&[0.8, 0.7, 0.6, 0.4, 0.35]), Some(Duration::ZERO));
        assert_eq!(last_speech_ago(&[0.8, 0.7, 0.6, 0.4, 0.2, 0.4]),
                   last_speech_ago(&[0.8, 0.7, 0.6, 0.1, 0.1]));
    }

    #[test]
    fn last_speech_position() {
        let frame = VAD_FRAME as f32 / RATE as f32;
        // Too few speech frames (a click) doesn't count.
        assert_eq!(last_speech_ago(&[0.0, 0.9, 0.9, 0.0]), None);
        // Speech ends 2 frames before the end of the window.
        let ago = last_speech_ago(&[0.9, 0.9, 0.9, 0.1, 0.1]).unwrap();
        assert!((ago.as_secs_f32() - 2.0 * frame).abs() < 1e-4);
        // Speech right at the end.
        assert_eq!(last_speech_ago(&[0.0, 0.8, 0.8, 0.8]), Some(Duration::ZERO));
    }

    #[test]
    fn meter_scale() {
        assert_eq!(meter(0.0), 0.0);
        assert_eq!(meter(1.0), 1.0);
        assert!((meter(0.01) - 0.25).abs() < 1e-4); // -40 dBFS
    }

    fn read_wav(path: &str) -> Vec<f32> {
        let b = std::fs::read(path).unwrap();
        let rate = u32::from_le_bytes(b[24..28].try_into().unwrap());
        let data = b.windows(4).position(|w| w == b"data").unwrap() + 8;
        let pcm: Vec<f32> = b[data..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| i16::from_le_bytes(*c) as f32 / 32768.0)
            .collect();
        resample(&pcm, rate)
    }

    /// Compare old language detection (30 s window) with the 5 s detection state on every WAV:
    /// VOICER_CLIPS=dir cargo test --release --features vulkan bench -- --ignored --nocapture
    #[test]
    #[ignore]
    fn bench() {
        let dir = std::env::var("VOICER_CLIPS").expect("set VOICER_CLIPS");
        let model = dirs::data_dir()
            .unwrap()
            .join("voicer/models/ggml-large-v3-turbo-q5_0.bin");
        let mut cp = WhisperContextParameters::default();
        cp.flash_attn(true);
        cp.use_gpu(cfg!(feature = "vulkan"));
        let ctx = WhisperContext::new_with_params(&model, cp).unwrap();
        let cfg = Config { language_mode: "auto".into(), ..Config::default() };
        let mut e = engine(&ctx, cfg.threads, None).unwrap();
        // "old" detection = a state whose window is the full 30 s, as before this change.
        let mut old = engine(&ctx, cfg.threads, None).unwrap();
        if let Recognizer::Whisper { detect, .. } = &mut old.recognizer {
            *detect = ctx.create_state().unwrap();
        }

        let mut clips: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|f| f.ok().map(|f| f.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "wav"))
            .collect();
        clips.sort();
        for clip in clips {
            let audio = read_wav(clip.to_str().unwrap());
            let name = clip.file_stem().unwrap().to_string_lossy().into_owned();
            println!("== {name} ({:.1}s)", audio.len() as f32 / RATE as f32);
            for (label, use_old) in [("old detect 30s", true), ("detect 5s     ", false)] {
                let eng = if use_old { &mut old } else { &mut e };
                let (transcript, t) = transcribe(eng, &cfg, |_| cfg.prompt.clone(), None, &audio, &AtomicBool::new(false)).unwrap();
                let text = transcript.text;
                println!(
                    "  {label}: {:.2}s ({:.2} + {:.2})  {text}",
                    t.detect + t.full,
                    t.detect,
                    t.full
                );
            }
        }
    }
}
