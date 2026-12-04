//! Tauri 2 外壳：把 #[tauri::command] 接到 confidential-inference-core 的核心逻辑上。
//!
//! 主要命令：
//! - `launch_tng`：收口配置 → 注入（含 ingress 内部端口、剥离对外绑定）→ 写盘 → spawn
//!   `tng launch` → 起反代（按各 ingress 对外绑定）
//! - `stop_tng`：停 tng 子进程 + 停反代
//! - `proxy_endpoint`：暴露反代各 ingress 对外端点（供前端渲染 `API Base URL` 与推理目标）
//! - `get_status`：轮询控制面 `/livez|/readyz|/status/`
//! - `get_output`：取子进程 stdout/stderr 快照
//! - `send_inference_stream`：经反代对外端点发流式多轮推理（reasoning/content typed delta 经 Channel 推送；模型身份只按 `body.model` 经反代生成 path，`x-model` 不作为身份）
//! - `stop_inference_stream`：按请求 ID 取消进行中的推理流；成功停止返回 `stopped`，不是失败

mod certificates;

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex as StdMutex};

use serde_json::Value;
use tauri::ipc::Channel;
use tauri::utils::config::{AppDirectoriesOverride, AppDirectoryOverrides, Config};
use tauri::{AppHandle, Manager, State};
use tauri::{Builder, generate_context, generate_handler};
use tokio::sync::{Mutex, oneshot};

use confidential_inference_agent::runner::{AgentRunConfig, AgentRunRequest, EventSink};
use confidential_inference_agent::{
    AgentEffort, AgentMessage as AgentRunMessage, AgentRole, AgentToolCall, AgentToolCallFunction,
    AgentToolCallKind,
};
use confidential_inference_chat::{
    InferenceDelta, InferenceDeltaKind, InferenceEffort, InferenceEvent, InferenceMessage,
    InferenceRole, InferenceStreamOutcome,
    send_inference_stream_tracked as send_chat_inference_stream,
};
use confidential_inference_core::call_log::{
    AgentCall, CallFilter, CallLog, CallPage, CallRecord, ClientSend, CollectionStatus,
    DEFAULT_RETENTION_DAYS, PerformanceSummary, validate_retention_days,
};
use confidential_inference_core::certificates::CertificateStore;
use confidential_inference_core::config::apply_entry_cas;
use confidential_inference_core::entry_ca::{self, ImportedEntryCa};
use confidential_inference_core::proxy::start_proxy_with_log;
use confidential_inference_core::{
    CacheSaltHandle, CacheSaltMode, CacheSaltPolicy, ProxyDiagnostics, ProxyDiagnosticsSnapshot,
    ProxyHandle, StatusReport, TngSupervisor, fetch_status, pick_launch_ports, prepare_launch,
    sanitize_user_config_for_tng, write_runtime_config,
};

/// 控制端口（启动时注入）；状态轮询读取。
type PortCell = Arc<StdMutex<Option<u16>>>;

/// 一个反代对外端点。
#[derive(serde::Serialize, Clone)]
pub struct ProxyEndpoint {
    pub host: String,
    pub port: u16,
}

/// 反代各 ingress 对外端点（按 `add_ingress` 顺序）。
pub type ProxyEndpoints = Vec<ProxyEndpoint>;

#[derive(Clone)]
pub struct AppState {
    supervisor: Arc<Mutex<TngSupervisor>>,
    port: PortCell,
    /// 反代句柄 + 对外端点。`None` = 未启动（tng 与反代互绑生命周期）。
    proxy: Arc<Mutex<Option<(ProxyHandle, ProxyEndpoints)>>>,
    /// 进行中推理请求的取消注册表；仅存在于 GUI 进程内存，不落盘。
    inference_cancellations: InferenceCancellationCell,
    /// 反代缓存盐策略；改动即时作用于当前反代，不落 tng 配置。
    salt: Arc<CacheSaltHandle>,
    /// Local call log; failure must not block the inference proxy.
    call_log: Result<CallLog, String>,
}

/// 推理请求 ID -> 取消信号。`oneshot::Sender` 与 send 命令同生命周期；send 命令
/// 被 stop 发送信号或正常/失败返回时移除。
type InferenceCancellationCell = Arc<StdMutex<HashMap<String, oneshot::Sender<()>>>>;

/// 注册一个推理请求的取消通道。重复请求 ID 直接拒绝，避免同 ID 命令互相覆盖。
fn register_inference_cancellation(
    cell: &InferenceCancellationCell,
    request_id: &str,
) -> Result<oneshot::Receiver<()>, String> {
    let mut registry = cell
        .lock()
        .map_err(|_| "推理取消注册表已锁定".to_string())?;
    if registry.contains_key(request_id) {
        return Err(format!("推理请求 ID 已存在: {request_id}"));
    }
    let (sender, receiver) = oneshot::channel();
    registry.insert(request_id.to_string(), sender);
    Ok(receiver)
}

/// 从注册表移除请求。返回 false 表示请求已由另一路径清理（幂等清理）。
fn remove_inference_cancellation(cell: &InferenceCancellationCell, request_id: &str) -> bool {
    cell.lock()
        .map(|mut registry| registry.remove(request_id).is_some())
        .unwrap_or(false)
}

/// 停止指定推理请求。返回 false 表示请求已不存在（已完成/已停止/已失败或未注册）。
fn cancel_inference_request(cell: &InferenceCancellationCell, request_id: &str) -> bool {
    let Some(sender) = cell
        .lock()
        .ok()
        .and_then(|mut registry| registry.remove(request_id))
    else {
        return false;
    };
    sender.send(()).is_ok()
}

/// 让推理 future 与取消信号竞争。主动停止时先登记取消，再结束推理 future 并关闭连接。
async fn race_inference_stream_with_cancellation<F>(
    mut cancellation: oneshot::Receiver<()>,
    inference: F,
    tracking: Option<ClientSend>,
) -> Result<InferenceStreamOutcome, String>
where
    F: Future<Output = Result<InferenceStreamOutcome, String>>,
{
    tokio::pin!(inference);
    tokio::select! {
        outcome = &mut inference => outcome,
        Ok(()) = &mut cancellation => {
            if let Some(send) = tracking {
                send.cancel().await;
            }
            Ok(InferenceStreamOutcome::Stopped)
        }
    }
}

/// 客户端信息：版本取自编译期 `CARGO_PKG_VERSION`、操作系统取自编译期平台常量
/// （`std::env::consts::OS` 经友好名映射）。供设置页"客户端信息"展示，不写死。
#[derive(serde::Serialize)]
pub struct AppInfo {
    version: String,
    os: String,
}

#[tauri::command]
fn app_info() -> AppInfo {
    let os = match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        "linux" => "Linux",
        other => other,
    };
    AppInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        os: os.to_string(),
    }
}

fn configure_app_data_directory(config: &mut Config) {
    if config.identifier == "com.confidential-inference.client"
        && config.app.app_directories_override.is_none()
    {
        config.app.app_directories_override =
            Some(AppDirectoriesOverride::Directories(AppDirectoryOverrides {
                data: Some("$DATA/confidential-inference-client".into()),
                ..Default::default()
            }));
    }
}

#[tauri::command]
async fn open_data_directory(app: AppHandle) -> Result<(), String> {
    let path = app
        .path()
        .app_data_dir()
        .map_err(|error| format!("无法确定数据目录（{error}）"))?;
    tauri::async_runtime::spawn_blocking(move || {
        std::fs::create_dir_all(&path).map_err(|error| format!("无法创建数据目录（{error}）"))?;
        let program = match std::env::consts::OS {
            "macos" => "/usr/bin/open",
            "windows" => "explorer.exe",
            _ => "xdg-open",
        };
        let mut command = std::process::Command::new(program);
        command.arg(&path);
        let launch_error = |error| format!("无法启动文件管理器（{error}）");
        #[cfg(target_os = "windows")]
        command.spawn().map_err(launch_error)?;
        #[cfg(not(target_os = "windows"))]
        {
            let status = command.status().map_err(launch_error)?;
            if !status.success() {
                return Err(format!("文件管理器退出（{status}）"));
            }
        }
        Ok(())
    })
    .await
    .map_err(|error| format!("打开数据目录任务已中断（{error}）"))?
}

