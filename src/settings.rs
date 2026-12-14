//! Settings. The source of truth is GNOME's settings (the extension's schema, edited in its
//! preferences window and menu); the extension pushes them with `Configure` whenever voicer
//! connects or a value changes. voicer keeps the last applied set in
//! `~/.local/state/voicer/settings.toml` (written only by voicer, not meant for editing), so it
//! starts with the right model before the extension attaches, and runs outside GNOME too.
//!
//! First start after the move: an old `~/.config/voicer/config.toml` and the menu-switch state
//! files are imported, the file is renamed to `config.toml.bak` and the state files are removed.
//! The extension then copies these values into GNOME's settings once (`Settings`).
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use zbus::zvariant::{OwnedValue, Value};

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Config {
    pub model: String,
    pub threads: usize,
    pub languages: Vec<String>,
    /// en/de fixes recognition; auto detects among `languages`, which stays unchanged.
    pub language_mode: String,
    /// Cleanup language is independent of recognition hints, which Parakeet cannot accept.
    pub cleanup_language: String,
    pub prompt: String,
    pub gpu: bool,
    /// Hard cap per recording (per chunk with paste while I speak), in seconds; at the cap the
    /// text is copied, never auto-pasted.
    /// -1 never, 0 immediately, otherwise idle minutes.
    pub unload_minutes: i32,
    pub max_secs: u64,
    /// Stop and paste after this many seconds of silence once speech was heard (paste while I
    /// speak off, `auto_stop` on).
    pub auto_stop_secs: f32,
    /// Paste while I speak: a pause this long pastes what was said so far; the mic keeps running.
    pub chunk_pause_secs: f32,
    /// Minimum time between live chunk updates; zero processes every completed pause.
    pub processing_interval_secs: f32,
    /// Paste while I speak: the session ends after this long without speech (of your loudness).
    pub session_end_secs: f32,
    // Menu switches.
    pub auto_stop: bool,
    pub paste_origin: bool,
    pub paste_while_speaking: bool,
    pub live_preview: bool,
    pub pause_media: bool,
    pub corrections: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            model: "large-v3-turbo-q5_0".into(),
            threads: 8,
            languages: vec!["de".into(), "en".into()],
            language_mode: "en".into(),
            cleanup_language: "auto".into(),
            prompt: String::new(),
            gpu: true, // no effect unless built with --features vulkan
            unload_minutes: -1,
            max_secs: 300,
            auto_stop_secs: 2.0,
            chunk_pause_secs: 0.6,
            processing_interval_secs: 1.5,
            session_end_secs: 8.0,
            auto_stop: true,
            paste_origin: true,
            paste_while_speaking: true,
            live_preview: false,
            pause_media: true,
            corrections: true,
        }
    }
}

impl Config {
    /// Bring every number into the range the settings schema allows (an old config file or a
    /// hand-edited cache may hold anything).
    pub fn clamp(&mut self) {
        if !["en", "de", "auto"].contains(&self.language_mode.as_str()) {
            self.language_mode = "en".into();
        }
        if !["en", "de", "auto"].contains(&self.cleanup_language.as_str()) {
            self.cleanup_language = "auto".into();
        }
        self.threads = self.threads.clamp(1, 64);
        if !matches!(self.unload_minutes, -1 | 0 | 5 | 15 | 60) {
            self.unload_minutes = -1;
        }
        self.max_secs = self.max_secs.clamp(10, 3600);
        self.auto_stop_secs = self.auto_stop_secs.clamp(0.5, 30.0);
        self.chunk_pause_secs = self.chunk_pause_secs.clamp(0.3, 5.0);
        self.processing_interval_secs = if self.processing_interval_secs.is_finite() {
            self.processing_interval_secs.clamp(0.0, 10.0)
        } else { 1.5 };
        self.session_end_secs = self.session_end_secs.clamp(1.0, 60.0);
    }

    /// A change that needs the model loaded again.
    pub fn needs_reload(&self, other: &Config) -> bool {
        self.model != other.model || self.gpu != other.gpu
            || (crate::models::is_parakeet(&self.model) && self.threads != other.threads)
    }

