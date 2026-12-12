//! Error type shared by all service clients.

/// Result alias used throughout [`crate`].
pub type Result<T> = std::result::Result<T, Error>;

/// Anything that can go wrong while talking to an online service.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The request never produced a response (DNS, TLS, timeout, ...).
    #[error("HTTP transport error: {0}")]
    Http(String),

    /// The service answered with a non-2xx status.
    #[error("HTTP {status}: {message}")]
    Api { status: u16, message: String },

    /// Authentication is missing, expired or rejected.
    #[error("authentication error: {0}")]
    Auth(String),

    /// The service reported an application-level error (GraphQL `errors`,
    /// MAL's `error` field, ...).
    #[error("service error: {0}")]
    Service(String),

    /// The response body could not be understood.
    #[error("malformed response: {0}")]
    Decode(#[from] serde_json::Error),

    /// The caller passed something the client cannot use (bad ID, empty
    /// update, ...).
    #[error("invalid request: {0}")]
    Invalid(String),
}
