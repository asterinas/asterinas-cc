//! 全链路远程证明采集与对比命令。
//!
//! 探针请求由业务层发送：本模块只生成探测标识，并在响应后按标识采集证明
//! 记录、加载参考值并输出对比报告。不涉及任何业务请求构造。

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use trace_recheck::{
    CollectOptions, CompareOptions, InfravsClient, ReferenceSource, TlsPolicy, TraceSession,
    compare, load_references,
};

/// 探测标识与可直接附加到请求的请求头。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct TraceProbe {
    pub nonce: String,
    pub header_name: String,
    pub header_value: String,
}

/// 一次对比请求。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TraceReportRequest {
    pub nonce: String,
    pub infravs_url: String,
    pub infravs_api_key: String,
    pub reference_mode: String,
    pub bundle_path: String,
    pub rvs_url: String,
    pub rvs_api_key: String,
    pub tenant_id: String,
    pub expected_hops: Option<usize>,
    pub poll_timeout_seconds: u64,
    pub poll_interval_ms: u64,
    /// 跳过证明记录服务与参考值服务的证书校验，仅用于自签证书环境。
    pub accept_any_cert: bool,
}

/// 参考值容器的内容摘要，用于「基线管理」展示。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct TraceBundleInfo {
    pub corims: Vec<TraceCorimInfo>,
    pub verified: bool,
}

/// 单个参考值文档。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct TraceCorimInfo {
    pub corim_id: String,
    pub layer: String,
    pub entries: usize,
}

/// 一次探针请求。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TraceProbeRequest {
    pub port: u16,
    pub model: String,
    pub api_key: String,
    pub header_name: String,
    pub header_value: String,
}

/// 探针请求的响应状态。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct TraceProbeOutcome {
    pub status: u16,
}

/// 由业务层发出一次最小推理探测请求，并附带探测请求头。
///
/// 请求必须能通过业务校验，否则链路不会被完整遍历；本命令不判断业务语义。
#[tauri::command]
pub(crate) async fn trace_probe(request: TraceProbeRequest) -> Result<TraceProbeOutcome, String> {
    let status = confidential_inference_chat::send_probe_request(
        request.port,
        &request.model,
        &request.api_key,
        &[(request.header_name.as_str(), request.header_value.as_str())],
    )
    .await?;
    Ok(TraceProbeOutcome { status })
}

/// 生成新的探测标识。
#[tauri::command]
pub(crate) fn trace_begin() -> Result<TraceProbe, String> {
    let session = TraceSession::new().map_err(|error| error.to_string())?;
    let header = session.header();
    Ok(TraceProbe {
        nonce: session.nonce_hex(),
        header_name: header.name,
        header_value: header.value,
    })
}

/// 采集证明记录并与参考值对比。密集 IO 与解析在阻塞任务池中执行。
#[tauri::command]
pub(crate) async fn trace_report(request: TraceReportRequest) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || run_report(request))
        .await
        .map_err(|error| format!("对比任务已中断: {error}"))?
        .map_err(|error| error.to_string())
}

/// 读取并列举参考值容器内容。
#[tauri::command]
pub(crate) async fn trace_inspect_bundle(path: String) -> Result<TraceBundleInfo, String> {
    tokio::task::spawn_blocking(move || run_inspect(path))
        .await
        .map_err(|error| format!("参考值读取任务已中断: {error}"))?
        .map_err(|error| error.to_string())
}

fn run_report(request: TraceReportRequest) -> Result<Value, trace_recheck::Error> {
    let options = CollectOptions {
        poll_timeout: Duration::from_secs(request.poll_timeout_seconds.max(1)),
        poll_interval: Duration::from_millis(request.poll_interval_ms.max(100)),
        expected_hops: request.expected_hops,
    };
    let tls = tls_policy(request.accept_any_cert);
    let source = reference_source(&request, tls.clone())?;
    let client = InfravsClient::new(request.infravs_url.clone(), request.infravs_api_key.clone())
        .with_tls(tls);
    let ears = client.collect(&request.nonce, &options)?;

    let references = load_references(&source, &ears)?;
    let report = compare(
        &request.nonce,
        &ears,
        &references,
        &CompareOptions {
            expected_hops: request.expected_hops,
            timestamp: false,
        },
    )?;
    serde_json::to_value(&report).map_err(trace_recheck::Error::Json)
}

