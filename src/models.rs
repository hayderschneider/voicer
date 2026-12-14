//! Model files: which ones voicer offers, where they live, downloading and removing them.
//! voicer owns this; the extension's preferences window only shows it and asks over D-Bus.
//!
//! - Source: Hugging Face, `ggerganov/whisper.cpp` (Whisper) and `ggml-org/whisper-vad` (Silero).
//! - Folder: `~/.local/share/voicer/models`.
//! - Every file is pinned by size and SHA-256. A download lands as `<file>.part` and only gets
//!   its real name once both match; a file that doesn't match is never loaded.
//! - Whisper models are downloaded only on request (`start_download`), in the background, so
//!   dictation keeps working meanwhile. Only the tiny Silero VAD (0.9 MB) is fetched by itself
//!   when missing, since it's part of the engine rather than a choice.
use crate::{Cmd, Hub};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

const HF: &str = "https://huggingface.co";
pub const SOURCE: &str = "Hugging Face (Whisper and Parakeet)";
pub const PARAKEET: &str = "parakeet-v3-q8";
pub const VAD_FILE: &str = "ggml-silero-v5.1.2.bin";
const VAD_SHA: &str = "29940d98d42b91fbd05ce489f3ecf7c72f0a42f027e4875919a28fb4c04ea2cf";

pub struct Model {
    pub name: &'static str,
    pub label: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

/// Offered recognition models (sizes and SHA-256 from Hugging Face's LFS metadata).
pub const MODELS: &[Model] = &[
    Model {
        name: PARAKEET,
        label: "Parakeet v3 (Q8)",
        bytes: 739_508_576,
        sha256: "5859f77944efcd8eafa23a6350731960b2b55b2203df51f319665c807d802cc7",
    },
    Model {
        name: "large-v3-turbo-q5_0",
        label: "Whisper Large v3 Turbo",
        bytes: 574_041_195,
        sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
    },
    Model {
        name: "large-v3-turbo-q8_0",
        label: "Whisper Large v3 Turbo q8",
        bytes: 874_188_075,
        sha256: "317eb69c11673c9de1e1f0d459b253999804ec71ac4c23c17ecf5fbe24e259a1",
    },
    Model {
        name: "large-v3-turbo",
        label: "Whisper Large v3 Turbo full",
        bytes: 1_624_555_275,
        sha256: "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69",
    },
    Model {
        name: "small",
        label: "Whisper Small",
        bytes: 487_601_967,
        sha256: "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
    },
    Model {
        name: "base",
        label: "Whisper Base",
        bytes: 147_951_465,
        sha256: "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
    },
];

pub fn find(name: &str) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.name == name)
}

pub fn dir() -> Result<PathBuf, String> {
    Ok(dirs::data_dir().ok_or("no data dir")?.join("voicer/models"))
}

fn file_name(name: &str) -> String {
    if name == PARAKEET { return "parakeet-tdt-0.6b-v3-Q8_0.gguf".into(); }
    format!("ggml-{name}.bin")
}

fn url(name: &str) -> String {
    if name == PARAKEET {
        return format!("{HF}/handy-computer/parakeet-tdt-0.6b-v3-gguf/resolve/d8d8c32cb2017c57e5307767343e97870f8a7f53/{}", file_name(name));
    }
    format!("{HF}/ggerganov/whisper.cpp/resolve/main/{}", file_name(name))
}

/// The file for a model setting: a known name maps into the models folder; anything that looks
/// like a path (an older config's own model file) is used as-is, unverified.
pub fn path(model: &str) -> Result<PathBuf, String> {
    if model.contains('/') || model.ends_with(".bin") || model.ends_with(".gguf") {
        return Ok(PathBuf::from(model));
    }
    Ok(dir()?.join(file_name(model)))
}

/// Built-in Parakeet or an explicitly selected custom GGUF checkpoint.
pub fn is_parakeet(model: &str) -> bool {
    model == PARAKEET || model.ends_with(".gguf")
}

pub fn is_downloaded(m: &Model) -> bool {
    dir().is_ok_and(|d| d.join(file_name(m.name)).exists())
}

/// The model file for loading: present and matching its pin, or why not.
pub fn ready(model: &str) -> Result<PathBuf, String> {
    let p = path(model)?;
    let Some(m) = find(model) else {
        return if p.exists() { Ok(p) } else { Err(format!("model file {} not found", p.display())) };
    };
    if !p.exists() {
        return Err(format!(
            "{} isn't downloaded. Download it in Preferences → Recognition → Manage models.",
            m.label
        ));
    }
    check(&p, m.bytes, m.sha256).map_err(|e| {
        format!("{}: {e}. Remove it in Preferences → Manage models and download it again.", m.label)
    })?;
    Ok(p)
}

