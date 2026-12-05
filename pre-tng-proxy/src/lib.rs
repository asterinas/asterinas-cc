//! 客户端 pre-TNG 反向代理库：只做「改 URL + 加盐 + 转发」。
//!
//! 本 crate 不感知 GUI、不拉起 tng、不管理证书、不轮询控制面，也不包含配置收口管线；
//! 它只把一个入站 HTTP 请求变成一次带模型 path 的上游请求。启动上游（tng）与对外
//! 绑定地址均由调用方提供。
//!
//! 与 tng 的全部交互只有一条：把请求转发到调用方指定的内部 ingress 本地监听端口。
//! 本 crate 不链接任何 tng 代码。
//!
//! 本机调用日志（sqlite）由 `call-log` feature 提供，默认关闭：关闭时相关模块与
//! 观测钩子都不参与编译。

pub mod cache_salt;
#[cfg(feature = "call-log")]
pub mod call_log;
#[cfg(feature = "call-log")]
pub mod call_observer;
pub mod proxy;

pub use cache_salt::{
    CacheSaltHandle, CacheSaltMode, CacheSaltPolicy, DEFAULT_COUNT_THRESHOLD,
    DEFAULT_REFRESH_MINUTES, SaltDecision, normalize_count_threshold, normalize_refresh_minutes,
};
#[cfg(feature = "call-log")]
pub use proxy::start_proxy_with_log;
pub use proxy::{ProxyDiagnostics, ProxyDiagnosticsSnapshot, ProxyHandle, ProxyRoute, start_proxy};
