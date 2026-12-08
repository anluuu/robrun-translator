//! English text → speech with Kokoro (ONNX Runtime: CUDA in the NVIDIA build, DirectML in the AMD
//! build, the CPU if DirectML fails) and espeak-ng phonemes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use ort::environment::Environment;
use ort::session::Session;
use ort::session::builder::SessionBuilder;
use ort::value::Tensor;

use crate::audio_types::Audio;
use crate::espeak::Espeak;
use crate::profiles::Profile;
use crate::voices::{STYLE_DIM, VoiceStyles};
use crate::{DataDir, EngineError};

pub const TTS_RATE: u32 = 24_000;
const SILENCE_LEVEL: f32 = 0.01;
/// Silence kept before and after the speech. Longer runs are cut: they only add latency.
const SILENCE_MARGIN_S: f32 = 0.03;

/// ONNX Runtime allows one environment per process, so it is created once and shared.
static ORT_ENV: Mutex<Option<Environment>> = Mutex::new(None);
/// Kokoro's phoneme → token table (small and fixed, so it ships inside the program).
const VOCAB: &str = include_str!("../assets/kokoro-vocab.json");

fn model_err(what: impl std::fmt::Display) -> EngineError {
    EngineError::Model(format!("Kokoro: {what}"))
}

fn ort_env(dll: &Path) -> Result<Environment, EngineError> {
    let mut slot = ORT_ENV.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(env) = slot.as_ref() {
        return Ok(env.clone());
    }
    if !dll.is_file() {
        return Err(EngineError::Runtime(format!("falta {}", dll.display())));
    }
    let env = ort::init_from(dll)
        .map_err(|e| EngineError::Runtime(format!("ONNX Runtime não carregou {}: {e}", dll.display())))?
        .with_name("rrt")
        .build()
        .map_err(|e| EngineError::Runtime(format!("ONNX Runtime: {e}")))?;
    *slot = Some(env.clone());
    Ok(env)
}

/// Cuts silence longer than the margin at both ends, keeping `SILENCE_MARGIN_S` of it.
fn trim_silence(samples: &[f32], rate: u32) -> &[f32] {
    let margin = (SILENCE_MARGIN_S * rate as f32) as usize;
    let Some(first) = samples.iter().position(|s| s.abs() >= SILENCE_LEVEL) else {
        return &samples[..0];
    };
    let last = samples.iter().rposition(|s| s.abs() >= SILENCE_LEVEL).unwrap_or(first);
    let start = first.saturating_sub(margin);
    let end = (last + 1 + margin).min(samples.len());
    &samples[start..end]
}

/// How a phrase is spoken: Kokoro voice, speed and pitch (semitones).
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceSpec {
    pub voice: String,
    pub speed: f32,
    pub pitch: i32,
}

impl From<&Profile> for VoiceSpec {
    fn from(p: &Profile) -> VoiceSpec {
        VoiceSpec { voice: p.voice.clone(), speed: p.speed, pitch: p.pitch }
    }
}

const KOKORO_SPEED_RANGE: (f32, f32) = (0.4, 2.5);

/// Pitch without changing speed: Kokoro speaks slower by `r = 2^(pitch/12)`, and the clip is
/// labelled `24000·r` Hz, so playback (resampled to the device) is `r` times faster and higher.
/// Returns (Kokoro speed, output rate rounded to 100 Hz).
pub fn pitch_plan(speed: f32, pitch: i32) -> (f32, u32) {
    let r = 2f32.powf(pitch as f32 / 12.0);
    let kokoro_speed = (speed / r).clamp(KOKORO_SPEED_RANGE.0, KOKORO_SPEED_RANGE.1);
    let rate = ((TTS_RATE as f32 * r / 100.0).round() * 100.0) as u32;
    (kokoro_speed, rate)
}

pub struct Tts {
    session: Session,
    provider: TtsProvider,
    espeak: Espeak,
    vocab: HashMap<char, i64>,
    voices_file: PathBuf,
    /// Loaded on first use.
    voices: HashMap<String, VoiceStyles>,
}

/// Where Kokoro runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TtsProvider {
    Cuda,
    DirectMl,
    Cpu,
}

const CPU_VOICE: &str = "A voz está rodando no processador: pode sair mais devagar.";

/// What the window tells the player about where the voice runs (only the slow case).
pub fn provider_warning(p: TtsProvider) -> Option<&'static str> {
    (p == TtsProvider::Cpu).then_some(CPU_VOICE)
}

/// `primary`, or `fallback` if it fails. The bool is true when the fallback was used.
pub fn open_with_fallback<T>(
    primary: impl FnOnce() -> Result<T, EngineError>,
    fallback: impl FnOnce() -> Result<T, EngineError>,
) -> Result<(T, bool), EngineError> {
    match primary() {
        Ok(v) => Ok((v, false)),
        Err(first) => match fallback() {
            Ok(v) => Ok((v, true)),
            Err(second) => Err(model_err(format!("na placa de vídeo: {first}; no processador: {second}"))),
        },
    }
}

