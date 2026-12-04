//! 本机调用日志查询、清理设置与刷盘命令。

use tauri::{AppHandle, Manager, State};

use confidential_inference_core::call_log::{
    CallFilter, CallPage, CallRecord, CollectionStatus, PerformanceSummary,
};

use crate::commands::settings::{
    CallLogCleanupSettings, apply_cleanup_settings, read_call_log_cleanup_settings,
};
use crate::state::AppState;

/// Local call metadata never includes request/response bodies or credentials.
#[tauri::command]
pub(crate) async fn list_calls(
    state: State<'_, AppState>,
    filter: CallFilter,
) -> Result<CallPage, String> {
    let log = state.call_log.clone()?;
    tokio::task::spawn_blocking(move || log.list(&filter))
        .await
        .map_err(|e| format!("查询调用日志失败: {e}"))?
}

#[tauri::command]
pub(crate) async fn list_call_models(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let log = state.call_log.clone()?;
    tokio::task::spawn_blocking(move || log.list_models())
        .await
        .map_err(|e| format!("查询历史模型失败: {e}"))?
}

#[tauri::command]
pub(crate) async fn get_call_performance(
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
pub(crate) async fn get_call(
    state: State<'_, AppState>,
    id: String,
) -> Result<Option<CallRecord>, String> {
    let log = state.call_log.clone()?;
    tokio::task::spawn_blocking(move || log.get(&id))
        .await
        .map_err(|e| format!("查询调用详情失败: {e}"))?
}

#[tauri::command]
pub(crate) fn get_call_collection_status(
    state: State<'_, AppState>,
) -> Result<CollectionStatus, String> {
    Ok(state.call_log.as_ref().map_err(Clone::clone)?.status())
}

/// 尽力等待已入队的日志写入；失败不阻止应用关闭。
#[tauri::command]
pub(crate) async fn flush_call_log(state: State<'_, AppState>) -> Result<(), String> {
    let log = state.call_log.clone()?;
    tokio::task::spawn_blocking(move || log.flush())
        .await
        .map_err(|e| format!("等待调用日志写入失败: {e}"))?
}

#[tauri::command]
pub(crate) fn get_call_log_cleanup_settings(
    app: AppHandle,
) -> Result<CallLogCleanupSettings, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("取 app_data_dir 失败: {e}"))?;
    Ok(read_call_log_cleanup_settings(&dir))
}

#[tauri::command]
pub(crate) async fn save_call_log_cleanup_settings(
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
        apply_cleanup_settings(&dir, settings, |days| match &log {
            Some(log) => log.set_retention_days(days),
            None => Ok(()),
        })
    })
    .await
    .map_err(|error| error.to_string())?
}