/// 启动/重启 tng：收口配置 → 注入（control_interface.restful + 各 ingress 内部端口、
/// 剥离对外绑定）→ 写 tng-runtime.json → spawn `tng launch` → 按各 ingress 对外绑定起
/// 反代。反代起失败则停 tng（不留 tng 在跑却无对外入口的状态）。返回新子进程 pid。
#[tauri::command]
async fn launch_tng(
    app: AppHandle,
    state: State<'_, AppState>,
    config_json: String,
    rvs_url: String,
) -> Result<u32, String> {
    // 1. 批探测一次取齐「管控端口 + 各 ingress 内部端口」并先验避让对外端口（不对用户暴露）
    let (ctrl, internal_ports) = pick_launch_ports(&config_json).map_err(|e| e.to_string())?;
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("取 app_data_dir 失败: {e}"))?;
    let mut validated = sanitize_user_config_for_tng(&config_json).map_err(|e| e.to_string())?;
    apply_entry_cas(&mut validated, &dir).map_err(|e| e.to_string())?;

    // 2. 注入 control_interface.restful + 每条 ingress 内部端口/host=回环（覆盖用户）、
    //    剥离"反代对外绑定"字段不进 tng 配置，并取反代路由（带对外绑定 + 内部端口）与
    //    RA 判定（任一 ingress 开远程证明即须 RA 版二进制）
    let (prepared, routes, ra_required) =
        prepare_launch(&validated.to_string(), ctrl, &internal_ports).map_err(|e| e.to_string())?;
    let evidence_ca = if ra_required {
        let store = CertificateStore::new(&dir);
        tokio::task::spawn_blocking(move || store.original_path())
            .await
            .map_err(|e| format!("无法读取外部 CFCA: {e}"))?
            .map_err(|e| format!("外部 CFCA 不可用: {e}"))?
    } else {
        None
    };

    // 3. 写盘和启动使用同一份配置。锁序：supervisor 先、proxy 后。
    let mut sup = state.supervisor.lock().await;
    ra_launch_precheck(ra_required, sup.ra_bin())?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建数据目录失败: {e}"))?;
    let runtime =
        write_runtime_config(&dir, &prepared).map_err(|e| format!("写 runtime 配置失败: {e}"))?;

    // 4. 先停上一会话残留的反代（若有）

    {
        let mut pguard = state.proxy.lock().await;
        if let Some((old, _)) = pguard.take() {
            old.stop().await;
        }
    }
    *state.port.lock().unwrap() = None;

    // 5. spawn tng（不传 --log-file，tng 日志走 stdout 由 GUI 捕获展示）；supervisor 内
    //    会再次按判定选 bin（RA 开而 RA 版缺失时报错不回退，与预检文案一致）。
    let pid = sup
        .launch(
            &runtime,
            ra_required,
            Some(&rvs_url),
            evidence_ca.as_deref(),
        )
        .await
        .map_err(|e| format!("启动 tng 失败: {e}"))?;
    if evidence_ca.is_some() {
        sup.wait_for_ready(ctrl)
            .await
            .map_err(|e| format!("启动 TNG 失败: {e}"))?;
    }

    // 6. 起反代：按各 ingress 对外绑定绑 (out_host,out_port)、转发其内部 ingress 端口。
    //    任一绑定失败即整批失败（fail-fast）→ 停 tng 并报错（不留 tng 在跑却缺对外入口）。
    let handle = match start_proxy_with_log(
        routes,
        state.salt.clone(),
        state.call_log.as_ref().ok().cloned(),
    )
    .await
    {
        Ok(h) => h,
        Err(e) => {
            if let Err(stop) = sup.kill_current().await {
                return Err(format!("启动反代失败: {e}\n停止 TNG 失败: {stop}"));
            }
            return Err(format!("启动反代失败: {e}"));
        }
    };
    let endpoints: ProxyEndpoints = handle
        .endpoints()
        .into_iter()
        .map(|(h, p)| ProxyEndpoint { host: h, port: p })
        .collect();
    {
        let mut pguard = state.proxy.lock().await;
        *pguard = Some((handle, endpoints));
    }

    *state.port.lock().unwrap() = Some(ctrl);
    Ok(pid)
}

/// Local call metadata never includes request/response bodies or credentials.
#[tauri::command]
async fn list_calls(state: State<'_, AppState>, filter: CallFilter) -> Result<CallPage, String> {
    let log = state.call_log.clone()?;
    tokio::task::spawn_blocking(move || log.list(&filter))
        .await
        .map_err(|e| format!("查询调用日志失败: {e}"))?
}

#[tauri::command]
async fn list_call_models(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let log = state.call_log.clone()?;
    tokio::task::spawn_blocking(move || log.list_models())
        .await
        .map_err(|e| format!("查询历史模型失败: {e}"))?
}

#[tauri::command]
async fn get_call_performance(
    state: State<'_, AppState>,
    filter: CallFilter,
    bucket_ms: i64,
) -> Result<PerformanceSummary, String> {
    let log = state.call_log.clone()?;
    tokio::task::spawn_blocking(move || log.performance(&filter, bucket_ms))
        .await
        .map_err(|e| format!("查询性能统计失败: {e}"))?
}

#[tauri::command]
async fn get_call(state: State<'_, AppState>, id: String) -> Result<Option<CallRecord>, String> {
    let log = state.call_log.clone()?;
    tokio::task::spawn_blocking(move || log.get(&id))
        .await
        .map_err(|e| format!("查询调用详情失败: {e}"))?
}

#[tauri::command]
fn get_call_collection_status(state: State<'_, AppState>) -> Result<CollectionStatus, String> {
    Ok(state.call_log.as_ref().map_err(Clone::clone)?.status())
}

/// 尽力等待已入队的日志写入；失败不阻止应用关闭。
#[tauri::command]
async fn flush_call_log(state: State<'_, AppState>) -> Result<(), String> {
    let log = state.call_log.clone()?;
    tokio::task::spawn_blocking(move || log.flush())
        .await
        .map_err(|e| format!("等待调用日志写入失败: {e}"))?
}

/// 停止当前 tng 子进程及其反代。
#[tauri::command]
async fn stop_tng(state: State<'_, AppState>) -> Result<(), String> {
    let mut sup = state.supervisor.lock().await;
    let mut pguard = state.proxy.lock().await;
    if let Some((handle, _)) = pguard.take() {
        handle.stop().await;
    }
    sup.kill_current()
        .await
        .map_err(|error| format!("停止 TNG 失败: {error}"))?;
    *state.port.lock().unwrap() = None;
    Ok(())
}

/// 更新反代缓存盐策略（模式、定时刷新开关与周期、定量刷新开关与阈值）。改动即时作用于
/// 当前运行的反代，不触发 TNG 配置 dirty、不写盘、不重启 tng；当前盐值不受影响，只把定时
/// 基线与定量计数重置。两个数值按字符串接收并在核心侧规整。
#[tauri::command]
fn configure_cache_salt(
    state: State<'_, AppState>,
    mode: String,
    timer_enabled: bool,
    refresh_minutes: String,
    count_enabled: bool,
    count_threshold: String,
) -> Result<(), String> {
    state.salt.update(cache_salt_policy(
        &mode,
        timer_enabled,
        &refresh_minutes,
        count_enabled,
        &count_threshold,
    ));
    Ok(())
}

/// 直接改盐值：把当前使用的盐换成给定值，并重置定时基线与定量计数。前端提交输入框内容与
/// “生成随机值”都走这里。
#[tauri::command]
fn set_cache_salt_value(state: State<'_, AppState>, value: String) -> Result<(), String> {
    state.salt.set_value(value);
    Ok(())
}

/// 当前实际使用的盐值；忽略模式返回 `None`。只读，不轮换也不推进定量计数。
#[tauri::command]
fn current_cache_salt(state: State<'_, AppState>) -> Result<Option<String>, String> {
    Ok(state.salt.peek_current())
}

/// 由前端输入构造盐策略；模式与两个数值的非法输入都在核心侧规整为默认值。
/// 命令与单测共用这一处，保证测的就是线上路径。
fn cache_salt_policy(
    mode: &str,
    timer_enabled: bool,
    refresh_minutes: &str,
    count_enabled: bool,
    count_threshold: &str,
) -> CacheSaltPolicy {
    CacheSaltPolicy::from_inputs(
        CacheSaltMode::parse(mode),
        timer_enabled,
        refresh_minutes,
        count_enabled,
        count_threshold,
    )
}

/// 反代对外端点（按 `add_ingress` 顺序）。未启动返回空。
#[tauri::command]
async fn proxy_endpoint(state: State<'_, AppState>) -> Result<ProxyEndpoints, String> {
    let pguard = state.proxy.lock().await;
    Ok(pguard
        .as_ref()
        .map(|(_, eps)| eps.clone())
        .unwrap_or_default())
}

/// 当前反代会话本地诊断快照。未启动时返回保守零值，不读取外部服务。
#[tauri::command]
async fn proxy_diagnostics(state: State<'_, AppState>) -> Result<ProxyDiagnosticsSnapshot, String> {
    let pguard = state.proxy.lock().await;
    Ok(pguard
        .as_ref()
        .map(|(handle, _)| handle.diagnostics())
        .unwrap_or_else(|| ProxyDiagnostics::conservative_snapshot(false)))
}

/// 轮询状态。尚未启动 tng 时返回不可达报告（前端显示红灯）。
#[tauri::command]
async fn get_status(state: State<'_, AppState>) -> Result<Value, String> {
    let port = *state.port.lock().unwrap();
    let report = match port {
        Some(p) => fetch_status(p).await,
        None => StatusReport {
            reachable: false,
            livez_ok: false,
            ready: false,
            status_json: Value::Null,
            ingress_ids: serde_json::json!([]),
            ingress_keys: Value::Null,
            ingress_keys_error: None,
            process_error: None,
            error: Some("尚未启动 tng".to_string()),
        },
    };
    serde_json::to_value(report).map_err(|e| e.to_string())
}

