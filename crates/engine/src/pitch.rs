//! Short-window pitch shifter for live voice.
//!
//! A delay line read by two taps half a window apart. Each tap's delay sweeps across the
//! window at a speed that changes the pitch by `2^(semitones/12)`; when a tap jumps back to
//! the start of the window its Hann weight is zero, and the two weights always sum to one.
//! Quality is below the offline pitch (Kokoro), but latency stays under one window.

use std::f32::consts::PI;

const WINDOW_S: f32 = 0.025;

pub struct PitchShifter {
    line: Vec<f32>,
    write: usize,
    window: f32,
    /// Phase of the first tap in [0, 1); the second tap sits at `phase + 0.5`.
    phase: f32,
    step: f32,
    bypass: bool,
}

impl PitchShifter {
    pub fn new(semitones: i32, rate: u32) -> PitchShifter {
        let window = (WINDOW_S * rate as f32).max(16.0);
        let ratio = 2f32.powf(semitones as f32 / 12.0);
        PitchShifter {
            line: vec![0.0; window as usize + 4],
            write: 0,
            window,
            phase: 0.0,
            // Delay grows by (1 − ratio) samples per sample: shrinking delay reads faster (higher pitch).
            step: (1.0 - ratio) / window,
            bypass: semitones == 0,
        }
    }

    /// The longest delay a tap reads at.
    pub fn latency_samples(&self) -> usize {
        if self.bypass { 0 } else { self.window.ceil() as usize }
    }

    /// In place; keeps state for the next call.
    pub fn process(&mut self, samples: &mut [f32]) {
        if self.bypass {
            return;
        }
        let len = self.line.len();
        for s in samples.iter_mut() {
            self.line[self.write] = *s;
            let mut out = 0.0;
            for offset in [0.0, 0.5] {
                let p = (self.phase + offset).fract();
                let weight = (PI * p).sin().powi(2);
                let delay = p * self.window;
                let pos = self.write as f32 - delay + len as f32;
                let i = pos.floor();
                let frac = pos - i;
                let a = self.line[i as usize % len];
                let b = self.line[(i as usize + 1) % len];
                out += weight * (a + (b - a) * frac);
            }
            *s = out.clamp(-1.0, 1.0);
            self.write = (self.write + 1) % len;
            self.phase = (self.phase + self.step).rem_euclid(1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    const RATE: u32 = 48_000;

    fn sine(freq: f32, secs: f32, amp: f32) -> Vec<f32> {
        (0..(RATE as f32 * secs) as usize).map(|i| (i as f32 * freq * TAU / RATE as f32).sin() * amp).collect()
    }

    /// Amplitude of `freq` in `x` (Goertzel).
    fn level(x: &[f32], freq: f32) -> f32 {
        let w = TAU * freq / RATE as f32;
        let (mut s1, mut s2) = (0.0f64, 0.0f64);
        let coeff = 2.0 * (w as f64).cos();
        for &v in x {
            let s = v as f64 + coeff * s1 - s2;
            s2 = s1;
            s1 = s;
        }
        let power = s1 * s1 + s2 * s2 - coeff * s1 * s2;
        (power.sqrt() * 2.0 / x.len() as f64) as f32
    }

    /// Energy in ±40 Hz around `freq`. A granular shifter spreads a pure tone into sidebands
    /// at the grain rate (40 Hz here), so a single Goertzel bin can land on a null.
    fn band(x: &[f32], freq: f32) -> f32 {
        (-8..=8).map(|k| level(x, freq + 5.0 * k as f32).powi(2)).sum::<f32>().sqrt()
    }

    fn shifted(semitones: i32, input: &[f32]) -> Vec<f32> {
        let mut out = input.to_vec();
        PitchShifter::new(semitones, RATE).process(&mut out);
        out
    }

    #[test]
    fn zero_semitones_is_identity() {
        let x = sine(300.0, 0.2, 0.7);
        assert_eq!(shifted(0, &x), x);
    }

    #[test]
    fn up_an_octave_doubles_a_sine() {
        let y = shifted(12, &sine(220.0, 1.0, 0.5));
        let half = &y[y.len() / 2..];
        let (up, orig) = (band(half, 440.0), band(half, 220.0));
        assert!(up >= 4.0 * orig, "440 Hz {up} vs 220 Hz {orig}");
    }

    #[test]
    fn down_an_octave_halves_a_sine() {
        let y = shifted(-12, &sine(440.0, 1.0, 0.5));
        let half = &y[y.len() / 2..];
        let (down, orig) = (band(half, 220.0), band(half, 440.0));
        assert!(down >= 4.0 * orig, "220 Hz {down} vs 440 Hz {orig}");
    }

    #[test]
    fn latency_fits_the_live_budget() {
        for st in -12..=12 {
            let lat = PitchShifter::new(st, RATE).latency_samples();
            assert!(lat as f32 <= 0.03 * RATE as f32, "{st}: {lat}");
        }
    }

    #[test]
    fn chunked_equals_one_shot() {
        let x = sine(250.0, 0.5, 0.6);
        let whole = shifted(5, &x);
        let mut shifter = PitchShifter::new(5, RATE);
        let mut chunked = x.clone();
        for chunk in chunked.chunks_mut(480) {
            shifter.process(chunk);
        }
        let diff = whole.iter().zip(&chunked).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(diff < 1e-5, "{diff}");
    }

    #[test]
    fn output_stays_bounded() {
        let x: Vec<f32> = (0..RATE as usize).map(|i| if (i / 60) % 2 == 0 { 1.0 } else { -1.0 }).collect();
        for st in [-12, -4, 7, 12] {
            assert!(shifted(st, &x).iter().all(|v| (-1.0..=1.0).contains(v)), "{st}");
        }
    }
}
