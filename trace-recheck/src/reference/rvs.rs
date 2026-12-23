//! Online reference value retrieval.
//!
//! The service only transports documents; the caller still parses them locally.
//! Signature verification is out of scope for this implementation.

use std::time::Duration;

use crate::error::Error;
use crate::tls::TlsPolicy;

/// Fetches the documents identified by `ids`.
///
/// # Errors
///
/// Returns [`Error::Status`] when the service rejects a request and
/// [`Error::Request`] when a request cannot be completed.
pub fn fetch(
    base_url: &str,
    tenant_id: &str,
    api_key: Option<&str>,
    tls: &TlsPolicy,
    ids: &[String],
) -> Result<Vec<(String, Vec<u8>)>, Error> {
    // Reference CoRIM documents can be large; allow slow links to finish downloading.
    let client = tls
        .apply(reqwest::blocking::Client::builder().timeout(Duration::from_secs(120)))?
        .build()
        .map_err(|error| Error::Request(error.to_string()))?;

    let base = base_url.trim_end_matches('/');
    let mut documents = Vec::new();
    for id in ids {
        let url = format!("{base}/api/v1/corims/{id}/raw");
        let mut request = client.get(&url).header("X-Tenant-Id", tenant_id);
        if let Some(key) = api_key.filter(|key| !key.trim().is_empty()) {
            request = request.header("Authorization", format!("Bearer {key}"));
        }
        let response = request
            .send()
            .map_err(|error| Error::Request(error.to_string()))?;
        let status = response.status();
        if !status.is_success() {
            return Err(Error::Status {
                status: status.as_u16(),
            });
        }
        let bytes = response
            .bytes()
            .map_err(|error| Error::Request(error.to_string()))?;
        documents.push((id.clone(), bytes.to_vec()));
    }
    documents.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(documents)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    struct Server {
        base_url: String,
        _handle: thread::JoinHandle<()>,
    }

    fn serve(status: u16) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let handle = thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buffer = [0_u8; 2048];
                let _ = stream.read(&mut buffer);
                let body = b"document";
                let response = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.write_all(body);
            }
        });
        Server {
            base_url: format!("http://{addr}"),
            _handle: handle,
        }
    }

    #[test]
    fn fetches_each_document() {
        let server = serve(200);
        let documents = fetch(
            &server.base_url,
            "tenant",
            Some("key"),
            &TlsPolicy::System,
            &["b".to_string(), "a".to_string()],
        )
        .expect("fetch");
        assert_eq!(documents.len(), 2);
        assert_eq!(documents[0].0, "a");
        assert_eq!(documents[0].1, b"document");
    }

    #[test]
    fn reports_unauthorised() {
        let server = serve(401);
        let error = fetch(
            &server.base_url,
            "tenant",
            None,
            &TlsPolicy::System,
            &["a".to_string()],
        )
        .expect_err("401");
        assert!(matches!(error, Error::Status { status: 401 }));
    }

    #[test]
    fn reports_missing_document() {
        let server = serve(404);
        let error = fetch(
            &server.base_url,
            "tenant",
            None,
            &TlsPolicy::System,
            &["a".to_string()],
        )
        .expect_err("404");
        assert!(matches!(error, Error::Status { status: 404 }));
    }

    #[test]
    fn reports_server_failure() {
        let server = serve(500);
        let error = fetch(
            &server.base_url,
            "tenant",
            None,
            &TlsPolicy::System,
            &["a".to_string()],
        )
        .expect_err("500");
        assert!(matches!(error, Error::Status { status: 500 }));
    }

    #[test]
    fn error_messages_do_not_leak_the_key() {
        let server = serve(401);
        let error = fetch(
            &server.base_url,
            "tenant",
            Some("top-secret"),
            &TlsPolicy::System,
            &["a".to_string()],
        )
        .expect_err("401");
        assert!(!error.to_string().contains("top-secret"));
    }
}
