mod corrections;
mod dbus;
mod dict;
mod inject;
mod media;
mod models;
mod parakeet;
mod private_files;
mod recent;
mod settings;
mod shell;
mod stats;
mod transcript;
mod worker;

pub use settings::Config;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The recording message while text waits for the original window; the extension shows it.
pub const HELD: &str = "Text waiting for the original window";
pub const UNAVAILABLE: &str = "Live paste unavailable. Text is saved until you stop.";

#[derive(Clone, PartialEq)]
pub enum State {
    Loading,
    Ready,
    /// Start time and an optional delivery status (never dictated text).
    Recording(Instant, &'static str),
    Transcribing(Instant),
    /// Done for `DONE_FLASH`, then Ready. Empty message on a plain paste; otherwise a short note ("Nothing heard", ...).
    Done(String, Instant),
    Error(String),
}

pub enum Cmd {
    /// Start, or stop and paste (hotkey, menu). `send`: the Shift variant of the hotkey, which
    /// presses Enter after pasting. `at`: when the key was pressed (tap again to send).
    Toggle { at: Instant, send: bool },
    /// Separate press/release edges. A release must never start a recording.
    Hold(bool),
    /// Discard the current recording without transcribing.
    Cancel,
    /// Paste the last transcript again (SIGUSR2).
    Repaste,
    /// Retry the retained failed audio. The recovered text is copied, never auto-pasted.
    Retry,
    /// Explicitly discard the failed audio without changing recent transcripts.
    DiscardRetry,
    /// Internal: the recording reached `max_secs`.
    MaxLength,
    /// Internal: speech was followed by `auto_stop_secs` of silence; stop and paste.
    AutoStop,
    /// Internal (paste while I speak): `session_end_secs` without speech; finish the session.
    SessionEnd,
    /// The model or GPU setting changed: load the model again (after the current recording).
    Reload,
    /// Wake the idle loop to recompute its model deadline.
    IdlePolicyChanged,
}

pub const DONE_FLASH: Duration = Duration::from_millis(1500);

impl State {
    /// (name, message) as sent over D-Bus.
    pub fn wire(&self) -> (&'static str, String) {
        match self {
            State::Loading => ("loading", String::new()),
            State::Ready => ("ready", String::new()),
            State::Recording(_, message) => ("recording", (*message).to_string()),
            State::Transcribing(_) => ("transcribing", String::new()),
            State::Done(m, _) => ("done", m.clone()),
            State::Error(e) => ("error", e.clone()),
        }
    }
}

/// State shared between the worker and the front-end (D-Bus/GNOME extension).
pub struct Hub {
    state: Mutex<State>,
    pub bus: OnceLock<zbus::blocking::Connection>,
    /// GNOME Shell's unique bus name, set when the extension calls `Attach` (verified as GNOME
    /// Shell). Pastes go to the extension there; `None` means copy only.
    pub shell: Mutex<Option<zbus::names::OwnedUniqueName>>,
    /// Three latest dictation sessions, for recovery and correction. Memory only.
    pub recent: Mutex<recent::Recent>,
    /// Failed audio itself belongs to the worker; the shell only needs its availability.
    pub retry_available: AtomicBool,
    /// Set immediately by D-Bus Cancel, before its command is queued. The control loop also
    /// checks it before accepting a recognition result; jobs have separate cancellation flags.
    pub cancel_transcription: AtomicBool,
    /// Current settings, changed by the extension (`Configure`); the worker reads a snapshot
    /// per command.
    pub config: Mutex<Config>,
    /// What is actually loaded, "model · GPU" (the setting may name another model that failed
    /// to load).
    pub loaded: Mutex<String>,
    /// Model still held by the engine, including after a failed model switch.
    pub active_model: Mutex<String>,
}

impl Hub {
    pub fn config(&self) -> Config {
        self.config.lock().unwrap().clone()
    }

    pub fn get(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    pub fn set(&self, s: State) {
        let wire = s.wire();
        *self.state.lock().unwrap() = s;
        if let Some(bus) = self.bus.get() {
            dbus::changed(bus, wire);
        }
    }
}

/// Hold an exclusive lock so a second instance exits instead of doubling up on SIGUSR1.
fn single_instance() -> Option<std::fs::File> {
    let dir = dirs::runtime_dir().unwrap_or_else(std::env::temp_dir);
    let file = std::fs::File::create(dir.join("voicer.lock")).ok()?;
    file.try_lock().ok()?;
    Some(file)
}

fn main() -> Result<(), String> {
    if let Some(a) = std::env::args().nth(1) {
        return Err(format!("voicer takes no arguments (got {a}); settings are in the GNOME extension's preferences"));
    }
    let Some(_lock) = single_instance() else {
        eprintln!("voicer is already running");
        return Ok(());
    };

    private_files::secure_existing();
    let cfg = settings::load();
    worker::apply_flags(&cfg);
    let hub = Arc::new(Hub {
        state: Mutex::new(State::Loading),
        bus: OnceLock::new(),
        shell: Mutex::new(None),
        cancel_transcription: AtomicBool::new(false),
        recent: Mutex::new(recent::Recent::default()),
        retry_available: AtomicBool::new(false),
        config: Mutex::new(cfg),
        loaded: Mutex::new(String::new()),
        active_model: Mutex::new(String::new()),
    });
    let (tx, rx) = mpsc::channel();

    // Global hotkeys: SIGUSR1 -> Toggle, SIGUSR2 -> Repaste, SIGRTMIN+1 -> Toggle and send
    // (`pkill -USR1 -x voicer`, `pkill --signal RTMIN+1 -x voicer` for the Shift variant).
    use signal_hook::consts::{SIGUSR1, SIGUSR2};
    let send_sig = libc::SIGRTMIN() + 1;
    let mut signals = signal_hook::iterator::Signals::new([SIGUSR1, SIGUSR2, send_sig])
        .map_err(|e| e.to_string())?;
    let sig_tx = tx.clone();
    std::thread::spawn(move || {
        for sig in signals.forever() {
            let at = Instant::now();
            let _ = sig_tx.send(match sig {
                SIGUSR2 => Cmd::Repaste,
                s if s == send_sig => Cmd::Toggle { at, send: true },
                _ => Cmd::Toggle { at, send: false },
            });
        }
    });

    // D-Bus service for the GNOME extension; hotkeys still work without it.
    match dbus::serve(tx.clone(), hub.clone()) {
        Ok(conn) => {
            let _ = hub.bus.set(conn);
        }
        Err(e) => eprintln!("D-Bus unavailable: {e}"),
    }

    media::start();
    worker::run(rx, hub);
    Ok(())
}
