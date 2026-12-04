//! Soundboard library: `sounds.toml` plus copies of the files in `sounds/`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as DecodeError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use crate::EngineError;
use crate::keys::{Key, SOUND_KEYS};
use crate::paths::DataDir;

pub const MAX_SOUNDS: usize = 9;
const MAX_LEN_S: u32 = 30;
const TARGET_RMS_DB: f32 = -16.0;
const PEAK_LIMIT: f32 = 0.9;
/// Quieter than this (RMS) counts as silence.
const SILENT_RMS: f32 = 1e-4;
const NAME_MAX_CHARS: usize = 20;
const DEFAULT_EMOJI: &str = "🔊";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundEntry {
    pub name: String,
    pub emoji: String,
    /// File name inside `sounds/`.
    pub file: String,
    /// `Num1`–`Num9`.
    pub key: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundBoard {
    #[serde(default)]
    pub sounds: Vec<SoundEntry>,
}

/// A decoded sound: mono, loudness-normalized, at most 30 s.
#[derive(Debug, Clone)]
pub struct Sound {
    pub name: String,
    pub samples: Arc<Vec<f32>>,
    pub rate: u32,
}

fn file_label(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

impl SoundBoard {
    /// A missing file is an empty board; a present one must be valid.
    pub fn load(path: &Path) -> Result<SoundBoard, EngineError> {
        let in_file = |msg: String| EngineError::Settings(format!("{}: {msg}", path.display()));
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(SoundBoard::default()),
            Err(e) => return Err(in_file(format!("não consegui ler: {e}"))),
        };
        let board: SoundBoard = toml::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| in_file(e.to_string()))?;
        if board.sounds.len() > MAX_SOUNDS {
            return Err(in_file(format!("no máximo {MAX_SOUNDS} sons")));
        }
        let mut keys = Vec::new();
        for s in &board.sounds {
            let key = Key::parse(&s.key).ok_or_else(|| in_file(format!("tecla inválida para \"{}\": {}", s.name, s.key)))?;
            if keys.contains(&key) {
                return Err(in_file(format!("a tecla {} está em dois sons", s.key)));
            }
            keys.push(key);
            let plain = Path::new(&s.file).file_name().is_some_and(|n| n == s.file.as_str()) && s.file != "..";
            if !plain {
                return Err(in_file(format!("arquivo inválido para \"{}\": {}", s.name, s.file)));
            }
        }
        Ok(board)
    }

    /// Writes a temporary file and renames it over the old one.
    pub fn save(&self, path: &Path) -> Result<(), EngineError> {
        let fail = |e: &dyn std::fmt::Display| EngineError::Settings(format!("não consegui salvar {}: {e}", path.display()));
        let text = toml::to_string(self).map_err(|e| fail(&e))?;
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text).map_err(|e| fail(&e))?;
        std::fs::rename(&tmp, path).map_err(|e| fail(&e))
    }

    pub fn path_of(&self, dir: &DataDir, index: usize) -> PathBuf {
        dir.sounds_dir().join(&self.sounds[index].file)
    }

    /// Decodes `source` (a bad file adds nothing), then `add_decoded`. Returns the new index and
    /// a warning if the sound was cut.
    pub fn add(&mut self, dir: &DataDir, source: &Path, reserved: &[Key]) -> Result<(usize, Option<String>), EngineError> {
        self.free_key(reserved)?;
        let (sound, warning) = decode_sound(source)?;
        Ok((self.add_decoded(dir, source, reserved, &sound)?, warning))
    }

    /// The first key in Num1..Num9 not used by another sound nor in `reserved`.
    fn free_key(&self, reserved: &[Key]) -> Result<String, EngineError> {
        if self.sounds.len() >= MAX_SOUNDS {
            return Err(EngineError::Audio(format!("já tem {MAX_SOUNDS} sons; remova um antes de adicionar outro")));
        }
        let used: Vec<Key> = self.sounds.iter().filter_map(|s| Key::parse(&s.key)).collect();
        SOUND_KEYS
            .iter()
            .find(|k| Key::parse(k).is_some_and(|key| !used.contains(&key) && !reserved.contains(&key)))
            .map(|k| k.to_string())
            .ok_or_else(|| EngineError::Audio("não sobrou tecla livre de Num1 a Num9".into()))
    }

    /// Stores an already decoded sound (named after `source`) in `sounds/` as a WAV of what
    /// plays (mono, at most 30 s), so a huge original costs nothing, and gives it a free key.
    /// Fast: callers can decode first without holding a lock.
    pub fn add_decoded(&mut self, dir: &DataDir, source: &Path, reserved: &[Key], sound: &Sound) -> Result<usize, EngineError> {
        let key = self.free_key(reserved)?;
        let folder = dir.sounds_dir();
        let fail = |e: &dyn std::fmt::Display| EngineError::Audio(format!("não consegui guardar \"{}\": {e}", file_label(source)));
        std::fs::create_dir_all(&folder).map_err(|e| fail(&e))?;
        let stem = source.file_stem().map_or("som".into(), |s| s.to_string_lossy().into_owned());
        let file = (1..)
            .map(|n| if n == 1 { format!("{stem}.wav") } else { format!("{stem}-{n}.wav") })
            .find(|f| !folder.join(f).exists())
            .expect("some free name");
        let spec = hound::WavSpec { channels: 1, sample_rate: sound.rate, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
        let path = folder.join(&file);
        let written = (|| {
            let mut w = hound::WavWriter::create(&path, spec)?;
            for &s in sound.samples.iter() {
                w.write_sample(s)?;
            }
            w.finalize()
        })();
        if let Err(e) = written {
            let _ = std::fs::remove_file(&path);
            return Err(fail(&e));
        }
        self.sounds.push(SoundEntry {
            name: sound.name.chars().take(NAME_MAX_CHARS).collect(),
            emoji: DEFAULT_EMOJI.into(),
            file,
            key,
        });
        Ok(self.sounds.len() - 1)
    }

    /// Forgets a sound and deletes its copy.
    pub fn remove(&mut self, dir: &DataDir, index: usize) -> Result<(), EngineError> {
        if index >= self.sounds.len() {
            return Err(EngineError::Audio("esse som não existe mais".into()));
        }
        let path = self.path_of(dir, index);
        self.sounds.remove(index);
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(EngineError::Audio(format!("não consegui apagar {}: {e}", path.display())))
            }
            _ => Ok(()),
        }
    }

    pub fn key_for(&self, key: Key) -> Option<usize> {
        self.sounds.iter().position(|s| Key::parse(&s.key) == Some(key))
    }
}

