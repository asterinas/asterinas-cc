//! `cinfer-proxy` 集成测试。
//!
//! 两类用例：
//! - 进程内：直接调用 `cinfer_proxy::start`，覆盖参数 → 路由装配 → 转发行为。
//! - 进程级：spawn 真实二进制，覆盖退出码、信号与落盘行为。

use std::path::Path;
use std::time::Duration;

use cinfer_proxy::{Action, Config, parse_args, start};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::{Child, Command};
use tokio::sync::oneshot;

/// 上游收到的一次请求。
#[derive(Debug)]
struct Captured {
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_cinfer-proxy")
}

/// 起一个只接受一次连接的 mock 上游，返回端口与请求捕获通道。
async fn start_mock_upstream() -> (u16, oneshot::Receiver<Captured>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = oneshot::channel();
    tokio::spawn(async move {
        let Ok((mut stream, _)) = listener.accept().await else {
            return;
        };
        let (head, mut body) = read_head(&mut stream).await;
        let declared = content_length(&head);
        if body.len() < declared {
            let mut rest = vec![0u8; declared - body.len()];
            stream.read_exact(&mut rest).await.unwrap();
            body.extend_from_slice(&rest);
        }
        body.truncate(declared);
        let path = head
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .unwrap_or_default()
            .to_string();
        let _ = tx.send(Captured {
            path,
            headers: parse_headers(&head),
            body,
        });
        let response = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.flush().await;
    });
    (port, rx)
}

async fn read_head(stream: &mut TcpStream) -> (String, Vec<u8>) {
    let mut buf = Vec::new();
    loop {
        let mut chunk = [0u8; 1024];
        let n = stream.read(&mut chunk).await.unwrap();
        assert!(n > 0, "upstream closed before the request head arrived");
        buf.extend_from_slice(&chunk[..n]);
        if let Some(index) = buf.windows(4).position(|window| window == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..index + 4]).to_string();
            return (head, buf[index + 4..].to_vec());
        }
    }
}

fn content_length(head: &str) -> usize {
    parse_headers(head)
        .into_iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse().ok())
        .unwrap_or(0)
}

fn parse_headers(head: &str) -> Vec<(String, String)> {
    head.lines()
        .skip(1)
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            Some((name.trim().to_string(), value.trim().to_string()))
        })
        .collect()
}

/// 把 `--upstream` 指向给定端口，其余参数固定，解析出运行配置。
fn config_for(upstream_port: u16, extra: &[&str]) -> Config {
    let mut args = vec![
        "--listen".to_string(),
        "127.0.0.1:0".to_string(),
        "--upstream".to_string(),
        format!("127.0.0.1:{upstream_port}"),
        "--remote-host".to_string(),
        "10.0.0.1:30090".to_string(),
    ];
    args.extend(extra.iter().map(|item| (*item).to_string()));
    match parse_args(args).unwrap() {
        Action::Serve(config) => config,
        Action::Help => panic!("expected serve"),
    }
}

/// 发一次原始 HTTP 请求并读回完整响应。
async fn send(port: u16, request: &[u8]) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream.write_all(request).await.unwrap();
    stream.flush().await.unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).await.unwrap();
    String::from_utf8_lossy(&response).to_string()
}

fn chat_request(body: &str) -> Vec<u8> {
    format!(
        "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nAuthorization: Bearer k\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    )
    .into_bytes()
}

// ---------------------------------------------------------------- 进程内用例

#[tokio::test]
async fn injects_model_path_and_forwards_body_untouched_without_salt() {
    let (upstream_port, captured) = start_mock_upstream().await;
    let handle = start(config_for(upstream_port, &[])).await.unwrap();
    let port = handle.endpoints()[0].1;

    let body = r#"{"model":"provider/model","messages":[]}"#;
    let response = send(port, &chat_request(body)).await;
    assert!(response.starts_with("HTTP/1.1 200"), "resp={response}");

    let got = captured.await.unwrap();
    assert_eq!(got.path, "/models/provider%2Fmodel/v1/chat/completions");
    assert_eq!(got.body, body.as_bytes(), "未给盐参数时 body 必须原样转发");
    assert!(
        got.headers
            .iter()
            .any(|(name, value)| name.eq_ignore_ascii_case("authorization") && value == "Bearer k")
    );
    assert!(
        !got.headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("cache_salt")),
        "盐不得进入请求头"
    );

    handle.stop().await;
}

#[tokio::test]
async fn fixed_salt_is_injected_into_the_body() {
    let (upstream_port, captured) = start_mock_upstream().await;
    let handle = start(config_for(upstream_port, &["--cache-salt", "s1"]))
        .await
        .unwrap();
    let port = handle.endpoints()[0].1;

    let body = r#"{"model":"m","messages":[]}"#;
    let response = send(port, &chat_request(body)).await;
    assert!(response.starts_with("HTTP/1.1 200"), "resp={response}");

    let got = captured.await.unwrap();
    assert_eq!(got.path, "/models/m/v1/chat/completions");
    let value: serde_json::Value = serde_json::from_slice(&got.body).unwrap();
    assert_eq!(value["cache_salt"], "s1");
    assert_eq!(value["model"], "m");
    assert!(
        !got.headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("cache_salt")),
        "盐不得进入请求头"
    );

    handle.stop().await;
}

