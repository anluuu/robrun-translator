//! Rob Run translator engine: speech in Portuguese → English speech on a virtual cable.

pub mod error;
pub mod glossary;
pub mod paths;
pub mod settings;
pub mod text;

pub use error::EngineError;
pub use glossary::Glossary;
pub use paths::DataDir;
pub use settings::Settings;
