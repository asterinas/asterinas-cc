//! Error types for trace collection and reference-value comparison.

/// Failure modes of this crate.
///
/// Error messages never carry credentials: access keys are sent as request
/// headers and are deliberately excluded from every message built here.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The supplied nonce is not 64 hexadecimal characters.
    #[error("invalid nonce: {0}")]
    InvalidNonce(String),
    /// The system random source is unavailable.
    #[error("random source unavailable")]
    RandomUnavailable,
    /// A request could not be issued or completed.
    #[error("request failed: {0}")]
    Request(String),
    /// An upstream service returned a non-success status.
    #[error("upstream returned status {status}")]
    Status {
        /// HTTP status code.
        status: u16,
    },
    /// A response body did not match the expected shape.
    #[error("invalid response: {0}")]
    InvalidResponse(String),
    /// The attestation result document could not be decoded.
    #[error("invalid attestation result: {0}")]
    InvalidEar(String),
    /// A reference value document could not be decoded.
    #[error("invalid reference value: {0}")]
    InvalidCorim(String),
    /// A reference value container could not be read.
    #[error("invalid reference bundle: {0}")]
    InvalidBundle(String),
    /// Filesystem failure while reading local reference values.
    #[error("io failed: {0}")]
    Io(#[from] std::io::Error),
    /// JSON (de)serialization failure.
    #[error("json failed: {0}")]
    Json(#[from] serde_json::Error),
}