/// The Silero VAD, fetched once if missing (0.9 MB, part of the engine). `None` if unavailable;
/// voicer then runs without live speech detection.
pub fn vad() -> Option<String> {
    let dest = dir().ok()?.join(VAD_FILE);
    let url = format!("{HF}/ggml-org/whisper-vad/resolve/main/{VAD_FILE}");
    // A damaged file is replaced once rather than disabling live speech detection for good.
    if dest.exists() && check_sha(&dest, VAD_SHA).is_err() {
        eprintln!("VAD file damaged; downloading it again");
        let _ = std::fs::remove_file(&dest);
    }
    let res = if dest.exists() { Ok(()) } else { fetch_blocking(&url, &dest) };
    res.and_then(|()| check_sha(&dest, VAD_SHA))
        .inspect_err(|e| {
            eprintln!("VAD disabled: {e}");
            let _ = std::fs::remove_file(&dest); // never keep a file that failed its check
        })
        .ok()
        .map(|()| dest.to_string_lossy().into_owned())
}

fn fetch_blocking(url: &str, dest: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dest.parent().unwrap()).map_err(|e| e.to_string())?;
    let part = part_of(dest);
    let ok = curl(url, &part).and_then(|mut c| c.wait().map_err(|e| e.to_string()))?.success();
    if !ok {
        let _ = std::fs::remove_file(&part);
        return Err(format!("download failed: {url}"));
    }
    std::fs::rename(&part, dest).map_err(|e| e.to_string())
}

fn part_of(dest: &Path) -> PathBuf {
    let mut p = dest.as_os_str().to_owned();
    p.push(".part");
    PathBuf::from(p)
}

fn curl(url: &str, out: &Path) -> Result<Child, String> {
    Command::new("curl")
        // Give up on a dead connection instead of hanging: 20 s to connect, and abort when less
        // than 1 KB/s arrives for 30 s (a stalled network or a captive portal).
        .args(["-q", "--proto", "=https", "-fsSL", "--retry", "3", "--connect-timeout", "20"])
        .args(["--speed-limit", "1024", "--speed-time", "30", "-o"])
        .arg(out)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("curl: {e}"))
}

fn check(file: &Path, bytes: u64, sha: &str) -> Result<(), String> {
    let len = std::fs::metadata(file).map_err(|e| e.to_string())?.len();
    if len != bytes {
        return Err(format!("wrong size ({len} bytes, expected {bytes})"));
    }
    check_sha(file, sha)
}

fn check_sha(file: &Path, expected: &str) -> Result<(), String> {
    if sha256(file)? == expected {
        Ok(())
    } else {
        Err("checksum mismatch: the file is damaged or was replaced".into())
    }
}

/// SHA-256 via coreutils `sha256sum` (present on every target distro; ~0.3 s for 550 MB).
fn sha256(path: &Path) -> Result<String, String> {
    let out = Command::new("sha256sum")
        .arg(path)
        .output()
        .map_err(|e| format!("sha256sum: {e}"))?;
    let s = String::from_utf8_lossy(&out.stdout);
    s.split_whitespace()
        .next()
        .filter(|h| out.status.success() && h.len() == 64)
        .map(str::to_string)
        .ok_or_else(|| format!("sha256sum failed for {}", path.display()))
}

// ------------------------------------------------------------------ background downloads

struct Job {
    done: AtomicU64,
    cancel: AtomicBool,
}

static JOBS: LazyLock<Mutex<HashMap<&'static str, Arc<Job>>>> = LazyLock::new(Default::default);
const POLL: Duration = Duration::from_millis(250);

/// Bytes downloaded so far, if a download of `name` is running.
pub fn progress(name: &str) -> Option<u64> {
    JOBS.lock().unwrap().get(name).map(|j| j.done.load(Ordering::Relaxed))
}

