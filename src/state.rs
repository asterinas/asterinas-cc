//! 应用共享状态、推理取消注册表与启动前 RA 预检。

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};

use tokio::sync::{Mutex, oneshot};

use confidential_inference_core::call_log::CallLog;
use confidential_inference_core::proxy::ProxyHandle;
use confidential_inference_core::{CacheSaltHandle, TngSupervisor};

use crate::resources::{TngBinaryState, TngBinaryStatus};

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
    /// TNG 二进制状态：GUI 启动时复验一次，用户选择新二进制后刷新。仅存在于进程内存。
    pub(crate) tng_binary: Arc<StdMutex<TngBinaryStatus>>,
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

/// 启动前二进制预检：状态不是"可用"时拒绝本次启动，并区分"未安装"与"校验失败"。
/// 必须在停反代/杀旧进程之前调用（见 `launch_tng`），保证正在运行的会话不被终止。
pub(crate) fn binary_launch_precheck(status: &TngBinaryStatus) -> Result<(), String> {
    if status.is_ready() {
        return Ok(());
    }
    match status.state {
        TngBinaryState::Ready => Ok(()),
        TngBinaryState::NotInstalled => {
            Err("尚未提供 TNG 二进制；请在设置页选择本平台的 TNG 二进制".to_string())
        }
        TngBinaryState::Invalid => Err(format!(
            "TNG 二进制校验失败，本次未启动：{}",
            status.reason.as_deref().unwrap_or("构建信息不可用")
        )),
    }
}

#[cfg(test)]
pub(crate) fn test_state() -> AppState {
    AppState {
        supervisor: Arc::new(Mutex::new(TngSupervisor::new("tng", 100))),
        port: Arc::new(StdMutex::new(None)),
        proxy: Arc::new(Mutex::new(None)),
        inference_cancellations: Arc::new(StdMutex::new(HashMap::new())),
        salt: Arc::new(CacheSaltHandle::new(
            confidential_inference_core::CacheSaltPolicy::ignore(),
        )),
        call_log: Err("测试未启用调用日志".into()),
        tng_binary: Arc::new(StdMutex::new(TngBinaryStatus::not_installed(
            std::path::Path::new("tng"),
            crate::resources::BuildExpectation::embedded(),
        ))),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex as StdMutex};

    use super::{
        binary_launch_precheck, cancel_inference_request, register_inference_cancellation,
    };
    use crate::resources::{BuildExpectation, BuildReport, TngBinaryState, TngBinaryStatus};

    fn status(state: TngBinaryState, reason: Option<&str>) -> TngBinaryStatus {
        TngBinaryStatus {
            state,
            path: "/data/tng/tng".to_string(),
            expected: BuildExpectation::embedded(),
            actual: Some(BuildReport {
                version: "2.9.0".to_string(),
                branch: None,
                commit: None,
            }),
            reason: reason.map(str::to_string),
        }
    }

    #[test]
    fn binary_launch_precheck_blocks_unusable_binary_states() {
        assert_eq!(
            binary_launch_precheck(&status(TngBinaryState::Ready, None)),
            Ok(())
        );

        let missing =
            binary_launch_precheck(&status(TngBinaryState::NotInstalled, None)).unwrap_err();
        assert!(missing.contains("尚未提供"), "应说明未安装: {missing}");

        let invalid = binary_launch_precheck(&status(
            TngBinaryState::Invalid,
            Some("版本: 期望 2.9.0，实际 2.8.0"),
        ))
        .unwrap_err();
        assert!(invalid.contains("校验失败"), "应说明校验失败: {invalid}");
        assert!(invalid.contains("2.8.0"), "应带出失败原因: {invalid}");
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
