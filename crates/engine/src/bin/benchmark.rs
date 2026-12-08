//! Stage 1 acceptance: time from "T released" to the first chunk synthesized, against the spec §9 targets.
//! Run: `cargo run -p rrt-engine --release --bin benchmark`

use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::time::Instant;

use rrt_engine::asr::{Asr, whisper_device};
use rrt_engine::audio_types::Audio;
use rrt_engine::gpu::{GPU, Gpu};
use rrt_engine::runtime::prepare_runtime;
use rrt_engine::setup::pc::{best_adapter, query_adapters};
use rrt_engine::text::split_chunks;
use rrt_engine::tts::{Tts, VoiceSpec};
use rrt_engine::{DataDir, EngineError, Glossary, ProfileBook};

const REPEATS: usize = 5;
/// (fixture, target for the median total in ms) — spec §9.
const PHRASES: [(&str, f64); 3] = [("pt_curta", 500.0), ("pt_media", 550.0), ("pt_longa", 900.0)];
const VRAM_TARGET_MB: f64 = 2000.0;

fn vram_used_mb() -> f64 {
    Command::new("nvidia-smi")
        .args(["--query-gpu=memory.used", "--format=csv,noheader,nounits"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok())
        .unwrap_or(f64::NAN)
}

fn fixture(name: &str) -> Result<Audio, String> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../tests/fixtures/{name}.wav"));
    let mut r = hound::WavReader::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let spec = r.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>(),
        hound::SampleFormat::Int => {
            let scale = (1i64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>().map(|s| s.map(|v| v as f32 / scale)).collect::<Result<_, _>>()
        }
    }
    .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Audio { samples, rate: spec.sample_rate })
}

/// (median, max)
fn stats(v: &mut [f64]) -> (f64, f64) {
    v.sort_by(|a, b| a.total_cmp(b));
    (v[v.len() / 2], v[v.len() - 1])
}

fn run() -> Result<bool, String> {
    let e = |e: EngineError| e.to_string();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let no_vad = args.iter().any(|a| a == "--no-vad");
    let diag = args.iter().any(|a| a == "--diag");
    let dir = DataDir::resolve();
    println!("Dados: {}{}", dir.root.display(), if no_vad { "  (sem VAD)" } else { "" });
    let vram_before = vram_used_mb();
    let t_load = Instant::now();
    prepare_runtime(&dir.runtime_dir()).map_err(e)?;
    let hint = if args.iter().any(|a| a == "--no-hint") {
        None
    } else {
        Glossary::load(&dir.glossary_file()).map_err(e)?.hint()
    };
    if diag {
        println!("Dica do glossário ({} caracteres): {:?}", hint.as_deref().map_or(0, str::len), hint);
    }
    let profile = match args.iter().position(|a| a == "--profile") {
        Some(i) => {
            let name = args.get(i + 1).ok_or_else(|| "--profile precisa de um nome".to_string())?;
            let book = ProfileBook::load(&dir.profiles_file()).map_err(e)?;
            book.profiles.into_iter().find(|p| &p.name == name).ok_or(format!("perfil {name} não existe"))?
        }
        None => ProfileBook::defaults().profiles.remove(0),
    };
    println!("Perfil: {} ({}, velocidade {}, tom {:+})", profile.name, profile.voice, profile.speed, profile.pitch);
    let spec = VoiceSpec::from(&profile);
    let card = match GPU {
        Gpu::Amd => best_adapter(&query_adapters()).cloned(),
        Gpu::Nvidia => None,
    };
    let device = whisper_device(card.as_ref().map(|c| c.name.as_str())).map_err(e)?;
    let mut asr = Asr::load_on(&dir.whisper_model(), &dir.vad_model(), device).map_err(e)?;
    asr.warm_up().map_err(e)?;
    let mut tts = Tts::load_warm(&dir, card.as_ref().map(|c| c.index), &spec).map_err(e)?;
    println!("Whisper no dispositivo {device}; Kokoro em: {:?}", tts.provider());
    let load_ms = t_load.elapsed().as_secs_f64() * 1000.0;
    let vram_delta = vram_used_mb() - vram_before;

    println!("\n{:<10}{:>12}{:>12}{:>14}{:>10}", "frase", "asr", "tts", "total", "meta");
    let mut passed = true;
    for (name, target) in PHRASES {
        let audio = fixture(name)?;
        let (mut asr_ms, mut tts_ms, mut total_ms) = (vec![], vec![], vec![]);
        let mut last = (String::new(), String::new());
        if diag {
            let t = Instant::now();
            let kept = asr.speech_seconds(&audio).map_err(e)?;
            println!(
                "   VAD sozinho: {:.0} ms, fala mantida {kept:.2} s de {:.2} s",
                t.elapsed().as_secs_f64() * 1000.0,
                audio.duration_s()
            );
        }
        for _ in 0..REPEATS {
            let t0 = Instant::now();
            let result = if no_vad {
                asr.translate_without_vad(&audio, hint.as_deref())
            } else {
                asr.translate(&audio, hint.as_deref())
            };
            let en = result.map_err(e)?.text;
            let t1 = Instant::now();
            let first = split_chunks(&en).into_iter().next().unwrap_or_default();
            if !first.is_empty() {
                tts.synthesize(&first, &spec).map_err(e)?;
            }
            let t2 = Instant::now();
            asr_ms.push((t1 - t0).as_secs_f64() * 1000.0);
            tts_ms.push((t2 - t1).as_secs_f64() * 1000.0);
            total_ms.push((t2 - t0).as_secs_f64() * 1000.0);
            last = (en, first);
        }
        let (a, a_max) = stats(&mut asr_ms);
        let (t, t_max) = stats(&mut tts_ms);
        let (total, total_max) = stats(&mut total_ms);
        let ok = total <= target && !last.1.is_empty();
        passed &= ok;
        println!(
            "{name:<10}{:>12}{:>12}{:>14}{:>10}  {}",
            format!("{a:.0}/{a_max:.0}"),
            format!("{t:.0}/{t_max:.0}"),
            format!("{total:.0}/{total_max:.0}"),
            format!("≤{target:.0}"),
            if ok { "ok" } else { "ACIMA" }
        );
        println!("   -> {:?}  (primeiro trecho: {:?})", last.0, last.1);
    }
    let vram_ok = vram_delta <= VRAM_TARGET_MB;
    passed &= vram_ok;
    println!("\n(ms: mediana/máximo; total = até o primeiro trecho sintetizado; a meta vale para a mediana)");
    println!(
        "Carga + aquecimento: {load_ms:.0} ms; VRAM: +{vram_delta:.0} MB (meta ≤{VRAM_TARGET_MB:.0}) {}",
        if vram_ok { "ok" } else { "ACIMA" }
    );
    Ok(passed)
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => {
            println!("RESULTADO: PASSOU");
            ExitCode::SUCCESS
        }
        Ok(false) => {
            println!("RESULTADO: FALHOU");
            ExitCode::FAILURE
        }
        Err(msg) => {
            eprintln!("erro: {msg}");
            println!("RESULTADO: FALHOU");
            ExitCode::FAILURE
        }
    }
}
