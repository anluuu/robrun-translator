//! Portuguese speech → English text with whisper.cpp on the GPU.

use std::path::Path;

use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState, WhisperVadContext,
    WhisperVadContextParams, WhisperVadParams,
};

use crate::EngineError;
use crate::audio_types::Audio;

pub const ASR_RATE: u32 = 16_000;
/// Silence put between kept speech segments (whisper.cpp does the same in its own VAD path).
const GAP_BETWEEN_SEGMENTS_S: f32 = 0.1;

/// Keeps only the speech parts. Segments are (start, end) in centiseconds, as whisper's VAD reports.
fn keep_speech(samples: &[f32], segments_cs: &[(f32, f32)]) -> Vec<f32> {
    let per_cs = ASR_RATE as f32 / 100.0;
    let gap = vec![0.0; (GAP_BETWEEN_SEGMENTS_S * ASR_RATE as f32) as usize];
    let mut out = Vec::new();
    for (i, &(start, end)) in segments_cs.iter().enumerate() {
        let a = ((start * per_cs) as usize).min(samples.len());
        let b = ((end * per_cs) as usize).clamp(a, samples.len());
        if i > 0 {
            out.extend_from_slice(&gap);
        }
        out.extend_from_slice(&samples[a..b]);
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct AsrResult {
    pub text: String,
    pub no_speech_prob: f32,
}

pub struct Asr {
    state: WhisperState,
    /// Run here, not through FullParams: whisper-rs calls whisper_full_with_state, which ignores
    /// the VAD flag, so silence would reach the decoder and come back as "The End".
    vad: WhisperVadContext,
}

impl Asr {
    pub fn load(model: &Path, vad_model: &Path) -> Result<Asr, EngineError> {
        for p in [model, vad_model] {
            if !p.is_file() {
                return Err(EngineError::Model(format!("não encontrei {}", p.display())));
            }
        }
        whisper_rs::install_logging_hooks();
        let mut cp = WhisperContextParameters::default();
        cp.use_gpu = true;
        cp.flash_attn = true;
        let ctx = WhisperContext::new_with_params(model, cp)
            .map_err(|e| EngineError::Model(format!("Whisper não carregou {}: {e:?}", model.display())))?;
        let state = ctx.create_state().map_err(|e| EngineError::Model(format!("Whisper: {e:?}")))?;
        let mut vp = WhisperVadContextParams::new();
        vp.set_n_threads(2);
        vp.set_use_gpu(false); // tiny model; keeps the GPU for Whisper and the game
        let vad = WhisperVadContext::new(&vad_model.to_string_lossy(), vp)
            .map_err(|e| EngineError::Model(format!("VAD não carregou {}: {e:?}", vad_model.display())))?;
        Ok(Asr { state, vad })
    }

    pub fn translate(&mut self, audio: &Audio, hint: Option<&str>) -> Result<AsrResult, EngineError> {
        self.run(audio, hint, true)
    }

    /// VAD off here: on noise it would drop everything and the decoder would never run.
    pub fn warm_up(&mut self) -> Result<(), EngineError> {
        let noise: Vec<f32> = (0..2 * ASR_RATE as usize)
            .map(|i| ((i.wrapping_mul(7919) % 1000) as f32 / 1000.0 - 0.5) * 0.02)
            .collect();
        let audio = Audio { samples: noise, rate: ASR_RATE };
        for _ in 0..2 {
            self.run(&audio, None, false)?;
        }
        Ok(())
    }

    fn run(&mut self, audio: &Audio, hint: Option<&str>, vad: bool) -> Result<AsrResult, EngineError> {
        if audio.rate != ASR_RATE {
            return Err(EngineError::Audio(format!("Whisper precisa de {ASR_RATE} Hz (veio {})", audio.rate)));
        }
        let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        p.set_language(Some("pt"));
        p.set_translate(true);
        p.set_no_context(true);
        p.set_no_timestamps(true);
        p.set_n_threads(4);
        p.set_print_progress(false);
        p.set_print_realtime(false);
        p.set_print_special(false);
        p.set_print_timestamps(false);
        if let Some(h) = hint {
            p.set_initial_prompt(h);
        }
        let speech;
        let samples: &[f32] = if vad {
            let segments: Vec<(f32, f32)> = self
                .vad
                .segments_from_samples(WhisperVadParams::new(), &audio.samples)
                .map_err(|e| EngineError::Model(format!("VAD falhou: {e:?}")))?
                .map(|s| (s.start, s.end))
                .collect();
            speech = keep_speech(&audio.samples, &segments);
            if speech.is_empty() {
                return Ok(AsrResult { text: String::new(), no_speech_prob: 1.0 });
            }
            &speech
        } else {
            &audio.samples
        };
        self.state.full(p, samples).map_err(|e| EngineError::Model(format!("Whisper falhou: {e:?}")))?;

        let n = self.state.full_n_segments();
        let mut parts = Vec::new();
        let mut prob_sum = 0.0;
        for i in 0..n {
            if let Some(seg) = self.state.get_segment(i) {
                parts.push(seg.to_str_lossy().map_err(|e| EngineError::Model(format!("{e:?}")))?.trim().to_string());
                prob_sum += seg.no_speech_probability();
            }
        }
        let no_speech_prob = if parts.is_empty() { 1.0 } else { prob_sum / parts.len() as f32 };
        Ok(AsrResult { text: parts.join(" ").trim().to_string(), no_speech_prob })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_speech_segments_with_a_gap() {
        let samples: Vec<f32> = (0..32_000).map(|i| i as f32).collect(); // 2 s
        // 0.10–0.20 s and 1.00–1.05 s
        let out = keep_speech(&samples, &[(10.0, 20.0), (100.0, 105.0)]);
        assert_eq!(out.len(), 1600 + 1600 + 800);
        assert_eq!(out[0], 1600.0);
        assert_eq!(out[1600], 0.0); // gap
        assert_eq!(out[3200], 16_000.0);
    }

    #[test]
    fn no_segments_keeps_nothing() {
        assert!(keep_speech(&[0.1; 16_000], &[]).is_empty());
    }

    #[test]
    fn segment_past_the_end_is_clamped() {
        assert_eq!(keep_speech(&[0.1; 1600], &[(5.0, 500.0)]).len(), 800);
    }
}
