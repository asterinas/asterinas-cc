//! 全链路远程证明采集与对比命令。
//!
//! 探针请求由业务层发送：本模块只生成探测标识，并在响应后按标识采集证明
//! 记录、加载参考值并输出对比报告。不涉及任何业务请求构造。

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::AppHandle;
use tauri::Manager;
use tauri::ipc::Channel;
use trace_recheck::{
    AcquiredDocuments, CollectOptions, CollectedEar, CompareOptions, InfravsClient,
    ReferenceSource, TlsPolicy, TraceReport, TraceSession, acquire_documents, compare,
    load_references, parse_documents, summarise_document,
};

use super::attestation_history::{self, NewReport, StoredDocument, StoredEar};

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
    /// 触发方式：`manual` 为手动发起，`scheduled` 为定期对比；缺失按手动。
    #[serde(default)]
    pub trigger: Option<String>,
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

/// 探针请求的响应状态与脱敏响应体摘要。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TraceProbeOutcome {
    pub status: u16,
    pub body_excerpt: String,
}

/// 由业务层发出一次最小推理探测请求，并附带探测请求头。
///
/// 请求必须能通过业务校验，否则链路不会被完整遍历；本命令不判断业务语义。
#[tauri::command]
pub(crate) async fn trace_probe(request: TraceProbeRequest) -> Result<TraceProbeOutcome, String> {
    let outcome = confidential_inference_chat::send_probe_request(
        request.port,
        &request.model,
        &request.api_key,
        &[(request.header_name.as_str(), request.header_value.as_str())],
    )
    .await?;
    Ok(TraceProbeOutcome {
        status: outcome.status,
        body_excerpt: outcome.body_excerpt,
    })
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

/// 对比过程阶段，经通道推给前端展示进度横幅。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TraceProgress {
    pub stage: String,
}

/// 采集证明记录并与参考值对比，同时把结果与证据写入本机历史。
///
/// 密集 IO 与解析在阻塞任务池中执行；落库与对比在同一任务内完成，避免对比成功后
/// 进程被关闭导致证据丢失。
#[tauri::command]
pub(crate) async fn trace_report(
    app: AppHandle,
    request: TraceReportRequest,
    on_progress: Channel<TraceProgress>,
) -> Result<Value, String> {
    let dir = app_data_dir(&app)?;
    let started_at_epoch_ms = now_epoch_ms();
    let (report, _) = tokio::task::spawn_blocking(move || {
        run_and_store_with_progress(&dir, request, started_at_epoch_ms, Some(&on_progress))
    })
    .await
    .map_err(|error| format!("对比任务已中断: {error}"))??;
    Ok(report)
}

/// 一次对比的完整产物：报告、原始 EAR 与本次使用的参考值文档原文。
#[derive(Debug)]
struct ComparisonOutcome {
    report: TraceReport,
    ears: Vec<CollectedEar>,
    documents: Vec<StoredDocument>,
}

/// 执行一次对比并把结果与证据写入 `dir` 下的历史库。
#[cfg(test)]
fn run_and_store(
    dir: &Path,
    request: TraceReportRequest,
    started_at_epoch_ms: i64,
) -> Result<(Value, i64), String> {
    run_and_store_with_progress(dir, request, started_at_epoch_ms, None)
}

fn run_and_store_with_progress(
    dir: &Path,
    request: TraceReportRequest,
    started_at_epoch_ms: i64,
    on_progress: Option<&Channel<TraceProgress>>,
) -> Result<(Value, i64), String> {
    // 触发方式先校验：非法值必须在采集与落库之前被拒绝。
    let trigger = trigger_from(&request)?;
    let outcome =
        run_report_with_progress(request, on_progress).map_err(|error| error.to_string())?;
    persist_outcome(dir, outcome, started_at_epoch_ms, None, None, &trigger)
}