/// 取子进程输出快照（stdout/stderr，旧→新）。
#[tauri::command]
async fn get_output(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let sup = state.supervisor.lock().await;
    Ok(sup.log_snapshot())
}

/// 把进程日志快照按原始顺序连接，不追加展示型占位文本。
fn format_process_log_lines(lines: &[String]) -> String {
    lines.join("\n")
}

/// 导出当前 TNG 子进程日志快照到用户所选路径。
#[tauri::command]
async fn export_tng_log(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let lines = {
        let sup = state.supervisor.lock().await;
        sup.log_snapshot()
    };
    std::fs::write(&path, format_process_log_lines(&lines))
        .map_err(|e| format!("写入日志失败 {path}: {e}"))
}

/// 独立设置缓存文件名（不与 runtime 配置混用）。
const SETTINGS_CACHE_FILE: &str = "settings-cache.json";
const LEGACY_CALL_LOG_RETENTION_DAYS_KEY: &str = "callLogRetentionDays";
const LEGACY_CALL_LOG_CLEANUP_ENABLED_KEY: &str = "callLogCleanupEnabled";
static SETTINGS_CACHE_WRITE_LOCK: StdMutex<()> = StdMutex::new(());

/// 校验设置缓存信封，但不解析业务字段或凭据。
fn validate_settings_cache_payload(payload: &Value) -> Result<(), &'static str> {
    if !payload.is_object() {
        return Err("设置缓存顶层须为 JSON object");
    }
    if payload.get("schemaVersion").and_then(Value::as_i64) != Some(1) {
        return Err("设置缓存 schemaVersion 须为 1");
    }
    Ok(())
}

/// 读取独立设置缓存；缺失、不可读或 JSON 损坏时返回空 object，
/// schema 校验由前端设置缓存模块继续处理。
fn read_settings_cache_file(dir: &std::path::Path) -> Value {
    let contents = std::fs::read_to_string(dir.join(SETTINGS_CACHE_FILE));
    match contents {
        Ok(contents) => serde_json::from_str(&contents).unwrap_or(serde_json::json!({})),
        Err(_) => serde_json::json!({}),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct CallLogCleanupSettings {
    enabled: bool,
    retention_days: u32,
}

impl CallLogCleanupSettings {
    fn active_retention_days(self) -> Option<u32> {
        self.enabled.then_some(self.retention_days)
    }

    fn from_cache(payload: &Value) -> Self {
        let cleanup = &payload["client"]["callLog"]["cleanup"];
        let enabled = cleanup["enabled"]
            .as_bool()
            .or_else(|| payload[LEGACY_CALL_LOG_CLEANUP_ENABLED_KEY].as_bool())
            .unwrap_or(true);
        let valid_days = |value: &Value| {
            value
                .as_u64()
                .and_then(|days| u32::try_from(days).ok())
                .filter(|&days| validate_retention_days(days).is_ok())
        };
        let retention_days = valid_days(&cleanup["retentionDays"])
            .or_else(|| valid_days(&payload[LEGACY_CALL_LOG_RETENTION_DAYS_KEY]))
            .unwrap_or(DEFAULT_RETENTION_DAYS);
        Self {
            enabled,
            retention_days,
        }
    }

    fn write_to_cache(self, payload: &mut Value) {
        let client = settings_section(payload, "client");
        let call_log = settings_section(client, "callLog");
        let cleanup = settings_section(call_log, "cleanup");
        cleanup["enabled"] = self.enabled.into();
        cleanup["retentionDays"] = self.retention_days.into();

        let root = payload.as_object_mut().expect("validated settings cache");
        root.remove(LEGACY_CALL_LOG_CLEANUP_ENABLED_KEY);
        root.remove(LEGACY_CALL_LOG_RETENTION_DAYS_KEY);
    }
}

fn settings_section<'a>(parent: &'a mut Value, key: &str) -> &'a mut Value {
    let section = &mut parent[key];
    if !section.is_object() {
        *section = serde_json::json!({});
    }
    section
}

fn read_valid_settings_cache(dir: &std::path::Path) -> Value {
    let payload = read_settings_cache_file(dir);
    if validate_settings_cache_payload(&payload).is_ok() {
        payload
    } else {
        serde_json::json!({ "schemaVersion": 1 })
    }
}

fn read_call_log_cleanup_settings(dir: &std::path::Path) -> CallLogCleanupSettings {
    CallLogCleanupSettings::from_cache(&read_valid_settings_cache(dir))
}

fn persist_call_log_cleanup_settings(
    dir: &std::path::Path,
    settings: CallLogCleanupSettings,
) -> Result<(), String> {
    validate_retention_days(settings.retention_days)?;
    let mut payload = read_valid_settings_cache(dir);
    settings.write_to_cache(&mut payload);
    write_settings_cache_file(dir, &payload)
}

/// 正常退出更新 TNG 设置，并保留同一文件中的客户端设置。
fn write_settings_cache_snapshot(dir: &std::path::Path, mut snapshot: Value) -> Result<(), String> {
    validate_settings_cache_payload(&snapshot).map_err(str::to_string)?;
    let _guard = SETTINGS_CACHE_WRITE_LOCK
        .lock()
        .map_err(|_| "设置缓存写入锁不可用".to_string())?;
    let mut payload = read_valid_settings_cache(dir);
    if let Some(tng) = snapshot.as_object_mut().and_then(|root| root.remove("tng")) {
        payload["tng"] = tng;
    }
    CallLogCleanupSettings::from_cache(&payload).write_to_cache(&mut payload);
    write_settings_cache_file(dir, &payload)
}

