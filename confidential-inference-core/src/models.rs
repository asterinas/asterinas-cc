//! `/v1/models` 模型发现与响应解析，统一定义模型下拉的数据来源。

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Normalized reasoning capability for the OpenAI chat protocol bucket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "lowercase")]
pub enum ReasoningCapability {
    Unknown,
    None,
    Known {
        values: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        default: Option<String>,
        disable_supported: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        toggle_via: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        float_via: Option<String>,
    },
}

/// One discovered model with its normalized reasoning capability.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelDescriptor {
    pub id: String,
    pub reasoning: ReasoningCapability,
}

/// 直接从 capi origin 拉取模型清单，不经过本地反代，也不依赖 TNG 是否运行。
///
/// 模型发现只读取入口地址与入口 CA，不参与加密链路；因此 GUI 在 TNG 未启动时
/// 也能拿到清单。凭据按调用方传入的 API Key 透传，本函数不校验其语义。
///
/// # Errors
///
/// 配置不是有效 JSON、CA 读取失败或服务端返回非 2xx 时返回可区分原因。
/// 配置里还没有可用入口时返回 `Ok(None)`：这是配置状态，不是请求失败。
pub async fn discover_models(
    config_json: &str,
    app_data: &Path,
) -> Result<Option<Vec<ModelDescriptor>>, String> {
    let config: Value =
        serde_json::from_str(config_json).map_err(|e| format!("TNG 配置不是有效 JSON: {e}"))?;
    let Some(entry) = config
        .get("add_ingress")
        .and_then(Value::as_array)
        .and_then(|entries| entries.first())
    else {
        return Ok(None);
    };
    let Some(origin) = crate::config::read_models_origin(entry) else {
        return Ok(None);
    };

    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none());
    let certificates = entry_ca_certificates(entry, app_data)?;
    // 绑定入口 CA 时只信任这些 CA；理由同反代直连分支：`tls_certs_merge` 在 macOS
    // 走 Apple 平台验证器，长有效期的自签入口证书会被判不合规而无法建链。
    if !certificates.is_empty() {
        builder = builder.tls_certs_only(certificates);
    }
    let client = builder
        .build()
        .map_err(|e| format!("构建模型发现客户端失败: {e}"))?;

    // 发现不携带业务凭证：推理 API Key 只用于推理请求，不进模型发现链路。
    let response = client
        .get(format!("{origin}/v1/models"))
        .send()
        .await
        .map_err(|e| format!("请求 capi 模型列表失败: {e}"))?;
    let status = response.status().as_u16();
    let body = response
        .bytes()
        .await
        .map_err(|e| format!("读取模型列表响应失败: {e}"))?;
    parse_model_catalog(status, &body).map(Some)
}

/// 解析入口绑定的 CA：优先用已展开的 `ohttp.tls_ca_certs`，否则按 `client_entry_ca.id` 解析。
fn entry_ca_certificates(
    entry: &Value,
    app_data: &Path,
) -> Result<Vec<reqwest::Certificate>, String> {
    let mut paths: Vec<PathBuf> = entry
        .get("ohttp")
        .and_then(|ohttp| ohttp.get("tls_ca_certs"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(PathBuf::from)
                .collect()
        })
        .unwrap_or_default();
    if paths.is_empty()
        && let Some(id) = entry
            .get("client_entry_ca")
            .and_then(|binding| binding.get("id"))
            .and_then(Value::as_str)
    {
        paths.push(crate::entry_ca::resolve_entry_ca(app_data, id)?);
    }

    let mut certificates = Vec::new();
    for path in paths {
        let pem = std::fs::read(&path)
            .map_err(|e| format!("读取入口 CA 失败 {}: {e}", path.display()))?;
        let mut bundle = reqwest::Certificate::from_pem_bundle(&pem)
            .map_err(|e| format!("解析入口 CA 失败 {}: {e}", path.display()))?;
        certificates.append(&mut bundle);
    }
    Ok(certificates)
}

/// 解析 OpenAI-compatible `/v1/models` 响应，返回不重复、非空白的模型及其归一化能力。
pub fn parse_model_catalog(status: u16, body: &[u8]) -> Result<Vec<ModelDescriptor>, String> {
    if !(200..300).contains(&status) {
        return Err(format!("GET /v1/models HTTP {status}"));
    }
    let body_text =
        std::str::from_utf8(body).map_err(|e| format!("模型列表响应不是有效 UTF-8: {e}"))?;
    let body_obj: Value =
        serde_json::from_str(body_text).map_err(|e| format!("模型列表响应 JSON 解析失败: {e}"))?;
    if !body_obj.is_object() {
        return Err("模型列表响应顶层必须是 JSON object".to_string());
    }
    let data = body_obj
        .get("data")
        .and_then(Value::as_array)
        .ok_or("模型列表响应缺少 data 数组")?;
    let mut models: Vec<ModelDescriptor> = Vec::new();
    for item in data {
        if !item.is_object() {
            return Err("模型列表响应 data 项必须是 JSON object".to_string());
        }
        let id_value = item
            .get("id")
            .and_then(Value::as_str)
            .ok_or("模型列表响应 data 项缺少字符串 id")?;
        if id_value.trim().is_empty() {
            continue;
        }
        if models.iter().any(|existing| existing.id == id_value) {
            continue;
        }
        models.push(ModelDescriptor {
            id: id_value.to_string(),
            reasoning: parse_reasoning_capability(item),
        });
    }
    Ok(models)
}

