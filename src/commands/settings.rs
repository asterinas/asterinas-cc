//! 配置导入导出、设置缓存、客户端信息与数据目录命令。

use std::sync::Mutex as StdMutex;

use serde_json::Value;
use tauri::utils::config::{AppDirectoriesOverride, AppDirectoryOverrides, Config};
use tauri::{AppHandle, Manager, State};

use confidential_inference_core::call_log::{
    DEFAULT_RETENTION_DAYS, MAX_RETENTION_DAYS, MIN_RETENTION_DAYS, validate_retention_days,
};
use confidential_inference_core::config::apply_entry_cas;
use confidential_inference_core::{sanitize_user_config_for_tng, write_runtime_config};

use crate::state::AppState;

/// 客户端信息：版本取自编译期 `CARGO_PKG_VERSION`、操作系统取自编译期平台常量
/// （`std::env::consts::OS` 经友好名映射）。供设置页"客户端信息"展示，不写死。
#[derive(serde::Serialize)]
pub(crate) struct AppInfo {
    version: String,
    os: String,
}

#[tauri::command]
pub(crate) fn app_info() -> AppInfo {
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

pub(crate) fn configure_app_data_directory(config: &mut Config) {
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
pub(crate) async fn open_data_directory(app: AppHandle) -> Result<(), String> {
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

/// 客户端调用日志清理设置；与 TNG 设置共用同一份设置缓存文件。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CallLogCleanupSettings {
    pub(crate) enabled: bool,
    pub(crate) retention_days: u32,
}

impl CallLogCleanupSettings {
    pub(crate) fn active_retention_days(self) -> Option<u32> {
        self.enabled.then_some(self.retention_days)
    }

    fn from_cache(payload: &Value) -> Self {
        let cleanup = &payload["client"]["callLog"]["cleanup"];
        let enabled = cleanup["enabled"]
            .as_bool()
            .or_else(|| payload[LEGACY_CALL_LOG_CLEANUP_ENABLED_KEY].as_bool())
            .unwrap_or(true);
        // Below the minimum falls back to the default; above the maximum is clamped, so a
        // previously unbounded value never collapses to the default and deletes recent logs.
        let normalized_days = |value: &Value| {
            value
                .as_u64()
                .and_then(|days| u32::try_from(days).ok())
                .filter(|&days| days >= MIN_RETENTION_DAYS)
                .map(|days| days.min(MAX_RETENTION_DAYS))
        };
        let retention_days = normalized_days(&cleanup["retentionDays"])
            .or_else(|| normalized_days(&payload[LEGACY_CALL_LOG_RETENTION_DAYS_KEY]))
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

pub(crate) fn read_call_log_cleanup_settings(dir: &std::path::Path) -> CallLogCleanupSettings {
    CallLogCleanupSettings::from_cache(&read_valid_settings_cache(dir))
}

pub(crate) fn persist_call_log_cleanup_settings(
    dir: &std::path::Path,
    settings: CallLogCleanupSettings,
) -> Result<(), String> {
    validate_retention_days(settings.retention_days)?;
    let mut payload = read_valid_settings_cache(dir);
    settings.write_to_cache(&mut payload);
    write_settings_cache_file(dir, &payload)
}

/// 保存清理设置并应用到日志写线程；文件写入与写线程状态共用同一把锁。
///
/// 先应用再落盘：应用失败时缓存保持原值，不会出现"界面报失败、重启后却生效"。
pub(crate) fn apply_cleanup_settings(
    dir: &std::path::Path,
    settings: CallLogCleanupSettings,
    apply: impl Fn(Option<u32>) -> Result<(), String>,
) -> Result<(), String> {
    let _guard = SETTINGS_CACHE_WRITE_LOCK
        .lock()
        .map_err(|_| "设置缓存写入锁不可用".to_string())?;
    let previous = read_call_log_cleanup_settings(dir);
    apply(settings.active_retention_days())?;
    if let Err(error) = persist_call_log_cleanup_settings(dir, settings) {
        // Best effort: keep the writer on the value the cache still holds.
        let _ = apply(previous.active_retention_days());
        return Err(error);
    }
    Ok(())
}

/// 正常退出更新 TNG 设置，并保留同一文件中的客户端设置。
pub(crate) fn write_settings_cache_snapshot(
    dir: &std::path::Path,
    mut snapshot: Value,
) -> Result<(), String> {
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

/// 原子替换设置缓存；内容仅为前端生成的版本化快照。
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

/// 导入配置：读用户所选文件路径，返回 JSON 字符串。
#[tauri::command]
pub(crate) fn import_config(path: String) -> Result<String, String> {
    std::fs::read_to_string(&path).map_err(|e| format!("读取失败 {path}: {e}"))
}

/// 导出配置：把 JSON 写入用户所选 save 路径。
#[tauri::command]
pub(crate) fn export_config(path: String, json: String) -> Result<(), String> {
    std::fs::write(&path, json).map_err(|e| format!("写入失败 {path}: {e}"))
}

/// 读取独立设置缓存，供 GUI 启动 bootstrap 使用；缺失/损坏返回空 object。
#[tauri::command]
pub(crate) fn load_settings_cache(app: AppHandle) -> Result<Value, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("取 app_data_dir 失败: {e}"))?;
    Ok(read_settings_cache_file(&dir))
}

/// 应用正常关闭前 flush 当前设置快照。输入由前端生成；后端不解析凭据或 TNG 配置。
#[tauri::command]
pub(crate) fn flush_settings_cache(app: AppHandle, payload: Value) -> Result<(), String> {
    if let Err(message) = validate_settings_cache_payload(&payload) {
        // 该静态错误不携带 payload。
        return Err(message.to_string());
    }
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("取 app_data_dir 失败: {e}"))?;
    write_settings_cache_snapshot(&dir, payload)
}

/// 仅保存 TNG 配置到磁盘（不 spawn）。
#[tauri::command]
pub(crate) async fn save_config(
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

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::{Value, json};

    use super::{
        CallLogCleanupSettings, SETTINGS_CACHE_FILE, apply_cleanup_settings,
        configure_app_data_directory, persist_call_log_cleanup_settings,
        read_call_log_cleanup_settings, read_settings_cache_file, write_settings_cache_file,
        write_settings_cache_snapshot,
    };
    use crate::test_support::test_dir;

    #[test]
    fn primary_app_uses_a_plain_data_directory() {
        let mut config = tauri::utils::config::Config {
            identifier: "com.confidential-inference.client".into(),
            ..Default::default()
        };
        configure_app_data_directory(&mut config);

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
        configure_app_data_directory(&mut config);

        assert!(config.app.app_directories_override.is_none());
    }

    #[test]
    fn migrates_disabled_call_log_cleanup_when_saving_tng_settings() {
        let dir = test_dir("cleanup-settings-migration");
        let defaults = read_call_log_cleanup_settings(&dir);
        assert_eq!(defaults.active_retention_days(), Some(30));
        let initial = json!({
            "schemaVersion": 1,
            "tng": { "apiKey": "fixture" },
            "callLogCleanupEnabled": false,
            "callLogRetentionDays": 14,
        });
        write_settings_cache_file(&dir, &initial).unwrap();
        let legacy = read_call_log_cleanup_settings(&dir);
        assert_eq!(legacy.active_retention_days(), None);
        assert_eq!(legacy.retention_days, 14);

        let snapshot = json!({ "schemaVersion": 1, "tng": { "apiKey": "updated" } });
        write_settings_cache_snapshot(&dir, snapshot.clone()).unwrap();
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
        assert_eq!(read_call_log_cleanup_settings(&dir), legacy);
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
        let current = read_call_log_cleanup_settings(&dir);
        assert_eq!(current.active_retention_days(), None);
        assert_eq!(current.retention_days, 21);

        let updated = CallLogCleanupSettings {
            enabled: true,
            ..current
        };
        persist_call_log_cleanup_settings(&dir, updated).unwrap();
        let stored = read_settings_cache_file(&dir);
        assert_eq!(stored["tng"], initial["tng"]);
        let invalid = CallLogCleanupSettings {
            retention_days: 6,
            ..updated
        };
        assert!(persist_call_log_cleanup_settings(&dir, invalid).is_err());

        let snapshot = json!({ "schemaVersion": 1, "tng": { "apiKey": "updated" } });
        write_settings_cache_snapshot(&dir, snapshot).unwrap();
        let mut expected = initial["client"].clone();
        expected["callLog"]["cleanup"]["enabled"] = true.into();
        assert_eq!(read_settings_cache_file(&dir)["client"], expected);
        assert_eq!(read_call_log_cleanup_settings(&dir), updated);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn out_of_range_retention_is_clamped_instead_of_reset_to_the_default() {
        let dir = test_dir("cleanup-retention-clamp");
        let initial = json!({
            "schemaVersion": 1,
            "client": {
                "callLog": { "cleanup": { "enabled": true, "retentionDays": 4_294_967_295u32 } },
            },
        });
        write_settings_cache_file(&dir, &initial).unwrap();

        let settings = read_call_log_cleanup_settings(&dir);
        assert_eq!(settings.active_retention_days(), Some(3650));

        // The next settings write persists the normalized value.
        write_settings_cache_snapshot(&dir, json!({"schemaVersion": 1, "tng": {"apiKey": "x"}}))
            .unwrap();
        assert_eq!(
            read_settings_cache_file(&dir)["client"]["callLog"]["cleanup"]["retentionDays"],
            json!(3650)
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn saving_retention_above_the_maximum_is_rejected() {
        let dir = test_dir("cleanup-retention-max");
        let too_long = CallLogCleanupSettings {
            enabled: true,
            retention_days: 3651,
        };
        assert!(persist_call_log_cleanup_settings(&dir, too_long).is_err());
        let at_limit = CallLogCleanupSettings {
            enabled: true,
            retention_days: 3650,
        };
        assert!(persist_call_log_cleanup_settings(&dir, at_limit).is_ok());
        assert_eq!(read_call_log_cleanup_settings(&dir), at_limit);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn failing_to_apply_keeps_the_saved_cleanup_settings() {
        let dir = test_dir("cleanup-apply-failure");
        let initial = CallLogCleanupSettings {
            enabled: true,
            retention_days: 30,
        };
        persist_call_log_cleanup_settings(&dir, initial).unwrap();

        let error = apply_cleanup_settings(
            &dir,
            CallLogCleanupSettings {
                enabled: true,
                retention_days: 7,
            },
            |_| Err("日志写入线程已停止".to_string()),
        )
        .unwrap_err();
        assert_eq!(error, "日志写入线程已停止");
        assert_eq!(read_call_log_cleanup_settings(&dir), initial);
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
}
