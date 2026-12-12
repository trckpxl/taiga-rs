//! Error type for the storage layer.

/// Errors produced while opening the database or reading/writing data.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("invalid XML: {0}")]
    Xml(String),

    #[error("invalid data: {0}")]
    InvalidData(String),
}

/// Convenience alias used throughout this crate.
pub type Result<T> = std::result::Result<T, Error>;
