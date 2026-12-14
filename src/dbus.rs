//! D-Bus service `dev.voicer.Daemon` on the session bus, used by the GNOME Shell extension.
//! Methods: Toggle, ToggleSend, Cancel, Repaste, Status() -> (state, message), Level() -> d,
//! Info() -> s, Features() -> a{sv}, Languages() -> a(ss), Settings() -> a{sv}, Configure(a{sv}), Attach,
//! Models() -> (dir, source, aa{sv}), DownloadModel(name), CancelDownload(name), RemoveModel(name),
//! DictionaryPath() -> s, LastText() -> s, RecentDictations() -> a(us),
//! Correct(text) -> a(ss), CorrectDictation(id, original, text) -> a(ss),
//! Remember(a(ss)) -> u, RememberChoices(as, a(ss)) -> u, RetryAvailable() -> b, Retry, DiscardRetry,
//! Stats() -> a(suu), ClearStats.
//! Signals: Changed(state, message); ModelsChanged; DownloadProgress(name, done, total);
//! DownloadFinished(name, error) (error empty on success).
//! `Attach` tells voicer where GNOME Shell is; pastes are then method calls to the extension's
//! own interface there (see `shell.rs`).
//!
//! Security: everything that records, pastes or changes behaviour (Toggle, ToggleSend, Cancel,
//! Repaste, Level, Settings, Configure, Attach, DictionaryPath, and the dictation text itself:
//! LastText, RecentDictations, Correct, CorrectDictation, Remember, RememberChoices,
//! RetryAvailable, Retry, DiscardRetry) is only accepted from GNOME Shell itself, identified by the
//! caller's PID as reported by the bus daemon (not by the caller) and its executable.
//! Status, Info, Features, Languages, the model calls and the statistics stay open (see
//! `download_model`, `stats`).
use crate::{Cmd, Hub, worker};
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use zbus::message::Header;
use zbus::zvariant::OwnedValue;

pub const NAME: &str = "dev.voicer.Daemon";
pub const PATH: &str = "/dev/voicer/Daemon";
const SHELL_EXE: &str = "/usr/bin/gnome-shell";

const OLD_SHELL_EXE: &str = "/usr/bin/gnome-shell (deleted)";

struct UpgradeEvidence {
    uid: u32,
    mode: u32,
    links: u64,
    owner_pid: u32,
}

fn trusted_shell(exe: &Path, pid: u32, upgrade: Option<UpgradeEvidence>) -> bool {
    if exe.as_os_str() == SHELL_EXE {
        return true;
    }
    // A filename ending in " (deleted)" alone doesn't prove the file was unlinked.
    exe.as_os_str() == OLD_SHELL_EXE
        && upgrade.is_some_and(|m| {
            m.uid == 0 && m.mode & 0o022 == 0 && m.links == 0 && m.owner_pid == pid
        })
}

