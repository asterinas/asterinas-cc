//! TNG GUI 包装器核心逻辑。
//!
//! 与 tng 的全部交互仅通过三条稳定契约（见设计稿 §3）：
//! - 契约 A：拉起 `tng launch -c … --log-file …` 子进程
//! - 契约 B：对 `127.0.0.1:<端口>` 只读 REST 轮询
//! - 契约 C：捕获子进程 stdout/stderr
//!
//! 本 crate 不链接任何 TNG 代码，纯逻辑可脱离 webview 单独编译与测试。
//!
//! pre-TNG 反向代理与缓存盐已迁至 `pre-tng-proxy`；这里重新导出其模块与常用类型，
//! 保持既有引用路径（`confidential_inference_core::proxy::…` 等）不变。

pub mod certificates;
pub mod config;
pub mod entry_ca;
pub mod log;
pub mod models;
pub mod process;
pub mod status;

pub use pre_tng_proxy::{cache_salt, call_log, call_observer, proxy};

pub use cache_salt::{
    CacheSaltHandle, CacheSaltMode, CacheSaltPolicy, DEFAULT_COUNT_THRESHOLD,
    DEFAULT_REFRESH_MINUTES, SaltDecision, normalize_count_threshold, normalize_refresh_minutes,
};
pub use config::{
    CLIENT_RVS_URL_FIELD, PrepareError, control_port, pick_free_port, pick_free_ports,
    pick_launch_ports, prepare_config, prepare_launch, render_runtime_config,
    sanitize_user_config_for_tng, validate_user_config,
};
pub use log::BoundedLog;
pub use models::{
    ModelDescriptor, ReasoningCapability, discover_models, parse_model_catalog, parse_model_list,
};
pub use process::{ManagedChild, TngSupervisor, kill_group, spawn_managed};
pub use proxy::{ProxyHandle, ProxyRoute, start_proxy, start_proxy_with_log};
pub use status::{StatusReport, fetch_status};
