//! Voice profiles (`profiles.toml` in the data dir): voice, speed, pitch and effects, plus which one is active.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use crate::EngineError;

pub const MAX_PROFILES: usize = 8;
const MAX_NAME_CHARS: usize = 20;
pub const PITCH_RANGE: std::ops::RangeInclusive<i32> = -12..=12;
pub const SPEED_RANGE: std::ops::RangeInclusive<f32> = 0.5..=2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EffectKind {
    Robot,
    Radio,
    Echo,
    Megaphone,
}

impl EffectKind {
    fn label(self) -> &'static str {
        match self {
            EffectKind::Robot => "robot",
            EffectKind::Radio => "radio",
            EffectKind::Echo => "echo",
            EffectKind::Megaphone => "megaphone",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectSetting {
    pub kind: EffectKind,
    /// 0 = off, 1 = full.
    pub intensity: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub name: String,
    pub emoji: String,
    /// Kokoro English voice, e.g. `am_michael`.
    pub voice: String,
    pub speed: f32,
    /// Semitones, −12..=12.
    pub pitch: i32,
    #[serde(default)]
    pub effects: Vec<EffectSetting>,
}

impl Profile {
    fn new(name: &str, emoji: &str, voice: &str, pitch: i32, effects: &[(EffectKind, f32)]) -> Profile {
        Profile {
            name: name.into(),
            emoji: emoji.into(),
            voice: voice.into(),
            speed: 1.0,
            pitch,
            effects: effects.iter().map(|&(kind, intensity)| EffectSetting { kind, intensity }).collect(),
        }
    }

    pub fn validate(&self) -> Result<(), EngineError> {
        let bad = |msg: String| Err(EngineError::Settings(format!("perfil \"{}\": {msg}", self.name)));
        let name_len = self.name.trim().chars().count();
        if name_len == 0 || name_len > MAX_NAME_CHARS {
            return bad(format!("name deve ter de 1 a {MAX_NAME_CHARS} letras"));
        }
        if self.voice.trim().is_empty() {
            return bad("voice não pode ficar vazio".into());
        }
        if !SPEED_RANGE.contains(&self.speed) {
            return bad(format!("speed deve ficar entre 0,5 e 2 (veio {})", self.speed));
        }
        if !PITCH_RANGE.contains(&self.pitch) {
            return bad(format!("pitch deve ficar entre -12 e 12 (veio {})", self.pitch));
        }
        for (i, fx) in self.effects.iter().enumerate() {
            if !(0.0..=1.0).contains(&fx.intensity) {
                return bad(format!("intensity do efeito {} deve ficar entre 0 e 1 (veio {})", fx.kind.label(), fx.intensity));
            }
            if self.effects[..i].iter().any(|other| other.kind == fx.kind) {
                return bad(format!("efeito {} aparece duas vezes", fx.kind.label()));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileBook {
    pub active: usize,
    pub profiles: Vec<Profile>,
}

impl ProfileBook {
    pub fn defaults() -> ProfileBook {
        ProfileBook {
            active: 0,
            profiles: vec![
                Profile::new("Michael", "🎙", "am_michael", 0, &[]),
                Profile::new("Robô", "🤖", "am_adam", -4, &[(EffectKind::Robot, 0.7)]),
                Profile::new("Rádio", "📻", "am_michael", 0, &[(EffectKind::Radio, 0.8)]),
                Profile::new("Esquilo", "🐿", "am_michael", 7, &[]),
            ],
        }
    }

    /// A missing file gives the defaults; a present one must be valid.
    pub fn load(path: &Path) -> Result<ProfileBook, EngineError> {
        let in_file = |msg: String| EngineError::Settings(format!("{}: {msg}", path.display()));
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(ProfileBook::defaults()),
            Err(e) => return Err(in_file(format!("não consegui ler: {e}"))),
        };
        let mut book: ProfileBook =
            toml::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| in_file(e.to_string()))?;
        if book.profiles.is_empty() || book.profiles.len() > MAX_PROFILES {
            return Err(in_file(format!("profiles deve ter de 1 a {MAX_PROFILES} perfis")));
        }
        for p in &book.profiles {
            p.validate().map_err(|e| in_file(e.to_string()))?;
        }
        if book.active >= book.profiles.len() {
            book.active = 0;
        }
        Ok(book)
    }

    /// Writes a temporary file and renames it over the old one, so a crash never leaves half a file.
    pub fn save(&self, path: &Path) -> Result<(), EngineError> {
        let fail = |e: &dyn std::fmt::Display| EngineError::Settings(format!("não consegui salvar {}: {e}", path.display()));
        let text = toml::to_string(self).map_err(|e| fail(&e))?;
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text).map_err(|e| fail(&e))?;
        std::fs::rename(&tmp, path).map_err(|e| fail(&e))
    }

    pub fn active_profile(&self) -> &Profile {
        &self.profiles[self.active.min(self.profiles.len() - 1)]
    }

    /// Moves to the next profile, wrapping around.
    pub fn next(&mut self) -> &Profile {
        self.active = (self.active + 1) % self.profiles.len();
        self.active_profile()
    }

    pub fn select(&mut self, index: usize) -> Result<(), EngineError> {
        if index >= self.profiles.len() {
            return Err(EngineError::Settings(format!("perfil {index} não existe")));
        }
        self.active = index;
        Ok(())
    }

    /// Replaces profile `index`, or appends when `None`. Returns its index.
    pub fn upsert(&mut self, index: Option<usize>, profile: Profile) -> Result<usize, EngineError> {
        profile.validate()?;
        match index {
            Some(i) if i < self.profiles.len() => {
                self.profiles[i] = profile;
                Ok(i)
            }
            Some(i) => Err(EngineError::Settings(format!("perfil {i} não existe"))),
            None if self.profiles.len() >= MAX_PROFILES => {
                Err(EngineError::Settings(format!("no máximo {MAX_PROFILES} perfis")))
            }
            None => {
                self.profiles.push(profile);
                Ok(self.profiles.len() - 1)
            }
        }
    }

    /// Never removes the last profile; the active one stays the same profile when possible.
    pub fn remove(&mut self, index: usize) -> Result<(), EngineError> {
        if index >= self.profiles.len() {
            return Err(EngineError::Settings(format!("perfil {index} não existe")));
        }
        if self.profiles.len() == 1 {
            return Err(EngineError::Settings("precisa sobrar pelo menos um perfil".into()));
        }
        self.profiles.remove(index);
        if self.active > index || self.active >= self.profiles.len() {
            self.active = self.active.saturating_sub(1);
        }
        Ok(())
    }
}

/// The profile book shared by the window and the F6 key, saved to disk on every change.
pub struct ProfileStore {
    path: PathBuf,
    book: Mutex<ProfileBook>,
}

impl ProfileStore {
    pub fn new(path: PathBuf, book: ProfileBook) -> ProfileStore {
        ProfileStore { path, book: Mutex::new(book) }
    }

    fn lock(&self) -> MutexGuard<'_, ProfileBook> {
        self.book.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn snapshot(&self) -> ProfileBook {
        self.lock().clone()
    }

    pub fn active_profile(&self) -> Profile {
        self.lock().active_profile().clone()
    }

    /// Applies `change` to a copy; a refused change leaves everything as it was. A valid one
    /// replaces the book, is saved, and `after` gets the new book and any save error. All of it
    /// happens under the lock, so the file and the notifications follow the order of changes.
    pub fn change(
        &self,
        change: impl FnOnce(&mut ProfileBook) -> Result<(), EngineError>,
        after: impl FnOnce(&ProfileBook, Option<EngineError>),
    ) -> Result<ProfileBook, EngineError> {
        let mut book = self.lock();
        let mut edited = book.clone();
        change(&mut edited)?;
        *book = edited;
        let save_error = book.save(&self.path).err();
        after(&book, save_error);
        Ok(book.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &tempfile::TempDir, body: &str) -> std::path::PathBuf {
        let p = dir.path().join("profiles.toml");
        std::fs::write(&p, body).unwrap();
        p
    }

    fn michael() -> Profile {
        ProfileBook::defaults().profiles[0].clone()
    }

    #[test]
    fn defaults_are_the_four_spec_profiles() {
        let b = ProfileBook::defaults();
        let names: Vec<&str> = b.profiles.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Michael", "Robô", "Rádio", "Esquilo"]);
        assert_eq!(b.active, 0);
        let robot = &b.profiles[1];
        assert_eq!(robot.voice, "am_adam");
        assert_eq!(robot.pitch, -4);
        assert_eq!(robot.effects, [EffectSetting { kind: EffectKind::Robot, intensity: 0.7 }]);
        assert_eq!(b.profiles[2].effects, [EffectSetting { kind: EffectKind::Radio, intensity: 0.8 }]);
        assert_eq!(b.profiles[3].pitch, 7);
        assert!(b.profiles[0].effects.is_empty() && b.profiles[0].voice == "am_michael");
    }

    #[test]
    fn missing_file_gives_defaults() {
        let b = ProfileBook::load(Path::new("Z:/nope/profiles.toml")).unwrap();
        assert_eq!(b, ProfileBook::defaults());
    }

    #[test]
    fn save_then_load_round_trips() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("profiles.toml");
        let mut b = ProfileBook::defaults();
        b.profiles[0].speed = 1.25;
        b.profiles[0].effects.push(EffectSetting { kind: EffectKind::Echo, intensity: 0.5 });
        b.select(2).unwrap();
        b.save(&path).unwrap();
        assert_eq!(ProfileBook::load(&path).unwrap(), b);
        assert!(!d.path().join("profiles.toml.tmp").exists());
    }

    #[test]
    fn file_with_bom_loads() {
        let d = tempfile::tempdir().unwrap();
        let mut text = String::from("\u{feff}");
        text.push_str(&toml::to_string(&ProfileBook::defaults()).unwrap());
        assert_eq!(ProfileBook::load(&write(&d, &text)).unwrap(), ProfileBook::defaults());
    }

    #[test]
    fn out_of_range_values_are_errors_naming_the_field() {
        let cases: [(&str, fn(&mut Profile)); 4] = [
            ("speed", |p| p.speed = 3.0),
            ("pitch", |p| p.pitch = 13),
            ("intensity", |p| p.effects = vec![EffectSetting { kind: EffectKind::Echo, intensity: 1.5 }]),
            ("robot", |p| {
                p.effects = vec![
                    EffectSetting { kind: EffectKind::Robot, intensity: 0.5 },
                    EffectSetting { kind: EffectKind::Robot, intensity: 0.2 },
                ]
            }),
        ];
        for (field, spoil) in cases {
            let mut b = ProfileBook::defaults();
            spoil(&mut b.profiles[0]);
            let d = tempfile::tempdir().unwrap();
            let e = ProfileBook::load(&write(&d, &toml::to_string(&b).unwrap())).unwrap_err();
            assert!(matches!(e, EngineError::Settings(_)), "{e}");
            assert!(e.to_string().contains(field), "{field}: {e}");
            assert!(e.to_string().contains("profiles.toml"), "{e}");
        }
    }

    #[test]
    fn active_out_of_range_is_clamped_to_zero() {
        let mut b = ProfileBook::defaults();
        b.active = 9;
        let d = tempfile::tempdir().unwrap();
        assert_eq!(ProfileBook::load(&write(&d, &toml::to_string(&b).unwrap())).unwrap().active, 0);
    }

    #[test]
    fn next_wraps_around() {
        let mut b = ProfileBook::defaults();
        let names: Vec<String> = (0..4).map(|_| b.next().name.clone()).collect();
        assert_eq!(names, ["Robô", "Rádio", "Esquilo", "Michael"]);
        assert_eq!(b.active, 0);
        assert_eq!(b.active_profile().name, "Michael");
    }

    #[test]
    fn remove_keeps_at_least_one_and_fixes_active() {
        let mut b = ProfileBook::defaults();
        b.select(3).unwrap();
        b.remove(3).unwrap();
        assert_eq!(b.active, 2);
        b.select(0).unwrap();
        b.remove(1).unwrap();
        assert_eq!(b.active_profile().name, "Michael");
        b.remove(1).unwrap();
        assert!(b.remove(0).is_err());
        assert_eq!(b.profiles.len(), 1);
    }

    #[test]
    fn upsert_appends_and_limits_to_eight() {
        let mut b = ProfileBook::defaults();
        let mut p = michael();
        p.name = "Novo".into();
        assert_eq!(b.upsert(None, p.clone()).unwrap(), 4);
        p.pitch = 3;
        assert_eq!(b.upsert(Some(4), p.clone()).unwrap(), 4);
        assert_eq!(b.profiles[4].pitch, 3);
        for _ in 5..8 {
            b.upsert(None, p.clone()).unwrap();
        }
        assert!(b.upsert(None, p.clone()).is_err());
        assert!(b.upsert(Some(20), p.clone()).is_err());
        p.speed = 0.1;
        assert!(b.upsert(Some(0), p).is_err());
    }

    #[test]
    fn store_saves_and_notifies_in_change_order_across_threads() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("profiles.toml");
        let store = std::sync::Arc::new(ProfileStore::new(path.clone(), ProfileBook::defaults()));
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let workers: Vec<_> = (0..2)
            .map(|_| {
                let (store, seen) = (store.clone(), seen.clone());
                std::thread::spawn(move || {
                    for _ in 0..50 {
                        store
                            .change(
                                |b| {
                                    b.next();
                                    Ok(())
                                },
                                |b, save_error| {
                                    assert!(save_error.is_none());
                                    seen.lock().unwrap().push(b.active);
                                },
                            )
                            .unwrap();
                    }
                })
            })
            .collect();
        for w in workers {
            w.join().unwrap();
        }
        let seen = seen.lock().unwrap();
        let expected: Vec<usize> = (1..=100).map(|i| i % 4).collect();
        assert_eq!(*seen, expected, "notifications out of order");
        assert_eq!(ProfileBook::load(&path).unwrap(), store.snapshot(), "file differs from memory");
    }

    #[test]
    fn store_refuses_an_invalid_change_and_keeps_the_book() {
        let d = tempfile::tempdir().unwrap();
        let store = ProfileStore::new(d.path().join("profiles.toml"), ProfileBook::defaults());
        let e = store.change(|b| b.select(9), |_, _| panic!("no notification for a refused change"));
        assert!(e.is_err());
        assert_eq!(store.snapshot(), ProfileBook::defaults());
        assert!(!d.path().join("profiles.toml").exists());
    }

    #[test]
    fn invalid_select_is_error() {
        assert!(ProfileBook::defaults().select(4).is_err());
    }
}
