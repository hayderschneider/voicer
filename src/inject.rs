//! Fallback when the GNOME extension isn't attached (voicer outside GNOME, or the extension
//! disabled): copy to the clipboard and the primary selection, so Ctrl+V or Shift+Insert pastes
//! it. Pasting itself goes through GNOME Shell (see `shell.rs`).
use std::io::Write;
use std::process::{Command, Stdio};

/// Copy `text` to clipboard and primary selection without pasting.
pub fn copy(text: &str) -> Result<(), String> {
    if wayland() {
        pipe("wl-copy", &[], text)?;
        pipe("wl-copy", &["--primary"], text)
    } else {
        pipe("xclip", &["-selection", "clipboard"], text)?;
        pipe("xclip", &["-selection", "primary"], text)
    }
}

fn wayland() -> bool {
    std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s == "wayland")
}

pub fn notify(msg: &str) {
    let _ = Command::new("notify-send")
        .args(["-a", "voicer", "voicer", msg])
        .status();
}

fn pipe(cmd: &str, args: &[&str], text: &str) -> Result<(), String> {
    let mut child = Command::new(cmd)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{cmd}: {e}"))?;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .map_err(|e| format!("{cmd}: {e}"))?;
    child.wait().map_err(|e| format!("{cmd}: {e}"))?;
    Ok(())
}
