//! Portuguese speech → English text with whisper.cpp on the GPU.

use std::path::Path;

use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState, WhisperVadContext,
    WhisperVadContextParams, WhisperVadParams,
};

use crate::EngineError;
use crate::audio_types::Audio;

pub const ASR_RATE: u32 = 16_000;

#[derive(Debug, Clone, PartialEq)]
pub struct AsrResult {
    pub text: String,
    pub no_speech_prob: f32,
}

/// `has_speech` is the VAD verdict (None if VAD failed). No speech → nothing to send.
fn vad_gate(whisper: AsrResult, has_speech: Option<bool>) -> AsrResult {
    match has_speech {
        Some(false) => AsrResult { text: String::new(), no_speech_prob: 1.0 },
        _ => whisper,
    }
}

/// Speech segments as (start, end) in seconds, or None if VAD failed.
fn speech_segments(vad: &mut WhisperVadContext, samples: &[f32]) -> Option<Vec<(f32, f32)>> {
    let segments = vad.segments_from_samples(WhisperVadParams::new(), samples).ok()?;
    Some(segments.map(|s| (s.start / 100.0, s.end / 100.0)).collect())
}

pub struct Asr {
    state: WhisperState,
    /// Silero VAD, run alongside Whisper as a silence gate (not through FullParams: whisper-rs
    /// calls whisper_full_with_state, which ignores the VAD flag, so silence came back as
    /// "The End"). Run in parallel because on CPU it costs 50–160 ms per phrase.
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
        vp.set_use_gpu(false); // tiny model; on CUDA whisper.cpp aborts (ggml-backend: leaf_0 cannot run)
        let vad = WhisperVadContext::new(&vad_model.to_string_lossy(), vp)
            .map_err(|e| EngineError::Model(format!("VAD não carregou {}: {e:?}", vad_model.display())))?;
        Ok(Asr { state, vad })
    }

    pub fn translate(&mut self, audio: &Audio, hint: Option<&str>) -> Result<AsrResult, EngineError> {
        self.run(audio, hint, true)
    }

    /// Without the VAD step: only for measuring what VAD costs (benchmark --no-vad).
    pub fn translate_without_vad(&mut self, audio: &Audio, hint: Option<&str>) -> Result<AsrResult, EngineError> {
        self.run(audio, hint, false)
    }

    /// Only the VAD step: seconds of speech it finds.
    pub fn speech_seconds(&mut self, audio: &Audio) -> Result<f32, EngineError> {
        let segments = speech_segments(&mut self.vad, &audio.samples)
            .ok_or_else(|| EngineError::Model("VAD falhou".into()))?;
        Ok(segments.iter().map(|(a, b)| b - a).sum())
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
        let samples = &audio.samples;
        let state = &mut self.state;
        let vad_ctx = &mut self.vad;
        let (whisper, has_speech) = std::thread::scope(|scope| {
            let gate = vad.then(|| scope.spawn(move || speech_segments(vad_ctx, samples).map(|s| !s.is_empty())));
            let whisper = decode(state, p, samples);
            (whisper, gate.map(|g| g.join().ok().flatten()))
        });
        let whisper = whisper?;
        Ok(match has_speech {
            Some(verdict) => vad_gate(whisper, verdict),
            None => whisper,
        })
    }
}

fn decode(state: &mut WhisperState, p: FullParams, samples: &[f32]) -> Result<AsrResult, EngineError> {
    state.full(p, samples).map_err(|e| EngineError::Model(format!("Whisper falhou: {e:?}")))?;
    let mut parts = Vec::new();
    let mut prob_sum = 0.0;
    for i in 0..state.full_n_segments() {
        if let Some(seg) = state.get_segment(i) {
            parts.push(seg.to_str_lossy().map_err(|e| EngineError::Model(format!("{e:?}")))?.trim().to_string());
            prob_sum += seg.no_speech_probability();
        }
    }
    let no_speech_prob = if parts.is_empty() { 1.0 } else { prob_sum / parts.len() as f32 };
    Ok(AsrResult { text: parts.join(" ").trim().to_string(), no_speech_prob })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(text: &str) -> AsrResult {
        AsrResult { text: text.into(), no_speech_prob: 0.01 }
    }

    #[test]
    fn no_speech_drops_whatever_whisper_heard() {
        let r = vad_gate(heard("The End"), Some(false));
        assert_eq!(r, AsrResult { text: String::new(), no_speech_prob: 1.0 });
    }

    #[test]
    fn speech_keeps_whisper_text() {
        assert_eq!(vad_gate(heard("Push now"), Some(true)), heard("Push now"));
    }

    #[test]
    fn vad_failure_keeps_whisper_text() {
        // The text filters still run afterwards; losing a phrase to a VAD hiccup is worse.
        assert_eq!(vad_gate(heard("Push now"), None), heard("Push now"));
    }
}
