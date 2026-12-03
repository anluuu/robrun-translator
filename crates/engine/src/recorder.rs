//! Mic capture: the input stream stays open; the talk key only starts and stops keeping samples.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use cpal::traits::DeviceTrait;
use cpal::{FromSample, SampleFormat, SizedSample};

use crate::EngineError;
use crate::asr::ASR_RATE;
use crate::audio_types::Audio;
use crate::devices::{StreamGuard, find_device, hold_stream};
use crate::resample::resample;

/// Mono samples kept between `start` and `take`, up to `max_s` seconds.
pub struct RecordBuffer {
    rate: u32,
    max_samples: usize,
    samples: Vec<f32>,
    recording: bool,
    /// Set by `request_stop`; a new `start` before the stop lands cancels it.
    stop_pending: bool,
    /// Bumped when a pending stop is cancelled, so its ticket no longer matches.
    generation: u64,
    /// The input stream reported an error; the mic is gone until restart.
    failure: Option<String>,
}

impl RecordBuffer {
    pub fn new(rate: u32, max_s: f32) -> RecordBuffer {
        let max_samples = (rate as f32 * max_s.max(0.0)) as usize;
        RecordBuffer {
            rate,
            max_samples,
            samples: Vec::new(),
            recording: false,
            stop_pending: false,
            generation: 0,
            failure: None,
        }
    }

    /// A press during the release tail continues the same take instead of wiping it.
    pub fn start(&mut self) {
        if self.stop_pending && self.recording {
            self.stop_pending = false;
            self.generation += 1;
            return;
        }
        self.samples.clear();
        self.recording = true;
    }

    /// Key released: keep recording until `finish_stop` is called with the returned ticket.
    pub fn request_stop(&mut self) -> u64 {
        self.stop_pending = true;
        self.generation
    }

    /// None if the key was pressed again meanwhile (the take goes on).
    pub fn finish_stop(&mut self, ticket: u64) -> Option<Result<Audio, EngineError>> {
        if !self.stop_pending || ticket != self.generation {
            return None;
        }
        self.stop_pending = false;
        let audio = self.take();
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

    pub fn push(&mut self, interleaved: &[f32], channels: usize) {
        if !self.recording || channels == 0 {
            return;
        }
        let room = self.max_samples.saturating_sub(self.samples.len());
        let frames = interleaved.chunks_exact(channels).take(room);
        self.samples.extend(frames.map(|f| f.iter().sum::<f32>() / channels as f32));
    }

    pub fn take(&mut self) -> Audio {
        self.recording = false;
        Audio { samples: std::mem::take(&mut self.samples), rate: self.rate }
    }
}

fn lock(buf: &Mutex<RecordBuffer>) -> MutexGuard<'_, RecordBuffer> {
    buf.lock().unwrap_or_else(|p| p.into_inner())
}

pub struct Recorder {
    buf: Arc<Mutex<RecordBuffer>>,
    _stream: StreamGuard,
}

impl Recorder {
    /// Opens `device` (an exact name from `devices::resolve_device`) and keeps it open.
    pub fn open(device: &str, max_s: f32) -> Result<Recorder, EngineError> {
        let name = device.to_string();
        let (stream, buf) = hold_stream(move || {
            let device = find_device(&name, false)?;
            let config = device
                .default_input_config()
                .map_err(|e| EngineError::Device(format!("microfone {name}: {e}")))?;
            let buf = Arc::new(Mutex::new(RecordBuffer::new(config.sample_rate(), max_s)));
            let channels = config.channels() as usize;
            let stream = match config.sample_format() {
                SampleFormat::F32 => input_stream::<f32>(&device, &config.config(), channels, buf.clone()),
                SampleFormat::I16 => input_stream::<i16>(&device, &config.config(), channels, buf.clone()),
                SampleFormat::I32 => input_stream::<i32>(&device, &config.config(), channels, buf.clone()),
                other => return Err(EngineError::Device(format!("microfone {name}: formato {other} não suportado"))),
            }
            .map_err(|e| EngineError::Device(format!("microfone {name}: {e}")))?;
            Ok((stream, buf))
        })?;
        Ok(Recorder { buf, _stream: stream })
    }

