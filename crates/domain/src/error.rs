//! Shared error type used across the workspace.

use thiserror::Error;

/// Result alias using [`Error`].
pub type Result<T> = std::result::Result<T, Error>;

/// Top-level domain error.
#[derive(Debug, Error)]
pub enum Error {
    /// A configuration value was missing or invalid.
    #[error("configuration error: {0}")]
    Config(String),

    /// A value failed validation.
    #[error("{0}")]
    Validation(String),

    /// A requested entity was not found.
    #[error("{0}")]
    NotFound(String),

    /// A conflicting entity already exists.
    #[error("{0}")]
    AlreadyExists(String),

    /// The caller is not signed in, or the session is no longer valid.
    #[error("{0}")]
    Unauthorized(String),

    /// The caller is signed in but not allowed to do this.
    #[error("{0}")]
    Forbidden(String),

    /// A persistence-layer error.
    #[error("storage error: {0}")]
    Storage(String),

    /// (De)serialization failure.
    #[error("serialization error: {0}")]
    Serde(String),
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Serde(e.to_string())
    }
}
