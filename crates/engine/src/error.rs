//! Errors shown to the user, so their messages are in Portuguese.

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("Configuração inválida: {0}")]
    Settings(String),
    #[error("Glossário inválido: {0}")]
    Glossary(String),
    #[error("Modelo: {0}")]
    Model(String),
    #[error("Dispositivo de áudio: {0}")]
    Device(String),
    #[error("Áudio: {0}")]
    Audio(String),
    #[error("Arquivos da placa de vídeo: {0}")]
    Runtime(String),
}
