//! Playback: the English voice goes to the virtual cable (the game hears it) and to the headset.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use cpal::traits::DeviceTrait;
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};

use crate::EngineError;
use crate::audio_types::Audio;
use crate::devices::{StreamGuard, find_device, hold_stream, stream_error_is_fatal};
use crate::resample::resample;

pub trait Sink: Send {
    /// Blocks until the whole clip has gone to the device.
    fn play(&mut self, audio: &Audio) -> Result<(), EngineError>;
}

/// If the device stops taking samples for this long, it is treated as gone.
const STALL: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(5);

/// A persistent output stream fed from a ring buffer; silence when there is nothing to play.
pub struct DeviceSink {
    name: String,
    prod: HeapProd<f32>,
    rate: u32,
    volume: f32,
    failed: Arc<AtomicBool>,
    _stream: StreamGuard,
}

impl DeviceSink {
    pub fn open(device: &str, volume: f32) -> Result<DeviceSink, EngineError> {
        let name = device.to_string();
        let failed = Arc::new(AtomicBool::new(false));
        let flag = failed.clone();
        let (stream, (prod, rate)) = hold_stream(move || {
            let device = find_device(&name, true)?;
            let config = device
                .default_output_config()
                .map_err(|e| EngineError::Device(format!("saída {name}: {e}")))?;
            let rate = config.sample_rate();
            let (prod, cons) = HeapRb::<f32>::new(rate as usize / 2).split();
            let channels = config.channels() as usize;
            let cfg = config.config();
            let stream = match config.sample_format() {
                SampleFormat::F32 => output_stream::<f32>(&device, &cfg, channels, cons, flag),
                SampleFormat::I16 => output_stream::<i16>(&device, &cfg, channels, cons, flag),
                SampleFormat::I32 => output_stream::<i32>(&device, &cfg, channels, cons, flag),
                other => return Err(EngineError::Device(format!("saída {name}: formato {other} não suportado"))),
            }
            .map_err(|e| EngineError::Device(format!("saída {name}: {e}")))?;
            Ok((stream, (prod, rate)))
        })?;
        Ok(DeviceSink { name: device.to_string(), prod, rate, volume, failed, _stream: stream })
    }

    fn check(&self, last_progress: Instant) -> Result<(), EngineError> {
        if self.failed.load(Ordering::Relaxed) || last_progress.elapsed() > STALL {
            return Err(EngineError::Device(format!("{} parou de tocar", self.name)));
        }
        Ok(())
    }
}

impl Sink for DeviceSink {
    fn play(&mut self, audio: &Audio) -> Result<(), EngineError> {
        let mut samples = resample(audio, self.rate).samples;
        samples.iter_mut().for_each(|s| *s *= self.volume);
        let mut sent = 0;
        let mut last_progress = Instant::now();
        while sent < samples.len() {
            let n = self.prod.push_slice(&samples[sent..]);
            if n > 0 {
                sent += n;
                last_progress = Instant::now();
            } else {
                self.check(last_progress)?;
                std::thread::sleep(POLL);
            }
        }
        let mut left = self.prod.occupied_len();
        while left > 0 {
            std::thread::sleep(POLL);
            let now_left = self.prod.occupied_len();
            if now_left < left {
                last_progress = Instant::now();
            }
            left = now_left;
            self.check(last_progress)?;
        }
        Ok(())
    }
}

fn output_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    mut cons: HeapCons<f32>,
    failed: Arc<AtomicBool>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample + FromSample<f32>,
{
    let mut mono: Vec<f32> = Vec::new();
    device.build_output_stream::<T, _, _>(
        *config,
        move |data: &mut [T], _| {
            let frames = data.len() / channels.max(1);
            mono.resize(frames, 0.0);
            let got = cons.pop_slice(&mut mono);
            mono[got..].fill(0.0);
            for (frame, &s) in data.chunks_exact_mut(channels.max(1)).zip(mono.iter()) {
                frame.fill(s.to_sample::<T>());
            }
        },
        move |e| {
            eprintln!("saída de áudio: {e}");
            if stream_error_is_fatal(e.kind()) {
                failed.store(true, Ordering::Relaxed);
            }
        },
        None,
    )
}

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