    pub fn start(&self) {
        lock(&self.buf).start();
    }

    /// Keeps recording for `tail` (the end of the last word), then delivers 16 kHz audio,
    /// or the mic error. Delivers nothing if T is pressed again within the tail.
    pub fn stop_after(&self, tail: Duration, deliver: impl FnOnce(Result<Audio, EngineError>) + Send + 'static) {
        let buf = self.buf.clone();
        let ticket = lock(&buf).request_stop();
        std::thread::spawn(move || {
            std::thread::sleep(tail);
            let finished = lock(&buf).finish_stop(ticket);
            if let Some(result) = finished {
                deliver(result.map(|audio| resample(&audio, ASR_RATE)));
            }
        });
    }
}

fn input_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    buf: Arc<Mutex<RecordBuffer>>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let mut scratch: Vec<f32> = Vec::new();
    let on_error = buf.clone();
    device.build_input_stream::<T, _, _>(
        *config,
        move |data: &[T], _| {
            scratch.clear();
            scratch.extend(data.iter().map(|&s| s.to_sample::<f32>()));
            lock(&buf).push(&scratch, channels);
        },
        move |e| lock(&on_error).fail(e.to_string()),
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffer_ignores_audio_before_start_and_caps_length() {
        let mut b = RecordBuffer::new(48_000, 1.0);
        b.push(&[0.5; 960], 2);
        b.start();
        b.push(&vec![0.2; 2 * 60_000], 2);
        let a = b.take();
        assert_eq!(a.rate, 48_000);
        assert_eq!(a.samples.len(), 48_000);
        assert!((a.samples[0] - 0.2).abs() < 1e-6);
    }

    #[test]
    fn downmixes_by_averaging_channels() {
        let mut b = RecordBuffer::new(48_000, 1.0);
        b.start();
        b.push(&[1.0, 0.0, 0.5, 0.5], 2);
        assert_eq!(b.take().samples, vec![0.5, 0.5]);
    }

    #[test]
    fn take_stops_and_start_clears() {
        let mut b = RecordBuffer::new(16_000, 1.0);
        b.start();
        b.push(&[0.1; 10], 1);
        assert_eq!(b.take().samples.len(), 10);
        b.push(&[0.1; 10], 1);
        assert!(b.take().samples.is_empty());
        b.start();
        b.push(&[0.3; 4], 1);
        assert_eq!(b.take().samples, vec![0.3; 4]);
    }

    fn finished(b: &mut RecordBuffer, ticket: u64) -> Option<Result<Audio, EngineError>> {
        b.finish_stop(ticket)
    }

    #[test]
    fn tail_after_release_is_kept() {
        let mut b = RecordBuffer::new(16_000, 1.0);
        b.start();
        b.push(&[0.1; 4], 1);
        let t = b.request_stop();
        b.push(&[0.2; 2], 1); // end of the last word
        assert_eq!(finished(&mut b, t).unwrap().unwrap().samples.len(), 6);
    }

    #[test]
    fn repress_during_tail_continues_the_same_take() {
        let mut b = RecordBuffer::new(16_000, 1.0);
        b.start();
        b.push(&[0.1; 4], 1);
        let first = b.request_stop();
        b.start(); // T pressed again before the tail ended
        b.push(&[0.2; 2], 1);
        assert!(finished(&mut b, first).is_none(), "the first stop must not cut the new hold");
        b.push(&[0.3; 3], 1);
        let second = b.request_stop();
        let audio = finished(&mut b, second).unwrap().unwrap();
        assert_eq!(audio.samples.len(), 9);
    }

    #[test]
    fn mic_failure_is_an_error_not_empty_audio() {
        let mut b = RecordBuffer::new(16_000, 1.0);
        b.fail("dispositivo removido".into());
        b.start();
        let t = b.request_stop();
        let e = finished(&mut b, t).unwrap().unwrap_err();
        assert!(e.to_string().contains("microfone"), "{e}");
        assert!(e.to_string().contains("dispositivo removido"), "{e}");
    }
}
