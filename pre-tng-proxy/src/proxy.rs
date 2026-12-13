//! 客户端 pre-TNG 反向代理：对外暴露推理入口，在转发前按 `body.model` 注入模型 path。
//!
//! 形态——tng 全包在内部：
//! - tng 的 ingress 本地监听端口由 客户端 在启动时选取空闲回环端口注入（见
//!   `config::prepare_config`），仅 `127.0.0.1` 可达、对用户隐藏不外配；
//! - 客户端 自此进程内起 HTTP 反代对外（host 由 UI toggle 在 `127.0.0.1`/`0.0.0.0` 间
//!   切换、port 用户可配），把推理请求透传到 tng 内部 ingress，并把可用模型请求改写为
//!   `/models/{model-segment}{original-path}`（pre-TNG model path 注入约定）。
//!
//! 行为：
//! - 完整反代：透传 method / query / 头 / body，响应原样回传。
//! - 上游等待分段：建连、首字节、块间空闲各自独立超时；不设响应总时长上限。
//! - 对 `POST /v1/chat/completions`、`POST /v1/messages` 和无状态
//!   `POST /v1/responses`，解析 UTF-8 JSON object 顶层字符串 `model` 后生成
//!   单一路径 model segment。非法/缺失 model fail-closed。
//! - 不注入、不生成、不读取 `x-model`；对三类端点按缓存盐策略向 body 顶层注入
//!   `cache_salt`，其余 body 字节尽力保留。
//!
//! 实现：原生 tokio TCP（无额外依赖，与 `inference.rs` 同向；design D2 由 axum 调整为
//! 原生 TCP：本沙箱网络受限、避免拉新依赖、与 codebase 风格一致，且非流式单跳足够）。
//! 不链接任何 tng crate；以 tokio spawned task 托管，`stop` 时 abort 全部监听。

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::cache_salt::{CacheSaltHandle, SaltDecision};
#[cfg(feature = "call-log")]
use crate::call_log::{AgentAttempt, CallLog, CallObservation, CallStart, CallUpdate};
#[cfg(feature = "call-log")]
use crate::call_observer::{ClientCallError, ObservedResponse, ResponseObserver};

/// 调用日志接收端：启用 `call-log` 时包裹 `Option<CallLog>`；关闭时是不可构造的
/// 占位类型。用包装类型而不是 `()`，让启动与连接函数在两种构建下保持同一签名，
/// 同时避免把 unit 值在函数间传递。
#[cfg(feature = "call-log")]
#[derive(Clone)]
struct CallLogSink(Option<CallLog>);

#[cfg(not(feature = "call-log"))]
#[derive(Clone, Copy)]
struct CallLogSink;

impl CallLogSink {
    #[cfg(feature = "call-log")]
    fn none() -> Self {
        Self(None)
    }
    #[cfg(not(feature = "call-log"))]
    fn none() -> Self {
        Self
    }
    #[cfg(feature = "call-log")]
    fn clone_sink(&self) -> Self {
        Self(self.0.clone())
    }
    #[cfg(not(feature = "call-log"))]
    fn clone_sink(&self) -> Self {
        Self
    }
}

/// 转发失败分类：调用日志观测与无日志构建共用同一组分类，
/// 使 `handle_conn` 里的失败上报调用点无需按 feature 分支。
/// 关闭 `call-log` 时 `Request` 只由有日志构建的 `Drop` 使用，故允许其未被构造。
#[derive(Clone, Copy, Debug)]
#[cfg_attr(not(feature = "call-log"), allow(dead_code))]
enum ForwardError {
    Request,
    TngConnection,
    ResponseWait,
    ResponseDelivery,
}

/// 对外绑定 host 候选（D1：默认仅本机；0.0.0.0 为用户显式 opt-in）。
pub const BIND_LOCALHOST: &str = "127.0.0.1";
pub const BIND_ANY: &str = "0.0.0.0";

/// 单条 ingress 的反代路由：对外绑定 + 对内 upstream（tng 内部 ingress 本地监听端口）。
#[derive(Clone, Debug)]
pub struct ProxyRoute {
    pub out_host: String,
    pub out_port: u16,
    pub internal_port: u16,
    /// 远端目标 host[:port]（转发 tng 内部 ingress 时用作 Host 头）：mapping 的
    /// out.host、http_proxy 的 domain（dst_filters 配了有效端口时拼为 `domain:port`——
    /// tng 的 http_proxy 上游目标跟随 Host 头 host 与端口，须带 dst 端口才能路由到
    /// 非 `:80` 的上游，如 https 的 443/30090）。须为非本机地址，避开 recursion 检测。
    pub remote_host: String,
    /// 模型发现 direct capi origin，如 `https://inference.cloud.misuan.com:443`。
    /// `None` 表示当前 ingress 无法得出有效模型发现目标。
    pub models_origin: Option<String>,
    /// Only the CA files bound to this HTTPS origin. Empty keeps the default roots.
    pub models_ca_files: Vec<String>,
}

/// 本地反代诊断快照。字段是固定类别，不含任何动态 label。
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct ProxyDiagnosticsSnapshot {
    pub proxy_running: bool,
    pub identity_valid_total: u64,
    pub identity_rejected_total: u64,
    pub payload_rejected_total: u64,
    pub discovery_success_total: u64,
    pub discovery_failure_total: u64,
    pub route_rejected_total: u64,
    pub upstream_failure_total: u64,
}

/// 当前反代会话内累计的固定类别计数。
#[derive(Debug, Default)]
pub struct ProxyDiagnostics {
    identity_valid_total: AtomicU64,
    identity_rejected_total: AtomicU64,
    payload_rejected_total: AtomicU64,
    discovery_success_total: AtomicU64,
    discovery_failure_total: AtomicU64,
    route_rejected_total: AtomicU64,
    upstream_failure_total: AtomicU64,
}

impl ProxyDiagnostics {
    fn increment_identity_valid(&self) {
        self.identity_valid_total.fetch_add(1, Ordering::Relaxed);
    }

    fn increment_identity_rejected(&self) {
        self.identity_rejected_total.fetch_add(1, Ordering::Relaxed);
    }

    fn increment_payload_rejected(&self) {
        self.payload_rejected_total.fetch_add(1, Ordering::Relaxed);
    }

    fn increment_discovery_success(&self) {
        self.discovery_success_total.fetch_add(1, Ordering::Relaxed);
    }

    fn increment_discovery_failure(&self) {
        self.discovery_failure_total.fetch_add(1, Ordering::Relaxed);
    }

    fn increment_route_rejected(&self) {
        self.route_rejected_total.fetch_add(1, Ordering::Relaxed);
    }

    fn increment_upstream_failure(&self) {
        self.upstream_failure_total.fetch_add(1, Ordering::Relaxed);
    }

    /// Tauri 调用方在无句柄时使用的保守零值。
    pub fn conservative_snapshot(proxy_running: bool) -> ProxyDiagnosticsSnapshot {
        ProxyDiagnosticsSnapshot {
            proxy_running,
            identity_valid_total: 0,
            identity_rejected_total: 0,
            payload_rejected_total: 0,
            discovery_success_total: 0,
            discovery_failure_total: 0,
            route_rejected_total: 0,
            upstream_failure_total: 0,
        }
    }

    fn snapshot(&self, proxy_running: bool) -> ProxyDiagnosticsSnapshot {
        ProxyDiagnosticsSnapshot {
            proxy_running,
            identity_valid_total: self.identity_valid_total.load(Ordering::Relaxed),
            identity_rejected_total: self.identity_rejected_total.load(Ordering::Relaxed),
            payload_rejected_total: self.payload_rejected_total.load(Ordering::Relaxed),
            discovery_success_total: self.discovery_success_total.load(Ordering::Relaxed),
            discovery_failure_total: self.discovery_failure_total.load(Ordering::Relaxed),
            route_rejected_total: self.route_rejected_total.load(Ordering::Relaxed),
            upstream_failure_total: self.upstream_failure_total.load(Ordering::Relaxed),
        }
    }
}

/// 一个对外监听器的运行句柄；`stop` 即停该监听。
pub struct ProxyListener {
    route: ProxyRoute,
    abort: oneshot::Sender<()>,
    join: JoinHandle<()>,
}

impl ProxyListener {
    /// 对外端点 `(host, port)`。
    pub fn endpoint(&self) -> (String, u16) {
        (self.route.out_host.clone(), self.route.out_port)
    }

    /// 停止该对外监听器并等待 task 退出。
    pub async fn stop(self) {
        let _ = self.abort.send(());
        let _ = self.join.await;
    }
}

/// 全批反代路由的运行句柄。
pub struct ProxyHandle {
    listeners: Vec<ProxyListener>,
    diagnostics: Arc<ProxyDiagnostics>,
}

impl ProxyHandle {
    /// 当前会话的本地诊断快照；不包含敏感请求内容或动态标签。
    pub fn diagnostics(&self) -> ProxyDiagnosticsSnapshot {
        self.diagnostics.snapshot(!self.listeners.is_empty())
    }

    /// 按启用路由顺序的对外端点列表（供 Tauri `proxy_endpoint` 暴露给前端）。
    pub fn endpoints(&self) -> Vec<(String, u16)> {
        self.listeners.iter().map(|l| l.endpoint()).collect()
    }

    /// 停止所有监听器并等待退出。
    pub async fn stop(self) {
        for l in self.listeners {
            l.stop().await;
        }
    }
}

/// 对每条 route 起一个对外监听器。任一绑定失败即整批失败并回滚已起的（fail-fast：
/// 不留 tng 在跑却缺对外入口的状态）。
pub async fn start_proxy(
    routes: Vec<ProxyRoute>,
    salt: Arc<CacheSaltHandle>,
) -> Result<ProxyHandle, String> {
    start_proxy_with_timeouts(routes, salt, CallLogSink::none(), DEFAULT_TIMEOUTS).await
}

/// Start the proxy with optional non-blocking local call metadata collection.
#[cfg(feature = "call-log")]
pub async fn start_proxy_with_log(
    routes: Vec<ProxyRoute>,
    salt: Arc<CacheSaltHandle>,
    call_log: Option<CallLog>,
) -> Result<ProxyHandle, String> {
    start_proxy_with_timeouts(routes, salt, CallLogSink(call_log), DEFAULT_TIMEOUTS).await
}

async fn start_proxy_with_timeouts(
    routes: Vec<ProxyRoute>,
    salt: Arc<CacheSaltHandle>,
    call_log: CallLogSink,
    timeouts: Timeouts,
) -> Result<ProxyHandle, String> {
    let diagnostics = Arc::new(ProxyDiagnostics::default());
    let mut listeners = Vec::with_capacity(routes.len());
    for route in routes {
        match start_one(
            route,
            diagnostics.clone(),
            salt.clone(),
            call_log.clone_sink(),
            timeouts,
        )
        .await
        {
            Ok(l) => listeners.push(l),
            Err(e) => {
                for l in listeners {
                    l.stop().await;
                }
                return Err(e);
            }
        }
    }
    Ok(ProxyHandle {
        listeners,
        diagnostics,
    })
}