/// Opens with `on_card` and warms up; if either fails, opens with `on_cpu` and warms up there.
/// The bool is true when the CPU was used.
pub fn warm_or_cpu<T>(
    on_card: impl FnOnce() -> Result<T, EngineError>,
    on_cpu: impl FnOnce() -> Result<T, EngineError>,
    warm: impl Fn(&mut T) -> Result<(), EngineError>,
) -> Result<(T, bool), EngineError> {
    open_with_fallback(
        || {
            let mut t = on_card()?;
            warm(&mut t)?;
            Ok(t)
        },
        || {
            let mut t = on_cpu()?;
            warm(&mut t)?;
            Ok(t)
        },
    )
}

fn commit(mut builder: SessionBuilder, model: &Path) -> Result<Session, EngineError> {
    builder.commit_from_file(model).map_err(|e| model_err(format!("{}: {e}", model.display())))
}

#[cfg(feature = "nvidia")]
fn open_session(env: &Environment, model: &Path, _adapter: Option<u32>) -> Result<(Session, TtsProvider), EngineError> {
    use ort::ep::cuda::ConvAlgorithmSearch;
    use ort::ep::{ArenaExtendStrategy, CUDA};
    let cuda = CUDA::default()
        .with_arena_extend_strategy(ArenaExtendStrategy::SameAsRequested)
        .with_conv_algorithm_search(ConvAlgorithmSearch::Default)
        .with_conv_max_workspace(false)
        .build()
        .error_on_failure();
    let builder = Session::builder(env)
        .map_err(model_err)?
        .with_execution_providers([cuda])
        .map_err(|e| EngineError::Runtime(format!("CUDA no ONNX Runtime: {e}")))?;
    Ok((commit(builder, model)?, TtsProvider::Cuda))
}

/// DirectML on the card `adapter` (DXGI index; None = the default card), checked with one short
/// run; if anything fails, the CPU. DirectML cannot run with memory patterns or parallel execution.
#[cfg(feature = "amd")]
fn open_session(env: &Environment, model: &Path, adapter: Option<u32>) -> Result<(Session, TtsProvider), EngineError> {
    let on_card = || -> Result<Session, EngineError> {
        let mut dml = ort::ep::DirectML::default();
        if let Some(index) = adapter {
            dml = dml.with_device_id(index as i32);
        }
        let builder = Session::builder(env)
            .map_err(model_err)?
            .with_memory_pattern(false)
            .map_err(model_err)?
            .with_parallel_execution(false)
            .map_err(model_err)?
            .with_execution_providers([dml.build().error_on_failure()])
            .map_err(|e| EngineError::Runtime(format!("DirectML no ONNX Runtime: {e}")))?;
        let mut session = commit(builder, model)?;
        probe(&mut session)?;
        Ok(session)
    };
    let on_cpu = || commit(Session::builder(env).map_err(model_err)?, model);
    let (session, fell_back) = open_with_fallback(on_card, on_cpu)?;
    Ok((session, if fell_back { TtsProvider::Cpu } else { TtsProvider::DirectMl }))
}

/// One tiny synthesis, so a card that opens the session but cannot run it is caught at load.
#[cfg(feature = "amd")]
fn probe(session: &mut Session) -> Result<(), EngineError> {
    let tokens = Tensor::from_array(([1usize, 3], vec![0i64, 50, 0])).map_err(model_err)?;
    let style = Tensor::from_array(([1usize, STYLE_DIM], vec![0f32; STYLE_DIM])).map_err(model_err)?;
    let speed = Tensor::from_array(([1usize], vec![1.0f32])).map_err(model_err)?;
    session
        .run(ort::inputs!["tokens" => tokens, "style" => style, "speed" => speed])
        .map(drop)
        .map_err(|e| model_err(format!("teste na placa de vídeo: {e}")))
}

impl Tts {
    /// `adapter`: the DXGI index of the card DirectML should use (AMD build; the NVIDIA build ignores it).
    pub fn load(dir: &DataDir, adapter: Option<u32>) -> Result<Tts, EngineError> {
        Tts::load_with(dir, |env, model| open_session(env, model, adapter))
    }

    /// Kokoro on the CPU only (the AMD build's fallback).
    #[cfg(feature = "amd")]
    fn load_on_cpu(dir: &DataDir) -> Result<Tts, EngineError> {
        Tts::load_with(dir, |env, model| Ok((commit(Session::builder(env).map_err(model_err)?, model)?, TtsProvider::Cpu)))
    }