    /// A manual choice always wins over a language retained by streaming or retry.
    pub fn fixed_language<'a>(&'a self, previous: Option<&'a str>) -> Option<&'a str> {
        match self.language_mode.as_str() {
            "en" | "de" => Some(&self.language_mode),
            _ => previous,
        }
    }

    /// An explicit cleanup choice wins; Auto uses only actual recognition metadata.
    /// Never turn the retained Whisper language setting into a guess about Parakeet speech.
    pub fn cleanup_language<'a>(&'a self, reported: Option<&'a str>) -> Option<&'a str> {
        match self.cleanup_language.as_str() {
            "en" | "de" => Some(&self.cleanup_language),
            _ => reported,
        }
    }

    /// Set one value by its GNOME settings key (kebab-case), clamped to a sane range.
    pub fn set(&mut self, key: &str, v: &Value<'_>) -> Result<(), String> {
        let bad = |e: zbus::zvariant::Error| format!("{key}: {e}");
        let f = |v: &Value<'_>| v.downcast_ref::<f64>().map(|x| x as f32).map_err(bad);
        let i = |v: &Value<'_>| v.downcast_ref::<i32>().map_err(bad);
        let b = |v: &Value<'_>| v.downcast_ref::<bool>().map_err(bad);
        let s = |v: &Value<'_>| v.downcast_ref::<String>().map_err(bad);
        match key {
            "model" => self.model = s(v)?.trim().to_string(),
            "threads" => self.threads = i(v)?.clamp(1, 64) as usize,
            "language-mode" => {
                let mode = s(v)?;
                if !["en", "de", "auto"].contains(&mode.as_str()) {
                    return Err("Choose English, German or Auto.".into());
                }
                self.language_mode = mode;
            }
            "cleanup-language" => {
                let language = s(v)?;
                if !["en", "de", "auto"].contains(&language.as_str()) {
                    return Err("Choose Auto, English or German for cleanup.".into());
                }
                self.cleanup_language = language;
            }
            "languages" => {
                self.languages = v
                    .try_clone()
                    .map_err(bad)?
                    .downcast::<Vec<String>>()
                    .map_err(bad)?
                    .into_iter()
                    .map(|l| l.trim().to_lowercase())
                    .filter(|l| !l.is_empty())
                    .collect()
            }
            "prompt" => self.prompt = s(v)?,
            "gpu" => self.gpu = b(v)?,
            "unload-minutes" => match i(v)? {
                n @ (-1 | 0 | 5 | 15 | 60) => self.unload_minutes = n,
                _ => return Err("Invalid model idle timeout.".into()),
            },
            "max-secs" => self.max_secs = i(v)?.clamp(10, 3600) as u64,
            "auto-stop-secs" => self.auto_stop_secs = f(v)?.clamp(0.5, 30.0),
            "chunk-pause-secs" => self.chunk_pause_secs = f(v)?.clamp(0.3, 5.0),
            "processing-interval-secs" => {
                let x = f(v)?;
                if !x.is_finite() { return Err("Processing interval must be finite.".into()); }
                self.processing_interval_secs = x.clamp(0.0, 10.0);
            }
            "session-end-secs" => self.session_end_secs = f(v)?.clamp(1.0, 60.0),
            "auto-stop" => self.auto_stop = b(v)?,
            "paste-origin" => self.paste_origin = b(v)?,
            "live-preview" => self.live_preview = b(v)?,
            "paste-while-speaking" => self.paste_while_speaking = b(v)?,
            "pause-media" => self.pause_media = b(v)?,
            "corrections" => self.corrections = b(v)?,
            _ => return Err(format!("unknown setting {key}")),
        }
        Ok(())
    }