/// 原子替换版本化的设置缓存。
fn write_settings_cache_file(dir: &std::path::Path, payload: &Value) -> Result<(), String> {
    validate_settings_cache_payload(payload).map_err(|message| message.to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| format!("写入设置缓存失败: {e}"))?;

    let path = dir.join(SETTINGS_CACHE_FILE);
    let temp = dir.join(format!("{SETTINGS_CACHE_FILE}.tmp"));
    let mut file = std::fs::File::create(&temp).map_err(|e| format!("写入设置缓存失败: {e}"))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("写入设置缓存失败: {e}"))?;
    }

    serde_json::to_writer_pretty(&mut file, payload)
        .map_err(|e| format!("写入设置缓存失败: {e}"))?;
    file.sync_all()
        .map_err(|e| format!("写入设置缓存失败: {e}"))?;
    drop(file);

    std::fs::rename(&temp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        format!("写入设置缓存失败: {e}")
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn primary_app_uses_a_plain_data_directory() {
        let mut config = tauri::utils::config::Config {
            identifier: "com.confidential-inference.client".into(),
            ..Default::default()
        };
        super::configure_app_data_directory(&mut config);

        assert_eq!(
            serde_json::to_value(config.app.app_directories_override).unwrap(),
            serde_json::json!({"data": "$DATA/confidential-inference-client"})
        );
    }

    #[test]
    fn alternate_app_identifier_keeps_its_own_data_directory() {
        let mut config = tauri::utils::config::Config {
            identifier: "com.confidential-inference.req004test".into(),
            ..Default::default()
        };
        super::configure_app_data_directory(&mut config);

        assert!(config.app.app_directories_override.is_none());
    }

    use super::{
        AppState, InferenceCancellationCell, RA_BIN_MISSING, SETTINGS_CACHE_FILE,
        cache_salt_policy, cancel_inference_request, chat_event_for_delta, find_bin_under,
        format_process_log_lines, from_agent_message, ra_launch_precheck,
        race_inference_stream_with_cancellation, read_settings_cache_file,
        register_inference_cancellation, run_send_inference_stream, tng_nora_resource_name_for,
        tng_ra_resource_name_for, to_agent_effort, to_agent_message, write_settings_cache_file,
    };
    use confidential_inference_agent::AgentMessage as AgentRunMessage;
    use confidential_inference_chat::{
        InferenceDelta, InferenceDeltaKind, InferenceEffort, InferenceEvent, InferenceMessage,
        InferenceRole, InferenceStreamOutcome, ToolCall, ToolCallFunction, ToolCallKind,
    };
    use confidential_inference_core::{CacheSaltHandle, CacheSaltPolicy, TngSupervisor};
    use serde::de::DeserializeOwned;
    use serde_json::{Value, json};
    use std::collections::HashMap;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex as StdMutex};
    use tauri::ipc::{Channel, InvokeResponseBody};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::sync::{Mutex, oneshot};

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "confidential-inference-settings-cache-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn resource_names_map_platforms_per_distribution_contract() {
        // 普通版：Windows 带 .exe，其余平铺 `tng-nora`（避开 RA 版 `tng.exe` 撞名）。
        assert_eq!(tng_nora_resource_name_for("windows"), "tng-nora.exe");
        assert_eq!(tng_nora_resource_name_for("linux"), "tng-nora");
        assert_eq!(tng_nora_resource_name_for("macos"), "tng-nora");

        // RA 版：与 resources/ 入库 4 文件一一对应。
        assert_eq!(
            tng_ra_resource_name_for("windows", "x86_64"),
            Some("tng.exe")
        );
        assert_eq!(
            tng_ra_resource_name_for("linux", "x86_64"),
            Some("tng-linux-x86_64")
        );
        assert_eq!(
            tng_ra_resource_name_for("linux", "aarch64"),
            Some("tng-linux-aarch64")
        );
        assert_eq!(
            tng_ra_resource_name_for("macos", "aarch64"),
            Some("tng-aarch64-apple-darwin")
        );
        // macOS x86_64 不再受支持；其余未列平台同样无 RA 版（显式 None，非静默）。
        assert_eq!(
            tng_ra_resource_name_for("macos", "x86_64"),
            None,
            "macOS x64 无 RA 版"
        );
        assert_eq!(tng_ra_resource_name_for("windows", "aarch64"), None);
    }

    #[test]
    fn ra_launch_precheck_rejects_only_when_ra_required_and_bin_missing() {
        let err = ra_launch_precheck(true, None).unwrap_err();
        assert_eq!(err, RA_BIN_MISSING);
        assert!(err.contains("远程证明"), "错误应说明 RA 版缺失: {err}");
        assert_eq!(
            ra_launch_precheck(true, Some("/rd/tng-linux-x86_64")),
            Ok(())
        );
        assert_eq!(ra_launch_precheck(false, None), Ok(()));
        assert_eq!(
            ra_launch_precheck(false, Some("/rd/tng-linux-x86_64")),
            Ok(())
        );
    }

    #[test]
    fn find_bin_under_hits_flat_and_one_level_subdir_layouts() {
        let dir = test_dir("resource-bin");
        let name = "tng-linux-x86_64";

        // 平铺命中
        fs::write(dir.join(name), b"bin").unwrap();
        let hit = find_bin_under(&dir, name).unwrap();
        assert_eq!(hit, dir.join(name));

        // 一层子目录命中（Tauri 保留 resources/ 源路径前缀的打包落点）
        fs::remove_file(dir.join(name)).unwrap();
        let nested = dir.join("resources");
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join(name), b"bin").unwrap();
        let hit = find_bin_under(&dir, name).unwrap();
        assert_eq!(hit, nested.join(name));

        // 未命中
        fs::remove_file(nested.join(name)).unwrap();
        assert!(find_bin_under(&dir, name).is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn empty_process_log_exports_empty_content() {
        assert_eq!(format_process_log_lines(&[]), "");
    }

    #[test]
    fn process_log_lines_keep_original_order_without_placeholder() {
        let lines = vec!["INFO first".to_string(), "ERROR second".to_string()];
        assert_eq!(format_process_log_lines(&lines), "INFO first\nERROR second");
    }

    #[test]
    fn migrates_disabled_call_log_cleanup_when_saving_tng_settings() {
        let dir = test_dir("cleanup-settings-migration");
        let defaults = super::read_call_log_cleanup_settings(&dir);
        assert_eq!(defaults.active_retention_days(), Some(30));
        let initial = json!({
            "schemaVersion": 1,
            "tng": { "apiKey": "fixture" },
            "callLogCleanupEnabled": false,
            "callLogRetentionDays": 14,
        });
        write_settings_cache_file(&dir, &initial).unwrap();
        let legacy = super::read_call_log_cleanup_settings(&dir);
        assert_eq!(legacy.active_retention_days(), None);
        assert_eq!(legacy.retention_days, 14);

        let snapshot = json!({ "schemaVersion": 1, "tng": { "apiKey": "updated" } });
        super::write_settings_cache_snapshot(&dir, snapshot.clone()).unwrap();
        let stored = read_settings_cache_file(&dir);
        assert_eq!(stored["tng"], snapshot["tng"]);
        assert_eq!(
            stored["client"]["callLog"]["cleanup"],
            json!({
                "enabled": false, "retentionDays": 14
            })
        );
        assert!(stored.get("callLogCleanupEnabled").is_none());
        assert!(stored.get("callLogRetentionDays").is_none());
        assert_eq!(super::read_call_log_cleanup_settings(&dir), legacy);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_and_tng_writes_preserve_other_client_settings() {
        let dir = test_dir("cleanup-settings-nested");
        let initial = json!({
            "schemaVersion": 1,
            "tng": { "apiKey": "fixture" },
            "callLogCleanupEnabled": true,
            "callLogRetentionDays": 14,
            "client": {
                "appearance": { "theme": "system" },
                "callLog": {
                    "pageSize": 50,
                    "cleanup": { "enabled": false, "retentionDays": 21, "extension": true },
                },
            },
        });
        write_settings_cache_file(&dir, &initial).unwrap();
        let current = super::read_call_log_cleanup_settings(&dir);
        assert_eq!(current.active_retention_days(), None);
        assert_eq!(current.retention_days, 21);

        let updated = super::CallLogCleanupSettings {
            enabled: true,
            ..current
        };
        super::persist_call_log_cleanup_settings(&dir, updated).unwrap();
        let stored = read_settings_cache_file(&dir);
        assert_eq!(stored["tng"], initial["tng"]);
        let invalid = super::CallLogCleanupSettings {
            retention_days: 6,
            ..updated
        };
        assert!(super::persist_call_log_cleanup_settings(&dir, invalid).is_err());

        let snapshot = json!({ "schemaVersion": 1, "tng": { "apiKey": "updated" } });
        super::write_settings_cache_snapshot(&dir, snapshot).unwrap();
        let mut expected = initial["client"].clone();
        expected["callLog"]["cleanup"]["enabled"] = true.into();
        assert_eq!(read_settings_cache_file(&dir)["client"], expected);
        assert_eq!(super::read_call_log_cleanup_settings(&dir), updated);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn settings_cache_missing_layout_returns_empty_object() {
        let dir = test_dir("missing");
        assert_eq!(read_settings_cache_file(&dir), json!({}));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn settings_cache_replaces_payload_atomically_and_stays_owner_only_on_unix() {
        let dir = test_dir("write");
        let first = json!({
            "schemaVersion": 1,
            "tng": {"configJson": "{}", "apiKey": "first"}
        });
        write_settings_cache_file(&dir, &first).unwrap();
        let second = json!({
            "schemaVersion": 1,
            "tng": {"configJson": "{}", "apiKey": "second"}
        });
        write_settings_cache_file(&dir, &second).unwrap();

        let path = dir.join(SETTINGS_CACHE_FILE);
        let stored: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(stored, second);
        assert!(
            !dir.read_dir()
                .unwrap()
                .any(|e| { e.unwrap().file_name().to_string_lossy().contains(".tmp") })
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn settings_cache_corrupt_json_returns_empty_object() {
        let dir = test_dir("corrupt");
        fs::write(dir.join(SETTINGS_CACHE_FILE), "{not-json").unwrap();
        assert_eq!(read_settings_cache_file(&dir), json!({}));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn settings_cache_rejects_unsupported_envelopes_without_payload_details() {
        let error = write_settings_cache_file(&test_dir("invalid-root"), &json!("secret-config"))
            .unwrap_err();
        assert_eq!(error, "设置缓存顶层须为 JSON object");

        let error = write_settings_cache_file(
            &test_dir("invalid-schema"),
            &json!({"schemaVersion": 99, "tng": {"apiKey": "secret"}}),
        )
        .unwrap_err();
        assert_eq!(error, "设置缓存 schemaVersion 须为 1");
        assert!(!error.contains("secret"));
    }

    #[test]
    fn inference_cancellation_registry_stops_once_and_is_idempotent() {
        let cell: InferenceCancellationCell = Arc::new(StdMutex::new(HashMap::new()));
        let mut receiver = register_inference_cancellation(&cell, "assistant-1").unwrap();
        assert!(register_inference_cancellation(&cell, "assistant-1").is_err());

        assert!(cancel_inference_request(&cell, "assistant-1"));
        assert_eq!(receiver.try_recv(), Ok(()));
        assert!(!cancel_inference_request(&cell, "assistant-1"));
    }

    #[test]
    fn cache_salt_state_reflects_policy_updates() {
        let state = command_test_state();
        assert_eq!(state.salt.current(), None, "测试态默认忽略盐");

        // 与命令同源的策略构造：覆盖模式，定时 15 分钟。
        state
            .salt
            .update(cache_salt_policy("overwrite", true, "15", false, "50"));
        let decision = state.salt.current().expect("覆盖模式注入");
        assert!(decision.overwrite);

        // 两个数值非法时各自回落默认值，添加模式不覆盖已有盐。
        let policy = cache_salt_policy("add", true, "not-a-number", true, "not-a-number");
        assert_eq!(
            policy.refresh_minutes,
            confidential_inference_core::DEFAULT_REFRESH_MINUTES
        );
        assert_eq!(
            policy.count_threshold,
            confidential_inference_core::DEFAULT_COUNT_THRESHOLD
        );
        assert!(policy.timer_enabled && policy.count_enabled);
        state.salt.update(policy);
        let decision = state.salt.current().expect("添加模式注入");
        assert!(!decision.overwrite);

        // 忽略模式不注入。
        state
            .salt
            .update(cache_salt_policy("ignore", true, "30", false, "50"));
        assert_eq!(state.salt.current(), None);
    }

    #[test]
    fn cache_salt_value_reads_back_without_counting() {
        let state = command_test_state();
        state
            .salt
            .update(cache_salt_policy("add", false, "30", true, "2"));

        // 直接改盐值：立即读到新值。
        state.salt.set_value("user-salt".to_string());
        assert_eq!(state.salt.peek_current().as_deref(), Some("user-salt"));

        // 读数不推进定量计数：读 10 次后仍然要发满 2 个请求才刷新。
        for _ in 0..10 {
            assert_eq!(state.salt.peek_current().as_deref(), Some("user-salt"));
        }
        assert_eq!(state.salt.current().unwrap().value, "user-salt");
        assert_eq!(state.salt.current().unwrap().value, "user-salt");
        assert_ne!(state.salt.current().unwrap().value, "user-salt");

        // 忽略模式读到 None。
        state
            .salt
            .update(cache_salt_policy("ignore", false, "30", false, "2"));
        assert_eq!(state.salt.peek_current(), None);
    }

    fn command_test_state() -> AppState {
        AppState {
            supervisor: Arc::new(Mutex::new(TngSupervisor::new("tng-nora", None, 100))),
            port: Arc::new(StdMutex::new(None)),
            proxy: Arc::new(Mutex::new(None)),
            inference_cancellations: Arc::new(StdMutex::new(HashMap::new())),
            salt: Arc::new(CacheSaltHandle::new(CacheSaltPolicy::ignore())),
            call_log: Err("测试未启用调用日志".into()),
        }
    }

    async fn read_http_request_safely(stream: &mut tokio::net::TcpStream) -> Vec<u8> {
        let mut buf = Vec::new();
        let header_end = loop {
            let mut tmp = [0u8; 1024];
            let n = stream.read(&mut tmp).await.unwrap();
            if n == 0 {
                break buf.len();
            }
            buf.extend_from_slice(&tmp[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos;
            }
        };
        let head = String::from_utf8_lossy(&buf[..header_end]);
        let content_length = head
            .lines()
            .skip(1)
            .filter_map(|line| {
                let line = line.trim_end_matches('\r');
                let (key, value) = line.split_once(':')?;
                key.trim()
                    .eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().ok())
                    .flatten()
            })
            .next()
            .unwrap_or(0);
        let body_start = header_end + 4;
        while buf.len() < body_start + content_length {
            let mut tmp = [0u8; 1024];
            let n = stream.read(&mut tmp).await.unwrap();
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
        }
        buf
    }

    /// 起一个只接受一条推理请求的最小 SSE 服务，返回端口与收到的原始请求。
    async fn spawn_one_sse_server() -> (u16, Arc<StdMutex<Vec<u8>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(StdMutex::new(Vec::new()));
        let seen2 = seen.clone();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let request = read_http_request_safely(&mut stream).await;
            *seen2.lock().unwrap() = request;
            let body = "data: [DONE]\n\n";
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n",
                body.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
            stream.flush().await.unwrap();
        });
        (port, seen)
    }

    /// 收集 `Channel<T>` 推给前端的消息，供单测断言事件序列。
    fn channel_collecting<T: serde::Serialize + DeserializeOwned + Send + 'static>()
    -> (Channel<T>, Arc<StdMutex<Vec<T>>>) {
        let captured: Arc<StdMutex<Vec<T>>> = Arc::new(StdMutex::new(Vec::new()));
        let sink = captured.clone();
        let channel = Channel::<T>::new(move |body| {
            if let InvokeResponseBody::Json(json) = body
                && let Ok(value) = serde_json::from_str::<T>(&json)
            {
                sink.lock().unwrap().push(value);
            }
            Ok(())
        });
        (channel, captured)
    }

    /// 起一个只接受一条请求、按脚本返回 SSE 帧（自动补 `data: [DONE]`）的服务。
    async fn spawn_scripted_sse_server(frames: Vec<&'static str>) -> (u16, Arc<StdMutex<Vec<u8>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(StdMutex::new(Vec::new()));
        let seen2 = seen.clone();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let request = read_http_request_safely(&mut stream).await;
            *seen2.lock().unwrap() = request;
            let mut body = String::new();
            for frame in frames {
                body.push_str(&format!("data: {frame}\n\n"));
            }
            body.push_str("data: [DONE]\n\n");
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n",
                body.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
            stream.flush().await.unwrap();
        });
        (port, seen)
    }

    #[tokio::test]
    async fn inference_command_round_trips_system_prompt_and_none_without_injection() {
        let identity_prompt = "  命令层身份提示\n保留空白  ";
        for (request_id, system_prompt) in [
            ("with-identity", Some(identity_prompt)),
            ("without-identity", None),
        ] {
            let (port, seen) = spawn_one_sse_server().await;
            let state = command_test_state();
            let messages = vec![InferenceMessage::new(InferenceRole::User, "第一轮")];
            let channel = Channel::<InferenceEvent>::new(|_| Ok(()));
            run_send_inference_stream(
                &state,
                request_id.to_string(),
                port,
                "command-model".to_string(),
                "command-key".to_string(),
                messages,
                system_prompt.map(str::to_string),
                InferenceEffort::Medium,
                channel,
            )
            .await
            .unwrap();

            let request = String::from_utf8_lossy(&seen.lock().unwrap()).into_owned();
            let body =
                serde_json::from_str::<Value>(request.split_once("\r\n\r\n").unwrap().1).unwrap();
            if let Some(prompt) = system_prompt {
                assert_eq!(body["messages"][0]["role"], json!("system"));
                assert_eq!(body["messages"][0]["content"], json!(prompt));
                assert_eq!(body["messages"][1]["role"], json!("user"));
            } else {
                assert!(
                    !body["messages"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|message| message["role"] == json!("system"))
                );
                assert_eq!(body["messages"][0]["role"], json!("user"));
            }
        }
    }

    #[tokio::test]
    async fn raced_inference_stream_returns_stopped_on_cancellation() {
        let (sender, receiver) = oneshot::channel();
        sender.send(()).unwrap();
        let outcome = race_inference_stream_with_cancellation(
            receiver,
            std::future::pending::<Result<InferenceStreamOutcome, String>>(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(outcome, InferenceStreamOutcome::Stopped);
    }

    #[tokio::test]
    async fn raced_inference_stream_preserves_normal_completion() {
        let (_sender, receiver) = oneshot::channel::<()>();
        let outcome = race_inference_stream_with_cancellation(
            receiver,
            async { Ok(InferenceStreamOutcome::Completed) },
            None,
        )
        .await
        .unwrap();
        assert_eq!(outcome, InferenceStreamOutcome::Completed);
    }

    #[tokio::test]
    async fn chat_mode_emits_unified_events_and_sends_exactly_one_request() {
        let (port, seen) = spawn_scripted_sse_server(vec![
            r#"{"choices":[{"delta":{"reasoning":"先想一下"},"finish_reason":null}]}"#,
            r#"{"choices":[{"delta":{"content":"你好"},"finish_reason":null}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#,
        ])
        .await;
        let state = command_test_state();
        let (channel, events) = channel_collecting::<InferenceEvent>();
        let outcome = run_send_inference_stream(
            &state,
            "chat-1".to_string(),
            port,
            "command-model".to_string(),
            "command-key".to_string(),
            vec![InferenceMessage::new(InferenceRole::User, "hi")],
            None,
            InferenceEffort::High,
            channel,
        )
        .await
        .unwrap();
        assert_eq!(outcome, InferenceStreamOutcome::Completed);
        assert_eq!(
            events.lock().unwrap().clone(),
            vec![
                InferenceEvent::ReasoningDelta {
                    text: "先想一下".to_string()
                },
                InferenceEvent::ContentDelta {
                    text: "你好".to_string()
                },
                InferenceEvent::Done,
            ]
        );

        let request = String::from_utf8_lossy(&seen.lock().unwrap()).into_owned();
        let (head, body) = request.split_once("\r\n\r\n").unwrap();
        assert_eq!(head.matches("POST /v1/chat/completions").count(), 1);
        assert!(!head.to_lowercase().contains("x-model"));
        let body: Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["stream"], json!(true));
        assert_eq!(body["reasoning_effort"], json!("high"));
    }

    #[tokio::test]
    async fn chat_failure_before_proxy_has_no_call_record() {
        let path = test_dir("chat-no-proxy").join("calls.sqlite");
        let log = confidential_inference_core::call_log::CallLog::open(&path).unwrap();
        let mut state = command_test_state();
        state.call_log = Ok(log.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let channel = Channel::<InferenceEvent>::new(|_| Ok(()));
        let error = run_send_inference_stream(
            &state,
            "chat-no-proxy".into(),
            port,
            "model-a".into(),
            "secret-api-key".into(),
            vec![InferenceMessage::new(InferenceRole::User, "private prompt")],
            None,
            InferenceEffort::Medium,
            channel,
        )
        .await
        .unwrap_err();
        assert!(!error.contains(log.source_marker()));
        assert!(!error.contains("secret-api-key"));
        log.flush().unwrap();
        let page = log
            .list(&confidential_inference_core::call_log::CallFilter::default())
            .unwrap();
        assert_eq!(page.total, 0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn user_cancellation_is_retained_even_when_proxy_finishes_later() {
        use confidential_inference_core::{
            call_log::{CallFilter, CallLog},
            proxy::{ProxyRoute, start_proxy_with_log},
        };
        let log = CallLog::open(test_dir("chat-cancel").join("calls.sqlite")).unwrap();
        let upstream = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();
        let (ready, ready_rx) = oneshot::channel();
        let (release, release_rx) = oneshot::channel();
        let server = tokio::spawn(async move {
            let (mut stream, _) = upstream.accept().await.unwrap();
            let _ = read_http_request_safely(&mut stream).await;
            let _ = ready.send(());
            let _ = release_rx.await;
            let body = r#"{"code":"UpstreamUnavailable","message":"Service unavailable"}"#;
            let response = format!(
                "HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes()).await;
        });
        let reserve = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = reserve.local_addr().unwrap().port();
        drop(reserve);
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
        let mut state = command_test_state();
        state.call_log = Ok(log.clone());
        let task_state = state.clone();
        let channel = Channel::<InferenceEvent>::new(|_| Ok(()));
        let task = tokio::spawn(async move {
            run_send_inference_stream(
                &task_state,
                "chat-cancel".into(),
                port,
                "model-a".into(),
                "secret".into(),
                vec![InferenceMessage::new(InferenceRole::User, "hello")],
                None,
                InferenceEffort::Medium,
                channel,
            )
            .await
        });
        tokio::time::timeout(std::time::Duration::from_secs(5), ready_rx)
            .await
            .unwrap()
            .unwrap();
        assert!(cancel_inference_request(
            &state.inference_cancellations,
            "chat-cancel"
        ));
        assert_eq!(
            task.await.unwrap().unwrap(),
            InferenceStreamOutcome::Stopped
        );
        log.flush().unwrap();
        let page = log.list(&CallFilter::default()).unwrap();
        assert_eq!(page.total, 1);
        let cancelled = &page.items[0];
        assert_eq!(cancelled.status, "cancelled");
        assert_eq!(cancelled.error_code, None);
        assert_eq!(cancelled.error_message, None);
        let _ = release.send(());
        server.await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        log.flush().unwrap();
        let row = log.get(&cancelled.id).unwrap().unwrap();
        assert_eq!(row.status, "cancelled");
        assert_eq!(row.finished_at_ms, cancelled.finished_at_ms);
        assert_eq!((row.error_code, row.error_message), (None, None));
        proxy.stop().await;
    }

    #[test]
    fn chat_delta_maps_to_unified_events() {
        assert_eq!(
            chat_event_for_delta(InferenceDelta {
                kind: InferenceDeltaKind::Reasoning,
                text: "r".to_string()
            }),
            InferenceEvent::ReasoningDelta {
                text: "r".to_string()
            }
        );
        assert_eq!(
            chat_event_for_delta(InferenceDelta {
                kind: InferenceDeltaKind::Content,
                text: "c".to_string()
            }),
            InferenceEvent::ContentDelta {
                text: "c".to_string()
            }
        );
    }

    #[test]
    fn agent_message_conversion_round_trips_without_distortion() {
        let messages = vec![
            InferenceMessage::new(InferenceRole::User, "  问题  "),
            InferenceMessage::new(InferenceRole::Assistant, "").with_tool_calls(vec![ToolCall {
                id: "call_1".to_string(),
                kind: ToolCallKind::Function,
                function: ToolCallFunction {
                    name: "read".to_string(),
                    arguments: "{\"path\":\"/tmp/a\"}".to_string(),
                },
            }]),
            InferenceMessage::new(InferenceRole::Tool, "输出\n第二行").with_tool_call_id("call_1"),
            InferenceMessage::new(InferenceRole::Assistant, "答案"),
        ];
        let agent: Vec<AgentRunMessage> = messages.iter().map(to_agent_message).collect();
        let back: Vec<InferenceMessage> = agent.iter().map(from_agent_message).collect();
        assert_eq!(back, messages);
    }

    #[test]
    fn both_modes_share_one_inference_event_json_shape() {
        let cases = [
            (
                InferenceEvent::TurnStart { turn: 2 },
                confidential_inference_agent::InferenceEvent::TurnStart { turn: 2 },
            ),
            (
                InferenceEvent::ReasoningDelta {
                    text: "r".to_string(),
                },
                confidential_inference_agent::InferenceEvent::ReasoningDelta {
                    text: "r".to_string(),
                },
            ),
            (
                InferenceEvent::ContentDelta {
                    text: "c".to_string(),
                },
                confidential_inference_agent::InferenceEvent::ContentDelta {
                    text: "c".to_string(),
                },
            ),
            (
                InferenceEvent::ToolStart {
                    id: "call_1".to_string(),
                    name: "read".to_string(),
                    arguments: "{}".to_string(),
                },
                confidential_inference_agent::InferenceEvent::ToolStart {
                    id: "call_1".to_string(),
                    name: "read".to_string(),
                    arguments: "{}".to_string(),
                },
            ),
            (
                InferenceEvent::ToolEnd {
                    id: "call_1".to_string(),
                    status: confidential_inference_chat::ToolStatus::Cancelled,
                    summary: "s".to_string(),
                },
                confidential_inference_agent::InferenceEvent::ToolEnd {
                    id: "call_1".to_string(),
                    status: confidential_inference_agent::ToolStatus::Cancelled,
                    summary: "s".to_string(),
                },
            ),
            (
                InferenceEvent::Notice {
                    message: "n".to_string(),
                },
                confidential_inference_agent::InferenceEvent::Notice {
                    message: "n".to_string(),
                },
            ),
            (
                InferenceEvent::Done,
                confidential_inference_agent::InferenceEvent::Done,
            ),
            (
                InferenceEvent::Error {
                    message: "e".to_string(),
                },
                confidential_inference_agent::InferenceEvent::Error {
                    message: "e".to_string(),
                },
            ),
        ];
        for (chat, agent) in cases {
            assert_eq!(
                serde_json::to_value(&chat).unwrap(),
                serde_json::to_value(&agent).unwrap(),
                "两种模式的 InferenceEvent JSON 形状必须一致"
            );
        }
        assert_eq!(
            to_agent_effort(InferenceEffort::None),
            confidential_inference_agent::AgentEffort::None
        );
        assert_eq!(
            to_agent_effort(InferenceEffort::Low),
            confidential_inference_agent::AgentEffort::Low
        );
        assert_eq!(
            to_agent_effort(InferenceEffort::Medium),
            confidential_inference_agent::AgentEffort::Medium
        );
        assert_eq!(
            to_agent_effort(InferenceEffort::High),
            confidential_inference_agent::AgentEffort::High
        );
    }
}

/// 导入配置：读用户所选文件路径，返回 JSON 字符串。
#[tauri::command]
fn import_config(path: String) -> Result<String, String> {
    std::fs::read_to_string(&path).map_err(|e| format!("读取失败 {path}: {e}"))
}

/// 导出配置：把 JSON 写入用户所选 save 路径。
#[tauri::command]
fn export_config(path: String, json: String) -> Result<(), String> {
    std::fs::write(&path, json).map_err(|e| format!("写入失败 {path}: {e}"))
}

/// 读取独立设置缓存，供 GUI 启动 bootstrap 使用；缺失/损坏返回空 object。
#[tauri::command]
fn load_settings_cache(app: AppHandle) -> Result<Value, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("取 app_data_dir 失败: {e}"))?;
    Ok(read_settings_cache_file(&dir))
}

/// 应用正常关闭前 flush 当前设置快照。输入由前端生成；后端不解析凭据或 TNG 配置。
#[tauri::command]
fn flush_settings_cache(app: AppHandle, payload: Value) -> Result<(), String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("取 app_data_dir 失败: {e}"))?;
    write_settings_cache_snapshot(&dir, payload)
}

#[tauri::command]
fn get_call_log_cleanup_settings(app: AppHandle) -> Result<CallLogCleanupSettings, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("取 app_data_dir 失败: {e}"))?;
    Ok(read_call_log_cleanup_settings(&dir))
}

#[tauri::command]
async fn save_call_log_cleanup_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: CallLogCleanupSettings,
) -> Result<(), String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("取 app_data_dir 失败: {e}"))?;
    let log = state.call_log.as_ref().ok().cloned();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = SETTINGS_CACHE_WRITE_LOCK
            .lock()
            .map_err(|_| "设置缓存写入锁不可用".to_string())?;
        persist_call_log_cleanup_settings(&dir, settings)?;
        if let Some(log) = log {
            log.set_retention_days(settings.active_retention_days())?;
        }
        Ok(())
    })
    .await
    .map_err(|error| error.to_string())?
}