/// 归一化触发方式：缺失按手动，只接受手动与定期两种。
fn trigger_from(request: &TraceReportRequest) -> Result<String, String> {
    match request.trigger.as_deref() {
        None | Some("") | Some("manual") => Ok("manual".to_string()),
        Some("scheduled") => Ok("scheduled".to_string()),
        Some(other) => Err(format!("未知的对比触发方式: {other}")),
    }
}

/// 落库一次对比产物；复核产物额外记录所依据的原记录与复核方式。
fn persist_outcome(
    dir: &Path,
    outcome: ComparisonOutcome,
    started_at_epoch_ms: i64,
    derived_from: Option<i64>,
    recheck_kind: Option<&str>,
    trigger: &str,
) -> Result<(Value, i64), String> {
    let finished_at_epoch_ms = now_epoch_ms();
    let report = serde_json::to_value(&outcome.report)
        .map_err(|error| format!("序列化对比报告失败: {error}"))?;
    let mut record = build_record(
        &report,
        &outcome,
        started_at_epoch_ms,
        finished_at_epoch_ms,
        trigger,
    )?;
    record.derived_from = derived_from;
    record.recheck_kind = recheck_kind.map(str::to_string);
    let record_id = attestation_history::append(dir, &record)?;
    Ok((report, record_id))
}

/// 复核请求：用当前启用的参考值来源复核一条历史记录。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TraceRecheckRequest {
    pub id: i64,
    pub reference_mode: String,
    pub bundle_path: String,
    pub rvs_url: String,
    pub rvs_api_key: String,
    pub tenant_id: String,
    pub accept_any_cert: bool,
}

/// 用存档的参考值文档与存档 EAR 重放一次对比。
///
/// 重放不访问任何来源：结论若与原记录不同，说明存档或对比逻辑发生了变化。
#[tauri::command]
pub(crate) async fn trace_history_replay(app: AppHandle, id: i64) -> Result<Value, String> {
    let dir = app_data_dir(&app)?;
    let (report, _) =
        tokio::task::spawn_blocking(move || replay_and_store(&dir, id, now_epoch_ms()))
            .await
            .map_err(|error| format!("重放任务已中断: {error}"))??;
    Ok(report)
}

fn replay_and_store(dir: &Path, id: i64, started_at_epoch_ms: i64) -> Result<(Value, i64), String> {
    let (detail, documents) = attestation_history::load_for_recheck(dir, id)?;
    if !detail.summary.replayable {
        return Err(format!("记录 {id} 未留存参考值原文，无法重放"));
    }
    let outcome = replay_outcome(&detail, documents)?;
    // 复核由用户手动发起，触发方式固定为手动。
    persist_outcome(
        dir,
        outcome,
        started_at_epoch_ms,
        Some(id),
        Some("replay"),
        "manual",
    )
}

/// 用当前启用的基线与存档 EAR 重新核验一条历史记录。
#[tauri::command]
pub(crate) async fn trace_history_recheck(
    app: AppHandle,
    request: TraceRecheckRequest,
) -> Result<Value, String> {
    let dir = app_data_dir(&app)?;
    let (report, _) =
        tokio::task::spawn_blocking(move || recheck_and_store(&dir, &request, now_epoch_ms()))
            .await
            .map_err(|error| format!("复核任务已中断: {error}"))??;
    Ok(report)
}

fn recheck_and_store(
    dir: &Path,
    request: &TraceRecheckRequest,
    started_at_epoch_ms: i64,
) -> Result<(Value, i64), String> {
    let (detail, _) = attestation_history::load_for_recheck(dir, request.id)?;
    let outcome = recheck_outcome(&detail, request)?;
    persist_outcome(
        dir,
        outcome,
        started_at_epoch_ms,
        Some(request.id),
        Some("current_baseline"),
        "manual",
    )
}

fn app_data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map_err(|error| format!("取 app_data_dir 失败: {error}"))
}