struct Item {
    audio: Audio,
    route: Route,
    on_start: Option<OnceFn>,
    on_done: Option<OnceFn>,
}

const NO_HEADSET: &str = "Sem fone configurado: o teste só toca no fone, nada foi para o jogo.";

/// Plays clips one after another (FIFO) on the cable and the headset at the same time.
pub struct DualPlayer {
    tx: mpsc::Sender<Item>,
}

impl DualPlayer {
    pub fn new(
        cable: Box<dyn Sink>,
        headset: Option<Box<dyn Sink>>,
        warn: impl Fn(String) + Send + Sync + 'static,
    ) -> DualPlayer {
        let (tx, rx) = mpsc::channel::<Item>();
        std::thread::Builder::new()
            .name("player".into())
            .spawn(move || {
                let mut cable = cable;
                let mut headset = headset;
                for item in rx {
                    if let Some(f) = item.on_start {
                        f();
                    }
                    let audio = &item.audio;
                    let headset_result = match item.route {
                        Route::Game => {
                            let (cable_result, headset_result) = std::thread::scope(|scope| {
                                let h = headset.as_mut().map(|sink| scope.spawn(move || sink.play(audio)));
                                let c = cable.play(audio);
                                let h = h.map(|h| {
                                    h.join().unwrap_or_else(|_| Err(EngineError::Device("travou".into())))
                                });
                                (c, h)
                            });
                            if let Err(e) = cable_result {
                                warn(format!("CABLE falhou: {e}"));
                            }
                            headset_result
                        }
                        Route::HeadsetOnly => {
                            let result = headset.as_mut().map(|sink| sink.play(audio));
                            if result.is_none() {
                                warn(NO_HEADSET.to_string());
                            }
                            result
                        }
                    };
                    if let Some(Err(e)) = headset_result {
                        warn(format!("Fone falhou: {e}. Seguindo só no CABLE."));
                        headset = None;
                    }
                    if let Some(f) = item.on_done {
                        f();
                    }
                }
            })
            .expect("spawn player thread");
        DualPlayer { tx }
    }
}

impl Player for DualPlayer {
    fn enqueue(&self, audio: Audio, route: Route, on_start: Option<OnceFn>, on_done: Option<OnceFn>) {
        let _ = self.tx.send(Item { audio, route, on_start, on_done });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::*;
    use crate::devices::{default_device_names, list_devices, resolve_all};
    use crate::{DataDir, Settings};

    /// Headset only: never opens the CABLE (the game could be listening).
    #[test]
    #[ignore = "audio"]
    fn beep_on_headset() {
        let s = Settings::load(&DataDir::resolve().settings_file()).unwrap();
        let (def_in, def_out) = default_device_names();
        let d = resolve_all(&s, &list_devices(), def_in.as_deref(), def_out.as_deref()).unwrap();
        let headset = d.headset.unwrap();
        assert_ne!(headset, d.cable);
        assert!(!headset.to_uppercase().contains("CABLE"), "{headset}");
        let mut sink = DeviceSink::open(&headset, 0.3).unwrap();
        let rate = 48_000;
        let samples = (0..(rate as f32 * 0.3) as usize)
            .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.5)
            .collect();
        let started = std::time::Instant::now();
        sink.play(&Audio { samples, rate }).unwrap();
        let took = started.elapsed();
        assert!(took >= Duration::from_millis(200) && took < Duration::from_secs(2), "{took:?}");
    }

    type Log = Arc<Mutex<Vec<String>>>;

    struct FakeSink {
        label: &'static str,
        log: Log,
    }
    impl Sink for FakeSink {
        fn play(&mut self, audio: &Audio) -> Result<(), EngineError> {
            self.log.lock().unwrap().push(format!("{} {}", self.label, audio.samples[0]));
            Ok(())
        }
    }

    struct FailingSink;
    impl Sink for FailingSink {
        fn play(&mut self, _: &Audio) -> Result<(), EngineError> {
            Err(EngineError::Device("desconectado".into()))
        }
    }

    fn clip(id: f32) -> Audio {
        Audio { samples: vec![id; 4], rate: 24_000 }
    }

