//! Persistent native helper, isolated from whisper-rs' different ggml build.
//! Versioned, length-delimited PCM/text pipes. No sockets, temporary audio or transcript logs.
use crate::transcript::Transcript;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const MAX_SAMPLES: usize = 16_000 * 3600;
const MAX_TEXT: usize = 1024 * 1024;
const POLL: Duration = Duration::from_millis(25);

struct Reply {
    id: u64,
    transcript: Transcript,
}

struct Running {
    child: Child,
    jobs: SyncSender<(u64, Vec<f32>)>,
    replies: Receiver<Result<Reply, String>>,
    io: Option<JoinHandle<()>>,
    next_id: u64,
}

pub struct Worker {
    helper: PathBuf,
    model: PathBuf,
    gpu: bool,
    threads: usize,
    running: Option<Running>,
}

pub fn helper_path() -> Result<PathBuf, String> {
    std::env::current_exe()
        .map(|exe| exe.with_file_name("voicer-parakeet"))
        .map_err(|e| format!("locate Parakeet helper: {e}"))
}

impl Worker {
    pub fn load(model: &Path, gpu: bool, threads: usize) -> Result<Self, String> {
        Self::with_helper(model, gpu, threads, helper_path()?)
    }

    pub(crate) fn with_helper(
        model: &Path,
        gpu: bool,
        threads: usize,
        helper: PathBuf,
    ) -> Result<Self, String> {
        let mut worker = Self {
            helper,
            model: model.into(),
            gpu,
            threads,
            running: None,
        };
        worker.start()?;
        Ok(worker)
    }

    fn start(&mut self) -> Result<(), String> {
        let mut command = Command::new(&self.helper);
        command
            .arg(&self.model)
            .arg(if self.gpu { "vulkan" } else { "cpu" })
            .arg(self.threads.to_string());
        self.running = Some(Running::start(command, self.gpu)?);
        Ok(())
    }

    pub fn transcribe(
        &mut self,
        audio: &[f32],
        cancelled: &AtomicBool,
    ) -> Result<Transcript, String> {
        if cancelled.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        if self.running.is_none() {
            self.start()?;
        }
        let result = self.running.as_mut().unwrap().transcribe(audio, cancelled);
        if result.is_err() {
            // Killing closes both pipes and joins the I/O thread. The next retry restarts
            // the helper; no stale response or half-written frame can reach another job.
            self.running = None;
        }
        result
    }
}

