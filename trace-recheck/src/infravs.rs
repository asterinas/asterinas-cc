//! Collection of attestation records from an attestation service.

use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::error::Error;
use crate::tls::TlsPolicy;

/// Collection behaviour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectOptions {
    /// Total time to keep polling for records.
    pub poll_timeout: Duration,
    /// Delay between two polls.
    pub poll_interval: Duration,
    /// Number of hops the caller expects. When absent, the first non-empty
    /// result is returned without judging completeness.
    pub expected_hops: Option<usize>,
}

impl Default for CollectOptions {
    fn default() -> Self {
        Self {
            poll_timeout: Duration::from_secs(10),
            poll_interval: Duration::from_millis(500),
            expected_hops: None,
        }
    }
}

/// One collected attestation result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectedEar {
    /// Identifier of the attestation record.
    pub attestation_id: String,
    /// Application name reported by the attestation service.
    pub app_name: String,
    /// Record creation time as reported by the attestation service.
    pub created_at: String,
    /// Signed attestation result, in compact JWT form.
    pub token: String,
}

/// Client for the attestation service query API.
#[derive(Debug, Clone)]
pub struct InfravsClient {
    base_url: String,
    api_key: String,
    timeout: Duration,
    tls: TlsPolicy,
}

impl InfravsClient {
    /// Creates a client.
    ///
    /// The access key is only ever sent as a bearer credential and is never
    /// included in error messages.
    #[must_use]
    pub fn new(base_url: impl Into<String>, api_key: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            api_key: api_key.into(),
            timeout: Duration::from_secs(10),
            tls: TlsPolicy::System,
        }
    }

    /// Overrides the per-request timeout.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Overrides how the peer certificate chain is trusted.
    ///
    /// [`TlsPolicy::AcceptAny`] exists for services fronted by a self-signed
    /// certificate; it disables peer authentication and must not be used
    /// against a service the caller actually needs to authenticate.
    #[must_use]
    pub fn with_tls(mut self, tls: TlsPolicy) -> Self {
        self.tls = tls;
        self
    }

    /// Collects every record bound to `nonce`.
    ///
    /// An empty result is not an error: it means no record was observed within
    /// the polling window.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidNonce`] for a malformed nonce,
    /// [`Error::Status`] for a non-success response, and
    /// [`Error::Request`] when the request cannot be completed.
    pub fn collect(
        &self,
        nonce: &str,
        options: &CollectOptions,
    ) -> Result<Vec<CollectedEar>, Error> {
        let nonce = normalise_nonce(nonce)?;
        let deadline = Instant::now() + options.poll_timeout;
        let mut last: Vec<CollectedEar> = Vec::new();

        loop {
            let rows = self.list(&nonce)?;
            if !rows.is_empty() {
                last = self.details(&rows)?;
                if options
                    .expected_hops
                    .is_none_or(|expected| last.len() >= expected)
                {
                    break;
                }
            }
            if Instant::now() >= deadline {
                break;
            }
            thread::sleep(options.poll_interval);
        }

        last.sort_by(|left, right| {
            left.created_at
                .cmp(&right.created_at)
                .then_with(|| left.attestation_id.cmp(&right.attestation_id))
        });
        Ok(last)
    }

    fn list(&self, nonce: &str) -> Result<Vec<ListRow>, Error> {
        let url = format!("{}/api/v1/attestations?nonce={nonce}", self.base_url);
        let body = self.get(&url)?;
        let value: Value = serde_json::from_slice(&body)
            .map_err(|error| Error::InvalidResponse(format!("list is not JSON: {error}")))?;
        let data = value
            .get("data")
            .and_then(Value::as_array)
            .ok_or_else(|| Error::InvalidResponse("list has no data array".to_string()))?;

        let mut rows = Vec::new();
        for item in data {
            let Some(id) = item.get("attestation_id").and_then(Value::as_str) else {
                continue;
            };
            rows.push(ListRow {
                attestation_id: id.to_string(),
                app_name: item
                    .get("app_name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                created_at: item
                    .get("created_at")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
            });
        }
        Ok(rows)
    }

    fn details(&self, rows: &[ListRow]) -> Result<Vec<CollectedEar>, Error> {
        let mut collected = Vec::with_capacity(rows.len());
        for row in rows {
            let url = format!(
                "{}/api/v1/attestations/{}",
                self.base_url, row.attestation_id
            );
            let body = self.get(&url)?;
            let value: Value = serde_json::from_slice(&body)
                .map_err(|error| Error::InvalidResponse(format!("detail is not JSON: {error}")))?;
            let token = value
                .get("token")
                .and_then(Value::as_str)
                .ok_or_else(|| Error::InvalidResponse("detail has no token".to_string()))?;
            collected.push(CollectedEar {
                attestation_id: row.attestation_id.clone(),
                app_name: row.app_name.clone(),
                created_at: row.created_at.clone(),
                token: token.to_string(),
            });
        }
        Ok(collected)
    }

    fn get(&self, url: &str) -> Result<Vec<u8>, Error> {
        let client = self
            .tls
            .apply(reqwest::blocking::Client::builder().timeout(self.timeout))?
            .build()
            .map_err(|error| Error::Request(error.to_string()))?;
        let response = client
            .get(url)
            .header("Authorization", format!("Bearer {}", self.api_key))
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
        Ok(bytes.to_vec())
    }
}

struct ListRow {
    attestation_id: String,
    app_name: String,
    created_at: String,
}

