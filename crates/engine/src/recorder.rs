//! Mic capture: the input stream stays open; the talk key only starts and stops keeping samples.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use cpal::traits::DeviceTrait;
use cpal::{FromSample, SampleFormat, SizedSample};

use crate::EngineError;
use crate::asr::ASR_RATE;
use crate::audio_types::Audio;
use crate::devices::{StreamGuard, find_device, hold_stream, stream_error_is_fatal};
use crate::live::LiveChain;
use crate::resample::resample;

/// Who a take belongs to. Takes never mix: the talk key's audio goes to the game, a voice
/// test's only to the headset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TakeOwner {
    TalkKey,
    VoiceTest,
}

/// Mono samples kept between `start_for` and the stop, up to `max_s` seconds.
pub struct RecordBuffer {
    rate: u32,
    max_samples: usize,
    /// The limit the next take will use (`set_max_s` never cuts a running take).
    next_max_samples: usize,
    samples: Vec<f32>,
    /// Some while recording.
    owner: Option<TakeOwner>,
    /// Ticket of the stop waiting for the release tail; a new press by the same owner cancels it.
    pending_stop: Option<u64>,
    last_ticket: u64,
    /// Takes cut short because another owner started during their tail, by ticket.
    handed_off: Vec<(u64, Vec<f32>)>,
    /// The input stream reported an error; the mic is gone until restart.
    failure: Option<String>,
    level: f32,
}

impl RecordBuffer {
    pub fn new(rate: u32, max_s: f32) -> RecordBuffer {
        let max_samples = (rate as f32 * max_s.max(0.0)) as usize;
        RecordBuffer {
            rate,
            max_samples,
            next_max_samples: max_samples,
            samples: Vec::new(),
            owner: None,
            pending_stop: None,
            last_ticket: 0,
            handed_off: Vec::new(),
            failure: None,
            level: 0.0,
        }
    }

    /// Starts a take for `owner`. During the release tail, the same owner continues its take
    /// and another owner hands it off (it ends now, still going to its own route). While
    /// another owner is holding, the start is refused (false).
    pub fn start_for(&mut self, owner: TakeOwner) -> bool {
        match (self.owner, self.pending_stop) {
            (Some(current), Some(_)) if current == owner => {
                self.pending_stop = None;
                return true;
            }
            (Some(_), Some(ticket)) => {
                let samples = std::mem::take(&mut self.samples);
                self.handed_off.push((ticket, samples));
            }
            (Some(current), None) => return current == owner,
            (None, _) => {}
        }
        self.samples.clear();
        self.max_samples = self.next_max_samples;
        self.owner = Some(owner);
        self.pending_stop = None;
        true
    }

    /// The longest take from the next one on; a take already running keeps its limit.
    pub fn set_max_s(&mut self, max_s: f32) {
        self.next_max_samples = (self.rate as f32 * max_s.max(0.0)) as usize;
    }

    /// Released: keep recording until `finish_stop` is called with the returned ticket.
    /// None if `owner` is not the one recording.
    pub fn request_stop_for(&mut self, owner: TakeOwner) -> Option<u64> {
        if self.owner != Some(owner) || self.pending_stop.is_some() {
            return None;
        }
        self.last_ticket += 1;
        self.pending_stop = Some(self.last_ticket);
        Some(self.last_ticket)
    }

    /// None if the same owner pressed again meanwhile (the take goes on).
    pub fn finish_stop(&mut self, ticket: u64) -> Option<Result<Audio, EngineError>> {
        let samples = if let Some(i) = self.handed_off.iter().position(|(t, _)| *t == ticket) {
            self.handed_off.swap_remove(i).1
        } else if self.pending_stop == Some(ticket) {
            self.pending_stop = None;
            self.owner = None;
            std::mem::take(&mut self.samples)
        } else {
            return None;
        };
        let audio = Audio { samples, rate: self.rate };
        Some(match &self.failure {
            Some(why) => Err(EngineError::Device(format!(
                "o microfone parou ({why}); confira se está conectado e reinicie o tradutor"
            ))),
            None => Ok(audio),
        })
    }

    pub fn fail(&mut self, why: String) {
        self.failure = Some(why);
    }

