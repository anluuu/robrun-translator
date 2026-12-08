//! Where models, runtime DLLs and user files live.

use std::path::{Path, PathBuf};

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
    /// The Kokoro model this build runs.
    pub fn kokoro_model(&self) -> PathBuf {
        self.kokoro_model_for(crate::gpu::GPU)
    }
    /// The AMD flavor runs a copy rewritten for DirectML (see scripts/patch-kokoro-dml.py).
    pub fn kokoro_model_for(&self, gpu: crate::gpu::Gpu) -> PathBuf {
        match gpu {
            crate::gpu::Gpu::Nvidia => self.root.join("models/kokoro/kokoro-v1.0.onnx"),
            crate::gpu::Gpu::Amd => self.root.join("models/kokoro/kokoro-v1.0-dml.onnx"),
        }
    }
    pub fn kokoro_voices(&self) -> PathBuf {
        self.root.join("models/kokoro/voices-v1.0.bin")
    }
    pub fn runtime_dir(&self) -> PathBuf {
        self.root.join("runtime")
    }
    /// The installer puts espeak next to the exe; dev builds keep it in the data dir.
    pub fn espeak_dir(&self) -> PathBuf {
        let exe = std::env::current_exe().ok();
        self.espeak_dir_in(exe.as_deref().and_then(Path::parent))
    }
    pub fn espeak_dir_in(&self, exe_dir: Option<&Path>) -> PathBuf {
        match exe_dir.map(|d| d.join("espeak")) {
            Some(dir) if dir.join("espeak-ng.dll").is_file() => dir,
            _ => self.root.join("espeak"),
        }
    }
    pub fn espeak_dll(&self) -> PathBuf {
        self.espeak_dir().join("espeak-ng.dll")
    }
    /// The folder that contains `espeak-ng-data`.
    pub fn espeak_data_parent(&self) -> PathBuf {
        self.espeak_dir()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn espeak_next_to_the_exe_wins() {
        let (exe, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let dir = DataDir { root: data.path().to_path_buf() };
        assert_eq!(dir.espeak_dir_in(Some(exe.path())), data.path().join("espeak"));
        std::fs::create_dir_all(exe.path().join("espeak")).unwrap();
        std::fs::write(exe.path().join("espeak/espeak-ng.dll"), b"x").unwrap();
        assert_eq!(dir.espeak_dir_in(Some(exe.path())), exe.path().join("espeak"));
    }

    #[test]
    fn kokoro_path_depends_on_the_flavor() {
        use crate::gpu::Gpu;
        let d = DataDir { root: "C:/d".into() };
        assert!(d.kokoro_model_for(Gpu::Nvidia).ends_with("models/kokoro/kokoro-v1.0.onnx"));
        assert!(d.kokoro_model_for(Gpu::Amd).ends_with("models/kokoro/kokoro-v1.0-dml.onnx"));
    }
}
