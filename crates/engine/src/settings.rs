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
    /// False = no headset at all (even if `headset` names one).
    pub use_headset: bool,
    pub cable_volume: f32,
    pub headset_volume: f32,
    pub min_speech_s: f32,
    pub max_speech_s: f32,
    pub no_speech_threshold: f32,
    /// Moves to the next voice profile (game focused only).
    pub profile_key: String,
    /// Brings the main window over the game (game focused only).
    pub summon_key: String,
    /// Hear your own live voice (translation off) on the headset.
    pub monitor_live_voice: bool,
    /// The first-run screens were finished. A file written before they existed counts as done.
    #[serde(default = "yes")]
    pub setup_done: bool,
}

fn yes() -> bool {
    true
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
            use_headset: true,
            cable_volume: 1.0,
            headset_volume: 0.3,
            min_speech_s: 0.4,
            max_speech_s: 20.0,
            no_speech_threshold: 0.6,
            profile_key: "F6".into(),
            summon_key: "F7".into(),
            monitor_live_voice: false,
            setup_done: false,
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

    /// Writes a temporary file and renames it over the old one. Invalid settings are not saved.
    pub fn save(&self, path: &Path) -> Result<(), EngineError> {
        self.validate()?;
        let fail = |e: &dyn std::fmt::Display| EngineError::Settings(format!("não consegui salvar {}: {e}", path.display()));
        let text = toml::to_string(self).map_err(|e| fail(&e))?;
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text).map_err(|e| fail(&e))?;
        std::fs::rename(&tmp, path).map_err(|e| fail(&e))
    }

    /// No settings key may be a soundboard key (a sound or stopping).
    pub fn check_keys_free(&self, board: &crate::sounds::SoundBoard) -> Result<(), EngineError> {
        for (name, value) in self.named_keys() {
            if let Some(owner) = crate::keys::Key::parse(value).and_then(|k| board.owner_of(k)) {
                return Err(EngineError::Settings(format!("{name}: {value} já é a tecla de {owner}")));
            }
        }
        Ok(())
    }

    /// Whether going from `self` to `other` needs the audio devices reopened.
    pub fn audio_differs(&self, other: &Settings) -> bool {
        self.mic != other.mic
            || self.cable != other.cable
            || self.headset != other.headset
            || self.use_headset != other.use_headset
            || self.monitor_live_voice != other.monitor_live_voice
    }

    pub fn validate(&self) -> Result<(), EngineError> {
        let bad = |msg: String| Err(EngineError::Settings(msg));
        let headset = self.headset.trim();
        if self.use_headset && !headset.is_empty() && headset.eq_ignore_ascii_case(self.cable.trim()) {
            return bad("o fone não pode ser o CABLE: o som de teste iria para o jogo".into());
        }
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
                    return bad(format!("{name} \"{value}\" repete outra tecla (talk_key, profile_key, summon_key); escolha outra"));
                }
                Some(key) => keys.push(key),
                None => {
                    return bad(format!(
                        "{name} \"{value}\" não é uma tecla válida (use uma letra, 0–9, F1–F12 ou Num0–Num9)"
                    ));
                }
            }
        }
        Ok(())
    }

    fn named_keys(&self) -> [(&'static str, &String); 3] {
        [("talk_key", &self.talk_key), ("profile_key", &self.profile_key), ("summon_key", &self.summon_key)]
    }

    /// Keys the soundboard must not take, with what they do (for messages).
    pub fn reserved_keys(&self) -> Vec<(crate::keys::Key, &'static str)> {
        let what = ["falar", "trocar de perfil", "chamar a janela"];
        self.named_keys().iter().zip(what).filter_map(|((_, v), w)| Some((crate::keys::Key::parse(v)?, w))).collect()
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
    fn setup_done_is_false_only_for_a_new_pc() {
        assert!(!Settings::default().setup_done);
        let d = tempfile::tempdir().unwrap();
        assert!(Settings::load(&write(&d, "talk_key = \"T\"\n")).unwrap().setup_done, "old file = done");
        assert!(!Settings::load(&d.path().join("missing.toml")).unwrap().setup_done);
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
    fn summon_key_defaults_to_f7_and_is_reserved() {
        let s = Settings::default();
        assert_eq!(s.summon_key, "F7");
        assert!(s.reserved_keys().contains(&(crate::keys::Key::parse("F7").unwrap(), "chamar a janela")));
        let d = tempfile::tempdir().unwrap();
        let e = Settings::load(&write(&d, "summon_key = \"T\"\n")).unwrap_err();
        assert!(e.to_string().contains("summon_key"), "{e}");
    }

    #[test]
    fn save_round_trips_and_writes_what_load_reads() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("settings.toml");
        let s = Settings { mic: "fifine".into(), summon_key: "F8".into(), use_headset: false, ..Settings::default() };
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), s);
        assert!(Settings::default().use_headset);
    }

    #[test]
    fn invalid_settings_are_not_saved() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("settings.toml");
        assert!(Settings { cable_volume: 2.0, ..Settings::default() }.save(&path).is_err());
        assert!(!path.exists());
    }

    fn board() -> crate::sounds::SoundBoard {
        let sound = crate::sounds::SoundEntry { name: "Buzina".into(), emoji: "🔊".into(), file: "b.wav".into(), key: "1".into() };
        crate::sounds::SoundBoard { stop_key: "Num0".into(), sounds: vec![sound] }
    }

    #[test]
    fn settings_keys_must_be_free_on_the_soundboard() {
        let s = Settings { profile_key: "1".into(), ..Settings::default() };
        assert!(s.check_keys_free(&board()).unwrap_err().to_string().contains("Buzina"));
        let s = Settings { summon_key: "Num0".into(), ..Settings::default() };
        assert!(s.check_keys_free(&board()).unwrap_err().to_string().contains("parar o som"));
        assert!(Settings::default().check_keys_free(&board()).is_ok());
    }

    #[test]
    fn only_device_fields_count_as_an_audio_change() {
        let a = Settings::default();
        assert!(!a.audio_differs(&Settings { cable_volume: 0.5, talk_key: "Y".into(), ..a.clone() }));
        assert!(a.audio_differs(&Settings { headset: "HyperX".into(), ..a.clone() }));
        assert!(a.audio_differs(&Settings { mic: "fifine".into(), ..a.clone() }));
        assert!(a.audio_differs(&Settings { cable: "Outro".into(), ..a.clone() }));
        assert!(a.audio_differs(&Settings { use_headset: false, ..a.clone() }));
        assert!(a.audio_differs(&Settings { monitor_live_voice: true, ..a.clone() }));
    }

    #[test]
    fn headset_equal_to_cable_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let e = Settings::load(&write(&d, "headset = \"cable input\"\ncable = \"CABLE Input\"\n")).unwrap_err();
        assert!(e.to_string().contains("CABLE"), "{e}");
        let s = Settings::load(&write(&d, "headset = \"cable input\"\nuse_headset = false\n")).unwrap();
        assert!(!s.use_headset);
    }

    #[test]
    fn monitor_is_off_by_default() {
        assert!(!Settings::default().monitor_live_voice);
    }

    #[test]
    fn digit_keys_are_valid_settings_keys() {
        let d = tempfile::tempdir().unwrap();
        let s = Settings::load(&write(&d, "profile_key = \"5\"\n")).unwrap();
        assert_eq!(s.profile_key, "5");
    }

    #[test]
    fn reserved_keys_say_what_they_do() {
        let d = tempfile::tempdir().unwrap();
        let s = Settings::load(&write(&d, "profile_key = \"1\"\n")).unwrap();
        let k = |n: &str| crate::keys::Key::parse(n).unwrap();
        assert_eq!(s.reserved_keys(), vec![(k("T"), "falar"), (k("1"), "trocar de perfil"), (k("F7"), "chamar a janela")]);
    }

    #[test]
    fn empty_cable_is_error() {
        let d = tempfile::tempdir().unwrap();
        assert!(matches!(Settings::load(&write(&d, "cable = \"\"\n")), Err(EngineError::Settings(_))));
    }
}