async fn start_one(
    mut route: ProxyRoute,
    diagnostics: Arc<ProxyDiagnostics>,
    salt: Arc<CacheSaltHandle>,
    call_log: CallLogSink,
    timeouts: Timeouts,
) -> Result<ProxyListener, String> {
    let bind = format!("{}:{}", route.out_host, route.out_port);
    let listener = TcpListener::bind(&bind)
        .await
        .map_err(|e| format!("反代绑定 {bind} 失败: {e}"))?;
    if route.out_port == 0 {
        route.out_port = listener
            .local_addr()
            .map_err(|e| format!("读取反代监听地址失败: {e}"))?
            .port();
    }
    let target = Arc::new(ConnTarget {
        internal_port: route.internal_port,
        remote_host: route.remote_host.clone(),
        models_origin: route.models_origin.clone(),
        models_ca_files: route.models_ca_files.clone(),
    });
    let (abort_tx, mut abort_rx) = oneshot::channel::<()>();
    let join = tokio::spawn(async move {
        loop {
            tokio::select! {
                biased;
                _ = &mut abort_rx => break,
                res = listener.accept() => {
                    let (stream, _peer) = match res {
                        Ok(v) => v,
                        Err(_) => continue, // 单次 accept 失败不终止监听
                    };
                    let target = target.clone();
                    let dg = diagnostics.clone();
                    let salt = salt.clone();
                    let call_log = call_log.clone_sink();
                    tokio::spawn(async move {
                        let _ =
                            handle_conn(stream, target, dg, salt, call_log, timeouts).await;
                    });
                }
            }
        }
    });
    Ok(ProxyListener {
        route,
        abort: abort_tx,
        join,
    })
}

/// Completes each entry on every return path without blocking model forwarding.
#[cfg(feature = "call-log")]
struct CallGuard {
    log: CallLog,
    id: String,
    agent_attempt: Option<AgentAttempt>,
    observer: Option<ResponseObserver>,
}

/// No-op observation hook used when `call-log` is off, so that every
/// `call.as_mut()` site in `handle_conn` stays free of `#[cfg]`.
#[cfg(not(feature = "call-log"))]
struct CallGuard;

#[cfg(not(feature = "call-log"))]
impl CallGuard {
    fn observe_response(&mut self, _bytes: &[u8]) -> bool {
        false
    }
    fn complete(&mut self) {}
    fn fail(&mut self, _error: ForwardError) {}
}

#[cfg(feature = "call-log")]
fn wall_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}
#[cfg(feature = "call-log")]
impl CallGuard {
    fn begin(
        log: CallLog,
        call: CallStart,
        from_ui: bool,
        request_id: Option<String>,
        received_at: std::time::Instant,
    ) -> Option<Self> {
        let protocol = match call.api_path.as_str() {
            "/v1/chat/completions" => "chat_completions",
            "/v1/messages" => "messages",
            "/v1/responses" => "responses",
            _ => return None,
        };
        let observer = ResponseObserver::new_at(protocol, call.stream, received_at);
        let tracked_send = match request_id.as_deref() {
            // A released or duplicate token must not create a standalone call.
            Some(token) => Some(log.client_sends.claim(token)?),
            None => None,
        };
        let (id, agent_attempt) = if let Some((call_group, send)) = tracked_send
            .as_ref()
            .and_then(|send| send.agent_call.as_ref())
        {
            let (id, attempt) = call_group
                .begin_attempt(&log, call, received_at, *send)
                .ok()?;
            (id, Some(attempt))
        } else {
            let source = if from_ui {
                "client_ui"
            } else {
                "external_proxy"
            };
            (log.reserve(call, source).ok()?, None)
        };
        if let Some(send) = tracked_send {
            let _ = send.started.send(id.clone());
        }
        Some(Self {
            log,
            id,
            agent_attempt,
            observer: Some(observer),
        })
    }
    fn observe_response(&mut self, bytes: &[u8]) -> bool {
        self.observer.as_mut().is_some_and(|observer| {
            observer.feed(bytes);
            observer.is_framed_complete()
                || (self.agent_attempt.is_some() && observer.has_terminal_error())
        })
    }
    fn complete(&mut self) {
        if let Some(observer) = self.observer.take() {
            self.record(observer.finish(true));
        }
    }
    fn fail(&mut self, error: ForwardError) {
        if let Some(observer) = self.observer.take() {
            let mut observed = observer.finish(false);
            if observed.status != "failure"
                || (observed.error_code.is_none() && observed.error_message.is_none())
            {
                let (code, message) = match error {
                    ForwardError::Request => ClientCallError::Request,
                    ForwardError::TngConnection => ClientCallError::TngConnection,
                    ForwardError::ResponseWait => ClientCallError::ResponseWait,
                    ForwardError::ResponseDelivery => ClientCallError::ResponseDelivery,
                }
                .details();
                observed.status = "failure".into();
                observed.error_code = Some(code.into());
                observed.error_message = Some(message.into());
            }
            self.record(observed);
        }
    }
    fn record(&mut self, result: ObservedResponse) {
        let observation = CallObservation::from(&result);
        let update = CallUpdate {
            id: self.id.clone(),
            status: result.status,
            finished_at_ms: wall_ms(),
            http_status: result.http_status,
            input_tokens: result.input_tokens,
            output_tokens: result.output_tokens,
            error_code: result.error_code,
            error_message: result.error_message,
            observation,
        };
        if let Some(attempt) = self.agent_attempt.take() {
            attempt.finish(&self.log, update);
        } else {
            let _ = self.log.finish(update);
        }
    }
}
#[cfg(feature = "call-log")]
impl Drop for CallGuard {
    fn drop(&mut self) {
        self.fail(ForwardError::Request);
    }
}

const BODY_LIMIT: usize = 10 * 1024 * 1024; // 10 MiB（与 inference.rs 对齐）

/// 连接本机 TNG 内部 ingress 的建连超时。
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// 请求发出到首个响应字节之间的等待上限，覆盖排队与 prefill。
const FIRST_BYTE_TIMEOUT: Duration = Duration::from_secs(300);
/// 相邻响应块之间的静默上限，覆盖 reasoning 阶段的长静默。
const IDLE_TIMEOUT: Duration = Duration::from_secs(300);

/// 上游等待的三段超时；生产用默认值，测试可注入更短的时长。
#[derive(Clone, Copy)]
struct Timeouts {
    connect: Duration,
    first_byte: Duration,
    idle: Duration,
}

const DEFAULT_TIMEOUTS: Timeouts = Timeouts {
    connect: CONNECT_TIMEOUT,
    first_byte: FIRST_BYTE_TIMEOUT,
    idle: IDLE_TIMEOUT,
};

/// 单条连接的转发目标（来自 `ProxyRoute`，按监听器固定）。
#[derive(Clone)]
struct ConnTarget {
    internal_port: u16,
    remote_host: String,
    models_origin: Option<String>,
    models_ca_files: Vec<String>,
}

