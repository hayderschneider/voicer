//! Recording/control stays on this thread; the selected recognizer has one private worker.
//! Completed natural pauses define chunks. The interval coalesces closely spaced pauses;
//! stopping always takes priority and recognizes the complete remaining audio.
use super::*;
use crate::shell::LiveOutcome;
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::thread::JoinHandle;

const RESULT_TICK: Duration = Duration::from_millis(25);
#[derive(Clone)]
pub(super) struct Audio {
    pub samples: Arc<Vec<f32>>,
    pub speech: Option<f32>,
    pub level: Option<f32>,
}

impl Audio {
    fn prepare(vad: Option<&mut WhisperVadContext>, samples: Vec<f32>) -> Self {
        let mut speech = None;
        let mut level = None;
        if let Some(vad) = vad {
            if samples.len() >= VAD_FRAME && vad.detect_speech(&samples).is_ok() {
                let probs = vad.probabilities();
                speech = Some(speech_secs(probs));
                level = speech_level(&samples, probs);
            }
        }
        Self {
            samples: Arc::new(samples),
            speech,
            level,
        }
    }

    pub fn recognition(&self) -> &[f32] {
        &self.samples
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// Duration of new audio, excluding the overlapping preview window.
    Preview(Duration),
    Chunk,
    Final,
    Retry,
}

struct Job {
    epoch: u64,
    kind: Kind,
    cfg: Config,
    session: Session,
    audio: Audio,
    cancelled: Arc<AtomicBool>,
}

struct Reply {
    job: Job,
    result: Result<Chunk, String>,
    elapsed: Duration,
}

enum Task {
    Recognize(Job),
    Reload(Config),
    Unload,
    Warm,
}
enum Completion {
    IdleWork,
    Recognized(Reply),
    Reloaded {
        silence: Option<WhisperVadContext>,
        error: Option<String>,
    },
}

struct Inference {
    jobs: Option<SyncSender<Task>>,
    replies: Receiver<Completion>,
    thread: Option<JoinHandle<()>>,
    busy: bool,
    cancel: Option<Arc<AtomicBool>>,
}

impl Inference {
    fn start(engine: Engine, hub: Arc<Hub>) -> Self {
        let mut loaded_cfg = hub.config();
        loaded_cfg.model = engine.model_id.clone();
        let mut engine = Some(engine);
        // Keep the last working selection after a failed switch. The controller
        // retains the small CPU VAD while the recognizer sleeps.
        let wake = |slot: &mut Option<Engine>, cfg: &Config, hub: &Hub| -> Result<(), String> {
            if slot.is_none() {
                let mut next = load(cfg)?;
                next.publish(hub);
                next.silence.take();
                *slot = Some(next);
            }
            Ok(())
        };
        let mut dict = crate::dict::Dictionary::new();
        Self::spawn(move |task| match task {
            Task::Unload => {
                engine.take();
                hub.active_model.lock().unwrap().clear();
                *hub.loaded.lock().unwrap() = "Model idle".into();
                crate::dbus::models_changed(&hub);
                Completion::IdleWork
            }
            Task::Warm => {
                // Capture is already open. Retry failed loads with the actual
                // job so its audio follows the normal recovery path.
                if let Err(e) = wake(&mut engine, &loaded_cfg, &hub) {
                    eprintln!("model wake failed: {e}");
                }
                Completion::IdleWork
            }
            Task::Recognize(mut job) => {
                let started = Instant::now();
                let result = wake(&mut engine, &loaded_cfg, &hub).and_then(|()| process(
                    engine.as_mut().unwrap(),
                    &job.cfg,
                    &mut dict,
                    &mut job.session,
                    &job.cancelled,
                    &job.audio,
                ));
                Completion::Recognized(Reply {
                    job,
                    result,
                    elapsed: started.elapsed(),
                })
            }
            Task::Reload(cfg) => match load(&cfg) {
                Ok(mut next) => {
                    next.publish(&hub);
                    let silence = next.silence.take();
                    loaded_cfg = cfg;
                    engine = Some(next);
                    Completion::Reloaded {
                        silence,
                        error: None,
                    }
                }
                Err(e) => Completion::Reloaded {
                    silence: None,
                    error: Some(e),
                },
            },
        })
    }