/// Start downloading a model in the background. Progress and the result go out as D-Bus
/// signals; a finished download of the configured model reloads it.
pub fn start_download(name: &str, hub: Arc<Hub>, tx: Sender<Cmd>) -> Result<(), String> {
    let m = find(name).ok_or_else(|| format!("unknown model {name}"))?;
    if is_downloaded(m) {
        return Err(format!("{} is already downloaded", m.label));
    }
    let job = Arc::new(Job { done: AtomicU64::new(0), cancel: AtomicBool::new(false) });
    {
        let mut jobs = JOBS.lock().unwrap();
        if jobs.contains_key(m.name) {
            return Err(format!("{} is already downloading", m.label));
        }
        jobs.insert(m.name, job.clone());
    }
    crate::dbus::models_changed(&hub);
    std::thread::spawn(move || {
        let result = run_download(m, &job, &hub);
        JOBS.lock().unwrap().remove(m.name);
        let error = match &result {
            Ok(()) => String::new(),
            Err(e) => e.clone(),
        };
        eprintln!("model {}: {}", m.name, if error.is_empty() { "downloaded" } else { &error });
        crate::dbus::download_finished(&hub, m.name, &error);
        crate::dbus::models_changed(&hub);
        // The configured model just arrived (e.g. it was missing at start): load it.
        if result.is_ok() && hub.config().model == m.name {
            let _ = tx.send(Cmd::Reload);
        }
    });
    Ok(())
}

fn run_download(m: &Model, job: &Job, hub: &Hub) -> Result<(), String> {
    let dest = dir()?.join(file_name(m.name));
    std::fs::create_dir_all(dest.parent().unwrap()).map_err(|e| e.to_string())?;
    let part = part_of(&dest);
    let mut child = curl(&url(m.name), &part)?;
    let outcome = loop {
        std::thread::sleep(POLL);
        let done = std::fs::metadata(&part).map(|md| md.len()).unwrap_or(0);
        job.done.store(done, Ordering::Relaxed);
        crate::dbus::download_progress(hub, m.name, done, m.bytes);
        if job.cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            break Err("cancelled".to_string());
        }
        match child.try_wait() {
            Ok(Some(s)) if s.success() => break Ok(()),
            Ok(Some(_)) => break Err("download failed (network or server error)".to_string()),
            Ok(None) => {}
            Err(e) => break Err(e.to_string()),
        }
    };
    let checked = outcome.and_then(|()| check(&part, m.bytes, m.sha256));
    match checked {
        Ok(()) => std::fs::rename(&part, &dest).map_err(|e| e.to_string()),
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

pub fn cancel_download(name: &str) -> Result<(), String> {
    let jobs = JOBS.lock().unwrap();
    let job = jobs.get(name).ok_or_else(|| format!("{name} isn't downloading"))?;
    job.cancel.store(true, Ordering::Relaxed);
    Ok(())
}

/// Delete a downloaded model; never the one in use or one still downloading.
pub fn remove(name: &str, in_use: &str) -> Result<(), String> {
    let m = find(name).ok_or_else(|| format!("unknown model {name}"))?;
    if name == in_use {
        return Err(format!("{} is in use; choose another model first", m.label));
    }
    if progress(name).is_some() {
        return Err(format!("{} is downloading", m.label));
    }
    std::fs::remove_file(dir()?.join(file_name(m.name))).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_name_vs_path() {
        assert!(path("small").unwrap().ends_with("voicer/models/ggml-small.bin"));
        assert_eq!(path("./mine.bin").unwrap(), PathBuf::from("./mine.bin"));
        assert_eq!(path("/abs/x").unwrap(), PathBuf::from("/abs/x"));
        assert!(url("base").ends_with("/ggerganov/whisper.cpp/resolve/main/ggml-base.bin"));
        assert_eq!(part_of(Path::new("/m/ggml-base.bin")), PathBuf::from("/m/ggml-base.bin.part"));
        assert!(path(PARAKEET).unwrap().ends_with("voicer/models/parakeet-tdt-0.6b-v3-Q8_0.gguf"));
        assert!(url(PARAKEET).contains("/resolve/d8d8c32cb2017c57e5307767343e97870f8a7f53/"));
        assert!(is_parakeet(PARAKEET));
        assert!(is_parakeet("/models/custom.gguf"));
        assert!(!is_parakeet("large-v3-turbo-q5_0"));
    }

    #[test]
    fn size_and_checksum_pin() {
        let dir = std::env::temp_dir().join(format!("vm-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("abc.txt");
        std::fs::write(&f, "abc").unwrap();
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256(&f).unwrap(), abc);
        assert!(check(&f, 3, abc).is_ok());
        assert!(check(&f, 4, abc).unwrap_err().contains("wrong size"));
        assert!(check(&f, 3, &"0".repeat(64)).unwrap_err().contains("checksum mismatch"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unknown_or_in_use_models_are_not_removed() {
        assert!(remove("nope", "base").is_err());
        assert!(remove("base", "base").unwrap_err().contains("in use"));
    }
}
