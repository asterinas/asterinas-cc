//! 自签证书环境下只有显式放行才能连通：默认策略拒绝，`AcceptAny` 通过。

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use trace_recheck::{CollectOptions, Error, InfravsClient, TlsPolicy};

/// 起一个自签证书的假证明记录服务，返回它的地址。
fn serve_self_signed() -> String {
    let generated = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_string()])
        .expect("generate certificate");
    let cert = generated.cert.der().clone();
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(generated.signing_key.serialize_der());

    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("protocol versions")
        .with_no_client_auth()
        .with_single_cert(vec![cert], key.into())
        .expect("server config");
    let config = Arc::new(config);

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(tcp) = stream else { break };
            let Ok(connection) = rustls::ServerConnection::new(config.clone()) else {
                break;
            };
            let mut tls = rustls::StreamOwned::new(connection, tcp);
            let mut buffer = [0_u8; 4096];
            let Ok(read) = tls.read(&mut buffer) else {
                continue;
            };
            if read == 0 {
                continue;
            }
            let request = String::from_utf8_lossy(&buffer);
            let path = request
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/");
            let body = if path.starts_with("/api/v1/attestations?nonce=") {
                r#"{"data":[{"attestation_id":"hop-1","app_name":"tng","created_at":"2026-12-11T00:00:01Z"}],"meta":{"total":1}}"#
            } else {
                r#"{"token":"ear-token"}"#
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = tls.write_all(response.as_bytes());
            let _ = tls.flush();
        }
    });
    format!("https://{addr}")
}

fn options() -> CollectOptions {
    CollectOptions {
        poll_timeout: Duration::from_millis(300),
        poll_interval: Duration::from_millis(50),
        expected_hops: Some(1),
    }
}

#[test]
fn the_default_policy_rejects_a_self_signed_service() {
    let base_url = serve_self_signed();
    let client = InfravsClient::new(base_url, "key");
    let error = client
        .collect(&"ab".repeat(32), &options())
        .expect_err("默认策略必须拒绝自签证书");
    assert!(
        matches!(error, Error::Request(_)),
        "应为请求失败而非静默空结果：{error:?}"
    );
}

#[test]
fn accept_any_reaches_a_self_signed_service() {
    let base_url = serve_self_signed();
    let client = InfravsClient::new(base_url, "key").with_tls(TlsPolicy::AcceptAny);
    let ears = client
        .collect(&"ab".repeat(32), &options())
        .expect("显式放行后应能采集");
    assert_eq!(ears.len(), 1);
    assert_eq!(ears[0].attestation_id, "hop-1");
    assert_eq!(ears[0].token, "ear-token");
}