/// Decodes mp3/wav/ogg to mono, cuts it at 30 s (with a warning) and normalizes it to
/// −16 dBFS RMS with peaks at most 0.9.
pub fn decode_sound(path: &Path) -> Result<(Sound, Option<String>), EngineError> {
    let label = file_label(path);
    let bad = |why: String| EngineError::Audio(format!("não consegui ler \"{label}\": {why}"));
    let file = std::fs::File::open(path).map_err(|e| bad(e.to_string()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension() {
        hint.with_extension(&ext.to_string_lossy());
    }
    let mut format = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|_| bad("formato não reconhecido (use mp3, wav ou ogg)".into()))?;
    let track = format.default_track(TrackType::Audio).ok_or_else(|| bad("não tem áudio".into()))?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| bad("não tem áudio".into()))?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|e| bad(format!("codec não suportado ({e})")))?;

    let mut mono: Vec<f32> = Vec::new();
    let mut interleaved: Vec<f32> = Vec::new();
    let mut rate = 0u32;
    let mut cut = false;
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(DecodeError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(bad(e.to_string())),
        };
        if packet.track_id != track_id {
            continue;
        }
        let buf = match decoder.decode(&packet) {
            Ok(buf) => buf,
            Err(DecodeError::DecodeError(_)) => continue,
            Err(e) => return Err(bad(e.to_string())),
        };
        rate = buf.spec().rate();
        let channels = buf.spec().channels().count().max(1);
        interleaved.resize(buf.samples_interleaved(), 0.0);
        buf.copy_to_slice_interleaved(&mut interleaved);
        mono.extend(interleaved.chunks_exact(channels).map(|f| f.iter().sum::<f32>() / channels as f32));
        let max = (MAX_LEN_S * rate) as usize;
        if mono.len() >= max {
            cut = mono.len() > max || format.next_packet().ok().flatten().is_some();
            mono.truncate(max);
            break;
        }
    }

    let rms = if mono.is_empty() { 0.0 } else { (mono.iter().map(|v| v * v).sum::<f32>() / mono.len() as f32).sqrt() };
    if rms < SILENT_RMS || rate == 0 {
        return Err(bad("o arquivo está vazio ou em silêncio".into()));
    }
    let peak = mono.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let gain = (10f32.powf(TARGET_RMS_DB / 20.0) / rms).min(PEAK_LIMIT / peak);
    mono.iter_mut().for_each(|v| *v *= gain);

    let warning = cut.then(|| format!("\"{label}\" tem mais de {MAX_LEN_S} s; só os primeiros {MAX_LEN_S} s vão tocar."));
    let name = path.file_stem().map_or_else(|| label.clone(), |s| s.to_string_lossy().into_owned());
    Ok((Sound { name, samples: Arc::new(mono), rate }, warning))
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;
    use std::path::{Path, PathBuf};

    use super::*;

    fn data_dir() -> (tempfile::TempDir, DataDir) {
        let tmp = tempfile::tempdir().unwrap();
        let dir = DataDir { root: tmp.path().to_path_buf() };
        (tmp, dir)
    }

    /// A wav at `rate` with `channels` channels, each sample from `f(frame)`.
    fn wav(dir: &Path, name: &str, rate: u32, channels: u16, frames: usize, f: impl Fn(usize) -> f32) -> PathBuf {
        let path = dir.join(name);
        let spec = hound::WavSpec { channels, sample_rate: rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(&path, spec).unwrap();
        for i in 0..frames {
            for _ in 0..channels {
                w.write_sample((f(i).clamp(-1.0, 1.0) * i16::MAX as f32) as i16).unwrap();
            }
        }
        w.finalize().unwrap();
        path
    }

    fn tone(dir: &Path, name: &str) -> PathBuf {
        wav(dir, name, 8_000, 1, 4_000, |i| (i as f32 * 440.0 * TAU / 8_000.0).sin() * 0.3)
    }

    fn db(x: f32) -> f32 {
        20.0 * x.log10()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn files_in(dir: &Path) -> usize {
        std::fs::read_dir(dir).map(|d| d.count()).unwrap_or(0)
    }

    #[test]
    fn decodes_wav_to_mono_normalized() {
        let tmp = tempfile::tempdir().unwrap();
        // −30 dBFS RMS sine in stereo.
        let amp = 10f32.powf(-30.0 / 20.0) * std::f32::consts::SQRT_2;
        let path = wav(tmp.path(), "a.wav", 44_100, 2, 44_100, |i| (i as f32 * 300.0 * TAU / 44_100.0).sin() * amp);
        let (sound, warning) = decode_sound(&path).unwrap();
        assert!(warning.is_none());
        assert_eq!(sound.rate, 44_100);
        assert_eq!(sound.samples.len(), 44_100);
        assert!((db(rms(&sound.samples)) + 16.0).abs() <= 1.0, "{} dB", db(rms(&sound.samples)));
        assert!(sound.samples.iter().all(|v| v.abs() <= 0.9));
        assert_eq!(sound.name, "a");
    }

    #[test]
    fn loud_peaks_are_limited_to_0_9() {
        let tmp = tempfile::tempdir().unwrap();
        // Mostly quiet with one loud click: RMS normalization alone would push the click past 1.
        let path = wav(tmp.path(), "click.wav", 8_000, 1, 8_000, |i| if i == 100 { 1.0 } else { 0.01 });
        let (sound, _) = decode_sound(&path).unwrap();
        let peak = sound.samples.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak <= 0.9 + 1e-4, "{peak}");
    }

    #[test]
    fn long_file_is_cut_to_30s_with_a_warning() {
        let tmp = tempfile::tempdir().unwrap();
        let path = wav(tmp.path(), "long.wav", 8_000, 1, 8_000 * 35, |i| (i as f32 * 0.05).sin() * 0.3);
        let (sound, warning) = decode_sound(&path).unwrap();
        assert_eq!(sound.samples.len(), 8_000 * 30);
        let warning = warning.expect("a cut must be reported");
        assert!(warning.contains("long.wav") && warning.contains("30 s"), "{warning}");
    }

    #[test]
    fn garbage_file_is_a_clear_error_and_adds_nothing() {
        let (tmp, dir) = data_dir();
        let path = tmp.path().join("x.mp3");
        let mut seed = 7u32;
        let junk: Vec<u8> = (0..20_000)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            })
            .collect();
        std::fs::write(&path, junk).unwrap();
        let mut board = SoundBoard::default();
        let e = board.add(&dir, &path, &[]).unwrap_err().to_string();
        assert!(e.contains("x.mp3"), "{e}");
        assert!(board.sounds.is_empty());
        assert_eq!(files_in(&dir.sounds_dir()), 0);
    }

    #[test]
    fn missing_file_is_a_clear_error() {
        let (tmp, dir) = data_dir();
        let e = SoundBoard::default().add(&dir, &tmp.path().join("sumiu.mp3"), &[]).unwrap_err().to_string();
        assert!(e.contains("sumiu.mp3"), "{e}");
    }

    #[test]
    fn empty_or_silent_file_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let silent = wav(tmp.path(), "silent.wav", 8_000, 1, 8_000, |_| 0.0);
        let empty = wav(tmp.path(), "empty.wav", 8_000, 1, 0, |_| 0.0);
        for path in [silent, empty] {
            let e = decode_sound(&path).unwrap_err().to_string();
            assert!(e.contains("silêncio"), "{e}");
        }
    }

    #[test]
    fn add_assigns_first_free_key_and_copies_the_file() {
        let (tmp, dir) = data_dir();
        let src = tone(tmp.path(), "Buzina do caminhão bem comprida.wav");
        let mut board = SoundBoard::default();
        assert_eq!(board.add(&dir, &src, &[]).unwrap(), (0, None));
        assert_eq!(board.add(&dir, &src, &[]).unwrap().0, 1);
        assert_eq!(board.sounds[0].key, "Num1");
        assert_eq!(board.sounds[1].key, "Num2");
        assert_eq!(board.sounds[0].name, "Buzina do caminhão b");
        assert_eq!(board.sounds[0].emoji, "🔊");
        assert_ne!(board.sounds[0].file, board.sounds[1].file, "same source twice must not share a copy");
        for s in &board.sounds {
            assert!(dir.sounds_dir().join(&s.file).is_file(), "{}", s.file);
        }
        std::fs::remove_file(&src).unwrap();
        assert!(decode_sound(&board.path_of(&dir, 0)).is_ok(), "plays from the copy, not the original");
    }

    #[test]
    fn add_stores_only_the_30s_that_play() {
        let (tmp, dir) = data_dir();
        let src = wav(tmp.path(), "long.wav", 8_000, 2, 8_000 * 35, |i| (i as f32 * 0.05).sin() * 0.3);
        let mut board = SoundBoard::default();
        let (index, warning) = board.add(&dir, &src, &[]).unwrap();
        assert!(warning.is_some());
        let copy = board.path_of(&dir, index);
        let spec = hound::WavReader::open(&copy).unwrap().spec();
        assert_eq!(spec.channels, 1);
        assert_eq!(hound::WavReader::open(&copy).unwrap().duration(), 8_000 * 30);
        let (again, _) = decode_sound(&copy).unwrap();
        assert_eq!(again.samples.len(), 8_000 * 30);
    }

    #[test]
    fn add_decoded_takes_an_already_decoded_sound() {
        let (tmp, dir) = data_dir();
        let src = tone(tmp.path(), "a.wav");
        let (sound, _) = decode_sound(&src).unwrap();
        let mut board = SoundBoard::default();
        let index = board.add_decoded(&dir, &src, &[], &sound).unwrap();
        assert_eq!(board.sounds[index].key, "Num1");
        assert_eq!(decode_sound(&board.path_of(&dir, index)).unwrap().0.samples.len(), sound.samples.len());
    }

    #[test]
    fn reserved_keys_are_skipped() {
        let (tmp, dir) = data_dir();
        let src = tone(tmp.path(), "a.wav");
        let mut board = SoundBoard::default();
        board.add(&dir, &src, &[Key::parse("Num1").unwrap()]).unwrap();
        assert_eq!(board.sounds[0].key, "Num2");
    }

    #[test]
    fn tenth_sound_is_refused() {
        let (tmp, dir) = data_dir();
        let src = tone(tmp.path(), "a.wav");
        let mut board = SoundBoard::default();
        for _ in 0..9 {
            board.add(&dir, &src, &[]).unwrap();
        }
        let e = board.add(&dir, &src, &[]).unwrap_err().to_string();
        assert!(e.contains("9"), "{e}");
        assert_eq!(board.sounds.len(), 9);
        assert_eq!(files_in(&dir.sounds_dir()), 9);
    }

    #[test]
    fn remove_deletes_the_copy_and_frees_the_key() {
        let (tmp, dir) = data_dir();
        let src = tone(tmp.path(), "a.wav");
        let mut board = SoundBoard::default();
        board.add(&dir, &src, &[]).unwrap();
        board.add(&dir, &src, &[]).unwrap();
        let copy = board.path_of(&dir, 0);
        board.remove(&dir, 0).unwrap();
        assert!(!copy.exists());
        assert_eq!(board.sounds.len(), 1);
        assert_eq!(board.key_for(Key::parse("Num2").unwrap()), Some(0));
        assert_eq!(board.key_for(Key::parse("Num1").unwrap()), None);
        board.add(&dir, &src, &[]).unwrap();
        assert_eq!(board.sounds[1].key, "Num1");
        assert!(board.remove(&dir, 5).is_err());
    }

    #[test]
    fn missing_sounds_file_is_an_empty_board_and_saves_round_trip() {
        let (tmp, dir) = data_dir();
        assert_eq!(SoundBoard::load(&dir.sounds_file()).unwrap(), SoundBoard::default());
        let src = tone(tmp.path(), "a.wav");
        let mut board = SoundBoard::default();
        board.add(&dir, &src, &[]).unwrap();
        board.save(&dir.sounds_file()).unwrap();
        assert_eq!(SoundBoard::load(&dir.sounds_file()).unwrap(), board);
    }

    #[test]
    fn bad_sounds_file_is_an_error() {
        let (_tmp, dir) = data_dir();
        std::fs::write(dir.sounds_file(), "[[sounds]]\nname = \"a\"\nemoji = \"🔊\"\nfile = \"a.wav\"\nkey = \"Ctrl\"\n").unwrap();
        assert!(SoundBoard::load(&dir.sounds_file()).is_err());
        std::fs::write(dir.sounds_file(), "[[sounds]]\nname = \"a\"\nemoji = \"🔊\"\nfile = \"../x.wav\"\nkey = \"Num1\"\n").unwrap();
        assert!(SoundBoard::load(&dir.sounds_file()).is_err(), "a file outside sounds/ must be refused");
    }

    /// Needs `test.mp3` and `test.ogg` (2 s, 44.1 kHz) in `%RRT_TEST_SOUND_DIR%`.
    #[test]
    #[ignore = "needs test.mp3 and test.ogg"]
    fn mp3_and_ogg_decode() {
        let Some(dir) = std::env::var_os("RRT_TEST_SOUND_DIR").map(PathBuf::from) else {
            eprintln!("skipped: RRT_TEST_SOUND_DIR not set");
            return;
        };
        for name in ["test.mp3", "test.ogg"] {
            let (sound, warning) = decode_sound(&dir.join(name)).unwrap();
            assert!(warning.is_none());
            assert_eq!(sound.rate, 44_100, "{name}");
            let secs = sound.samples.len() as f32 / sound.rate as f32;
            assert!((secs - 2.0).abs() < 0.1, "{name}: {secs} s");
            assert!((db(rms(&sound.samples)) + 16.0).abs() <= 1.0, "{name}");
        }
    }
}
