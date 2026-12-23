//! 契约一致性：同一 origin 配置与同一份 `/v1/models` 响应，反代直连分支与核心层发现
//! 必须产出相同的模型集合。

use std::sync::Arc;

use confidential_inference_core::{
    CacheSaltHandle, CacheSaltPolicy, ProxyRoute, discover_models, parse_model_list, start_proxy,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const BODY: &str =
    r#"{"object":"list","data":[{"id":"model-b"},{"id":"model-a"},{"id":"model-a"}]}"#;

/// 起一个只回固定清单的 capi 桩，服务 `requests` 次连接。
async fn start_capi(requests: usize) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("addr").port();
    tokio::spawn(async move {
        for _ in 0..requests {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let mut buffer = vec![0_u8; 4096];
            let _ = stream.read(&mut buffer).await;
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{BODY}",
                BODY.len()
            );
            let _ = stream.write_all(response.as_bytes()).await;
            let _ = stream.flush().await;
        }
    });
    port
}

fn config_for(port: u16) -> String {
    format!(
        r#"{{"add_ingress":[{{"http_proxy":{{"dst_filters":[{{"domain":"127.0.0.1","port":{port}}}]}}}}]}}"#
    )
}

/// 经反代直连分支取清单。
async fn models_via_proxy(capi_port: u16) -> Vec<String> {
    let handle = start_proxy(
        vec![ProxyRoute {
            out_host: "127.0.0.1".to_string(),
            out_port: 0,
            internal_port: 1,
            remote_host: "10.0.0.1".to_string(),
            models_origin: Some(format!("http://127.0.0.1:{capi_port}")),
            models_ca_files: Vec::new(),
        }],
        Arc::new(CacheSaltHandle::new(CacheSaltPolicy::ignore())),
    )
    .await
    .expect("start proxy");

    let out_port = handle.endpoints()[0].1;
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", out_port))
        .await
        .expect("connect");
    stream
        .write_all(b"GET /v1/models HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .await
        .expect("write");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("read");
    handle.stop().await;

    let text = String::from_utf8_lossy(&raw);
    let (head, body) = text.split_once("\r\n\r\n").expect("response has body");
    assert!(head.starts_with("HTTP/1.1 200"), "head={head}");
    parse_model_list(200, body.as_bytes()).expect("parse proxy body")
}

#[tokio::test]
async fn proxy_and_core_discovery_agree() {
    let capi_port = start_capi(2).await;
    let app_data = std::env::temp_dir();

    let via_proxy = models_via_proxy(capi_port).await;
    let via_core: Vec<String> = discover_models(&config_for(capi_port), &app_data)
        .await
        .expect("discover")
        .expect("origin available")
        .into_iter()
        .map(|model| model.id)
        .collect();

    let mut from_proxy = via_proxy;
    let mut from_core = via_core;
    from_proxy.sort();
    from_core.sort();

    assert_eq!(from_proxy, from_core);
    assert_eq!(
        from_proxy,
        vec!["model-a".to_string(), "model-b".to_string()]
    );
}
