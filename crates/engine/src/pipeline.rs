//! Phrase pipeline: audio → English text → speech chunks on the player, in FIFO order.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::Instant;

use serde::Serialize;

use crate::EngineError;
use crate::asr::{Asr, AsrResult};
use crate::audio_types::Audio;
use crate::output::{OnceFn, Player};
use crate::text::{DiscardReason, discard_reason, split_chunks};
use crate::tts::{Tts, VoiceSpec};

pub trait Translator: Send {
    fn translate(&mut self, audio: &Audio) -> Result<AsrResult, EngineError>;
}

/// Whisper plus the glossary hint.
impl Translator for (Asr, Option<String>) {
    fn translate(&mut self, audio: &Audio) -> Result<AsrResult, EngineError> {
        self.0.translate(audio, self.1.as_deref())
    }
}

pub trait Synthesizer: Send {
    fn synthesize(&mut self, text: &str, spec: &VoiceSpec) -> Result<Audio, EngineError>;
}

impl Synthesizer for Tts {
    fn synthesize(&mut self, text: &str, spec: &VoiceSpec) -> Result<Audio, EngineError> {
        Tts::synthesize(self, text, spec)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state")]
pub enum Notification {
    Ready,
    Recording,
    Translating,
    Speaking { en: String, latency_ms: u64 },
    Ignored { reason: DiscardReason, en: Option<String> },
    Error { message: String },
    /// Something degraded but the voice still reaches the game (e.g. the headset is gone).
    Warning { message: String },
}

#[derive(Debug, Clone, Copy)]
pub struct PipelineConfig {
    pub min_speech_s: f32,
    pub no_speech_threshold: f32,
}

type Notify = Arc<dyn Fn(Notification) + Send + Sync>;

/// Phrases submitted and not finished yet (a phrase finishes when its last chunk has played).
struct Pending {
    count: Mutex<usize>,
    idle: Condvar,
    notify: Notify,
}

impl Pending {
    fn add(&self) {
        *self.count.lock().unwrap_or_else(|p| p.into_inner()) += 1;
    }

    fn finish(&self) {
        let mut count = self.count.lock().unwrap_or_else(|p| p.into_inner());
        *count = count.saturating_sub(1);
        if *count == 0 {
            (self.notify)(Notification::Ready);
            self.idle.notify_all();
        }
    }
}

struct Job {
    audio: Audio,
    released_at: Instant,
}

pub struct Pipeline {
    tx: mpsc::Sender<Job>,
    pending: Arc<Pending>,
    worker: JoinHandle<()>,
}

impl Pipeline {
    pub fn new(
        translator: Box<dyn Translator>,
        synth: Box<dyn Synthesizer>,
        player: Arc<dyn Player>,
        cfg: PipelineConfig,
        notify: Notify,
    ) -> Pipeline {
        let pending = Arc::new(Pending { count: Mutex::new(0), idle: Condvar::new(), notify: notify.clone() });
        let (tx, rx) = mpsc::channel::<Job>();
        let mut worker = Worker { translator, synth, player, cfg, notify, pending: pending.clone() };
        let worker = std::thread::Builder::new()
            .name("pipeline".into())
            .spawn(move || {
                for job in rx {
                    worker.run(job);
                }
            })
            .expect("spawn pipeline thread");
        Pipeline { tx, pending, worker }
    }

    pub fn submit(&self, audio: Audio, released_at: Instant) {
        self.pending.add();
        if self.tx.send(Job { audio, released_at }).is_err() {
            self.pending.finish();
        }
    }

    /// Blocks until every submitted phrase has finished playing (or was dropped).
    pub fn wait_idle(&self) {
        let mut count = self.pending.count.lock().unwrap_or_else(|p| p.into_inner());
        while *count > 0 {
            count = self.pending.idle.wait(count).unwrap_or_else(|p| p.into_inner());
        }
    }

    /// Stops taking phrases and waits for the worker to finish the queued ones.
    pub fn shutdown(self) {
        drop(self.tx);
        let _ = self.worker.join();
    }
}

struct Worker {
    translator: Box<dyn Translator>,
    synth: Box<dyn Synthesizer>,
    player: Arc<dyn Player>,
    cfg: PipelineConfig,
    notify: Notify,
    pending: Arc<Pending>,
}

impl Worker {
    /// Never lets an error or a panic kill the worker; the phrase always finishes.
    fn run(&mut self, job: Job) {
        let outcome = catch_unwind(AssertUnwindSafe(|| self.process(&job)));
        let handed_off = match outcome {
            Ok(Ok(handed_off)) => handed_off,
            Ok(Err(e)) => {
                (self.notify)(Notification::Error { message: e.to_string() });
                false
            }
            Err(_) => {
                (self.notify)(Notification::Error { message: "erro interno no tradutor".into() });
                false
            }
        };
        if !handed_off {
            self.pending.finish();
        }
    }

    /// Ok(true) when the last chunk's `on_done` will finish the phrase.
    fn process(&mut self, job: &Job) -> Result<bool, EngineError> {
        if job.audio.duration_s() < self.cfg.min_speech_s {
            (self.notify)(Notification::Ignored { reason: DiscardReason::TooShort, en: None });
            return Ok(false);
        }
        (self.notify)(Notification::Translating);
        let result = self.translator.translate(&job.audio)?;
        if let Some(reason) = discard_reason(&result.text, result.no_speech_prob, self.cfg.no_speech_threshold) {
            let en = Some(result.text).filter(|t| !t.trim().is_empty());
            (self.notify)(Notification::Ignored { reason, en });
            return Ok(false);
        }
        let chunks = split_chunks(&result.text);
        let last = chunks.len().saturating_sub(1);
        let mut first = true;
        let spec = VoiceSpec::from(crate::ProfileBook::defaults().active_profile());
        for (i, chunk) in chunks.iter().enumerate() {
            let audio = self.synth.synthesize(chunk, &spec)?;
            if audio.samples.is_empty() {
                continue;
            }
            let on_start: Option<OnceFn> = first.then(|| {
                let notify = self.notify.clone();
                let en = result.text.clone();
                let released_at = job.released_at;
                Box::new(move || {
                    let latency_ms = released_at.elapsed().as_millis() as u64;
                    notify(Notification::Speaking { en, latency_ms });
                }) as OnceFn
            });
            first = false;
            let on_done: Option<OnceFn> = (i == last).then(|| {
                let pending = self.pending.clone();
                Box::new(move || pending.finish()) as OnceFn
            });
            let handed_off = on_done.is_some();
            self.player.enqueue(audio, on_start, on_done);
            if handed_off {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use super::*;

    type Shared<T> = Arc<Mutex<T>>;

    struct FakeTranslator {
        script: VecDeque<&'static str>,
        calls: Arc<AtomicUsize>,
    }
    impl Translator for FakeTranslator {
        fn translate(&mut self, _: &Audio) -> Result<AsrResult, EngineError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let text = self.script.pop_front().unwrap_or("");
            Ok(AsrResult { text: text.into(), no_speech_prob: 0.0 })
        }
    }

    /// Each clip's first sample is the index of its text in `texts`.
    struct FakeSynth {
        texts: Shared<Vec<String>>,
        fail_first: bool,
    }
    impl Synthesizer for FakeSynth {
        fn synthesize(&mut self, text: &str, _: &VoiceSpec) -> Result<Audio, EngineError> {
            if std::mem::take(&mut self.fail_first) {
                return Err(EngineError::Model("Kokoro caiu".into()));
            }
            let mut texts = self.texts.lock().unwrap();
            texts.push(text.into());
            Ok(Audio { samples: vec![(texts.len() - 1) as f32; 2400], rate: 24_000 })
        }
    }

    struct FakePlayer {
        texts: Shared<Vec<String>>,
        played: Shared<Vec<String>>,
    }
    impl Player for FakePlayer {
        fn enqueue(&self, audio: Audio, on_start: Option<OnceFn>, on_done: Option<OnceFn>) {
            if let Some(f) = on_start {
                f();
            }
            let text = self.texts.lock().unwrap()[audio.samples[0] as usize].clone();
            self.played.lock().unwrap().push(text);
            if let Some(f) = on_done {
                f();
            }
        }
    }

    struct Rig {
        pipeline: Pipeline,
        notes: Shared<Vec<Notification>>,
        played: Shared<Vec<String>>,
        calls: Arc<AtomicUsize>,
    }

    fn rig(script: &[&'static str], fail_first_synth: bool) -> Rig {
        let texts = Shared::default();
        let played = Shared::default();
        let notes: Shared<Vec<Notification>> = Shared::default();
        let calls = Arc::new(AtomicUsize::new(0));
        let n = notes.clone();
        let pipeline = Pipeline::new(
            Box::new(FakeTranslator { script: script.iter().copied().collect(), calls: calls.clone() }),
            Box::new(FakeSynth { texts: texts.clone(), fail_first: fail_first_synth }),
            Arc::new(FakePlayer { texts, played: played.clone() }),
            PipelineConfig { min_speech_s: 0.4, no_speech_threshold: 0.6 },
            Arc::new(move |note| n.lock().unwrap().push(note)),
        );
        Rig { pipeline, notes, played, calls }
    }

    fn speech(secs: f32) -> Audio {
        Audio { samples: vec![0.1; (16_000.0 * secs) as usize], rate: 16_000 }
    }

    #[test]
    fn speaks_chunks_in_order_then_ready() {
        let r = rig(&["He's low on health, let's push now on the right"], false);
        r.pipeline.submit(speech(1.0), Instant::now());
        r.pipeline.wait_idle();
        assert_eq!(*r.played.lock().unwrap(), ["He's low on health,", "let's push now on the right"]);
        let notes = r.notes.lock().unwrap();
        assert_eq!(notes[0], Notification::Translating);
        assert!(matches!(notes[notes.len() - 2], Notification::Speaking { ref en, .. } if en.starts_with("He's low")));
        assert_eq!(notes[notes.len() - 1], Notification::Ready);
    }

    #[test]
    fn short_audio_is_ignored_without_translating() {
        let r = rig(&["hello there friend"], false);
        r.pipeline.submit(speech(0.2), Instant::now());
        r.pipeline.wait_idle();
        assert_eq!(r.calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            *r.notes.lock().unwrap(),
            [Notification::Ignored { reason: DiscardReason::TooShort, en: None }, Notification::Ready]
        );
    }

    #[test]
    fn hallucination_and_silence_never_reach_the_player() {
        let r = rig(&["Thanks for watching!", ""], false);
        r.pipeline.submit(speech(1.0), Instant::now());
        r.pipeline.submit(speech(1.0), Instant::now());
        r.pipeline.wait_idle();
        assert!(r.played.lock().unwrap().is_empty());
        let notes = r.notes.lock().unwrap();
        assert!(notes.iter().any(|n| matches!(n, Notification::Ignored { reason: DiscardReason::Hallucination, .. })));
        assert!(notes.iter().any(|n| matches!(n, Notification::Ignored { reason: DiscardReason::Empty, .. })));
    }

    #[test]
    fn synth_error_reports_and_keeps_working() {
        let r = rig(&["Watch out, two enemies behind the wall", "Reloading, cover me please"], true);
        r.pipeline.submit(speech(1.0), Instant::now());
        r.pipeline.submit(speech(1.0), Instant::now());
        r.pipeline.wait_idle();
        let notes = r.notes.lock().unwrap();
        assert!(notes.iter().any(|n| matches!(n, Notification::Error { message } if message.contains("Kokoro"))));
        assert_eq!(*r.played.lock().unwrap(), ["Reloading, cover me please"]);
        assert_eq!(notes.last(), Some(&Notification::Ready));
    }

    #[test]
    fn latency_is_measured_from_release() {
        let r = rig(&["Need a medic over here"], false);
        r.pipeline.submit(speech(1.0), Instant::now() - Duration::from_millis(300));
        r.pipeline.wait_idle();
        let notes = r.notes.lock().unwrap();
        let latency = notes.iter().find_map(|n| match n {
            Notification::Speaking { latency_ms, .. } => Some(*latency_ms),
            _ => None,
        });
        assert!(latency.unwrap() >= 300, "{latency:?}");
    }

    #[test]
    fn notification_json_is_tagged_by_state() {
        let json = serde_json::to_string(&Notification::Speaking { en: "hi".into(), latency_ms: 5 }).unwrap();
        assert_eq!(json, r#"{"state":"Speaking","en":"hi","latency_ms":5}"#);
    }

    #[test]
    fn shutdown_returns() {
        let r = rig(&[], false);
        r.pipeline.shutdown();
    }
}