impl Running {
    fn start(mut command: Command, gpu: bool) -> Result<Self, String> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                format!(
                    "Cannot start Parakeet: {e}. Build/install voicer-parakeet alongside voicer."
                )
            })?;
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        let (jobs, receive_jobs) = mpsc::sync_channel::<(u64, Vec<f32>)>(1);
        let (send_replies, replies) = mpsc::channel();
        let io = std::thread::spawn(move || {
            let run = || -> Result<(), String> {
                let mut ready = [0u8; 5];
                output.read_exact(&mut ready).map_err(|_| {
                    "Parakeet failed to load the model or requested device".to_string()
                })?;
                if &ready[..4] != b"VPK1" || ready[4] != u8::from(gpu) {
                    return Err(
                        "Parakeet helper version/device mismatch; rebuild the helper".into(),
                    );
                }
                send_replies
                    .send(Ok(Reply {
                        id: 0,
                        transcript: Transcript::default(),
                    }))
                    .map_err(|_| "worker stopped".to_string())?;
                for (id, audio) in receive_jobs {
                    write_request(&mut input, id, &audio)
                        .map_err(|_| "Parakeet helper disconnected".to_string())?;
                    let result = read_reply(&mut output)?;
                    send_replies
                        .send(Ok(result))
                        .map_err(|_| "worker stopped".to_string())?;
                }
                Ok(())
            };
            if let Err(error) = run() {
                let _ = send_replies.send(Err(error));
            }
        });
        let mut running = Self {
            child,
            jobs,
            replies,
            io: Some(io),
            next_id: 1,
        };
        match running.replies.recv_timeout(Duration::from_secs(180)) {
            Ok(Ok(reply)) if reply.id == 0 => Ok(running),
            Ok(Err(error)) => Err(error),
            _ => {
                let _ = running.child.kill();
                Err("Parakeet did not become ready".into())
            }
        }
    }

    fn transcribe(&mut self, audio: &[f32], cancelled: &AtomicBool) -> Result<Transcript, String> {
        if audio.is_empty() || audio.len() > MAX_SAMPLES {
            return Err("Invalid Parakeet audio length".into());
        }
        let id = self.next_id;
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or("Parakeet request counter exhausted")?;
        self.jobs
            .send((id, audio.to_vec()))
            .map_err(|_| "Parakeet helper stopped".to_string())?;
        let started = Instant::now();
        let budget = Duration::from_secs_f64(30.0 + audio.len() as f64 / 16_000.0)
            .min(Duration::from_secs(600));
        loop {
            if cancelled.load(Ordering::Relaxed) {
                let _ = self.child.kill();
                return Err("Cancelled".into());
            }
            if started.elapsed() >= budget {
                let _ = self.child.kill();
                return Err("Parakeet transcription timed out; retry is available".into());
            }
            match self.replies.recv_timeout(POLL) {
                Ok(Ok(reply)) if reply.id == id => return Ok(reply.transcript),
                Ok(Ok(_)) => return Err("Parakeet returned an outdated response".into()),
                Ok(Err(error)) => return Err(error),
                Err(RecvTimeoutError::Disconnected) => return Err("Parakeet helper stopped".into()),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Disconnect the job receiver, including an idle I/O thread waiting for a job.
        let (unused, _) = mpsc::sync_channel(1);
        drop(std::mem::replace(&mut self.jobs, unused));
        if let Some(io) = self.io.take() {
            let _ = io.join();
        }
    }
}

fn write_request(output: &mut impl Write, id: u64, audio: &[f32]) -> std::io::Result<()> {
    output.write_all(&id.to_le_bytes())?;
    output.write_all(&(audio.len() as u32).to_le_bytes())?;
    // Bounded scratch buffer avoids per-sample pipe writes or a second full audio copy.
    for chunk in audio.chunks(4096) {
        let mut bytes = Vec::with_capacity(chunk.len() * 4);
        for &sample in chunk {
            bytes.extend_from_slice(&if sample.is_finite() { sample } else { 0.0 }.to_le_bytes());
        }
        output.write_all(&bytes)?;
    }
    output.flush()
}

fn read_reply(input: &mut impl Read) -> Result<Reply, String> {
    let mut header = [0u8; 17];
    input
        .read_exact(&mut header)
        .map_err(|_| "Parakeet helper disconnected".to_string())?;
    let id = u64::from_le_bytes(header[..8].try_into().unwrap());
    let text_size = u32::from_le_bytes(header[9..13].try_into().unwrap()) as usize;
    let lang_size = u32::from_le_bytes(header[13..17].try_into().unwrap()) as usize;
    if header[8] != 0 || text_size > MAX_TEXT || lang_size > 64 {
        return Err("Parakeet recognition failed or returned an invalid response".into());
    }
    let mut read_string = |size| -> Result<String, String> {
        let mut bytes = vec![0; size];
        input
            .read_exact(&mut bytes)
            .map_err(|_| "Parakeet response was truncated".to_string())?;
        String::from_utf8(bytes).map_err(|_| "Parakeet returned invalid text".into())
    };
    Ok(Reply {
        id,
        transcript: Transcript::new(&read_string(text_size)?, &read_string(lang_size)?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn framed_pcm_is_little_endian_and_filters_non_finite_audio() {
        let mut bytes = Vec::new();
        write_request(&mut bytes, 42, &[0.5, f32::NAN]).unwrap();
        assert_eq!(&bytes[..8], &42u64.to_le_bytes());
        assert_eq!(&bytes[8..12], &2u32.to_le_bytes());
        assert_eq!(&bytes[12..16], &0.5f32.to_le_bytes());
        assert_eq!(&bytes[16..20], &0.0f32.to_le_bytes());
    }

    fn response(text: &[u8], language: &str) -> Vec<u8> {
        let mut out = 7u64.to_le_bytes().to_vec();
        out.push(0);
        out.extend_from_slice(&(text.len() as u32).to_le_bytes());
        out.extend_from_slice(&(language.len() as u32).to_le_bytes());
        out.extend_from_slice(text);
        out.extend_from_slice(language.as_bytes());
        out
    }

    #[test]
    fn reads_unicode_and_rejects_truncation_invalid_utf8_and_oversized_frames() {
        let reply = read_reply(&mut Cursor::new(response("Grüße!".as_bytes(), "de"))).unwrap();
        assert_eq!(reply.id, 7);
        assert_eq!(reply.transcript.text, "Grüße!");
        assert_eq!(reply.transcript.language.as_deref(), Some("de"));
        assert!(read_reply(&mut Cursor::new(vec![0u8; 10])).is_err());
        assert!(read_reply(&mut Cursor::new(response(&[255], "de"))).is_err());
        let mut huge = response(b"x", "de");
        huge[9..13].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(read_reply(&mut Cursor::new(huge)).is_err());
    }

    #[test]
    fn helper_metadata_reaches_cleanup_without_inventing_a_language() {
        for (text, language, expected) in [
            ("Um, the app that I use works.", "", "The app that I use works."),
            ("Ähm, wir treffen uns um sechs Uhr.", "", "Wir treffen uns um sechs Uhr."),
            ("Um, okay.", "", "Um, okay."),
            ("Um, okay.", "en", "Okay."),
            ("Um sechs Uhr.", "de", "Um sechs Uhr."),
        ] {
            let reply = read_reply(&mut Cursor::new(response(text.as_bytes(), language))).unwrap();
            assert_eq!(reply.transcript.language.as_deref(), if language.is_empty() { None } else { Some(language) });
            assert_eq!(crate::corrections::clean(&reply.transcript.text, reply.transcript.language.as_deref()), expected);
        }
    }

    fn fake(script: &str) -> Running {
        let mut command = Command::new("python3");
        command.args(["-I", "-u", "-c", script]);
        Running::start(command, false).unwrap()
    }

    #[test]
    fn helper_crash_and_stale_reply_fail_without_hanging() {
        let mut crashed =
            fake("import sys; sys.stdout.buffer.write(b'VPK1\\x00'); sys.stdout.flush()");
        assert!(crashed.transcribe(&[0.1], &AtomicBool::new(false)).is_err());
        let mut stale = fake(
            "import sys,struct; o=sys.stdout.buffer; o.write(b'VPK1\\x00'); o.flush(); sys.stdin.buffer.read(16); o.write(struct.pack('<QBII',999,0,0,0)); o.flush()",
        );
        assert!(
            stale
                .transcribe(&[0.1], &AtomicBool::new(false))
                .unwrap_err()
                .contains("outdated")
        );
    }

    #[test]
    fn cancellation_interrupts_a_helper_that_stopped_reading_audio() {
        let mut running = fake(
            "import sys,time; sys.stdout.buffer.write(b'VPK1\\x00'); sys.stdout.flush(); time.sleep(60)",
        );
        let cancelled = std::sync::Arc::new(AtomicBool::new(false));
        let flag = cancelled.clone();
        let cancel = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(80));
            flag.store(true, Ordering::Relaxed);
        });
        let started = Instant::now();
        assert_eq!(
            running
                .transcribe(&vec![0.1; 160_000], &cancelled)
                .unwrap_err(),
            "Cancelled"
        );
        drop(running);
        cancel.join().unwrap();
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    #[ignore = "requires the built helper, model and synthetic clip directory"]
    fn native_helper_transcribes_english_and_german_without_reloading() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let model =
            PathBuf::from(std::env::var("VOICER_PARAKEET_MODEL").expect("VOICER_PARAKEET_MODEL"));
        let clips = PathBuf::from(std::env::var("VOICER_CLIPS").expect("VOICER_CLIPS"));
        let gpu = std::env::var("VOICER_TEST_GPU").as_deref() == Ok("1");
        let mut worker =
            Worker::with_helper(&model, gpu, 8, root.join("target/release/voicer-parakeet"))
                .unwrap();
        let pid = worker.running.as_ref().unwrap().child.id();
        let mut english = Vec::new();
        for (file, expected) in [
            ("en-timed.wav", "the text is complete"),
            ("de-timed.wav", "der text ist vollständig"),
        ] {
            let bytes = std::fs::read(clips.join(file)).unwrap();
            let data = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
            let pcm: Vec<f32> = bytes[data..]
                .chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
                .collect();
            let reply = worker.transcribe(&pcm, &AtomicBool::new(false)).unwrap();
            assert!(
                reply.text.to_lowercase().contains(expected),
                "{file}: missing final sentence"
            );
            assert_eq!(worker.running.as_ref().unwrap().child.id(), pid);
            if file.starts_with("en-") {
                english = pcm;
            }
        }
        let cancelled = std::sync::Arc::new(AtomicBool::new(false));
        let flag = cancelled.clone();
        let cancel = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(80));
            flag.store(true, Ordering::Relaxed);
        });
        assert_eq!(
            worker
                .transcribe(&english.repeat(8), &cancelled)
                .unwrap_err(),
            "Cancelled"
        );
        cancel.join().unwrap();
        assert!(worker.running.is_none());
        cancelled.store(false, Ordering::Relaxed);
        let recovered = worker.transcribe(&english, &cancelled).unwrap();
        assert!(
            recovered
                .text
                .to_lowercase()
                .contains("the text is complete")
        );
        assert_ne!(worker.running.as_ref().unwrap().child.id(), pid);
    }
}
