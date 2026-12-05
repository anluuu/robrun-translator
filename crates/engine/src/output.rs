//! Playback: the English voice, soundboard sounds and live voice go to the virtual cable (the
//! game hears it) and to the headset. Each device has a mixer its stream renders every period;
//! `MixPlayer` feeds the mixers and runs clip callbacks on its own thread, never the audio one.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use cpal::traits::DeviceTrait;
use cpal::{FromSample, Sample, SampleFormat, SizedSample};

use crate::EngineError;
use crate::audio_types::Audio;
use crate::devices::{StreamGuard, find_device, hold_stream, stream_error_is_fatal};
use crate::mixer::{ClipId, LiveConsumer, LiveRing, LiveSink, MixEvent, MixerCore};
use crate::resample::resample;

/// If a device stops asking for audio for this long, it is treated as gone.
const STALL: Duration = Duration::from_secs(2);
const EVENTS_EVERY: Duration = Duration::from_millis(10);
/// The same complaint (no headset, dead CABLE) is repeated at most this often: once per phrase,
/// not once per chunk.
const WARN_AGAIN_AFTER: Duration = Duration::from_secs(3);
const SOUND_CACHE_MAX: usize = 32;

const NO_HEADSET: &str = "Sem fone configurado: o teste só toca no fone, nada foi para o jogo.";
const HEADSET_GONE: &str = "O fone parou de tocar: o teste não tocou, nada foi para o jogo.";

pub type OnceFn = Box<dyn FnOnce() + Send>;

/// Where a clip goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// The CABLE (teammates hear it) and the headset.
    Game,
    /// Only the headset: previews and tests. Never the CABLE.
    HeadsetOnly,
}

pub trait Player: Send + Sync {
    fn enqueue(&self, audio: Audio, route: Route, on_start: Option<OnceFn>, on_done: Option<OnceFn>);
}

/// One output as `MixPlayer` sees it: a device stream, or a fake in tests.
pub trait OutputSide: Send + Sync {
    fn name(&self) -> &str;
    fn rate(&self) -> u32;
    fn with_core(&self, f: &mut dyn FnMut(&mut MixerCore));
    /// False once the stream reported a fatal error or stopped asking for audio.
    fn alive(&self) -> bool;
    fn take_events(&self) -> Vec<MixEvent>;
}

struct Shared {
    core: Mutex<MixerCore>,
    events: Mutex<Vec<MixEvent>>,
    failed: AtomicBool,
    last_render_ms: AtomicU64,
    epoch: Instant,
}

/// A persistent output stream that renders a `MixerCore`; silence when nothing plays.
pub struct MixerOutput {
    name: String,
    rate: u32,
    shared: Arc<Shared>,
    live: LiveSink,
    _stream: StreamGuard,
}

impl MixerOutput {
    pub fn open(device: &str, volume: f32) -> Result<MixerOutput, EngineError> {
        let name = device.to_string();
        let (stream, (rate, shared, live)) = hold_stream(move || {
            let device = find_device(&name, true)?;
            let config = device
                .default_output_config()
                .map_err(|e| EngineError::Device(format!("saída {name}: {e}")))?;
            let rate = config.sample_rate();
            let shared = Arc::new(Shared {
                core: Mutex::new(MixerCore::new(rate, volume)),
                events: Mutex::new(Vec::with_capacity(64)),
                failed: AtomicBool::new(false),
                last_render_ms: AtomicU64::new(0),
                epoch: Instant::now(),
            });
            let (prod, cons) = LiveRing::new(rate);
            let channels = config.channels() as usize;
            let cfg = config.config();
            let s = shared.clone();
            let stream = match config.sample_format() {
                SampleFormat::F32 => output_stream::<f32>(&device, &cfg, channels, cons, s),
                SampleFormat::I16 => output_stream::<i16>(&device, &cfg, channels, cons, s),
                SampleFormat::I32 => output_stream::<i32>(&device, &cfg, channels, cons, s),
                other => return Err(EngineError::Device(format!("saída {name}: formato {other} não suportado"))),
            }
            .map_err(|e| EngineError::Device(format!("saída {name}: {e}")))?;
            Ok((stream, (rate, shared, Arc::new(Mutex::new(prod)))))
        })?;
        Ok(MixerOutput { name: device.to_string(), rate, shared, live, _stream: stream })
    }

    /// Where live voice for this output goes.
    pub fn live_sink(&self) -> LiveSink {
        self.live.clone()
    }
}

/// 0.3 s of 440 Hz on `device` alone, on a stream of its own (the first-run headset check).
/// Waits until it has played (at most 2 s); never touches the engine's outputs.
pub fn test_beep(device: &str, volume: f32) -> Result<(), EngineError> {
    let out = MixerOutput::open(device, volume)?;
    let rate = out.rate() as f32;
    let tone: Vec<f32> =
        (0..(rate * 0.3) as usize).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / rate).sin() * 0.5).collect();
    let tone = Arc::new(tone);
    out.with_core(&mut |core| core.play_sound("beep".into(), tone.clone()));
    let started = Instant::now();
    while !out.take_events().contains(&MixEvent::SoundEnded) && started.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

