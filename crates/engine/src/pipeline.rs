//! Phrase pipeline: audio → English text → speech chunks on the player, in FIFO order.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::Instant;

use serde::Serialize;

use crate::EngineError;
use crate::asr::{Asr, AsrResult};
use crate::audio_types::Audio;
use crate::effects::EffectChain;
use crate::output::{OnceFn, Player, Route};
use crate::profiles::Profile;
use crate::text::{DiscardReason, discard_reason, split_chunks};
use crate::tts::{Tts, VoiceSpec};

/// What a phrase starts from.
pub enum Input {
    /// Portuguese speech: translated, filtered, then spoken.
    Speech(Audio),
    /// English text spoken as is (the "▶ Ouvir" preview).
    Text(String),
}

pub trait Translator: Send {
    fn translate(&mut self, audio: &Audio) -> Result<AsrResult, EngineError>;
}

/// The glossary hint, changed by the settings screen while running.
pub type SharedHint = Arc<Mutex<Option<String>>>;

/// The hint as it is now (read once per phrase).
pub fn hint_text(hint: &SharedHint) -> Option<String> {
    hint.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

/// Whisper plus the glossary hint.
impl Translator for (Asr, SharedHint) {
    fn translate(&mut self, audio: &Audio) -> Result<AsrResult, EngineError> {
        let hint = hint_text(&self.1);
        self.0.translate(audio, hint.as_deref())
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
    /// Translation off and T held: the mic goes live to the game with the profile's effects.
    Live,
    Translating,
    Speaking { en: String, latency_ms: u64 },
    /// Playing a preview or test on the headset only (nothing goes to the game).
    Previewing { en: String, latency_ms: u64 },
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
    input: Input,
    released_at: Instant,
    /// Snapshot taken at submit: switching profiles mid-phrase never mixes two voices.
    profile: Profile,
    route: Route,
}

pub struct Pipeline {
    tx: mpsc::Sender<Job>,
    cfg: Arc<Mutex<PipelineConfig>>,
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
        let cfg = Arc::new(Mutex::new(cfg));
        let mut worker = Worker { translator, synth, player, cfg: cfg.clone(), notify, pending: pending.clone() };
        let worker = std::thread::Builder::new()
            .name("pipeline".into())
            .spawn(move || {
                for job in rx {
                    worker.run(job);
                }
            })
            .expect("spawn pipeline thread");
        Pipeline { tx, cfg, pending, worker }
    }

    /// New speech limits; a phrase already being processed keeps the old ones.
    pub fn set_config(&self, cfg: PipelineConfig) {
        *self.cfg.lock().unwrap_or_else(|p| p.into_inner()) = cfg;
    }

    pub fn submit(&self, input: Input, released_at: Instant, profile: Profile, route: Route) {
        self.pending.add();
        if self.tx.send(Job { input, released_at, profile, route }).is_err() {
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
    cfg: Arc<Mutex<PipelineConfig>>,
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
        let cfg = *self.cfg.lock().unwrap_or_else(|p| p.into_inner());
        let text = match &job.input {
            Input::Speech(audio) => {
                if audio.duration_s() < cfg.min_speech_s {
                    (self.notify)(Notification::Ignored { reason: DiscardReason::TooShort, en: None });
                    return Ok(false);
                }
                (self.notify)(Notification::Translating);
                let result = self.translator.translate(audio)?;
                if let Some(reason) =
                    discard_reason(&result.text, result.no_speech_prob, cfg.no_speech_threshold)
                {
                    let en = Some(result.text).filter(|t| !t.trim().is_empty());
                    (self.notify)(Notification::Ignored { reason, en });
                    return Ok(false);
                }
                result.text
            }
            Input::Text(text) => text.clone(),
        };
        let chunks = split_chunks(&text);
        let last = chunks.len().saturating_sub(1);
        let mut first = true;
        let spec = VoiceSpec::from(&job.profile);
        // One chain per phrase, carried across its chunks; built at the first clip's rate.
        let mut chain: Option<EffectChain> = None;
        for (i, chunk) in chunks.iter().enumerate() {
            let mut audio = self.synth.synthesize(chunk, &spec)?;
            if audio.samples.is_empty() {
                continue;
            }
            let chain = chain.get_or_insert_with(|| EffectChain::new(&job.profile.effects, audio.rate));
            if !chain.is_identity() {
                chain.process(&mut audio.samples);
                if i == last {
                    audio.samples.extend(chain.tail());
                }
            }
            let on_start: Option<OnceFn> = first.then(|| {
                let notify = self.notify.clone();
                let en = text.clone();
                let released_at = job.released_at;
                let route = job.route;
                Box::new(move || {
                    let latency_ms = released_at.elapsed().as_millis() as u64;
                    notify(match route {
                        Route::Game => Notification::Speaking { en, latency_ms },
                        Route::HeadsetOnly => Notification::Previewing { en, latency_ms },
                    });
                }) as OnceFn
            });
            first = false;
            let on_done: Option<OnceFn> = (i == last).then(|| {
                let pending = self.pending.clone();
                Box::new(move || pending.finish()) as OnceFn
            });
            let handed_off = on_done.is_some();
            self.player.enqueue(audio, job.route, on_start, on_done);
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
    use crate::ProfileBook;
    use crate::profiles::{EffectKind, EffectSetting};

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

    const SYNTH_LEN: usize = 2400;

    /// Each clip's first sample is the index of its text in `texts`.
    struct FakeSynth {
        texts: Shared<Vec<String>>,
        specs: Shared<Vec<VoiceSpec>>,
        fail_first: bool,
    }
    impl Synthesizer for FakeSynth {
        fn synthesize(&mut self, text: &str, spec: &VoiceSpec) -> Result<Audio, EngineError> {
            if std::mem::take(&mut self.fail_first) {
                return Err(EngineError::Model("Kokoro caiu".into()));
            }
            self.specs.lock().unwrap().push(spec.clone());
            let mut texts = self.texts.lock().unwrap();
            texts.push(text.into());
            Ok(Audio { samples: vec![(texts.len() - 1) as f32; SYNTH_LEN], rate: 24_000 })
        }
    }

    #[derive(Debug, Clone, PartialEq)]
    struct Played {
        text: String,
        route: Route,
        len: usize,
    }

    struct FakePlayer {
        texts: Shared<Vec<String>>,
        played: Shared<Vec<Played>>,
    }
    impl Player for FakePlayer {
        fn enqueue(&self, audio: Audio, route: Route, on_start: Option<OnceFn>, on_done: Option<OnceFn>) {
            if let Some(f) = on_start {
                f();
            }
            let text = self.texts.lock().unwrap()[audio.samples[0] as usize].clone();
            self.played.lock().unwrap().push(Played { text, route, len: audio.samples.len() });
            if let Some(f) = on_done {
                f();
            }
        }
    }

    struct Rig {
        pipeline: Pipeline,
        notes: Shared<Vec<Notification>>,
        played: Shared<Vec<Played>>,
        specs: Shared<Vec<VoiceSpec>>,
        calls: Arc<AtomicUsize>,
    }

    impl Rig {
        fn texts(&self) -> Vec<String> {
            self.played.lock().unwrap().iter().map(|p| p.text.clone()).collect()
        }

        /// Speech for the game with the Michael profile, released now.
        fn say(&self, audio: Audio) {
            self.pipeline.submit(Input::Speech(audio), Instant::now(), michael(), Route::Game);
        }
    }

    fn michael() -> Profile {
        ProfileBook::defaults().profiles[0].clone()
    }

    fn rig(script: &[&'static str], fail_first_synth: bool) -> Rig {
        let texts = Shared::default();
        let played = Shared::default();
        let specs = Shared::default();
        let notes: Shared<Vec<Notification>> = Shared::default();
        let calls = Arc::new(AtomicUsize::new(0));
        let n = notes.clone();
        let pipeline = Pipeline::new(
            Box::new(FakeTranslator { script: script.iter().copied().collect(), calls: calls.clone() }),
            Box::new(FakeSynth { texts: texts.clone(), specs: specs.clone(), fail_first: fail_first_synth }),
            Arc::new(FakePlayer { texts, played: played.clone() }),
            PipelineConfig { min_speech_s: 0.4, no_speech_threshold: 0.6 },
            Arc::new(move |note| n.lock().unwrap().push(note)),
        );
        Rig { pipeline, notes, played, specs, calls }
    }

    fn speech(secs: f32) -> Audio {
        Audio { samples: vec![0.1; (16_000.0 * secs) as usize], rate: 16_000 }
    }

    #[test]
    fn config_change_applies_to_the_next_phrase() {
        let r = rig(&["Enemy on the left"], false);
        r.say(speech(0.3));
        r.pipeline.wait_idle();
        assert!(r.texts().is_empty(), "0.3 s is under the 0.4 s minimum");
        r.pipeline.set_config(PipelineConfig { min_speech_s: 0.2, no_speech_threshold: 0.6 });
        r.say(speech(0.3));
        r.pipeline.wait_idle();
        assert_eq!(r.texts(), ["Enemy on the left"]);
    }

    #[test]
    fn shared_hint_is_read_per_phrase() {
        let hint: SharedHint = Arc::new(Mutex::new(Some("Gaming callouts: push".into())));
        assert_eq!(hint_text(&hint).as_deref(), Some("Gaming callouts: push"));
        *hint.lock().unwrap() = None;
        assert_eq!(hint_text(&hint), None);
    }

    #[test]
    fn synth_gets_the_profile_voice() {
        let r = rig(&["Enemy on the left"], false);
        let robot = ProfileBook::defaults().profiles[1].clone();
        r.pipeline.submit(Input::Speech(speech(1.0)), Instant::now(), robot, Route::Game);
        r.pipeline.wait_idle();
        assert_eq!(r.specs.lock().unwrap()[0], VoiceSpec { voice: "am_adam".into(), speed: 1.0, pitch: -4 });
    }

    #[test]
    fn route_reaches_the_player() {
        let r = rig(&["Enemy on the left"], false);
        r.pipeline.submit(Input::Speech(speech(1.0)), Instant::now(), michael(), Route::HeadsetOnly);
        r.pipeline.wait_idle();
        assert_eq!(r.played.lock().unwrap()[0].route, Route::HeadsetOnly);
    }

    #[test]
    fn headset_only_announces_previewing_not_speaking() {
        let r = rig(&["Enemy on the left"], false);
        r.pipeline.submit(Input::Speech(speech(1.0)), Instant::now(), michael(), Route::HeadsetOnly);
        r.pipeline.wait_idle();
        let notes = r.notes.lock().unwrap();
        assert!(notes.iter().any(|n| matches!(n, Notification::Previewing { en, .. } if en == "Enemy on the left")), "{notes:?}");
        assert!(!notes.iter().any(|n| matches!(n, Notification::Speaking { .. })), "{notes:?}");
    }

    /// The final test of the first run shows how long the phrase took, like a real one.
    #[test]
    fn previewing_carries_the_latency_since_release() {
        let r = rig(&["Enemy on the left"], false);
        let released = Instant::now() - Duration::from_millis(300);
        r.pipeline.submit(Input::Speech(speech(1.0)), released, michael(), Route::HeadsetOnly);
        r.pipeline.wait_idle();
        let notes = r.notes.lock().unwrap();
        assert!(notes.iter().any(|n| matches!(n, Notification::Previewing { latency_ms, .. } if *latency_ms >= 300)), "{notes:?}");
    }

    #[test]
    fn text_input_skips_asr() {
        let r = rig(&[], false);
        r.pipeline.submit(Input::Text("Enemy on the left".into()), Instant::now(), michael(), Route::HeadsetOnly);
        r.pipeline.wait_idle();
        assert_eq!(r.calls.load(Ordering::SeqCst), 0);
        assert_eq!(r.texts(), ["Enemy on the left"]);
    }

    #[test]
    fn echo_tail_only_after_the_last_chunk() {
        let r = rig(&["He's low on health, let's push now on the right"], false);
        let mut echo = michael();
        echo.effects = vec![EffectSetting { kind: EffectKind::Echo, intensity: 1.0 }];
        r.pipeline.submit(Input::Speech(speech(1.0)), Instant::now(), echo, Route::Game);
        r.pipeline.wait_idle();
        let played = r.played.lock().unwrap();
        assert_eq!(played.len(), 2);
        assert_eq!(played[0].len, SYNTH_LEN);
        assert!(played[1].len > SYNTH_LEN, "{}", played[1].len);
    }

    #[test]
    fn profile_is_snapshotted_at_submit() {
        let r = rig(&["Enemy on the left"], false);
        let mut active = michael();
        r.pipeline.submit(Input::Speech(speech(1.0)), Instant::now(), active.clone(), Route::Game);
        active.voice = "am_adam".into();
        r.pipeline.wait_idle();
        assert_eq!(r.specs.lock().unwrap()[0].voice, "am_michael");
    }

    #[test]
    fn speaks_chunks_in_order_then_ready() {
        let r = rig(&["He's low on health, let's push now on the right"], false);
        r.say(speech(1.0));
        r.pipeline.wait_idle();
        assert_eq!(r.texts(), ["He's low on health,", "let's push now on the right"]);
        let notes = r.notes.lock().unwrap();
        assert_eq!(notes[0], Notification::Translating);
        assert!(matches!(notes[notes.len() - 2], Notification::Speaking { ref en, .. } if en.starts_with("He's low")));
        assert_eq!(notes[notes.len() - 1], Notification::Ready);
    }

    #[test]
    fn short_audio_is_ignored_without_translating() {
        let r = rig(&["hello there friend"], false);
        r.say(speech(0.2));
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
        r.say(speech(1.0));
        r.say(speech(1.0));
        r.pipeline.wait_idle();
        assert!(r.played.lock().unwrap().is_empty());
        let notes = r.notes.lock().unwrap();
        assert!(notes.iter().any(|n| matches!(n, Notification::Ignored { reason: DiscardReason::Hallucination, .. })));
        assert!(notes.iter().any(|n| matches!(n, Notification::Ignored { reason: DiscardReason::Empty, .. })));
    }

    #[test]
    fn synth_error_reports_and_keeps_working() {
        let r = rig(&["Watch out, two enemies behind the wall", "Reloading, cover me please"], true);
        r.say(speech(1.0));
        r.say(speech(1.0));
        r.pipeline.wait_idle();
        let notes = r.notes.lock().unwrap();
        assert!(notes.iter().any(|n| matches!(n, Notification::Error { message } if message.contains("Kokoro"))));
        assert_eq!(r.texts(), ["Reloading, cover me please"]);
        assert_eq!(notes.last(), Some(&Notification::Ready));
    }

    #[test]
    fn latency_is_measured_from_release() {
        let r = rig(&["Need a medic over here"], false);
        r.pipeline.submit(Input::Speech(speech(1.0)), Instant::now() - Duration::from_millis(300), michael(), Route::Game);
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
    fn live_notification_json() {
        assert_eq!(serde_json::to_string(&Notification::Live).unwrap(), r#"{"state":"Live"}"#);
    }

    #[test]
    fn shutdown_returns() {
        let r = rig(&[], false);
        r.pipeline.shutdown();
    }
}