/// 保存 HTTPS 入口使用的公开 CA 证书。
#[tauri::command]
async fn import_entry_ca(app: AppHandle, path: String) -> Result<ImportedEntryCa, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("取 app_data_dir 失败: {e}"))?;
    tauri::async_runtime::spawn_blocking(move || {
        entry_ca::import_entry_ca(&dir, std::path::Path::new(&path))
    })
    .await
    .map_err(|e| format!("导入入口 CA 失败: {e}"))?
}

/// 仅保存 TNG 配置到磁盘（不 spawn）。
#[tauri::command]
async fn save_config(
    app: AppHandle,
    state: State<'_, AppState>,
    config_json: String,
) -> Result<(), String> {
    // 仅校验用户侧配置（不注入 control_interface.restful）——保存的配置对用户可见、不含管控端口
    let mut validated = sanitize_user_config_for_tng(&config_json).map_err(|e| e.to_string())?;
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("取 app_data_dir 失败: {e}"))?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建数据目录失败: {e}"))?;
    apply_entry_cas(&mut validated, &dir).map_err(|e| e.to_string())?;
    let _supervisor = state.supervisor.lock().await;
    write_runtime_config(&dir, &validated).map_err(|e| format!("写 runtime 配置失败: {e}"))?;
    Ok(())
}