/// 解析 `/v1/models` 并仅返回模型 ID（保留既有调用方与契约）。
pub fn parse_model_list(status: u16, body: &[u8]) -> Result<Vec<String>, String> {
    Ok(parse_model_catalog(status, body)?
        .into_iter()
        .map(|model| model.id)
        .collect())
}

/// Parse `capabilities.reasoning` into the UI-facing normalized shape.
/// Missing or malformed values collapse to `Unknown`; a valid capability without
/// any thinking support collapses to `None`.
fn parse_reasoning_capability(item: &Value) -> ReasoningCapability {
    let Some(object) = item
        .get("capabilities")
        .and_then(|capabilities| capabilities.get("reasoning"))
        .and_then(Value::as_object)
    else {
        return ReasoningCapability::Unknown;
    };
    let Some(protocol) = object
        .get("protocols")
        .and_then(|protocols| protocols.get("openai_chat"))
        .and_then(Value::as_object)
    else {
        return ReasoningCapability::Unknown;
    };
    let Some(values) = protocol.get("values").and_then(Value::as_array) else {
        return ReasoningCapability::Unknown;
    };
    let mut parsed = Vec::with_capacity(values.len());
    for value in values {
        let Some(value) = value.as_str() else {
            return ReasoningCapability::Unknown;
        };
        if value.trim().is_empty() || parsed.iter().any(|existing| existing == value) {
            return ReasoningCapability::Unknown;
        }
        parsed.push(value.to_string());
    }
    let default = match protocol.get("default") {
        None | Some(Value::Null) => None,
        Some(Value::String(value)) if parsed.iter().any(|existing| existing == value) => {
            Some(value.clone())
        }
        _ => return ReasoningCapability::Unknown,
    };
    let disable_supported = match object.get("disable") {
        None | Some(Value::Null) => false,
        Some(disable) => match disable.get("supported").and_then(Value::as_bool) {
            Some(supported) => supported,
            None => return ReasoningCapability::Unknown,
        },
    };
    let toggle_via = parse_kwargs_via(protocol, "toggle");
    let float_via = parse_kwargs_via(protocol, "float");
    if parsed.is_empty() && toggle_via.is_none() && float_via.is_none() {
        return ReasoningCapability::None;
    }
    ReasoningCapability::Known {
        values: parsed,
        default,
        disable_supported,
        toggle_via,
        float_via,
    }
}

