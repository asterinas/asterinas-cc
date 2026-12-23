use confidential_inference_chat::{
    InferenceMessage, InferenceRole, InferenceStreamOutcome, ReasoningSelection,
    send_inference_stream_tracked,
};
use confidential_inference_core::{
    cache_salt::{CacheSaltHandle, CacheSaltPolicy},
    call_log::{CallFilter, CallLog},
    proxy::{ProxyRoute, start_proxy_with_log},
};
use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

#[tokio::test]
async fn ui_chat_usage_is_recorded_from_the_stream_by_the_proxy() {
    let db = std::env::temp_dir().join(format!(
        "confidential-inference-ui-usage-{}-{}.sqlite",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let log = CallLog::open(&db).unwrap();
    let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_port = upstream.local_addr().unwrap().port();
    let upstream_task = tokio::spawn(async move {
        let (mut stream, _) = upstream.accept().await.unwrap();
        let mut req = Vec::new();
        let mut buf = [0; 4096];
        loop {
            let n = stream.read(&mut buf).await.unwrap();
            assert!(n > 0, "request ended early");
            req.extend_from_slice(&buf[..n]);
            if let Some(end) = req.windows(4).position(|w| w == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&req[..end]);
                let length: usize = headers
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse().unwrap())
                    })
                    .unwrap();
                if req.len() >= end + 4 + length {
                    break;
                }
            }
        }
        let request = String::from_utf8_lossy(&req);
        assert!(request.contains("\"include_usage\":true"));
        let events = "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":5}}\n\ndata: [DONE]\n\n";
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
            events.len(),
            events
        );
        stream.write_all(response.as_bytes()).await.unwrap();
    });
    let reserve = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = reserve.local_addr().unwrap().port();
    drop(reserve);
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
    let outcome = send_inference_stream_tracked(
        port,
        "model-a",
        "secret",
        &[InferenceMessage::new(InferenceRole::User, "private prompt")],
        None,
        Some(ReasoningSelection::Discrete {
            value: "medium".to_string(),
        }),
        Some(log.source_marker()),
        None,
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(outcome, InferenceStreamOutcome::Completed);
    upstream_task.await.unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        log.flush().unwrap();
        let page = log.list(&CallFilter::default()).unwrap();
        if let Some(row) = page.items.first().filter(|row| row.status == "success") {
            assert_eq!(row.id, "1");
            assert_eq!(row.api_path, "/v1/chat/completions");
            assert_eq!((row.input_tokens, row.output_tokens), (Some(12), Some(5)));
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "usage was not saved"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    proxy.stop().await;
}