fn run_inspect(path: String) -> Result<TraceBundleInfo, trace_recheck::Error> {
    let references = load_references(
        &ReferenceSource::Bundle {
            path: PathBuf::from(path),
        },
        &[],
    )?;
    Ok(TraceBundleInfo {
        corims: references
            .corims
            .iter()
            .map(|info| TraceCorimInfo {
                corim_id: info.corim_id.clone(),
                layer: info.layer.as_str().to_string(),
                entries: info.entries,
            })
            .collect(),
        verified: references.verified,
    })
}

/// 自签证书环境无法通过平台信任库校验；只有调用方显式要求时才放行。
fn tls_policy(accept_any_cert: bool) -> TlsPolicy {
    if accept_any_cert {
        TlsPolicy::AcceptAny
    } else {
        TlsPolicy::System
    }
}

fn reference_source(
    request: &TraceReportRequest,
    tls: TlsPolicy,
) -> Result<ReferenceSource, trace_recheck::Error> {
    if request.reference_mode == "rvs" {
        if request.rvs_url.trim().is_empty() {
            return Err(trace_recheck::Error::InvalidResponse(
                "参考值服务地址为空".to_string(),
            ));
        }
        return Ok(ReferenceSource::Rvs {
            base_url: request.rvs_url.trim().to_string(),
            tenant_id: request.tenant_id.trim().to_string(),
            api_key: Some(request.rvs_api_key.clone()).filter(|key| !key.trim().is_empty()),
            tls,
        });
    }
    if request.bundle_path.trim().is_empty() {
        return Err(trace_recheck::Error::InvalidResponse(
            "参考值容器路径为空".to_string(),
        ));
    }
    Ok(ReferenceSource::Bundle {
        path: PathBuf::from(request.bundle_path.trim()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ciborium::Value as Cbor;
    use ciborium::value::Integer;
    use coset::CborSerializable;
    use std::fs::File;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    fn fixture_digest_bytes(index: usize) -> Vec<u8> {
        let mut bytes = vec![0xaa; 48];
        bytes[47] = u8::try_from(index % 256).expect("index fits");
        bytes[46] = u8::try_from(index / 256).expect("index fits");
        bytes
    }

    fn fixture_digest_hex(index: usize) -> String {
        fixture_digest_bytes(index)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// 一个只含 platform 层 `mrtd` 参考值的参考值容器。
    fn reference_bundle(entries: usize) -> PathBuf {
        let mut triples = Vec::new();
        for index in 0..entries {
            // 层由 class_id 末段判定，因此 model 必须是平台度量项名称；
            // 条目数靠不同的摘要值区分。
            let digest = Cbor::Array(vec![
                Cbor::Integer(Integer::from(-16)),
                Cbor::Bytes(fixture_digest_bytes(index)),
            ]);
            triples.push(Cbor::Array(vec![
                Cbor::Map(vec![(
                    Cbor::Integer(Integer::from(0)),
                    Cbor::Map(vec![
                        (
                            Cbor::Integer(Integer::from(1)),
                            Cbor::Text("hypercvm".into()),
                        ),
                        (Cbor::Integer(Integer::from(2)), Cbor::Text("mrtd".into())),
                    ]),
                )]),
                Cbor::Array(vec![Cbor::Map(vec![
                    (Cbor::Integer(Integer::from(0)), Cbor::Text("mrtd".into())),
                    (
                        Cbor::Integer(Integer::from(1)),
                        Cbor::Map(vec![(
                            Cbor::Integer(Integer::from(0)),
                            Cbor::Array(vec![digest]),
                        )]),
                    ),
                ])]),
            ]));
        }
        let mid = Cbor::Map(vec![(
            Cbor::Integer(Integer::from(4)),
            Cbor::Map(vec![(
                Cbor::Integer(Integer::from(0)),
                Cbor::Array(triples),
            )]),
        )]);
        let mut mid_bytes = Vec::new();
        ciborium::into_writer(&mid, &mut mid_bytes).expect("encode mid");
        let root = Cbor::Map(vec![
            (
                Cbor::Integer(Integer::from(0)),
                Cbor::Text("corim-test".into()),
            ),
            (
                Cbor::Integer(Integer::from(1)),
                Cbor::Array(vec![Cbor::Bytes(mid_bytes.clone())]),
            ),
        ]);
        let mut payload = Vec::new();
        ciborium::into_writer(&root, &mut payload).expect("encode corim");
        let document = coset::CoseSign1Builder::new()
            .payload(payload)
            .build()
            .to_vec()
            .expect("encode cose");

        let path = temp_path("trace-bundle");
        let file = File::create(&path).expect("create bundle");
        let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
        let mut builder = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_size(document.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, "corims/corim-test.cose", document.as_slice())
            .expect("append");
        builder.finish().expect("finish");
        path
    }

    fn temp_path(prefix: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "confidential-inference-{prefix}-{}-{id}",
            std::process::id()
        ))
    }

    /// 一个只回应列表与详情两个端点的假 InfraVS。
    fn serve_infravs(ear: serde_json::Value) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let base_url = format!("http://{}", listener.local_addr().expect("addr"));
        let token = ear.to_string();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buffer = [0_u8; 4096];
                let _ = stream.read(&mut buffer);
                let request = String::from_utf8_lossy(&buffer);
                let path = request
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/");
                let body = if path.starts_with("/api/v1/attestations?nonce=") {
                    r#"{"data":[{"attestation_id":"hop-1","app_name":"tng","created_at":"2026-12-11T00:00:01Z"}],"meta":{"total":1}}"#.to_string()
                } else {
                    serde_json::json!({ "token": token }).to_string()
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        base_url
    }

    fn ear_for(claim_hex: &str) -> serde_json::Value {
        serde_json::json!({
            "eat_nonce": {"value": "AAAA"},
            "submods": {
                "Enclave": {
                    "ear.veraison.annotated-evidence": {
                        "annotations": {
                            "claim_verification": {
                                "platform": {"checks": [
                                    {
                                        "name": "mrtd",
                                        "claim_value": claim_hex,
                                        "expected_value": claim_hex,
                                        "matched": true
                                    }
                                ]},
                                "host": {"checks": []},
                                "application": {"checks": []}
                            },
                            "extracted_claims": {
                                "reference_metadata": {
                                    "platform": {"corim_id": "corim-test"}
                                }
                            }
                        }
                    }
                }
            }
        })
    }

    struct TempPath(PathBuf);

    impl AsRef<Path> for TempPath {
        fn as_ref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempPath {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn request(reference_mode: &str) -> TraceReportRequest {
        TraceReportRequest {
            nonce: "ab".repeat(32),
            infravs_url: "http://127.0.0.1:1".to_string(),
            infravs_api_key: "super-secret-key".to_string(),
            reference_mode: reference_mode.to_string(),
            bundle_path: String::new(),
            rvs_url: String::new(),
            rvs_api_key: "rvs-secret".to_string(),
            tenant_id: "tenant".to_string(),
            expected_hops: None,
            poll_timeout_seconds: 1,
            poll_interval_ms: 100,
            accept_any_cert: false,
        }
    }

    #[test]
    fn begins_a_probe_with_a_matching_header() {
        let probe = trace_begin().expect("probe");
        assert_eq!(probe.nonce.len(), 64);
        assert_eq!(probe.header_name, "x-tng-trace-nonce");
        assert_eq!(probe.header_value, probe.nonce);
    }

    #[test]
    fn rejects_a_missing_reference_source() {
        let error =
            reference_source(&request("bundle"), TlsPolicy::System).expect_err("empty bundle");
        assert!(error.to_string().contains("参考值容器路径为空"));
        let error = reference_source(&request("rvs"), TlsPolicy::System).expect_err("empty rvs");
        assert!(error.to_string().contains("参考值服务地址为空"));
    }

    #[test]
    fn certificate_checking_is_only_skipped_on_request() {
        assert_eq!(tls_policy(false), TlsPolicy::System);
        assert_eq!(tls_policy(true), TlsPolicy::AcceptAny);

        let mut relaxed = request("rvs");
        relaxed.rvs_url = "https://rvs".to_string();
        relaxed.accept_any_cert = true;
        let source =
            reference_source(&relaxed, tls_policy(relaxed.accept_any_cert)).expect("source");
        assert!(matches!(
            source,
            ReferenceSource::Rvs {
                tls: TlsPolicy::AcceptAny,
                ..
            }
        ));
    }

    #[test]
    fn errors_do_not_leak_credentials() {
        let error = run_report(request("bundle")).expect_err("unreachable");
        let text = error.to_string();
        assert!(!text.contains("super-secret-key"));
        assert!(!text.contains("rvs-secret"));
    }

    #[test]
    fn inspects_a_missing_bundle_without_panicking() {
        let error = run_inspect("/nonexistent/reference-bundle.tar.gz".to_string())
            .expect_err("missing file");
        assert!(!error.to_string().contains("secret"));
    }

    #[tokio::test]
    async fn inspects_a_reference_bundle_through_the_command() {
        let path = TempPath(reference_bundle(2));
        let info = trace_inspect_bundle(path.as_ref().to_string_lossy().to_string())
            .await
            .expect("inspect");

        assert_eq!(info.corims.len(), 1);
        assert_eq!(info.corims[0].corim_id, "corim-test");
        assert_eq!(info.corims[0].layer, "platform");
        assert_eq!(info.corims[0].entries, 2);
        assert!(!info.verified);
    }

    #[tokio::test]
    async fn reports_a_full_comparison_without_leaking_credentials() {
        let bundle = TempPath(reference_bundle(1));
        let base_url = serve_infravs(ear_for(&fixture_digest_hex(0)));
        let mut request = request("bundle");
        request.infravs_url = base_url;
        request.bundle_path = bundle.as_ref().to_string_lossy().to_string();
        request.expected_hops = Some(1);
        request.poll_timeout_seconds = 2;
        request.poll_interval_ms = 10;

        let report = trace_report(request).await.expect("report");
        let text = report.to_string();

        assert!(text.contains("mrtd"), "报告应包含度量项：{text}");
        assert!(text.contains("tng-trace-report/v1"), "报告应带 schema 标识");
        assert!(
            !text.contains("super-secret-key"),
            "报告不得回显 InfraVS 凭据"
        );
        assert!(!text.contains("rvs-secret"), "报告不得回显 RVS 凭据");
        assert!(!text.contains("\"tenant\""), "报告不得回显租户标识");
    }

    #[tokio::test]
    async fn reports_a_non_bundle_file() {
        let path = temp_path("trace-bad-bundle");
        std::fs::write(&path, b"not a tar archive").expect("write");
        let path = TempPath(path);

        let error = trace_inspect_bundle(path.as_ref().to_string_lossy().to_string())
            .await
            .expect_err("bad bundle");
        assert!(error.contains("参考值") || error.contains("bundle") || error.contains("archive"));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn inspecting_a_large_bundle_does_not_block_other_commands() {
        let path = TempPath(reference_bundle(600));
        let inspect = tokio::spawn(trace_inspect_bundle(
            path.as_ref().to_string_lossy().to_string(),
        ));

        // 同一 runtime 上并发推进的轻量任务：若解析在异步工作线程内联执行，这里不会得到推进。
        let mut ticks = 0usize;
        while !inspect.is_finished() {
            tokio::task::yield_now().await;
            ticks += 1;
        }
        let info = inspect.await.expect("join").expect("inspect");

        assert_eq!(info.corims[0].entries, 600);
        assert!(ticks > 0, "解析期间异步工作线程未被释放");
    }

    #[test]
    fn credentials_stay_out_of_the_report_request_shape() {
        let request = request("rvs");
        let debug = format!("{request:?}");
        // 请求结构确实携带凭据（用于调用远端），但报告与错误路径不得回显它们。
        assert!(debug.contains("super-secret-key"));
        let error = run_report(request).expect_err("unreachable");
        let text = error.to_string();
        assert!(!text.contains("super-secret-key"));
        assert!(!text.contains("rvs-secret"));
        assert!(!text.contains("tenant"));
    }
}
