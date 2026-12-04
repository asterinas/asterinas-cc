//! 应用共享状态、推理取消注册表与启动前 RA 预检。

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};

use tokio::sync::{Mutex, oneshot};

use confidential_inference_core::call_log::CallLog;
use confidential_inference_core::proxy::ProxyHandle;
use confidential_inference_core::{CacheSaltHandle, TngSupervisor};

/// 控制端口（启动时注入）；状态轮询读取。
pub(crate) type PortCell = Arc<StdMutex<Option<u16>>>;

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
    pub(crate) supervisor: Arc<Mutex<TngSupervisor>>,
    pub(crate) port: PortCell,
    /// 反代句柄 + 对外端点。`None` = 未启动（tng 与反代互绑生命周期）。
    pub(crate) proxy: Arc<Mutex<Option<(ProxyHandle, ProxyEndpoints)>>>,
    /// 进行中推理请求的取消注册表；仅存在于 GUI 进程内存，不落盘。
    pub(crate) inference_cancellations: InferenceCancellationCell,
    /// 反代缓存盐策略；改动即时作用于当前反代，不落 tng 配置。
    pub(crate) salt: Arc<CacheSaltHandle>,
    /// Local call log; failure must not block the inference proxy.
    pub(crate) call_log: Result<CallLog, String>,
}

/// 推理请求 ID -> 取消信号。`oneshot::Sender` 与 send 命令同生命周期；send 命令
/// 被 stop 发送信号或正常/失败返回时移除。
pub(crate) type InferenceCancellationCell = Arc<StdMutex<HashMap<String, oneshot::Sender<()>>>>;

/// 注册一个推理请求的取消通道。重复请求 ID 直接拒绝，避免同 ID 命令互相覆盖。
pub(crate) fn register_inference_cancellation(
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
pub(crate) fn remove_inference_cancellation(
    cell: &InferenceCancellationCell,
    request_id: &str,
) -> bool {
    cell.lock()
        .map(|mut registry| registry.remove(request_id).is_some())
        .unwrap_or(false)
}

/// 停止指定推理请求。返回 false 表示请求已不存在（已完成/已停止/已失败或未注册）。
pub(crate) fn cancel_inference_request(cell: &InferenceCancellationCell, request_id: &str) -> bool {
    let Some(sender) = cell
        .lock()
        .ok()
        .and_then(|mut registry| registry.remove(request_id))
    else {
        return false;
    };
    sender.send(()).is_ok()
}

/// RA 版缺失时拒绝启动的文案（与 `TngSupervisor::select_bin` 的防御性报错一致：
/// `confidential-inference-core` 不感知 Tauri 资源解析，两处各自兜底、语义同源）。
pub(crate) const RA_BIN_MISSING: &str =
    "当前平台未随包提供远程证明版 tng 二进制；开启远程证明需要该版本";

/// 启动前 RA 预检：需要 RA 版而其二进制不可用时拒绝本次启动。必须在停反代/杀旧
/// 进程之前调用（见 `launch_tng`），保证正在运行的会话不被终止。
pub(crate) fn ra_launch_precheck(ra_required: bool, ra_bin: Option<&str>) -> Result<(), String> {
    if ra_required && ra_bin.is_none() {
        Err(RA_BIN_MISSING.to_string())
    } else {
        Ok(())
    }
}

#[cfg(test)]
pub(crate) fn test_state() -> AppState {
    AppState {
        supervisor: Arc::new(Mutex::new(TngSupervisor::new("tng-nora", None, 100))),
        port: Arc::new(StdMutex::new(None)),
        proxy: Arc::new(Mutex::new(None)),
        inference_cancellations: Arc::new(StdMutex::new(HashMap::new())),
        salt: Arc::new(CacheSaltHandle::new(
            confidential_inference_core::CacheSaltPolicy::ignore(),
        )),
        call_log: Err("测试未启用调用日志".into()),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex as StdMutex};

    use super::{
        RA_BIN_MISSING, cancel_inference_request, ra_launch_precheck,
        register_inference_cancellation,
    };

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
    fn inference_cancellation_registry_stops_once_and_is_idempotent() {
        let cell = Arc::new(StdMutex::new(HashMap::new()));
        let mut receiver = register_inference_cancellation(&cell, "assistant-1").unwrap();
        assert!(register_inference_cancellation(&cell, "assistant-1").is_err());

        assert!(cancel_inference_request(&cell, "assistant-1"));
        assert_eq!(receiver.try_recv(), Ok(()));
        assert!(!cancel_inference_request(&cell, "assistant-1"));
    }
}
