//! `cinfer-proxy`：不依赖 GUI 的独立 pre-TNG 反向代理入口。
//!
//! 只做「监听 → 改 URL → 加盐 → 转发」：不拉起 tng、不管理证书、不记录调用日志、
//! 不代理模型发现（模型清单请绕过本进程直接访问 envoy-capi）。

use std::process::ExitCode;
use std::sync::Arc;

use pre_tng_proxy::cache_salt::{
    DEFAULT_COUNT_THRESHOLD, DEFAULT_REFRESH_MINUTES, MAX_REFRESH_MINUTES, MIN_REFRESH_MINUTES,
};
use pre_tng_proxy::{
    CacheSaltHandle, CacheSaltMode, CacheSaltPolicy, ProxyHandle, ProxyRoute, start_proxy,
};

pub const USAGE: &str = "\
cinfer-proxy — 独立 pre-TNG 反向代理（不依赖 GUI）

用法：
  cinfer-proxy --listen <host:port> --upstream <host:port> --remote-host <host[:port]> [盐参数]

必需参数：
  --listen <host:port>        对外监听地址；host 仅支持 127.0.0.1 或 0.0.0.0，
                              端口给 0 表示由系统分配（实际端口打印到 stderr）
  --upstream <host:port>      上游（tng 内部 ingress）地址；host 仅支持 127.0.0.1 或 localhost
  --remote-host <host[:port]> 转发时使用的 Host 头。须填网关 IP[:端口]，不能填本机地址，
                              否则 tng 会判定为 recursion 并返回 400

盐参数（缺省完全不介入请求体）：
  --cache-salt <value>        固定盐，进入添加模式（请求已有 cache_salt 时原样保留）
  --cache-salt-mode <mode>    盐模式：ignore / add / overwrite，缺省 add
  --cache-salt-random [分钟]  使用随机盐并按周期轮换，缺省 30 分钟

边界：
  - 不拉起、不监控 tng：请先自行启动 tng，并把其内部 ingress 端口作为 --upstream。
  - 不代理模型发现：模型清单请绕过本进程直接访问 envoy-capi 获取。
  - 不记录调用日志：不创建日志数据库，也不输出单次请求的元数据。
  - 收到 SIGINT / SIGTERM 后停止监听并以退出码 0 退出。
";

/// 一次运行所需的全部配置。
#[derive(Debug, PartialEq, Eq)]
pub struct Config {
    pub listen_host: String,
    pub listen_port: u16,
    pub upstream_port: u16,
    pub remote_host: String,
    pub salt: SaltConfig,
}

/// 盐姿态：缺省不介入，显式参数才启用。
#[derive(Debug, PartialEq, Eq)]
pub enum SaltConfig {
    Ignore,
    Fixed { value: String, mode: CacheSaltMode },
    Random { minutes: u32 },
}

/// 解析结果：打印用法，或进入服务。
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Help,
    Serve(Config),
}

impl SaltConfig {
    fn policy(&self) -> CacheSaltPolicy {
        match self {
            SaltConfig::Ignore => CacheSaltPolicy::ignore(),
            SaltConfig::Fixed { mode, .. } => CacheSaltPolicy {
                mode: *mode,
                timer_enabled: false,
                refresh_minutes: DEFAULT_REFRESH_MINUTES,
                count_enabled: false,
                count_threshold: DEFAULT_COUNT_THRESHOLD,
            },
            SaltConfig::Random { minutes } => CacheSaltPolicy {
                mode: CacheSaltMode::Add,
                timer_enabled: true,
                refresh_minutes: *minutes,
                count_enabled: false,
                count_threshold: DEFAULT_COUNT_THRESHOLD,
            },
        }
    }

    fn fixed_value(&self) -> Option<&str> {
        match self {
            SaltConfig::Fixed { value, .. } => Some(value),
            _ => None,
        }
    }
}