/// 对话模式 delta → 统一事件（对话模式只发 reasoning/content 子集）。
fn chat_event_for_delta(delta: InferenceDelta) -> InferenceEvent {
    match delta.kind {
        InferenceDeltaKind::Reasoning => InferenceEvent::ReasoningDelta { text: delta.text },
        InferenceDeltaKind::Content => InferenceEvent::ContentDelta { text: delta.text },
    }
}

/// 中性消息 → Agent 运行器消息（机械转换：role/content/tool_calls/tool_call_id 一一对应，
/// 不拍平、不改写）。
fn to_agent_message(message: &InferenceMessage) -> AgentRunMessage {
    AgentRunMessage {
        role: match message.role {
            InferenceRole::User => AgentRole::User,
            InferenceRole::Assistant => AgentRole::Assistant,
            InferenceRole::Tool => AgentRole::Tool,
        },
        content: message.content.clone(),
        tool_calls: message.tool_calls.as_ref().map(|calls| {
            calls
                .iter()
                .map(|call| AgentToolCall {
                    id: call.id.clone(),
                    kind: AgentToolCallKind::Function,
                    function: AgentToolCallFunction {
                        name: call.function.name.clone(),
                        arguments: call.function.arguments.clone(),
                    },
                })
                .collect()
        }),
        tool_call_id: message.tool_call_id.clone(),
    }
}