/// A protocol capability with `supported: true` is usable only when `via` is a
/// non-empty `chat_template_kwargs.<key>`; an invalid `via` degrades that form only.
fn parse_kwargs_via(protocol: &serde_json::Map<String, Value>, field: &str) -> Option<String> {
    let capability = protocol.get(field)?.as_object()?;
    if capability.get("supported").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let via = capability.get("via").and_then(Value::as_str)?;
    let key = via.strip_prefix("chat_template_kwargs.")?;
    if key.trim().is_empty() {
        return None;
    }
    Some(via.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(models: &[ModelDescriptor]) -> Vec<&str> {
        models.iter().map(|model| model.id.as_str()).collect()
    }

    #[test]
    fn parse_model_list_success_and_non_2xx() {
        let body = r#"{"object":"list","data":[{"id":"model-a"},{"id":" model-b "},{"id":"model-a"},{"id":""},{"id":"   "}]}"#;
        let models = parse_model_catalog(200, body.as_bytes()).unwrap();
        assert_eq!(ids(&models), vec!["model-a", " model-b "]);
        assert_eq!(models[0].reasoning, ReasoningCapability::Unknown);
        assert_eq!(
            parse_model_list(200, body.as_bytes()).unwrap(),
            vec!["model-a".to_string(), " model-b ".to_string()]
        );
        assert!(parse_model_catalog(200, br#"{"data":["model-a"]}"#).is_err());
        assert!(parse_model_catalog(200, br#"{"data":[{"foo":"model-a"}]}"#).is_err());
        assert!(
            parse_model_catalog(400, b"{}")
                .unwrap_err()
                .contains("HTTP 400")
        );
    }

    #[test]
    fn parse_model_list_rejects_invalid_shapings() {
        for body in [
            r#"{"data":"x"}"#,
            r#"{"data":{}}"#,
            r#"["m"]"#,
            r#"[]"#,
            "not-json",
        ] {
            assert!(parse_model_catalog(200, body.as_bytes()).is_err());
        }
    }

    #[test]
    fn parse_model_list_accepts_empty_data() {
        assert_eq!(
            parse_model_catalog(200, br#"{"data":[]}"#).unwrap(),
            Vec::<ModelDescriptor>::new()
        );
    }

    #[test]
    fn parses_deployed_1061_discrete_capability() {
        let body = r#"{
            "object": "list",
            "data": [{
                "id": "glm-5-3-flash",
                "object": "model",
                "owned_by": "175f86e8-2696-45fb-9636-42bc538254b0",
                "capabilities": {
                    "reasoning": {
                        "protocols": {
                            "openai_chat": {
                                "values": ["low", "high", "none"],
                                "default": "none",
                                "aliases": {},
                                "toggle": {"supported": false, "via": null},
                                "float": {"supported": false, "via": null, "probed_values": [0.0, 0.5, 0.9]}
                            }
                        },
                        "disable": {"supported": false, "via": null},
                        "token_budget": null
                    }
                }
            }]
        }"#;
        let models = parse_model_catalog(200, body.as_bytes()).unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "glm-5-3-flash");
        assert_eq!(
            models[0].reasoning,
            ReasoningCapability::Known {
                values: vec!["low".to_string(), "high".to_string(), "none".to_string()],
                default: Some("none".to_string()),
                disable_supported: false,
                toggle_via: None,
                float_via: None,
            }
        );
    }

    #[test]
    fn parses_legacy_payload_with_status_and_mode() {
        let body = r#"{"data":[{
            "id":"legacy-model",
            "capabilities":{"reasoning":{
                "status":"known",
                "mode":"discrete",
                "protocols":{"openai_chat":{"values":["low"],"default":"low","disable_supported":false}},
                "disable":{"supported":true,"via":"reasoning_effort=none"},
                "probe":{"version":1}
            }}
        }]}"#;
        let models = parse_model_catalog(200, body.as_bytes()).unwrap();
        assert_eq!(
            models[0].reasoning,
            ReasoningCapability::Known {
                values: vec!["low".to_string()],
                default: Some("low".to_string()),
                disable_supported: true,
                toggle_via: None,
                float_via: None,
            }
        );
    }

    #[test]
    fn normalizes_unknown_and_invalid_capabilities() {
        let body = r#"{"data":[
            {"id":"missing"},
            {"id":"unknown-status","capabilities":{"reasoning":{"status":"unknown","mode":"unknown"}}},
            {"id":"missing-protocol","capabilities":{"reasoning":{"values":["low"]}}},
            {"id":"bad-values","capabilities":{"reasoning":{"protocols":{"openai_chat":{"values":["low","low"]}}}}},
            {"id":"bad-default","capabilities":{"reasoning":{"protocols":{"openai_chat":{"values":["low"],"default":"high"}}}}},
            {"id":"bad-disable","capabilities":{"reasoning":{"protocols":{"openai_chat":{"values":["low"]}},"disable":{"supported":"yes"}}}}
        ]}"#;
        let models = parse_model_catalog(200, body.as_bytes()).unwrap();
        assert_eq!(models.len(), 6);
        for model in &models {
            assert_eq!(
                model.reasoning,
                ReasoningCapability::Unknown,
                "{}",
                model.id
            );
        }
    }

    #[test]
    fn parses_toggle_float_and_unsupported_capabilities() {
        let body = r#"{"data":[
            {"id":"toggle-model","capabilities":{"reasoning":{"protocols":{"openai_chat":{"values":[],"default":null,"toggle":{"supported":true,"via":"chat_template_kwargs.enable_thinking"},"float":{"supported":false,"via":null,"probed_values":[0.0]}}}}}},
            {"id":"float-model","capabilities":{"reasoning":{"protocols":{"openai_chat":{"values":[],"toggle":{"supported":false,"via":null},"float":{"supported":true,"via":"chat_template_kwargs.reasoning_effort","probed_values":[0.0,0.5,0.9]}}}}}},
            {"id":"both-model","capabilities":{"reasoning":{"protocols":{"openai_chat":{"values":["low","high"],"toggle":{"supported":true,"via":"chat_template_kwargs.enable_thinking"},"float":{"supported":true,"via":"chat_template_kwargs.reasoning_effort","probed_values":[0.5]}}}}}},
            {"id":"bad-float-via","capabilities":{"reasoning":{"protocols":{"openai_chat":{"values":["low"],"float":{"supported":true,"via":"not_kwargs.x"}}}}}},
            {"id":"none-model","capabilities":{"reasoning":{"protocols":{"openai_chat":{"values":[],"toggle":{"supported":false,"via":null},"float":{"supported":false,"via":null,"probed_values":[]}}},"disable":{"supported":false,"via":null},"token_budget":null}}}
        ]}"#;
        let models = parse_model_catalog(200, body.as_bytes()).unwrap();
        assert_eq!(
            models[0].reasoning,
            ReasoningCapability::Known {
                values: Vec::new(),
                default: None,
                disable_supported: false,
                toggle_via: Some("chat_template_kwargs.enable_thinking".to_string()),
                float_via: None,
            }
        );
        assert_eq!(
            models[1].reasoning,
            ReasoningCapability::Known {
                values: Vec::new(),
                default: None,
                disable_supported: false,
                toggle_via: None,
                float_via: Some("chat_template_kwargs.reasoning_effort".to_string()),
            }
        );
        assert_eq!(
            models[2].reasoning,
            ReasoningCapability::Known {
                values: vec!["low".to_string(), "high".to_string()],
                default: None,
                disable_supported: false,
                toggle_via: Some("chat_template_kwargs.enable_thinking".to_string()),
                float_via: Some("chat_template_kwargs.reasoning_effort".to_string()),
            }
        );
        assert_eq!(
            models[3].reasoning,
            ReasoningCapability::Known {
                values: vec!["low".to_string()],
                default: None,
                disable_supported: false,
                toggle_via: None,
                float_via: None,
            }
        );
        assert_eq!(models[4].reasoning, ReasoningCapability::None);
    }

    #[test]
    fn serializes_known_capability_with_optional_vias_omitted() {
        let value = serde_json::to_value(ReasoningCapability::Known {
            values: vec!["low".to_string()],
            default: Some("low".to_string()),
            disable_supported: true,
            toggle_via: None,
            float_via: Some("chat_template_kwargs.reasoning_effort".to_string()),
        })
        .unwrap();
        assert_eq!(value["mode"], "known");
        assert_eq!(value["values"], serde_json::json!(["low"]));
        assert_eq!(value["default"], "low");
        assert_eq!(value["disable_supported"], true);
        assert!(value.get("toggle_via").is_none());
        assert_eq!(value["float_via"], "chat_template_kwargs.reasoning_effort");
    }

    /// 起一个只应答一次的最小 HTTP 服务，返回端口与收到的请求行。
    async fn serve_once(status: u16, body: &'static str) -> (u16, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let handle = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept");
            let mut buffer = vec![0_u8; 4096];
            let read = stream.read(&mut buffer).await.expect("read");
            let request = String::from_utf8_lossy(&buffer[..read]).to_string();
            let response = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).await.expect("write");
            request
        });
        (port, handle)
    }

    fn config_for(port: u16) -> String {
        format!(
            r#"{{"add_ingress":[{{"http_proxy":{{"dst_filters":[{{"domain":"127.0.0.1","port":{port}}}]}}}}]}}"#
        )
    }

    #[tokio::test]
    async fn discover_models_returns_none_without_usable_ingress() {
        let app_data = std::env::temp_dir();
        assert_eq!(discover_models("{}", &app_data).await.unwrap(), None);
        let empty = r#"{"add_ingress":[{"http_proxy":{"dst_filters":[]}}]}"#;
        assert_eq!(discover_models(empty, &app_data).await.unwrap(), None);
    }

    #[tokio::test]
    async fn discover_models_reads_the_origin_without_business_credentials() {
        let (port, server) = serve_once(
            200,
            r#"{"object":"list","data":[{"id":"model-a"},{"id":"model-a"}]}"#,
        )
        .await;

        let models = discover_models(&config_for(port), &std::env::temp_dir())
            .await
            .unwrap();
        assert_eq!(
            models,
            Some(vec![ModelDescriptor {
                id: "model-a".to_string(),
                reasoning: ReasoningCapability::Unknown,
            }])
        );

        let request = server.await.expect("server");
        assert!(request.starts_with("GET /v1/models "), "{request}");
        // 推理 API Key 不进模型发现链路。
        let lower = request.to_ascii_lowercase();
        assert!(!lower.contains("authorization:"), "{request}");
        assert!(!lower.contains("x-api-key:"), "{request}");
    }

    #[tokio::test]
    async fn discover_models_reports_a_server_failure() {
        let (port, server) = serve_once(503, "").await;
        let error = discover_models(&config_for(port), &std::env::temp_dir())
            .await
            .expect_err("non-2xx");
        assert!(error.contains("HTTP 503"), "{error}");
        server.await.expect("server");
    }
}
