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
use resources::{resolve_resource_bin, tng_nora_resource_name, tng_ra_resource_name};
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
            commands::settings::save_config,
            commands::inference::send_inference_stream,
            commands::inference::run_agent_message,
            commands::inference::stop_inference_stream,
            commands::inference::list_models,
            commands::settings::app_info,
            commands::settings::open_data_directory
        ])
        .run(context)
        .expect("启动 Tauri 失败");
}