    /// Peak of the last block from the mic (0..=1), recording or not: the first-run meter.
    pub fn level(&self) -> f32 {
        self.level
    }

    pub fn push(&mut self, interleaved: &[f32], channels: usize) {
        self.level = interleaved.iter().fold(0.0f32, |peak, s| peak.max(s.abs())).min(1.0);
        if self.owner.is_none() || channels == 0 {
            return;
        }
        let room = self.max_samples.saturating_sub(self.samples.len());
        let frames = interleaved.chunks_exact(channels).take(room);
        self.samples.extend(frames.map(|f| f.iter().sum::<f32>() / channels as f32));
    }

    pub fn take(&mut self) -> Audio {
        self.owner = None;
        self.pending_stop = None;
        Audio { samples: std::mem::take(&mut self.samples), rate: self.rate }
    }
}

fn lock(buf: &Mutex<RecordBuffer>) -> MutexGuard<'_, RecordBuffer> {
    buf.lock().unwrap_or_else(|p| p.into_inner())
}

type LiveSlot = Arc<Mutex<Option<LiveChain>>>;

/// Feeds the live chain, if any, and drops it once its fade-out ended. Never waits: if the key
/// thread holds the slot this instant, the block is skipped.
fn feed_live(slot: &Mutex<Option<LiveChain>>, mono: &[f32]) {
    let Ok(mut live) = slot.try_lock() else { return };
    if let Some(chain) = live.as_mut() {
        chain.feed(mono);
        if chain.finished() {
            *live = None;
        }
    }
}

pub struct Recorder {
    buf: Arc<Mutex<RecordBuffer>>,
    live: LiveSlot,
    rate: u32,
    _stream: StreamGuard,
}

impl Recorder {
    /// Opens `device` (an exact name from `devices::resolve_device`) and keeps it open.
    pub fn open(device: &str, max_s: f32) -> Result<Recorder, EngineError> {
        let name = device.to_string();
        let live: LiveSlot = Arc::new(Mutex::new(None));
        let slot = live.clone();
        let (stream, (buf, rate)) = hold_stream(move || {
            let device = find_device(&name, false)?;
            let config = device
                .default_input_config()
                .map_err(|e| EngineError::Device(format!("microfone {name}: {e}")))?;
            let rate = config.sample_rate();
            let buf = Arc::new(Mutex::new(RecordBuffer::new(rate, max_s)));
            let channels = config.channels() as usize;
            let cfg = config.config();
            let stream = match config.sample_format() {
                SampleFormat::F32 => input_stream::<f32>(&device, &cfg, channels, buf.clone(), slot),
                SampleFormat::I16 => input_stream::<i16>(&device, &cfg, channels, buf.clone(), slot),
                SampleFormat::I32 => input_stream::<i32>(&device, &cfg, channels, buf.clone(), slot),
                other => return Err(EngineError::Device(format!("microfone {name}: formato {other} não suportado"))),
            }
            .map_err(|e| EngineError::Device(format!("microfone {name}: {e}")))?;
            Ok((stream, (buf, rate)))
        })?;
        Ok(Recorder { buf, live, rate, _stream: stream })
    }

    /// The mic's sample rate (what a `LiveChain` takes in).
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Peak of the last block from the mic (0..=1).
    pub fn level(&self) -> f32 {
        self.buf.lock().unwrap_or_else(|e| e.into_inner()).level()
    }

    /// Starts (Some) or cuts (None) live voice. Prefer `release_live` to end it with a fade.
    pub fn set_live(&self, chain: Option<LiveChain>) {
        *self.live.lock().unwrap_or_else(|e| e.into_inner()) = chain;
    }