pub fn parse_args<I>(args: I) -> Result<Action, String>
where
    I: IntoIterator<Item = String>,
{
    let args: Vec<String> = args.into_iter().collect();
    let mut listen: Option<String> = None;
    let mut upstream: Option<String> = None;
    let mut remote_host: Option<String> = None;
    let mut salt_value: Option<String> = None;
    let mut salt_mode: Option<String> = None;
    let mut salt_random: Option<Option<String>> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return Ok(Action::Help),
            "--listen" => listen = Some(take_value(&args, &mut i, "--listen")?),
            "--upstream" => upstream = Some(take_value(&args, &mut i, "--upstream")?),
            "--remote-host" => remote_host = Some(take_value(&args, &mut i, "--remote-host")?),
            "--cache-salt" => salt_value = Some(take_value(&args, &mut i, "--cache-salt")?),
            "--cache-salt-mode" => {
                salt_mode = Some(take_value(&args, &mut i, "--cache-salt-mode")?)
            }
            "--cache-salt-random" => {
                // 周期可省略；只有下一项不是参数时才当作周期消费。
                match args.get(i + 1).filter(|next| !next.starts_with("--")) {
                    Some(minutes) => {
                        salt_random = Some(Some(minutes.clone()));
                        i += 2;
                    }
                    None => {
                        salt_random = Some(None);
                        i += 1;
                    }
                }
            }
            other => return Err(format!("未知参数: {other}")),
        }
    }

    let listen = listen.ok_or("缺少必需参数 --listen")?;
    let (listen_host, listen_port) = parse_host_port(&listen, "--listen")?;
    if listen_host != "127.0.0.1" && listen_host != "0.0.0.0" {
        return Err(format!(
            "--listen 的 host 仅支持 127.0.0.1 或 0.0.0.0，得到 {listen_host:?}"
        ));
    }

    let upstream = upstream.ok_or("缺少必需参数 --upstream")?;
    let (upstream_host, upstream_port) = parse_host_port(&upstream, "--upstream")?;
    if upstream_host != "127.0.0.1" && upstream_host != "localhost" {
        return Err(format!(
            "--upstream 的 host 仅支持 127.0.0.1 或 localhost（反代只连本机内部 ingress），\
             得到 {upstream_host:?}"
        ));
    }
    if upstream_port == 0 {
        return Err("--upstream 的端口须在 1..=65535".to_string());
    }

    let remote_host = remote_host.ok_or("缺少必需参数 --remote-host")?;
    if remote_host.trim().is_empty() {
        return Err("--remote-host 不能为空".to_string());
    }

    let mode = match salt_mode.as_deref() {
        Some(raw) => Some(parse_salt_mode(raw)?),
        None => None,
    };
    let salt = resolve_salt(salt_value, mode, salt_random)?;

    Ok(Action::Serve(Config {
        listen_host,
        listen_port,
        upstream_port,
        remote_host,
        salt,
    }))
}

fn take_value(args: &[String], i: &mut usize, flag: &str) -> Result<String, String> {
    let value = args
        .get(*i + 1)
        .filter(|value| !value.starts_with("--"))
        .ok_or_else(|| format!("{flag} 需要一个值"))?;
    *i += 2;
    Ok(value.clone())
}

fn parse_host_port(raw: &str, flag: &str) -> Result<(String, u16), String> {
    let (host, port) = raw
        .rsplit_once(':')
        .ok_or_else(|| format!("{flag} 需要 host:port 形式，得到 {raw:?}"))?;
    if host.is_empty() {
        return Err(format!("{flag} 缺少 host，得到 {raw:?}"));
    }
    let port: u16 = port
        .parse()
        .map_err(|_| format!("{flag} 的端口无效，得到 {port:?}"))?;
    Ok((host.to_string(), port))
}

fn parse_salt_mode(raw: &str) -> Result<CacheSaltMode, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "ignore" => Ok(CacheSaltMode::Ignore),
        "add" => Ok(CacheSaltMode::Add),
        "overwrite" => Ok(CacheSaltMode::Overwrite),
        other => Err(format!(
            "--cache-salt-mode 仅支持 ignore / add / overwrite，得到 {other:?}"
        )),
    }
}

fn resolve_salt(
    value: Option<String>,
    mode: Option<CacheSaltMode>,
    random: Option<Option<String>>,
) -> Result<SaltConfig, String> {
    if random.is_some() && value.is_some() {
        return Err("--cache-salt-random 与 --cache-salt 不能同时使用".to_string());
    }
    if let Some(minutes) = random {
        let minutes = match minutes {
            Some(raw) => raw
                .trim()
                .parse::<i64>()
                .ok()
                .filter(|value| (MIN_REFRESH_MINUTES..=MAX_REFRESH_MINUTES).contains(value))
                .ok_or_else(|| {
                    format!(
                        "--cache-salt-random 的周期须为 {MIN_REFRESH_MINUTES}..={MAX_REFRESH_MINUTES} 分钟，\
                         得到 {raw:?}"
                    )
                })? as u32,
            None => DEFAULT_REFRESH_MINUTES,
        };
        return Ok(SaltConfig::Random { minutes });
    }
    if let Some(value) = value {
        let mode = mode.unwrap_or(CacheSaltMode::Add);
        if mode == CacheSaltMode::Ignore {
            return Err("--cache-salt-mode ignore 与 --cache-salt 冲突".to_string());
        }
        return Ok(SaltConfig::Fixed { value, mode });
    }
    if let Some(mode) = mode
        && mode != CacheSaltMode::Ignore
    {
        return Err("--cache-salt-mode 需要与 --cache-salt 一起使用".to_string());
    }
    Ok(SaltConfig::Ignore)
}

