//! Tauri 2 外壳：把 #[tauri::command] 接到 confidential-inference-core 的核心逻辑上。
//!
//! 命令按资源域分布在 `commands/` 下；本文件只保留组合根（状态装配与 handler 注册）。
//! 主要命令：
//! - `launch_tng`：收口配置 → 注入（含 ingress 内部端口、剥离对外绑定）→ 写盘 → spawn
//!   `tng launch` → 起反代（按各 ingress 对外绑定）
//! - `stop_tng`：停 tng 子进程 + 停反代
//! - `proxy_endpoint`：暴露反代各 ingress 对外端点（供前端渲染 `API Base URL` 与推理目标）
//! - `get_status`：轮询控制面 `/livez|/readyz|/status/`
//! - `get_output`：取子进程 stdout/stderr 快照
//! - `send_inference_stream`：经反代对外端点发流式多轮推理（reasoning/content typed delta 经 Channel 推送；模型身份只按 `body.model` 经反代生成 path，`x-model` 不作为身份）
//! - `stop_inference_stream`：按请求 ID 取消进行中的推理流；成功停止返回 `stopped`，不是失败
//! - `get_call_log_cleanup_settings` / `save_call_log_cleanup_settings`：读取与应用客户端调用日志清理设置

mod commands;
mod resources;
mod state;
#[cfg(test)]
mod test_support;

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};

use tauri::Manager;
use tauri::{Builder, generate_context, generate_handler};
use tokio::sync::Mutex;

use confidential_inference_core::call_log::CallLog;
use confidential_inference_core::{CacheSaltHandle, CacheSaltPolicy, TngSupervisor};

use commands::settings::{configure_app_data_directory, read_call_log_cleanup_settings};
use resources::{BuildExpectation, compute_status, tng_binary_file_name, tng_binary_path};
use state::AppState;

pub use commands::inference::run_logged_agent_turn;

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
            // 单槽位：二进制由用户在设置页提供，落在应用数据目录；不再随包分发、
            // 也不回退 `PATH`。启动时用 `--version` 复验一次，落定为三态之一。
            let expectation = BuildExpectation::embedded();
            let bin_path = app
                .path()
                .app_data_dir()
                .map(|dir| tng_binary_path(&dir))
                .unwrap_or_else(|_| std::path::PathBuf::from(tng_binary_file_name()));
            let binary_status = compute_status(&bin_path, &expectation);
            let bin = bin_path.to_string_lossy().into_owned();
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
                // 单槽位：远程证明开/关共用同一份二进制。
                supervisor: Arc::new(Mutex::new(TngSupervisor::new(bin, 4000))),
                port: Arc::new(StdMutex::new(None)),
                proxy: Arc::new(Mutex::new(None)),
                inference_cancellations: Arc::new(StdMutex::new(HashMap::new())),
                salt: Arc::new(CacheSaltHandle::new(CacheSaltPolicy::default())),
                call_log,
                tng_binary: Arc::new(StdMutex::new(binary_status)),
            });
            Ok(())
        })
        .invoke_handler(generate_handler![
            commands::certificates::import_entry_ca,
            commands::certificates::inspect_certificate_file,
            commands::certificates::list_certificates,
            commands::certificates::save_certificate,
            commands::certificates::get_certificate_content,
            commands::certificates::remove_certificate,
            commands::lifecycle::launch_tng,
            commands::lifecycle::stop_tng,
            commands::lifecycle::proxy_endpoint,
            commands::lifecycle::proxy_diagnostics,
            commands::call_log::list_calls,
            commands::call_log::list_call_models,
            commands::call_log::get_call_performance,
            commands::call_log::get_call,
            commands::call_log::get_call_collection_status,
            commands::call_log::flush_call_log,
            commands::cache_salt::configure_cache_salt,
            commands::cache_salt::set_cache_salt_value,
            commands::cache_salt::current_cache_salt,
            commands::lifecycle::get_status,
            commands::lifecycle::get_output,
            commands::lifecycle::export_tng_log,
            commands::settings::import_config,
            commands::settings::export_config,
            commands::settings::load_settings_cache,
            commands::settings::flush_settings_cache,
            commands::call_log::get_call_log_cleanup_settings,
            commands::call_log::save_call_log_cleanup_settings,
            commands::inference::send_inference_stream,
            commands::inference::run_agent_message,
            commands::inference::stop_inference_stream,
            commands::inference::discover_models,
            commands::settings::app_info,
            commands::settings::open_data_directory,
            commands::tng_binary::tng_binary_status,
            commands::tng_binary::select_tng_binary,
            commands::attestation::trace_begin,
            commands::attestation::trace_probe,
            commands::attestation::trace_report,
            commands::attestation::trace_inspect_bundle,
            commands::attestation_history::trace_history_list,
            commands::attestation_history::trace_history_total,
            commands::attestation_history::trace_history_latest,
            commands::attestation_history::trace_history_latest_scheduled,
            commands::attestation_history::trace_history_get,
            commands::attestation_history::trace_history_delete,
            commands::attestation::trace_history_replay,
            commands::attestation::trace_history_recheck
        ])
        .run(context)
        .expect("启动 Tauri 失败");
}