    /// Fades live voice out; the chain is dropped once silent.
    pub fn release_live(&self) {
        if let Some(chain) = self.live.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            chain.release();
        }
    }

    /// See `RecordBuffer::set_max_s`.
    pub fn set_max_s(&self, max_s: f32) {
        lock(&self.buf).set_max_s(max_s);
    }

    /// False if another owner is recording (see `RecordBuffer::start_for`).
    pub fn start(&self, owner: TakeOwner) -> bool {
        lock(&self.buf).start_for(owner)
    }

    /// Keeps recording for `tail` (the end of the last word), then delivers 16 kHz audio,
    /// or the mic error. Delivers nothing if the same owner presses again within the tail.
    /// False (and nothing delivered) if `owner` is not the one recording.
    pub fn stop_after(
        &self,
        owner: TakeOwner,
        tail: Duration,
        deliver: impl FnOnce(Result<Audio, EngineError>) + Send + 'static,
    ) -> bool {
        let buf = self.buf.clone();
        let Some(ticket) = lock(&buf).request_stop_for(owner) else {
            return false;
        };
        std::thread::spawn(move || {
            std::thread::sleep(tail);
            let finished = lock(&buf).finish_stop(ticket);
            if let Some(result) = finished {
                deliver(result.map(|audio| resample(&audio, ASR_RATE)));
            }
        });
        true
    }
}

