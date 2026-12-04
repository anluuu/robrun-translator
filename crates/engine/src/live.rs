//! Live voice: mic blocks → output rate → profile pitch and effects → short fades → output rings.
//!
//! Runs on the mic's audio thread, so it only does arithmetic and pushes to lock-free rings.

use crate::effects::EffectChain;
pub use crate::mixer::LiveSink;
use crate::pitch::PitchShifter;
use crate::profiles::Profile;

const FADE_IN_S: f32 = 0.005;
const FADE_OUT_S: f32 = 0.02;

/// Linear interpolation that keeps its phase between blocks.
struct StreamResampler {
    step: f64,
    t: f64,
    prev: f32,
}

impl StreamResampler {
    fn run(&mut self, input: &[f32], out: &mut Vec<f32>) {
        for &x in input {
            while self.t < 1.0 {
                out.push(self.prev + (x - self.prev) * self.t as f32);
                self.t += self.step;
            }
            self.t -= 1.0;
            self.prev = x;
        }
    }
}

pub struct LiveChain {
    resampler: StreamResampler,
    pitch: PitchShifter,
    effects: EffectChain,
    gain: f32,
    fade_in_step: f32,
    fade_out_step: f32,
    releasing: bool,
    finished: bool,
    cable: LiveSink,
    monitor: Option<LiveSink>,
    scratch: Vec<f32>,
}

impl LiveChain {
    pub fn new(in_rate: u32, out_rate: u32, profile: &Profile, cable: LiveSink, monitor: Option<LiveSink>) -> LiveChain {
        LiveChain {
            resampler: StreamResampler { step: in_rate as f64 / out_rate as f64, t: 0.0, prev: 0.0 },
            pitch: PitchShifter::new(profile.pitch, out_rate),
            effects: EffectChain::new(&profile.effects, out_rate),
            gain: 0.0,
            fade_in_step: 1.0 / (FADE_IN_S * out_rate as f32).max(1.0),
            fade_out_step: 1.0 / (FADE_OUT_S * out_rate as f32).max(1.0),
            releasing: false,
            finished: false,
            cable,
            monitor,
            scratch: Vec::with_capacity(4096),
        }
    }

    /// One mono mic block.
    pub fn feed(&mut self, mono: &[f32]) {
        if self.finished {
            return;
        }
        self.scratch.clear();
        self.resampler.run(mono, &mut self.scratch);
        self.pitch.process(&mut self.scratch);
        self.effects.process(&mut self.scratch);
        let mut end = self.scratch.len();
        for (i, s) in self.scratch.iter_mut().enumerate() {
            *s *= self.gain;
            if self.releasing {
                self.gain -= self.fade_out_step;
                if self.gain <= 0.0 {
                    self.gain = 0.0;
                    self.finished = true;
                    end = i + 1;
                    break;
                }
            } else if self.gain < 1.0 {
                self.gain = (self.gain + self.fade_in_step).min(1.0);
            }
        }
        let out = &self.scratch[..end];
        for sink in std::iter::once(&self.cable).chain(self.monitor.as_ref()) {
            sink.lock().unwrap_or_else(|e| e.into_inner()).push(out);
        }
    }

    /// T released or the game lost focus: fade out over 20 ms, then push nothing.
    pub fn release(&mut self) {
        self.releasing = true;
    }

