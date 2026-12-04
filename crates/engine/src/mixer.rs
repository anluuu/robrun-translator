//! What an output device plays: translated voice clips, one soundboard sound and live voice, summed.
//!
//! `MixerCore` holds no device: the output stream's callback renders it each period, and the
//! events it reports are handled on another thread (see `output`).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};

pub type ClipId = u64;

/// Live voice never queues more than this, so clock drift between mic and output cannot build delay.
const LIVE_MAX_S: f32 = 0.03;
/// Live voice starts (and restarts after running dry) once this much is queued, to ride out jitter.
const LIVE_PRIME_S: f32 = 0.01;
const PROGRESS_EVERY_S: f32 = 0.1;

#[derive(Debug, Clone, PartialEq)]
pub enum MixEvent {
    Started(ClipId),
    Finished(ClipId),
    SoundProgress { name: String, played: f32 },
    SoundEnded,
}

struct Clip {
    id: ClipId,
    samples: Vec<f32>,
    pos: usize,
}

struct PlayingSound {
    name: String,
    samples: Arc<Vec<f32>>,
    pos: usize,
    reported: usize,
}

pub struct MixerCore {
    rate: u32,
    volume: f32,
    voice: VecDeque<Clip>,
    sound: Option<PlayingSound>,
    sound_stopped: bool,
}

impl MixerCore {
    pub fn new(rate: u32, volume: f32) -> MixerCore {
        MixerCore { rate, volume, voice: VecDeque::new(), sound: None, sound_stopped: false }
    }

    /// Applies from the next rendered buffer.
    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume;
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Queues a clip (already at the mixer's rate) after the ones waiting.
    pub fn push_voice(&mut self, id: ClipId, samples: Vec<f32>) {
        self.voice.push_back(Clip { id, samples, pos: 0 });
    }

    /// Starts a sound, cutting off the one playing.
    pub fn play_sound(&mut self, name: String, samples: Arc<Vec<f32>>) {
        self.sound = Some(PlayingSound { name, samples, pos: 0, reported: 0 });
        self.sound_stopped = false;
    }

    pub fn stop_sound(&mut self) {
        if self.sound.take().is_some() {
            self.sound_stopped = true;
        }
    }

    /// Forgets everything queued; returns the voice clips that will never finish here.
    pub fn drop_all(&mut self) -> Vec<ClipId> {
        self.sound = None;
        self.voice.drain(..).map(|c| c.id).collect()
    }

    /// Fills `out` (mono) with one period. `live` writes live samples into the front of the
    /// slice it gets and returns how many.
    pub fn render(&mut self, out: &mut [f32], live: &mut impl FnMut(&mut [f32]) -> usize, events: &mut Vec<MixEvent>) {
        let got = live(out).min(out.len());
        out[got..].fill(0.0);

        let mut at = 0;
        while let Some(clip) = self.voice.front_mut() {
            if clip.pos == 0 {
                events.push(MixEvent::Started(clip.id));
            }
            let n = (clip.samples.len() - clip.pos).min(out.len() - at);
            for (o, s) in out[at..at + n].iter_mut().zip(&clip.samples[clip.pos..clip.pos + n]) {
                *o += s;
            }
            clip.pos += n;
            at += n;
            if clip.pos < clip.samples.len() {
                break;
            }
            events.push(MixEvent::Finished(clip.id));
            self.voice.pop_front();
            if at == out.len() {
                break;
            }
        }

        if self.sound_stopped {
            self.sound_stopped = false;
            events.push(MixEvent::SoundEnded);
        }
        if let Some(sound) = self.sound.as_mut() {
            let n = (sound.samples.len() - sound.pos).min(out.len());
            for (o, s) in out[..n].iter_mut().zip(&sound.samples[sound.pos..sound.pos + n]) {
                *o += s;
            }
            sound.pos += n;
            if sound.pos >= sound.samples.len() {
                self.sound = None;
                events.push(MixEvent::SoundEnded);
            } else if sound.pos - sound.reported >= (PROGRESS_EVERY_S * self.rate as f32) as usize {
                sound.reported = sound.pos;
                events.push(MixEvent::SoundProgress {
                    name: sound.name.clone(),
                    played: sound.pos as f32 / sound.samples.len() as f32,
                });
            }
        }

        for o in out.iter_mut() {
            *o = (*o * self.volume).clamp(-1.0, 1.0);
        }
    }
}

/// A short queue of live voice from the mic thread to one output's callback.
pub struct LiveRing;

impl LiveRing {
    pub fn new(rate: u32) -> (LiveProducer, LiveConsumer) {
        let cap = ((LIVE_MAX_S * rate as f32) as usize).max(1);
        let (prod, cons) = HeapRb::<f32>::new(cap).split();
        let prime = ((LIVE_PRIME_S * rate as f32) as usize).min(cap);
        let stats = Arc::new(LiveStats::default());
        (LiveProducer { prod, stats: stats.clone() }, LiveConsumer { cons, prime, primed: false, stats })
    }
}

/// Running totals of live samples queued and played, to measure live latency.
#[derive(Debug, Default)]
pub struct LiveStats {
    pub pushed: AtomicU64,
    pub pulled: AtomicU64,
}

pub struct LiveProducer {
    prod: HeapProd<f32>,
    stats: Arc<LiveStats>,
}

/// The producer end of an output's live ring, shared so each hold of T can feed it in turn.
/// Only the mic callback pushes, so the lock is never contended.
pub type LiveSink = Arc<Mutex<LiveProducer>>;

impl LiveProducer {
    /// Queues what fits; past 30 ms the newest samples are dropped (the consumer side owns the
    /// oldest), which bounds the delay the same way.
    pub fn push(&mut self, samples: &[f32]) {
        let n = self.prod.push_slice(samples);
        self.stats.pushed.fetch_add(n as u64, Ordering::Relaxed);
    }

