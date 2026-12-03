//! Sample-rate conversion for whole clips.

use rubato::audioadapter_buffers::direct::SequentialSliceOfVecs;
use rubato::{Fft, FixedSync, Resampler};

use crate::audio_types::Audio;

const CHUNK: usize = 1024;

/// Mono clip at `rate`. Same rate gives a copy.
pub fn resample(audio: &Audio, rate: u32) -> Audio {
    if audio.rate == rate {
        return audio.clone();
    }
    if audio.samples.is_empty() {
        return Audio { samples: Vec::new(), rate };
    }
    let n = audio.samples.len();
    let input = vec![audio.samples.clone()];
    let resampled = Fft::<f32>::new(audio.rate as usize, rate as usize, CHUNK, 1, FixedSync::Input)
        .ok()
        .and_then(|mut r| {
            let adapter = SequentialSliceOfVecs::new(&input, 1, n).ok()?;
            r.process_all(&adapter, n, None).ok()
        });
    match resampled {
        Some(out) => Audio { samples: out.take_data(), rate },
        // Only on absurd rates; fall back to linear interpolation rather than losing the clip.
        None => linear(audio, rate),
    }
}

fn linear(audio: &Audio, rate: u32) -> Audio {
    let ratio = audio.rate as f64 / rate as f64;
    let out_len = (audio.samples.len() as f64 / ratio).round() as usize;
    let last = audio.samples.len() - 1;
    let samples = (0..out_len)
        .map(|i| {
            let pos = i as f64 * ratio;
            let (a, frac) = (pos.floor() as usize, (pos.fract()) as f32);
            let (x, y) = (audio.samples[a.min(last)], audio.samples[(a + 1).min(last)]);
            x + (y - x) * frac
        })
        .collect();
    Audio { samples, rate }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, secs: f32) -> Audio {
        let n = (rate as f32 * secs) as usize;
        let samples = (0..n).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.5).collect();
        Audio { samples, rate }
    }

    #[test]
    fn resample_48k_to_16k_keeps_duration() {
        let out = resample(&tone(48_000, 1.0), 16_000);
        assert_eq!(out.rate, 16_000);
        assert!((out.samples.len() as i64 - 16_000).abs() <= 32, "{}", out.samples.len());
        let peak = out.samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!((0.4..0.6).contains(&peak), "peak {peak}");
    }

    #[test]
    fn same_rate_is_identity() {
        let a = tone(24_000, 0.1);
        assert_eq!(resample(&a, 24_000), a);
    }

    #[test]
    fn empty_stays_empty() {
        let out = resample(&Audio { samples: vec![], rate: 24_000 }, 48_000);
        assert!(out.samples.is_empty());
        assert_eq!(out.rate, 48_000);
    }
}
