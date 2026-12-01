use serde_json::json;
use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tngui_agent::{
    AgentEffort, AgentMessage, AgentRole,
    runner::{AgentRunConfig, AgentRunRequest, EventSink},
};
use tngui_core::{
    cache_salt::{CacheSaltHandle, CacheSaltPolicy},
    call_log::{CallFilter, CallLog},
    proxy::{ProxyRoute, start_proxy_with_log},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::oneshot,
};

async fn read_request(stream: &mut TcpStream) -> Vec<u8> {
    let mut req = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = stream.read(&mut buf).await.unwrap();
        assert!(n > 0);
        req.extend_from_slice(&buf[..n]);
        if let Some(end) = req.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&req[..end]);
            let size: usize = head
                .lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(key, _)| key.eq_ignore_ascii_case("content-length"))
                .map(|(_, v)| v.trim().parse().unwrap())
                .unwrap();
            if req.len() >= end + 4 + size {
                return req;
            }
        }
    }
}
async fn send_chunk(stream: &mut TcpStream, text: &str) {
    stream
        .write_all(format!("{:x}\r\n{text}\r\n", text.len()).as_bytes())
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn agent_retries_do_not_increase_model_request_count() {
    verify_agent_retry_metrics(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn agent_prior_output_keeps_ttft_but_excludes_generation_rate() {
    verify_agent_retry_metrics(true).await;
}

async fn verify_agent_retry_metrics(prior_output: bool) {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("tngui-agent-group-{}-{nonce}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("note.txt");
    std::fs::write(&file, "hello").unwrap();
    let log = CallLog::open(dir.join("calls.sqlite")).unwrap();
    let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_port = upstream.local_addr().unwrap().port();
    let arguments = json!({"path":file.to_string_lossy()}).to_string();
    let upstream_task = tokio::spawn(async move {
        let rounds = vec![
            vec![
                json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"read","arguments":arguments}}]},"finish_reason":null}]}),
                json!({"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]}),
            ],
            vec![
                json!({"choices":[{"index":0,"delta":{"content":"done"},"finish_reason":null}]}),
                json!({"choices":[{"index":0,"delta":{"content":" now"},"finish_reason":null}]}),
                json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}),
                json!({"choices":[],"usage":{"prompt_tokens":12,"completion_tokens":101,"completion_tokens_details":{"reasoning_tokens":0}}}),
            ],
        ];
        for send in 0..4 {
            let (mut stream, _) = upstream.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let request = read_request(&mut stream).await;
            let headers = String::from_utf8_lossy(&request).to_ascii_lowercase();
            assert!(!headers.contains("x-tngui-log-source"));
            assert!(!headers.contains("x-tngui-request-id"));
            if send == 2 || (send == 1 && !prior_output) {
                stream.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
                continue;
            }

            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n").await.unwrap();
            if send == 1 {
                for event in [
                    json!({"choices":[{"index":0,"delta":{"content":"partial"},"finish_reason":null}]}),
                    json!({"error":{"message":"service unavailable"}}),
                ] {
                    send_chunk(&mut stream, &format!("data: {event}\n\n")).await;
                }
            } else {
                let chunks = if send == 0 { &rounds[0] } else { &rounds[1] };
                for chunk in chunks {
                    send_chunk(&mut stream, &format!("data: {chunk}\n\n")).await;
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                send_chunk(&mut stream, "data: [DONE]\n\n").await;
            }
            stream.write_all(b"0\r\n\r\n").await.unwrap_or_default();
            if send == 3 {
                tokio::time::sleep(Duration::from_millis(1_200)).await;
            }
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
    let (_cancel, rx) = oneshot::channel();
    let sink: EventSink = Arc::new(|_| {});
    let result = tngui_app_lib::run_logged_agent_turn(
        AgentRunConfig {
            port,
            model_id: "model-a".into(),
            api_key: "secret".into(),
            system_prompt: None,
            effort: AgentEffort::Medium,
        },
        AgentRunRequest {
            context: vec![],
            prompt: AgentMessage::new(AgentRole::User, "read file"),
        },
        rx,
        sink,
        Some(log.clone()),
    )
    .await
    .unwrap();
    assert!(!result.stopped);
    upstream_task.await.unwrap();
    let page = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            log.flush().unwrap();
            let page = log.list(&CallFilter::default()).unwrap();
            if page.total == 2 && page.items.iter().all(|call| call.status != "running") {
                break page;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("Agent calls should be collected and finalized");
    assert_ne!(page.items[0].id, page.items[1].id);
    assert!(
        page.items
            .iter()
            .all(|call| call.source.as_deref() == Some("client_ui"))
    );

    let stats = log.performance(&CallFilter::default(), 60_000).unwrap();
    assert_eq!(
        (stats.success, stats.failure, stats.ttft.samples),
        (2, 0, 1)
    );
    let summary = page
        .items
        .iter()
        .find(|row| row.output_tokens == Some(101))
        .unwrap();
    assert_eq!(summary.input_tokens, Some(12));
    assert_eq!(summary.http_status, Some(200));
    assert!(summary.duration_ms.is_some_and(|value| value >= 5_900));
    if prior_output {
        assert!(summary.ttft_ms.is_some_and(|value| value < 2_000));
        assert_eq!(
            summary.rate.reason.as_deref(),
            Some("prior_output_unverified")
        );
        assert_eq!(stats.proxy_tps.samples, 0);
        assert_eq!(stats.proxy_itl.samples, 0);
    } else {
        assert!(summary.ttft_ms.is_some_and(|value| value >= 5_900));
        assert_eq!(summary.rate.reason, None);
        assert_eq!(stats.proxy_tps.samples, 1);
        assert_eq!(stats.proxy_itl.samples, 1);
        assert_eq!(stats.proxy_tps.p50, summary.rate.tps);
        assert_eq!(stats.proxy_itl.p50, summary.rate.itl_ms_per_token);
    }
    proxy.stop().await;
}