/// 按配置起反代并返回运行句柄；调用方负责在退出时 `stop()`。
pub async fn start(config: Config) -> Result<ProxyHandle, String> {
    let policy = config.salt.policy();
    let fixed_value = config.salt.fixed_value().map(str::to_owned);
    let route = ProxyRoute {
        out_host: config.listen_host,
        out_port: config.listen_port,
        internal_port: config.upstream_port,
        remote_host: config.remote_host,
        // 模型发现不由本进程代理：固定为 None，`GET /v1/models` 走明确的失败闭合分支。
        models_origin: None,
        models_ca_files: Vec::new(),
    };

    let salt = Arc::new(CacheSaltHandle::new(policy));
    if let Some(value) = fixed_value {
        salt.set_value(value);
    }
    start_proxy(vec![route], salt).await
}

/// 前台运行直到收到 SIGINT / SIGTERM。
pub async fn serve(config: Config) -> Result<(), String> {
    let upstream_port = config.upstream_port;
    let remote_host = config.remote_host.clone();
    let handle = start(config).await?;
    for (host, port) in handle.endpoints() {
        eprintln!("cinfer-proxy: listening on {host}:{port}");
    }
    eprintln!("cinfer-proxy: upstream 127.0.0.1:{upstream_port} host-header {remote_host}");
    eprintln!("cinfer-proxy: 模型发现请直连 envoy-capi；本进程不代理 /v1/models");

    wait_for_shutdown().await;
    handle.stop().await;
    eprintln!("cinfer-proxy: stopped");
    Ok(())
}

