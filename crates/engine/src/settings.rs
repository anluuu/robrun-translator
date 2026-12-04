//! User settings (`settings.toml` in the data dir).

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::EngineError;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// Hold to talk (Portuguese in, English out).
    pub talk_key: String,
    /// The talk key only works while the game window is in the foreground.
    pub only_when_game_focused: bool,
    pub game_process: String,
    /// Device names, matched by a case-insensitive piece of the name. Empty = Windows default.
    pub mic: String,
    pub cable: String,
    pub headset: String,
    pub cable_volume: f32,
    pub headset_volume: f32,
    pub min_speech_s: f32,
    pub max_speech_s: f32,
    pub no_speech_threshold: f32,
    /// Moves to the next voice profile (game focused only).
    pub profile_key: String,
    /// Stops the soundboard sound (game focused only).
    pub stop_sound_key: String,
    /// Hear your own live voice (translation off) on the headset.
    pub monitor_live_voice: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            talk_key: "T".into(),
            only_when_game_focused: true,
            game_process: "ROB RUN.exe".into(),
            mic: String::new(),
            cable: "CABLE Input".into(),
            headset: String::new(),
            cable_volume: 1.0,
            headset_volume: 0.3,
            min_speech_s: 0.4,
            max_speech_s: 20.0,
            no_speech_threshold: 0.6,
            profile_key: "F6".into(),
            stop_sound_key: "Num0".into(),
            monitor_live_voice: false,
        }
    }
}

impl Settings {
    /// A missing file gives the defaults; a present one must be valid.
    pub fn load(path: &Path) -> Result<Settings, EngineError> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Settings::default()),
            Err(e) => return Err(EngineError::Settings(format!("não consegui ler {}: {e}", path.display()))),
        };
        let s: Settings = toml::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|e| EngineError::Settings(format!("{}: {e}", path.display())))?;
        s.validate()?;
        Ok(s)
    }

    fn validate(&self) -> Result<(), EngineError> {
        let bad = |msg: String| Err(EngineError::Settings(msg));
        for (name, v) in [("cable_volume", self.cable_volume), ("headset_volume", self.headset_volume)] {
            if !(0.0..=1.0).contains(&v) {
                return bad(format!("{name} deve ficar entre 0 e 1 (veio {v})"));
            }
        }
        if self.cable.trim().is_empty() {
            return bad("cable não pode ficar vazio: é por onde a voz chega ao jogo".into());
        }
        let mut keys = Vec::new();
        for (name, value) in self.named_keys() {
            match crate::keys::Key::parse(value) {
                Some(key) if keys.contains(&key) => {
                    return bad(format!("{name} \"{value}\" repete outra tecla (talk_key, profile_key, stop_sound_key); escolha outra"));
                }
                Some(key) => keys.push(key),
                None => {
                    return bad(format!(
                        "{name} \"{value}\" não é uma tecla válida (use uma letra, F1–F12 ou Num0–Num9)"
                    ));
                }
            }
        }
        Ok(())
    }

    fn named_keys(&self) -> [(&'static str, &String); 3] {
        [("talk_key", &self.talk_key), ("profile_key", &self.profile_key), ("stop_sound_key", &self.stop_sound_key)]
    }

    /// Keys a soundboard sound must not take.
    pub fn reserved_keys(&self) -> Vec<crate::keys::Key> {
        self.named_keys().iter().filter_map(|(_, v)| crate::keys::Key::parse(v)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &tempfile::TempDir, body: &str) -> std::path::PathBuf {
        let p = dir.path().join("settings.toml");
        std::fs::write(&p, body).unwrap();
        p
    }

    #[test]
    fn missing_file_gives_defaults() {
        let s = Settings::load(Path::new("Z:/nope/settings.toml")).unwrap();
        assert_eq!(s.talk_key, "T");
        assert_eq!(s.game_process, "ROB RUN.exe");
        assert_eq!(s.headset_volume, 0.3);
        assert!(s.only_when_game_focused);
    }

    #[test]
    fn partial_file_keeps_other_defaults() {
        let d = tempfile::tempdir().unwrap();
        let s = Settings::load(&write(&d, "mic = \"fifine\"\n")).unwrap();
        assert_eq!(s.mic, "fifine");
        assert_eq!(s.cable, "CABLE Input");
    }

    #[test]
    fn file_with_utf8_bom_loads() {
        let d = tempfile::tempdir().unwrap();
        let s = Settings::load(&write(&d, "\u{feff}headset = \"HyperX\"\n")).unwrap();
        assert_eq!(s.headset, "HyperX");
    }

    #[test]
    fn volume_out_of_range_is_error() {
        let d = tempfile::tempdir().unwrap();
        let e = Settings::load(&write(&d, "headset_volume = 1.5\n")).unwrap_err();
        assert!(matches!(e, EngineError::Settings(_)), "{e}");
    }

    #[test]
    fn invalid_talk_key_is_error() {
        let d = tempfile::tempdir().unwrap();
        assert!(matches!(Settings::load(&write(&d, "talk_key = \"ctrl+t\"\n")), Err(EngineError::Settings(_))));
    }

    #[test]
    fn profile_key_defaults_to_f6() {
        assert_eq!(Settings::default().profile_key, "F6");
    }

    #[test]
    fn profile_key_equal_to_talk_key_is_error() {
        let d = tempfile::tempdir().unwrap();
        let e = Settings::load(&write(&d, "talk_key = \"F6\"\n")).unwrap_err();
        assert!(e.to_string().contains("profile_key"), "{e}");
    }

    #[test]
    fn stop_sound_key_defaults_to_num0_and_monitor_is_off() {
        let s = Settings::default();
        assert_eq!(s.stop_sound_key, "Num0");
        assert!(!s.monitor_live_voice);
    }

    #[test]
    fn duplicate_action_keys_are_errors() {
        let d = tempfile::tempdir().unwrap();
        let e = Settings::load(&write(&d, "stop_sound_key = \"F6\"\n")).unwrap_err();
        assert!(e.to_string().contains("stop_sound_key"), "{e}");
        let e = Settings::load(&write(&d, "stop_sound_key = \"Ctrl\"\n")).unwrap_err();
        assert!(e.to_string().contains("stop_sound_key"), "{e}");
    }

    #[test]
    fn sound_keys_skip_the_action_keys() {
        let d = tempfile::tempdir().unwrap();
        let s = Settings::load(&write(&d, "profile_key = \"Num1\"\n")).unwrap();
        let src = d.path().join("a.wav");
        let spec = hound::WavSpec { channels: 1, sample_rate: 8_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(&src, spec).unwrap();
        for i in 0..4_000 {
            w.write_sample(((i as f32 * 0.3).sin() * 8_000.0) as i16).unwrap();
        }
        w.finalize().unwrap();
        let dir = crate::DataDir { root: d.path().to_path_buf() };
        let mut board = crate::sounds::SoundBoard::default();
        board.add(&dir, &src, &s.reserved_keys()).unwrap();
        assert_eq!(board.sounds[0].key, "Num2");
    }

    #[test]
    fn empty_cable_is_error() {
        let d = tempfile::tempdir().unwrap();
        assert!(matches!(Settings::load(&write(&d, "cable = \"\"\n")), Err(EngineError::Settings(_))));
    }
}
