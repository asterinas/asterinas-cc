use std::sync::Arc;
use tngui_core::{
    cache_salt::{CacheSaltHandle, CacheSaltPolicy},
    call_log::{CallFilter, CallLog},
    proxy::{ProxyRoute, start_proxy_with_log},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

#[tokio::test]
async fn records_response_and_preserves_wire_bytes_without_secrets() {
    let path = std::env::temp_dir().join(format!(
        "tngui-proxy-log-{}-{}.sqlite",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let log = CallLog::open(&path).unwrap();
    let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_port = upstream.local_addr().unwrap().port();
    let response_body = r#"{"id":"resp-verified-1","choices":[{"message":{"content":"secret output"},"finish_reason":"stop"}],"usage":{"prompt_tokens":10,"completion_tokens":3}}"#;
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nX-Request-Id: secret-key\r\nContent-Length: {}\r\n\r\n{}",
        response_body.len(),
        response_body
    )
    .into_bytes();
    let expected = response.clone();
    let upstream_task = tokio::spawn(async move {
        let (mut s, _) = upstream.accept().await.unwrap();
        let mut b = [0; 4096];
        let n = s.read(&mut b).await.unwrap();
        assert!(
            !String::from_utf8_lossy(&b[..n])
                .to_ascii_lowercase()
                .contains("x-tngui-agent-run-id")
        );
        assert!(
            !String::from_utf8_lossy(&b[..n])
                .to_ascii_lowercase()
                .contains("x-tngui-log-source")
        );
        s.write_all(&response).await.unwrap();
    });
    let reserve = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = reserve.local_addr().unwrap().port();
    drop(reserve);
    let handle = start_proxy_with_log(
        vec![ProxyRoute {
            out_host: "127.0.0.1".into(),
            out_port: port,
            internal_port: upstream_port,
            remote_host: "example.invalid".into(),
            models_origin: None,
            models_ca_files: Vec::new(),
        }],
        Arc::new(CacheSaltHandle::new(CacheSaltPolicy::ignore())),
        Some(log.clone()),
    )
    .await
    .unwrap();
    let body = r#"{"model":"model-a","messages":[{"role":"user","content":"secret prompt"}]}"#;
    let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    client.write_all(format!("POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nX-Tngui-Log-Source: {}\r\nAuthorization: Bearer   secret-key\r\nX-Tngui-Request-Id: 0123456789abcdef0123456789abcdef\r\nContent-Length: {}\r\n\r\n{}",log.source_marker(),body.len(),body).as_bytes()).await.unwrap();
    let mut got = Vec::new();
    client.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, expected);
    upstream_task.await.unwrap();
    handle.stop().await;
    log.flush().unwrap();
    let page = log.list(&CallFilter::default()).unwrap();
    assert_eq!(page.total, 1);
    let row = &page.items[0];
    let conn = rusqlite::Connection::open(&path).unwrap();
    let columns = conn
        .prepare("PRAGMA table_info(calls)")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(row.id, "0123456789abcdef0123456789abcdef");
    assert!(
        columns.iter().any(|column| column == "source"),
        "UI 调用来源未保存"
    );
    let source: Option<String> = conn
        .query_row("SELECT source FROM calls WHERE id = ?1", [&row.id], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(source.as_deref(), Some("client_ui"));
    assert_eq!(row.model.as_deref(), Some("model-a"));
    assert_eq!(row.status, "success");
    assert_eq!(row.upstream_request_id, None);
    assert_eq!(row.upstream_response_id.as_deref(), Some("resp-verified-1"));
    assert_eq!(row.input_tokens, Some(10));
    assert_eq!(row.output_tokens, Some(3));
    assert_eq!(row.input_token_source.as_deref(), Some("upstream_usage"));
    assert_eq!(row.output_token_source.as_deref(), Some("upstream_usage"));
    let db = std::fs::read(&path).unwrap();
    let bytes = String::from_utf8_lossy(&db);
    assert!(!bytes.contains("secret prompt"));
    assert!(!bytes.contains("secret-key"));
    assert!(!bytes.contains("secret output"));
}

#[tokio::test]
async fn credential_in_model_is_not_persisted() {
    let path = std::env::temp_dir().join(format!(
        "tngui-proxy-log-{}-{}.sqlite",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let log = CallLog::open(&path).unwrap();
    let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_port = upstream.local_addr().unwrap().port();
    let response_body = r#"{"id":"resp-verified-1","choices":[{"message":{"content":"secret output"},"finish_reason":"stop"}],"usage":{"prompt_tokens":10,"completion_tokens":3}}"#;
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nX-Request-Id: secret-key\r\nContent-Length: {}\r\n\r\n{}",
        response_body.len(),
        response_body
    )
    .into_bytes();
    let expected = response.clone();
    tokio::spawn(async move {
        let (mut s, _) = upstream.accept().await.unwrap();
        let mut b = [0; 4096];
        let _ = s.read(&mut b).await.unwrap();
        s.write_all(&response).await.unwrap();
    });
    let reserve = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = reserve.local_addr().unwrap().port();
    drop(reserve);
    let handle = start_proxy_with_log(
        vec![ProxyRoute {
            out_host: "127.0.0.1".into(),
            out_port: port,
            internal_port: upstream_port,
            remote_host: "example.invalid".into(),
            models_origin: None,
            models_ca_files: Vec::new(),
        }],
        Arc::new(CacheSaltHandle::new(CacheSaltPolicy::ignore())),
        Some(log.clone()),
    )
    .await
    .unwrap();
    let body = r#"{"model":"secret-key","messages":[{"role":"user","content":"secret prompt"}]}"#;
    let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    client.write_all(format!("POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nX-Tngui-Log-Source: {}\r\nAuthorization: Bearer   secret-key\r\nContent-Length: {}\r\n\r\n{}",log.source_marker(),body.len(),body).as_bytes()).await.unwrap();
    let mut got = Vec::new();
    client.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, expected);
    handle.stop().await;
    log.flush().unwrap();
    let page = log.list(&CallFilter::default()).unwrap();
    assert_eq!(page.total, 1);
    let row = &page.items[0];
    assert_eq!(row.model, None);
    assert_eq!(row.status, "success");
    assert_eq!(row.upstream_request_id, None);
    assert_eq!(row.upstream_response_id.as_deref(), Some("resp-verified-1"));
    assert_eq!(row.input_tokens, Some(10));
    assert_eq!(row.output_tokens, Some(3));
    let db = std::fs::read(&path).unwrap();
    let bytes = String::from_utf8_lossy(&db);
    assert!(!bytes.contains("secret prompt"));
    assert!(!bytes.contains("secret-key"));
    assert!(!bytes.contains("secret output"));
}

#[tokio::test]
async fn unreachable_tng_is_logged_as_a_connection_failure() {
    let path = std::env::temp_dir().join(format!(
        "tngui-proxy-fail-{}-{}.sqlite",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let log = CallLog::open(&path).unwrap();
    let reserve = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_port = reserve.local_addr().unwrap().port();
    drop(reserve);
    let reserve = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = reserve.local_addr().unwrap().port();
    drop(reserve);
    let handle = start_proxy_with_log(
        vec![ProxyRoute {
            out_host: "127.0.0.1".into(),
            out_port: port,
            internal_port: upstream_port,
            remote_host: "example.invalid".into(),
            models_origin: None,
            models_ca_files: Vec::new(),
        }],
        Arc::new(CacheSaltHandle::new(CacheSaltPolicy::ignore())),
        Some(log.clone()),
    )
    .await
    .unwrap();
    let body = r#"{"model":"model-a"}"#;
    let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    client.write_all(format!("POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nX-Tngui-Log-Source: {}\r\nContent-Length: {}\r\n\r\n{}",log.source_marker(),body.len(),body).as_bytes()).await.unwrap();
    let mut got = Vec::new();
    let _ = client.read_to_end(&mut got).await;
    handle.stop().await;
    log.flush().unwrap();
    let row = log.list(&CallFilter::default()).unwrap().items.remove(0);
    assert_eq!(row.status, "failure");
    assert_eq!(
        row.error_code.as_deref(),
        Some("upstream_connection_failed")
    );
    assert_eq!(row.http_status, None);
}

#[tokio::test]
async fn non_inference_paths_do_not_create_call_records() {
    let path = std::env::temp_dir().join(format!(
        "tngui-non-inference-{}-{}.sqlite",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let log = CallLog::open(&path).unwrap();
    let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_port = upstream.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut s, _) = upstream.accept().await.unwrap();
        let mut b = [0; 4096];
        let _ = s.read(&mut b).await;
        s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK")
            .await
            .unwrap();
    });
    let reserve = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = reserve.local_addr().unwrap().port();
    drop(reserve);
    let handle = start_proxy_with_log(
        vec![ProxyRoute {
            out_host: "127.0.0.1".into(),
            out_port: port,
            internal_port: upstream_port,
            remote_host: "example.invalid".into(),
            models_origin: None,
            models_ca_files: Vec::new(),
        }],
        Arc::new(CacheSaltHandle::new(CacheSaltPolicy::ignore())),
        Some(log.clone()),
    )
    .await
    .unwrap();
    let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    client
        .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\n\r\n")
        .await
        .unwrap();
    let mut response = Vec::new();
    client.read_to_end(&mut response).await.unwrap();
    handle.stop().await;
    log.flush().unwrap();
    assert_eq!(log.list(&CallFilter::default()).unwrap().total, 0);
}

#[tokio::test]
async fn external_model_requests_are_forwarded_and_recorded_by_protocol() {
    let path = std::env::temp_dir().join(format!(
        "tngui-external-{}-{}.sqlite",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let log = CallLog::open(&path).unwrap();
    let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_port = upstream.local_addr().unwrap().port();
    let endpoints = [
        (
            "/v1/chat/completions",
            "chat_completions",
            r#"{"choices":[{"finish_reason":"stop"}],"usage":{"prompt_tokens":2,"completion_tokens":3}}"#,
        ),
        (
            "/v1/responses",
            "responses",
            r#"{"status":"completed","usage":{"input_tokens":2,"output_tokens":3}}"#,
        ),
        (
            "/v1/messages",
            "messages",
            r#"{"type":"message","stop_reason":"end_turn","usage":{"input_tokens":2,"output_tokens":3}}"#,
        ),
    ];
    let server = tokio::spawn(async move {
        for (path, _, response_body) in endpoints {
            let (mut socket, _) = upstream.accept().await.unwrap();
            let mut buffer = [0u8; 4096];
            let size = socket.read(&mut buffer).await.unwrap();
            let request = String::from_utf8_lossy(&buffer[..size]);
            assert!(request.starts_with(&format!("POST /models/model-a{path} ")));
            assert!(!request.to_ascii_lowercase().contains("x-tngui-"));
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{response_body}",
                response_body.len(),
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        }
    });
    let reservation = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = reservation.local_addr().unwrap().port();
    drop(reservation);
    let proxy = start_proxy_with_log(
        vec![ProxyRoute {
            out_host: "127.0.0.1".into(),
            out_port: port,
            internal_port: upstream_port,
            remote_host: "example.invalid".into(),
            models_origin: None,
            models_ca_files: Vec::new(),
        }],
        Arc::new(CacheSaltHandle::new(CacheSaltPolicy::ignore())),
        Some(log.clone()),
    )
    .await
    .unwrap();
    let body = r#"{"model":"model-a"}"#;
    let unrelated_id = "11111111111111111111111111111111";
    for (path, _, _) in endpoints {
        let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let request = format!(
            "POST {path} HTTP/1.1\r\nHost: localhost\r\nX-Tngui-Log-Source: agent:forged\r\nX-Tngui-Request-Id: {unrelated_id}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len(),
        );
        client.write_all(request.as_bytes()).await.unwrap();
        let mut response = Vec::new();
        client.read_to_end(&mut response).await.unwrap();
        assert!(String::from_utf8_lossy(&response).contains("200 OK"));
    }
    server.await.unwrap();
    log.flush().unwrap();
    let page = log.list(&CallFilter::default()).unwrap();
    assert_eq!(page.total, 3);
    assert_eq!(page.window_success, 3);
    for (_, protocol, _) in endpoints {
        let row = page
            .items
            .iter()
            .find(|row| row.protocol == protocol)
            .unwrap();
        assert_eq!(row.source.as_deref(), Some("external_proxy"));
        assert_eq!(row.model.as_deref(), Some("model-a"));
        assert_ne!(row.id, unrelated_id);
        assert!(row.proxy_seen);
        assert_eq!(row.status, "success");
        assert_eq!(row.input_tokens, Some(2));
        assert_eq!(row.output_tokens, Some(3));
    }
    proxy.stop().await;
}

#[tokio::test]
async fn proxy_stream_observation_persists_timings_and_computes_estimated_rate() {
    verify_proxy_stream_rate("chat_completions", false).await;
}

#[tokio::test]
async fn proxy_preserves_usage_and_reports_tool_output_without_counting_speed() {
    verify_proxy_stream_rate("chat_completions", true).await;
}

#[tokio::test]
async fn responses_usage_evidence_counts_without_assuming_model_identity() {
    verify_proxy_stream_rate("responses", false).await;
}

#[tokio::test]
async fn messages_usage_without_visibility_breakdown_is_reported_unknown() {
    verify_proxy_stream_rate("messages", false).await;
}

async fn verify_proxy_stream_rate(protocol: &str, include_tool: bool) {
    let path = std::env::temp_dir().join(format!(
        "tngui-proxy-performance-{}-{}.sqlite",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let log = CallLog::open(&path).unwrap();
    let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_port = upstream.local_addr().unwrap().port();
    let head =
        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n".to_vec();
    let (endpoint, first, last) = match protocol {
        "chat_completions" => {
            let tool = if include_tool { "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0}]}}]}\n\n" } else { "" };
            ("chat/completions", "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"a\"}}]}\n\n".to_owned(), format!("{tool}data: {{\"choices\":[{{\"index\":0,\"delta\":{{\"content\":\"b\"}}}}]}}\n\ndata: {{\"choices\":[],\"usage\":{{\"completion_tokens\":101,\"completion_tokens_details\":{{\"reasoning_tokens\":0}}}}}}\n\ndata: [DONE]\n\n"))
        }
        "responses" => ("responses", "data: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"delta\":\"a\"}\n\n".to_owned(), "data: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"delta\":\"b\"}\n\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"output_tokens\":101,\"output_tokens_details\":{\"reasoning_tokens\":0}}}}\n\n".to_owned()),
        "messages" => ("messages", "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"a\"}}\n\n".to_owned(), "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"b\"}}\n\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":101}}\n\ndata: {\"type\":\"message_stop\"}\n\n".to_owned()),
        _ => unreachable!(),
    };
    let first = first.into_bytes();
    let last = last.into_bytes();
    let first_response_len = head.len() + first.len();
    let expected = [head.as_slice(), first.as_slice(), last.as_slice()].concat();
    let (delivered, first_delivered) = tokio::sync::oneshot::channel();
    let upstream_task = tokio::spawn(async move {
        let (mut socket, _) = upstream.accept().await.unwrap();
        socket.set_nodelay(true).unwrap();
        let mut buf = [0; 8192];
        let _ = socket.read(&mut buf).await.unwrap();
        socket.write_all(&head).await.unwrap();
        socket.write_all(&first).await.unwrap();
        first_delivered.await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        socket.write_all(&last).await.unwrap();
    });
    let reserve = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = reserve.local_addr().unwrap().port();
    drop(reserve);
    let handle = start_proxy_with_log(
        vec![ProxyRoute {
            out_host: "127.0.0.1".into(),
            out_port: port,
            internal_port: upstream_port,
            remote_host: "example.invalid".into(),
            models_origin: None,
            models_ca_files: Vec::new(),
        }],
        Arc::new(CacheSaltHandle::new(CacheSaltPolicy::ignore())),
        Some(log.clone()),
    )
    .await
    .unwrap();
    let body = r#"{"model":"model-a","stream":true}"#;
    let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    client.write_all(format!("POST /v1/{endpoint} HTTP/1.1\r\nHost: localhost\r\nX-Tngui-Log-Source: {}\r\nContent-Length: {}\r\n\r\n{}", log.source_marker(),body.len(),body).as_bytes()).await.unwrap();
    let mut actual = vec![0; first_response_len];
    client.read_exact(&mut actual).await.unwrap();
    delivered.send(()).unwrap();
    client.read_to_end(&mut actual).await.unwrap();
    assert_eq!(actual, expected);
    upstream_task.await.unwrap();
    handle.stop().await;
    log.flush().unwrap();
    let perf = log.performance(&CallFilter::default(), 60_000).unwrap();
    assert_eq!(perf.success, 1);
    assert_eq!(perf.ttft.samples, 1);
    let item = log.list(&CallFilter::default()).unwrap().items.remove(0);
    let details = log.get(&item.id).unwrap().unwrap();
    assert_eq!(details.output_tokens, Some(101));
    if protocol == "messages" {
        assert_eq!(perf.proxy_tps.samples, 0);
        assert_eq!(
            details.rate.reason.as_deref(),
            Some("reasoning_breakdown_missing")
        );
        assert_eq!(
            perf.rate_excluded.get("reasoning_breakdown_missing"),
            Some(&1)
        );
    } else if include_tool {
        assert_eq!(perf.proxy_tps.samples, 0);
        assert_eq!(details.rate.reason.as_deref(), Some("tool_output"));
        assert_eq!(perf.rate_excluded.get("tool_output"), Some(&1));
    } else {
        assert_eq!(perf.proxy_tps.samples, 1, "{:?}", details.rate.reason);
        assert!(perf.proxy_tps.p50.unwrap() > 0.0);
        assert_eq!(details.rate.reason, None);
        assert_eq!(perf.proxy_tps.p50, details.rate.tps);
    }
}