async fn ensure_shell(conn: &zbus::Connection, hdr: &Header<'_>) -> zbus::fdo::Result<()> {
    let denied = |reason: &str| {
        eprintln!("rejected D-Bus call from {:?}: {reason}", hdr.sender());
        zbus::fdo::Error::AccessDenied("only GNOME Shell may control voicer".into())
    };
    let sender = hdr
        .sender()
        .ok_or_else(|| denied("missing sender"))?
        .to_owned();
    let bus = zbus::fdo::DBusProxy::new(conn)
        .await
        .map_err(|_| denied("bus unavailable"))?;
    let pid = bus
        .get_connection_unix_process_id(sender.into())
        .await
        .map_err(|_| denied("cannot identify caller"))?;
    let proc_exe = format!("/proc/{pid}/exe");
    let exe = std::fs::read_link(&proc_exe).map_err(|_| denied("cannot read executable"))?;
    let upgrade = if exe.as_os_str() == OLD_SHELL_EXE {
        let meta = std::fs::metadata(proc_exe).map_err(|_| denied("cannot inspect old shell"))?;
        let name = zbus::names::BusName::try_from("org.gnome.Shell")
            .map_err(|_| denied("invalid bus name"))?;
        let owner_pid = bus
            .get_connection_unix_process_id(name)
            .await
            .map_err(|_| denied("cannot verify GNOME Shell owner"))?;
        Some(UpgradeEvidence {
            uid: meta.uid(),
            mode: meta.mode(),
            links: meta.nlink(),
            owner_pid,
        })
    } else {
        None
    };
    trusted_shell(&exe, pid, upgrade)
        .then_some(())
        .ok_or_else(|| denied(&format!("pid {pid} ({exe:?})")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unlinked() -> UpgradeEvidence {
        UpgradeEvidence {
            uid: 0,
            mode: 0o755,
            links: 0,
            owner_pid: 42,
        }
    }

    #[test]
    fn only_exact_shell_paths_are_accepted() {
        assert!(trusted_shell(Path::new("/usr/bin/gnome-shell"), 42, None));
        for other in [
            "/tmp/gnome-shell",
            "/tmp/gnome-shell (deleted)",
            "/usr/bin/gnome-shell (deleted) (deleted)",
        ] {
            assert!(!trusted_shell(Path::new(other), 42, Some(unlinked())));
        }
    }

    #[test]
    fn upgraded_shell_requires_unlinked_system_binary_and_bus_owner() {
        let old = Path::new("/usr/bin/gnome-shell (deleted)");
        assert!(trusted_shell(old, 42, Some(unlinked())));
        assert!(!trusted_shell(old, 42, None));
        assert!(!trusted_shell(old, 43, Some(unlinked())));
        for invalid in [
            UpgradeEvidence {
                links: 1,
                ..unlinked()
            },
            UpgradeEvidence {
                uid: 1000,
                ..unlinked()
            },
            UpgradeEvidence {
                mode: 0o775,
                ..unlinked()
            },
            UpgradeEvidence {
                mode: 0o757,
                ..unlinked()
            },
        ] {
            assert!(!trusted_shell(old, 42, Some(invalid)));
        }
    }
}

struct Daemon {
    tx: Sender<Cmd>,
    hub: Arc<Hub>,
}

#[zbus::interface(name = "dev.voicer.Daemon")]
impl Daemon {
    async fn toggle(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] hdr: Header<'_>,
    ) -> zbus::fdo::Result<()> {
        ensure_shell(conn, &hdr).await?;
        let _ = self.tx.send(Cmd::Toggle { at: std::time::Instant::now(), send: false });
        Ok(())
    }

    /// Stop and press Enter after pasting (the extension's Shift+hotkey), or start recording.
    async fn toggle_send(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] hdr: Header<'_>,
    ) -> zbus::fdo::Result<()> {
        ensure_shell(conn, &hdr).await?;
        let _ = self.tx.send(Cmd::Toggle { at: std::time::Instant::now(), send: true });
        Ok(())
    }

    async fn hold(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] hdr: Header<'_>,
        pressed: bool,
    ) -> zbus::fdo::Result<()> {
        ensure_shell(conn, &hdr).await?;
        self.tx.send(Cmd::Hold(pressed))
            .map_err(|_| zbus::fdo::Error::Failed("The transcription worker has stopped.".into()))
    }

    async fn cancel(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] hdr: Header<'_>,
    ) -> zbus::fdo::Result<()> {
        ensure_shell(conn, &hdr).await?;
        if matches!(self.hub.get(), crate::State::Recording(..) | crate::State::Transcribing(_)) {
            self.hub.cancel_transcription.store(true, Ordering::Relaxed);
        }
        let _ = self.tx.send(Cmd::Cancel);
        Ok(())
    }

    async fn repaste(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] hdr: Header<'_>,
    ) -> zbus::fdo::Result<()> {
        ensure_shell(conn, &hdr).await?;
        let _ = self.tx.send(Cmd::Repaste);
        Ok(())
    }

    async fn retry_available(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] hdr: Header<'_>,
    ) -> zbus::fdo::Result<bool> {
        ensure_shell(conn, &hdr).await?;
        Ok(self.hub.retry_available.load(Ordering::Relaxed))
    }

    async fn retry(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] hdr: Header<'_>,
    ) -> zbus::fdo::Result<()> {
        ensure_shell(conn, &hdr).await?;
        if matches!(self.hub.get(), crate::State::Loading | crate::State::Recording(..) | crate::State::Transcribing(_)) {
            return Err(zbus::fdo::Error::Failed("Wait until the current recording or transcription finishes.".into()));
        }
        if !self.hub.retry_available.load(Ordering::Relaxed) {
            return Err(zbus::fdo::Error::Failed("No failed recording is available to retry.".into()));
        }
        self.tx.send(Cmd::Retry).map_err(|_| zbus::fdo::Error::Failed("The transcription worker has stopped.".into()))
    }

    async fn discard_retry(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] hdr: Header<'_>,
    ) -> zbus::fdo::Result<()> {
        ensure_shell(conn, &hdr).await?;
        if matches!(self.hub.get(), crate::State::Transcribing(_)) {
            return Err(zbus::fdo::Error::Failed("Cancel the transcription first.".into()));
        }
        self.tx.send(Cmd::DiscardRetry).map_err(|_| zbus::fdo::Error::Failed("The transcription worker has stopped.".into()))
    }

    fn status(&self) -> (String, String) {
        let (state, msg) = self.hub.get().wire();
        (state.to_string(), msg)
    }

    /// Current mic level 0..1 (meaningful while recording).
    async fn level(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] hdr: Header<'_>,
    ) -> zbus::fdo::Result<f64> {
        ensure_shell(conn, &hdr).await?;
        Ok(f32::from_bits(worker::LEVEL.load(Ordering::Relaxed)) as f64)
    }

    /// The loaded model, "model · GPU" or "model · CPU", for the menu.
    fn info(&self) -> String {
        let loaded = self.hub.loaded.lock().unwrap().clone();
        if loaded.is_empty() { worker::describe(&self.hub.config()) } else { loaded }
    }

    /// What this build and the loaded models can do: `vad` (paste while I speak, auto-stop),
    /// `vulkan` (GPU build).
    fn features(&self) -> HashMap<String, OwnedValue> {
        HashMap::from([
            ("vad".to_string(), OwnedValue::from(worker::VAD_READY.load(Ordering::Relaxed))),
            ("vulkan".to_string(), OwnedValue::from(cfg!(feature = "vulkan"))),
            ("fixed_language".to_string(), OwnedValue::from(!worker::PARAKEET_READY.load(Ordering::Relaxed))),
            ("recognition_prompt".to_string(), OwnedValue::from(!worker::PARAKEET_READY.load(Ordering::Relaxed))),
        ])
    }

    /// The model store: its folder, the download source, and per offered model `name`,
    /// `label`, `bytes`, `state` ("downloaded", "missing", "downloading"), `done` (bytes so far
    /// while downloading), `in_use` and `active` (the model loaded right now).
    fn models(&self) -> (String, String, Vec<HashMap<String, OwnedValue>>) {
        let in_use = self.hub.config().model;
        let active = self.hub.active_model.lock().unwrap().clone();
        let list = crate::models::MODELS
            .iter()
            .map(|m| {
                let done = crate::models::progress(m.name);
                let state = match done {
                    Some(_) => "downloading",
                    None if crate::models::is_downloaded(m) => "downloaded",
                    None => "missing",
                };
                HashMap::from([
                    ("name".to_string(), OwnedValue::from(zbus::zvariant::Str::from(m.name))),
                    ("label".to_string(), OwnedValue::from(zbus::zvariant::Str::from(m.label))),
                    ("bytes".to_string(), OwnedValue::from(m.bytes)),
                    ("state".to_string(), OwnedValue::from(zbus::zvariant::Str::from(state))),
                    ("done".to_string(), OwnedValue::from(done.unwrap_or(0))),
                    ("in_use".to_string(), OwnedValue::from(m.name == in_use || m.name == active)),
                    // The model actually loaded. After a failed switch it differs from the
                    // selected one, and Preferences show the controls for this one.
                    ("active".to_string(), OwnedValue::from(m.name == active)),
                    ("engine".to_string(), OwnedValue::from(zbus::zvariant::Str::from(
                        if crate::models::is_parakeet(m.name) { "parakeet" } else { "whisper" }))),
                ])
            })
            .collect();
        let dir = crate::models::dir().map(|d| d.display().to_string()).unwrap_or_default();
        (dir, crate::models::SOURCE.to_string(), list)
    }

    /// Download an offered model in the background (signals `DownloadProgress`, then
    /// `DownloadFinished` and `ModelsChanged`). Open to all callers like the other model calls:
    /// they act only on the fixed list of pinned models in voicer's own folder, never on a path,
    /// and never remove the model in use.
    fn download_model(&self, name: &str) -> zbus::fdo::Result<()> {
        crate::models::start_download(name, self.hub.clone(), self.tx.clone())
            .map_err(zbus::fdo::Error::Failed)
    }

    fn cancel_download(&self, name: &str) -> zbus::fdo::Result<()> {
        crate::models::cancel_download(name).map_err(zbus::fdo::Error::Failed)
    }

    /// Delete a downloaded model (not the one in use).
    fn remove_model(&self, name: &str) -> zbus::fdo::Result<()> {
        if name == *self.hub.active_model.lock().unwrap() {
            return Err(zbus::fdo::Error::Failed("This model is still loaded; switch to another model first.".into()));
        }
        crate::models::remove(name, &self.hub.config().model).map_err(zbus::fdo::Error::Failed)?;
        models_changed(&self.hub);
        Ok(())
    }

    /// The languages Whisper knows, as (code, English name), e.g. ("de", "german"). The same
    /// for every model offered (all multilingual). Open to all callers.
    fn languages(&self) -> Vec<(String, String)> {
        (0..=whisper_rs::get_lang_max_id())
            .filter_map(|id| Some((whisper_rs::get_lang_str(id)?.into(), whisper_rs::get_lang_str_full(id)?.into())))
            .collect()
    }

    /// The settings voicer runs with, by GNOME settings key. The extension copies them into
    /// GNOME's settings once (import from the old config file).
    async fn settings(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] hdr: Header<'_>,
    ) -> zbus::fdo::Result<HashMap<String, OwnedValue>> {
        ensure_shell(conn, &hdr).await?;
        Ok(self.hub.config().to_map())
    }

    /// Apply settings by GNOME settings key (all of them on connect, single ones on change).
    /// Unknown keys or wrong types are reported; the valid ones are applied anyway.
    async fn configure(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] hdr: Header<'_>,
        values: HashMap<String, OwnedValue>,
    ) -> zbus::fdo::Result<()> {
        ensure_shell(conn, &hdr).await?;
        // zbus can dispatch Configure calls concurrently. Keep the same lock through
        // applying flags and replacing the cache, so an older snapshot can't win.
        let mut cfg = self.hub.config.lock().unwrap();
        let old = cfg.clone();
        let errors: Vec<String> =
            values.iter().filter_map(|(k, v)| cfg.set(k, v).err()).collect();
        if *cfg != old {
            worker::apply_flags(&cfg);
            crate::settings::save(&cfg);
            if cfg.unload_minutes != old.unload_minutes {
                let _ = self.tx.send(Cmd::IdlePolicyChanged);
            }
            if cfg.needs_reload(&old) {
                let _ = self.tx.send(Cmd::Reload);
            }
            if cfg.model != old.model {
                models_changed(&self.hub); // "in use" moved
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(zbus::fdo::Error::InvalidArgs(errors.join("; ")))
        }
    }

    /// Path of the dictionary file, created from a commented template if missing.
    async fn dictionary_path(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] hdr: Header<'_>,
    ) -> zbus::fdo::Result<String> {
        ensure_shell(conn, &hdr).await?;
        crate::dict::ensure_file()
            .map(|p| p.to_string_lossy().into_owned())
            .map_err(zbus::fdo::Error::Failed)
    }

    /// The last dictation's text ("" if none yet), for "Fix last dictation".
    async fn last_text(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] hdr: Header<'_>,
    ) -> zbus::fdo::Result<String> {
        ensure_shell(conn, &hdr).await?;
        Ok(self.hub.recent.lock().unwrap().last().unwrap_or_default().to_string())
    }

    /// Text is returned only to GNOME Shell, never broadcast on the session bus.
    async fn recent_dictations(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] hdr: Header<'_>,
    ) -> zbus::fdo::Result<Vec<(u32, String)>> {
        ensure_shell(conn, &hdr).await?;
        Ok(self.hub.recent.lock().unwrap().list())
    }

    /// The same sessions as spoken, before filler removal and spoken corrections. A separate
    /// method keeps `RecentDictations` unchanged for extensions that do not know about it.
    async fn spoken_dictations(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] hdr: Header<'_>,
    ) -> zbus::fdo::Result<Vec<(u32, String)>> {
        ensure_shell(conn, &hdr).await?;
        Ok(self.hub.recent.lock().unwrap().spoken())
    }

    /// Correct the exact snapshot opened by the dialog. A newer session requires reopening it.
    async fn correct_dictation(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] hdr: Header<'_>,
        id: u32,
        original: &str,
        text: &str,
    ) -> zbus::fdo::Result<Vec<(String, String)>> {
        ensure_shell(conn, &hdr).await?;
        let fixed = crate::transcript::sanitize(text);
        let mut recent = self.hub.recent.lock().unwrap();
        if recent.list().first().map(|e| e.0) != Some(id) {
            return Err(zbus::fdo::Error::Failed("A newer dictation is available. Open Fix last dictation again.".into()));
        }
        let spoken = recent.spoken().into_iter().find(|e| e.0 == id).map(|e| e.1);
        recent.correct(id, original, &fixed)
            .map_err(zbus::fdo::Error::Failed)?;
        let spoken = spoken.as_deref().unwrap_or(original);
        Ok(crate::dict::proposals_from_either(original, spoken, &fixed, &crate::dict::Dictionary::new()))
    }

    /// A corrected version of the last dictation: it becomes the re-paste text, and the answer
    /// lists the `(wrong, right)` dictionary entries it suggests. Nothing is saved yet.
    async fn correct(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] hdr: Header<'_>,
        text: &str,
    ) -> zbus::fdo::Result<Vec<(String, String)>> {
        ensure_shell(conn, &hdr).await?;
        let fixed = crate::transcript::sanitize(text);
        let mut recent = self.hub.recent.lock().unwrap();
        let Some((id, original)) = recent.list().into_iter().next() else {
            return Ok(Vec::new());
        };
        let found = crate::dict::proposals(&original, &fixed, &crate::dict::Dictionary::new());
        if !fixed.is_empty() {
            recent.correct(id, &original, &fixed).map_err(zbus::fdo::Error::Failed)?;
        }
        Ok(found)
    }

    /// Save confirmed `(wrong, right)` entries to the dictionary; returns how many were added.
    async fn remember(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] hdr: Header<'_>,
        entries: Vec<(String, String)>,
    ) -> zbus::fdo::Result<u32> {
        ensure_shell(conn, &hdr).await?;
        crate::dict::remember(&entries)
            .map(|n| n as u32)
            .map_err(zbus::fdo::Error::Failed)
    }

    async fn remember_choices(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] hdr: Header<'_>,
        words: Vec<String>,
        replacements: Vec<(String, String)>,
    ) -> zbus::fdo::Result<u32> {
        ensure_shell(conn, &hdr).await?;
        crate::dict::remember_choices(&words, &replacements)
            .map(|n| n as u32)
            .map_err(zbus::fdo::Error::Failed)
    }

    /// Words dictated per day as (`YYYY-MM-DD`, words, seconds spent dictating), oldest first;
    /// days without dictation are left out. Open to all callers (the preferences window runs
    /// outside GNOME Shell): counts only, no text.
    fn stats(&self) -> Vec<(String, u32, u32)> {
        crate::stats::days()
    }

    /// Forget the statistics. Open like `stats`: any process of the user could delete the
    /// file anyway.
    fn clear_stats(&self) -> zbus::fdo::Result<()> {
        crate::stats::clear().map_err(zbus::fdo::Error::Failed)
    }

    /// The extension announces itself: from now on pastes go to it, at the caller's unique
    /// bus name (checked to be GNOME Shell). Called again after a shell restart.
    async fn attach(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] hdr: Header<'_>,
    ) -> zbus::fdo::Result<()> {
        ensure_shell(conn, &hdr).await?;
        let sender = hdr.sender().map(|s| s.to_owned().into());
        *self.hub.shell.lock().unwrap() = sender;
        Ok(())
    }
}

