//! `/v1/models` 模型发现与响应解析，统一定义模型下拉的数据来源。

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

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
) -> Result<Option<Vec<String>>, String> {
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
    parse_model_list(status, &body).map(Some)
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

/// 解析 OpenAI-compatible `/v1/models` 响应，返回不重复、非空白的模型 ID。
pub fn parse_model_list(status: u16, body: &[u8]) -> Result<Vec<String>, String> {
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
    let mut model_ids = Vec::new();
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
        if !model_ids.iter().any(|existing| existing == id_value) {
            model_ids.push(id_value.to_string());
        }
    }
    Ok(model_ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_model_list_success_and_non_2xx() {
        let body = r#"{"object":"list","data":[{"id":"model-a"},{"id":" model-b "},{"id":"model-a"},{"id":""},{"id":"   "}]}"#;
        assert_eq!(
            parse_model_list(200, body.as_bytes()).unwrap(),
            vec!["model-a", " model-b "]
        );
        assert!(parse_model_list(200, br#"{"data":["model-a"]}"#).is_err());
        assert!(parse_model_list(200, br#"{"data":[{"foo":"model-a"}]}"#).is_err());
        assert!(
            parse_model_list(400, b"{}")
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
            assert!(parse_model_list(200, body.as_bytes()).is_err());
        }
    }

    #[test]
    fn parse_model_list_accepts_empty_data() {
        assert_eq!(
            parse_model_list(200, br#"{"data":[]}"#).unwrap(),
            Vec::<String>::new()
        );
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
        assert_eq!(models, Some(vec!["model-a".to_string()]));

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