fn normalise_nonce(nonce: &str) -> Result<String, Error> {
    let trimmed = nonce.trim();
    if trimmed.len() != 64 || !trimmed.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return Err(Error::InvalidNonce(
            "expected 64 hexadecimal characters".to_string(),
        ));
    }
    Ok(trimmed.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Server {
        base_url: String,
        _handle: thread::JoinHandle<()>,
    }

    /// Serves a scripted sequence of responses for `/api/v1/attestations`.
    fn serve(list_bodies: Vec<String>, detail_token: String) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let calls = Arc::new(AtomicUsize::new(0));
        let handle = thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buffer = [0_u8; 4096];
                let _ = stream.read(&mut buffer);
                let request = String::from_utf8_lossy(&buffer);
                let path = request
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/")
                    .to_string();
                let body = if path.starts_with("/api/v1/attestations?nonce=") {
                    let index = calls.fetch_add(1, Ordering::SeqCst);
                    list_bodies
                        .get(index)
                        .cloned()
                        .unwrap_or_else(|| list_bodies.last().cloned().unwrap_or_default())
                } else {
                    format!(r#"{{"token":"{detail_token}"}}"#)
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        Server {
            base_url: format!("http://{addr}"),
            _handle: handle,
        }
    }

    fn serve_status(status: u16) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let handle = thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buffer = [0_u8; 2048];
                let _ = stream.read(&mut buffer);
                let response = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        Server {
            base_url: format!("http://{addr}"),
            _handle: handle,
        }
    }

    fn row(id: &str, created_at: &str) -> String {
        format!(r#"{{"attestation_id":"{id}","app_name":"tng","created_at":"{created_at}"}}"#)
    }

    #[test]
    fn collects_and_sorts_records() {
        let list = format!(
            r#"{{"data":[{},{}],"meta":{{"total":2}}}}"#,
            row("b", "2026-12-11T00:00:02Z"),
            row("a", "2026-12-11T00:00:01Z")
        );
        let server = serve(vec![list], "signed-ear".to_string());
        let client = InfravsClient::new(server.base_url, "secret-key");
        let options = CollectOptions {
            poll_timeout: Duration::from_millis(10),
            poll_interval: Duration::from_millis(1),
            expected_hops: Some(2),
        };
        let ears = client.collect(&"ab".repeat(32), &options).expect("collect");
        assert_eq!(ears.len(), 2);
        assert_eq!(ears[0].attestation_id, "a");
        assert_eq!(ears[1].attestation_id, "b");
        assert_eq!(ears[0].app_name, "tng");
        assert_eq!(ears[0].token, "signed-ear");
    }

    #[test]
    fn empty_result_is_not_an_error() {
        let server = serve(
            vec![r#"{"data":[],"meta":{"total":0}}"#.to_string()],
            "t".to_string(),
        );
        let client = InfravsClient::new(server.base_url, "secret-key");
        let options = CollectOptions {
            poll_timeout: Duration::from_millis(5),
            poll_interval: Duration::from_millis(1),
            expected_hops: Some(1),
        };
        let ears = client.collect(&"cd".repeat(32), &options).expect("collect");
        assert!(ears.is_empty());
    }

    #[test]
    fn polls_until_expected_hops() {
        let empty = r#"{"data":[],"meta":{"total":0}}"#.to_string();
        let hit = format!(r#"{{"data":[{}],"meta":{{"total":1}}}}"#, row("x", "t"));
        let server = serve(vec![empty, hit], "t".to_string());
        let client = InfravsClient::new(server.base_url, "k");
        let options = CollectOptions {
            poll_timeout: Duration::from_secs(2),
            poll_interval: Duration::from_millis(1),
            expected_hops: Some(1),
        };
        let ears = client.collect(&"ef".repeat(32), &options).expect("collect");
        assert_eq!(ears.len(), 1);
    }

    #[test]
    fn reports_bad_request() {
        let server = serve_status(400);
        let client = InfravsClient::new(server.base_url, "k");
        let error = client
            .collect(&"ab".repeat(32), &CollectOptions::default())
            .expect_err("400");
        assert!(matches!(error, Error::Status { status: 400 }));
    }

    #[test]
    fn reports_unauthorised() {
        let server = serve_status(401);
        let client = InfravsClient::new(server.base_url, "k");
        let error = client
            .collect(&"ab".repeat(32), &CollectOptions::default())
            .expect_err("401");
        assert!(matches!(error, Error::Status { status: 401 }));
    }

    #[test]
    fn reports_server_failure() {
        let server = serve_status(503);
        let client = InfravsClient::new(server.base_url, "k");
        let error = client
            .collect(&"ab".repeat(32), &CollectOptions::default())
            .expect_err("503");
        assert!(matches!(error, Error::Status { status: 503 }));
    }

    #[test]
    fn rejects_bad_nonce() {
        let client = InfravsClient::new("http://127.0.0.1:1", "k");
        let error = client
            .collect("abc", &CollectOptions::default())
            .expect_err("bad nonce");
        assert!(matches!(error, Error::InvalidNonce(_)));
    }

    #[test]
    fn error_messages_do_not_leak_the_key() {
        let client = InfravsClient::new("http://127.0.0.1:1", "super-secret-key");
        let error = client
            .collect(&"ab".repeat(32), &CollectOptions::default())
            .expect_err("unreachable");
        assert!(!error.to_string().contains("super-secret-key"));
        assert!(!format!("{error:?}").contains("super-secret-key"));
    }
}
