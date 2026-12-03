//! Shared test helpers.

use std::path::PathBuf;

use rrt_engine::audio_types::Audio;

/// Reads `tests/fixtures/<name>.wav` from the repo root (16 kHz mono).
#[allow(dead_code)]
pub fn fixture(name: &str) -> Audio {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../tests/fixtures/{name}.wav"));
    let mut r = hound::WavReader::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let spec = r.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().map(Result::unwrap).collect(),
        hound::SampleFormat::Int => {
            let scale = (1i64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>().map(|s| s.unwrap() as f32 / scale).collect()
        }
    };
    assert_eq!(spec.channels, 1, "fixtures are mono");
    Audio { samples, rate: spec.sample_rate }
}
