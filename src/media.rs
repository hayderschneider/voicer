//! Pause music while recording: every MPRIS player that is playing when a recording starts
//! (Spotify, browser video, podcasts) is paused, and exactly those are resumed when it ends.
//! Players you had paused yourself stay paused. Runs on its own thread, in order, so a slow or
//! stuck player never delays a recording, and a resume can't overtake the pause before it.
use std::sync::OnceLock;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Sender};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

enum Cmd {
    Pause,
    Resume,
}

static TX: OnceLock<Sender<Cmd>> = OnceLock::new();

/// Start the media thread on its own session-bus connection.
pub fn start() {
    let (tx, rx) = mpsc::channel();
    if TX.set(tx).is_err() {
        return;
    }
    std::thread::spawn(move || {
        let Ok(bus) = zbus::blocking::Connection::session() else {
            eprintln!("pause music: no session bus");
            return;
        };
        let mut paused: Vec<String> = Vec::new();
        for cmd in rx {
            match cmd {
                Cmd::Pause => {
                    for name in players(&bus) {
                        if status(&bus, &name).as_deref() == Some("Playing")
                            && call(&bus, &name, "Pause")
                        {
                            paused.push(name);
                        }
                    }
                }
                Cmd::Resume => {
                    for name in paused.drain(..) {
                        // Skip one you started or stopped yourself in the meantime.
                        if status(&bus, &name).as_deref() == Some("Paused") {
                            call(&bus, &name, "Play");
                        }
                    }
                }
            }
        }
    });
}

/// A recording started: pause what is playing (if the setting is on).
pub fn pause() {
    if crate::worker::PAUSE_MEDIA.load(Ordering::Relaxed) {
        send(Cmd::Pause);
    }
}

/// The recording ended: resume what `pause` paused. Always sent, so switching the setting off
/// mid-recording still brings the music back.
pub fn resume() {
    send(Cmd::Resume);
}

fn send(cmd: Cmd) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(cmd);
    }
}

fn players(bus: &zbus::blocking::Connection) -> Vec<String> {
    zbus::blocking::fdo::DBusProxy::new(bus)
        .and_then(|p| p.list_names().map_err(Into::into))
        .map(|names| {
            names
                .into_iter()
                .map(|n| n.to_string())
                .filter(|n| n.starts_with(PREFIX))
                .collect()
        })
        .unwrap_or_default()
}

fn proxy<'a>(bus: &zbus::blocking::Connection, name: &'a str) -> Option<zbus::blocking::Proxy<'a>> {
    zbus::blocking::Proxy::new(bus, name, PATH, PLAYER).ok()
}

fn status(bus: &zbus::blocking::Connection, name: &str) -> Option<String> {
    proxy(bus, name)?.get_property::<String>("PlaybackStatus").ok()
}

fn call(bus: &zbus::blocking::Connection, name: &str, method: &str) -> bool {
    proxy(bus, name).is_some_and(|p| p.call_method(method, &()).is_ok())
}