    pub fn stats(&self) -> Arc<LiveStats> {
        self.stats.clone()
    }
}

pub struct LiveConsumer {
    cons: HeapCons<f32>,
    prime: usize,
    primed: bool,
    stats: Arc<LiveStats>,
}

impl LiveConsumer {
    pub fn queued(&self) -> usize {
        self.cons.occupied_len()
    }

    /// Writes live samples into the front of `out`; returns how many.
    pub fn pull(&mut self, out: &mut [f32]) -> usize {
        if !self.primed {
            if self.cons.occupied_len() < self.prime {
                return 0;
            }
            self.primed = true;
        }
        let n = self.cons.pop_slice(out);
        self.stats.pulled.fetch_add(n as u64, Ordering::Relaxed);
        if n < out.len() {
            self.primed = false;
        }
        n
    }

    /// Everything queued, ignoring the priming threshold.
    #[cfg(test)]
    pub(crate) fn drain_into(&mut self, out: &mut Vec<f32>) {
        out.extend(self.cons.pop_iter());
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    const RATE: u32 = 48_000;

    fn no_live() -> impl FnMut(&mut [f32]) -> usize {
        |_: &mut [f32]| 0
    }

    fn render(core: &mut MixerCore, frames: usize, events: &mut Vec<MixEvent>) -> Vec<f32> {
        let mut out = vec![9.0; frames];
        core.render(&mut out, &mut no_live(), events);
        out
    }

    #[test]
    fn voice_clips_play_in_order_with_start_and_finish_events() {
        let mut core = MixerCore::new(RATE, 1.0);
        core.push_voice(1, vec![0.1; 30]);
        core.push_voice(2, vec![0.2; 30]);
        let mut events = Vec::new();
        let out = render(&mut core, 50, &mut events);
        assert!(out[..30].iter().all(|&v| (v - 0.1).abs() < 1e-6));
        assert!(out[30..50].iter().all(|&v| (v - 0.2).abs() < 1e-6));
        assert_eq!(events, vec![MixEvent::Started(1), MixEvent::Finished(1), MixEvent::Started(2)]);
        events.clear();
        let out = render(&mut core, 20, &mut events);
        assert!(out[..10].iter().all(|&v| (v - 0.2).abs() < 1e-6));
        assert!(out[10..].iter().all(|&v| v == 0.0));
        assert_eq!(events, vec![MixEvent::Finished(2)]);
    }

    #[test]
    fn sound_and_voice_are_summed() {
        let mut core = MixerCore::new(RATE, 0.5);
        core.push_voice(1, vec![0.25; 100]);
        core.play_sound("a".into(), Arc::new(vec![0.5; 100]));
        let out = render(&mut core, 100, &mut Vec::new());
        assert!(out.iter().all(|&v| (v - 0.375).abs() < 1e-6), "{}", out[0]);
    }

    #[test]
    fn live_audio_is_summed_too() {
        let mut core = MixerCore::new(RATE, 1.0);
        core.push_voice(1, vec![0.25; 10]);
        let mut out = vec![0.0; 10];
        core.render(
            &mut out,
            &mut |buf: &mut [f32]| {
                buf[..4].fill(0.5);
                4
            },
            &mut Vec::new(),
        );
        assert!(out[..4].iter().all(|&v| (v - 0.75).abs() < 1e-6));
        assert!(out[4..].iter().all(|&v| (v - 0.25).abs() < 1e-6));
    }

    #[test]
    fn new_sound_replaces_the_playing_one() {
        let mut core = MixerCore::new(RATE, 1.0);
        core.play_sound("a".into(), Arc::new(vec![0.5; 1000]));
        render(&mut core, 100, &mut Vec::new());
        core.play_sound("b".into(), Arc::new(vec![0.25; 1000]));
        let out = render(&mut core, 100, &mut Vec::new());
        assert!(out.iter().all(|&v| (v - 0.25).abs() < 1e-6));
    }

    #[test]
    fn stop_sound_silences_and_reports_ended() {
        let mut core = MixerCore::new(RATE, 1.0);
        core.play_sound("a".into(), Arc::new(vec![0.5; 1000]));
        render(&mut core, 100, &mut Vec::new());
        core.stop_sound();
        let mut events = Vec::new();
        let out = render(&mut core, 100, &mut events);
        assert!(out.iter().all(|&v| v == 0.0));
        assert_eq!(events, vec![MixEvent::SoundEnded]);
    }

    #[test]
    fn sum_is_limited_to_full_scale() {
        let mut core = MixerCore::new(RATE, 1.0);
        core.push_voice(1, vec![0.9; 10]);
        core.play_sound("a".into(), Arc::new(vec![0.9; 10]));
        let out = render(&mut core, 10, &mut Vec::new());
        assert!(out.iter().all(|&v| v == 1.0));
    }

    #[test]
    fn progress_is_reported_about_every_100ms() {
        let mut core = MixerCore::new(RATE, 1.0);
        core.play_sound("a".into(), Arc::new(vec![0.1; RATE as usize]));
        let mut events = Vec::new();
        for _ in 0..110 {
            render(&mut core, RATE as usize / 100, &mut events);
        }
        let progress: Vec<f32> = events
            .iter()
            .filter_map(|e| match e {
                MixEvent::SoundProgress { name, played } => {
                    assert_eq!(name, "a");
                    Some(*played)
                }
                _ => None,
            })
            .collect();
        assert!((9..=11).contains(&progress.len()), "{progress:?}");
        assert!(progress.windows(2).all(|w| w[0] < w[1]), "{progress:?}");
        assert!(*progress.last().unwrap() >= 0.9);
        assert_eq!(events.last(), Some(&MixEvent::SoundEnded));
        assert_eq!(events.iter().filter(|e| **e == MixEvent::SoundEnded).count(), 1);
    }

    #[test]
    fn live_ring_never_holds_more_than_30ms() {
        let (mut prod, mut cons) = LiveRing::new(RATE);
        let block = vec![0.3; RATE as usize / 100];
        let mut pulled = vec![0.0; (RATE as f32 * 0.0099) as usize];
        for _ in 0..200 {
            prod.push(&block);
            assert!(cons.queued() as f32 <= 0.03 * RATE as f32, "{}", cons.queued());
            cons.pull(&mut pulled);
        }
    }

    #[test]
    fn live_ring_waits_for_a_little_audio_before_playing() {
        let (mut prod, mut cons) = LiveRing::new(RATE);
        let mut out = vec![0.0; 240];
        prod.push(&vec![0.3; 200]);
        assert_eq!(cons.pull(&mut out), 0, "plays before 10 ms are queued");
        prod.push(&vec![0.3; 400]);
        assert_eq!(cons.pull(&mut out), 240);
        assert_eq!(cons.pull(&mut out), 240);
        assert_eq!(cons.pull(&mut out), 120);
        prod.push(&vec![0.3; 100]);
        assert_eq!(cons.pull(&mut out), 0, "after running dry it waits again");
    }

    #[test]
    fn live_ring_counts_what_went_through() {
        let (mut prod, mut cons) = LiveRing::new(RATE);
        let stats = prod.stats();
        prod.push(&vec![0.1; 600]);
        prod.push(&vec![0.1; 2000]); // only 840 more fit (30 ms = 1440)
        cons.pull(&mut vec![0.0; 1000]);
        assert_eq!(stats.pushed.load(std::sync::atomic::Ordering::Relaxed), 1440);
        assert_eq!(stats.pulled.load(std::sync::atomic::Ordering::Relaxed), 1000);
    }

    #[test]
    fn drop_all_returns_every_pending_voice_clip() {
        let mut core = MixerCore::new(RATE, 1.0);
        core.push_voice(1, vec![0.1; 100]);
        core.push_voice(2, vec![0.1; 100]);
        core.push_voice(3, vec![0.1; 100]);
        render(&mut core, 150, &mut Vec::new());
        assert_eq!(core.drop_all(), vec![2, 3]);
        assert!(render(&mut core, 50, &mut Vec::new()).iter().all(|&v| v == 0.0));
    }

    #[test]
    fn silence_when_nothing_plays() {
        let mut core = MixerCore::new(RATE, 1.0);
        let mut events = Vec::new();
        assert!(render(&mut core, 64, &mut events).iter().all(|&v| v == 0.0));
        assert!(events.is_empty());
    }
}
