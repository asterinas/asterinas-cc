//! Probe identifier generation and the request header that carries it.

use serde::Serialize;

use crate::error::Error;

/// Request header used to associate one request with the attestations it triggers.
pub const TRACE_HEADER: &str = "x-tng-trace-nonce";

/// A request header the caller attaches to its own request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TraceHeader {
    /// Header name.
    pub name: String,
    /// Header value: 64 lowercase hexadecimal characters.
    pub value: String,
}

/// One probe identifier.
///
/// The session holds only the nonce. It never sends a request: the caller
/// attaches [`TraceSession::header`] to its own business request and later hands
/// the nonce back for collection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceSession {
    nonce: [u8; 32],
}

impl TraceSession {
    /// Creates a session with a fresh 32-byte random nonce.
    ///
    /// # Errors
    ///
    /// Returns [`Error::RandomUnavailable`] when the system random source fails.
    pub fn new() -> Result<Self, Error> {
        let mut nonce = [0_u8; 32];
        getrandom::fill(&mut nonce).map_err(|_| Error::RandomUnavailable)?;
        Ok(Self { nonce })
    }

    /// Rebuilds a session from an explicit nonce, for reproducing a probe.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidNonce`] unless the input is exactly 64
    /// hexadecimal characters. Upper case input is accepted and normalised.
    pub fn from_nonce_hex(value: &str) -> Result<Self, Error> {
        let trimmed = value.trim();
        if trimmed.len() != 64 {
            return Err(Error::InvalidNonce(format!(
                "expected 64 hexadecimal characters, got {}",
                trimmed.len()
            )));
        }
        if !trimmed.chars().all(|ch| ch.is_ascii_hexdigit()) {
            return Err(Error::InvalidNonce(
                "expected hexadecimal characters only".to_string(),
            ));
        }
        let bytes = hex::decode(trimmed.to_ascii_lowercase())
            .map_err(|error| Error::InvalidNonce(error.to_string()))?;
        let nonce: [u8; 32] = bytes
            .try_into()
            .map_err(|_| Error::InvalidNonce("expected 32 bytes".to_string()))?;
        Ok(Self { nonce })
    }

    /// Returns the nonce as 64 lowercase hexadecimal characters.
    #[must_use]
    pub fn nonce_hex(&self) -> String {
        hex::encode(self.nonce)
    }

    /// Returns the header the caller attaches to its request.
    #[must_use]
    pub fn header(&self) -> TraceHeader {
        TraceHeader {
            name: TRACE_HEADER.to_string(),
            value: self.nonce_hex(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_distinct_nonces() {
        let first = TraceSession::new().expect("random");
        let second = TraceSession::new().expect("random");
        assert_ne!(first.nonce_hex(), second.nonce_hex());
        assert_eq!(first.nonce_hex().len(), 64);
        assert_eq!(first.header().name, TRACE_HEADER);
        assert_eq!(first.header().value, first.nonce_hex());
    }

    #[test]
    fn normalises_upper_case_input() {
        let upper = "A".repeat(64);
        let session = TraceSession::from_nonce_hex(&upper).expect("valid");
        assert_eq!(session.nonce_hex(), "a".repeat(64));
    }

    #[test]
    fn reuses_explicit_nonce() {
        let raw = "0123456789abcdef".repeat(4);
        let first = TraceSession::from_nonce_hex(&raw).expect("valid");
        let second = TraceSession::from_nonce_hex(&raw).expect("valid");
        assert_eq!(first.header(), second.header());
        assert_eq!(first.header().value, raw);
    }

    #[test]
    fn rejects_wrong_length() {
        let error = TraceSession::from_nonce_hex("abc").expect_err("short");
        assert!(matches!(error, Error::InvalidNonce(_)));
    }

    #[test]
    fn rejects_non_hex() {
        let raw = "z".repeat(64);
        let error = TraceSession::from_nonce_hex(&raw).expect_err("non hex");
        assert!(matches!(error, Error::InvalidNonce(_)));
    }
}