/// Agent 运行器消息 → 中性消息。
fn from_agent_message(message: &AgentRunMessage) -> InferenceMessage {
    InferenceMessage {
        role: match message.role {
            AgentRole::User => InferenceRole::User,
            AgentRole::Assistant => InferenceRole::Assistant,
            AgentRole::Tool => InferenceRole::Tool,
        },
        content: message.content.clone(),
        tool_calls: message.tool_calls.as_ref().map(|calls| {
            calls
                .iter()
                .map(|call| confidential_inference_chat::ToolCall {
                    id: call.id.clone(),
                    kind: confidential_inference_chat::ToolCallKind::Function,
                    function: confidential_inference_chat::ToolCallFunction {
                        name: call.function.name.clone(),
                        arguments: call.function.arguments.clone(),
                    },
                })
                .collect()
        }),
        tool_call_id: message.tool_call_id.clone(),
    }
}

/// 思考强度（两种模式共用一套档位语义）。
fn to_agent_effort(effort: InferenceEffort) -> AgentEffort {
    match effort {
        InferenceEffort::None => AgentEffort::None,
        InferenceEffort::Low => AgentEffort::Low,
        InferenceEffort::Medium => AgentEffort::Medium,
        InferenceEffort::High => AgentEffort::High,
    }
}

/// Agent 模式命令结果：`stopped` 为 true 时 `messages` 必为空（停止的消息不进入上下文）。
#[derive(serde::Serialize)]
struct AgentRunResult {
    stopped: bool,
    messages: Vec<InferenceMessage>,
}

/// 通过 客户端 反代对外端点发送流式多轮推理请求（对话模式）。模型身份只按 `body.model`
/// 经反代生成 path；body 恒含 `"stream": true` 与思考强度且**不**发 `x-model`。
///
/// 一次调用只发一次请求；reasoning/content 增量与 `[DONE]` 经统一 [`InferenceEvent`]
/// 通道推送。失败时返回既有格式的脱敏诊断并同时推送 `Error` 事件。
#[allow(clippy::too_many_arguments)] // Flat parameters preserve the typed Tauri IPC contract.
async fn run_send_inference_stream(
    state: &AppState,
    request_id: String,
    port: u16,
    model: String,
    api_key: String,
    messages: Vec<InferenceMessage>,
    system_prompt: Option<String>,
    reasoning_effort: InferenceEffort,
    on_event: Channel<InferenceEvent>,
) -> Result<InferenceStreamOutcome, String> {
    let cancellation =
        register_inference_cancellation(&state.inference_cancellations, &request_id)?;
    let log = state.call_log.as_ref().ok().cloned();
    let tracking = log.as_ref().and_then(CallLog::register_client_send);
    let send_token = tracking.as_ref().map(|send| send.token().to_owned());
    let outcome = race_inference_stream_with_cancellation(
        cancellation,
        send_chat_inference_stream(
            port,
            &model,
            &api_key,
            &messages,
            system_prompt.as_deref(),
            reasoning_effort,
            log.as_ref().map(|log| log.source_marker()),
            send_token.as_deref(),
            |delta| {
                let _ = on_event.send(chat_event_for_delta(delta));
            },
        ),
        tracking,
    )
    .await;
    remove_inference_cancellation(&state.inference_cancellations, &request_id);
    match &outcome {
        Ok(InferenceStreamOutcome::Completed) => {
            let _ = on_event.send(InferenceEvent::Done);
        }
        Ok(InferenceStreamOutcome::Stopped) => {}
        Err(message) => {
            let _ = on_event.send(InferenceEvent::Error {
                message: message.clone(),
            });
        }
    }
    outcome
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // Flat parameters preserve the typed Tauri IPC contract.
async fn send_inference_stream(
    state: State<'_, AppState>,
    request_id: String,
    port: u16,
    model: String,
    api_key: String,
    messages: Vec<InferenceMessage>,
    system_prompt: Option<String>,
    reasoning_effort: InferenceEffort,
    on_event: Channel<InferenceEvent>,
) -> Result<InferenceStreamOutcome, String> {
    run_send_inference_stream(
        &state,
        request_id,
        port,
        model,
        api_key,
        messages,
        system_prompt,
        reasoning_effort,
        on_event,
    )
    .await
}

/// Track a model round until its final response or cancellation.
pub async fn run_logged_agent_turn(
    config: AgentRunConfig,
    request: AgentRunRequest,
    cancellation: tokio::sync::oneshot::Receiver<()>,
    sink: EventSink,
    log: Option<CallLog>,
) -> Result<confidential_inference_agent::runner::AgentRunOutcome, String> {
    use confidential_inference_agent::runner::AgentCallTracking;
    let active_send = Arc::new(StdMutex::new(None));
    let active_call = Arc::new(StdMutex::new(None::<AgentCall>));
    let tracking = log.as_ref().map(|log| {
        let sending = active_send.clone();
        let completed = active_send.clone();
        let sending_call = active_call.clone();
        let completed_call = active_call.clone();
        let sending_log = log.clone();
        let completed_log = log.clone();
        Arc::new(AgentCallTracking {
            source: log.source_marker().to_owned(),
            on_send: Box::new(move || {
                let call = sending_call
                    .lock()
                    .unwrap()
                    .get_or_insert_with(AgentCall::default)
                    .clone();
                let mut send = sending.lock().unwrap();
                *send = sending_log.register_agent_send(call);
                send.as_ref().map(|send| send.token().to_owned())
            }),
            on_response_end: Box::new(move || drop(completed.lock().unwrap().take())),
            on_round_complete: Box::new(move || {
                let mut slot = completed_call.lock().unwrap();
                if let Some(call) = slot.as_ref().filter(|call| !call.is_ended()) {
                    call.end(&completed_log, false);
                    slot.take();
                }
            }),
        })
    });
    let (abort, abort_signal) = oneshot::channel();
    let agent = confidential_inference_agent::runner::run_agent_turn_tracked(
        config,
        request,
        abort_signal,
        sink,
        tracking,
    );
    tokio::pin!(agent);
    let result = tokio::select! {
        result = &mut agent => result,
        Ok(()) = cancellation => {
            if let Some(log) = &log {
                // Keep the ended group in the slot until the harness observes the abort.
                active_call
                    .lock()
                    .unwrap()
                    .get_or_insert_with(AgentCall::default)
                    .end(log, true);
            }
            let _ = abort.send(());
            agent.await
        }
    };
    // An exhausted retry policy leaves the last failed model round to settle here.
    if let (Some(log), Some(call)) = (&log, active_call.lock().unwrap().take()) {
        call.end(log, false);
    }
    result
}

/// Agent 模式：单次发送内驱动"模型 ↔ 工具"多轮循环，事件经统一通道推送。
///
/// `messages` 与对话模式同形，最后一条必须是本轮用户输入（其余为既有上下文）；命令层
/// 拆出 prompt 与 context 后做机械转换。取消复用既有 `request_id` 注册表。
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Flat parameters preserve the typed Tauri IPC contract.
async fn run_agent_message(
    state: State<'_, AppState>,
    request_id: String,
    port: u16,
    model: String,
    api_key: String,
    messages: Vec<InferenceMessage>,
    system_prompt: Option<String>,
    reasoning_effort: InferenceEffort,
    on_event: Channel<confidential_inference_agent::InferenceEvent>,
) -> Result<AgentRunResult, String> {
    let Some((prompt, context)) = messages.split_last() else {
        return Err("Agent 模式至少需要一条用户消息".to_string());
    };
    if prompt.role != InferenceRole::User {
        return Err("Agent 模式本轮输入必须是 user 消息".to_string());
    }
    let cancellation =
        register_inference_cancellation(&state.inference_cancellations, &request_id)?;
    let sink: EventSink = Arc::new(move |event| {
        let _ = on_event.send(event);
    });
    let result = run_logged_agent_turn(
        AgentRunConfig {
            port,
            model_id: model,
            api_key,
            system_prompt,
            effort: to_agent_effort(reasoning_effort),
        },
        AgentRunRequest {
            context: context.iter().map(to_agent_message).collect(),
            prompt: to_agent_message(prompt),
        },
        cancellation,
        sink,
        state.call_log.as_ref().ok().cloned(),
    )
    .await;
    remove_inference_cancellation(&state.inference_cancellations, &request_id);
    let outcome = result?;
    Ok(AgentRunResult {
        stopped: outcome.stopped,
        messages: outcome.messages.iter().map(from_agent_message).collect(),
    })
}

/// 按 request_id 请求停止进行中的推理流（对话模式断开 SSE，Agent 模式中止 harness 循环）。
/// 无活跃请求时返回 false，不报错（幂等）。
#[tauri::command]
fn stop_inference_stream(state: State<'_, AppState>, request_id: String) -> Result<bool, String> {
    Ok(cancel_inference_request(
        &state.inference_cancellations,
        &request_id,
    ))
}

/// 从本地 pre-TNG proxy 获取模型清单，不发送 inference API Key。
#[tauri::command]
async fn list_models(port: u16) -> Result<Vec<String>, String> {
    confidential_inference_core::list_models(port).await
}

/// 普通版 tng（远程证明全关时使用）的随包资源名：Windows 为 `tng-nora.exe`、其余平台
/// 为 `tng-nora`。CI release 下载官方 tng 产物后放此名——与 RA 版的 `tng.exe` 撞名规避。
fn tng_nora_resource_name_for(os: &str) -> &'static str {
    match os {
        "windows" => "tng-nora.exe",
        _ => "tng-nora",
    }
}

