//! Rob Run translator engine: speech in Portuguese → English speech on a virtual cable.

pub mod asr;
pub mod audio_types;
pub mod devices;
pub mod effects;
pub mod error;
pub mod espeak;
pub mod focus;
pub mod glossary;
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