    /// All values by GNOME settings key, as GNOME settings types (i, d, s, as, b).
    pub fn to_map(&self) -> HashMap<String, OwnedValue> {
        // f32 -> f64 without the binary noise (0.6 stays 0.6, not 0.6000000238).
        let d = |x: f32| ((x as f64) * 1000.0).round() / 1000.0;
        let mut m: HashMap<String, Value<'static>> = HashMap::new();
        m.insert("model".into(), self.model.clone().into());
        m.insert("threads".into(), (self.threads as i32).into());
        m.insert("languages".into(), self.languages.clone().into());
        m.insert("language-mode".into(), self.language_mode.clone().into());
        m.insert("cleanup-language".into(), self.cleanup_language.clone().into());
        m.insert("prompt".into(), self.prompt.clone().into());
        m.insert("gpu".into(), self.gpu.into());
        m.insert("unload-minutes".into(), self.unload_minutes.into());
        m.insert("max-secs".into(), (self.max_secs as i32).into());
        m.insert("auto-stop-secs".into(), d(self.auto_stop_secs).into());
        m.insert("chunk-pause-secs".into(), d(self.chunk_pause_secs).into());
        m.insert("processing-interval-secs".into(), d(self.processing_interval_secs).into());
        m.insert("session-end-secs".into(), d(self.session_end_secs).into());
        m.insert("auto-stop".into(), self.auto_stop.into());
        m.insert("paste-origin".into(), self.paste_origin.into());
        m.insert("live-preview".into(), self.live_preview.into());
        m.insert("paste-while-speaking".into(), self.paste_while_speaking.into());
        m.insert("pause-media".into(), self.pause_media.into());
        m.insert("corrections".into(), self.corrections.into());
        m.into_iter()
            .map(|(k, v)| (k, OwnedValue::try_from(v).expect("plain values have no fds")))
            .collect()
    }
}

fn state_dir() -> Option<PathBuf> {
    dirs::state_dir().map(|d| d.join("voicer"))
}

fn cache_path() -> Option<PathBuf> {
    state_dir().map(|d| d.join("settings.toml"))
}

// TOML diagnostics can quote the source line, including private vocabulary.
fn parse_settings<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, &'static str> {
    toml::from_str(text).map_err(|_| "invalid settings file")
}

/// Settings at startup: the last applied set, else an imported old config, else defaults.
pub fn load() -> Config {
    if let Some(cfg) = cache_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| parse_settings::<Config>(&s).inspect_err(|e| eprintln!("settings: {e}")).ok())
    {
        let mut cfg = cfg;
        cfg.clamp();
        return cfg;
    }
    let cfg = import_old();
    save(&cfg);
    cfg
}

/// Remember the applied settings for the next start.
pub fn save(cfg: &Config) {
    let Some(p) = cache_path() else { return };
    let text = format!(
        "# Written by voicer: the last settings from the GNOME extension. Change them in the\n\
         # extension's preferences (top-bar menu: Preferences...), not here.\n{}",
        toml::to_string(cfg).unwrap_or_default()
    );
    if let Err(e) = crate::private_files::write(&p, &text) {
        eprintln!("settings: {e}");
    }
}

/// The pre-extension config file, as far as it parses (unknown keys are skipped).
#[derive(Deserialize, Default)]
#[serde(default)]
struct OldConfig {
    model: Option<String>,
    threads: Option<usize>,
    languages: Option<Vec<String>>,
    prompt: Option<String>,
    gpu: Option<bool>,
    max_secs: Option<u64>,
    auto_stop_secs: Option<f32>,
    chunk_pause_secs: Option<f32>,
    session_end_secs: Option<f32>,
}

/// Merge an old `config.toml` text into the defaults (`auto_stop_secs = 0` meant "never" and
/// becomes the switch off).
fn merge_old(text: &str, cfg: &mut Config) -> Result<(), &'static str> {
    let old: OldConfig = parse_settings(text)?;
    if let Some(v) = old.model { cfg.model = v; }
    if let Some(v) = old.threads { cfg.threads = v.max(1); }
    if let Some(v) = old.languages { cfg.languages = v; }
    if let Some(v) = old.prompt { cfg.prompt = v; }
    if let Some(v) = old.gpu { cfg.gpu = v; }
    if let Some(v) = old.max_secs { cfg.max_secs = v.max(10); }
    if let Some(v) = old.auto_stop_secs {
        if v > 0.0 { cfg.auto_stop_secs = v; } else { cfg.auto_stop = false; }
    }
    if let Some(v) = old.chunk_pause_secs { cfg.chunk_pause_secs = v; }
    if let Some(v) = old.session_end_secs { cfg.session_end_secs = v; }
    cfg.clamp();
    Ok(())
}