impl OutputSide for MixerOutput {
    fn name(&self) -> &str {
        &self.name
    }

    fn rate(&self) -> u32 {
        self.rate
    }

    fn with_core(&self, f: &mut dyn FnMut(&mut MixerCore)) {
        f(&mut self.shared.core.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn alive(&self) -> bool {
        let now = self.shared.epoch.elapsed().as_millis() as u64;
        let last = self.shared.last_render_ms.load(Ordering::Relaxed);
        !self.shared.failed.load(Ordering::Relaxed) && now.saturating_sub(last) < STALL.as_millis() as u64
    }

    fn take_events(&self) -> Vec<MixEvent> {
        std::mem::take(&mut *self.shared.events.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

fn output_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    mut live: LiveConsumer,
    shared: Arc<Shared>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample + FromSample<f32>,
{
    let mut mono: Vec<f32> = Vec::new();
    let mut pending: Vec<MixEvent> = Vec::with_capacity(64);
    let errors = shared.clone();
    device.build_output_stream::<T, _, _>(
        *config,
        move |data: &mut [T], _| {
            let frames = data.len() / channels.max(1);
            mono.resize(frames, 0.0);
            shared.last_render_ms.store(shared.epoch.elapsed().as_millis() as u64, Ordering::Relaxed);
            // Never wait on the audio thread: if the player holds the mixer this instant, one
            // period of silence is better than a glitch for everything else on the PC.
            match shared.core.try_lock() {
                Ok(mut core) => core.render(&mut mono, &mut |buf: &mut [f32]| live.pull(buf), &mut pending),
                Err(_) => mono.fill(0.0),
            }
            if !pending.is_empty() {
                if let Ok(mut queue) = shared.events.try_lock() {
                    queue.append(&mut pending);
                }
            }
            for (frame, &s) in data.chunks_exact_mut(channels.max(1)).zip(mono.iter()) {
                frame.fill(s.to_sample::<T>());
            }
        },
        move |e| {
            eprintln!("saída de áudio: {e}");
            if stream_error_is_fatal(e.kind()) {
                errors.failed.store(true, Ordering::Relaxed);
            }
        },
        None,
    )
}

/// What the soundboard is playing, for the window.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct SoundState {
    pub playing: Option<String>,
    /// 0..1
    pub progress: f32,
}

struct Side {
    out: Arc<dyn OutputSide>,
    headset: bool,
    dead: bool,
}

struct Pending {
    on_start: Option<OnceFn>,
    on_done: Option<OnceFn>,
    sides: usize,
    route: Route,
}

/// Work to do once the state lock is released, so a callback may call back into the player.
enum Act {
    Call(OnceFn),
    Warn(String),
    Sound(SoundState),
}

struct State {
    sides: Vec<Side>,
    clips: HashMap<ClipId, Pending>,
    next_id: ClipId,
    /// The output whose progress the window follows for the current sound.
    sound_reporter: Option<usize>,
    /// (source pointer, rate) → (source kept alive so the pointer stays unique, resampled copy).
    sound_cache: HashMap<(usize, u32), (Arc<Vec<f32>>, Arc<Vec<f32>>)>,
    warned: HashMap<&'static str, Instant>,
}

impl State {
    fn throttled_warn(&mut self, key: &'static str, message: String, acts: &mut Vec<Act>) {
        let now = Instant::now();
        if self.warned.get(key).is_some_and(|t| now.duration_since(*t) < WARN_AGAIN_AFTER) {
            return;
        }
        self.warned.insert(key, now);
        acts.push(Act::Warn(message));
    }

    /// Marks a side gone: its queued clips count as finished there, and it is never used again.
    fn kill(&mut self, i: usize, preview_hint: bool, acts: &mut Vec<Act>) {
        let dropped = self.stop_side(i, acts);
        let name = self.sides[i].out.name().to_string();
        let preview = preview_hint
            || dropped.iter().any(|id| self.clips.get(id).is_some_and(|c| c.route == Route::HeadsetOnly));
        let message = if !self.sides[i].headset {
            format!("CABLE falhou: {name} parou de tocar.")
        } else if preview {
            format!("Fone falhou: {name} parou de tocar; nada foi para o jogo.")
        } else {
            format!("Fone falhou: {name} parou de tocar. Seguindo só no CABLE.")
        };
        if !self.sides[i].headset {
            self.warned.insert("cable", Instant::now());
        }
        // The warning goes out before the phrases finish: whoever waits for a phrase to end
        // (the window going back to "pronto") already has the reason.
        acts.push(Act::Warn(message));
        self.finish_side(i, dropped, acts);
    }

    /// Marks a side as never used again and empties it; returns the clips it was still holding.
    fn stop_side(&mut self, i: usize, acts: &mut Vec<Act>) -> Vec<ClipId> {
        // Events it reported before stopping still count (a clip that finished there is finished).
        self.handle_events(i, acts);
        self.sides[i].dead = true;
        let mut dropped = Vec::new();
        self.sides[i].out.with_core(&mut |core| dropped = core.drop_all());
        dropped
    }

    /// The clips a stopped side was holding count as finished there; its sound ends.
    fn finish_side(&mut self, i: usize, dropped: Vec<ClipId>, acts: &mut Vec<Act>) {
        for id in dropped {
            self.side_finished(id, acts);
        }
        if self.sound_reporter == Some(i) {
            self.sound_reporter = None;
            acts.push(Act::Sound(SoundState { playing: None, progress: 0.0 }));
        }
    }

    /// Swaps every output: the old ones finish like a dead side, without a warning.
    fn replace(&mut self, sides: Vec<Side>, acts: &mut Vec<Act>) {
        for i in 0..self.sides.len() {
            if !self.sides[i].dead {
                let dropped = self.stop_side(i, acts);
                self.finish_side(i, dropped, acts);
            }
        }
        self.sides = sides;
        self.sound_reporter = None;
        self.warned.clear();
    }

    fn started(&mut self, id: ClipId, acts: &mut Vec<Act>) {
        if let Some(f) = self.clips.get_mut(&id).and_then(|c| c.on_start.take()) {
            acts.push(Act::Call(f));
        }
    }

    fn side_finished(&mut self, id: ClipId, acts: &mut Vec<Act>) {
        let Some(clip) = self.clips.get_mut(&id) else { return };
        clip.sides = clip.sides.saturating_sub(1);
        if clip.sides > 0 {
            return;
        }
        let clip = self.clips.remove(&id).expect("present");
        acts.extend(clip.on_start.map(Act::Call));
        acts.extend(clip.on_done.map(Act::Call));
    }

    /// The live sides a route plays on, noticing dead ones and warning as needed.
    fn targets(&mut self, route: Route, acts: &mut Vec<Act>) -> Vec<usize> {
        let mut headset_died_now = false;
        for i in 0..self.sides.len() {
            if !self.sides[i].dead && !self.sides[i].out.alive() {
                let preview = route == Route::HeadsetOnly && self.sides[i].headset;
                headset_died_now |= self.sides[i].headset;
                self.kill(i, preview, acts);
            }
        }
        let wanted = |s: &Side| match route {
            Route::Game => true,
            Route::HeadsetOnly => s.headset,
        };
        let targets: Vec<usize> = (0..self.sides.len()).filter(|&i| wanted(&self.sides[i]) && !self.sides[i].dead).collect();
        match route {
            Route::HeadsetOnly if targets.is_empty() && !headset_died_now => {
                let configured = self.sides.iter().any(|s| s.headset);
                let text = if configured { HEADSET_GONE } else { NO_HEADSET };
                self.throttled_warn("headset", text.to_string(), acts);
            }
            Route::Game if self.sides[0].dead => {
                let name = self.sides[0].out.name().to_string();
                self.throttled_warn("cable", format!("CABLE falhou: {name} parou de tocar."), acts);
            }
            _ => {}
        }
        targets
    }

    /// The copy of a sound at `side_rate`, if it is the source itself or already resampled.
    fn cached_sound(&self, samples: &Arc<Vec<f32>>, rate: u32, side_rate: u32) -> Option<Arc<Vec<f32>>> {
        if rate == side_rate {
            return Some(samples.clone());
        }
        self.sound_cache.get(&(Arc::as_ptr(samples) as usize, side_rate)).map(|(_, r)| r.clone())
    }

    fn cache_sound(&mut self, samples: &Arc<Vec<f32>>, side_rate: u32, resampled: Arc<Vec<f32>>) {
        if self.sound_cache.len() >= SOUND_CACHE_MAX {
            self.sound_cache.clear();
        }
        self.sound_cache.insert((Arc::as_ptr(samples) as usize, side_rate), (samples.clone(), resampled));
    }

    fn handle_events(&mut self, i: usize, acts: &mut Vec<Act>) {
        for event in self.sides[i].out.take_events() {
            match event {
                MixEvent::Started(id) => self.started(id, acts),
                MixEvent::Finished(id) => self.side_finished(id, acts),
                MixEvent::SoundProgress { name, played } if self.sound_reporter == Some(i) => {
                    acts.push(Act::Sound(SoundState { playing: Some(name), progress: played }));
                }
                MixEvent::SoundEnded if self.sound_reporter == Some(i) => {
                    self.sound_reporter = None;
                    acts.push(Act::Sound(SoundState { playing: None, progress: 0.0 }));
                }
                _ => {}
            }
        }
    }

    fn poll(&mut self, acts: &mut Vec<Act>) {
        for i in 0..self.sides.len() {
            if self.sides[i].dead {
                continue;
            }
            self.handle_events(i, acts);
            if !self.sides[i].out.alive() {
                self.kill(i, false, acts);
            }
        }
    }
}

struct Inner {
    state: Mutex<State>,
    warn: Box<dyn Fn(String) + Send + Sync>,
    on_sound: Box<dyn Fn(SoundState) + Send + Sync>,
}

impl Inner {
    fn with_state(&self, f: impl FnOnce(&mut State, &mut Vec<Act>)) {
        let mut acts = Vec::new();
        f(&mut self.state.lock().unwrap_or_else(|e| e.into_inner()), &mut acts);
        for act in acts {
            match act {
                Act::Call(f) => f(),
                Act::Warn(m) => (self.warn)(m),
                Act::Sound(s) => (self.on_sound)(s),
            }
        }
    }
}

/// The CABLE first, then the headset if there is one.
fn new_sides(cable: Arc<dyn OutputSide>, headset: Option<Arc<dyn OutputSide>>) -> Vec<Side> {
    let mut sides = vec![Side { out: cable, headset: false, dead: false }];
    sides.extend(headset.map(|out| Side { out, headset: true, dead: false }));
    sides
}

/// Feeds the CABLE and headset mixers: phrases (FIFO), soundboard sounds (one at a time).
pub struct MixPlayer {
    inner: Arc<Inner>,
}

impl MixPlayer {
    pub fn new(
        cable: Arc<dyn OutputSide>,
        headset: Option<Arc<dyn OutputSide>>,
        warn: impl Fn(String) + Send + Sync + 'static,
        on_sound: impl Fn(SoundState) + Send + Sync + 'static,
    ) -> MixPlayer {
        let inner = Arc::new(Inner {
            state: Mutex::new(State {
                sides: new_sides(cable, headset),
                clips: HashMap::new(),
                next_id: 1,
                sound_reporter: None,
                sound_cache: HashMap::new(),
                warned: HashMap::new(),
            }),
            warn: Box::new(warn),
            on_sound: Box::new(on_sound),
        });
        let weak: Weak<Inner> = Arc::downgrade(&inner);
        std::thread::Builder::new()
            .name("player-events".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(EVENTS_EVERY);
                    let Some(inner) = weak.upgrade() else { break };
                    inner.with_state(|state, acts| state.poll(acts));
                }
            })
            .expect("spawn player events thread");
        MixPlayer { inner }
    }

    /// Resamples a sound for every output now (it can take tens of ms for 30 s of audio), so
    /// playing it later is instant. The state lock is not held while resampling, so phrases,
    /// events and other callers never wait on it.
    pub fn prepare_sound(&self, samples: &Arc<Vec<f32>>, rate: u32) {
        let missing: Vec<u32> = {
            let state = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            let mut rates: Vec<u32> = state.sides.iter().map(|s| s.out.rate()).collect();
            rates.sort_unstable();
            rates.dedup();
            rates.into_iter().filter(|&r| state.cached_sound(samples, rate, r).is_none()).collect()
        };
        for side_rate in missing {
            let resampled = Arc::new(resample(&Audio { samples: samples.to_vec(), rate }, side_rate).samples);
            self.inner.with_state(|state, _| state.cache_sound(samples, side_rate, resampled));
        }
    }

    /// Plays a sound, cutting off whatever sound is playing anywhere.
    pub fn play_sound(&self, name: &str, samples: Arc<Vec<f32>>, rate: u32, route: Route) {
        self.prepare_sound(&samples, rate);
        self.inner.with_state(|state, acts| {
            let targets = state.targets(route, acts);
            for side in state.sides.iter().filter(|s| !s.dead) {
                side.out.with_core(&mut |core| core.stop_sound());
            }
            state.sound_reporter = targets.first().copied();
            for &i in &targets {
                let side_rate = state.sides[i].out.rate();
                // Only missing if the cache was just cleared by another sound: rare, and still correct.
                let resampled = state.cached_sound(&samples, rate, side_rate).unwrap_or_else(|| {
                    Arc::new(resample(&Audio { samples: samples.to_vec(), rate }, side_rate).samples)
                });
                state.sides[i].out.with_core(&mut |core| core.play_sound(name.to_string(), resampled.clone()));
            }
            if !targets.is_empty() {
                acts.push(Act::Sound(SoundState { playing: Some(name.to_string()), progress: 0.0 }));
            }
        });
    }

    pub fn stop_sound(&self) {
        self.inner.with_state(|state, _| {
            for side in state.sides.iter().filter(|s| !s.dead) {
                side.out.with_core(&mut |core| core.stop_sound());
            }
        });
    }

    /// Plays on new outputs from now on (a device change). What the old ones still held
    /// counts as finished, so no phrase waits forever; a sound playing there stops.
    pub fn replace_outputs(&self, cable: Arc<dyn OutputSide>, headset: Option<Arc<dyn OutputSide>>) {
        self.inner.with_state(|state, acts| state.replace(new_sides(cable, headset), acts));
    }

    /// New volumes for the CABLE and the headset, from the next rendered buffer.
    pub fn set_volumes(&self, cable: f32, headset: f32) {
        self.inner.with_state(|state, _| {
            for side in state.sides.iter().filter(|s| !s.dead) {
                let volume = if side.headset { headset } else { cable };
                side.out.with_core(&mut |core| core.set_volume(volume));
            }
        });
    }
}

impl Player for MixPlayer {
    fn enqueue(&self, audio: Audio, route: Route, on_start: Option<OnceFn>, on_done: Option<OnceFn>) {
        self.inner.with_state(|state, acts| {
            let targets = state.targets(route, acts);
            if targets.is_empty() {
                acts.extend(on_start.map(Act::Call));
                acts.extend(on_done.map(Act::Call));
                return;
            }
            let id = state.next_id;
            state.next_id += 1;
            state.clips.insert(id, Pending { on_start, on_done, sides: targets.len(), route });
            for i in targets {
                let out = &state.sides[i].out;
                let mut samples = Some(resample(&audio, out.rate()).samples);
                out.with_core(&mut |core| core.push_voice(id, samples.take().unwrap_or_default()));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::*;
    use crate::mixer::{MixEvent, MixerCore};

    type Log = Arc<Mutex<Vec<String>>>;

    /// Headset only: never opens the CABLE (the game could be listening).
    #[test]
    #[ignore = "audio"]
    fn beep_on_headset() {
        use crate::devices::{default_device_names, list_devices, resolve_all};
        use crate::{DataDir, Settings};
        let s = Settings::load(&DataDir::resolve().settings_file()).unwrap();
        let (def_in, def_out) = default_device_names();
        let d = resolve_all(&s, &list_devices(), def_in.as_deref(), def_out.as_deref()).unwrap();
        let headset = d.headset.unwrap();
        assert_ne!(headset, d.cable);
        assert!(!headset.to_uppercase().contains("CABLE"), "{headset}");
        let out = MixerOutput::open(&headset, 0.3).unwrap();
        let rate = 48_000;
        let beep: Vec<f32> = (0..(rate as f32 * 0.3) as usize)
            .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.5)
            .collect();
        let resampled = resample(&Audio { samples: beep, rate }, out.rate()).samples;
        let started = std::time::Instant::now();
        out.with_core(&mut |core| core.play_sound("beep".into(), Arc::new(resampled.clone())));
        while !out.take_events().contains(&MixEvent::SoundEnded) {
            assert!(started.elapsed() < Duration::from_secs(2), "beep never ended");
            assert!(out.alive());
            std::thread::sleep(Duration::from_millis(5));
        }
        let took = started.elapsed();
        assert!(took >= Duration::from_millis(200), "{took:?}");
    }

    struct FakeSide {
        core: Mutex<MixerCore>,
        alive: AtomicBool,
        events: Mutex<Vec<MixEvent>>,
    }

    impl FakeSide {
        fn new(rate: u32) -> Arc<FakeSide> {
            Arc::new(FakeSide {
                core: Mutex::new(MixerCore::new(rate, 1.0)),
                alive: AtomicBool::new(true),
                events: Mutex::new(Vec::new()),
            })
        }

        fn render(&self, frames: usize) -> Vec<f32> {
            let mut out = vec![0.0; frames];
            let mut events = Vec::new();
            self.core.lock().unwrap().render(&mut out, &mut |_: &mut [f32]| 0, &mut events);
            self.events.lock().unwrap().extend(events);
            out
        }

        fn kill(&self) {
            self.alive.store(false, Ordering::Relaxed);
        }
    }

    impl OutputSide for FakeSide {
        fn name(&self) -> &str {
            "fake"
        }
        fn rate(&self) -> u32 {
            self.core.lock().unwrap().rate()
        }
        fn with_core(&self, f: &mut dyn FnMut(&mut MixerCore)) {
            f(&mut self.core.lock().unwrap())
        }
        fn alive(&self) -> bool {
            self.alive.load(Ordering::Relaxed)
        }
        fn take_events(&self) -> Vec<MixEvent> {
            std::mem::take(&mut *self.events.lock().unwrap())
        }
    }

    fn side(s: &Arc<FakeSide>) -> Arc<dyn OutputSide> {
        s.clone()
    }

    fn player(cable: &Arc<FakeSide>, headset: Option<&Arc<FakeSide>>, warnings: &Log) -> MixPlayer {
        let w = warnings.clone();
        MixPlayer::new(side(cable), headset.map(side), move |m| w.lock().unwrap().push(m), |_| {})
    }

    /// Enqueues clip `i` (4 samples of value `i` at 24 kHz) and returns a receiver for its on_done.
    fn enqueue(player: &MixPlayer, log: &Log, i: usize, route: Route) -> mpsc::Receiver<()> {
        let (tx, rx) = mpsc::channel();
        let (l1, l2) = (log.clone(), log.clone());
        player.enqueue(
            Audio { samples: vec![i as f32 / 10.0; 4], rate: 24_000 },
            route,
            Some(Box::new(move || l1.lock().unwrap().push(format!("start {i}")))),
            Some(Box::new(move || {
                l2.lock().unwrap().push(format!("done {i}"));
                tx.send(()).unwrap();
            })),
        );
        rx
    }

    fn wait(rx: &mpsc::Receiver<()>) {
        rx.recv_timeout(Duration::from_secs(5)).expect("on_done not called");
    }

    fn not_yet(rx: &mpsc::Receiver<()>) {
        assert!(rx.recv_timeout(Duration::from_millis(150)).is_err(), "on_done called too early");
    }

    /// Samples up to the last one that is not silent.
    fn heard(out: &[f32]) -> usize {
        out.iter().rposition(|v| v.abs() > 1e-3).map_or(0, |i| i + 1)
    }

    #[test]
    fn plays_in_order_and_calls_callbacks() {
        let (log, warnings) = (Log::default(), Log::default());
        let cable = FakeSide::new(24_000);
        let p = player(&cable, None, &warnings);
        let _first = enqueue(&p, &log, 1, Route::Game);
        let second = enqueue(&p, &log, 2, Route::Game);
        let out = cable.render(10);
        assert_eq!(out, [0.1, 0.1, 0.1, 0.1, 0.2, 0.2, 0.2, 0.2, 0.0, 0.0]);
        wait(&second);
        assert_eq!(*log.lock().unwrap(), ["start 1", "done 1", "start 2", "done 2"]);
        assert!(warnings.lock().unwrap().is_empty());
    }

    #[test]
    fn plays_on_both_outputs() {
        let (log, warnings) = (Log::default(), Log::default());
        let (cable, headset) = (FakeSide::new(24_000), FakeSide::new(24_000));
        let p = player(&cable, Some(&headset), &warnings);
        let done = enqueue(&p, &log, 1, Route::Game);
        assert_eq!(heard(&cable.render(8)), 4);
        not_yet(&done);
        assert_eq!(heard(&headset.render(8)), 4);
        wait(&done);
        assert_eq!(*log.lock().unwrap(), ["start 1", "done 1"]);
    }

    #[test]
    fn headset_only_never_touches_the_cable() {
        let (log, warnings) = (Log::default(), Log::default());
        let (cable, headset) = (FakeSide::new(24_000), FakeSide::new(24_000));
        let p = player(&cable, Some(&headset), &warnings);
        let done = enqueue(&p, &log, 1, Route::HeadsetOnly);
        assert_eq!(heard(&headset.render(8)), 4);
        wait(&done);
        assert_eq!(heard(&cable.render(8)), 0);
        assert!(cable.take_events().is_empty());
    }

    #[test]
    fn headset_only_without_headset_warns_and_finishes() {
        let (log, warnings) = (Log::default(), Log::default());
        let cable = FakeSide::new(24_000);
        let p = player(&cable, None, &warnings);
        let a = enqueue(&p, &log, 1, Route::HeadsetOnly);
        let b = enqueue(&p, &log, 2, Route::HeadsetOnly);
        wait(&a);
        wait(&b);
        assert_eq!(*log.lock().unwrap(), ["start 1", "done 1", "start 2", "done 2"]);
        assert_eq!(heard(&cable.render(8)), 0);
        let warnings = warnings.lock().unwrap();
        assert_eq!(warnings.len(), 1, "one warning per phrase, not per chunk: {warnings:?}");
        assert!(warnings[0].starts_with("Sem fone"), "{warnings:?}");
    }

    #[test]
    fn headset_failure_keeps_cable_and_warns_once() {
        let (log, warnings) = (Log::default(), Log::default());
        let (cable, headset) = (FakeSide::new(24_000), FakeSide::new(24_000));
        headset.kill();
        let p = player(&cable, Some(&headset), &warnings);
        let a = enqueue(&p, &log, 1, Route::Game);
        let b = enqueue(&p, &log, 2, Route::Game);
        assert_eq!(heard(&cable.render(10)), 8);
        wait(&a);
        wait(&b);
        let c = enqueue(&p, &log, 3, Route::Game);
        cable.render(10);
        wait(&c);
        let warnings = warnings.lock().unwrap();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].starts_with("Fone falhou") && warnings[0].contains("CABLE"), "{warnings:?}");
    }

    #[test]
    fn set_volumes_scales_the_next_render() {
        let warnings = Log::default();
        let (cable, headset) = (FakeSide::new(24_000), FakeSide::new(24_000));
        let p = player(&cable, Some(&headset), &warnings);
        p.set_volumes(0.5, 0.25);
        p.enqueue(Audio { samples: vec![0.8; 4], rate: 24_000 }, Route::Game, None, None);
        assert!((cable.render(4)[0] - 0.4).abs() < 1e-6);
        assert!((headset.render(4)[0] - 0.2).abs() < 1e-6);
    }

    #[test]
    fn headset_failure_during_a_preview_says_nothing_went_to_the_game() {
        let (log, warnings) = (Log::default(), Log::default());
        let (cable, headset) = (FakeSide::new(24_000), FakeSide::new(24_000));
        let p = player(&cable, Some(&headset), &warnings);
        let done = enqueue(&p, &log, 1, Route::HeadsetOnly);
        headset.kill();
        wait(&done);
        let warnings = warnings.lock().unwrap();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].starts_with("Fone falhou") && warnings[0].contains("nada foi para o jogo"), "{warnings:?}");
    }

    #[test]
    fn cable_failure_warns_and_still_finishes() {
        let (log, warnings) = (Log::default(), Log::default());
        let cable = FakeSide::new(24_000);
        cable.kill();
        let p = player(&cable, None, &warnings);
        wait(&enqueue(&p, &log, 1, Route::Game));
        assert_eq!(*log.lock().unwrap(), ["start 1", "done 1"]);
        let warnings = warnings.lock().unwrap();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].starts_with("CABLE falhou"), "{warnings:?}");
    }

    /// A side killed before the events thread read its last events must still count its
    /// finished clips, or on_done never fires and the window never returns to "pronto".
    #[test]
    fn side_killed_with_unread_events_still_finishes_the_phrase() {
        let (log, warnings) = (Log::default(), Log::default());
        let (cable, headset) = (FakeSide::new(24_000), FakeSide::new(24_000));
        let p = player(&cable, Some(&headset), &warnings);
        let done = enqueue(&p, &log, 1, Route::Game);
        // Holding the state lock keeps the events thread from polling in between.
        p.inner.with_state(|state, acts| {
            cable.render(8);
            headset.render(8);
            state.kill(1, false, acts);
        });
        wait(&done);
    }

    #[test]
    fn stalled_side_finishes_its_phrases() {
        let (log, warnings) = (Log::default(), Log::default());
        let cable = FakeSide::new(24_000);
        let p = player(&cable, None, &warnings);
        let done = enqueue(&p, &log, 1, Route::Game);
        not_yet(&done);
        cable.kill();
        wait(&done);
        assert!(warnings.lock().unwrap()[0].starts_with("CABLE falhou"));
    }

    #[test]
    fn resampled_once_per_side() {
        let warnings = Log::default();
        let (cable, headset) = (FakeSide::new(48_000), FakeSide::new(24_000));
        let p = player(&cable, Some(&headset), &warnings);
        p.enqueue(Audio { samples: vec![0.5; 2400], rate: 24_000 }, Route::Game, None, None);
        let on_cable = heard(&cable.render(6000));
        let on_headset = heard(&headset.render(6000));
        assert!((on_cable as i64 - 4800).abs() <= 48, "{on_cable}");
        assert_eq!(on_headset, 2400);
    }

    #[test]
    fn sound_at_44k1_keeps_its_duration_on_48k() {
        let warnings = Log::default();
        let cable = FakeSide::new(48_000);
        let p = player(&cable, None, &warnings);
        p.play_sound("a", Arc::new(vec![0.5; 44_100]), 44_100, Route::Game);
        let n = heard(&cable.render(50_000));
        assert!((n as i64 - 48_000).abs() <= 480, "{n}");
    }

    #[test]
    fn prepared_sound_is_resampled_once_per_output_rate() {
        let warnings = Log::default();
        let (cable, headset) = (FakeSide::new(48_000), FakeSide::new(48_000));
        let p = player(&cable, Some(&headset), &warnings);
        let sound = Arc::new(vec![0.5; 4_410]);
        p.prepare_sound(&sound, 44_100);
        assert_eq!(p.inner.state.lock().unwrap().sound_cache.len(), 1, "one entry for the one rate in use");
        p.play_sound("a", sound.clone(), 44_100, Route::Game);
        assert_eq!(p.inner.state.lock().unwrap().sound_cache.len(), 1);
        assert!((heard(&cable.render(6_000)) as i64 - 4_800).abs() <= 48);
    }

    #[test]
    fn sound_and_phrase_play_together() {
        let warnings = Log::default();
        let cable = FakeSide::new(24_000);
        let p = player(&cable, None, &warnings);
        p.play_sound("a", Arc::new(vec![0.25; 100]), 24_000, Route::Game);
        p.enqueue(Audio { samples: vec![0.25; 100], rate: 24_000 }, Route::Game, None, None);
        let out = cable.render(100);
        assert!(out.iter().all(|v| (v - 0.5).abs() < 1e-6), "{:?}", &out[..4]);
    }

    #[test]
    fn sound_preview_stays_off_the_cable() {
        let warnings = Log::default();
        let (cable, headset) = (FakeSide::new(24_000), FakeSide::new(24_000));
        let p = player(&cable, Some(&headset), &warnings);
        p.play_sound("a", Arc::new(vec![0.25; 100]), 24_000, Route::HeadsetOnly);
        assert_eq!(heard(&cable.render(100)), 0);
        assert_eq!(heard(&headset.render(100)), 100);
    }

    #[test]
    fn sound_state_reports_playing_progress_and_end() {
        let warnings = Log::default();
        let states = Arc::new(Mutex::new(Vec::<SoundState>::new()));
        let s = states.clone();
        let cable = FakeSide::new(24_000);
        let w = warnings.clone();
        let p = MixPlayer::new(side(&cable), None, move |m| w.lock().unwrap().push(m), move |st| s.lock().unwrap().push(st));
        p.play_sound("Buzina", Arc::new(vec![0.25; 24_000]), 24_000, Route::Game);
        for _ in 0..100 {
            cable.render(240);
        }
        std::thread::sleep(Duration::from_millis(200));
        let states = states.lock().unwrap();
        assert_eq!(states.first().unwrap().playing.as_deref(), Some("Buzina"));
        assert!(states.iter().any(|s| s.progress >= 0.5 && s.playing.is_some()), "{states:?}");
        assert_eq!(states.last().unwrap().playing, None);
    }

    #[test]
    fn replacing_outputs_finishes_what_was_playing() {
        let (log, warnings) = (Log::default(), Log::default());
        let (cable, headset) = (FakeSide::new(24_000), FakeSide::new(24_000));
        let p = player(&cable, Some(&headset), &warnings);
        let done = enqueue(&p, &log, 1, Route::Game);
        let (new_cable, new_headset) = (FakeSide::new(24_000), FakeSide::new(24_000));
        p.replace_outputs(side(&new_cable), Some(side(&new_headset)));
        wait(&done);
        assert!(warnings.lock().unwrap().is_empty(), "{:?}", warnings.lock().unwrap());
        assert_eq!(heard(&cable.render(8)), 0, "the old CABLE lost its queue");
        let next = enqueue(&p, &log, 2, Route::Game);
        assert_eq!(heard(&new_cable.render(8)), 4);
        assert_eq!(heard(&new_headset.render(8)), 4);
        wait(&next);
        assert_eq!(heard(&headset.render(8)), 0, "the old headset gets nothing new");
    }

    #[test]
    fn replacing_outputs_stops_the_sound_and_tells_the_window() {
        let warnings = Log::default();
        let states = Arc::new(Mutex::new(Vec::<SoundState>::new()));
        let s = states.clone();
        let cable = FakeSide::new(24_000);
        let w = warnings.clone();
        let p = MixPlayer::new(side(&cable), None, move |m| w.lock().unwrap().push(m), move |st| s.lock().unwrap().push(st));
        p.play_sound("Buzina", Arc::new(vec![0.25; 24_000]), 24_000, Route::Game);
        let new_cable = FakeSide::new(24_000);
        p.replace_outputs(side(&new_cable), None);
        assert_eq!(states.lock().unwrap().last().unwrap().playing, None);
        assert_eq!(heard(&cable.render(100)), 0);
        assert_eq!(heard(&new_cable.render(100)), 0, "the sound does not move to the new CABLE");
        assert!(warnings.lock().unwrap().is_empty());
    }

    #[test]
    fn replacing_with_no_headset_plays_game_clips_on_the_cable_only() {
        let (log, warnings) = (Log::default(), Log::default());
        let (cable, headset) = (FakeSide::new(24_000), FakeSide::new(24_000));
        let p = player(&cable, Some(&headset), &warnings);
        let new_cable = FakeSide::new(24_000);
        p.replace_outputs(side(&new_cable), None);
        let done = enqueue(&p, &log, 1, Route::Game);
        assert_eq!(heard(&new_cable.render(8)), 4);
        wait(&done);
        assert_eq!(heard(&headset.render(8)), 0);
        assert!(warnings.lock().unwrap().is_empty());
    }

    #[test]
    fn stop_sound_silences_every_output() {
        let warnings = Log::default();
        let (cable, headset) = (FakeSide::new(24_000), FakeSide::new(24_000));
        let p = player(&cable, Some(&headset), &warnings);
        p.play_sound("a", Arc::new(vec![0.25; 1000]), 24_000, Route::Game);
        p.stop_sound();
        assert_eq!(heard(&cable.render(100)), 0);
        assert_eq!(heard(&headset.render(100)), 0);
    }
}