fn input_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    buf: Arc<Mutex<RecordBuffer>>,
    live: LiveSlot,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let mut scratch: Vec<f32> = Vec::new();
    let mut mono: Vec<f32> = Vec::new();
    let on_error = buf.clone();
    let channels = channels.max(1);
    device.build_input_stream::<T, _, _>(
        *config,
        move |data: &[T], _| {
            scratch.clear();
            scratch.extend(data.iter().map(|&s| s.to_sample::<f32>()));
            lock(&buf).push(&scratch, channels);
            mono.clear();
            mono.extend(scratch.chunks_exact(channels).map(|f| f.iter().sum::<f32>() / channels as f32));
            feed_live(&live, &mono);
        },
        move |e| {
            if stream_error_is_fatal(e.kind()) {
                lock(&on_error).fail(e.to_string());
            }
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_follows_the_last_block() {
        let mut b = RecordBuffer::new(48_000, 1.0);
        b.push(&[0.1, -0.5], 1);
        assert_eq!(b.level(), 0.5);
        b.push(&[0.2], 1);
        assert_eq!(b.level(), 0.2);
    }

    #[test]
    fn buffer_ignores_audio_before_start_and_caps_length() {
        let mut b = RecordBuffer::new(48_000, 1.0);
        b.push(&[0.5; 960], 2);
        b.start_for(TakeOwner::TalkKey);
        b.push(&vec![0.2; 2 * 60_000], 2);
        let a = b.take();
        assert_eq!(a.rate, 48_000);
        assert_eq!(a.samples.len(), 48_000);
        assert!((a.samples[0] - 0.2).abs() < 1e-6);
    }

    #[test]
    fn max_s_change_keeps_the_running_take() {
        let mut b = RecordBuffer::new(1_000, 1.0);
        b.start_for(TakeOwner::TalkKey);
        b.set_max_s(0.5);
        b.push(&[0.1; 2_000], 1);
        assert_eq!(b.take().samples.len(), 1_000, "the take that was running keeps 1 s");
        b.start_for(TakeOwner::TalkKey);
        b.push(&[0.1; 2_000], 1);
        assert_eq!(b.take().samples.len(), 500, "the next take uses 0.5 s");
    }

    #[test]
    fn downmixes_by_averaging_channels() {
        let mut b = RecordBuffer::new(48_000, 1.0);
        b.start_for(TakeOwner::TalkKey);
        b.push(&[1.0, 0.0, 0.5, 0.5], 2);
        assert_eq!(b.take().samples, vec![0.5, 0.5]);
    }

    #[test]
    fn take_stops_and_start_clears() {
        let mut b = RecordBuffer::new(16_000, 1.0);
        b.start_for(TakeOwner::TalkKey);
        b.push(&[0.1; 10], 1);
        assert_eq!(b.take().samples.len(), 10);
        b.push(&[0.1; 10], 1);
        assert!(b.take().samples.is_empty());
        b.start_for(TakeOwner::TalkKey);
        b.push(&[0.3; 4], 1);
        assert_eq!(b.take().samples, vec![0.3; 4]);
    }

    fn finished(b: &mut RecordBuffer, ticket: u64) -> Option<Result<Audio, EngineError>> {
        b.finish_stop(ticket)
    }

    #[test]
    fn tail_after_release_is_kept() {
        let mut b = RecordBuffer::new(16_000, 1.0);
        b.start_for(TakeOwner::TalkKey);
        b.push(&[0.1; 4], 1);
        let t = b.request_stop_for(TakeOwner::TalkKey).unwrap();
        b.push(&[0.2; 2], 1); // end of the last word
        assert_eq!(finished(&mut b, t).unwrap().unwrap().samples.len(), 6);
    }

    #[test]
    fn repress_during_tail_continues_the_same_take() {
        let mut b = RecordBuffer::new(16_000, 1.0);
        b.start_for(TakeOwner::TalkKey);
        b.push(&[0.1; 4], 1);
        let first = b.request_stop_for(TakeOwner::TalkKey).unwrap();
        b.start_for(TakeOwner::TalkKey); // T pressed again before the tail ended
        b.push(&[0.2; 2], 1);
        assert!(finished(&mut b, first).is_none(), "the first stop must not cut the new hold");
        b.push(&[0.3; 3], 1);
        let second = b.request_stop_for(TakeOwner::TalkKey).unwrap();
        let audio = finished(&mut b, second).unwrap().unwrap();
        assert_eq!(audio.samples.len(), 9);
    }

    #[test]
    fn other_owner_during_tail_hands_off_the_first_take() {
        let mut b = RecordBuffer::new(16_000, 1.0);
        assert!(b.start_for(TakeOwner::VoiceTest));
        b.push(&[0.1; 4], 1);
        let test = b.request_stop_for(TakeOwner::VoiceTest).unwrap();
        assert!(b.start_for(TakeOwner::TalkKey)); // T pressed within the test's tail
        b.push(&[0.2; 2], 1);
        let test_audio = finished(&mut b, test).unwrap().unwrap();
        assert_eq!(test_audio.samples, vec![0.1; 4], "the test take must stay the test's");
        let talk = b.request_stop_for(TakeOwner::TalkKey).unwrap();
        assert_eq!(finished(&mut b, talk).unwrap().unwrap().samples, vec![0.2; 2]);
    }

    #[test]
    fn start_while_another_owner_holds_is_refused() {
        let mut b = RecordBuffer::new(16_000, 1.0);
        assert!(b.start_for(TakeOwner::TalkKey));
        b.push(&[0.3; 3], 1);
        assert!(!b.start_for(TakeOwner::VoiceTest), "T is held: the test must not take over");
        assert!(b.request_stop_for(TakeOwner::VoiceTest).is_none());
        b.push(&[0.3; 1], 1);
        let talk = b.request_stop_for(TakeOwner::TalkKey).unwrap();
        assert_eq!(finished(&mut b, talk).unwrap().unwrap().samples.len(), 4);
    }

    #[test]
    fn live_slot_feeds_until_the_fade_ends_then_empties() {
        use crate::ProfileBook;
        use crate::live::LiveChain;
        use crate::mixer::LiveRing;
        let (prod, _cons) = LiveRing::new(48_000);
        let michael = ProfileBook::defaults().profiles.remove(0);
        let slot = Mutex::new(Some(LiveChain::new(48_000, 48_000, &michael, Arc::new(Mutex::new(prod)), None)));
        feed_live(&slot, &[0.5; 480]);
        assert!(slot.lock().unwrap().is_some());
        slot.lock().unwrap().as_mut().unwrap().release();
        for _ in 0..4 {
            feed_live(&slot, &[0.5; 480]);
        }
        assert!(slot.lock().unwrap().is_none(), "a finished chain must be dropped");
        feed_live(&slot, &[0.5; 480]); // nothing to feed: no panic
    }

    #[test]
    fn mic_failure_is_an_error_not_empty_audio() {
        let mut b = RecordBuffer::new(16_000, 1.0);
        b.fail("dispositivo removido".into());
        b.start_for(TakeOwner::TalkKey);
        let t = b.request_stop_for(TakeOwner::TalkKey).unwrap();
        let e = finished(&mut b, t).unwrap().unwrap_err();
        assert!(e.to_string().contains("microfone"), "{e}");
        assert!(e.to_string().contains("dispositivo removido"), "{e}");
    }
}
