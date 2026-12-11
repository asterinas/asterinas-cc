//! tng 与反代的生命周期、状态轮询与进程日志命令。

use serde_json::Value;
use tauri::{AppHandle, Manager, State};

use confidential_inference_core::certificates::CertificateStore;
use confidential_inference_core::config::apply_entry_cas;
use confidential_inference_core::proxy::start_proxy_with_log;
use confidential_inference_core::{
    ProxyDiagnostics, ProxyDiagnosticsSnapshot, StatusReport, fetch_status, pick_launch_ports,
    prepare_launch, render_runtime_config, sanitize_user_config_for_tng,
};

use crate::resources::{BuildExpectation, compute_status};
use crate::state::{AppState, ProxyEndpoint, ProxyEndpoints, binary_launch_precheck};

/// Start/restart tng: finalize the config, inject `control_interface.restful` and the
/// internal ports of every ingress, strip the outward bindings, render it into a
/// `--config-content` string, spawn `tng launch`, then start the reverse proxies on
/// each ingress outward binding. The config is never persisted. If starting a proxy
/// fails, tng is stopped, so tng never keeps running without an outward entry point.
/// Returns the new child pid.
#[tauri::command]
pub(crate) async fn launch_tng(
    app: AppHandle,
    state: State<'_, AppState>,
    config_json: String,
    rvs_url: String,
    rvs_api_key: String,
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

    // 3. The config is only used as a child process argument, never persisted.
    // Lock order: supervisor first, proxy second.
    let mut sup = state.supervisor.lock().await;
    {
        // 拉起前复验：GUI 启动后二进制可能被替换，这里以最新校验结果为准，同时刷新
        // 进程内状态。不通过时在停反代/杀旧进程之前拒绝，原会话保持运行。
        let bin = sup.bin().to_string();
        let expectation = BuildExpectation::embedded();
        let refreshed = tokio::task::spawn_blocking(move || {
            compute_status(std::path::Path::new(&bin), &expectation)
        })
        .await
        .map_err(|e| format!("复验 TNG 二进制任务已中断: {e}"))?;
        binary_launch_precheck(&refreshed)?;
        if let Ok(mut guard) = state.tng_binary.lock() {
            *guard = refreshed;
        }
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建数据目录失败: {e}"))?;
    let runtime =
        render_runtime_config(&prepared).map_err(|e| format!("生成 tng 配置失败: {e}"))?;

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
            Some(&rvs_api_key),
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

/// 停止当前 tng 子进程及其反代。
#[tauri::command]
pub(crate) async fn stop_tng(state: State<'_, AppState>) -> Result<(), String> {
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

/// 反代对外端点（按 `add_ingress` 顺序）。未启动返回空。
#[tauri::command]
pub(crate) async fn proxy_endpoint(state: State<'_, AppState>) -> Result<ProxyEndpoints, String> {
    let pguard = state.proxy.lock().await;
    Ok(pguard
        .as_ref()
        .map(|(_, eps)| eps.clone())
        .unwrap_or_default())
}

/// 当前反代会话本地诊断快照。未启动时返回保守零值，不读取外部服务。
#[tauri::command]
pub(crate) async fn proxy_diagnostics(
    state: State<'_, AppState>,
) -> Result<ProxyDiagnosticsSnapshot, String> {
    let pguard = state.proxy.lock().await;
    Ok(pguard
        .as_ref()
        .map(|(handle, _)| handle.diagnostics())
        .unwrap_or_else(|| ProxyDiagnostics::conservative_snapshot(false)))
}

/// 轮询状态。尚未启动 tng 时返回不可达报告（前端显示红灯）。
#[tauri::command]
pub(crate) async fn get_status(state: State<'_, AppState>) -> Result<Value, String> {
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
pub(crate) async fn get_output(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let sup = state.supervisor.lock().await;
    Ok(sup.log_snapshot())
}

/// 把进程日志快照按原始顺序连接，不追加展示型占位文本。
fn format_process_log_lines(lines: &[String]) -> String {
    lines.join("\n")
}

/// 导出当前 TNG 子进程日志快照到用户所选路径。
#[tauri::command]
pub(crate) async fn export_tng_log(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let lines = {
        let sup = state.supervisor.lock().await;
        sup.log_snapshot()
    };
    std::fs::write(&path, format_process_log_lines(&lines))
        .map_err(|e| format!("写入日志失败 {path}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::format_process_log_lines;

    #[test]
    fn empty_process_log_exports_empty_content() {
        assert_eq!(format_process_log_lines(&[]), "");
    }

    #[test]
    fn process_log_lines_keep_original_order_without_placeholder() {
        let lines = vec!["INFO first".to_string(), "ERROR second".to_string()];
        assert_eq!(format_process_log_lines(&lines), "INFO first\nERROR second");
    }
}