fn import_old() -> Config {
    let mut cfg = Config::default();
    if let Some(p) = dirs::config_dir().map(|d| d.join("voicer/config.toml"))
        && let Ok(text) = std::fs::read_to_string(&p)
    {
        match merge_old(&text, &mut cfg) {
            Ok(()) => {
                let _ = std::fs::rename(&p, p.with_extension("toml.bak"));
                eprintln!("settings: imported legacy configuration");
            }
            Err(e) => eprintln!("settings: cannot import legacy configuration: {e}"),
        }
    }
    // Menu switches from the old state files ("on" / "off").
    let flags: [(&str, &mut bool); 5] = [
        ("auto-stop", &mut cfg.auto_stop),
        ("paste-origin", &mut cfg.paste_origin),
        ("paste-while-speaking", &mut cfg.paste_while_speaking),
        ("pause-media", &mut cfg.pause_media),
        ("corrections", &mut cfg.corrections),
    ];
    for (name, flag) in flags {
        if let Some(p) = state_dir().map(|d| d.join(name))
            && let Ok(s) = std::fs::read_to_string(&p)
        {
            *flag = s.trim() != "off";
            let _ = std::fs::remove_file(&p);
        }
    }
    cfg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_errors_never_quote_user_input() {
        let invalid = "prompt = 'private vocabulary";
        assert_eq!(parse_settings::<Config>(invalid).err(), Some("invalid settings file"));
        assert_eq!(merge_old(invalid, &mut Config::default()), Err("invalid settings file"));
    }

    #[test]
    fn imported_values_are_clamped_to_the_schema_ranges() {
        let mut c = Config::default();
        merge_old("threads = 128\nmax_secs = 7200\nchunk_pause_secs = 0.2", &mut c).unwrap();
        assert_eq!((c.threads, c.max_secs), (64, 3600));
        assert!((c.chunk_pause_secs - 0.3).abs() < 1e-6);
    }

    #[test]
    fn old_config_is_merged_into_defaults() {
        let mut c = Config::default();
        merge_old("model = \"small\"\nthreads = 4\nauto_stop_secs = 0\nchunk_pause_secs = 0.6\nunknown = 1", &mut c)
            .unwrap();
        assert_eq!((c.model.as_str(), c.threads), ("small", 4));
        assert!(!c.auto_stop);
        assert_eq!(c.languages, ["de", "en"]);
    }

    #[test]
    fn set_by_gnome_key_and_back() {
        let mut c = Config::default();
        c.set("model", &Value::from("small")).unwrap();
        c.set("threads", &Value::from(200i32)).unwrap();
        c.set("languages", &Value::from(vec![" DE ".to_string(), "".into()])).unwrap();
        c.set("chunk-pause-secs", &Value::from(0.8f64)).unwrap();
        c.set("paste-while-speaking", &Value::from(false)).unwrap();
        assert_eq!(c.threads, 64, "clamped");
        assert_eq!(c.languages, ["de"]);
        assert!((c.chunk_pause_secs - 0.8).abs() < 1e-6);
        assert!(c.set("nope", &Value::from(true)).is_err());
        assert!(c.set("gpu", &Value::from("yes")).is_err(), "wrong type");
        assert_eq!(c.unload_minutes, -1);
        assert!(c.set("unload-minutes", &Value::from(2i32)).is_err());
        c.set("unload-minutes", &Value::from(5i32)).unwrap();
        assert_eq!(c.unload_minutes, 5);
        assert!(!c.live_preview);
        c.set("live-preview", &Value::from(true)).unwrap();
        let m = c.to_map();
        assert_eq!(m.len(), 19);
        let mut d = Config::default();
        for (k, v) in &m {
            d.set(k, v).unwrap();
        }
        assert_eq!(c, d);
    }

    #[test]
    fn cache_round_trip() {
        let c = Config { model: "base".into(), auto_stop: false, ..Config::default() };
        let back: Config = toml::from_str(&toml::to_string(&c).unwrap()).unwrap();
        assert_eq!(c, back);
        assert!(c.needs_reload(&Config::default()));
    }

    #[test]
    fn cleanup_choice_is_independent_of_recognition_and_survives_model_switches() {
        let mut c: Config = toml::from_str("language_mode = 'en'").unwrap();
        assert_eq!(c.cleanup_language, "auto", "existing settings retain conservative cleanup");
        assert_eq!(c.cleanup_language(None), None, "a retained Whisper setting is not metadata");
        assert_eq!(c.cleanup_language(Some("de")), Some("de"));
        for choice in ["en", "de", "auto"] {
            c.set("cleanup-language", &Value::from(choice)).unwrap();
            assert!(!c.needs_reload(&Config::default()));
            let back: Config = toml::from_str(&toml::to_string(&c).unwrap()).unwrap();
            assert_eq!(back.cleanup_language, choice);
        }
        c.set("cleanup-language", &Value::from("en")).unwrap();
        c.set("model", &Value::from(crate::models::PARAKEET)).unwrap();
        for reported in [None, Some("en"), Some("de")] {
            assert_eq!(crate::corrections::clean("Um, I I think we should, we should start.",
                c.cleanup_language(reported)), "I think we should start.");
        }
        assert_eq!(c.language_mode, "en");
        assert_eq!(c.languages, ["de", "en"]);
        assert!(c.set("cleanup-language", &Value::from("fr")).is_err());
        assert_eq!(c.cleanup_language, "en");
        c.cleanup_language = "invalid".into();
        c.clamp();
        assert_eq!(c.cleanup_language, "auto");
    }

    #[test]
    fn live_interval_round_trips_and_zero_allows_every_pause() {
        let mut c: Config = toml::from_str("model = 'base'").unwrap();
        assert_eq!(c.processing_interval_secs, 1.5);
        for interval in [0.0, 0.5, 1.5, 10.0] {
            c.set("processing-interval-secs", &Value::from(interval)).unwrap();
            assert_eq!(c.processing_interval_secs, interval as f32);
            let back: Config = toml::from_str(&toml::to_string(&c).unwrap()).unwrap();
            assert_eq!(back.processing_interval_secs, interval as f32);
        }
        assert!(c.set("processing-interval-secs", &Value::from(f64::NAN)).is_err());
        c.processing_interval_secs = f32::INFINITY;
        c.clamp();
        assert_eq!(c.processing_interval_secs, 1.5);
        c.set("processing-interval-secs", &Value::from(100.0)).unwrap();
        assert_eq!(c.processing_interval_secs, 10.0);
    }

    #[test]
    fn switching_backends_preserves_whisper_choices_and_reloads_parakeet_threads() {
        let whisper = Config { language_mode: "de".into(), prompt: "Sophie".into(), ..Config::default() };
        let mut parakeet = whisper.clone();
        parakeet.set("model", &Value::from(crate::models::PARAKEET)).unwrap();
        assert!(parakeet.needs_reload(&whisper));
        assert_eq!(parakeet.language_mode, "de");
        assert_eq!(parakeet.prompt, "Sophie");
        let mut threads = parakeet.clone(); threads.threads += 1;
        assert!(threads.needs_reload(&parakeet));
        let restored: Config = toml::from_str(&toml::to_string(&parakeet).unwrap()).unwrap();
        assert_eq!(restored, parakeet);
    }

    #[test]
    fn manual_language_overrides_session_without_changing_auto_languages() {
        let mut c = Config::default();
        assert_eq!(c.fixed_language(Some("de")), Some("en"));
        for mode in ["de", "auto", "en"] {
            c.set("language-mode", &Value::from(mode)).unwrap();
            assert_eq!(c.languages, ["de", "en"]);
            assert_eq!(c.fixed_language(None), if mode == "auto" { None } else { Some(mode) });
            assert!(!c.needs_reload(&Config::default()));
        }
        assert!(c.set("language-mode", &Value::from("fr")).is_err());
        assert_eq!(c.language_mode, "en");
        c.language_mode = "invalid".into();
        c.clamp();
        assert_eq!(c.language_mode, "en");
        let legacy: Config = toml::from_str("languages = ['de', 'en']").unwrap();
        assert_eq!(legacy.language_mode, "en");
        c.language_mode = "auto".into();
        assert_eq!(c.fixed_language(Some("de")), Some("de"));
    }
}
