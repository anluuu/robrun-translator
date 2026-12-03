//! GPU tests: run with `cargo test -p rrt-engine --test gpu_asr -- --ignored`.

mod common;

use std::path::Path;

use rrt_engine::asr::Asr;
use rrt_engine::runtime::prepare_runtime;
use rrt_engine::text::discard_reason;
use rrt_engine::DataDir;

fn loaded_asr() -> Asr {
    let d = DataDir::resolve();
    prepare_runtime(&d.runtime_dir()).unwrap();
    let mut asr = Asr::load(&d.whisper_model(), &d.vad_model()).unwrap();
    asr.warm_up().unwrap();
    asr
}

#[test]
#[ignore = "gpu"]
fn translates_short_phrase() {
    let mut asr = loaded_asr();
    let r = asr.translate(&common::fixture("pt_curta"), Some("Gaming callouts: push")).unwrap();
    assert!(r.text.to_lowercase().contains("enemy"), "{}", r.text);
}

#[test]
#[ignore = "gpu"]
fn silence_gives_nothing_to_send() {
    let mut asr = loaded_asr();
    let r = asr.translate(&common::fixture("silencio"), None).unwrap();
    assert!(
        r.text.trim().is_empty() || discard_reason(&r.text, r.no_speech_prob, 0.6).is_some(),
        "{:?} p={}",
        r.text,
        r.no_speech_prob
    );
}

#[test]
#[ignore = "gpu"]
fn missing_runtime_dir_names_the_file() {
    let e = prepare_runtime(Path::new("Z:/nope")).unwrap_err();
    assert!(e.to_string().contains("onnxruntime.dll"), "{e}");
}

#[test]
#[ignore = "gpu"]
fn missing_model_names_the_path() {
    let d = DataDir::resolve();
    prepare_runtime(&d.runtime_dir()).unwrap();
    let e = Asr::load(Path::new("Z:/nope/model.bin"), &d.vad_model()).err().unwrap();
    assert!(e.to_string().contains("Z:/nope/model.bin"), "{e}");
}