fn stored_ears(detail: &attestation_history::ReportDetail) -> Vec<CollectedEar> {
    detail
        .ears
        .iter()
        .map(|ear| CollectedEar {
            attestation_id: ear.attestation_id.clone(),
            app_name: ear.app_name.clone(),
            created_at: ear.created_at.clone(),
            token: ear.token.clone(),
        })
        .collect()
}

fn replay_outcome(
    detail: &attestation_history::ReportDetail,
    documents: Vec<(String, Vec<u8>)>,
) -> Result<ComparisonOutcome, String> {
    let acquired = AcquiredDocuments {
        mode: detail.summary.reference_mode.clone(),
        source: detail.summary.reference_source.clone(),
        tenant_id: None,
        documents,
    };
    outcome_from(detail, acquired)
}

fn recheck_outcome(
    detail: &attestation_history::ReportDetail,
    request: &TraceRecheckRequest,
) -> Result<ComparisonOutcome, String> {
    let source = reference_source_for(
        &request.reference_mode,
        &request.bundle_path,
        &request.rvs_url,
        &request.rvs_api_key,
        &request.tenant_id,
        tls_policy(request.accept_any_cert),
    )
    .map_err(|error| error.to_string())?;
    let acquired =
        acquire_documents(&source, &stored_ears(detail)).map_err(|error| error.to_string())?;
    outcome_from(detail, acquired)
}

fn outcome_from(
    detail: &attestation_history::ReportDetail,
    acquired: AcquiredDocuments,
) -> Result<ComparisonOutcome, String> {
    let references = parse_documents(&acquired).map_err(|error| error.to_string())?;
    let ears = stored_ears(detail);
    let report = compare(
        &detail.nonce,
        &ears,
        &references,
        &CompareOptions {
            // 复核沿用原记录的期望跳数，保证覆盖度判定与原结论可比。
            expected_hops: detail
                .summary
                .expected_hops
                .and_then(|hops| usize::try_from(hops).ok()),
            timestamp: true,
        },
    )
    .map_err(|error| error.to_string())?;

    let documents = acquired
        .documents
        .iter()
        .filter_map(|(id, bytes)| {
            let summary = summarise_document(id, bytes)?;
            Some(StoredDocument {
                corim_id: summary.corim_id,
                layer: summary.layer,
                entries: summary.entries,
                bytes: bytes.clone(),
            })
        })
        .collect();

    Ok(ComparisonOutcome {
        report,
        ears,
        documents,
    })
}

/// 组装历史记录。凭据只存在于请求结构中，这里逐字段取值，绝不整体序列化请求。
fn build_record(
    report: &Value,
    outcome: &ComparisonOutcome,
    started_at_epoch_ms: i64,
    finished_at_epoch_ms: i64,
    trigger: &str,
) -> Result<NewReport, String> {
    let verdict = report["overall"]["verdict"]
        .as_str()
        .unwrap_or("inconclusive")
        .to_string();
    let counts = serde_json::to_value(outcome.report.overall.counts)
        .map_err(|error| format!("序列化结论计数失败: {error}"))?;
    Ok(NewReport {
        started_at_epoch_ms,
        finished_at_epoch_ms,
        trigger: trigger.to_string(),
        nonce: outcome.report.probe.nonce.clone(),
        reference_mode: outcome.report.references.mode.clone(),
        reference_source: outcome.report.references.source.clone(),
        expected_hops: outcome.report.probe.expected_hops,
        observed_hops: outcome.report.hops.len(),
        verdict,
        counts,
        ears: outcome
            .ears
            .iter()
            .map(|ear| StoredEar {
                attestation_id: ear.attestation_id.clone(),
                app_name: ear.app_name.clone(),
                created_at: ear.created_at.clone(),
                token: ear.token.clone(),
            })
            .collect(),
        report: report.clone(),
        documents: outcome.documents.clone(),
        derived_from: None,
        recheck_kind: None,
    })
}

fn now_epoch_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or_default()
}