    /// `load`, then the warm-up phrase in `spec`'s voice. In the AMD build a warm-up that fails on
    /// the card reopens Kokoro on the CPU (the probe in `load` only catches the cards that fail at once).
    pub fn load_warm(dir: &DataDir, adapter: Option<u32>, spec: &VoiceSpec) -> Result<Tts, EngineError> {
        #[cfg(feature = "amd")]
        {
            let (tts, _) = warm_or_cpu(|| Tts::load(dir, adapter), || Tts::load_on_cpu(dir), |t: &mut Tts| t.warm_up(spec))?;
            Ok(tts)
        }
        #[cfg(feature = "nvidia")]
        {
            let mut tts = Tts::load(dir, adapter)?;
            tts.warm_up(spec)?;
            Ok(tts)
        }
    }

    fn load_with(
        dir: &DataDir,
        open: impl FnOnce(&Environment, &Path) -> Result<(Session, TtsProvider), EngineError>,
    ) -> Result<Tts, EngineError> {
        let voices_file = dir.kokoro_voices();
        if !voices_file.is_file() {
            return Err(model_err(format!("não encontrei {}", voices_file.display())));
        }
        let vocab_json: HashMap<String, i64> =
            serde_json::from_str(VOCAB).map_err(|e| model_err(format!("vocabulário da Kokoro: {e}")))?;
        let vocab = vocab_json.into_iter().filter_map(|(k, v)| k.chars().next().map(|c| (c, v))).collect();
        let espeak = Espeak::load(&dir.espeak_dll(), &dir.espeak_data_parent(), "en-us")?;

        let model = dir.kokoro_model();
        if !model.is_file() {
            return Err(model_err(format!("não encontrei {}", model.display())));
        }
        let env = ort_env(&dir.runtime_dir().join("onnxruntime.dll"))?;
        let (session, provider) = open(&env, &model)?;
        Ok(Tts { session, provider, espeak, vocab, voices_file, voices: HashMap::new() })
    }

    pub fn provider(&self) -> TtsProvider {
        self.provider
    }

    fn styles(&mut self, voice: &str) -> Result<&VoiceStyles, EngineError> {
        if !self.voices.contains_key(voice) {
            let styles = VoiceStyles::load(&self.voices_file, voice)?;
            self.voices.insert(voice.to_string(), styles);
        }
        Ok(&self.voices[voice])
    }

    pub fn synthesize(&mut self, text: &str, spec: &VoiceSpec) -> Result<Audio, EngineError> {
        let (kokoro_speed, rate) = pitch_plan(spec.speed, spec.pitch);
        let phonemes = self.espeak.phonemize(text)?;
        let mut ids = vec![0i64];
        ids.extend(phonemes.chars().filter_map(|c| self.vocab.get(&c).copied()));
        let n_tokens = ids.len() - 1;
        if n_tokens == 0 {
            return Ok(Audio { samples: Vec::new(), rate });
        }
        ids.push(0);
        let style = self.styles(&spec.voice)?.for_tokens(n_tokens).to_vec();
        let n = ids.len();
        let tokens = Tensor::from_array(([1usize, n], ids)).map_err(model_err)?;
        let style = Tensor::from_array(([1usize, STYLE_DIM], style)).map_err(model_err)?;
        let speed = Tensor::from_array(([1usize], vec![kokoro_speed])).map_err(model_err)?;
        let outputs = self
            .session
            .run(ort::inputs!["tokens" => tokens, "style" => style, "speed" => speed])
            .map_err(model_err)?;
        let (_, audio) = outputs["audio"].try_extract_tensor::<f32>().map_err(model_err)?;
        Ok(Audio { samples: trim_silence(audio, TTS_RATE).to_vec(), rate })
    }

