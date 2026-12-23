use confidential_inference_agent::{
    AgentEffort, AgentMessage, AgentRole, InferenceEvent,
    runner::{AgentRunConfig, AgentRunRequest, EventSink},
};
use confidential_inference_core::{
    cache_salt::{CacheSaltHandle, CacheSaltPolicy},
    call_log::{CallFilter, CallLog},
    proxy::{ProxyHandle, ProxyRoute, start_proxy_with_log},
};
use serde_json::json;
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{Notify, oneshot},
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
async fn agent_retries_are_counted_as_one_logical_call() {
    verify_agent_retry_metrics(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn agent_retry_preserves_first_content_but_excludes_rate() {
    verify_agent_retry_metrics(true).await;
}

fn test_dir() -> std::path::PathBuf {
    static NEXT_TEST_DIR: AtomicU64 = AtomicU64::new(0);
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let sequence = NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "confidential-inference-agent-log-{}-{nonce}-{sequence}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

async fn logged_proxy(upstream_port: u16, log: &CallLog) -> (u16, ProxyHandle) {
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
    (port, proxy)
}

async fn verify_agent_retry_metrics(prior_output: bool) {
    let dir = test_dir();
    let file = dir.join("note.txt");
    std::fs::write(&file, "hello").unwrap();
    let log = CallLog::open(dir.join("calls.sqlite")).unwrap();
    let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_port = upstream.local_addr().unwrap().port();
    let arguments = json!({"path":file.to_string_lossy()}).to_string();
    let upstream_task = tokio::spawn(async move {
        let rounds = [
            vec![
                json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"read","arguments":arguments}}]},"finish_reason":null}]}),
                json!({"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]}),
                json!({"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":7}}),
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
            assert!(!headers.contains("x-confidential-inference-log-source"));
            assert!(!headers.contains("x-confidential-inference-request-id"));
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
    let (port, proxy) = logged_proxy(upstream_port, &log).await;
    let (_cancel, rx) = oneshot::channel();
    let sink: EventSink = Arc::new(|_| {});
    let result = confidential_inference_client_lib::run_logged_agent_turn(
        AgentRunConfig {
            port,
            model_id: "model-a".into(),
            api_key: "secret".into(),
            system_prompt: None,
            effort: Some(AgentEffort::Medium),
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
            if page.items.iter().all(|call| call.status != "running") {
                break page;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("Agent calls should be collected and finalized");
    assert_eq!(page.total, 2);
    let mut ids = page
        .items
        .iter()
        .map(|call| call.id.as_str())
        .collect::<Vec<_>>();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 2);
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
    assert_eq!(stats.success_rate, Some(100.0));
    let summary = page
        .items
        .iter()
        .find(|row| row.output_tokens == Some(101))
        .unwrap();
    assert_eq!(summary.input_tokens, Some(12));
    assert_eq!(summary.http_status, Some(200));
    assert_eq!(
        summary.duration_ms,
        summary
            .finished_at_ms
            .map(|finished| finished - summary.started_at_ms)
    );
    let tool_only = page.items.iter().find(|row| row.id != summary.id).unwrap();
    assert_eq!(tool_only.status, "success");
    assert_eq!(tool_only.ttft_ms, None);
    assert_eq!(tool_only.output_tokens, Some(7));
    assert_eq!(
        tool_only.rate.reason.as_deref(),
        Some("output_interval_unavailable"),
    );
    assert_eq!(summary.status, "success");
    assert_eq!(summary.error_code, None);
    let duration = summary.duration_ms.unwrap();
    assert!(duration >= 5_900);
    let ttft = summary.ttft_ms.unwrap();
    if prior_output {
        assert!(
            duration - ttft >= 5_900,
            "TTFT should retain the first attempt's content"
        );
        assert_eq!(summary.rate.reason.as_deref(), Some("output_before_retry"));
    } else {
        assert!(ttft >= 5_900, "TTFT should include both retry waits");
        assert_eq!(summary.rate.reason, None);
    }
    let rate_samples = u64::from(!prior_output);
    assert_eq!(stats.proxy_tps.samples, rate_samples);
    assert_eq!(stats.proxy_itl.samples, rate_samples);
    assert_eq!(stats.proxy_tps.p50, summary.rate.tps);
    assert_eq!(stats.proxy_itl.p50, summary.rate.itl_ms_per_token);
    proxy.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stopping_agent_in_backoff_cancels_the_logical_call() {
    verify_agent_cancellation(true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stopping_agent_cancels_the_active_logical_call() {
    verify_agent_cancellation(false).await;
}

async fn verify_agent_cancellation(during_backoff: bool) {
    let log = CallLog::open(test_dir().join("calls.sqlite")).unwrap();
    let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (port, proxy) = logged_proxy(upstream.local_addr().unwrap().port(), &log).await;
    let (close, wait_to_close) = oneshot::channel();
    let ready = Arc::new(Notify::new());
    let upstream_ready = ready.clone();
    let upstream_task = tokio::spawn(async move {
        let (mut stream, _) = upstream.accept().await.unwrap();
        read_request(&mut stream).await;
        if during_backoff {
            stream.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
        } else {
            upstream_ready.notify_one();
            let _ = wait_to_close.await;
        }
    });
    let (cancel, cancellation) = oneshot::channel();
    let retry_ready = ready.clone();
    let sink: EventSink = Arc::new(move |event| {
        if during_backoff && matches!(event, InferenceEvent::Notice { .. }) {
            retry_ready.notify_one();
        }
    });
    let cancel_task = tokio::spawn(async move {
        ready.notified().await;
        let _ = cancel.send(());
    });
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        confidential_inference_client_lib::run_logged_agent_turn(
            AgentRunConfig {
                port,
                model_id: "model-a".into(),
                api_key: "secret".into(),
                system_prompt: None,
                effort: Some(AgentEffort::Medium),
            },
            AgentRunRequest {
                context: vec![],
                prompt: AgentMessage::new(AgentRole::User, "hello"),
            },
            cancellation,
            sink,
            Some(log.clone()),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    cancel_task.await.unwrap();
    assert!(result.stopped);
    let _ = close.send(());
    upstream_task.await.unwrap();
    log.flush().unwrap();
    let page = log.list(&CallFilter::default()).unwrap();
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].status, "cancelled");
    assert_eq!(page.items[0].error_code, None);
    assert_eq!(page.items[0].error_message, None);
    proxy.stop().await;
}