    pub fn finished(&self) -> bool {
        self.finished
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::ProfileBook;
    use crate::mixer::{LiveConsumer, LiveRing};
    use crate::profiles::Profile;

    const RATE: u32 = 48_000;

    fn profile(name: &str) -> Profile {
        ProfileBook::defaults().profiles.into_iter().find(|p| p.name == name).unwrap()
    }

    fn ring() -> (LiveSink, LiveConsumer) {
        let (prod, cons) = LiveRing::new(RATE);
        (Arc::new(Mutex::new(prod)), cons)
    }

    /// Feeds `input` in blocks of `block`, collecting everything pushed to the cable ring.
    fn feed_all(chain: &mut LiveChain, cons: &mut LiveConsumer, input: &[f32], block: usize) -> Vec<f32> {
        let mut out = Vec::new();
        for b in input.chunks(block) {
            chain.feed(b);
            cons.drain_into(&mut out);
        }
        out
    }

    #[test]
    fn fade_in_starts_from_silence() {
        let (sink, mut cons) = ring();
        let mut chain = LiveChain::new(RATE, RATE, &profile("Michael"), sink, None);
        let out = feed_all(&mut chain, &mut cons, &[0.5; 960], 240);
        assert_eq!(out[0], 0.0);
        let five_ms = (0.005 * RATE as f32) as usize + 2;
        assert!(out[five_ms..].iter().all(|v| (v - 0.5).abs() < 1e-4), "{:?}", &out[five_ms..five_ms + 4]);
    }

    #[test]
    fn release_fades_to_silence_within_20ms_then_nothing() {
        let (sink, mut cons) = ring();
        let mut chain = LiveChain::new(RATE, RATE, &profile("Michael"), sink, None);
        let before = feed_all(&mut chain, &mut cons, &[0.5; 960], 240);
        chain.release();
        let after = feed_all(&mut chain, &mut cons, &[0.5; 4800], 240);
        let fade = (0.02 * RATE as f32) as usize;
        assert!(after.len() <= fade + 1, "{} samples after release", after.len());
        assert!(after.last().unwrap().abs() < 0.01, "{}", after.last().unwrap());
        assert!(after.windows(2).all(|w| w[1] <= w[0] + 1e-6), "fade must only go down");
        assert!(chain.finished());
        assert!(!before.is_empty());
        chain.feed(&[0.5; 240]);
        let mut more = Vec::new();
        cons.drain_into(&mut more);
        assert!(more.is_empty());
    }

    #[test]
    fn resampler_keeps_rate_across_blocks() {
        let (sink, mut cons) = ring();
        let mut chain = LiveChain::new(44_100, RATE, &profile("Michael"), sink, None);
        let out = feed_all(&mut chain, &mut cons, &vec![0.2; 44_100], 441);
        assert!((out.len() as i64 - 48_000).abs() <= 2, "{}", out.len());
    }

    #[test]
    fn monitor_gets_nothing_when_off() {
        let (sink, mut cons) = ring();
        let (_unused_sink, mut monitor_cons) = ring();
        let mut chain = LiveChain::new(RATE, RATE, &profile("Michael"), sink, None);
        assert!(!feed_all(&mut chain, &mut cons, &[0.5; 960], 240).is_empty());
        let mut heard = Vec::new();
        monitor_cons.drain_into(&mut heard);
        assert!(heard.is_empty());
    }

    #[test]
    fn monitor_gets_a_copy_when_on() {
        let (sink, mut cons) = ring();
        let (monitor, mut monitor_cons) = ring();
        let mut chain = LiveChain::new(RATE, RATE, &profile("Michael"), sink, Some(monitor));
        let mut heard = Vec::new();
        let mut sent = Vec::new();
        for b in [0.5f32; 960].chunks(240) {
            chain.feed(b);
            cons.drain_into(&mut sent);
            monitor_cons.drain_into(&mut heard);
        }
        assert_eq!(heard, sent);
    }

    /// Mic → live chain (Robô: pitch and robot run) → **headset** for 3 s; never opens the CABLE.
    /// Latency per sample = when it was pulled into the output buffer − when its mic block was
    /// pushed, from the ring's running totals (polled every 1 ms), plus the pitch shifter's
    /// worst-case delay, which the totals cannot see.
    #[test]
    #[ignore = "audio"]
    fn live_latency_on_headset() {
        use std::sync::atomic::Ordering;
        use std::time::{Duration, Instant};

        use crate::devices::{default_device_names, list_devices, resolve_all};
        use crate::output::{MixerOutput, OutputSide};
        use crate::pitch::PitchShifter;
        use crate::recorder::Recorder;
        use crate::{DataDir, Settings};

        let s = Settings::load(&DataDir::resolve().settings_file()).unwrap();
        let (def_in, def_out) = default_device_names();
        let d = resolve_all(&s, &list_devices(), def_in.as_deref(), def_out.as_deref()).unwrap();
        let headset = d.headset.unwrap();
        assert_ne!(headset, d.cable);
        assert!(!headset.to_uppercase().contains("CABLE"), "{headset}");

        let out = MixerOutput::open(&headset, 0.3).unwrap();
        let recorder = Recorder::open(&d.mic, 20.0).unwrap();
        let robot = profile("Robô");
        let sink = out.live_sink();
        let stats = sink.lock().unwrap().stats();
        recorder.set_live(Some(LiveChain::new(recorder.rate(), out.rate(), &robot, sink, None)));

        let start = Instant::now();
        let mut polls = Vec::new();
        while start.elapsed() < Duration::from_secs(3) {
            polls.push((start.elapsed(), stats.pushed.load(Ordering::Relaxed), stats.pulled.load(Ordering::Relaxed)));
            std::thread::sleep(Duration::from_millis(1));
        }
        recorder.release_live();
        assert!(out.alive());

        let pitch_ms = PitchShifter::new(robot.pitch, out.rate()).latency_samples() as f64 * 1000.0 / out.rate() as f64;
        let mut lat: Vec<f64> = Vec::new();
        let mut last_pulled = 0;
        for &(t, _, pulled) in &polls {
            if pulled > last_pulled {
                // The oldest sample of this pull waited longest: it is the one to time.
                let oldest = last_pulled + 1;
                last_pulled = pulled;
                if let Some(&(pushed_at, _, _)) = polls.iter().find(|p| p.1 >= oldest) {
                    lat.push((t.as_secs_f64() - pushed_at.as_secs_f64()) * 1000.0 + pitch_ms);
                }
            }
        }
        assert!(lat.len() > 50, "live voice barely played: {} pulls", lat.len());
        lat.sort_by(f64::total_cmp);
        let (median, max) = (lat[lat.len() / 2], lat[lat.len() - 1]);
        eprintln!(
            "live latency: median {median:.1} ms, max {max:.1} ms (incl. pitch {pitch_ms:.1} ms), mic {} Hz → headset {} Hz, {} pulls",
            recorder.rate(),
            out.rate(),
            lat.len()
        );
        assert!(median <= 50.0, "median {median:.1} ms");
        assert!(max <= 70.0, "max {max:.1} ms");
    }

    #[test]
    fn profile_effects_apply_live() {
        let input: Vec<f32> = (0..RATE as usize / 2).map(|i| (i as f32 * 300.0 * TAU / RATE as f32).sin() * 0.4).collect();
        let run = |name: &str| {
            let (sink, mut cons) = ring();
            let mut chain = LiveChain::new(RATE, RATE, &profile(name), sink, None);
            feed_all(&mut chain, &mut cons, &input, 480)
        };
        let (plain, robot) = (run("Michael"), run("Robô"));
        assert_eq!(plain.len(), robot.len());
        let skip = RATE as usize / 10;
        let diff = plain[skip..].iter().zip(&robot[skip..]).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(diff > 0.1, "Robô sounds like Michael: {diff}");
        // Michael: pitch 0, no effects — only resampling (none here) and the 1-sample delay.
        assert!(plain[skip..].iter().zip(&input[skip - 1..]).all(|(a, b)| (a - b).abs() < 1e-4));
    }
}
