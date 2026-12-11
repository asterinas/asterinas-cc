//! TNG 二进制状态查询与选择安装命令。

use tauri::{AppHandle, Manager, State};

use crate::resources::{
    BuildExpectation, TngBinaryStatus, compute_status, install_binary, tng_binary_path,
};
use crate::state::AppState;

/// 当前 TNG 二进制状态（未安装 / 可用 / 校验失败），含期望与实际构建。
#[tauri::command]
pub(crate) fn tng_binary_status(state: State<'_, AppState>) -> Result<TngBinaryStatus, String> {
    let status = state
        .tng_binary
        .lock()
        .map_err(|_| "TNG 二进制状态不可用".to_string())?;
    Ok(status.clone())
}

/// 校验用户选定的文件并在通过后安装为应用数据目录中的 TNG 二进制。
///
/// 校验不通过时返回可读原因，应用数据目录中的现有文件保持不变；通过后刷新
/// 进程内状态并返回新状态。
#[tauri::command]
pub(crate) async fn select_tng_binary(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<TngBinaryStatus, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("取 app_data_dir 失败: {e}"))?;
    let expectation = BuildExpectation::embedded();
    let source = std::path::PathBuf::from(&path);
    let target = tng_binary_path(&dir);

    let install_expectation = expectation.clone();
    tokio::task::spawn_blocking(move || install_binary(&source, &target, &install_expectation))
        .await
        .map_err(|e| format!("安装 TNG 二进制任务已中断: {e}"))??;

    let status = compute_status(&tng_binary_path(&dir), &expectation);
    {
        let mut guard = state
            .tng_binary
            .lock()
            .map_err(|_| "TNG 二进制状态不可用".to_string())?;
        *guard = status.clone();
    }
    Ok(status)
}