    /// Enqueues clips 1..=n, logging start/done, and waits for the last one.
    fn run(player: &DualPlayer, log: &Log, n: usize) {
        run_on(player, log, n, Route::Game)
    }

    fn run_on(player: &DualPlayer, log: &Log, n: usize, route: Route) {
        let (tx, rx) = mpsc::channel();
        for i in 1..=n {
            let (l1, l2) = (log.clone(), log.clone());
            let tx = tx.clone();
            player.enqueue(
                clip(i as f32),
                route,
                Some(Box::new(move || l1.lock().unwrap().push(format!("start {i}")))),
                Some(Box::new(move || {
                    l2.lock().unwrap().push(format!("done {i}"));
                    tx.send(()).unwrap();
                })),
            );
        }
        for _ in 0..n {
            rx.recv_timeout(Duration::from_secs(5)).expect("on_done not called");
        }
    }

    #[test]
    fn plays_in_order_and_calls_callbacks() {
        let log = Log::default();
        let player = DualPlayer::new(Box::new(FakeSink { label: "cable", log: log.clone() }), None, |_| {});
        run(&player, &log, 2);
        assert_eq!(*log.lock().unwrap(), ["start 1", "cable 1", "done 1", "start 2", "cable 2", "done 2"]);
    }

    #[test]
    fn plays_on_both_outputs() {
        let log = Log::default();
        let player = DualPlayer::new(
            Box::new(FakeSink { label: "cable", log: log.clone() }),
            Some(Box::new(FakeSink { label: "headset", log: log.clone() })),
            |_| {},
        );
        run(&player, &log, 1);
        let log = log.lock().unwrap();
        assert!(log.contains(&"cable 1".to_string()) && log.contains(&"headset 1".to_string()), "{log:?}");
        assert_eq!(log.last().unwrap(), "done 1");
    }

    #[test]
    fn headset_failure_keeps_cable_and_warns_once() {
        let log = Log::default();
        let warnings = Log::default();
        let w = warnings.clone();
        let player = DualPlayer::new(
            Box::new(FakeSink { label: "cable", log: log.clone() }),
            Some(Box::new(FailingSink)),
            move |m| w.lock().unwrap().push(m),
        );
        run(&player, &log, 2);
        let log = log.lock().unwrap();
        assert_eq!(log.iter().filter(|l| l.starts_with("cable")).count(), 2, "{log:?}");
        assert_eq!(log.iter().filter(|l| l.starts_with("done")).count(), 2);
        let warnings = warnings.lock().unwrap();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].starts_with("Fone falhou"), "{warnings:?}");
    }

    #[test]
    fn headset_only_never_touches_the_cable() {
        let log = Log::default();
        let player = DualPlayer::new(
            Box::new(FakeSink { label: "cable", log: log.clone() }),
            Some(Box::new(FakeSink { label: "headset", log: log.clone() })),
            |_| {},
        );
        run_on(&player, &log, 1, Route::HeadsetOnly);
        assert_eq!(*log.lock().unwrap(), ["start 1", "headset 1", "done 1"]);
    }

    #[test]
    fn headset_only_without_headset_warns_and_finishes() {
        let log = Log::default();
        let warnings = Log::default();
        let w = warnings.clone();
        let player = DualPlayer::new(
            Box::new(FakeSink { label: "cable", log: log.clone() }),
            None,
            move |m| w.lock().unwrap().push(m),
        );
        run_on(&player, &log, 1, Route::HeadsetOnly);
        assert_eq!(*log.lock().unwrap(), ["start 1", "done 1"]);
        let warnings = warnings.lock().unwrap();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].starts_with("Sem fone"), "{warnings:?}");
    }

    #[test]
    fn cable_failure_warns_and_still_finishes() {
        let log = Log::default();
        let warnings = Log::default();
        let w = warnings.clone();
        let player = DualPlayer::new(Box::new(FailingSink), None, move |m| w.lock().unwrap().push(m));
        run(&player, &log, 1);
        assert_eq!(*log.lock().unwrap(), ["start 1", "done 1"]);
        assert_eq!(warnings.lock().unwrap().len(), 1);
    }
}
