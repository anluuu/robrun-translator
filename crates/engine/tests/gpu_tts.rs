//! GPU tests: run with `cargo test -p rrt-engine --test gpu_tts -- --ignored --test-threads=1`.

use rrt_engine::DataDir;
use rrt_engine::espeak::Espeak;
use rrt_engine::runtime::prepare_runtime;
use rrt_engine::tts::Tts;

fn data() -> DataDir {
    let d = DataDir::resolve();
    prepare_runtime(&d.runtime_dir()).unwrap();
    d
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
    let mut tts = Tts::load(&data(), "am_michael", 1.0).unwrap();
    tts.warm_up().unwrap();
    let a = tts.synthesize("Watch out, two enemies behind the wall.").unwrap();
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
    let e = Tts::load(&data(), "xx_nobody", 1.0).err().unwrap();
    assert!(e.to_string().contains("xx_nobody"), "{e}");
}