pub async fn wait_for_shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut terminate = match signal(SignalKind::terminate()) {
            Ok(signal) => signal,
            Err(error) => {
                eprintln!("cinfer-proxy: 无法安装 SIGTERM 处理器: {error}");
                let _ = tokio::signal::ctrl_c().await;
                return;
            }
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

/// 解析命令行并以 `ExitCode` 表达结果，供二进制入口使用。
pub fn run_with_args<I>(args: I) -> ExitCode
where
    I: IntoIterator<Item = String>,
{
    let action = match parse_args(args) {
        Ok(action) => action,
        Err(error) => {
            eprintln!("cinfer-proxy: {error}");
            eprintln!("使用 --help 查看用法");
            return ExitCode::FAILURE;
        }
    };
    match action {
        Action::Help => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Action::Serve(config) => {
            let runtime = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    eprintln!("cinfer-proxy: 无法创建运行时: {error}");
                    return ExitCode::FAILURE;
                }
            };
            match runtime.block_on(serve(config)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("cinfer-proxy: {error}");
                    ExitCode::FAILURE
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|item| (*item).to_string()).collect()
    }

    fn base() -> Vec<&'static str> {
        vec![
            "--listen",
            "127.0.0.1:8080",
            "--upstream",
            "127.0.0.1:34567",
            "--remote-host",
            "10.0.0.1:30090",
        ]
    }

    fn parse_ok(extra: &[&str]) -> Config {
        let mut list = base();
        list.extend_from_slice(extra);
        match parse_args(args(&list)).unwrap() {
            Action::Serve(config) => config,
            Action::Help => panic!("expected serve"),
        }
    }

    #[test]
    fn help_short_circuits_before_validation() {
        assert_eq!(parse_args(args(&["--help"])).unwrap(), Action::Help);
        assert_eq!(parse_args(args(&["-h"])).unwrap(), Action::Help);
    }

    #[test]
    fn missing_required_arguments_are_named() {
        let error = parse_args(args(&["--listen", "127.0.0.1:8080"])).unwrap_err();
        assert!(error.contains("--upstream"), "{error}");
        let error = parse_args(args(&[
            "--listen",
            "127.0.0.1:8080",
            "--upstream",
            "127.0.0.1:34567",
        ]))
        .unwrap_err();
        assert!(error.contains("--remote-host"), "{error}");
    }

    #[test]
    fn listen_host_is_limited_to_loopback_or_any() {
        let error = parse_args(args(&[
            "--listen",
            "192.168.1.5:8080",
            "--upstream",
            "127.0.0.1:34567",
            "--remote-host",
            "10.0.0.1",
        ]))
        .unwrap_err();
        assert!(error.contains("127.0.0.1"), "{error}");
        assert!(error.contains("0.0.0.0"), "{error}");
    }

    #[test]
    fn any_host_and_ephemeral_port_are_accepted() {
        let config = parse_args(args(&[
            "--listen",
            "0.0.0.0:0",
            "--upstream",
            "localhost:34567",
            "--remote-host",
            "10.0.0.1",
        ]))
        .unwrap();
        assert_eq!(
            config,
            Action::Serve(Config {
                listen_host: "0.0.0.0".to_string(),
                listen_port: 0,
                upstream_port: 34567,
                remote_host: "10.0.0.1".to_string(),
                salt: SaltConfig::Ignore,
            })
        );
    }

    #[test]
    fn upstream_host_is_limited_to_loopback() {
        let error = parse_args(args(&[
            "--listen",
            "127.0.0.1:8080",
            "--upstream",
            "10.0.0.5:34567",
            "--remote-host",
            "10.0.0.1",
        ]))
        .unwrap_err();
        assert!(error.contains("--upstream"), "{error}");
    }

    #[test]
    fn salt_defaults_to_ignoring_the_body() {
        assert_eq!(parse_ok(&[]).salt, SaltConfig::Ignore);
    }

    #[test]
    fn fixed_salt_uses_add_mode_by_default() {
        assert_eq!(
            parse_ok(&["--cache-salt", "s1"]).salt,
            SaltConfig::Fixed {
                value: "s1".to_string(),
                mode: CacheSaltMode::Add,
            }
        );
    }

    #[test]
    fn overwrite_mode_is_honoured() {
        assert_eq!(
            parse_ok(&["--cache-salt", "s1", "--cache-salt-mode", "overwrite"]).salt,
            SaltConfig::Fixed {
                value: "s1".to_string(),
                mode: CacheSaltMode::Overwrite,
            }
        );
    }

    #[test]
    fn random_salt_defaults_to_thirty_minutes() {
        assert_eq!(
            parse_ok(&["--cache-salt-random"]).salt,
            SaltConfig::Random { minutes: 30 }
        );
    }

    #[test]
    fn random_salt_accepts_an_explicit_period() {
        assert_eq!(
            parse_ok(&["--cache-salt-random", "5"]).salt,
            SaltConfig::Random { minutes: 5 }
        );
        // 周期后紧跟另一个参数时不消费它。
        let config = parse_ok(&["--cache-salt-random", "--cache-salt-mode", "ignore"]);
        assert_eq!(config.salt, SaltConfig::Random { minutes: 30 });
    }

    #[test]
    fn random_salt_rejects_out_of_range_periods() {
        let error = parse_args(args(&[
            "--listen",
            "127.0.0.1:8080",
            "--upstream",
            "127.0.0.1:34567",
            "--remote-host",
            "10.0.0.1",
            "--cache-salt-random",
            "0",
        ]))
        .unwrap_err();
        assert!(error.contains("--cache-salt-random"), "{error}");
    }

    #[test]
    fn salt_value_and_random_are_mutually_exclusive() {
        let error = parse_args(args(&[
            "--listen",
            "127.0.0.1:8080",
            "--upstream",
            "127.0.0.1:34567",
            "--remote-host",
            "10.0.0.1",
            "--cache-salt",
            "s1",
            "--cache-salt-random",
        ]))
        .unwrap_err();
        assert!(error.contains("不能同时使用"), "{error}");
    }

    #[test]
    fn mode_without_value_is_rejected_unless_ignore() {
        let error = parse_args(args(&[
            "--listen",
            "127.0.0.1:8080",
            "--upstream",
            "127.0.0.1:34567",
            "--remote-host",
            "10.0.0.1",
            "--cache-salt-mode",
            "add",
        ]))
        .unwrap_err();
        assert!(error.contains("--cache-salt"), "{error}");
        assert_eq!(
            parse_ok(&["--cache-salt-mode", "ignore"]).salt,
            SaltConfig::Ignore
        );
    }

    #[test]
    fn unknown_flags_are_rejected() {
        let error = parse_args(args(&["--nope"])).unwrap_err();
        assert!(error.contains("--nope"), "{error}");
    }

    #[test]
    fn usage_documents_remote_host_and_model_discovery_boundaries() {
        // `--remote-host` 的语义不直观：填错会收到 tng 的 400 recursion。
        assert!(
            USAGE.contains("--remote-host"),
            "usage 须列出 --remote-host"
        );
        assert!(
            USAGE.contains("网关 IP[:端口]"),
            "usage 须说明 --remote-host 填什么"
        );
        assert!(
            USAGE.contains("不能填本机地址"),
            "usage 须警示不要填本机地址"
        );
        // 模型发现不由本进程代理，须在用法里直说。
        assert!(
            USAGE.contains("envoy-capi"),
            "usage 须指引模型发现直连 capi"
        );
        assert!(
            USAGE.contains("不记录调用日志"),
            "usage 须声明不记录调用日志"
        );
    }

    #[test]
    fn help_returns_success() {
        assert_eq!(run_with_args(args(&["--help"])), ExitCode::SUCCESS);
    }
}