pub fn serve(tx: Sender<Cmd>, hub: Arc<Hub>) -> zbus::Result<zbus::blocking::Connection> {
    zbus::blocking::connection::Builder::session()?
        // A paste answers within a second; never hang the worker on a stuck shell.
        .method_timeout(std::time::Duration::from_secs(3))
        .name(NAME)?
        .serve_at(PATH, Daemon { tx, hub })?
        .build()
}

/// Never put provisional text on the public Changed signal. Only the
/// authenticated Attach connection may receive these ephemeral drafts.
pub fn preview(hub: &Hub, draft: &str) {
    let Some(bus) = hub.bus.get() else { return };
    let Some(dest) = hub.shell.lock().unwrap().clone() else { return };
    let _ = bus.emit_signal(Some(dest.as_str()), PATH, NAME, "Preview", &(draft,));
}

pub fn changed(bus: &zbus::blocking::Connection, (state, msg): (&str, String)) {
    let _ = bus.emit_signal(
        None::<zbus::names::BusName>,
        PATH,
        NAME,
        "Changed",
        &(state, msg),
    );
}

fn emit<B: serde::Serialize + zbus::zvariant::DynamicType>(hub: &Hub, name: &str, body: &B) {
    if let Some(bus) = hub.bus.get() {
        let _ = bus.emit_signal(None::<zbus::names::BusName>, PATH, NAME, name, body);
    }
}

/// Also called from inside D-Bus method handlers, which run on zbus's executor: a blocking emit
/// there could stall every other call, so this one goes out from its own thread.
pub fn models_changed(hub: &Hub) {
    if let Some(bus) = hub.bus.get().cloned() {
        std::thread::spawn(move || {
            let _ = bus.emit_signal(None::<zbus::names::BusName>, PATH, NAME, "ModelsChanged", &());
        });
    }
}

pub fn download_progress(hub: &Hub, name: &str, done: u64, total: u64) {
    emit(hub, "DownloadProgress", &(name, done, total));
}

pub fn download_finished(hub: &Hub, name: &str, error: &str) {
    emit(hub, "DownloadFinished", &(name, error));
}
