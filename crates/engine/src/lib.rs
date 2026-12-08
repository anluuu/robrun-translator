//! Rob Run translator engine: speech in Portuguese → English speech on a virtual cable.

#[cfg(all(feature = "nvidia", feature = "amd"))]
compile_error!("pick one GPU flavor: build with either the `nvidia` or the `amd` feature, not both");
#[cfg(not(any(feature = "nvidia", feature = "amd")))]
compile_error!("pick a GPU flavor: build with the `nvidia` (default) or the `amd` feature");

pub mod asr;
pub mod audio_types;
pub mod devices;
pub mod effects;
pub mod error;
pub mod espeak;
pub mod focus;
pub mod glossary;
pub mod gpu;
pub mod keys;
pub mod live;
pub mod mixer;
pub mod output;
pub mod overlay;
pub mod paths;
pub mod pipeline;
pub mod pitch;
pub mod profiles;
pub mod recorder;
pub mod resample;
pub mod runtime;
pub mod screen;
pub mod settings;
pub mod setup;
pub mod sounds;
pub mod text;
pub mod tts;
pub mod voices;

pub use error::EngineError;
pub use glossary::Glossary;
pub use paths::DataDir;
pub use profiles::ProfileBook;
pub use settings::Settings;