/// 读取并列举参考值容器内容。
#[tauri::command]
pub(crate) async fn trace_inspect_bundle(path: String) -> Result<TraceBundleInfo, String> {
    tokio::task::spawn_blocking(move || run_inspect(path))
        .await
        .map_err(|error| format!("参考值读取任务已中断: {error}"))?
        .map_err(|error| error.to_string())
}

#[cfg(test)]
fn run_report(request: TraceReportRequest) -> Result<ComparisonOutcome, trace_recheck::Error> {
    run_report_with_progress(request, None)
}

fn send_progress(on_progress: Option<&Channel<TraceProgress>>, stage: &str) {
    if let Some(channel) = on_progress {
        let _ = channel.send(TraceProgress {
            stage: stage.to_string(),
        });
    }
}

fn run_report_with_progress(
    request: TraceReportRequest,
    on_progress: Option<&Channel<TraceProgress>>,
) -> Result<ComparisonOutcome, trace_recheck::Error> {
    let options = CollectOptions {
        poll_timeout: Duration::from_secs(request.poll_timeout_seconds.max(1)),
        poll_interval: Duration::from_millis(request.poll_interval_ms.max(100)),
        expected_hops: request.expected_hops,
    };
    let tls = tls_policy(request.accept_any_cert);
    let source = reference_source(&request, tls.clone())?;
    let client = InfravsClient::new(request.infravs_url.clone(), request.infravs_api_key.clone())
        .with_timeout(Duration::from_secs(60))
        .with_tls(tls);
    send_progress(on_progress, "collectingEvidence");
    let ears = client.collect(&request.nonce, &options)?;
    if ears.is_empty() {
        return Err(trace_recheck::Error::InvalidResponse(
            "未采集到任何证明记录".to_string(),
        ));
    }

    // 先取原文再解析：原文是事后复核的依据，解析结果只是本次对比的输入。
    send_progress(on_progress, "loadingReferences");
    let acquired = acquire_documents(&source, &ears)?;
    let references = parse_documents(&acquired)?;
    send_progress(on_progress, "comparing");
    let report = compare(
        &request.nonce,
        &ears,
        &references,
        &CompareOptions {
            expected_hops: request.expected_hops,
            timestamp: true,
        },
    )?;

    let documents = acquired
        .documents
        .iter()
        .filter_map(|(id, bytes)| {
            let summary = summarise_document(id, bytes)?;
            Some(StoredDocument {
                corim_id: summary.corim_id,
                layer: summary.layer,
                entries: summary.entries,
                bytes: bytes.clone(),
            })
        })
        .collect();

    Ok(ComparisonOutcome {
        report,
        ears,
        documents,
    })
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
    reference_source_for(
        &request.reference_mode,
        &request.bundle_path,
        &request.rvs_url,
        &request.rvs_api_key,
        &request.tenant_id,
        tls,
    )
}