    // The same bounded actor is used by tests with a deterministic recognizer.
    fn spawn(mut execute: impl FnMut(Task) -> Completion + Send + 'static) -> Self {
        let (jobs, requests) = mpsc::sync_channel(1);
        let (finished, replies) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            while let Ok(task) = requests.recv() {
                if finished.send(execute(task)).is_err() {
                    break;
                }
            }
        });
        Self {
            jobs: Some(jobs),
            replies,
            thread: Some(thread),
            busy: false,
            cancel: None,
        }
    }

    fn submit(&mut self, task: Task) {
        assert!(
            !self.busy,
            "recognition updates must be coalesced, never queued"
        );
        self.cancel = match &task {
            Task::Recognize(j) => Some(j.cancelled.clone()),
            _ => None,
        };
        self.jobs
            .as_ref()
            .unwrap()
            .send(task)
            .expect("inference worker stopped");
        self.busy = true;
    }

    fn poll(&mut self) -> Option<Completion> {
        let reply = self.replies.try_recv().ok()?;
        self.busy = false;
        self.cancel = None;
        Some(reply)
    }

    fn cancel(&self) {
        if let Some(cancel) = &self.cancel {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl Drop for Inference {
    fn drop(&mut self) {
        self.cancel();
        self.jobs.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

trait Delivery {
    fn preview(&mut self, hub: &Hub, draft: &str);
    fn live(&mut self, hub: &Hub, text: &str) -> LiveOutcome;
    fn paste(
        &mut self,
        hub: &Hub,
        text: &str,
        enter: bool,
        origin: bool,
    ) -> Result<Outcome, String>;
    fn copy(&mut self, hub: &Hub, text: &str) -> Result<(), String>;
    fn enter(&mut self, hub: &Hub, origin: bool) -> bool;
    fn count(&mut self, text: &str, secs: f32);
    fn notify(&mut self, text: &str);
}

struct Desktop;
impl Delivery for Desktop {
    fn preview(&mut self, hub: &Hub, draft: &str) {
        crate::dbus::preview(hub, draft);
    }
    fn live(&mut self, hub: &Hub, text: &str) -> LiveOutcome {
        shell::paste_live(hub, text)
    }
    fn paste(
        &mut self,
        hub: &Hub,
        text: &str,
        enter: bool,
        origin: bool,
    ) -> Result<Outcome, String> {
        shell::paste(hub, text, enter, origin)
    }
    fn copy(&mut self, hub: &Hub, text: &str) -> Result<(), String> {
        shell::copy(hub, text)
    }
    fn enter(&mut self, hub: &Hub, origin: bool) -> bool {
        shell::enter(hub, origin)
    }
    fn count(&mut self, text: &str, secs: f32) {
        crate::stats::record(text, secs);
    }
    fn notify(&mut self, text: &str) {
        inject::notify(text);
    }
}

struct Ending {
    audio: Option<Audio>,
    stopped: Instant,
    enter: bool,
    tap: Option<Instant>,
    auto_paste: bool,
}

#[derive(Default)]
struct Metrics {
    slow_updates: u8,
    backoff: Duration,
    calls: usize,
    recognition: Duration,
}

impl Metrics {
    // Measure against newly captured audio rather than the length of a
    // re-decoded preview. Never delay Stop, which bypasses update scheduling.
    fn observe_update(&mut self, work: Duration, captured: Duration) {
        if work > captured {
            self.slow_updates = self.slow_updates.saturating_add(1);
            if self.slow_updates >= 2 {
                self.backoff = work.saturating_mul(2).min(Duration::from_secs(30));
            }
        } else {
            self.slow_updates = 0;
            self.backoff /= 2;
        }
    }
}

struct Controller<D> {
    hub: Arc<Hub>,
    inference: Inference,
    delivery: D,
    silence: Option<WhisperVadContext>,
    recording: Option<Recording>,
    held_key: bool,
    cfg: Config,
    session: Session,
    ending: Option<Ending>,
    failed: Option<FailedAudio>,
    retrying: bool,
    epoch: u64,
    last_update: Option<Instant>,
    next_delivery: Instant,
    reload: bool,
    loading: bool,
    idle_since: Instant,
    sleeping: bool,
    send_until: Option<Instant>,
    media_paused: bool,
    metrics: Metrics,
}

impl<D: Delivery> Controller<D> {
    fn new(
        hub: Arc<Hub>,
        inference: Inference,
        silence: Option<WhisperVadContext>,
        delivery: D,
    ) -> Self {
        Self {
            cfg: hub.config(),
            hub,
            inference,
            delivery,
            silence,
            recording: None,
            held_key: false,
            session: Session::default(),
            ending: None,
            failed: None,
            retrying: false,
            epoch: 0,
            last_update: None,
            next_delivery: Instant::now(),
            reload: false,
            loading: false,
            idle_since: Instant::now(),
            sleeping: false,
            send_until: None,
            media_paused: false,
            metrics: Metrics::default(),
        }
    }

    fn done(&self, message: &str) {
        self.hub.set(State::Done(message.into(), Instant::now()));
    }

    fn fail(&mut self, error: String) {
        eprintln!("error: {error}");
        self.delivery.notify(&error);
        self.hub.set(State::Error(error));
    }

    fn config(&self) -> Config {
        let mut cfg = self.hub.config();
        if self.recording.is_some() || self.ending.is_some() {
            cfg.language_mode = self.cfg.language_mode.clone();
            cfg.languages = self.cfg.languages.clone();
            cfg.cleanup_language = self.cfg.cleanup_language.clone();
        }
        cfg
    }

    fn live(&self) -> bool {
        !self.cfg.live_preview && !self.held_key && self.silence.is_some()
            && STREAM.load(Ordering::Relaxed)
    }

    fn prepare(&mut self, audio: Vec<f32>) -> Audio {
        Audio::prepare(self.silence.as_mut(), audio)
    }

    fn start_job(&mut self, kind: Kind, audio: Audio) {
        let cfg = self.config();
        if matches!(kind, Kind::Chunk | Kind::Preview(_)) {
            self.last_update = Some(Instant::now());
        }
        self.inference.submit(Task::Recognize(Job {
            epoch: self.epoch,
            kind,
            cfg,
            session: self.session.clone(),
            audio,
            cancelled: Arc::new(AtomicBool::new(false)),
        }));
    }

    fn remember(&mut self, text: &str, spoken: &str, secs: f32) {
        remember_chunk(&self.hub, &mut self.session, text, spoken);
        self.delivery.count(text, secs);
        if !self.session.undelivered.is_empty() {
            self.session.undelivered.push(' ');
        }
        self.session.undelivered.push_str(text);
    }

    fn flush_live(&mut self) {
        if self.session.undelivered.is_empty() || Instant::now() < self.next_delivery {
            return;
        }
        self.next_delivery = Instant::now() + SILENCE_TICK;
        match self
            .delivery
            .live(&self.hub, &format!("{} ", self.session.undelivered))
        {
            LiveOutcome::Pasted => {
                self.session.undelivered.clear();
                self.show_held("");
            }
            LiveOutcome::FocusChanged => self.show_held(crate::HELD),
            LiveOutcome::Unavailable => {
                // Don't hammer an unavailable shell on every silence tick.
                self.next_delivery = Instant::now() + Duration::from_secs(3);
                self.show_held(crate::UNAVAILABLE);
            }
        }
    }

    /// Only while recording: once stopped, final delivery reports its own outcome.
    fn show_held(&self, held: &'static str) {
        if let State::Recording(since, was) = self.hub.get() {
            if was != held {
                self.hub.set(State::Recording(since, held));
            }
        }
    }

    fn accept(&mut self, reply: Reply) {
        if reply.job.epoch != self.epoch || reply.job.cancelled.load(Ordering::Relaxed) {
            return;
        }
        if let Kind::Preview(captured) = reply.job.kind {
            // A draft is disposable. Never advance context, history, stats, or
            // retry audio. Stop owns the complete original capture.
            self.metrics.observe_update(reply.elapsed, captured);
            if self.ending.is_none() && matches!(self.hub.get(), State::Recording(..)) {
                if let Ok(Chunk::Text { text, .. }) = reply.result {
                    self.delivery.preview(&self.hub, &tail_chars(&text, 150));
                }
            }
            return;
        }
        if reply.job.kind == Kind::Chunk {
            self.metrics.observe_update(reply.elapsed,
                Duration::from_secs_f32(seconds(&reply.job.audio.samples)));
        }
        if reply.job.kind == Kind::Retry {
            let counted = match &reply.result {
                Ok(Chunk::Text { text, .. }) => Some(text.clone()),
                _ => None,
            };
            let context = reply.job.session;
            match retry_failed(&self.hub, &mut self.failed, |s, _| {
                s.lang = context.lang;
                s.context = context.context;
                s.level = context.level;
                reply.result
            }) {
                RetryOutcome::Text(text, secs) => {
                    if let Some(t) = counted {
                        self.delivery.count(&t, secs + reply.elapsed.as_secs_f32());
                    }
                    match self.delivery.copy(&self.hub, &format!("{text} ")) {
                        Ok(()) => self.done("Recovered – Ctrl+V"),
                        Err(e) => self.fail(format!("Recovered text is in Recent dictations. {e}")),
                    }
                }
                RetryOutcome::Skipped(why) => self.done(why),
                RetryOutcome::Failed(e) => {
                    self.fail(format!("Transcription failed. You can retry again. {e}"))
                }
                RetryOutcome::Nothing => {}
            }
            self.retrying = false;
            return;
        }
        match reply.result {
            Ok(chunk) => {
                // Delivery may have cleared pending text while this job was running. Only
                // recognition context comes back from the worker, never its old delivery state.
                self.session.lang = reply.job.session.lang;
                self.session.context = reply.job.session.context;
                self.session.level = reply.job.session.level;
                if let Chunk::Text { ref text, ref spoken } = chunk {
                    let wait = if reply.job.kind == Kind::Final {
                        self.ending
                            .as_ref()
                            .map_or(0.0, |e| e.stopped.elapsed().as_secs_f32())
                    } else {
                        0.0
                    };
                    self.remember(text, spoken, seconds(&reply.job.audio.samples) + wait);
                }
                if reply.job.kind == Kind::Final {
                    let why = match chunk {
                        Chunk::Skip(why) => why,
                        _ => "",
                    };
                    self.finish(why);
                } else if self.ending.is_none() && self.recording.is_some() && self.live() {
                    self.flush_live();
                }
            }
            Err(e) => {
                let mut audio = (*reply.job.audio.samples).clone();
                if let Some(r) = self.recording.take() {
                    audio.extend(r.finish());
                }
                if let Some(end) = self.ending.take() {
                    if let Some(tail) = end.audio {
                        audio.extend_from_slice(&tail.samples);
                    }
                }
                if retain_failed(&self.hub, &mut self.failed, audio, self.session.clone()) {
                    self.fail(format!(
                        "Transcription failed. Retry is available in the menu. {e}"
                    ));
                } else {
                    self.done("Cancelled");
                }
            }
        }
    }

    fn finish(&mut self, why: &str) {
        let Some(end) = self.ending.take() else {
            return;
        };
        let delivery_started = Instant::now();
        if !end.auto_paste {
            if self.session.text.is_empty() {
                self.done(why);
                return;
            }
            let all = self
                .hub
                .recent
                .lock()
                .unwrap()
                .last()
                .unwrap_or_default()
                .to_string();
            if all.is_empty() {
                self.done(why);
                return;
            }
            match self.delivery.copy(&self.hub, &all) {
                Ok(()) => {
                    self.session.undelivered.clear();
                    self.delivery
                        .notify("Recording hit the time limit; text copied");
                    self.done("Limit – copied");
                }
                Err(e) => self.fail(e),
            }
        } else if !self.session.undelivered.is_empty() {
            let text = format!("{} ", self.session.undelivered);
            match self.delivery.paste(&self.hub, &text, end.enter, refocus()) {
                Ok(Outcome::Pasted) => {
                    self.session.undelivered.clear();
                    self.send_until = end.tap.filter(|_| !end.enter);
                    self.done("");
                }
                Ok(Outcome::Copied) => {
                    self.session.undelivered.clear();
                    self.done("Copied – Ctrl+V");
                }
                Ok(Outcome::Cancelled) => {
                    self.session.undelivered.clear();
                    self.done("Cancelled");
                }
                Err(e) => self.fail(e),
            }
        } else if !self.session.text.is_empty() {
            if end.enter {
                self.delivery.enter(&self.hub, refocus());
            }
            self.send_until = end.tap.filter(|_| !end.enter);
            self.done("");
        } else {
            self.done(why);
        }
        eprintln!(
            "session timing: {} recognition jobs, {:.3}s work, {:.3}s stop-to-delivery, {:.3}s delivery",
            self.metrics.calls,
            self.metrics.recognition.as_secs_f32(),
            end.stopped.elapsed().as_secs_f32(),
            delivery_started.elapsed().as_secs_f32()
        );
    }

    fn stop(&mut self, cmd: Cmd) {
        let Some(r) = self.recording.take() else {
            return;
        };
        self.held_key = false;
        let (enter, tap) = match cmd {
            Cmd::Toggle { at, send } => (send, (!send).then_some(at + SEND_TAP)),
            _ => (false, None),
        };
        let auto_paste = !matches!(cmd, Cmd::MaxLength);
        let stopped = Instant::now();
        self.hub.set(State::Transcribing(stopped));
        let audio = self.prepare(r.finish());
        self.ending = Some(Ending {
            audio: Some(audio),
            stopped,
            enter,
            tap,
            auto_paste,
        });
    }

    fn cancel(&mut self) {
        self.epoch += 1;
        self.inference.cancel();
        self.held_key = false;
        self.recording.take(); // closes capture immediately, even if the recognizer is busy
        LEVEL.store(0, Ordering::Relaxed);
        self.ending = None;
        self.failed = None;
        self.retrying = false;
        self.send_until = None;
        self.session.undelivered.clear();
        self.hub.retry_available.store(false, Ordering::Relaxed);
        self.hub
            .cancel_transcription
            .store(false, Ordering::Relaxed);
        self.done(if self.session.text.is_empty() {
            "Cancelled"
        } else {
            "Stopped"
        });
    }

    fn command(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Cancel if !self.loading => self.cancel(),
            Cmd::Reload => self.reload = true,
            Cmd::Hold(true) if self.recording.is_none() && self.ending.is_none()
                && !self.loading && !self.retrying =>
            {
                self.send_until = None;
                self.command(Cmd::Toggle { at: Instant::now(), send: false });
                self.held_key = self.recording.is_some();
            }
            Cmd::Hold(false) if self.held_key => self.stop(Cmd::Hold(false)),
            Cmd::Toggle { at, send } if self.ending.is_some() => {
                let end = self.ending.as_mut().unwrap();
                if send || end.tap.is_some_and(|until| at <= until) {
                    end.enter = true;
                }
            }
            cmd @ Cmd::Toggle { .. } if self.recording.is_some() => self.stop(cmd),
            Cmd::Toggle { at, .. } if !self.loading && !self.retrying => {
                if self.failed.as_ref().is_some_and(|f| at <= f.stopped) {
                    return;
                }
                if self.send_until.take().is_some_and(|until| at <= until) {
                    self.delivery.enter(&self.hub, refocus());
                    self.done("");
                    return;
                }
                match Recording::start() {
                    Ok(r) => {
                        self.epoch += 1;
                        self.held_key = false;
                        self.cfg = self.hub.config();
                        self.session = Session::default();
                        self.metrics = Metrics::default();
                        self.failed = None;
                        self.hub.retry_available.store(false, Ordering::Relaxed);
                        self.hub
                            .cancel_transcription
                            .store(false, Ordering::Relaxed);
                        self.last_update = None;
                        self.next_delivery = Instant::now();
                        crate::media::pause();
                        self.media_paused = true;
                        self.recording = Some(r);
                        self.hub.set(State::Recording(Instant::now(), ""));
                    }
                    Err(e) => self.fail(e),
                }
            }
            cmd @ (Cmd::AutoStop | Cmd::SessionEnd | Cmd::MaxLength) => self.stop(cmd),
            Cmd::Retry
                if self.recording.is_none()
                    && self.ending.is_none()
                    && !self.inference.busy
                    && !self.loading =>
            {
                if let Some(failed) = &self.failed {
                    let samples = failed.audio.clone();
                    self.session = failed.session.clone();
                    self.send_until = None;
                    self.retrying = true;
                    self.hub
                        .cancel_transcription
                        .store(false, Ordering::Relaxed);
                    self.hub.retry_available.store(false, Ordering::Relaxed);
                    self.hub.set(State::Transcribing(Instant::now()));
                    let audio = self.prepare(samples);
                    self.start_job(Kind::Retry, audio);
                }
            }
            Cmd::DiscardRetry if !self.retrying && self.ending.is_none() && !self.loading => {
                self.failed = None;
                self.hub.retry_available.store(false, Ordering::Relaxed);
                if self.recording.is_none() {
                    self.done("Recording discarded");
                }
            }
            Cmd::Repaste if self.recording.is_none() && self.ending.is_none() && !self.retrying => {
                let text = self.hub.recent.lock().unwrap().last().map(str::to_string);
                if let Some(text) = text {
                    match self
                        .delivery
                        .paste(&self.hub, &format!("{text} "), false, false)
                    {
                        Ok(Outcome::Pasted) => self.done(""),
                        Ok(Outcome::Copied) => self.done("Copied – Ctrl+V"),
                        Ok(Outcome::Cancelled) => self.done("Cancelled"),
                        Err(e) => self.fail(e),
                    }
                } else {
                    self.done("Nothing to paste yet");
                }
            }
            _ => {}
        }
    }

    fn tick(&mut self) {
        // D-Bus sets this before queuing Cancel. Do not deliver a result that raced that call.
        if self.hub.cancel_transcription.load(Ordering::Relaxed)
            && (self.recording.is_some() || self.ending.is_some() || self.retrying)
        {
            self.cancel();
        }
        if self.inference.busy || self.recording.is_some() || self.ending.is_some() {
            self.idle_since = Instant::now();
        }
        if let Some(completion) = self.inference.poll() {
            match completion {
                Completion::IdleWork => {}
                Completion::Recognized(reply) => {
                    self.sleeping = false;
                    if reply.job.epoch == self.epoch {
                        self.metrics.calls += 1;
                        self.metrics.recognition += reply.elapsed;
                    }
                    self.accept(reply);
                }
                Completion::Reloaded { silence, error } => {
                    self.loading = false;
                    if let Some(e) = error {
                        self.fail(format!("{e} (keeping the previous model)"));
                    } else {
                        self.sleeping = false;
                        self.silence = silence;
                        self.hub.set(State::Ready);
                    }
                }
            }
        }
        let cfg = self.config();
        let live = self.live();
        let preview = self.cfg.live_preview;
        let has_vad = self.silence.is_some();
        if let Some(r) = self.recording.as_mut() {
            if r.checked.elapsed() >= SILENCE_TICK {
                if let Some(vad) = self.silence.as_mut() {
                    r.track_voice(vad, self.session.level);
                }
            }
            let quiet = r.last_voice.elapsed();
            let cmd = if r.chunk_started.elapsed() >= Duration::from_secs(cfg.max_secs.max(1)) {
                Some(Cmd::MaxLength)
            } else if self.held_key {
                None // Release controls the stop, but the safety limit still applies.
            } else if ((live && !r.heard) || (preview && has_vad))
                && quiet.as_secs_f32() >= cfg.session_end_secs.max(1.0)
            {
                Some(Cmd::SessionEnd)
            } else if !live && !preview
                && r.heard
                && self.silence.is_some()
                && AUTO_STOP.load(Ordering::Relaxed)
                && quiet.as_secs_f32() >= cfg.auto_stop_secs.max(0.5)
            {
                Some(Cmd::AutoStop)
            } else {
                None
            };
            if let Some(cmd) = cmd {
                self.stop(cmd);
            }
        }
        // Finalization always takes priority; there is at most one inference in flight and
        // a single growing tail, with no queue of obsolete prefix updates.
        if self.sleeping && self.recording.is_some() && !self.inference.busy {
            self.sleeping = false;
            self.inference.submit(Task::Warm);
        }
        if !self.inference.busy {
            if let Some(end) = self.ending.as_mut() {
                if let Some(audio) = end.audio.take() {
                    self.start_job(Kind::Final, audio);
                }
            } else if let Some(r) = self.recording.as_mut() {
                if preview {
                    let captured = self.last_update.unwrap_or(r.started).elapsed();
                    let new_speech = !has_vad || (r.heard &&
                        self.last_update.is_none_or(|last| r.last_voice > last));
                    let interval = update_interval(&cfg).max(Duration::from_millis(750))
                        .max(self.metrics.backoff);
                    if new_speech && captured >= interval {
                        // Bounded sliding window: never drain the recording for a draft.
                        let samples = r.tail(12.0);
                        let audio = self.prepare(samples);
                        self.start_job(Kind::Preview(captured), audio);
                    }
                } else if live
                    && r.heard
                    && r.last_voice.elapsed().as_secs_f32() >= cfg.chunk_pause_secs.max(0.3)
                    && self
                        .last_update
                        .is_none_or(|at| at.elapsed() >= update_interval(&cfg).max(self.metrics.backoff))
                {
                    let samples = r.take_pending();
                    r.heard = false;
                    r.chunk_started = Instant::now();
                    r.checked = Instant::now();
                    let audio = self.prepare(samples);
                    self.start_job(Kind::Chunk, audio);
                }
            }
        }
        if live
            && self.recording.is_some()
            && self.ending.is_none()
            && !self.session.undelivered.is_empty()
        {
            self.flush_live();
        }
        if self.media_paused && self.recording.is_none() {
            crate::media::resume();
            self.media_paused = false;
        }
        if self.reload
            && self.recording.is_none()
            && self.ending.is_none()
            && !self.inference.busy
            && !self.retrying
        {
            self.reload = false;
            self.loading = true;
            self.hub.set(State::Loading);
            self.inference.submit(Task::Reload(self.hub.config()));
        } else if self.idle_wait().is_some_and(|wait| wait.is_zero()) {
            self.sleeping = true;
            self.inference.submit(Task::Unload);
        }
    }

    fn idle_wait(&self) -> Option<Duration> {
        if self.sleeping || self.inference.busy || self.recording.is_some()
            || self.ending.is_some() || self.retrying || self.loading
        {
            return None;
        }
        let minutes = u64::try_from(self.hub.config().unload_minutes).ok()?;
        Some(Duration::from_secs(minutes * 60).saturating_sub(self.idle_since.elapsed()))
    }
}

fn update_interval(cfg: &Config) -> Duration {
    Duration::from_secs_f32(cfg.processing_interval_secs.max(0.0))
}

pub(super) fn run(rx: Receiver<Cmd>, hub: Arc<Hub>) {
    whisper_rs::install_logging_hooks();
    let mut engine = loop {
        match load(&hub.config()) {
            Ok(engine) => break engine,
            Err(e) => {
                eprintln!("error: {e}");
                hub.set(State::Error(e));
                loop {
                    match rx.recv() {
                        Ok(Cmd::Reload) => break,
                        Ok(_) => {}
                        Err(_) => return,
                    }
                }
                hub.set(State::Loading);
            }
        }
    };
    engine.publish(&hub);
    let silence = engine.silence.take();
    let inference = Inference::start(engine, hub.clone());
    let mut controller = Controller::new(hub.clone(), inference, silence, Desktop);
    hub.set(State::Ready);
    loop {
        let wait = if controller.inference.busy || controller.ending.is_some() {
            RESULT_TICK
        } else if controller.recording.is_some() {
            SILENCE_TICK
        } else {
            controller.idle_wait().unwrap_or(Duration::from_secs(3600))
        };
        match rx.recv_timeout(wait) {
            Ok(cmd) => controller.command(cmd),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        controller.tick();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[derive(Default)]
    struct Memory {
        focused: bool,
        drafts: Vec<String>,
        unavailable: bool,
        cancel_paste: bool,
        inserted: Vec<(String, bool)>,
        copies: Vec<String>,
        counted: Vec<String>,
    }

    impl Delivery for Memory {
        fn preview(&mut self, _: &Hub, draft: &str) {
            self.drafts.push(draft.to_string());
        }
        fn live(&mut self, _: &Hub, text: &str) -> LiveOutcome {
            if self.unavailable {
                return LiveOutcome::Unavailable;
            }
            if self.focused {
                self.inserted.push((text.into(), false));
                LiveOutcome::Pasted
            } else {
                LiveOutcome::FocusChanged
            }
        }
        fn paste(&mut self, _: &Hub, text: &str, enter: bool, _: bool) -> Result<Outcome, String> {
            if self.cancel_paste {
                return Ok(Outcome::Cancelled);
            }
            self.focused = true;
            self.inserted.push((text.into(), enter));
            Ok(Outcome::Pasted)
        }
        fn copy(&mut self, _: &Hub, text: &str) -> Result<(), String> {
            self.copies.push(text.into());
            Ok(())
        }
        fn enter(&mut self, _: &Hub, _: bool) -> bool {
            self.inserted.push((String::new(), true));
            true
        }
        fn count(&mut self, text: &str, _: f32) {
            self.counted.push(text.into());
        }
        fn notify(&mut self, _: &str) {}
    }

    fn hub() -> Arc<Hub> {
        Arc::new(Hub {
            state: Mutex::new(State::Ready),
            bus: std::sync::OnceLock::new(),
            shell: Mutex::new(None),
            recent: Mutex::new(crate::recent::Recent::default()),
            retry_available: AtomicBool::new(false),
            cancel_transcription: AtomicBool::new(false),
            config: Mutex::new(Config::default()),
            loaded: Mutex::new(String::new()),
            active_model: Mutex::new(String::new()),
        })
    }

    fn audio(value: f32) -> Audio {
        Audio::prepare(None, vec![value; 16_000])
    }

    fn result(job: Job, text: &str) -> Reply {
        Reply {
            job,
            result: Ok(Chunk::text(text)),
            elapsed: Duration::from_millis(10),
        }
    }

    fn job(c: &Controller<Memory>, kind: Kind, audio: Audio) -> Job {
        Job {
            epoch: c.epoch,
            kind,
            cfg: c.config(),
            session: c.session.clone(),
            audio,
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    fn worker(calls: Arc<AtomicUsize>) -> Inference {
        Inference::spawn(move |task| {
            let Task::Recognize(job) = task else {
                panic!("unexpected reload")
            };
            calls.fetch_add(1, Ordering::Relaxed);
            let text = format!("part{}", job.audio.samples[0]);
            Completion::Recognized(result(job, &text))
        })
    }

    fn rig() -> Controller<Memory> {
        Controller::new(
            hub(),
            worker(Arc::new(AtomicUsize::new(0))),
            None,
            Memory::default(),
        )
    }

    fn end(c: &mut Controller<Memory>, audio: Option<Audio>, enter: bool) {
        let stopped = Instant::now();
        c.ending = Some(Ending {
            audio,
            stopped,
            enter,
            tap: Some(stopped + SEND_TAP),
            auto_paste: true,
        });
    }

    fn settle(c: &mut Controller<Memory>) {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            c.tick();
            if !c.inference.busy {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "recognition must not hang the controller"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn drafts_are_replaceable_and_only_final_audio_is_delivered() {
        let mut c = rig();
        c.cfg.live_preview = true;
        c.hub.set(State::Recording(Instant::now(), ""));
        let draft = Kind::Preview(Duration::from_secs(2));
        for text in ["first", "revised"] {
            c.accept(result(job(&c, draft, audio(1.0)), text));
        }
        assert_eq!(c.delivery.drafts, ["first", "revised"]);
        assert!(c.delivery.inserted.is_empty() && c.delivery.counted.is_empty());
        assert!(c.hub.recent.lock().unwrap().last().is_none());
        assert!(c.session.text.is_empty() && c.session.context.is_empty());
        end(&mut c, Some(audio(2.0)), false);
        c.accept(result(job(&c, draft, audio(1.0)), "late"));
        settle(&mut c);
        assert_eq!(c.delivery.drafts.len(), 2);
        assert_eq!(c.delivery.inserted, [("part2 ".into(), false)]);
        assert_eq!(c.delivery.counted, ["part2"]);
    }

    #[test]
    fn cancelled_or_failed_drafts_do_not_become_retry_audio() {
        let mut c = rig();
        c.hub.set(State::Recording(Instant::now(), ""));
        let draft = Kind::Preview(Duration::from_secs(1));
        let mut bad = result(job(&c, draft, audio(1.0)), "ignored");
        bad.result = Err("preview failed".into());
        c.accept(bad);
        assert!(matches!(c.hub.get(), State::Recording(..)));
        let late = result(job(&c, draft, audio(1.0)), "cancelled");
        c.cancel();
        c.accept(late);
        assert!(c.failed.is_none() && c.delivery.drafts.is_empty());
    }

    #[test]
    fn release_after_cancel_cannot_restart_or_send() {
        let mut c = rig();
        c.held_key = true;
        c.command(Cmd::Cancel);
        c.command(Cmd::Hold(false));
        assert!(!c.held_key && c.recording.is_none() && c.ending.is_none());
        end(&mut c, None, false);
        c.command(Cmd::Hold(true));
        c.command(Cmd::Hold(false));
        assert!(!c.ending.unwrap().enter);
    }

    #[test]
    fn idle_unload_is_opt_in_and_never_interrupts_work() {
        let mut c = rig();
        assert_eq!(c.idle_wait(), None);
        c.hub.config.lock().unwrap().unload_minutes = 5;
        assert!(c.idle_wait().unwrap() > Duration::from_secs(299));
        c.idle_since -= Duration::from_secs(301);
        assert_eq!(c.idle_wait(), Some(Duration::ZERO));
        c.retrying = true;
        assert_eq!(c.idle_wait(), None);
        c.retrying = false;
        c.hub.config.lock().unwrap().unload_minutes = 0;
        c.inference = Inference::spawn(|task| {
            assert!(matches!(task, Task::Unload));
            Completion::IdleWork
        });
        settle(&mut c);
        assert!(c.sleeping);
        assert_eq!(c.idle_wait(), None);
    }

    #[test]
    fn slow_updates_back_off_only_after_two_overruns_and_recover() {
        let mut metrics = Metrics::default();
        let sec = Duration::from_secs(1);
        metrics.observe_update(sec * 2, sec);
        assert_eq!(metrics.backoff, Duration::ZERO);
        metrics.observe_update(sec * 2, sec);
        assert_eq!(metrics.backoff, sec * 4);
        metrics.observe_update(sec, sec * 4);
        assert_eq!(metrics.backoff, sec * 2);
        metrics.observe_update(sec * 40, sec);
        metrics.observe_update(sec * 40, sec);
        assert_eq!(metrics.backoff, sec * 30);
    }

    #[test]
    fn cleanup_language_stays_with_the_recording_and_refreshes_for_retry() {
        let mut c = rig();
        c.cfg.cleanup_language = "de".into();
        end(&mut c, None, false);
        c.hub.config.lock().unwrap().cleanup_language = "en".into();
        assert_eq!(c.config().cleanup_language, "de", "later chunks keep the recording's language");
        c.ending = None;
        assert_eq!(c.config().cleanup_language, "en", "new recordings and retries use the current choice");
    }

    #[test]
    fn pending_text_flushes_once_and_old_job_state_cannot_restore_it() {
        let mut c = rig();
        c.remember("first", "first", 1.0);
        c.flush_live();
        c.remember("second", "second", 1.0);
        let old_snapshot = job(&c, Kind::Chunk, audio(3.0));
        assert!(c.delivery.inserted.is_empty());
        assert_eq!(c.session.undelivered, "first second");
        c.delivery.focused = true;
        c.next_delivery = Instant::now();
        c.flush_live();
        c.flush_live();
        assert_eq!(c.delivery.inserted, [("first second ".into(), false)]);
        assert!(c.session.undelivered.is_empty());
        end(&mut c, None, false);
        c.accept(result(old_snapshot, "third"));
        c.finish("");
        assert_eq!(
            c.delivery.inserted,
            [("first second ".into(), false), ("third ".into(), false)]
        );
        assert_eq!(
            c.hub.recent.lock().unwrap().last(),
            Some("first second third")
        );
        assert_eq!(c.delivery.counted, ["first", "second", "third"]);
    }

    #[test]
    fn second_tap_while_recognition_is_busy_sends_after_all_pending_text() {
        let (release, wait) = mpsc::channel();
        let inference = Inference::spawn(move |task| {
            let Task::Recognize(job) = task else { panic!() };
            wait.recv().unwrap();
            Completion::Recognized(result(job, "tail"))
        });
        let mut c = Controller::new(hub(), inference, None, Memory::default());
        c.remember("held", "held", 1.0);
        end(&mut c, Some(audio(1.0)), false);
        let at = c.ending.as_ref().unwrap().stopped + Duration::from_millis(200);
        c.tick();
        assert!(c.inference.busy);
        c.command(Cmd::Toggle { at, send: false });
        assert!(c.ending.as_ref().unwrap().enter);
        assert!(c.delivery.inserted.is_empty());
        release.send(()).unwrap();
        settle(&mut c);
        assert_eq!(c.delivery.inserted, [("held tail ".into(), true)]);
        assert!(c.recording.is_none());
        assert!(c.ending.is_none());
        assert!(
            c.send_until.is_none(),
            "a completed double-tap must not leave Enter armed"
        );
    }

    #[test]
    fn cancellation_discards_late_results_and_does_not_poison_the_next_session() {
        let (release, wait) = mpsc::channel();
        let mut wait = Some(wait);
        let inference = Inference::spawn(move |task| {
            let Task::Recognize(job) = task else { panic!() };
            if let Some(wait) = wait.take() {
                wait.recv().unwrap();
            }
            Completion::Recognized(result(job, "fresh"))
        });
        let mut c = Controller::new(hub(), inference, None, Memory::default());
        end(&mut c, Some(audio(1.0)), false);
        c.tick();
        c.command(Cmd::Cancel);
        assert!(c.ending.is_none());
        assert!(matches!(c.hub.get(), State::Done(_, _)));
        release.send(()).unwrap();
        settle(&mut c);
        assert!(c.delivery.inserted.is_empty());
        assert!(c.hub.recent.lock().unwrap().last().is_none());
        assert!(!c.hub.retry_available.load(Ordering::Relaxed));
        end(&mut c, Some(audio(2.0)), false);
        settle(&mut c);
        assert_eq!(c.delivery.inserted, [("fresh ".into(), false)]);
    }

    #[test]
    fn second_tap_after_delivery_sends_once_without_starting_another_recording() {
        let mut c = rig();
        end(&mut c, Some(audio(1.0)), false);
        let at = c.ending.as_ref().unwrap().stopped + Duration::from_millis(200);
        settle(&mut c);
        c.command(Cmd::Toggle { at, send: false });
        assert_eq!(
            c.delivery.inserted,
            [("part1 ".into(), false), (String::new(), true)]
        );
        assert!(c.recording.is_none());
        assert!(c.send_until.is_none());
    }

    #[test]
    fn final_tail_waits_for_the_inflight_chunk_and_is_delivered_in_order() {
        let (release, wait) = mpsc::channel();
        let kinds = Arc::new(Mutex::new(Vec::new()));
        let seen = kinds.clone();
        let mut wait = Some(wait);
        let inference = Inference::spawn(move |task| {
            let Task::Recognize(job) = task else { panic!() };
            seen.lock().unwrap().push(job.kind);
            if let Some(wait) = wait.take() {
                wait.recv().unwrap();
            }
            let text = if job.kind == Kind::Chunk {
                "first chunk"
            } else {
                "complete tail"
            };
            Completion::Recognized(result(job, text))
        });
        let mut c = Controller::new(hub(), inference, None, Memory::default());
        c.start_job(Kind::Chunk, audio(1.0));
        end(&mut c, Some(audio(2.0)), true);
        for _ in 0..10 {
            c.tick();
        }
        assert!(c.delivery.inserted.is_empty());
        release.send(()).unwrap();
        settle(&mut c);
        assert_eq!(*kinds.lock().unwrap(), [Kind::Chunk, Kind::Final]);
        assert_eq!(
            c.delivery.inserted,
            [("first chunk complete tail ".into(), true)]
        );
    }

    #[test]
    fn unavailable_shell_retains_text_and_backs_off_until_recovery() {
        let mut c = rig();
        c.delivery.unavailable = true;
        c.hub.set(State::Recording(Instant::now(), ""));
        c.remember("pending", "pending", 1.0);
        c.flush_live();
        assert_eq!(c.hub.get().wire().1, crate::UNAVAILABLE);
        assert_eq!(c.session.undelivered, "pending");
        c.delivery.unavailable = false;
        c.delivery.focused = true;
        c.flush_live();
        assert!(c.delivery.inserted.is_empty());
        c.next_delivery = Instant::now();
        c.flush_live();
        assert_eq!(c.delivery.inserted, [("pending ".into(), false)]);
        assert_eq!(c.hub.get().wire().1, "");
    }

    #[test]
    fn held_text_is_reported_while_recording_and_cleared_on_delivery() {
        let mut c = rig();
        let since = Instant::now();
        c.hub.set(State::Recording(since, ""));
        c.remember("held", "held", 1.0);
        c.flush_live();
        assert!(matches!(c.hub.get(), State::Recording(s, crate::HELD) if s == since));
        assert_eq!(c.hub.get().wire().1, crate::HELD);
        c.delivery.focused = true;
        c.next_delivery = Instant::now();
        c.flush_live();
        assert!(matches!(c.hub.get(), State::Recording(s, "") if s == since));
        assert_eq!(c.delivery.inserted, [("held ".into(), false)]);
    }

    #[test]
    fn time_limit_copies_the_complete_session_without_sending() {
        let mut c = rig();
        c.delivery.focused = true;
        c.remember("delivered", "delivered", 1.0);
        c.flush_live();
        c.delivery.focused = false;
        c.remember("held", "held", 1.0);
        end(&mut c, None, false);
        c.ending.as_mut().unwrap().auto_paste = false;
        c.finish("");
        assert_eq!(c.delivery.inserted, [("delivered ".into(), false)]);
        assert_eq!(c.delivery.copies, ["delivered held"]);
        assert!(c.session.undelivered.is_empty());
    }

    #[test]
    fn silent_time_limit_does_not_copy_a_previous_session() {
        let mut c = rig();
        c.hub.recent.lock().unwrap().append(None, "old dictation", "old dictation");
        end(&mut c, None, false);
        c.ending.as_mut().unwrap().auto_paste = false;
        c.finish("Nothing heard");
        assert!(c.delivery.inserted.is_empty());
        assert!(c.delivery.copies.is_empty());
    }

    #[test]
    fn shell_cancellation_during_final_delivery_neither_copies_nor_sends() {
        let mut c = rig();
        c.delivery.cancel_paste = true;
        c.remember("held", "held", 1.0);
        end(&mut c, None, true);
        c.finish("");
        assert!(c.delivery.inserted.is_empty());
        assert!(c.delivery.copies.is_empty());
        assert!(c.session.undelivered.is_empty());
        assert!(c.send_until.is_none());
        assert!(matches!(c.hub.get(), State::Done(message, _) if message == "Cancelled"));
    }

    #[test]
    fn failure_retains_only_unrecognized_audio_and_retry_copies_held_text_too() {
        let mut c = rig();
        c.remember("held", "held", 1.0);
        let mut reply = result(job(&c, Kind::Chunk, audio(1.0)), "unused");
        reply.result = Err("backend failed".into());
        end(&mut c, Some(audio(2.0)), true);
        c.accept(reply);
        let failed = c.failed.as_ref().unwrap();
        assert_eq!(failed.audio.len(), 32_000);
        assert_eq!(failed.audio[0], 1.0);
        assert_eq!(failed.audio[16_000], 2.0);
        assert!(c.delivery.inserted.is_empty());
        c.command(Cmd::Retry);
        settle(&mut c);
        assert_eq!(c.delivery.copies, ["held part1 "]);
        assert!(c.delivery.inserted.is_empty());
        assert_eq!(c.delivery.counted, ["held", "part1"]);
        assert_eq!(c.hub.recent.lock().unwrap().last(), Some("held part1"));
        assert!(!c.hub.retry_available.load(Ordering::Relaxed));
    }

    #[test]
    #[ignore = "requires the built native helper, local Parakeet/VAD models and synthetic WAV corpus"]
    fn native_live_audio_matches_complete_recordings() {
        use std::path::PathBuf;
        whisper_rs::install_logging_hooks();
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let vad_path = std::env::var("VOICER_VAD_MODEL").expect("VOICER_VAD_MODEL");
        let corpus = PathBuf::from(std::env::var("VOICER_CLIPS").expect("VOICER_CLIPS"));
        let gpu = std::env::var("VOICER_TEST_GPU").as_deref() == Ok("1");
        let (mut engine, cfg) = if let Ok(model) = std::env::var("VOICER_WHISPER_MODEL") {
            let cfg = Config {
                model,
                gpu,
                language_mode: "auto".into(),
                ..Config::default()
            };
            let mut engine = load(&cfg).unwrap();
            engine.silence.take();
            (engine, cfg)
        } else {
            let model = PathBuf::from(
                std::env::var("VOICER_PARAKEET_MODEL").expect("VOICER_PARAKEET_MODEL"),
            );
            let worker = crate::parakeet::Worker::with_helper(
                &model,
                gpu,
                8,
                root.join("target/release/voicer-parakeet"),
            )
            .unwrap();
            (
                Engine {
                    recognizer: Recognizer::Parakeet(worker),
                    model_id: String::new(),
                    description: String::new(),
                    vad: None,
                    silence: None,
                },
                Config {
                    model: crate::models::PARAKEET.into(),
                    ..Config::default()
                },
            )
        };
        let mut params = WhisperVadContextParams::new();
        params.set_n_threads(1);
        params.set_use_gpu(false);
        let mut vad = WhisperVadContext::new(&vad_path, params).unwrap();
        let mut dict = crate::dict::Dictionary::new();
        let words = |s: &str| {
            s.to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
                .map(str::to_string)
                .collect::<Vec<_>>()
        };
        let mut clips = std::fs::read_dir(corpus)
            .unwrap()
            .filter_map(Result::ok)
            .map(|p| p.path())
            .filter(|p| {
                p.extension().is_some_and(|e| e == "wav")
                    && !p
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .starts_with("phrase-")
            })
            .collect::<Vec<_>>();
        clips.sort();
        assert!(!clips.is_empty());
        let mut references = Vec::new();
        for path in clips {
            let bytes = std::fs::read(&path).unwrap();
            let data = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
            let samples = bytes[data..]
                .chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
                .collect::<Vec<_>>();
            let complete = Audio::prepare(Some(&mut vad), samples.clone());
            let started = Instant::now();
            let full_text = process(
                &mut engine,
                &cfg,
                &mut dict,
                &mut Session::default(),
                &AtomicBool::new(false),
                &complete,
            )
            .unwrap();
            let baseline_ms = started.elapsed().as_millis();
            let text = match full_text {
                Chunk::Text { text, .. } => text,
                Chunk::Skip(_) => String::new(),
            };
            let mut variants = vec![text];
            let noisy_whisper = path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .contains("noisy")
                && matches!(&engine.recognizer, Recognizer::Whisper { .. });
            if noisy_whisper {
                for _ in 0..2 {
                    let again = process(
                        &mut engine,
                        &cfg,
                        &mut dict,
                        &mut Session::default(),
                        &AtomicBool::new(false),
                        &complete,
                    )
                    .unwrap();
                    let again = match again {
                        Chunk::Text { text, .. } => text,
                        Chunk::Skip(_) => String::new(),
                    };
                    if !variants.iter().any(|t| words(t) == words(&again)) {
                        variants.push(again);
                    }
                }
                println!(
                    "SERIAL_VARIANTS {} {}",
                    path.file_name().unwrap().to_string_lossy(),
                    variants.len()
                );
            }
            references.push((path, samples, variants, baseline_ms, noisy_whisper));
        }
        let hub = hub();
        *hub.config.lock().unwrap() = cfg;
        let inference = Inference::start(engine, hub.clone());
        let mut c = Controller::new(hub, inference, Some(vad), Memory::default());
        for (path, samples, expected, baseline_ms, noisy_whisper) in references {
            c.session = Session::default();
            c.metrics = Metrics::default();
            c.epoch += 1;
            let prepared = c.prepare(samples.clone());
            assert_eq!(
                prepared.recognition(),
                samples,
                "recognition must keep the complete input"
            );
            let started = Instant::now();
            end(&mut c, Some(prepared), false);
            let deadline = started + Duration::from_secs(30);
            loop {
                c.tick();
                if !c.inference.busy && c.ending.is_none() {
                    break;
                }
                assert!(Instant::now() < deadline, "native inference timed out");
                std::thread::sleep(Duration::from_millis(1));
            }
            let actual = c
                .delivery
                .inserted
                .pop()
                .map_or_else(String::new, |(t, _)| t);
            let equal = expected.iter().any(|text| words(text) == words(&actual));
            println!(
                "LIVE_CHECK {} baseline_ms={baseline_ms} background_ms={} words_match={equal}",
                path.file_name().unwrap().to_string_lossy(),
                started.elapsed().as_millis()
            );
            if noisy_whisper {
                // The difficult German noise fixture produced three different transcripts in
                // three serial baseline calls. Exact matching cannot establish a regression
                // for these clips. Keep full-input/completeness checks and report the words
                // comparison above; all Parakeet and clean Whisper clips must match exactly.
                assert_eq!(
                    actual.trim().is_empty(),
                    expected.iter().all(|t| t.is_empty())
                );
            } else {
                assert!(
                    equal,
                    "background recognition changed recognized words for {}",
                    path.display()
                );
            }
        }
    }
}