/// 处理一条客户端连接：读请求 → 注入模型 path → 转发内部 ingress → 原样回传响应。
#[cfg_attr(not(feature = "call-log"), allow(unused_variables))]
async fn handle_conn(
    mut client: TcpStream,
    target: Arc<ConnTarget>,
    diagnostics: Arc<ProxyDiagnostics>,
    salt: Arc<CacheSaltHandle>,
    call_log: CallLogSink,
    timeouts: Timeouts,
) -> std::io::Result<()> {
    // 1. 读请求头（到 \r\n\r\n）
    let (buf, body_off) = match read_until_double_crlf(&mut client).await? {
        Some(x) => x,
        None => return Ok(()), // 客户端未发完整头即关闭
    };
    let head_str = String::from_utf8_lossy(&buf[..body_off]);
    let (method, path) = parse_request_line(&head_str).unwrap_or_default();
    let mut headers = parse_headers(&head_str);
    // A send token is accepted only from the desktop process. Both reserved headers are
    // call-log semantics, so they only exist in builds that enable it.
    #[cfg(feature = "call-log")]
    let (from_ui, request_id) = {
        let source = header_get(&headers, "x-confidential-inference-log-source");
        let from_ui = call_log
            .0
            .as_ref()
            .is_some_and(|log| source == Some(log.source_marker()));
        let request_id = header_get(&headers, "x-confidential-inference-request-id")
            .filter(|value| {
                from_ui && value.len() == 32 && value.bytes().all(|c| c.is_ascii_hexdigit())
            })
            .map(str::to_owned);
        // Only the two headers the proxy still reads are stripped; call grouping now
        // travels through in-memory send tokens instead of reserved headers.
        headers.retain(|(name, _)| {
            ![
                "x-confidential-inference-log-source",
                "x-confidential-inference-request-id",
            ]
            .iter()
            .any(|reserved| name.eq_ignore_ascii_case(reserved))
        });
        (from_ui, request_id)
    };
    let content_length: Option<usize> =
        header_get(&headers, "content-length").and_then(|v| v.trim().parse().ok());
    if is_supported_model_method(&method) && is_supported_model_path(&path) {
        let length_count = headers
            .iter()
            .filter(|(key, _)| key.eq_ignore_ascii_case("content-length"))
            .count();
        if content_length.is_none()
            || length_count != 1
            || header_get(&headers, "transfer-encoding").is_some()
        {
            diagnostics.increment_identity_rejected();
            return write_simple_response(&mut client, 400, "Bad Request").await;
        }
    }

    // 2. 读 body（按 Content-Length；缺失则取已读到的；超限时先丢弃声明长度——
    //    不建立 upstream，也避免关闭套接字时未读数据触发 RST 掩盖 413）
    let mut body: Vec<u8> = buf[body_off..].to_vec();
    if let Some(n) = content_length {
        if n > BODY_LIMIT {
            diagnostics.increment_payload_rejected();
            let mut remaining = n.saturating_sub(body.len());
            let mut discard = [0u8; 8192];
            while remaining > 0 {
                let take = remaining.min(discard.len());
                client.read_exact(&mut discard[..take]).await?;
                remaining -= take;
            }
            return write_simple_response(&mut client, 413, "Payload Too Large").await;
        }
        if body.len() < n {
            let mut tail = vec![0u8; n - body.len()];
            client.read_exact(&mut tail).await?;
            body.extend_from_slice(&tail);
        }
        body.truncate(n);
    }
    #[cfg(feature = "call-log")]
    let received_at = std::time::Instant::now();
    #[cfg(feature = "call-log")]
    let started_at_ms = wall_ms();

    // 3.1 direct capi model discovery exception：精确 GET /v1/models 不进入 tng。
    if is_exact_model_discovery(&method, &path) {
        return match target.models_origin.as_deref() {
            Some(origin) => {
                match direct_model_request(origin, &path, &headers, &target.models_ca_files).await {
                    Ok(response) => {
                        if (200..300).contains(&response.status) {
                            diagnostics.increment_discovery_success();
                        } else {
                            diagnostics.increment_discovery_failure();
                        }
                        write_direct_response(&mut client, response).await
                    }
                    Err(message) => {
                        diagnostics.increment_discovery_failure();
                        write_model_discovery_failure(&mut client, &format!("请求失败: {message}"))
                            .await
                    }
                }
            }
            None => {
                diagnostics.increment_discovery_failure();
                write_model_discovery_failure(
                    &mut client,
                    "当前 ingress 未提供有效的 capi 模型发现地址",
                )
                .await
            }
        };
    }

    // 3. pre-TNG 模型 path：只从 supported endpoint 的原始 body 语义决定 path。
    //    `x-model` 与模型身份解耦，不做读取、覆盖或删除决策。
    #[cfg(feature = "call-log")]
    let api_path = path.split('?').next().unwrap_or("").to_owned();
    let (model_override, parsed_object) = resolve_model_path_with_object(&method, &path, &body);
    let path = match model_override {
        // 路由集合是封闭的：只服务精确 `GET /v1/models` 与三类推理端点。
        // 其余请求在本地拒绝，不建立上游连接。
        ModelOverride::Unsupported => {
            diagnostics.increment_route_rejected();
            return write_route_rejected(&mut client).await;
        }
        ModelOverride::Invalid => {
            diagnostics.increment_identity_rejected();
            return write_simple_response(&mut client, 400, "Bad Request").await;
        }
        ModelOverride::Path(v) => {
            diagnostics.increment_identity_valid();
            v
        }
    };

    if let Some(object) = parsed_object.as_ref()
        && let Some(decision) = salt.current()
    {
        inject_cache_salt(&mut body, object, &decision);
    }

    #[cfg(feature = "call-log")]
    let mut call = if let (Some(log), Some(object)) = (call_log.0, parsed_object.as_ref()) {
        let model = object
            .get("model")
            .and_then(|v| v.as_str())
            .map(|v| v.chars().take(256).collect());
        let stream = object
            .get("stream")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let mut credentials = Vec::new();
        for key in ["authorization", "x-api-key"] {
            if let Some(value) = header_get(&headers, key) {
                credentials.push(value.to_string());
                if let Some((_, token)) = value.split_once(char::is_whitespace) {
                    credentials.push(token.trim().to_string());
                }
            }
        }
        let model = model.filter(|name: &String| {
            !credentials
                .iter()
                .any(|secret| !secret.is_empty() && name.contains(secret))
        });
        let start = CallStart {
            model,
            api_path,
            stream,
            started_at_ms,
        };
        tokio::task::spawn_blocking(move || {
            CallGuard::begin(log, start, from_ui, request_id, received_at)
        })
        .await
        .ok()
        .flatten()
    } else {
        None
    };
    #[cfg(not(feature = "call-log"))]
    let mut call: Option<CallGuard> = None;

    // 4. 剥离 hop-by-hop 头；对 upstream 设 Connection: close。
    //    Host 须为远端目标（mapping 的 out.host / http_proxy 的 domain）：tng 内部 ingress
    //    把命中本机监听（如 127.0.0.1:internal_port）的 Host 判为递归、回 400
    //    "recursion is detected"。故改用非本机远端地址；remote_host 缺省（http_proxy 未配
    //    domain 的退化情形）退回原内部地址。
    strip_hop_by_hop(&mut headers);
    let host_value = if target.remote_host.is_empty() {
        format!("127.0.0.1:{}", target.internal_port)
    } else {
        target.remote_host.clone()
    };
    set_header(&mut headers, "host", &host_value);
    set_header(&mut headers, "connection", "close");
    set_header(&mut headers, "content-length", &body.len().to_string());

    // 5. 转发到 upstream 127.0.0.1:<internal_port>
    let up = match tokio::time::timeout(
        timeouts.connect,
        TcpStream::connect(("127.0.0.1", target.internal_port)),
    )
    .await
    {
        Ok(Ok(stream)) => stream,
        Ok(Err(error)) => {
            diagnostics.increment_upstream_failure();
            if let Some(c) = call.as_mut() {
                c.fail(ForwardError::TngConnection);
            }
            return Err(error);
        }
        Err(_) => {
            diagnostics.increment_upstream_failure();
            if let Some(c) = call.as_mut() {
                c.fail(ForwardError::TngConnection);
            }
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "连接上游超时",
            ));
        }
    };
    let (mut up_rd, mut up_wr) = up.into_split();

    let fwd = build_request_bytes(&method, &path, &headers, &body);
    if let Err(error) = up_wr.write_all(&fwd).await {
        diagnostics.increment_upstream_failure();
        if let Some(c) = call.as_mut() {
            c.fail(ForwardError::TngConnection);
        }
        return Err(error);
    }
    if let Err(error) = up_wr.flush().await {
        diagnostics.increment_upstream_failure();
        if let Some(c) = call.as_mut() {
            c.fail(ForwardError::TngConnection);
        }
        return Err(error);
    }

    // 6. 原样回传：把 upstream 字节逐块透传给客户端，直到 upstream EOF（其对 upstream 发了
    //    Connection: close，响应完成后关闭）。逐块写出即流式——SSE 响应经此逐 token 到达客户端。
    let mut pipe = vec![0u8; 8192];
    let mut first_byte = true;
    loop {
        let read_timeout = if first_byte {
            timeouts.first_byte
        } else {
            timeouts.idle
        };
        let n = match tokio::time::timeout(read_timeout, up_rd.read(&mut pipe)).await {
            Ok(Ok(n)) => n,
            Ok(Err(error)) => {
                diagnostics.increment_upstream_failure();
                if let Some(c) = call.as_mut() {
                    c.fail(ForwardError::ResponseDelivery);
                }
                return Err(error);
            }
            Err(_) => {
                diagnostics.increment_upstream_failure();
                if let Some(c) = call.as_mut() {
                    c.fail(ForwardError::ResponseWait);
                }
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "读上游超时",
                ));
            }
        };
        if n == 0 {
            break;
        }
        first_byte = false;
        let framed_complete = call
            .as_mut()
            .is_some_and(|call| call.observe_response(&pipe[..n]));
        if let Err(error) = client.write_all(&pipe[..n]).await {
            if let Some(c) = call.as_mut() {
                c.fail(ForwardError::ResponseDelivery);
            }
            return Err(error);
        }
        if framed_complete && let Some(c) = call.as_mut() {
            c.complete();
        }
    }
    if let Err(error) = client.flush().await {
        if let Some(c) = call.as_mut() {
            c.fail(ForwardError::ResponseDelivery);
        }
        return Err(error);
    }
    if let Some(c) = call.as_mut() {
        c.complete();
    }
    Ok(())
}

/// 读到 `\r\n\r\n`。返回 `(已读全部字节, body 起始偏移)`；偏移之后为可能已读到的 body 字节。
/// EOF 前未见到 `\r\n\r\n` 返回 `None`。
async fn read_until_double_crlf(
    stream: &mut TcpStream,
) -> std::io::Result<Option<(Vec<u8>, usize)>> {
    let mut buf = Vec::new();
    loop {
        if buf.len() > BODY_LIMIT {
            return Err(std::io::Error::other("请求头过大"));
        }
        let mut tmp = [0u8; 4096];
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(idx) = find_double_crlf(&buf) {
            return Ok(Some((buf, idx + 4)));
        }
    }
}

fn find_double_crlf(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

/// 解析请求行 `(method, path)`。如 `POST /v1 HTTP/1.1` → `("POST","/v1")`。
fn parse_request_line(head: &str) -> Option<(String, String)> {
    let line = head.lines().next()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();
    Some((method, path))
}

type Headers = Vec<(String /*原始 key*/, String /*value*/)>;

fn parse_headers(head: &str) -> Headers {
    header_lines_after_request_line(head)
        .filter_map(|l| {
            let mut kv = l.splitn(2, ':');
            let k = kv.next()?.trim().to_string();
            if k.is_empty() {
                return None;
            }
            let v = kv.next().map(|x| x.trim().to_string()).unwrap_or_default();
            Some((k, v))
        })
        .collect()
}

fn header_lines_after_request_line(head: &str) -> impl Iterator<Item = &str> {
    let mut started = false;
    head.split('\n').filter_map(move |raw| {
        let l = raw.trim_end_matches('\r');
        if !started {
            started = true;
            return None;
        }
        if l.is_empty() {
            return None;
        }
        Some(l)
    })
}

fn header_get<'a>(h: &'a Headers, key: &str) -> Option<&'a str> {
    h.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_str())
}

fn set_header(h: &mut Headers, key: &str, value: &str) {
    let existing_key = h
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(k, _)| k.clone());
    h.retain(|(k, _)| !k.eq_ignore_ascii_case(key));
    let stored = existing_key.unwrap_or_else(|| key.to_string());
    h.push((stored, value.to_string()));
}

fn strip_hop_by_hop(h: &mut Headers) {
    h.retain(|(k, _)| {
        !matches!(
            k.to_ascii_lowercase().as_str(),
            "connection"
                | "keep-alive"
                | "proxy-authenticate"
                | "proxy-authorization"
                | "te"
                | "trailer"
                | "transfer-encoding"
                | "upgrade"
        )
    });
}

/// 支持模型 path 注入的 endpoint。只匹配去掉 query 后的完整请求 path——
/// `/v1/chat/completions/foo` 等非精确匹配不注入模型前缀；responseId
/// 寻址接口不纳入模型化请求，由上游/edge 的 fail-closed 行为处理。
fn is_supported_model_path(path_with_query: &str) -> bool {
    let path = path_with_query
        .split_once('?')
        .map(|(p, _)| p)
        .unwrap_or(path_with_query);
    matches!(
        path,
        "/v1/chat/completions" | "/v1/messages" | "/v1/responses"
    )
}

fn is_supported_model_method(method: &str) -> bool {
    method == "POST"
}

/// 上层 path 注入决定：supported endpoint 上的任何无效 model 语义都阻断；
/// 非 supported endpoint 保持原 path。
#[derive(Debug, PartialEq, Eq)]
enum ModelOverride {
    Unsupported,
    Invalid,
    Path(String),
}

/// `body.model` → pre-TNG path。supported endpoint 必须产出有效路径；其余路径
/// 不产生模型语义。
///
/// 仅供单测直接校验路径解析；生产路径用 [`resolve_model_path_with_object`] 复用同一次解析。
#[cfg(test)]
fn resolve_model_path(method: &str, path_with_query: &str, body: &[u8]) -> ModelOverride {
    resolve_model_path_with_object(method, path_with_query, body).0
}

/// 与 [`resolve_model_path`] 同源，但把解析出的顶层 object 一并返回，供缓存盐注入复用，
/// 避免对 body 重复解析。
fn resolve_model_path_with_object(
    method: &str,
    path_with_query: &str,
    body: &[u8],
) -> (ModelOverride, Option<serde_json::Value>) {
    if !is_supported_model_method(method) || !is_supported_model_path(path_with_query) {
        return (ModelOverride::Unsupported, None);
    }
    let object = match extract_body_object(body) {
        Some(v) => v,
        None => return (ModelOverride::Invalid, None),
    };
    // 顶层字符串 `model`，身份保持原样、不做 trim。
    let model = match object.get("model").and_then(|v| v.as_str()) {
        Some(model) if !model.is_empty() => model.to_string(),
        _ => return (ModelOverride::Invalid, None),
    };
    let (raw_path, query) = path_with_query
        .split_once('?')
        .unwrap_or((path_with_query, ""));
    let prefix = format!("/models/{}", encode_model_segment(&model));
    let path = if query.is_empty() {
        prefix + raw_path
    } else {
        prefix + raw_path + "?" + query
    };
    (ModelOverride::Path(path), Some(object))
}

/// 解析 UTF-8 JSON object；非 object 或非法 JSON 返回 None。
fn extract_body_object(body: &[u8]) -> Option<serde_json::Value> {
    let v: serde_json::Value = serde_json::from_slice(body).ok()?;
    v.is_object().then_some(v)
}

const CACHE_SALT_FIELD: &str = "cache_salt";