    pub fn warm_up(&mut self, spec: &VoiceSpec) -> Result<(), EngineError> {
        self.synthesize("Ready.", spec).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_long_silence_keeping_margin() {
        let rate = 1000; // 30 ms margin = 30 samples
        let mut s = vec![0.0; 200];
        s.extend([0.5; 100]);
        s.extend(vec![0.001; 300]);
        let out = trim_silence(&s, rate);
        assert_eq!(out.len(), 30 + 100 + 30);
        assert_eq!(out[30], 0.5);
    }

    #[test]
    fn short_silence_is_kept() {
        let mut s = vec![0.0; 10];
        s.extend([0.5; 50]);
        assert_eq!(trim_silence(&s, 1000).len(), 60);
    }

    #[test]
    fn all_silence_gives_nothing() {
        assert!(trim_silence(&[0.0; 100], 1000).is_empty());
    }

    #[test]
    fn pitch_plan_is_identity_at_zero() {
        assert_eq!(pitch_plan(1.0, 0), (1.0, 24_000));
    }

    #[test]
    fn pitch_plan_octaves() {
        assert_eq!(pitch_plan(1.0, 12), (0.5, 48_000));
        assert_eq!(pitch_plan(1.0, -12), (2.0, 12_000));
    }

    #[test]
    fn pitch_plan_clamps_kokoro_speed() {
        assert_eq!(pitch_plan(2.0, -12).0, 2.5);
        assert_eq!(pitch_plan(0.5, 12).0, 0.4);
    }

    #[test]
    fn pitch_plan_rate_is_a_multiple_of_100() {
        for p in -12..=12 {
            let (_, rate) = pitch_plan(1.0, p);
            assert_eq!(rate % 100, 0, "{p}");
            let exact = 24_000.0 * 2f64.powf(p as f64 / 12.0);
            let off_semitones = 12.0 * (rate as f64 / exact).log2().abs();
            assert!(off_semitones < 0.1, "{p}: {off_semitones}");
        }
    }

    #[test]
    fn voice_spec_comes_from_the_profile() {
        let book = crate::ProfileBook::defaults();
        let spec = VoiceSpec::from(&book.profiles[1]);
        assert_eq!(spec, VoiceSpec { voice: "am_adam".into(), speed: 1.0, pitch: -4 });
    }

    #[test]
    fn primary_kept_when_it_works() {
        let (v, fell_back) = open_with_fallback(|| Ok(1), || Ok(2)).unwrap();
        assert_eq!((v, fell_back), (1, false));
    }

    #[test]
    fn probe_failure_falls_back_to_cpu() {
        // The DirectML session opened, but its probe run failed.
        let (v, fell_back) = open_with_fallback(|| Err(EngineError::Model("probe".into())), || Ok(2)).unwrap();
        assert_eq!((v, fell_back), (2, true));
    }

    #[test]
    fn both_failing_reports_both() {
        let e = open_with_fallback::<()>(|| Err(EngineError::Runtime("dml".into())), || Err(EngineError::Model("cpu".into())))
            .unwrap_err()
            .to_string();
        assert!(e.contains("dml") && e.contains("cpu"), "{e}");
    }

    #[test]
    fn warm_up_failure_on_the_card_reopens_on_the_cpu() {
        // The card's session opened (and passed its probe), but the real warm-up phrase failed.
        let warm = |t: &mut &str| if *t == "card" { Err(EngineError::Model("warm-up".into())) } else { Ok(()) };
        let (t, fell_back) = warm_or_cpu(|| Ok("card"), || Ok("cpu"), warm).unwrap();
        assert_eq!((t, fell_back), ("cpu", true));
        let (t, fell_back) = warm_or_cpu(|| Ok("cpu"), || Ok("never"), warm).unwrap();
        assert_eq!((t, fell_back), ("cpu", false));
    }

    #[test]
    fn only_the_cpu_voice_warns() {
        assert_eq!(provider_warning(TtsProvider::Cpu), Some("A voz está rodando no processador: pode sair mais devagar."));
        assert_eq!(provider_warning(TtsProvider::DirectMl), None);
        assert_eq!(provider_warning(TtsProvider::Cuda), None);
    }

    /// The DirectML rewrite (scripts/patch-kokoro-dml.py) must not change Kokoro's output.
    /// Needs RRT_DATA_DIR with both models (amd-data links the original next to the -dml copy).
    #[cfg(feature = "amd")]
    #[test]
    #[ignore = "needs the data dir with both Kokoro models"]
    fn patched_kokoro_matches_the_original_on_cpu() {
        use crate::gpu::Gpu;
        let dir = DataDir::resolve();
        let env = ort_env(&dir.runtime_dir().join("onnxruntime.dll")).unwrap();
        let styles = VoiceStyles::load(&dir.kokoro_voices(), "am_michael").unwrap();
        let run = |model: PathBuf| -> Vec<f32> {
            // No provider registered: ONNX Runtime runs on the CPU.
            let mut session = Session::builder(&env).unwrap().commit_from_file(&model).unwrap();
            let mut ids = vec![0i64];
            ids.extend(50..90);
            ids.push(0);
            let n = ids.len();
            let tokens = Tensor::from_array(([1usize, n], ids)).unwrap();
            let style = Tensor::from_array(([1usize, STYLE_DIM], styles.for_tokens(1).to_vec())).unwrap();
            let speed = Tensor::from_array(([1usize], vec![1.0f32])).unwrap();
            let outputs = session.run(ort::inputs!["tokens" => tokens, "style" => style, "speed" => speed]).unwrap();
            outputs["audio"].try_extract_tensor::<f32>().unwrap().1.to_vec()
        };
        let original = run(dir.kokoro_model_for(Gpu::Nvidia));
        let patched = run(dir.kokoro_model_for(Gpu::Amd));
        assert_eq!(original.len(), patched.len());
        let max_diff = original.iter().zip(&patched).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert_eq!(max_diff, 0.0);
    }
}
