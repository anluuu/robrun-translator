//! Rob Run translator engine: speech in Portuguese → English speech on a virtual cable.

pub mod asr;
pub mod audio_types;
pub mod error;
pub mod runtime;
pub mod focus;
pub mod glossary;
pub mod keys;
pub mod paths;
pub mod settings;
pub mod text;

pub use error::EngineError;
pub use glossary::Glossary;
pub use paths::DataDir;
pub use settings::Settings;
