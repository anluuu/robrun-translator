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

/// A GPU as whisper.cpp counts them for `gpu_device`: ggml's GPU and integrated-GPU devices, in order.
#[derive(Debug, Clone, PartialEq)]
pub struct GpuDevice {
    pub description: String,
    pub integrated: bool,
}

/// The GPUs whisper.cpp can run on (Vulkan devices in the AMD build, CUDA ones in the NVIDIA build).
/// Empty when the GPU backend finds none, e.g. no Vulkan 1.2 device. In the AMD build, call it only
/// when `pc::vulkan_present()`: vulkan-1.dll is delay-loaded and its absence would crash here.
pub fn whisper_gpu_devices() -> Vec<GpuDevice> {
    use std::ffi::CStr;
    use whisper_rs_sys::{
        ggml_backend_dev_count, ggml_backend_dev_description, ggml_backend_dev_get, ggml_backend_dev_type,
        ggml_backend_dev_type_GGML_BACKEND_DEVICE_TYPE_GPU as GPU, ggml_backend_dev_type_GGML_BACKEND_DEVICE_TYPE_IGPU as IGPU,
    };
    let mut list = Vec::new();
    // SAFETY: ggml's device registry is built once and lives for the whole process; the description
    // is a NUL-terminated string it owns, copied before the next call.
    unsafe {
        for i in 0..ggml_backend_dev_count() {
            let dev = ggml_backend_dev_get(i);
            let kind = ggml_backend_dev_type(dev);
            if kind != GPU && kind != IGPU {
                continue;
            }
            let text = ggml_backend_dev_description(dev);
            let description = if text.is_null() { String::new() } else { CStr::from_ptr(text).to_string_lossy().into_owned() };
            list.push(GpuDevice { description, integrated: kind == IGPU });
        }
    }
    list
}

/// whisper.cpp's `gpu_device` for the card the PC check picked (`card` = its DXGI name). Vulkan lists
/// cards in its own order, often the CPU's integrated GPU first; without a name match, the first
/// dedicated card; with only integrated ones, the first. None = no GPU device at all.
pub fn pick_whisper_device(devices: &[GpuDevice], card: Option<&str>) -> Option<i32> {
    if devices.is_empty() {
        return None;
    }
    let wanted = card.map(|c| c.trim().to_lowercase());
    let by_name = wanted.and_then(|w| devices.iter().position(|d| d.description.trim().to_lowercase() == w));
    let index = by_name.or_else(|| devices.iter().position(|d| !d.integrated)).unwrap_or(0);
    Some(index as i32)
}

/// The `gpu_device` this build passes to whisper.cpp. NVIDIA: 0 (CUDA's own order, as before).
/// AMD: the card named `card` on Vulkan; an error with the driver advice if Vulkan has no usable card.
pub fn whisper_device(card: Option<&str>) -> Result<i32, EngineError> {
    match crate::gpu::GPU {
        crate::gpu::Gpu::Nvidia => Ok(0),
        crate::gpu::Gpu::Amd => {
            let no_vulkan = || EngineError::Runtime(crate::setup::pc::NO_VULKAN.to_string());
            if !crate::setup::pc::vulkan_present() {
                return Err(no_vulkan());
            }
            pick_whisper_device(&whisper_gpu_devices(), card).ok_or_else(no_vulkan)
        }
    }
}

pub struct Asr {
    state: WhisperState,
    /// Silero VAD, run alongside Whisper as a silence gate (not through FullParams: whisper-rs
    /// calls whisper_full_with_state, which ignores the VAD flag, so silence came back as
    /// "The End"). Run in parallel because on CPU it costs 50–160 ms per phrase.
    vad: WhisperVadContext,
}

impl Asr {
    /// On whisper.cpp's first GPU (`gpu_device` 0).
    pub fn load(model: &Path, vad_model: &Path) -> Result<Asr, EngineError> {
        Asr::load_on(model, vad_model, 0)
    }

    /// On whisper.cpp's GPU number `gpu_device` (see `whisper_device`).
    pub fn load_on(model: &Path, vad_model: &Path, gpu_device: i32) -> Result<Asr, EngineError> {
        for p in [model, vad_model] {
            if !p.is_file() {
                return Err(EngineError::Model(format!("não encontrei {}", p.display())));
            }
        }
        whisper_rs::install_logging_hooks();
        let mut cp = WhisperContextParameters::default();
        cp.use_gpu = true;
        cp.gpu_device = gpu_device;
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

    fn dev(description: &str, integrated: bool) -> GpuDevice {
        GpuDevice { description: description.into(), integrated }
    }

    #[test]
    fn whisper_uses_the_card_the_pc_check_picked() {
        // A Ryzen 7000 desktop: the CPU's small Radeon is listed first.
        let devices = [dev("AMD Radeon(TM) Graphics", true), dev("AMD Radeon RX 6600", false)];
        assert_eq!(pick_whisper_device(&devices, Some("AMD Radeon RX 6600")), Some(1));
        assert_eq!(pick_whisper_device(&devices, Some("amd radeon rx 6600 ")), Some(1));
    }

    #[test]
    fn without_a_name_match_whisper_takes_the_first_dedicated_card() {
        let devices = [dev("AMD Radeon(TM) Graphics", true), dev("AMD Radeon RX 7600", false), dev("NVIDIA GeForce RTX 3060", false)];
        assert_eq!(pick_whisper_device(&devices, Some("Some other name")), Some(1));
        assert_eq!(pick_whisper_device(&devices, None), Some(1));
    }

    #[test]
    fn only_an_integrated_card_is_still_used() {
        assert_eq!(pick_whisper_device(&[dev("AMD Radeon(TM) Graphics", true)], None), Some(0));
    }

    #[test]
    #[ignore = "reads this PC's cards through the GPU backend (the owner's RTX 4060)"]
    fn whisper_device_is_the_pc_checks_card() {
        let adapters = crate::setup::pc::query_adapters();
        let card = crate::setup::pc::best_adapter(&adapters).unwrap();
        let devices = whisper_gpu_devices();
        println!("{devices:?}");
        let device = whisper_device(Some(&card.name)).unwrap();
        assert_eq!(devices[device as usize].description.trim().to_lowercase(), card.name.trim().to_lowercase());
    }

    #[test]
    fn no_vulkan_device_is_none() {
        assert_eq!(pick_whisper_device(&[], Some("AMD Radeon RX 6600")), None);
    }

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