#[tokio::test]
async fn model_discovery_fails_closed_without_reaching_upstream() {
    let (upstream_port, captured) = start_mock_upstream().await;
    let handle = start(config_for(upstream_port, &[])).await.unwrap();
    let port = handle.endpoints()[0].1;

    let response = send(
        port,
        b"GET /v1/models HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(response.starts_with("HTTP/1.1 502"), "resp={response}");
    assert!(
        !response.contains(r#"{"data":[]}"#),
        "不得伪装成空模型清单: {response}"
    );

    let upstream_hit = tokio::time::timeout(Duration::from_millis(300), captured).await;
    assert!(upstream_hit.is_err(), "模型发现不得转发到上游");

    handle.stop().await;
}

#[tokio::test]
async fn listen_port_zero_reports_the_effective_endpoint() {
    let (upstream_port, _captured) = start_mock_upstream().await;
    let handle = start(config_for(upstream_port, &[])).await.unwrap();
    let (host, port) = handle.endpoints()[0].clone();
    assert_eq!(host, "127.0.0.1");
    assert_ne!(port, 0, "端口 0 应被替换为实际分配端口");
    handle.stop().await;
}

// ---------------------------------------------------------------- 进程级用例（CI 执行）

/// 启动子进程并读回实际监听端口（`--listen` 给 0 时由系统分配）。
async fn spawn_proxy(upstream_port: u16, extra: &[&str], cwd: Option<&Path>) -> (Child, u16) {
    let mut command = Command::new(bin());
    command
        .arg("--listen")
        .arg("127.0.0.1:0")
        .arg("--upstream")
        .arg(format!("127.0.0.1:{upstream_port}"))
        .arg("--remote-host")
        .arg("10.0.0.1:30090")
        .args(extra)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    let mut child = command.spawn().unwrap();
    let stderr = child.stderr.take().unwrap();
    let mut lines = tokio::io::BufReader::new(stderr).lines();
    let port = loop {
        let line = lines
            .next_line()
            .await
            .unwrap()
            .expect("cinfer-proxy exited before reporting its listen port");
        if let Some(rest) = line.split("listening on ").nth(1) {
            break rest.rsplit(':').next().unwrap().parse::<u16>().unwrap();
        }
    };
    // 继续排空 stderr，避免子进程写日志时被管道阻塞。
    tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
    (child, port)
}

#[tokio::test]
async fn missing_remote_host_exits_nonzero_without_listening() {
    let mut child = Command::new(bin())
        .arg("--listen")
        .arg("127.0.0.1:0")
        .arg("--upstream")
        .arg("127.0.0.1:1")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .await
        .unwrap();
    let status = child.wait().await.unwrap();
    assert_eq!(status.code(), Some(1), "stderr={stderr}");
    assert!(stderr.contains("--remote-host"), "stderr={stderr}");
}

#[tokio::test]
async fn non_loopback_listen_host_is_rejected() {
    let output = Command::new(bin())
        .arg("--listen")
        .arg("192.168.1.5:8080")
        .arg("--upstream")
        .arg("127.0.0.1:1")
        .arg("--remote-host")
        .arg("10.0.0.1")
        .output()
        .await
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("127.0.0.1"), "stderr={stderr}");
}

#[cfg(unix)]
#[tokio::test]
async fn sigterm_stops_cleanly_and_releases_the_port() {
    let (upstream_port, _captured) = start_mock_upstream().await;
    let (mut child, port) = spawn_proxy(upstream_port, &[], None).await;

    let pid = child.id().unwrap() as i32;
    // SAFETY: sending SIGTERM to a child we just spawned.
    let sent = unsafe { libc::kill(pid, libc::SIGTERM) };
    assert_eq!(sent, 0, "kill(SIGTERM) failed");

    let status = tokio::time::timeout(Duration::from_secs(10), child.wait())
        .await
        .expect("cinfer-proxy did not exit after SIGTERM")
        .unwrap();
    assert_eq!(status.code(), Some(0), "SIGTERM 后应以 0 退出");

    TcpListener::bind(("127.0.0.1", port))
        .await
        .expect("退出后端口应可重新绑定");
}

#[tokio::test]
async fn no_call_log_file_is_created() {
    let dir = tempfile::tempdir().unwrap();
    let (upstream_port, captured) = start_mock_upstream().await;
    let (mut child, port) = spawn_proxy(upstream_port, &[], Some(dir.path())).await;

    let response = send(port, &chat_request(r#"{"model":"m","messages":[]}"#)).await;
    assert!(response.starts_with("HTTP/1.1 200"), "resp={response}");
    let _ = captured.await;

    child.kill().await.unwrap();
    let _ = child.wait().await;

    let entries: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
    assert!(
        entries.is_empty(),
        "不应创建任何文件（含调用日志数据库），实际: {entries:?}"
    );
}