/// 按盐决定把 `cache_salt` 写进请求体顶层。
///
/// 只在顶层 JSON object 首个 `{` 之后插入一个成员；覆盖场景只替换已有成员的值。两种情况
/// 都不改动 body 其余字节、字段顺序、空白与转义。返回是否改写了 body。
fn inject_cache_salt(
    body: &mut Vec<u8>,
    object: &serde_json::Value,
    decision: &SaltDecision,
) -> bool {
    let encoded = match serde_json::to_string(&decision.value) {
        Ok(v) => v,
        Err(_) => return false,
    };
    if object.get(CACHE_SALT_FIELD).is_some() {
        if !decision.overwrite {
            return false;
        }
        let Some((start, end)) = find_top_level_member_value(body, CACHE_SALT_FIELD) else {
            return false; // 解析与扫描结果不一致时保守不改写
        };
        let mut rewritten = Vec::with_capacity(body.len());
        rewritten.extend_from_slice(&body[..start]);
        rewritten.extend_from_slice(encoded.as_bytes());
        rewritten.extend_from_slice(&body[end..]);
        *body = rewritten;
        true
    } else {
        let Some(open) = body.iter().position(|&b| b == b'{') else {
            return false;
        };
        let mut rewritten = Vec::with_capacity(body.len() + encoded.len() + 8);
        rewritten.extend_from_slice(&body[..=open]);
        rewritten.extend_from_slice(b"\"");
        rewritten.extend_from_slice(CACHE_SALT_FIELD.as_bytes());
        rewritten.extend_from_slice(b"\":");
        rewritten.extend_from_slice(encoded.as_bytes());
        rewritten.push(b',');
        rewritten.extend_from_slice(&body[open + 1..]);
        *body = rewritten;
        true
    }
}

/// 在顶层 object 中找到成员 `key` 值的字节范围 `[start, end)`；只扫描顶层深度，
/// 跳过字符串与嵌套结构。找不到返回 None。
fn find_top_level_member_value(body: &[u8], key: &str) -> Option<(usize, usize)> {
    let mut i = body.iter().position(|&b| b == b'{')? + 1;
    loop {
        skip_json_ws(body, &mut i);
        match body.get(i)? {
            b'}' => return None,
            b',' => i += 1,
            b'"' => {
                let key_start = i;
                let key_end = skip_json_string(body, i)?;
                let decoded: String = serde_json::from_slice(&body[key_start..key_end]).ok()?;
                let mut j = key_end;
                skip_json_ws(body, &mut j);
                if body.get(j) != Some(&b':') {
                    return None;
                }
                j += 1;
                skip_json_ws(body, &mut j);
                let value_end = skip_json_value(body, j)?;
                if decoded == key {
                    return Some((j, value_end));
                }
                i = value_end;
            }
            _ => return None,
        }
    }
}

fn skip_json_ws(body: &[u8], i: &mut usize) {
    while *i < body.len() && matches!(body[*i], b' ' | b'\t' | b'\r' | b'\n') {
        *i += 1;
    }
}

/// 跳过 JSON 字符串字面量，返回闭合引号之后的索引。
fn skip_json_string(body: &[u8], start: usize) -> Option<usize> {
    if body.get(start) != Some(&b'"') {
        return None;
    }
    let mut i = start + 1;
    while i < body.len() {
        match body[i] {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

/// 跳过任意 JSON 值，返回其后的索引。
fn skip_json_value(body: &[u8], start: usize) -> Option<usize> {
    match body.get(start)? {
        b'"' => skip_json_string(body, start),
        b'{' | b'[' => {
            let mut i = start;
            let mut depth = 0i32;
            while i < body.len() {
                match body[i] {
                    b'"' => i = skip_json_string(body, i)?,
                    b'{' | b'[' => {
                        depth += 1;
                        i += 1;
                    }
                    b'}' | b']' => {
                        depth -= 1;
                        i += 1;
                        if depth == 0 {
                            return Some(i);
                        }
                    }
                    _ => i += 1,
                }
            }
            None
        }
        _ => {
            let mut i = start;
            while i < body.len()
                && !matches!(body[i], b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n')
            {
                i += 1;
            }
            Some(i)
        }
    }
}

/// 模型名作为**单一路径 segment** 编码：只保留 RFC3986 unreserved
/// 字母数字与 `-._~`，其余 UTF-8 字节（含 `/`、`%`、空格、控制字符、多字节）转成 `%XX`。
fn encode_model_segment(model: &str) -> String {
    let mut encoded = String::new();
    for &b in model.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            encoded.push(b as char);
        } else {
            encoded.extend(format!("%{b:02X}").chars());
        }
    }
    encoded
}

/// 精确 `GET /v1/models` 判定：只匹配 query 之前的完整 path。
fn is_exact_model_discovery(method: &str, path_with_query: &str) -> bool {
    if method != "GET" {
        return false;
    }
    path_with_query
        .split_once('?')
        .map(|(p, _)| p)
        .unwrap_or(path_with_query)
        == "/v1/models"
}

/// 直连 capi 的模型发现响应。保留状态、安全可回传的响应头与响应体字节。
struct DirectModelResponse {
    status: u16,
    reason: &'static str,
    headers: HeaderMap,
    body: Vec<u8>,
}

fn is_model_request_header(key: &str) -> bool {
    !matches!(
        key.to_ascii_lowercase().as_str(),
        "connection"
            | "keep-alive"
            | "transfer-encoding"
            | "upgrade"
            | "proxy-authorization"
            | "host"
            | "content-length"
            | "x-model"
    )
}

async fn direct_model_request(
    origin: &str,
    path: &str,
    headers: &Headers,
    ca_files: &[String],
) -> Result<DirectModelResponse, String> {
    let url = reqwest::Url::parse(&format!("{origin}{path}"))
        .map_err(|e| format!("capi 模型发现地址无效: {e}"))?;
    let mut request_headers = HeaderMap::new();
    for (key, value) in headers {
        if !is_model_request_header(key) {
            continue;
        }
        let name = HeaderName::from_bytes(key.as_bytes())
            .map_err(|e| format!("模型发现请求头无效: {key} {e}"))?;
        let val =
            HeaderValue::from_str(value).map_err(|e| format!("模型发现请求头值无效: {key} {e}"))?;
        request_headers.insert(name, val);
    }
    let mut certificates = Vec::new();
    for path in ca_files {
        let pem = std::fs::read(path).map_err(|e| format!("读取模型发现 CA 失败: {path}: {e}"))?;
        let mut bundle = reqwest::Certificate::from_pem_bundle(&pem)
            .map_err(|e| format!("解析模型发现 CA 失败: {path}: {e}"))?;
        certificates.append(&mut bundle);
    }
    let builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none());
    // 绑定了入口 CA 时只信任这些 CA（与 `models_ca_files` 的「仅该 origin 的 CA」语义一致）。
    // 不能用 `tls_certs_merge`：它在 macOS 上走 Apple 平台验证器，集群自签入口证书常因
    // 有效期超过 Apple 的 825 天上限被判 `not standards compliant (-67901)`，导致模型发现
    // 必然失败；`tls_certs_only` 走 webpki 验证器，按给定 CA 正常建链。未绑定 CA 时保持
    // 平台默认根，行为不变。
    let builder = if certificates.is_empty() {
        builder
    } else {
        builder.tls_certs_only(certificates)
    };
    let client = builder
        .build()
        .map_err(|e| format!("构建模型发现客户端失败: {e}"))?;
    let response = client
        .get(url)
        .headers(request_headers)
        .send()
        .await
        .map_err(|e| format!("请求 capi 模型列表失败: {e}"))?;
    let status = response.status().as_u16();
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        502 => "Bad Gateway",
        _ => "",
    };
    let response_headers = response.headers().clone();
    let body = response
        .bytes()
        .await
        .map_err(|e| format!("读取 capi 模型列表响应失败: {e}"))?
        .to_vec();
    Ok(DirectModelResponse {
        status,
        reason,
        headers: response_headers,
        body,
    })
}

async fn write_model_discovery_failure(
    client: &mut TcpStream,
    message: &str,
) -> std::io::Result<()> {
    let body = format!("模型发现失败: {message}");
    let response = format!(
        "HTTP/1.1 502 Bad Gateway\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    client.write_all(response.as_bytes()).await?;
    client.flush().await
}

async fn write_direct_response(
    client: &mut TcpStream,
    response: DirectModelResponse,
) -> std::io::Result<()> {
    let reason = if response.reason.is_empty() {
        "Reason"
    } else {
        response.reason
    };
    let mut out = format!("HTTP/1.1 {} {}\r\n", response.status, reason);
    for (name, value) in response.headers.iter() {
        let lower = name.as_str().to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "transfer-encoding" | "connection" | "content-length"
        ) {
            continue;
        }
        if let Ok(value) = std::str::from_utf8(value.as_bytes()) {
            out.push_str(&format!("{}: {}\r\n", name.as_str(), value));
        }
    }
    out.push_str(&format!(
        "content-length: {}\r\nconnection: close\r\n\r\n",
        response.body.len()
    ));
    client.write_all(out.as_bytes()).await?;
    client.write_all(&response.body).await?;
    client.flush().await?;
    Ok(())
}

fn build_request_bytes(method: &str, path: &str, headers: &Headers, body: &[u8]) -> Vec<u8> {
    let mut s = format!("{method} {path} HTTP/1.1\r\n");
    for (k, v) in headers {
        s.push_str(&format!("{k}: {v}\r\n"));
    }
    s.push_str("\r\n");
    let mut out = s.into_bytes();
    out.extend_from_slice(body);
    out
}

/// 路由拒绝的固定说明：调用方据此判断该走哪个端点，不携带任何请求内容。
const ROUTE_REJECTED_BODY: &str = "this proxy only serves GET /v1/models and the inference endpoints POST /v1/chat/completions, POST /v1/messages, POST /v1/responses";

