//! TLS trust policy shared by the network-facing reference sources.
//!
//! Services fronted by a self-signed leaf certificate cannot be verified
//! against the platform trust store, and rustls has no "trust everything"
//! switch. [`TlsPolicy::AcceptAny`] is the explicit escape hatch for those
//! deployments; it is never the default.

use reqwest::Certificate;
use reqwest::blocking::ClientBuilder;

use crate::error::Error;

/// How far a client trusts the peer certificate chain.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum TlsPolicy {
    /// Verify against the platform trust store.
    #[default]
    System,
    /// Verify against the platform trust store plus the given PEM bundles.
    ExtraRoots(Vec<Vec<u8>>),
    /// Accept any certificate, including self-signed, expired and
    /// hostname-mismatched ones.
    ///
    /// The connection stays encrypted, but it no longer proves who the peer is:
    /// a network attacker can present its own certificate and be accepted.
    AcceptAny,
}

impl TlsPolicy {
    /// Applies the policy to a blocking client builder.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Request`] when an extra root is not a valid PEM
    /// certificate.
    pub(crate) fn apply(&self, mut builder: ClientBuilder) -> Result<ClientBuilder, Error> {
        match self {
            Self::System => {}
            Self::ExtraRoots(pems) => {
                for pem in pems {
                    let blocks = split_pem(pem);
                    if blocks.is_empty() && pem.iter().any(|byte| !byte.is_ascii_whitespace()) {
                        return Err(Error::Request(
                            "invalid extra CA: no certificate found".to_string(),
                        ));
                    }
                    for block in blocks {
                        let certificate = Certificate::from_pem(&block).map_err(|error| {
                            Error::Request(format!("invalid extra CA: {error}"))
                        })?;
                        builder = builder.add_root_certificate(certificate);
                    }
                }
            }
            Self::AcceptAny => {
                builder = builder.danger_accept_invalid_certs(true);
            }
        }
        Ok(builder)
    }
}

fn split_pem(pem: &[u8]) -> Vec<Vec<u8>> {
    let text = String::from_utf8_lossy(pem);
    let mut blocks = Vec::new();
    let mut current = String::new();
    let mut inside = false;
    for line in text.lines() {
        if line.contains("BEGIN CERTIFICATE") {
            inside = true;
            current.clear();
        }
        if inside {
            current.push_str(line);
            current.push('\n');
        }
        if line.contains("END CERTIFICATE") && inside {
            inside = false;
            blocks.push(current.as_bytes().to_vec());
        }
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn builder() -> ClientBuilder {
        reqwest::blocking::Client::builder()
    }

    #[test]
    fn the_default_policy_is_the_platform_store() {
        assert_eq!(TlsPolicy::default(), TlsPolicy::System);
    }

    #[test]
    fn accept_any_builds_a_client() {
        let client = TlsPolicy::AcceptAny
            .apply(builder())
            .expect("policy applies")
            .build();
        assert!(client.is_ok(), "accept-any 策略应能构建客户端");
    }

    #[test]
    fn extra_roots_reject_a_non_certificate() {
        let error = TlsPolicy::ExtraRoots(vec![b"not a certificate".to_vec()])
            .apply(builder())
            .expect_err("garbage PEM must be rejected");
        assert!(
            error.to_string().contains("invalid extra CA"),
            "错误应说明附加根证书无效：{error}"
        );
    }

    #[test]
    fn extra_roots_accept_an_empty_bundle() {
        assert!(
            TlsPolicy::ExtraRoots(vec![b"   \n".to_vec()])
                .apply(builder())
                .is_ok(),
            "空白输入表示没有附加根证书"
        );
    }

    #[test]
    fn extra_roots_skip_input_without_certificate_blocks() {
        assert!(split_pem(b"-----BEGIN PRIVATE KEY-----\nabc\n").is_empty());
        let blocks =
            split_pem(b"junk\n-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----\n");
        assert_eq!(blocks.len(), 1);
    }
}