fn reference_source_for(
    reference_mode: &str,
    bundle_path: &str,
    rvs_url: &str,
    rvs_api_key: &str,
    tenant_id: &str,
    tls: TlsPolicy,
) -> Result<ReferenceSource, trace_recheck::Error> {
    if reference_mode == "rvs" {
        if rvs_url.trim().is_empty() {
            return Err(trace_recheck::Error::InvalidResponse(
                "参考值服务地址为空".to_string(),
            ));
        }
        return Ok(ReferenceSource::Rvs {
            base_url: rvs_url.trim().to_string(),
            tenant_id: tenant_id.trim().to_string(),
            api_key: Some(rvs_api_key.to_string()).filter(|key| !key.trim().is_empty()),
            tls,
        });
    }
    if bundle_path.trim().is_empty() {
        return Err(trace_recheck::Error::InvalidResponse(
            "参考值容器路径为空".to_string(),
        ));
    }
    Ok(ReferenceSource::Bundle {
        path: PathBuf::from(bundle_path.trim()),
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

    /// 一个只回应空证明记录列表的假 InfraVS。
    fn serve_empty_infravs() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let base_url = format!("http://{}", listener.local_addr().expect("addr"));
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buffer = [0_u8; 4096];
                let _ = stream.read(&mut buffer);
                let body = r#"{"data":[],"meta":{"total":0}}"#;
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

    /// 应用数据目录替身：历史库落在其中的 `attestation_history.sqlite3`。
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("attestation-command-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("create data dir");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }

        fn database(&self) -> PathBuf {
            attestation_history::database_path(&self.0)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn history_summaries(dir: &TempDir) -> Vec<attestation_history::ReportSummary> {
        let conn = attestation_history::open_database(&dir.database()).expect("open history");
        attestation_history::list(&conn, 0, attestation_history::MAX_RECORDS).expect("list")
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
            trigger: None,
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

    fn full_comparison_request(bundle: &TempPath) -> TraceReportRequest {
        let base_url = serve_infravs(ear_for(&fixture_digest_hex(0)));
        let mut request = request("bundle");
        request.infravs_url = base_url;
        request.bundle_path = bundle.as_ref().to_string_lossy().to_string();
        request.expected_hops = Some(1);
        request.poll_timeout_seconds = 2;
        request.poll_interval_ms = 10;
        request
    }

    #[test]
    fn reports_a_full_comparison_without_leaking_credentials() {
        let bundle = TempPath(reference_bundle(1));
        let dir = TempDir::new("full-comparison");
        let request = full_comparison_request(&bundle);

        let (report, record_id) =
            run_and_store(dir.path(), request, now_epoch_ms()).expect("report");
        let text = report.to_string();

        assert!(text.contains("mrtd"), "报告应包含度量项：{text}");
        assert!(text.contains("tng-trace-report/v1"), "报告应带 schema 标识");
        assert!(
            report.get("generated_at").is_some(),
            "GUI 报告应携带生成时间"
        );
        assert!(
            !text.contains("super-secret-key"),
            "报告不得回显 InfraVS 凭据"
        );
        assert!(!text.contains("rvs-secret"), "报告不得回显 RVS 凭据");
        assert!(!text.contains("\"tenant\""), "报告不得回显租户标识");

        let rows = history_summaries(&dir);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, record_id);
        assert_eq!(rows[0].trigger, "manual");
        assert_eq!(rows[0].observed_hops, 1);
        assert!(rows[0].finished_at_epoch_ms >= rows[0].started_at_epoch_ms);
    }

    #[test]
    fn empty_proof_records_fail_without_storing_history() {
        let bundle = TempPath(reference_bundle(1));
        let dir = TempDir::new("empty-records");
        let mut request = request("bundle");
        request.infravs_url = serve_empty_infravs();
        request.bundle_path = bundle.as_ref().to_string_lossy().to_string();
        request.expected_hops = Some(1);
        request.poll_timeout_seconds = 1;
        request.poll_interval_ms = 10;

        let error = run_and_store(dir.path(), request, now_epoch_ms()).expect_err("empty records");
        assert!(
            error.contains("未采集到任何证明记录"),
            "应说明未采集到证明记录：{error}"
        );
        assert!(history_summaries(&dir).is_empty(), "空记录不得写库");
    }

    #[test]
    fn trigger_defaults_to_manual_and_accepts_scheduled() {
        let mut probe = request("bundle");
        assert_eq!(trigger_from(&probe).expect("default"), "manual");

        probe.trigger = Some(String::new());
        assert_eq!(trigger_from(&probe).expect("empty"), "manual");

        probe.trigger = Some("manual".to_string());
        assert_eq!(trigger_from(&probe).expect("manual"), "manual");

        probe.trigger = Some("scheduled".to_string());
        assert_eq!(trigger_from(&probe).expect("scheduled"), "scheduled");
    }

    #[test]
    fn scheduled_comparison_is_stored_with_its_trigger() {
        let bundle = TempPath(reference_bundle(1));
        let dir = TempDir::new("scheduled-trigger");
        let mut request = full_comparison_request(&bundle);
        request.trigger = Some("scheduled".to_string());

        let (_, record_id) = run_and_store(dir.path(), request, now_epoch_ms()).expect("report");
        let rows = history_summaries(&dir);

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, record_id);
        assert_eq!(rows[0].trigger, "scheduled");
    }

    #[test]
    fn unknown_trigger_is_rejected_before_any_work() {
        let dir = TempDir::new("unknown-trigger");
        let mut request = request("bundle");
        // 服务地址不可达：只要校验发生在采集之前，就不该出现网络错误。
        request.trigger = Some("cron".to_string());

        let error = run_and_store(dir.path(), request, now_epoch_ms()).expect_err("rejected");
        assert!(
            error.contains("未知的对比触发方式"),
            "应明确拒绝未知触发方式：{error}"
        );
        assert!(history_summaries(&dir).is_empty(), "拒绝后不得写库");
    }

    #[test]
    fn history_keeps_the_evidence_and_never_the_credentials() {
        let bundle = TempPath(reference_bundle(1));
        let dir = TempDir::new("evidence");
        let request = full_comparison_request(&bundle);
        let (report, record_id) =
            run_and_store(dir.path(), request, now_epoch_ms()).expect("report");

        let conn = attestation_history::open_database(&dir.database()).expect("open history");
        let detail = attestation_history::get(&conn, record_id)
            .expect("get")
            .expect("record");
        assert_eq!(detail.ears.len(), 1);
        assert_eq!(detail.report["schema"], report["schema"]);
        assert_eq!(
            detail.nonce,
            report["probe"]["nonce"].as_str().expect("nonce")
        );
        assert!(detail.summary.replayable, "参考值原文应已留存");
        let documents = attestation_history::documents(&conn, record_id).expect("documents");
        assert_eq!(documents.len(), 1);
        drop(conn);

        // 证据只含 EAR、CoRIM 原文与报告；请求里的凭据绝不能出现在库文件里。
        let raw = std::fs::read(dir.database()).expect("read database");
        let text = String::from_utf8_lossy(&raw);
        assert!(
            !text.contains("super-secret-key"),
            "库文件不得含 InfraVS 凭据"
        );
        assert!(!text.contains("rvs-secret"), "库文件不得含 RVS 凭据");
    }

    #[test]
    fn each_comparison_appends_a_newer_record() {
        let first_bundle = TempPath(reference_bundle(1));
        let second_bundle = TempPath(reference_bundle(1));
        let dir = TempDir::new("append");

        let first = full_comparison_request(&first_bundle);
        let (_, first_id) = run_and_store(dir.path(), first, now_epoch_ms()).expect("first");
        let second = full_comparison_request(&second_bundle);
        let (_, second_id) =
            run_and_store(dir.path(), second, now_epoch_ms() + 5_000).expect("second");

        let rows = history_summaries(&dir);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id, second_id, "最新记录排在前面");
        assert_eq!(rows[1].id, first_id);
        assert!(rows[0].finished_at_epoch_ms > rows[1].finished_at_epoch_ms);
        let conn = attestation_history::open_database(&dir.database()).expect("open history");
        let latest = attestation_history::latest(&conn)
            .expect("latest")
            .expect("record");
        assert_eq!(latest.id, second_id);
    }

    fn recheck_request(id: i64, bundle: &TempPath) -> TraceRecheckRequest {
        TraceRecheckRequest {
            id,
            reference_mode: "bundle".to_string(),
            bundle_path: bundle.as_ref().to_string_lossy().to_string(),
            rvs_url: String::new(),
            rvs_api_key: "rvs-secret".to_string(),
            tenant_id: "tenant".to_string(),
            accept_any_cert: false,
        }
    }

    #[test]
    fn replaying_archived_evidence_matches_the_original() {
        let bundle = TempPath(reference_bundle(1));
        let dir = TempDir::new("replay");
        let (original, original_id) =
            run_and_store(dir.path(), full_comparison_request(&bundle), now_epoch_ms())
                .expect("run");

        let (replayed, replayed_id) =
            replay_and_store(dir.path(), original_id, now_epoch_ms() + 1_000).expect("replay");

        assert_eq!(replayed["overall"], original["overall"]);
        assert_eq!(replayed["coverage"], original["coverage"]);

        let conn = attestation_history::open_database(&dir.database()).expect("open history");
        let first = attestation_history::get(&conn, original_id)
            .expect("get")
            .expect("record");
        assert_eq!(first.summary.derived_from, None, "原记录不得被修改");
        assert_eq!(first.summary.recheck_kind, None);
        let second = attestation_history::get(&conn, replayed_id)
            .expect("get")
            .expect("record");
        assert_eq!(second.summary.derived_from, Some(original_id));
        assert_eq!(second.summary.recheck_kind.as_deref(), Some("replay"));
        assert_eq!(attestation_history::total(&conn).expect("total"), 2);
    }

    #[test]
    fn rechecking_with_another_baseline_keeps_both_records() {
        let original_bundle = TempPath(reference_bundle(1));
        let other_bundle = TempPath(reference_bundle(2));
        let dir = TempDir::new("recheck");
        let (original, original_id) = run_and_store(
            dir.path(),
            full_comparison_request(&original_bundle),
            now_epoch_ms(),
        )
        .expect("run");
        assert_eq!(original["overall"]["verdict"], "pass");

        let request = recheck_request(original_id, &other_bundle);
        let (rechecked, rechecked_id) =
            recheck_and_store(dir.path(), &request, now_epoch_ms() + 1_000).expect("recheck");
        assert_ne!(
            rechecked["overall"]["verdict"], original["overall"]["verdict"],
            "换了基线后结论必须不同"
        );

        let conn = attestation_history::open_database(&dir.database()).expect("open history");
        let first = attestation_history::get(&conn, original_id)
            .expect("get")
            .expect("record");
        assert_eq!(first.summary.verdict, "pass", "复核不得覆盖原记录结论");
        let second = attestation_history::get(&conn, rechecked_id)
            .expect("get")
            .expect("record");
        assert_eq!(second.summary.derived_from, Some(original_id));
        assert_eq!(
            second.summary.recheck_kind.as_deref(),
            Some("current_baseline")
        );
        assert_ne!(second.summary.verdict, first.summary.verdict);
    }

    #[test]
    fn replay_refuses_records_without_archived_documents() {
        let dir = TempDir::new("no-archive");
        let oversized = StoredDocument {
            corim_id: "doc-large".to_string(),
            layer: "platform".to_string(),
            entries: 1,
            bytes: vec![0xcd; attestation_history::MAX_DOCUMENT_BYTES + 1],
        };
        let record = NewReport {
            started_at_epoch_ms: 1_000,
            finished_at_epoch_ms: 2_000,
            trigger: "manual".to_string(),
            nonce: "ab".repeat(32),
            reference_mode: "bundle".to_string(),
            reference_source: "/tmp/reference-bundle.tar.gz".to_string(),
            expected_hops: Some(1),
            observed_hops: 1,
            verdict: "pass".to_string(),
            counts: serde_json::json!({"total": 1, "passed": 1}),
            ears: Vec::new(),
            report: serde_json::json!({"schema": "tng-trace-report/v1"}),
            documents: vec![oversized],
            derived_from: None,
            recheck_kind: None,
        };
        let id = attestation_history::append(dir.path(), &record).expect("append");

        let error = replay_and_store(dir.path(), id, now_epoch_ms()).expect_err("not replayable");
        assert!(error.contains("未留存参考值原文"), "unexpected: {error}");

        let conn = attestation_history::open_database(&dir.database()).expect("open history");
        assert_eq!(attestation_history::total(&conn).expect("total"), 1);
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
