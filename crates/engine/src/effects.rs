//! Voice effects of a profile (robot, radio, echo, megaphone), as one stateful chain.
//!
//! The chain keeps its state between calls, so a phrase split into chunks (or, later, live
//! microphone blocks) sounds the same as one long buffer.

use std::f64::consts::TAU;

use crate::profiles::{EffectKind, EffectSetting};

const ROBOT_CARRIER_HZ: f64 = 70.0;
const ECHO_DELAY_S: f32 = 0.18;
const ECHO_TAIL_MAX_S: f32 = 2.0;
/// The echo tail ends once the delay line is quieter than this.
const ECHO_SILENT: f32 = 1e-4;
const RADIO_HISS: f32 = 0.004;

/// RBJ biquad, direct form I.
#[derive(Clone)]
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    x: [f32; 2],
    y: [f32; 2],
}

impl Biquad {
    fn new(freq: f32, rate: u32, high_pass: bool) -> Biquad {
        let freq = freq.min(rate as f32 * 0.45);
        let w0 = std::f32::consts::TAU * freq / rate as f32;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * std::f32::consts::FRAC_1_SQRT_2);
        let a0 = 1.0 + alpha;
        let b = if high_pass {
            [(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0]
        } else {
            [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0]
        };
        Biquad {
            b: b.map(|v| v / a0),
            a: [-2.0 * cos / a0, (1.0 - alpha) / a0],
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1] - self.a[0] * self.y[0] - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// Band-pass (two high-pass + two low-pass sections), tanh saturation and optional hiss.
struct BandShaper {
    filters: Vec<Biquad>,
    drive: f32,
    norm: f32,
    hiss: f32,
    rng: u32,
    mix: f32,
}

impl BandShaper {
    fn new(low: f32, high: f32, drive: f32, hiss: f32, mix: f32, rate: u32) -> BandShaper {
        let hp = Biquad::new(low, rate, true);
        let lp = Biquad::new(high, rate, false);
        BandShaper { filters: vec![hp.clone(), hp, lp.clone(), lp], drive, norm: drive.tanh(), hiss, rng: 0x9E37_79B9, mix }
    }

    fn noise(&mut self) -> f32 {
        // xorshift32: deterministic, so chunked and one-shot output match.
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    }

    fn run(&mut self, x: f32) -> f32 {
        let mut wet = self.filters.iter_mut().fold(x, |v, f| f.run(v));
        wet = (wet * self.drive).tanh() / self.norm;
        if self.hiss > 0.0 {
            wet += self.hiss * self.noise();
        }
        (1.0 - self.mix) * x + self.mix * wet
    }
}

struct Robot {
    phase: f64,
    step: f64,
    mix: f32,
}

impl Robot {
    fn run(&mut self, x: f32) -> f32 {
        let carrier = self.phase.sin() as f32;
        self.phase = (self.phase + self.step) % TAU;
        (1.0 - self.mix) * x + self.mix * x * carrier
    }
}

struct Echo {
    line: Vec<f32>,
    pos: usize,
    feedback: f32,
    level: f32,
}

impl Echo {
    fn run(&mut self, x: f32) -> f32 {
        let delayed = self.line[self.pos];
        self.line[self.pos] = x + self.feedback * delayed;
        self.pos = (self.pos + 1) % self.line.len();
        x + self.level * delayed
    }

    fn peak(&self) -> f32 {
        self.line.iter().fold(0.0, |m, v| m.max(v.abs()))
    }
}

enum Stage {
    Robot(Robot),
    Band(BandShaper),
}

impl Stage {
    fn run(&mut self, x: f32) -> f32 {
        match self {
            Stage::Robot(r) => r.run(x),
            Stage::Band(b) => b.run(x),
        }
    }
}

/// Robot → megaphone → radio → echo, whatever order the profile lists them in.
pub struct EffectChain {
    stages: Vec<Stage>,
    echo: Option<Echo>,
    rate: u32,
}

impl EffectChain {
    pub fn new(effects: &[EffectSetting], rate: u32) -> EffectChain {
        let intensity = |kind: EffectKind| {
            effects.iter().find(|e| e.kind == kind).map(|e| e.intensity.clamp(0.0, 1.0)).filter(|&i| i > 0.0)
        };
        let mut stages = Vec::new();
        if let Some(i) = intensity(EffectKind::Robot) {
            stages.push(Stage::Robot(Robot { phase: 0.0, step: TAU * ROBOT_CARRIER_HZ / rate as f64, mix: i }));
        }
        if let Some(i) = intensity(EffectKind::Megaphone) {
            stages.push(Stage::Band(BandShaper::new(500.0, 2500.0, 1.0 + 8.0 * i, 0.0, i, rate)));
        }
        if let Some(i) = intensity(EffectKind::Radio) {
            stages.push(Stage::Band(BandShaper::new(300.0, 3400.0, 1.0 + 4.0 * i, RADIO_HISS * i, i, rate)));
        }
        let echo = intensity(EffectKind::Echo).map(|i| Echo {
            line: vec![0.0; ((ECHO_DELAY_S * rate as f32) as usize).max(1)],
            pos: 0,
            feedback: 0.45 * i,
            level: 0.6 * i,
        });
        EffectChain { stages, echo, rate }
    }

    /// No effect would change the audio.
    pub fn is_identity(&self) -> bool {
        self.stages.is_empty() && self.echo.is_none()
    }

    /// In place; keeps state for the next call. Output is limited to [−1, 1].
    pub fn process(&mut self, samples: &mut [f32]) {
        if self.is_identity() {
            return;
        }
        for s in samples.iter_mut() {
            let mut v = self.stages.iter_mut().fold(*s, |v, stage| stage.run(v));
            if let Some(echo) = self.echo.as_mut() {
                v = echo.run(v);
            }
            *s = v.clamp(-1.0, 1.0);
        }
    }

    /// What the echo still has to say after the input ended (empty without echo, or the second time).
    pub fn tail(&mut self) -> Vec<f32> {
        let Some(mut echo) = self.echo.take() else {
            return Vec::new();
        };
        let cap = (ECHO_TAIL_MAX_S * self.rate as f32) as usize;
        let block = echo.line.len();
        let mut out = Vec::new();
        while out.len() < cap && echo.peak() >= ECHO_SILENT {
            for _ in 0..block.min(cap - out.len()) {
                out.push(echo.run(0.0).clamp(-1.0, 1.0));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;
    use crate::profiles::{EffectKind, EffectSetting};

    const RATE: u32 = 24_000;

    fn fx(kind: EffectKind, intensity: f32) -> EffectSetting {
        EffectSetting { kind, intensity }
    }

    fn sine(freq: f32, secs: f32, amp: f32) -> Vec<f32> {
        (0..(RATE as f32 * secs) as usize).map(|i| (i as f32 * freq * TAU / RATE as f32).sin() * amp).collect()
    }

    fn run(effects: &[EffectSetting], input: &[f32]) -> Vec<f32> {
        let mut out = input.to_vec();
        EffectChain::new(effects, RATE).process(&mut out);
        out
    }

    /// Amplitude of `freq` in `x` (Goertzel), skipping the first 0.1 s of filter settling.
    fn level(x: &[f32], freq: f32) -> f32 {
        let x = &x[(RATE / 10) as usize..];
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

    fn db(a: f32, b: f32) -> f32 {
        20.0 * (a / b).log10()
    }

    #[test]
    fn empty_chain_leaves_audio_untouched() {
        let x = sine(440.0, 0.2, 0.5);
        assert_eq!(run(&[], &x), x);
        assert!(EffectChain::new(&[], RATE).is_identity());
    }

    #[test]
    fn zero_intensity_is_identity_for_every_kind() {
        let x = sine(440.0, 0.3, 0.5);
        for kind in [EffectKind::Robot, EffectKind::Radio, EffectKind::Echo, EffectKind::Megaphone] {
            let mut chain = EffectChain::new(&[fx(kind, 0.0)], RATE);
            assert!(chain.is_identity(), "{kind:?}");
            let mut y = x.clone();
            chain.process(&mut y);
            let diff = x.iter().zip(&y).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(diff < 1e-6, "{kind:?}: {diff}");
            assert!(chain.tail().is_empty(), "{kind:?}");
        }
    }

    #[test]
    fn radio_cuts_lows_and_highs() {
        let radio = [fx(EffectKind::Radio, 1.0)];
        let mid = level(&run(&radio, &sine(1000.0, 1.0, 0.05)), 1000.0);
        let low = level(&run(&radio, &sine(100.0, 1.0, 0.05)), 100.0);
        let high = level(&run(&radio, &sine(8000.0, 1.0, 0.05)), 8000.0);
        assert!(db(mid, low) >= 12.0, "low only {} dB down", db(mid, low));
        assert!(db(mid, high) >= 12.0, "high only {} dB down", db(mid, high));
    }

    #[test]
    fn megaphone_is_narrower_than_radio() {
        let relative = |kind| {
            let chain = [fx(kind, 1.0)];
            level(&run(&chain, &sine(400.0, 1.0, 0.01)), 400.0) / level(&run(&chain, &sine(1200.0, 1.0, 0.01)), 1200.0)
        };
        let (mega, radio) = (relative(EffectKind::Megaphone), relative(EffectKind::Radio));
        assert!(mega < radio * 0.6, "megaphone {mega} vs radio {radio}");
    }

    #[test]
    fn robot_moves_energy_to_sidebands() {
        let y = run(&[fx(EffectKind::Robot, 1.0)], &sine(1000.0, 1.0, 0.5));
        let carrier = level(&y, 1000.0);
        for side in [930.0, 1070.0] {
            assert!(level(&y, side) >= 6.0 * carrier, "{side}: {} vs {carrier}", level(&y, side));
        }
    }

    #[test]
    fn echo_repeats_an_impulse_after_180ms() {
        let mut x = vec![0.0; RATE as usize / 2];
        x[0] = 1.0;
        let y = run(&[fx(EffectKind::Echo, 1.0)], &x);
        assert!((y[0] - 1.0).abs() < 1e-6);
        let d = (0.18 * RATE as f32) as usize;
        assert!((y[d] - 0.6).abs() < 0.01, "{}", y[d]);
        assert!(y[1..d].iter().all(|v| v.abs() < 1e-6));
    }

    #[test]
    fn echo_tail_decays_and_is_bounded() {
        let mut chain = EffectChain::new(&[fx(EffectKind::Echo, 1.0)], RATE);
        let mut x = sine(300.0, 0.3, 0.9);
        chain.process(&mut x);
        let tail = chain.tail();
        assert!(!tail.is_empty());
        assert!(tail.len() <= 2 * RATE as usize, "{}", tail.len());
        let last = &tail[tail.len() - (RATE / 100) as usize..];
        assert!(last.iter().all(|v| v.abs() < 1e-3));
        assert!(chain.tail().is_empty());
    }

    #[test]
    fn chunked_processing_equals_one_shot() {
        let effects = [fx(EffectKind::Robot, 0.6), fx(EffectKind::Radio, 0.8), fx(EffectKind::Echo, 0.7)];
        let mut seed = 1u32;
        let noise: Vec<f32> = (0..RATE as usize)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 8) as f32 / (1 << 24) as f32 - 0.5
            })
            .collect();
        let mut whole_chain = EffectChain::new(&effects, RATE);
        let mut whole = noise.clone();
        whole_chain.process(&mut whole);
        whole.extend(whole_chain.tail());

        let mut chunk_chain = EffectChain::new(&effects, RATE);
        let mut chunked = noise.clone();
        for chunk in chunked.chunks_mut(137) {
            chunk_chain.process(chunk);
        }
        chunked.extend(chunk_chain.tail());

        assert_eq!(whole.len(), chunked.len());
        let diff = whole.iter().zip(&chunked).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(diff < 1e-5, "{diff}");
    }

    #[test]
    fn full_scale_megaphone_never_exceeds_one() {
        let mut chain = EffectChain::new(&[fx(EffectKind::Megaphone, 1.0), fx(EffectKind::Echo, 1.0)], RATE);
        let mut x: Vec<f32> = (0..RATE as usize).map(|i| if (i / 40) % 2 == 0 { 1.0 } else { -1.0 }).collect();
        chain.process(&mut x);
        x.extend(chain.tail());
        assert!(x.iter().all(|v| (-1.0..=1.0).contains(v)));
    }
}
