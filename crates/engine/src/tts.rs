//! English text → speech with Kokoro (ONNX Runtime on CUDA) and espeak-ng phonemes.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use ort::ep::cuda::ConvAlgorithmSearch;
use ort::ep::{ArenaExtendStrategy, CUDA};
use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;

use crate::audio_types::Audio;
use crate::espeak::Espeak;
use crate::voices::{STYLE_DIM, VoiceStyles};
use crate::{DataDir, EngineError};

pub const TTS_RATE: u32 = 24_000;
const SILENCE_LEVEL: f32 = 0.01;
/// Silence kept before and after the speech. Longer runs are cut: they only add latency.
const SILENCE_MARGIN_S: f32 = 0.03;

/// ONNX Runtime allows one environment per process, so it is created once and shared.
static ORT_ENV: Mutex<Option<Environment>> = Mutex::new(None);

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

pub struct Tts {
    session: Session,
    espeak: Espeak,
    vocab: HashMap<char, i64>,
    voice: VoiceStyles,
    speed: f32,
}

impl Tts {
    pub fn load(dir: &DataDir, voice: &str, speed: f32) -> Result<Tts, EngineError> {
        // Cheap checks first, so a typo in the voice name fails before the GPU is touched.
        let voice = VoiceStyles::load(&dir.kokoro_voices(), voice)?;
        let vocab_path = dir.kokoro_vocab();
        let vocab_text = std::fs::read_to_string(&vocab_path)
            .map_err(|e| model_err(format!("não li {}: {e}", vocab_path.display())))?;
        let vocab_json: HashMap<String, i64> =
            serde_json::from_str(&vocab_text).map_err(|e| model_err(format!("{}: {e}", vocab_path.display())))?;
        let vocab = vocab_json.into_iter().filter_map(|(k, v)| k.chars().next().map(|c| (c, v))).collect();
        let espeak = Espeak::load(&dir.espeak_dll(), &dir.espeak_data_parent(), "en-us")?;

        let model = dir.kokoro_model();
        if !model.is_file() {
            return Err(model_err(format!("não encontrei {}", model.display())));
        }
        let env = ort_env(&dir.runtime_dir().join("onnxruntime.dll"))?;
        let cuda = CUDA::default()
            .with_arena_extend_strategy(ArenaExtendStrategy::SameAsRequested)
            .with_conv_algorithm_search(ConvAlgorithmSearch::Default)
            .with_conv_max_workspace(false)
            .build()
            .error_on_failure();
        let session = Session::builder(&env)
            .map_err(model_err)?
            .with_execution_providers([cuda])
            .map_err(|e| EngineError::Runtime(format!("CUDA no ONNX Runtime: {e}")))?
            .commit_from_file(&model)
            .map_err(|e| model_err(format!("{}: {e}", model.display())))?;
        Ok(Tts { session, espeak, vocab, voice, speed })
    }

    pub fn synthesize(&mut self, text: &str) -> Result<Audio, EngineError> {
        let phonemes = self.espeak.phonemize(text)?;
        let mut ids = vec![0i64];
        ids.extend(phonemes.chars().filter_map(|c| self.vocab.get(&c).copied()));
        let n_tokens = ids.len() - 1;
        if n_tokens == 0 {
            return Ok(Audio { samples: Vec::new(), rate: TTS_RATE });
        }
        ids.push(0);
        let style = self.voice.for_tokens(n_tokens).to_vec();
        let n = ids.len();
        let tokens = Tensor::from_array(([1usize, n], ids)).map_err(model_err)?;
        let style = Tensor::from_array(([1usize, STYLE_DIM], style)).map_err(model_err)?;
        let speed = Tensor::from_array(([1usize], vec![self.speed])).map_err(model_err)?;
        let outputs = self
            .session
            .run(ort::inputs!["tokens" => tokens, "style" => style, "speed" => speed])
            .map_err(model_err)?;
        let (_, audio) = outputs["audio"].try_extract_tensor::<f32>().map_err(model_err)?;
        Ok(Audio { samples: trim_silence(audio, TTS_RATE).to_vec(), rate: TTS_RATE })
    }

    pub fn warm_up(&mut self) -> Result<(), EngineError> {
        self.synthesize("Ready.").map(|_| ())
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
}
