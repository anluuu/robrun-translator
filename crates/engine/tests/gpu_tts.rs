//! GPU tests: run with `cargo test -p rrt-engine --test gpu_tts -- --ignored --test-threads=1`.

use rrt_engine::DataDir;
use rrt_engine::espeak::Espeak;
use rrt_engine::runtime::prepare_runtime;
use rrt_engine::tts::{Tts, VoiceSpec};

fn data() -> DataDir {
    let d = DataDir::resolve();
    prepare_runtime(&d.runtime_dir()).unwrap();
    d
}

fn spec(voice: &str, pitch: i32) -> VoiceSpec {
    VoiceSpec { voice: voice.into(), speed: 1.0, pitch }
}

#[test]
#[ignore = "gpu"]
fn phonemes_match_python_reference() {
    let d = data();
    let espeak = Espeak::load(&d.espeak_dll(), &d.espeak_data_parent(), "en-us").unwrap();
    // Reference: %USERPROFILE%\.tts-robrun\spike-rust\referencia_fonemas.txt (Python phonemizer)
    assert_eq!(espeak.phonemize("Hello, world.").unwrap(), "həlˈoʊ, wˈɜːld.");
    assert_eq!(espeak.phonemize("I need ammo; who has some?").unwrap(), "aɪ nˈiːd ˈæmoʊ; hˈuː hɐz sˌʌm?");
}

#[test]
#[ignore = "gpu"]
fn synthesizes_audible_speech_without_long_silence() {
    let mut tts = Tts::load(&data(), None).unwrap();
    let michael = spec("am_michael", 0);
    tts.warm_up(&michael).unwrap();
    let a = tts.synthesize("Watch out, two enemies behind the wall.", &michael).unwrap();
    assert_eq!(a.rate, 24_000);
    assert!(a.duration_s() > 1.0 && a.duration_s() < 5.0, "{} s", a.duration_s());
    let head = (0.05 * 24_000.0) as usize;
    assert!(a.samples[..head].iter().any(|s| s.abs() > 0.01), "leading silence not trimmed");
    let tail = a.samples.len() - head;
    assert!(a.samples[tail..].iter().any(|s| s.abs() > 0.01), "trailing silence not trimmed");
}

#[test]
#[ignore = "gpu"]
fn unknown_voice_is_a_clear_error() {
    let mut tts = Tts::load(&data(), None).unwrap();
    let e = tts.synthesize("Hello.", &spec("xx_nobody", 0)).err().unwrap();
    assert!(e.to_string().contains("xx_nobody"), "{e}");
}

#[test]
#[ignore = "gpu"]
fn pitch_keeps_duration() {
    let mut tts = Tts::load(&data(), None).unwrap();
    let normal = tts.synthesize("Enemy on the left.", &spec("am_michael", 0)).unwrap();
    let high = tts.synthesize("Enemy on the left.", &spec("am_michael", 7)).unwrap();
    assert_eq!(high.rate, 36_000);
    let ratio = high.duration_s() / normal.duration_s();
    assert!((0.85..=1.15).contains(&ratio), "{} s vs {} s", high.duration_s(), normal.duration_s());
}

#[test]
#[ignore = "gpu"]
fn switching_voice_works() {
    let mut tts = Tts::load(&data(), None).unwrap();
    let michael = tts.synthesize("Enemy on the left.", &spec("am_michael", 0)).unwrap();
    let adam = tts.synthesize("Enemy on the left.", &spec("am_adam", 0)).unwrap();
    assert!(!michael.samples.is_empty() && !adam.samples.is_empty());
    assert_ne!(michael.samples, adam.samples);
}
