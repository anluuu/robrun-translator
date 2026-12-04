//! Where models, runtime DLLs and user files live.

use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct DataDir {
    pub root: PathBuf,
}

impl DataDir {
    /// `RRT_DATA_DIR` if set, else `%LOCALAPPDATA%\RobRunTranslator`.
    pub fn resolve() -> DataDir {
        let root = match std::env::var_os("RRT_DATA_DIR") {
            Some(dir) if !dir.is_empty() => PathBuf::from(dir),
            _ => PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("RobRunTranslator"),
        };
        DataDir { root }
    }

    pub fn whisper_model(&self) -> PathBuf {
        self.root.join("models/whisper/ggml-medium-q8_0.bin")
    }
    pub fn vad_model(&self) -> PathBuf {
        self.root.join("models/whisper/ggml-silero-v5.1.2.bin")
    }
    pub fn kokoro_model(&self) -> PathBuf {
        self.root.join("models/kokoro/kokoro-v1.0.onnx")
    }
    pub fn kokoro_voices(&self) -> PathBuf {
        self.root.join("models/kokoro/voices-v1.0.bin")
    }
    pub fn kokoro_vocab(&self) -> PathBuf {
        self.root.join("models/kokoro/vocab.json")
    }
    pub fn runtime_dir(&self) -> PathBuf {
        self.root.join("runtime")
    }
    pub fn espeak_dll(&self) -> PathBuf {
        self.root.join("espeak/espeak-ng.dll")
    }
    pub fn espeak_data_parent(&self) -> PathBuf {
        self.root.join("espeak")
    }
    pub fn settings_file(&self) -> PathBuf {
        self.root.join("settings.toml")
    }
    pub fn glossary_file(&self) -> PathBuf {
        self.root.join("glossary.toml")
    }
    pub fn profiles_file(&self) -> PathBuf {
        self.root.join("profiles.toml")
    }
    pub fn sounds_file(&self) -> PathBuf {
        self.root.join("sounds.toml")
    }
    /// Copies of the soundboard's files (the user's originals may move).
    pub fn sounds_dir(&self) -> PathBuf {
        self.root.join("sounds")
    }
}