/// 本地拒绝非发现、非推理请求；不建立任何上游连接。
async fn write_route_rejected(client: &mut TcpStream) -> std::io::Result<()> {
    let body = ROUTE_REJECTED_BODY.as_bytes();
    let resp = format!(
        "HTTP/1.1 403 Forbidden\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    client.write_all(resp.as_bytes()).await?;
    client.write_all(body).await?;
    client.flush().await?;
    Ok(())
}

async fn write_simple_response(
    client: &mut TcpStream,
    status: u16,
    reason: &str,
) -> std::io::Result<()> {
    let body = reason.as_bytes();
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    client.write_all(resp.as_bytes()).await?;
    client.write_all(body).await?;
    client.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache_salt::{CacheSaltMode, CacheSaltPolicy};
    use std::sync::Arc;
    #[cfg(feature = "call-log")]
    use std::time::Instant;
    use tokio::sync::Mutex;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct MockReceived {
        method: String,
        path: String,
        headers: Headers,
        body: Vec<u8>,
    }

    #[cfg(feature = "call-log")]
    #[test]
    fn a_released_send_token_does_not_create_a_standalone_call() {
        let dir = tempfile::tempdir().unwrap();
        let log = CallLog::open(dir.path().join("calls.sqlite")).unwrap();
        let send = log.register_client_send().unwrap();
        let token = send.token().to_owned();
        drop(send);
        let call = CallStart {
            model: None,
            api_path: "/v1/chat/completions".into(),
            stream: true,
            started_at_ms: wall_ms(),
        };

        assert!(CallGuard::begin(log.clone(), call, true, Some(token), Instant::now()).is_none());
        assert_eq!(log.list(&Default::default()).unwrap().total, 0);
    }

    #[cfg(feature = "call-log")]
    #[test]
    fn retries_without_a_proxy_response_keep_the_round_end_time() {
        let dir = tempfile::tempdir().unwrap();
        let log = CallLog::open(dir.path().join("calls.sqlite")).unwrap();
        let group = crate::call_log::AgentCall::default();
        let first_send = log.register_agent_send(group.clone()).unwrap();
        let call = CallStart {
            model: None,
            api_path: "/v1/chat/completions".into(),
            stream: true,
            started_at_ms: wall_ms(),
        };
        let mut guard = CallGuard::begin(
            log.clone(),
            call,
            true,
            Some(first_send.token().to_owned()),
            Instant::now(),
        )
        .unwrap();
        // An SSE failure ends the Agent response even if the upstream keeps the connection open.
        assert!(guard.observe_response(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\ndata: {\"error\":{\"message\":\"service unavailable\"}}\n\n",
        ));
        guard.complete();

        let _retry = log.register_agent_send(group.clone()).unwrap();
        std::thread::sleep(Duration::from_millis(3));
        let before_end = wall_ms();
        group.end(&log, false);
        log.flush().unwrap();

        let row = log.get(&guard.id).unwrap().unwrap();
        assert_eq!(row.status, "failure");
        assert_eq!(row.http_status, Some(200));
        assert!(row.finished_at_ms.unwrap() >= before_end);
    }

    /// Bind before spawning so parallel tests cannot take the port before the mock starts.
    async fn start_mock_upstream(received: Arc<Mutex<Option<MockReceived>>>) -> u16 {
        let listener = TcpListener::bind((BIND_LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let (buf, body_off) = read_until_double_crlf(&mut s).await.unwrap().unwrap();
            let head = String::from_utf8_lossy(&buf[..body_off]);
            let (method, path) = parse_request_line(&head).unwrap();
            let body_recvd = buf[body_off..].to_vec();
            *received.lock().await = Some(MockReceived {
                method,
                path: path.clone(),
                headers: parse_headers(&head),
                body: body_recvd,
            });
            let body =
                r#"{"ok":true,"path":"PATH_PLACEHOLDER"}"#.replace("PATH_PLACEHOLDER", &path);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            s.write_all(resp.as_bytes()).await.unwrap();
            s.flush().await.unwrap();
        });
        port
    }

    async fn run_once_full(
        client_headers: &[(&str, &str)],
        body: Vec<u8>,
    ) -> (String, Option<MockReceived>) {
        run_once_at("POST", "/v1/chat/completions", client_headers, body).await
    }

    async fn run_once_at(
        method: &str,
        path: &str,
        client_headers: &[(&str, &str)],
        body: Vec<u8>,
    ) -> (String, Option<MockReceived>) {
        run_once_with_salt(no_salt(), method, path, client_headers, body).await
    }

    /// 用给定盐句柄跑一次请求，供盐开启/关闭的正反用例使用。
    async fn run_once_with_salt(
        salt: Arc<CacheSaltHandle>,
        method: &str,
        path: &str,
        client_headers: &[(&str, &str)],
        body: Vec<u8>,
    ) -> (String, Option<MockReceived>) {
        let received = Arc::new(Mutex::new(None));
        let up_port = start_mock_upstream(received.clone()).await;
        let handle = start_proxy(
            vec![ProxyRoute {
                out_host: BIND_LOCALHOST.to_string(),
                out_port: 0,
                internal_port: up_port,
                remote_host: "10.0.0.1".to_string(),
                models_origin: None,
                models_ca_files: Vec::new(),
            }],
            salt,
        )
        .await
        .unwrap();
        let out_port = handle.endpoints()[0].1;
        assert_ne!(out_port, 0, "the proxy should report its bound port");
        let resp = send_request_bytes(out_port, method, path, client_headers, body).await;
        handle.stop().await;
        let got = received.lock().await.clone();
        (resp, got)
    }

    /// 忽略盐的句柄：只用既有透传语义的测试，保持 body 逐字节断言。
    fn no_salt() -> Arc<CacheSaltHandle> {
        Arc::new(CacheSaltHandle::new(CacheSaltPolicy::ignore()))
    }

    /// 添加模式、盐值已知的句柄，用于验证注入行为。
    fn salt_on() -> Arc<CacheSaltHandle> {
        let handle = Arc::new(CacheSaltHandle::new(CacheSaltPolicy::default()));
        handle.set_value("salt-xyz".to_string());
        handle
    }

    /// 覆盖模式的句柄，用于验证替换请求已有盐。
    fn salt_overwrite() -> Arc<CacheSaltHandle> {
        let handle = Arc::new(CacheSaltHandle::new(CacheSaltPolicy {
            mode: CacheSaltMode::Overwrite,
            ..CacheSaltPolicy::default()
        }));
        handle.set_value("salt-xyz".to_string());
        handle
    }

    async fn send_request_bytes(
        out_port: u16,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Vec<u8>,
    ) -> String {
        let s = TcpStream::connect(("127.0.0.1", out_port)).await.unwrap();
        let req_head = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{out_port}\r\nContent-Length: {}\r\n",
            body.len()
        );
        let mut req = req_head.into_bytes();
        for (k, v) in headers {
            req.extend_from_slice(format!("{k}: {v}\r\n").as_bytes());
        }
        req.extend_from_slice(b"\r\n");
        req.extend_from_slice(&body);
        // fail-closed 响应可能在请求 body 写完前发出（尤其是超限时）。
        // 分离读写，模拟普通 HTTP client 可收到 early response 的行为。
        let (mut rd, mut wr) = s.into_split();
        let write_task = tokio::spawn(async move {
            wr.write_all(&req).await?;
            wr.flush().await?;
            Ok::<(), std::io::Error>(())
        });
        let mut out = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = tokio::time::timeout(Duration::from_secs(5), rd.read(&mut buf))
                .await
                .unwrap()
                .unwrap();
            if n == 0 {
                break;
            }
            out.extend_from_slice(&buf[..n]);
        }
        write_task.await.unwrap().unwrap();
        String::from_utf8_lossy(&out).to_string()
    }

    /// Local port probe: this crate must not depend on the configuration pipeline.
    fn unique_port() -> u16 {
        std::net::TcpListener::bind(("127.0.0.1", 0))
            .and_then(|listener| listener.local_addr())
            .map(|addr| addr.port())
            .expect("bind 127.0.0.1:0 to obtain a free port")
    }

    #[test]
    fn encode_model_segment_preserves_unreserved() {
        assert_eq!(encode_model_segment("model-a.b_c~1"), "model-a.b_c~1");
    }

    #[test]
    fn encode_model_segment_encodes_single_segment_characters_and_unicode() {
        assert_eq!(encode_model_segment("provider/model"), "provider%2Fmodel");
        assert_eq!(encode_model_segment("100%"), "100%25");
        assert_eq!(encode_model_segment("模型 A"), "%E6%A8%A1%E5%9E%8B%20A");
        assert_eq!(encode_model_segment("a\t?&"), "a%09%3F%26");
    }

    #[test]
    fn resolve_model_path_preserves_model_whitespace_and_query() {
        let got = resolve_model_path(
            "POST",
            "/v1/chat/completions?trace=1",
            br#"{"model":" model-a ","messages":[]}"#,
        );
        assert_eq!(
            got,
            ModelOverride::Path("/models/%20model-a%20/v1/chat/completions?trace=1".to_string(),)
        );
    }

    #[test]
    fn resolve_model_path_encodes_provider_slash() {
        let got = resolve_model_path("POST", "/v1/messages", br#"{"model":"provider/model"}"#);
        assert_eq!(
            got,
            ModelOverride::Path("/models/provider%2Fmodel/v1/messages".to_string())
        );
    }

    #[test]
    fn diagnostics_are_fixed_process_local_categories() {
        let diagnostics = ProxyDiagnostics::default();
        diagnostics.increment_identity_valid();
        diagnostics.increment_identity_rejected();
        diagnostics.increment_identity_rejected();
        diagnostics.increment_payload_rejected();
        diagnostics.increment_discovery_success();
        diagnostics.increment_discovery_failure();
        diagnostics.increment_route_rejected();
        diagnostics.increment_upstream_failure();
        let snapshot = diagnostics.snapshot(true);
        assert_eq!(
            snapshot,
            ProxyDiagnosticsSnapshot {
                proxy_running: true,
                identity_valid_total: 1,
                identity_rejected_total: 2,
                payload_rejected_total: 1,
                discovery_success_total: 1,
                discovery_failure_total: 1,
                route_rejected_total: 1,
                upstream_failure_total: 1,
            }
        );
    }

    #[test]
    fn resolve_model_path_rejects_model_semantics_without_forward() {
        for body in [
            b"{}".as_slice(),
            br#"{"model":""}"#,
            br#"{"model":1}"#,
            b"[1,2]",
            b"not-json",
            b"\xEF\xBB\xBF {\"model\":\"m\"}",
        ] {
            assert_eq!(
                resolve_model_path("POST", "/v1/chat/completions", body),
                ModelOverride::Invalid
            );
            assert_eq!(
                resolve_model_path("POST", "/v1/responses", body),
                ModelOverride::Invalid
            );
        }
        for target in [
            "/v1/completions",
            "/v1/chat/completions/extra",
            "/models/m/v1/messages",
        ] {
            assert_eq!(
                resolve_model_path("POST", target, br#"{"model":"m"}"#),
                ModelOverride::Unsupported
            );
        }
        assert_eq!(
            resolve_model_path("GET", "/v1/chat/completions", br#"{"model":"m"}"#),
            ModelOverride::Unsupported
        );
    }

    #[test]
    fn resolve_model_path_supports_responses_with_query() {
        let body = br#"{"model":"model-a","input":"ascii input"}"#;
        assert_eq!(
            resolve_model_path("POST", "/v1/responses?trace=1", body),
            ModelOverride::Path("/models/model-a/v1/responses?trace=1".to_string())
        );
    }

    #[test]
    fn resolve_model_path_excludes_responses_state_control_paths() {
        for (method, path) in [
            ("GET", "/v1/responses/resp-123"),
            ("POST", "/v1/responses/resp-123/cancel"),
            ("DELETE", "/v1/responses/resp-123"),
            ("POST", "/v1/responses/resp-123"),
        ] {
            assert_eq!(
                resolve_model_path(method, path, br#"{"model":"m"}"#),
                ModelOverride::Unsupported,
                "{method} {path}"
            );
        }
        assert_eq!(
            resolve_model_path("GET", "/v1/responses", br#"{"model":"m"}"#),
            ModelOverride::Unsupported
        );
    }

    async fn start_capi_mock(received: Arc<Mutex<Option<MockReceived>>>) -> u16 {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (buf, body_off) = read_until_double_crlf(&mut stream).await.unwrap().unwrap();
            let head = String::from_utf8_lossy(&buf[..body_off]);
            let (method, path) = parse_request_line(&head).unwrap();
            received.lock().await.replace(MockReceived {
                method,
                path: path.clone(),
                headers: parse_headers(&head),
                body: buf[body_off..].to_vec(),
            });
            let body = r#"{"object":"list","data":[{"id":"model-a"}]}"#.to_string();
            let response = format!(
                "HTTP/1.1 200 OK
Content-Type: application/json
Content-Length: {}
Connection: close

{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
            stream.flush().await.unwrap();
        });
        port
    }

    #[test]
    fn exact_model_discovery_match_and_non_match() {
        assert!(is_exact_model_discovery("GET", "/v1/models"));
        assert!(is_exact_model_discovery("GET", "/v1/models?trace=1"));
        assert!(!is_exact_model_discovery("GET", "/v1/models/other"));
        assert!(!is_exact_model_discovery("POST", "/v1/models"));
        assert!(!is_model_request_header("x-model"));
        assert!(is_model_request_header("Authorization"));
        assert!(is_model_request_header("x-api-key"));
    }

    #[tokio::test]
    async fn model_discovery_rejects_missing_bound_ca_before_request() {
        let missing = std::env::temp_dir().join(format!(
            "confidential-inference-missing-entry-ca-{}.pem",
            std::process::id()
        ));
        let result = direct_model_request(
            "https://127.0.0.1:1",
            "/v1/models",
            &Vec::new(),
            &[missing.to_string_lossy().into_owned()],
        )
        .await;
        let error = match result {
            Ok(_) => panic!("missing CA should fail before request"),
            Err(error) => error,
        };
        assert!(error.contains("读取模型发现 CA 失败"), "error={error}");
    }

    #[tokio::test]
    async fn model_discovery_does_not_follow_redirects() {
        let listener = TcpListener::bind((BIND_LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let _ = read_until_double_crlf(&mut stream).await.unwrap();
            stream
                .write_all(
                    b"HTTP/1.1 302 Found\r\nLocation: https://redirect.invalid/v1/models\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
        });
        let response = direct_model_request(
            &format!("http://{BIND_LOCALHOST}:{port}"),
            "/v1/models",
            &Vec::new(),
            &[],
        )
        .await
        .expect("redirect response should be returned without following it");
        assert_eq!(response.status, 302);
    }

    #[tokio::test]
    async fn non_exact_model_discovery_paths_are_rejected_locally() {
        for (method, path) in [
            ("POST", "/v1/models"),
            ("GET", "/v1/models/other"),
            ("GET", "/health"),
            ("POST", "/v1/responses/resp-123/cancel"),
        ] {
            let (response, received) = run_once_at(method, path, &[], vec![]).await;
            assert!(
                response.starts_with("HTTP/1.1 403"),
                "{method} {path} response={response}"
            );
            assert!(
                response.contains("only serves GET /v1/models"),
                "{method} {path} response={response}"
            );
            assert!(received.is_none(), "{method} {path} reached upstream");
        }
    }

    /// `cinfer-proxy` 复用同一份路由代码，且 `models_origin` 恒为 `None`。
    #[tokio::test]
    async fn cli_route_set_matches_spec() {
        let (discovery, upstream) = run_once_at("GET", "/v1/models", &[], Vec::new()).await;
        assert!(
            discovery.starts_with("HTTP/1.1 502"),
            "discovery={discovery}"
        );
        assert!(discovery.contains("模型发现失败"), "discovery={discovery}");
        assert!(upstream.is_none(), "discovery must not reach upstream");

        let (rejected, upstream) = run_once_at("GET", "/health", &[], Vec::new()).await;
        assert!(rejected.starts_with("HTTP/1.1 403"), "rejected={rejected}");
        assert!(upstream.is_none(), "rejected must not reach upstream");

        let (forwarded, upstream) = run_once_at(
            "POST",
            "/v1/chat/completions",
            &[],
            br#"{"model":"m"}"#.to_vec(),
        )
        .await;
        assert!(
            forwarded.starts_with("HTTP/1.1 200"),
            "forwarded={forwarded}"
        );
        assert_eq!(
            upstream.expect("upstream should receive").path,
            "/models/m/v1/chat/completions"
        );
    }

    /// GUI 自身的模型发现不经反代：没有代理流量时，发现计数必须保持为零。
    #[tokio::test]
    async fn no_proxy_traffic_keeps_discovery_counters_zero() {
        let received = Arc::new(Mutex::new(None));
        let up_port = start_mock_upstream(received).await;
        let handle = start_proxy(
            vec![ProxyRoute {
                out_host: BIND_LOCALHOST.to_string(),
                out_port: 0,
                internal_port: up_port,
                remote_host: "10.0.0.1".to_string(),
                models_origin: None,
                models_ca_files: Vec::new(),
            }],
            no_salt(),
        )
        .await
        .unwrap();
        let snapshot = handle.diagnostics();
        assert_eq!(snapshot.discovery_success_total, 0);
        assert_eq!(snapshot.discovery_failure_total, 0);
        assert_eq!(snapshot.route_rejected_total, 0);
        handle.stop().await;
    }

    #[tokio::test]
    async fn route_rejection_bumps_route_category_only() {
        let received = Arc::new(Mutex::new(None));
        let up_port = start_mock_upstream(received.clone()).await;
        let handle = start_proxy(
            vec![ProxyRoute {
                out_host: BIND_LOCALHOST.to_string(),
                out_port: 0,
                internal_port: up_port,
                remote_host: "10.0.0.1".to_string(),
                models_origin: None,
                models_ca_files: Vec::new(),
            }],
            no_salt(),
        )
        .await
        .unwrap();
        let out_port = handle.endpoints()[0].1;
        let response = send_request_bytes(out_port, "GET", "/health", &[], Vec::new()).await;
        assert!(response.starts_with("HTTP/1.1 403"), "response={response}");

        let snapshot = handle.diagnostics();
        assert_eq!(snapshot.route_rejected_total, 1);
        assert_eq!(snapshot.identity_valid_total, 0);
        assert_eq!(snapshot.identity_rejected_total, 0);
        assert_eq!(snapshot.payload_rejected_total, 0);
        assert_eq!(snapshot.discovery_success_total, 0);
        assert_eq!(snapshot.discovery_failure_total, 0);
        assert_eq!(snapshot.upstream_failure_total, 0);
        handle.stop().await;
    }

    #[tokio::test]
    async fn model_discovery_directly_reaches_capi_and_not_tng() {
        let received = Arc::new(Mutex::new(None));
        let capi_port = start_capi_mock(received.clone()).await;
        let handle = start_proxy(
            vec![ProxyRoute {
                out_host: BIND_LOCALHOST.to_string(),
                out_port: 0,
                internal_port: 1,
                remote_host: "10.0.0.1".to_string(),
                models_origin: Some(format!("http://127.0.0.1:{capi_port}")),
                models_ca_files: Vec::new(),
            }],
            no_salt(),
        )
        .await
        .unwrap();
        let response = send_request_bytes(
            handle.endpoints()[0].1,
            "GET",
            "/v1/models?trace=1",
            &[
                ("Authorization", "Bearer key"),
                ("x-api-key", "api-key"),
                ("x-model", "ignored-model"),
            ],
            vec![],
        )
        .await;
        assert!(response.starts_with("HTTP/1.1 200"), "response={response}");
        assert!(response.contains("model-a"));
        let got = received
            .lock()
            .await
            .clone()
            .expect("capi should receive request");
        assert_eq!(got.method, "GET");
        assert_eq!(got.path, "/v1/models?trace=1");
        assert!(
            got.headers
                .iter()
                .any(|(k, v)| k == "authorization" && v == "Bearer key")
        );
        assert!(
            got.headers
                .iter()
                .any(|(k, v)| k == "x-api-key" && v == "api-key")
        );
        assert!(
            !got.headers
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("x-model"))
        );
        assert_eq!(
            handle.diagnostics(),
            ProxyDiagnosticsSnapshot {
                proxy_running: true,
                identity_valid_total: 0,
                identity_rejected_total: 0,
                payload_rejected_total: 0,
                discovery_success_total: 1,
                discovery_failure_total: 0,
                route_rejected_total: 0,
                upstream_failure_total: 0,
            }
        );
    }

    #[tokio::test]
    async fn unreachable_models_origin_returns_explicit_failure() {
        let capi_port = unique_port();
        let handle = start_proxy(
            vec![ProxyRoute {
                out_host: BIND_LOCALHOST.to_string(),
                out_port: 0,
                internal_port: 1,
                remote_host: "10.0.0.1".to_string(),
                models_origin: Some(format!("http://127.0.0.1:{capi_port}")),
                models_ca_files: Vec::new(),
            }],
            no_salt(),
        )
        .await
        .unwrap();
        let out_port = handle.endpoints()[0].1;
        let response = send_request_bytes(out_port, "GET", "/v1/models", &[], vec![]).await;
        assert!(response.starts_with("HTTP/1.1 502"), "response={response}");
        assert!(
            response.contains("请求 capi 模型列表失败"),
            "response={response}"
        );
        assert_eq!(handle.diagnostics().discovery_failure_total, 1);
        handle.stop().await;
    }

    #[tokio::test]
    async fn model_discovery_without_origin_returns_explicit_failure() {
        let handle = start_proxy(
            vec![ProxyRoute {
                out_host: BIND_LOCALHOST.to_string(),
                out_port: 0,
                internal_port: 1,
                remote_host: "10.0.0.1".to_string(),
                models_origin: None,
                models_ca_files: Vec::new(),
            }],
            no_salt(),
        )
        .await
        .unwrap();
        let out_port = handle.endpoints()[0].1;
        let response = send_request_bytes(out_port, "GET", "/v1/models", &[], vec![]).await;
        assert!(response.starts_with("HTTP/1.1 502"), "response={response}");
        assert!(response.contains("当前 ingress 未提供有效的 capi 模型发现地址"));
        assert_eq!(handle.diagnostics().discovery_failure_total, 1);
        handle.stop().await;
    }
    #[tokio::test]
    async fn proxy_diagnostics_snapshot_classifies_exact_model_requests() {
        let received = Arc::new(Mutex::new(None));
        let up_port = start_mock_upstream(received.clone()).await;
        let handle = start_proxy(
            vec![ProxyRoute {
                out_host: BIND_LOCALHOST.to_string(),
                out_port: 0,
                internal_port: up_port,
                remote_host: "10.0.0.1".to_string(),
                models_origin: None,
                models_ca_files: Vec::new(),
            }],
            no_salt(),
        )
        .await
        .unwrap();
        let out_port = handle.endpoints()[0].1;

        // Supported endpoint with a whitespace model identity: percent-encode
        // it as one segment and keep the request body untouched.
        let response = send_request_bytes(
            out_port,
            "POST",
            "/v1/chat/completions",
            &[],
            br#"{"model":" model-a ","messages":[]}"#.to_vec(),
        )
        .await;
        assert!(response.starts_with("HTTP/1.1 200"), "response={response}");
        let got = received.lock().await.clone().expect("valid path forwarded");
        assert_eq!(got.path, "/models/%20model-a%20/v1/chat/completions");
        assert_eq!(got.body, br#"{"model":" model-a ","messages":[]}"#.to_vec());
        assert_eq!(
            handle.diagnostics(),
            ProxyDiagnosticsSnapshot {
                proxy_running: true,
                identity_valid_total: 1,
                identity_rejected_total: 0,
                payload_rejected_total: 0,
                discovery_success_total: 0,
                discovery_failure_total: 0,
                route_rejected_total: 0,
                upstream_failure_total: 0,
            }
        );

        let response = send_request_bytes(
            out_port,
            "POST",
            "/v1/chat/completions",
            &[],
            b"{}".to_vec(),
        )
        .await;
        assert!(response.starts_with("HTTP/1.1 400"), "response={response}");

        let response = send_request_bytes(
            out_port,
            "POST",
            "/v1/chat/completions",
            &[],
            vec![b' '; BODY_LIMIT + 1],
        )
        .await;
        assert!(response.starts_with("HTTP/1.1 413"), "response={response}");

        let snapshot = handle.diagnostics();
        assert_eq!(snapshot.identity_valid_total, 1);
        assert_eq!(snapshot.identity_rejected_total, 1);
        assert_eq!(snapshot.payload_rejected_total, 1);
        assert_eq!(snapshot.discovery_success_total, 0);
        assert_eq!(snapshot.discovery_failure_total, 0);
        assert_eq!(snapshot.upstream_failure_total, 0);
        handle.stop().await;
    }

    #[tokio::test]
    async fn upstream_connect_failure_bumps_upstream_category() {
        let internal_port = unique_port();
        let handle = start_proxy(
            vec![ProxyRoute {
                out_host: BIND_LOCALHOST.to_string(),
                out_port: 0,
                internal_port,
                remote_host: "10.0.0.1".to_string(),
                models_origin: None,
                models_ca_files: Vec::new(),
            }],
            no_salt(),
        )
        .await
        .unwrap();
        let response = send_request_bytes(
            handle.endpoints()[0].1,
            "POST",
            "/v1/chat/completions",
            &[],
            br#"{"model":"m"}"#.to_vec(),
        )
        .await;
        // Upstream failure may close before a complete response is readable.
        assert!(response.is_empty() || !response.starts_with("HTTP/1.1 2"));
        assert_eq!(handle.diagnostics().upstream_failure_total, 1);
        handle.stop().await;
    }

    #[tokio::test]
    async fn first_byte_silence_uses_first_byte_timeout_not_idle() {
        let listener = TcpListener::bind((BIND_LOCALHOST, 0)).await.unwrap();
        let upstream_port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let _ = read_until_double_crlf(&mut stream).await;
            // 首字节前的静默长于 idle，但短于 first_byte。
            tokio::time::sleep(Duration::from_millis(300)).await;
            let body = r#"{"ok":true}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes()).await;
            let _ = stream.flush().await;
        });
        let handle = start_proxy_with_timeouts(
            vec![ProxyRoute {
                out_host: BIND_LOCALHOST.to_string(),
                out_port: 0,
                internal_port: upstream_port,
                remote_host: "10.0.0.1".to_string(),
                models_origin: None,
                models_ca_files: Vec::new(),
            }],
            no_salt(),
            CallLogSink::none(),
            Timeouts {
                connect: Duration::from_secs(1),
                first_byte: Duration::from_secs(2),
                idle: Duration::from_millis(50),
            },
        )
        .await
        .unwrap();

        let response = send_request_bytes(
            handle.endpoints()[0].1,
            "POST",
            "/v1/chat/completions",
            &[],
            br#"{"model":"m"}"#.to_vec(),
        )
        .await;

        assert!(response.starts_with("HTTP/1.1 200"), "resp={response}");
        assert!(response.contains(r#""ok":true"#), "resp={response}");
        assert_eq!(handle.diagnostics().upstream_failure_total, 0);
        handle.stop().await;
    }

    #[tokio::test]
    async fn idle_silence_after_first_byte_times_out() {
        let listener = TcpListener::bind((BIND_LOCALHOST, 0)).await.unwrap();
        let upstream_port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let _ = read_until_double_crlf(&mut stream).await;
            // 先发响应头，再静默超过 idle。
            let _ = stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
                )
                .await;
            let _ = stream.flush().await;
            tokio::time::sleep(Duration::from_millis(300)).await;
            let _ = stream.write_all(b"0\r\n\r\n").await;
        });
        let handle = start_proxy_with_timeouts(
            vec![ProxyRoute {
                out_host: BIND_LOCALHOST.to_string(),
                out_port: 0,
                internal_port: upstream_port,
                remote_host: "10.0.0.1".to_string(),
                models_origin: None,
                models_ca_files: Vec::new(),
            }],
            no_salt(),
            CallLogSink::none(),
            Timeouts {
                connect: Duration::from_secs(1),
                first_byte: Duration::from_secs(2),
                idle: Duration::from_millis(50),
            },
        )
        .await
        .unwrap();

        let response = send_request_bytes(
            handle.endpoints()[0].1,
            "POST",
            "/v1/chat/completions",
            &[],
            br#"{"model":"m"}"#.to_vec(),
        )
        .await;

        assert!(response.starts_with("HTTP/1.1 200"), "resp={response}");
        assert_eq!(handle.diagnostics().upstream_failure_total, 1);
        handle.stop().await;
    }

    #[tokio::test]
    async fn connect_failure_returns_without_waiting_for_first_byte() {
        let internal_port = unique_port();
        let handle = start_proxy_with_timeouts(
            vec![ProxyRoute {
                out_host: BIND_LOCALHOST.to_string(),
                out_port: 0,
                internal_port,
                remote_host: "10.0.0.1".to_string(),
                models_origin: None,
                models_ca_files: Vec::new(),
            }],
            no_salt(),
            CallLogSink::none(),
            Timeouts {
                connect: Duration::from_millis(100),
                first_byte: Duration::from_secs(5),
                idle: Duration::from_secs(5),
            },
        )
        .await
        .unwrap();

        let started = std::time::Instant::now();
        let response = send_request_bytes(
            handle.endpoints()[0].1,
            "POST",
            "/v1/chat/completions",
            &[],
            br#"{"model":"m"}"#.to_vec(),
        )
        .await;

        assert!(
            started.elapsed() < Duration::from_secs(2),
            "connect failure should not wait for first-byte timeout"
        );
        assert!(response.is_empty() || !response.starts_with("HTTP/1.1 2"));
        assert_eq!(handle.diagnostics().upstream_failure_total, 1);
        handle.stop().await;
    }

    #[test]
    fn production_timeouts_tolerate_reasoning_silence_longer_than_one_minute() {
        assert!(FIRST_BYTE_TIMEOUT > Duration::from_secs(60));
        assert!(IDLE_TIMEOUT > Duration::from_secs(60));
        assert!(CONNECT_TIMEOUT <= Duration::from_secs(10));
    }

    #[tokio::test]
    async fn injects_model_path_and_preserves_query_body_credentials() {
        let json = br#"{"model":" model-a ", "messages":[]}"#;
        let (resp, got) = run_once_at(
            "POST",
            "/v1/chat/completions?trace=1",
            &[
                ("Authorization", "Bearer key"),
                ("x-api-key", "another-key"),
                ("Content-Type", "application/json"),
            ],
            json.to_vec(),
        )
        .await;
        assert!(resp.starts_with("HTTP/1.1 200"), "resp={resp}");
        assert!(resp.contains(r#""ok":true"#), "resp={resp}");
        let got = got.expect("upstream should receive request");
        assert_eq!(got.method, "POST");
        assert_eq!(
            got.path,
            "/models/%20model-a%20/v1/chat/completions?trace=1"
        );
        assert_eq!(got.body, json);
    }

    /// 直接反代客户端没有调试页功能开关参数：盐关闭时同一原始 body 两次调用必须字节一致，
    /// 也不得新增身份专用头。加盐是唯一允许的 body 增量，由注入测试另行覆盖。
    #[tokio::test]
    async fn direct_client_body_is_invariant_without_salt() {
        let raw_body =
            r#"{"model":"direct-model","messages":[{"role":"user","content":"直接客户端原文"}]}"#
                .as_bytes();
        let mut received_bodies = Vec::new();
        for _feature_state in ["disabled", "enabled"] {
            let (resp, got) =
                run_once_full(&[("Authorization", "Bearer direct-key")], raw_body.to_vec()).await;
            assert!(resp.starts_with("HTTP/1.1 200"), "resp={resp}");
            let got = got.expect("upstream should receive request");
            assert_eq!(got.path, "/models/direct-model/v1/chat/completions");
            assert!(
                !got.headers
                    .iter()
                    .any(|(key, _)| key.eq_ignore_ascii_case("x-confidential-inference-identity")),
                "直接反代请求不得新增身份专用头"
            );
            received_bodies.push(got.body);
        }
        assert_eq!(received_bodies, vec![raw_body.to_vec(), raw_body.to_vec()]);
    }

    #[tokio::test]
    async fn injects_anthropic_model_path_and_keeps_x_api_key() {
        let json = br#"{"model":"provider/model"}"#;
        let (resp, got) = run_once_at(
            "POST",
            "/v1/messages",
            &[("x-api-key", "another-key")],
            json.to_vec(),
        )
        .await;
        assert!(resp.starts_with("HTTP/1.1 200"), "resp={resp}");
        let got = got.unwrap();
        assert_eq!(got.path, "/models/provider%2Fmodel/v1/messages");
        assert_eq!(got.body, json);
    }

    #[tokio::test]
    async fn injects_responses_model_path_and_preserves_payload() {
        let json = br#"{"model":"model-a","input":"\u4f60\u597d"}"#;
        let (resp, got) = run_once_at(
            "POST",
            "/v1/responses?trace=1",
            &[
                ("Authorization", "Bearer key"),
                ("x-api-key", "another-key"),
                ("Content-Type", "application/json"),
            ],
            json.to_vec(),
        )
        .await;
        assert!(resp.starts_with("HTTP/1.1 200"), "resp={resp}");
        let got = got.expect("upstream should receive request");
        assert_eq!(got.method, "POST");
        assert_eq!(got.path, "/models/model-a/v1/responses?trace=1");
        assert_eq!(got.body, json);
        assert!(
            got.headers
                .iter()
                .any(|(k, _v)| k.eq_ignore_ascii_case("authorization"))
                && got
                    .headers
                    .iter()
                    .any(|(k, _v)| k.eq_ignore_ascii_case("x-api-key"))
        );
    }

    #[tokio::test]
    async fn client_x_model_does_not_affect_model_path() {
        let json = br#"{"model":"real-model","messages":[]}"#;
        let (resp, got) = run_once_full(
            &[
                ("Authorization", "Bearer key"),
                ("x-model", "spoof-by-client"),
            ],
            json.to_vec(),
        )
        .await;
        assert!(resp.starts_with("HTTP/1.1 200"), "resp={resp}");
        let got = got.unwrap();
        assert_eq!(got.path, "/models/real-model/v1/chat/completions");
        assert_eq!(got.body, json);
    }

    #[tokio::test]
    async fn unsupported_path_is_rejected_locally() {
        let (resp, got) = run_once_at(
            "POST",
            "/v1/completions",
            &[("Authorization", "Bearer key")],
            br#"{"model":"m"}"#.to_vec(),
        )
        .await;
        assert!(resp.starts_with("HTTP/1.1 403"), "resp={resp}");
        assert!(got.is_none(), "rejected request must not reach upstream");
    }

    #[tokio::test]
    async fn invalid_model_fails_closed_with_400() {
        for body in [
            b"{}".as_slice(),
            b"{\"messages\":[]}",
            b"{\"model\":1}",
            b"[1,2,3]",
            b"not-json",
            b"\xEF\xBB\xBF {\"model\":\"m\"}",
        ] {
            let (resp, got) = run_once_full(
                &[("Authorization", "Bearer key"), ("x-api-key", "key")],
                body.to_vec(),
            )
            .await;
            assert!(
                resp.starts_with("HTTP/1.1 400"),
                "body={:?} resp={resp}",
                body
            );
            assert!(got.is_none(), "invalid request must not reach upstream");
        }
    }

    #[tokio::test]
    async fn oversized_body_fails_closed_with_413() {
        let body = vec![b' '; BODY_LIMIT + 1];
        let (resp, got) = run_once_full(&[("Authorization", "Bearer key")], body).await;
        assert!(resp.starts_with("HTTP/1.1 413"), "resp={resp}");
        assert!(got.is_none());
    }

    #[tokio::test]
    async fn response_relayed_verbatim() {
        let (resp, _) = run_once_full(
            &[("Authorization", "Bearer key")],
            br#"{"model":"m","messages":[]}"#.to_vec(),
        )
        .await;
        assert!(resp.starts_with("HTTP/1.1 200"), "resp={resp}");
        assert!(resp.contains("Connection: close"));
        assert!(resp.contains(r#""ok":true"#), "resp={resp}");
    }

    #[test]
    fn inject_cache_salt_inserts_after_first_brace_preserving_other_bytes() {
        let body = br#"{  "model":"m", "messages":[{"role":"user","content":"x"}]  }"#;
        let object: serde_json::Value = serde_json::from_slice(body).unwrap();
        let decision = SaltDecision {
            value: "abc".to_string(),
            overwrite: false,
        };
        let mut out = body.to_vec();
        assert!(inject_cache_salt(&mut out, &object, &decision));
        assert_eq!(
            String::from_utf8(out).unwrap(),
            r#"{"cache_salt":"abc",  "model":"m", "messages":[{"role":"user","content":"x"}]  }"#
        );
    }

    #[test]
    fn inject_cache_salt_escapes_salt_value() {
        let body = br#"{"model":"m"}"#;
        let object: serde_json::Value = serde_json::from_slice(body).unwrap();
        let decision = SaltDecision {
            value: "a\"b\\c".to_string(),
            overwrite: false,
        };
        let mut out = body.to_vec();
        assert!(inject_cache_salt(&mut out, &object, &decision));
        assert_eq!(
            String::from_utf8(out).unwrap(),
            r#"{"cache_salt":"a\"b\\c","model":"m"}"#
        );
    }

    #[test]
    fn inject_skips_when_existing_and_not_overwriting() {
        let body = br#"{"cache_salt":"client","model":"m"}"#;
        let object: serde_json::Value = serde_json::from_slice(body).unwrap();
        let decision = SaltDecision {
            value: "server".to_string(),
            overwrite: false,
        };
        let mut out = body.to_vec();
        assert!(!inject_cache_salt(&mut out, &object, &decision));
        assert_eq!(out, body.to_vec());
    }

    #[test]
    fn inject_overwrites_existing_value_and_preserves_rest() {
        let body = br#"{"cache_salt":"client","model":"m", "messages":[]}"#;
        let object: serde_json::Value = serde_json::from_slice(body).unwrap();
        let decision = SaltDecision {
            value: "server".to_string(),
            overwrite: true,
        };
        let mut out = body.to_vec();
        assert!(inject_cache_salt(&mut out, &object, &decision));
        assert_eq!(
            String::from_utf8(out).unwrap(),
            r#"{"cache_salt":"server","model":"m", "messages":[]}"#
        );
    }

    #[test]
    fn find_top_level_member_value_ignores_nested_keys() {
        let body = br#"{"a":{"cache_salt":"nested"},"cache_salt":"top","b":[1,2]}"#;
        let (start, end) = find_top_level_member_value(body, "cache_salt").unwrap();
        assert_eq!(&body[start..end], br#""top""#);
    }

    #[tokio::test]
    async fn injects_cache_salt_on_all_three_endpoints() {
        for path in ["/v1/chat/completions", "/v1/messages", "/v1/responses"] {
            let body = br#"{"model":"model-a","messages":[]}"#.to_vec();
            let (resp, got) = run_once_with_salt(salt_on(), "POST", path, &[], body.clone()).await;
            assert!(resp.starts_with("HTTP/1.1 200"), "{path} resp={resp}");
            let got = got.expect("upstream should receive request");
            assert_eq!(got.path, format!("/models/model-a{path}"));
            let value: serde_json::Value = serde_json::from_slice(&got.body).unwrap();
            assert_eq!(
                value.get("cache_salt").and_then(|v| v.as_str()),
                Some("salt-xyz"),
                "{path}"
            );
            assert_eq!(value.get("model").and_then(|v| v.as_str()), Some("model-a"));
            assert!(
                !got.headers
                    .iter()
                    .any(|(k, _)| k.eq_ignore_ascii_case("cache_salt"))
            );
        }
    }

    #[tokio::test]
    async fn salt_ignore_mode_forwards_body_unchanged() {
        for body in [
            br#"{"model":"m","messages":[]}"#.to_vec(),
            br#"{"cache_salt":"client","model":"m"}"#.to_vec(),
        ] {
            let (resp, got) =
                run_once_with_salt(no_salt(), "POST", "/v1/chat/completions", &[], body.clone())
                    .await;
            assert!(resp.starts_with("HTTP/1.1 200"), "resp={resp}");
            assert_eq!(got.unwrap().body, body, "忽略模式既不读也不写盐");
        }
    }

    #[tokio::test]
    async fn salt_add_mode_keeps_client_salt() {
        let body = br#"{"cache_salt":"client","model":"m"}"#.to_vec();
        let (resp, got) =
            run_once_with_salt(salt_on(), "POST", "/v1/chat/completions", &[], body.clone()).await;
        assert!(resp.starts_with("HTTP/1.1 200"), "resp={resp}");
        assert_eq!(got.unwrap().body, body, "添加模式不动请求已有的盐");
    }

    #[tokio::test]
    async fn salt_overwrite_mode_replaces_client_salt() {
        let body = br#"{"cache_salt":"client","model":"m"}"#.to_vec();
        let (resp, got) =
            run_once_with_salt(salt_overwrite(), "POST", "/v1/chat/completions", &[], body).await;
        assert!(resp.starts_with("HTTP/1.1 200"), "resp={resp}");
        let got = got.unwrap();
        let value: serde_json::Value = serde_json::from_slice(&got.body).unwrap();
        assert_eq!(
            value.get("cache_salt").and_then(|v| v.as_str()),
            Some("salt-xyz"),
            "覆盖模式把已有盐换成当前盐"
        );
    }

    #[tokio::test]
    async fn unsupported_endpoint_is_rejected_locally() {
        let body = br#"{"model":"m"}"#.to_vec();
        let (resp, got) = run_once_with_salt(salt_on(), "POST", "/v1/completions", &[], body).await;
        assert!(resp.starts_with("HTTP/1.1 403"), "resp={resp}");
        assert!(got.is_none(), "rejected request must not reach upstream");
    }

    #[tokio::test]
    async fn invalid_model_still_fails_closed_with_400_when_salted() {
        let (resp, got) = run_once_with_salt(
            salt_on(),
            "POST",
            "/v1/chat/completions",
            &[],
            b"{}".to_vec(),
        )
        .await;
        assert!(resp.starts_with("HTTP/1.1 400"), "resp={resp}");
        assert!(got.is_none(), "invalid request must not reach upstream");
    }

    #[tokio::test]
    async fn oversized_body_still_fails_closed_with_413_when_salted() {
        let (resp, got) = run_once_with_salt(
            salt_on(),
            "POST",
            "/v1/chat/completions",
            &[],
            vec![b' '; BODY_LIMIT + 1],
        )
        .await;
        assert!(resp.starts_with("HTTP/1.1 413"), "resp={resp}");
        assert!(got.is_none());
    }

    #[tokio::test]
    async fn model_discovery_branch_unchanged_when_salted() {
        let (resp, got) = run_once_with_salt(salt_on(), "GET", "/v1/models", &[], Vec::new()).await;
        assert!(resp.starts_with("HTTP/1.1 502"), "resp={resp}");
        assert!(got.is_none());
    }

    #[tokio::test]
    async fn salt_never_appears_in_forwarded_headers() {
        let header_names = |h: &Headers| {
            h.iter()
                .map(|(k, _)| k.to_ascii_lowercase())
                .collect::<std::collections::BTreeSet<_>>()
        };
        let body = br#"{"model":"m","messages":[]}"#.to_vec();
        let (_resp, off) = run_once_with_salt(
            no_salt(),
            "POST",
            "/v1/chat/completions",
            &[("Authorization", "Bearer k")],
            body.clone(),
        )
        .await;
        let (_resp, on) = run_once_with_salt(
            salt_on(),
            "POST",
            "/v1/chat/completions",
            &[("Authorization", "Bearer k")],
            body,
        )
        .await;
        let off = off.unwrap();
        let on = on.unwrap();
        assert_eq!(header_names(&off.headers), header_names(&on.headers));
        assert!(
            !header_names(&on.headers)
                .iter()
                .any(|name| name == "cache_salt")
        );
    }

    #[tokio::test]
    async fn salted_request_keeps_fixed_diagnostics_categories() {
        let received = Arc::new(Mutex::new(None));
        let up_port = start_mock_upstream(received.clone()).await;
        let handle = start_proxy(
            vec![ProxyRoute {
                out_host: BIND_LOCALHOST.to_string(),
                out_port: 0,
                internal_port: up_port,
                remote_host: "10.0.0.1".to_string(),
                models_origin: None,
                models_ca_files: Vec::new(),
            }],
            salt_on(),
        )
        .await
        .unwrap();
        let resp = send_request_bytes(
            handle.endpoints()[0].1,
            "POST",
            "/v1/chat/completions",
            &[],
            br#"{"model":"m"}"#.to_vec(),
        )
        .await;
        assert!(resp.starts_with("HTTP/1.1 200"), "resp={resp}");
        assert_eq!(
            handle.diagnostics(),
            ProxyDiagnosticsSnapshot {
                proxy_running: true,
                identity_valid_total: 1,
                identity_rejected_total: 0,
                payload_rejected_total: 0,
                discovery_success_total: 0,
                discovery_failure_total: 0,
                route_rejected_total: 0,
                upstream_failure_total: 0,
            }
        );
        handle.stop().await;
    }

    #[tokio::test]
    async fn salt_policy_updates_apply_without_restart() {
        let listener = TcpListener::bind((BIND_LOCALHOST, 0)).await.unwrap();
        let up_port = listener.local_addr().unwrap().port();
        let received = Arc::new(Mutex::new(Vec::<MockReceived>::new()));
        {
            let received = received.clone();
            tokio::spawn(async move {
                for _ in 0..2 {
                    let (mut s, _) = listener.accept().await.unwrap();
                    let (buf, off) = read_until_double_crlf(&mut s).await.unwrap().unwrap();
                    let head = String::from_utf8_lossy(&buf[..off]);
                    let (method, path) = parse_request_line(&head).unwrap();
                    received.lock().await.push(MockReceived {
                        method,
                        path,
                        headers: parse_headers(&head),
                        body: buf[off..].to_vec(),
                    });
                    let body = "{}";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    s.write_all(resp.as_bytes()).await.unwrap();
                    s.flush().await.unwrap();
                }
            });
        }

        let salt = Arc::new(CacheSaltHandle::new(CacheSaltPolicy::default()));
        salt.set_value("first".to_string());
        let handle = start_proxy(
            vec![ProxyRoute {
                out_host: BIND_LOCALHOST.to_string(),
                out_port: 0,
                internal_port: up_port,
                remote_host: "10.0.0.1".to_string(),
                models_origin: None,
                models_ca_files: Vec::new(),
            }],
            salt.clone(),
        )
        .await
        .unwrap();
        let out_port = handle.endpoints()[0].1;

        let _ = send_request_bytes(
            out_port,
            "POST",
            "/v1/chat/completions",
            &[],
            br#"{"model":"m"}"#.to_vec(),
        )
        .await;
        // 运行中直接改盐值：下一个请求应立即用新盐，无需重启反代。
        salt.set_value("second".to_string());
        let _ = send_request_bytes(
            out_port,
            "POST",
            "/v1/chat/completions",
            &[],
            br#"{"model":"m"}"#.to_vec(),
        )
        .await;
        handle.stop().await;

        let got = received.lock().await;
        let first: serde_json::Value = serde_json::from_slice(&got[0].body).unwrap();
        let second: serde_json::Value = serde_json::from_slice(&got[1].body).unwrap();
        assert_eq!(
            first.get("cache_salt").and_then(|v| v.as_str()),
            Some("first")
        );
        assert_eq!(
            second.get("cache_salt").and_then(|v| v.as_str()),
            Some("second")
        );
    }
}
