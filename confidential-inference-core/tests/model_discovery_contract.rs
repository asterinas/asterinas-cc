//! 契约一致性：同一 origin 配置与同一份 `/v1/models` 响应，反代直连分支与核心层发现
//! 必须产出相同的模型集合。

use std::sync::Arc;

use confidential_inference_core::{
    CacheSaltHandle, CacheSaltPolicy, ProxyRoute, ReasoningCapability, discover_models,
    parse_model_list, start_proxy,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const BODY: &str =
    r#"{"object":"list","data":[{"id":"model-b"},{"id":"model-a"},{"id":"model-a"}]}"#;

const CAPABILITY_BODY: &str = r#"{"object":"list","data":[
    {"id":"discrete-model","capabilities":{"reasoning":{
        "protocols":{"openai_chat":{
            "values":["low","high"],"default":"low",
            "toggle":{"supported":false,"via":null},
            "float":{"supported":false,"via":null,"probed_values":[0.0,0.5,0.9]}
        }},
        "disable":{"supported":true,"via":"reasoning_effort=none"},"token_budget":null
    }}},
    {"id":"float-model","capabilities":{"reasoning":{
        "protocols":{"openai_chat":{
            "values":[],"toggle":{"supported":false,"via":null},
            "float":{"supported":true,"via":"chat_template_kwargs.reasoning_effort","probed_values":[0.5]}
        }},
        "disable":{"supported":false,"via":null},"token_budget":null
    }}},
    {"id":"toggle-model","capabilities":{"reasoning":{
        "protocols":{"openai_chat":{
            "values":[],"toggle":{"supported":true,"via":"chat_template_kwargs.enable_thinking"},
            "float":{"supported":false,"via":null,"probed_values":[]}
        }},
        "disable":{"supported":false,"via":null},"token_budget":null
    }}},
    {"id":"unsupported-model","capabilities":{"reasoning":{
        "protocols":{"openai_chat":{
            "values":[],"toggle":{"supported":false,"via":null},
            "float":{"supported":false,"via":null,"probed_values":[]}
        }},
        "disable":{"supported":false,"via":null},"token_budget":null
    }}},
    {"id":"unknown-model"}
]}"#;

/// 起一个只回固定清单的 capi 桩，服务 `requests` 次连接。
async fn start_capi(requests: usize) -> u16 {
    start_capi_with(requests, BODY).await
}

/// 起一个只回指定清单的 capi 桩，服务 `requests` 次连接。
async fn start_capi_with(requests: usize, body: &'static str) -> u16 {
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
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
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

#[tokio::test]
async fn discovers_models_with_new_capability_payload() {
    let capi_port = start_capi_with(1, CAPABILITY_BODY).await;
    let models = discover_models(&config_for(capi_port), &std::env::temp_dir())
        .await
        .expect("discover")
        .expect("origin available");
    let reasoning: Vec<(&str, ReasoningCapability)> = models
        .iter()
        .map(|model| (model.id.as_str(), model.reasoning.clone()))
        .collect();
    assert_eq!(
        reasoning,
        vec![
            (
                "discrete-model",
                ReasoningCapability::Known {
                    values: vec!["low".to_string(), "high".to_string()],
                    default: Some("low".to_string()),
                    disable_supported: true,
                    toggle_via: None,
                    float_via: None,
                },
            ),
            (
                "float-model",
                ReasoningCapability::Known {
                    values: Vec::new(),
                    default: None,
                    disable_supported: false,
                    toggle_via: None,
                    float_via: Some("chat_template_kwargs.reasoning_effort".to_string()),
                },
            ),
            (
                "toggle-model",
                ReasoningCapability::Known {
                    values: Vec::new(),
                    default: None,
                    disable_supported: false,
                    toggle_via: Some("chat_template_kwargs.enable_thinking".to_string()),
                    float_via: None,
                },
            ),
            ("unsupported-model", ReasoningCapability::None),
            ("unknown-model", ReasoningCapability::Unknown),
        ]
    );
}
