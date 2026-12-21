//! 证书管理与入口 CA 导入命令。

use base64::{Engine, engine::general_purpose::STANDARD};
use confidential_inference_core::certificates::{
    CertificateError, CertificatePreview, CertificateRecord, CertificateStore,
    MAX_CERTIFICATE_BYTES, inspect_certificate,
};
use confidential_inference_core::entry_ca::{self, ImportedEntryCa};
use serde::Serialize;
use tauri::{AppHandle, Manager};

#[derive(Serialize)]
pub(crate) struct CommandError {
    code: &'static str,
    message: String,
}

impl From<CertificateError> for CommandError {
    fn from(error: CertificateError) -> Self {
        Self {
            code: if error.is_duplicate() {
                "duplicate"
            } else if error.is_damaged() {
                "damaged"
            } else {
                "certificate"
            },
            message: error.to_string(),
        }
    }
}

fn decode_payload(content_base64: &str) -> Result<Vec<u8>, CertificateError> {
    if content_base64.len() > MAX_CERTIFICATE_BYTES.div_ceil(3) * 4 {
        return Err(CertificateError::Invalid(
            "单个文件不能超过 1 MiB，请重新选择。",
        ));
    }
    STANDARD
        .decode(content_base64)
        .map_err(|_| CertificateError::Invalid("无法读取证书文件的原始内容。"))
}

fn store(app: &AppHandle) -> Result<CertificateStore, CommandError> {
    let dir = app.path().app_data_dir().map_err(|error| CommandError {
        code: "storage",
        message: format!("无法确定本地证书目录（{error}）。"),
    })?;
    Ok(CertificateStore::new(&dir))
}

async fn run_io<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, CertificateError> + Send + 'static,
) -> Result<T, CommandError> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|_| CommandError {
            code: "storage",
            message: "本地证书操作已中断，请重试。".to_owned(),
        })?
        .map_err(Into::into)
}

/// 保存 HTTPS 入口使用的公开 CA 证书。
#[tauri::command]
pub(crate) async fn import_entry_ca(
    app: AppHandle,
    path: String,
) -> Result<ImportedEntryCa, String> {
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

/// 删除不再被引用的受管入口 CA 文件；文件不存在视为成功。
#[tauri::command]
pub(crate) async fn remove_entry_ca(app: AppHandle, id: String) -> Result<(), String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("取 app_data_dir 失败: {e}"))?;
    tauri::async_runtime::spawn_blocking(move || entry_ca::remove_entry_ca(&dir, &id))
        .await
        .map_err(|e| format!("删除入口 CA 失败: {e}"))?
}

#[tauri::command]
pub(crate) async fn inspect_certificate_file(
    name: String,
    content_base64: String,
) -> Result<String, CommandError> {
    run_io(move || inspect_certificate(&name, &decode_payload(&content_base64)?)).await
}

#[tauri::command]
pub(crate) async fn list_certificates(
    app: AppHandle,
) -> Result<Vec<CertificateRecord>, CommandError> {
    let store = store(&app)?;
    run_io(move || store.list()).await
}

#[tauri::command]
pub(crate) async fn save_certificate(
    app: AppHandle,
    name: String,
    content_base64: String,
) -> Result<CertificateRecord, CommandError> {
    let store = store(&app)?;
    run_io(move || store.save(&name, &decode_payload(&content_base64)?)).await
}

#[tauri::command]
pub(crate) async fn get_certificate_content(
    app: AppHandle,
    id: String,
) -> Result<CertificatePreview, CommandError> {
    let store = store(&app)?;
    run_io(move || store.preview(&id)).await
}

#[tauri::command]
pub(crate) async fn remove_certificate(app: AppHandle, id: String) -> Result<(), CommandError> {
    let store = store(&app)?;
    run_io(move || store.remove(&id)).await
}
