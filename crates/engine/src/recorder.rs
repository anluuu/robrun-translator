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
}

impl RecordBuffer {
    pub fn new(rate: u32, max_s: f32) -> RecordBuffer {
        let max_samples = (rate as f32 * max_s.max(0.0)) as usize;
        RecordBuffer { rate, max_samples, samples: Vec::new(), recording: false }
    }

    pub fn start(&mut self) {
        self.samples.clear();
        self.recording = true;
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
                other => return Err(EngineError::Device(format!("microfone {name}: formato {other} nÃ£o suportado"))),
            }
            .map_err(|e| EngineError::Device(format!("microfone {name}: {e}")))?;
            Ok((stream, buf))
        })?;
        Ok(Recorder { buf, _stream: stream })
    }

    pub fn start(&self) {
        lock(&self.buf).start();
    }

    /// Keeps recording for `tail` (the end of the last word), then delivers 16 kHz audio.
    pub fn stop_after(&self, tail: Duration, deliver: impl FnOnce(Audio) + Send + 'static) {
        let buf = self.buf.clone();
        std::thread::spawn(move || {
            std::thread::sleep(tail);
            let audio = lock(&buf).take();
            deliver(resample(&audio, ASR_RATE));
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
    device.build_input_stream::<T, _, _>(
        *config,
        move |data: &[T], _| {
            scratch.clear();
            scratch.extend(data.iter().map(|&s| s.to_sample::<f32>()));
            lock(&buf).push(&scratch, channels);
        },
        |e| eprintln!("microfone: {e}"),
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
}