fn tng_nora_resource_name() -> &'static str {
    tng_nora_resource_name_for(std::env::consts::OS)
}

/// RA 版 tng（任一条 ingress 开远程证明时使用）的资源名平台映射——与直接入库
/// `resources/` 的 4 个文件一一对应。未列平台（含 macOS x86_64——该架构不再受支持）
/// 返回 `None`：RA 启用时明确报错，绝不（MUST NOT）回退普通版或 `PATH`。
fn tng_ra_resource_name_for(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("windows", "x86_64") => Some("tng.exe"),
        ("linux", "x86_64") => Some("tng-linux-x86_64"),
        ("linux", "aarch64") => Some("tng-linux-aarch64"),
        ("macos", "aarch64") => Some("tng-aarch64-apple-darwin"),
        _ => None,
    }
}

fn tng_ra_resource_name() -> Option<&'static str> {
    tng_ra_resource_name_for(std::env::consts::OS, std::env::consts::ARCH)
}

/// 在资源根下按名查找二进制：1）平铺 `base/<name>`；2）一层子目录
/// `base/<子目录>/<name>`（Tauri 打包保留 `resources/` 源路径前缀，两种落点均兼容）。
fn find_bin_under(base: &std::path::Path, name: &str) -> Option<std::path::PathBuf> {
    let direct = base.join(name);
    if direct.exists() {
        return Some(direct);
    }
    let entries = std::fs::read_dir(base).ok()?;
    for e in entries.flatten() {
        let p = e.path().join(name);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

/// 从 `resource_dir` 按名解析随包二进制；未命中返回 `None`。
fn resolve_resource_bin(app: &tauri::App, name: &str) -> Option<String> {
    let rd = app.path().resource_dir().ok()?;
    find_bin_under(&rd, name).map(|p| p.to_string_lossy().into_owned())
}

/// RA 版缺失时拒绝启动的文案（与 `TngSupervisor::select_bin` 的防御性报错一致：
/// `confidential-inference-core` 不感知 Tauri 资源解析，两处各自兜底、语义同源）。
const RA_BIN_MISSING: &str = "当前平台未随包提供远程证明版 tng 二进制；开启远程证明需要该版本";

/// 启动前 RA 预检：需要 RA 版而其二进制不可用时拒绝本次启动。必须在停反代/杀旧
/// 进程之前调用（见 `launch_tng`），保证正在运行的会话不被终止。
fn ra_launch_precheck(ra_required: bool, ra_bin: Option<&str>) -> Result<(), String> {
    if ra_required && ra_bin.is_none() {
        Err(RA_BIN_MISSING.to_string())
    } else {
        Ok(())
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // 轮数上限：rpi 的 run budget 默认关闭，这里在命令可执行之前补上默认 30；
    // 用户若已显式设置 RPI_MAX_TURNS_PER_RUN 则完全尊重用户值。
    confidential_inference_agent::runner::ensure_default_max_turns_env();
    let mut context = generate_context!();
    configure_app_data_directory(context.config_mut());
    Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // 普通版：resource_dir 命中即用；缺失回退 PATH 上的 `tng`（开发态兜底）。
            let nora = resolve_resource_bin(app, tng_nora_resource_name())
                .unwrap_or_else(|| "tng".to_string());
            // RA 版：按平台映射名从 resource_dir 解析；平台不支持或文件缺失为 None——
            // RA 启用时由 launch_tng 预检拒绝，绝不静默回退普通版。
            let ra = tng_ra_resource_name().and_then(|name| resolve_resource_bin(app, name));
            let call_log = app
                .path()
                .app_data_dir()
                .map_err(|e| format!("无法确定日志目录: {e}"))
                .and_then(|dir| {
                    CallLog::open_with_retention_days(
                        dir.join("call_logs.sqlite3"),
                        read_call_log_cleanup_settings(&dir).active_retention_days(),
                    )
                });
            app.manage(AppState {
                supervisor: Arc::new(Mutex::new(TngSupervisor::new(nora, ra, 4000))),
                port: Arc::new(StdMutex::new(None)),
                proxy: Arc::new(Mutex::new(None)),
                inference_cancellations: Arc::new(StdMutex::new(HashMap::new())),
                salt: Arc::new(CacheSaltHandle::new(CacheSaltPolicy::default())),
                call_log,
            });
            Ok(())
        })
        .invoke_handler(generate_handler![
            import_entry_ca,
            certificates::inspect_certificate_file,
            certificates::list_certificates,
            certificates::save_certificate,
            certificates::get_certificate_content,
            certificates::remove_certificate,
            launch_tng,
            stop_tng,
            proxy_endpoint,
            proxy_diagnostics,
            list_calls,
            list_call_models,
            get_call_performance,
            get_call,
            get_call_collection_status,
            flush_call_log,
            configure_cache_salt,
            set_cache_salt_value,
            current_cache_salt,
            get_status,
            get_output,
            export_tng_log,
            import_config,
            export_config,
            load_settings_cache,
            flush_settings_cache,
            get_call_log_cleanup_settings,
            save_call_log_cleanup_settings,
            save_config,
            send_inference_stream,
            run_agent_message,
            stop_inference_stream,
            list_models,
            app_info,
            open_data_directory
        ])
        .run(context)
        .expect("启动 Tauri 失败");
}
