//! Pasting through the GNOME extension. The extension exports `org.gnome.Shell.Extensions.Voicer`
//! on GNOME Shell's own bus connection; voicer calls it only on the unique bus name that called
//! `Attach`, which `dbus::ensure_shell` verified is GNOME Shell. The shell then sets the
//! clipboard, presses Shift+Insert (and Enter) on its own virtual keyboard and puts the previous
//! clipboard back.
//!
//! Why not wl-copy and ydotool: GNOME has no clipboard protocol for background programs, so each
//! wl-copy / wl-paste opens a tiny window to get focus, and the target window flickers (up to a
//! dozen times per dictation, with focus-out/in events in terminals). ydotool needs a root-level
//! daemon and /dev/uinput access.
//!
//! Method calls are unicast to the shell, so no other program on the bus sees the text.
use crate::Hub;

const PATH: &str = "/org/gnome/Shell/Extensions/Voicer";
const IFACE: &str = "org.gnome.Shell.Extensions.Voicer";

pub enum Outcome {
    /// Pasted into the target window.
    Pasted,
    /// Only copied: the start window is gone, didn't take focus, or no extension is attached.
    Copied,
    /// The recording was cancelled while the extension was preparing insertion.
    Cancelled,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LiveOutcome {
    Pasted,
    // Shell explicitly deferred delivery (focus changed or a shortcut is held).
    FocusChanged,
    Unavailable,
}

fn live_outcome(reply: Option<&str>) -> LiveOutcome {
    match reply {
        Some("pasted") => LiveOutcome::Pasted,
        Some("deferred") => LiveOutcome::FocusChanged,
        _ => LiveOutcome::Unavailable,
    }
}

#[test]
fn live_replies_distinguish_deferral_from_missing_or_unknown_replies() {
    assert_eq!(live_outcome(Some("pasted")), LiveOutcome::Pasted);
    assert_eq!(live_outcome(Some("deferred")), LiveOutcome::FocusChanged);
    assert_eq!(live_outcome(None), LiveOutcome::Unavailable);
    assert_eq!(live_outcome(Some("unexpected")), LiveOutcome::Unavailable);
}

/// A live chunk must never activate a window or fall back to pasting elsewhere. On older
/// extensions (or a disconnected shell), retain it in the recording's memory instead.
pub fn paste_live(hub: &Hub, text: &str) -> LiveOutcome {
    use std::sync::atomic::{AtomicBool, Ordering};
    static REPORTED: AtomicBool = AtomicBool::new(false);
    match call::<_, String>(hub, "PasteLive", &(text,)) {
        Some(Ok(r)) => {
            REPORTED.store(false, Ordering::Relaxed);
            live_outcome(Some(&r))
        }
        Some(Err(e)) => {
            if !REPORTED.swap(true, Ordering::Relaxed) {
                eprintln!("live delivery unavailable; retaining text until stop: {e}");
            }
            LiveOutcome::Unavailable
        }
        None => LiveOutcome::Unavailable,
    }
}

/// Call the extension; `None` when none is attached (voicer runs outside GNOME, or the extension
/// is disabled), so the caller falls back to copying.
fn call<B, R>(hub: &Hub, method: &str, body: &B) -> Option<Result<R, String>>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
    R: for<'d> serde::Deserialize<'d> + zbus::zvariant::Type,
{
    let bus = hub.bus.get()?;
    let dest = hub.shell.lock().unwrap().clone()?;
    let reply = bus
        .call_method(Some(dest.as_str()), PATH, Some(IFACE), method, body)
        .and_then(|m| m.body().deserialize::<R>());
    Some(reply.map_err(|e| e.to_string()))
}

/// Paste `text` into the window the recording started in (`refocus`, "Return to the original
/// window") or the focused one, then press Enter if `enter`. Falls back to copying.
pub fn paste(hub: &Hub, text: &str, enter: bool, refocus: bool) -> Result<Outcome, String> {
    match call::<_, String>(hub, "Paste", &(text, enter, refocus)) {
        Some(Ok(r)) if r == "pasted" => Ok(Outcome::Pasted),
        Some(Ok(r)) if r == "cancelled" => Ok(Outcome::Cancelled),
        Some(Ok(_)) => Ok(Outcome::Copied), // the extension copied it
        Some(Err(e)) => {
            // Not through the shell again: if it's stuck, that would cost another timeout.
            eprintln!("paste through GNOME Shell failed ({e}); copying instead");
            crate::inject::copy(text).map(|()| Outcome::Copied)
        }
        None => crate::inject::copy(text).map(|()| Outcome::Copied),
    }
}

/// Press Enter in the target window ("tap again to send"). False if it couldn't.
pub fn enter(hub: &Hub, refocus: bool) -> bool {
    matches!(call::<_, bool>(hub, "Enter", &(refocus,)), Some(Ok(true)))
}

/// Put `text` on the clipboard without pasting (the time limit, or no window to paste into).
pub fn copy(hub: &Hub, text: &str) -> Result<(), String> {
    match call::<_, ()>(hub, "Copy", &(text,)) {
        Some(Ok(())) => Ok(()),
        _ => crate::inject::copy(text),
    }
}
