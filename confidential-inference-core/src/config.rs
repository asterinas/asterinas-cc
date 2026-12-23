//! 配置契约：解析用户提供的 TNG JSON 并做安全收口，写盘前供启动流程使用。
//!
//! 安全收口（设计稿 D2 + 变更 auto-manage-control-port）：
//! - `control_interface.restful` 由 客户端 自有：host 强制 `127.0.0.1`、port 由 客户端 在
//!   启动时自动选取空闲回环端口注入，覆写用户的任何输入；前端/用户配置不再携带它。
//! - 用户其余字段（`control_interface` 同级如 `ttrpc`、顶层 `extra`、ingress/egress）原样保留。

use serde::Deserialize;
use serde_json::Value;
use std::fmt;
use std::io;
use std::net::TcpListener;
use std::path::Path;

/// 回环地址。控制面强制绑定于此，避免无鉴权接口暴露到外部网卡。
const LOCALHOST: &str = "127.0.0.1";

/// 用户可编辑服务端口的有效整数域。前端同名 `PORT_MIN/PORT_MAX` 保持一致。
const PORT_MIN: u64 = 1;
const PORT_MAX: u64 = 65535;

/// 管控面由 客户端 自管、端口不对用户暴露：端口由 `pick_free_ports` 批取（绑定
/// `127.0.0.1:0` 占住再放）后交给启动流程注入传给 tng 的配置。该端口随后由 `PortCell`
/// 持有供控制面轮询。单端口取号 `pick_free_port` 退化为批取 1 个，保留以兼容既有调用点。
pub fn pick_free_port() -> io::Result<u16> {
    Ok(pick_free_ports(1)?[0])
}

/// 批取 n 个回环端口：顺序 `bind` n 个 `127.0.0.1:0` listener 并同时持住、收齐端口后
/// 统一 `drop` 整批释放。因 n 个 listener 同时持在、OS 不会把同一端口分配给两个在用
/// listener，返回的 n 个端口必然两两互不相同——从根上消除单点"取号即放"的取号重复。
pub fn pick_free_ports(n: usize) -> io::Result<Vec<u16>> {
    let mut listeners = Vec::with_capacity(n);
    let mut ports = Vec::with_capacity(n);
    for _ in 0..n {
        let l = TcpListener::bind(("127.0.0.1", 0))?;
        ports.push(l.local_addr()?.port());
        listeners.push(l);
    }
    drop(listeners); // 整批释放
    Ok(ports)
}

#[derive(Debug)]
pub enum PrepareError {
    /// JSON 解析失败（serde 层）。
    InvalidJson(serde_json::Error),
    /// 配置根不是 JSON 对象。
    RootNotObject,
    /// ingress 配置 tng 必然在加载期拒绝（如 mapping 的 out.host 缺失/非 IPv4），
    /// 在拉起 tng 前拦截，避免 tng 加载即崩、控制面永不绑定、状态卡恒"关停"。
    IngressInvalid(String),
}

impl fmt::Display for PrepareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PrepareError::InvalidJson(e) => write!(f, "JSON 解析失败: {e}"),
            PrepareError::RootNotObject => write!(f, "配置根须为 JSON 对象"),
            PrepareError::IngressInvalid(msg) => write!(f, "ingress 配置不可启动: {msg}"),
        }
    }
}

impl std::error::Error for PrepareError {}

/// 前端 GUI 侧全局 RVS 地址字段。仅属于用户/设置态，不进 tng 配置 schema。
pub const CLIENT_RVS_URL_FIELD: &str = "client_rvs_url";
const ENTRY_CA_FIELD: &str = "client_entry_ca";

#[derive(serde::Deserialize)]
struct EntryCaBinding {
    id: String,
    origin: String,
}

/// Normalize an HTTPS origin for CA matching: lowercase, trim, and treat an
/// omitted port as the scheme default 443 so `https://host` and
/// `https://host:443` compare equal.
fn normalize_https_origin(origin: &str) -> Option<String> {
    let origin = origin.trim().to_ascii_lowercase();
    let authority = origin.strip_prefix("https://")?;
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    if host.is_empty()
        || !host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'))
    {
        return None;
    }
    match port {
        Some(port) => {
            let port: u16 = port.parse().ok()?;
            if port == 0 {
                return None;
            }
            Some(format!("https://{host}:{port}"))
        }
        None => Some(format!("https://{host}:443")),
    }
}

/// Resolve local CA references before writing the TNG config or starting the proxy.
pub fn apply_entry_cas(config: &mut Value, app_data: &Path) -> Result<(), PrepareError> {
    let Some(entries) = config.get_mut("add_ingress").and_then(Value::as_array_mut) else {
        return Ok(());
    };
    for entry in entries {
        let Some(binding) = entry.get(ENTRY_CA_FIELD) else {
            continue;
        };
        let binding = EntryCaBinding::deserialize(binding)
            .map_err(|_| PrepareError::IngressInvalid("自定义入口 CA 引用无效".to_string()))?;
        let origin = read_models_origin(entry).unwrap_or_default();
        let matching_https_origin = normalize_https_origin(&origin)
            .zip(normalize_https_origin(&binding.origin))
            .is_some_and(|(origin, bound)| origin == bound);
        if !matching_https_origin {
            return Err(PrepareError::IngressInvalid(
                "自定义 CA 与当前 HTTPS 入口不匹配，请重新选择证书".to_string(),
            ));
        }
        let path = crate::entry_ca::resolve_entry_ca(app_data, &binding.id)
            .map_err(PrepareError::IngressInvalid)?;
        let path = path.to_str().ok_or_else(|| {
            PrepareError::IngressInvalid("自定义入口 CA 路径无法编码为 UTF-8".to_string())
        })?;
        entry["ohttp"]["tls_ca_certs"] = serde_json::json!([path]);
        entry
            .as_object_mut()
            .expect("ingress CA reference is an object")
            .remove(ENTRY_CA_FIELD);
    }
    Ok(())
}

/// 移除只属于客户端的配置字段，生成可写入 TNG 的配置。
pub fn sanitize_user_config_for_tng(user_json: &str) -> Result<Value, PrepareError> {
    let mut config = validate_user_config(user_json)?;
    let root = config.as_object_mut().expect("已校验配置根为对象");
    root.remove(CLIENT_RVS_URL_FIELD);
    root.remove("client_evidence_ca_id");
    Ok(config)
}

/// 校验用户侧配置：JSON 解析 + 根对象 + 用户端口校验。不要求、不校验
/// `control_interface.restful`——管控面由 客户端 在启动时注入（见 `prepare_config`）。
/// 供 `save_config` 持久化"不含 restful"的用户侧配置。
pub fn validate_user_config(user_json: &str) -> Result<Value, PrepareError> {
    let v: Value = serde_json::from_str(user_json).map_err(PrepareError::InvalidJson)?;
    let root = if v.is_object() {
        v.as_object().expect("checked above")
    } else {
        return Err(PrepareError::RootNotObject);
    };
    validate_user_ports(root)?;
    Ok(v)
}

/// 校验用户侧三类可编辑端口：outward 必填、mapping out 必填、http_proxy dst_filters 可选。
/// 该函数供保存/导入/拉起前共用，保证高级 JSON 绕过 UI 也不能产生非法端口。
fn validate_user_ports(root: &serde_json::Map<String, Value>) -> Result<(), PrepareError> {
    let Some(entries) = root.get("add_ingress").and_then(Value::as_array) else {
        return Ok(());
    };
    for (i, entry) in entries.iter().enumerate() {
        let at = |field: &str| format!("add_ingress[{i}].{field}");
        let obj = entry.as_object();

        // 反代对外端口是 客户端 自身就直接绑定的必填端口；缺失不再回退默认。
        match obj.and_then(|o| o.get("client_outward")) {
            Some(job) => required_port(job.get("port"), &at("client_outward.port"))?,
            None => {
                return Err(
                    PortError::new(at("client_outward.port"), PortErrorKind::Missing).into(),
                );
            }
        }

        if let Some(m) = obj
            .and_then(|o| o.get("mapping"))
            .and_then(Value::as_object)
        {
            if let Some(rules) = m.get("rules").and_then(Value::as_array) {
                for (j, rule) in rules.iter().enumerate() {
                    if let Some(out) = rule.get("out").and_then(Value::as_object) {
                        required_port(
                            out.get("port"),
                            &at(&format!("mapping.rules[{j}].out.port")),
                        )?;
                    } else {
                        return Err(PortError::new(
                            at(&format!("mapping.rules[{j}].out.port")),
                            PortErrorKind::Missing,
                        )
                        .into());
                    }
                }
            } else if let Some(out) = m.get("out").and_then(Value::as_object) {
                required_port(out.get("port"), &at("mapping.out.port"))?;
            } else {
                return Err(PortError::new(at("mapping.out.port"), PortErrorKind::Missing).into());
            }
        }

        if let Some(h) = obj
            .and_then(|o| o.get("http_proxy"))
            .and_then(Value::as_object)
            && let Some(filters) = h.get("dst_filters")
        {
            if let Some(arr) = filters.as_array() {
                for (j, filter) in arr.iter().enumerate() {
                    if let Some(f) = filter.as_object() {
                        optional_port(
                            f.get("port"),
                            &at(&format!("http_proxy.dst_filters[{j}].port")),
                        )?;
                    }
                }
            } else if let Some(f) = filters.as_object() {
                optional_port(f.get("port"), &at("http_proxy.dst_filters[0].port"))?;
            }
        }
    }
    Ok(())
}

enum PortErrorKind {
    Missing,
    Invalid,
}

struct PortError {
    location: String,
    kind: PortErrorKind,
}

impl PortError {
    fn new(location: String, kind: PortErrorKind) -> Self {
        Self { location, kind }
    }
}

impl From<PortError> for PrepareError {
    fn from(e: PortError) -> Self {
        PrepareError::IngressInvalid(match e.kind {
            PortErrorKind::Missing => format!(
                "{} 缺失（须为 {}~{} 的整数端口）",
                e.location, PORT_MIN, PORT_MAX
            ),
            PortErrorKind::Invalid => {
                format!("{} 须为 {}~{} 的整数端口", e.location, PORT_MIN, PORT_MAX)
            }
        })
    }
}

fn required_port(value: Option<&Value>, at: &str) -> Result<(), PrepareError> {
    let Some(value) = value else {
        return Err(PortError::new(at.to_string(), PortErrorKind::Missing).into());
    };
    valid_port(value, at)
}

fn optional_port(value: Option<&Value>, at: &str) -> Result<(), PrepareError> {
    if value.is_none() {
        return Ok(());
    }
    valid_port(value.expect("checked Some"), at)
}

fn valid_port(value: &Value, at: &str) -> Result<(), PrepareError> {
    let ok = value
        .as_u64()
        .is_some_and(|n| (PORT_MIN..=PORT_MAX).contains(&n));
    if ok {
        Ok(())
    } else {
        Err(PortError::new(at.to_string(), PortErrorKind::Invalid).into())
    }
}

/// 在 `validate_user_config` 基础上注入/覆盖
/// `control_interface.restful = { "host": "127.0.0.1", "port": control_port }`，
/// 各 ingress 条目的本地监听 `host=127.0.0.1`+`port=自动空闲端口`（覆盖用户；
/// 当前 GUI 配置仅有一条 ingress，该 helper 仍按数组逐条处理），并剥离
/// 客户端 侧"反代对外绑定"字段（不进 tng 配置）。仅返回 tng 绑定的配置（路由被丢弃）。
pub fn prepare_config(user_json: &str, control_port: u16) -> Result<Value, PrepareError> {
    // 测试/诊断便利入口：自行批取各 ingress 内部端口（启动路径 `launch_tng` 经
    // `pick_launch_ports` 批探测并先验避让对外端口，不走此处的简单批取）。
    let n = ingress_count(user_json)?;
    let internal = pick_free_ports(n)
        .map_err(|e| PrepareError::IngressInvalid(format!("无法分配内部端口: {e}")))?;
    prepare_launch(user_json, control_port, &internal).map(|(v, _, _)| v)
}

/// 用户配置中 `add_ingress` 的条数（缺失或非数组视为 0）。
fn ingress_count(user_json: &str) -> Result<usize, PrepareError> {
    let v = validate_user_config(user_json)?;
    Ok(v.get("add_ingress")
        .and_then(|a| a.as_array())
        .map(|a| a.len())
        .unwrap_or(0))
}

/// 同 `prepare_config`，但额外返回各 ingress 条目的反代路由（带内部端口）供 `launch_tng`
/// 启动反代，并返回本次启动是否需要远程证明版（RA 版）tng：当前唯一 ingress 开启远程证明
/// （`no_ra` 非 `true`，见 `ra_required`；底层 helper 仍按数组扫描）即须用 RA 版二进制。tng 绑定的配置不再含反代
/// 对外绑定字段；ingress 本地监听为注入的内部端口。
pub fn prepare_launch(
    user_json: &str,
    control_port: u16,
    internal_ports: &[u16],
) -> Result<(Value, Vec<crate::proxy::ProxyRoute>, bool), PrepareError> {
    let mut v = sanitize_user_config_for_tng(user_json)?;
    let root = v.as_object_mut().expect("已校验配置根为对象");
    let ra_required = ra_required(root);

    // control_interface.restful 注入
    let ci = root
        .entry("control_interface")
        .or_insert_with(|| Value::Object(serde_json::Map::new()));
    if !ci.is_object() {
        *ci = Value::Object(serde_json::Map::new());
    }
    let ci_obj = ci.as_object_mut().expect("control_interface 现为对象");
    let restful = ci_obj
        .entry("restful")
        .or_insert_with(|| Value::Object(serde_json::Map::new()));
    if !restful.is_object() {
        *restful = Value::Object(serde_json::Map::new());
    }
    let restful_obj = restful.as_object_mut().expect("restful 现为对象");
    restful_obj.insert("host".to_string(), Value::String(LOCALHOST.to_string()));
    restful_obj.insert("port".to_string(), Value::from(control_port));

    // 客户端不承载 egress（见变更 lock-ingress-ohttp-drop-egress）：丢弃 add_egress。
    root.remove("add_egress");

    // 逐条处理 ingress 条目（当前 GUI 配置仅一条；仍按数组遍历）：读反代对外绑定、
    // 注入调用方批探测供给的内部端口 + host=127.0.0.1
    // （覆盖用户）、剥离 client_outward（不进 tng 配置），并产出反代路由（带内部端口）。
    let mut routes = Vec::new();
    if let Some(add_ingress) = root.get_mut("add_ingress").and_then(Value::as_array_mut) {
        for (i, entry) in add_ingress.iter_mut().enumerate() {
            let internal_port = internal_ports.get(i).copied().ok_or_else(|| {
                PrepareError::IngressInvalid(format!(
                    "内部端口数（{}）少于 ingress 条数",
                    internal_ports.len()
                ))
            })?;
            routes.push(prepare_ingress_entry(entry, internal_port)?);
        }
    }

    // 拦截 tng 加载期必然拒绝的 ingress（mapping 的 out.host 须为有效 IPv4）：默认模板
    // out.host 留空（用户须填网关 IP），不拦则 tng 启动后加载配置即崩——控制面永不绑定，
    // 状态卡恒"关停"、用户仅能在日志里看到 cryptic 的反序列化错误。
    validate_ingress_for_launch(root)?;

    Ok((v, routes, ra_required))
}

/// RA 判定：任一条 `add_ingress` 开启远程证明（该条 `no_ra` 非 `true`——含 `verify`
/// 条目与两者皆缺省的原始 JSON，与前端 `configmodel.parse`"仅 `e.no_ra === true` 才算
/// 关"的语义一致）则本次启动须用远程证明版 tng 二进制；`add_ingress` 缺失或空数组视为
/// 全关（用普通版）。`prepare_launch` 基于最终生效配置返回该判定，前后端语义同源。
fn ra_required(root: &serde_json::Map<String, Value>) -> bool {
    root.get("add_ingress")
        .and_then(Value::as_array)
        .is_some_and(|entries| {
            entries.iter().any(|entry| {
                entry
                    .as_object()
                    .is_some_and(|o| o.get("no_ra").and_then(Value::as_bool) != Some(true))
            })
        })
}

/// 处理一条 ingress 的反代对外绑定与内部本地监听注入：
/// - 读 `client_outward`（端口已由 `validate_user_ports` 保证存在且有效），校验 host 仅
///   为 `127.0.0.1`/`0.0.0.0`；
/// - 选空闲回环端口作为 tng 内部 ingress 本地监听端口，注入 `in.host=127.0.0.1`+
///   `in.port=自动端口`（覆盖用户任何 host/port）、`http_proxy` 的 `proxy_listen` 同理；
/// - 剥离 `client_outward`（不进 tng 配置）。
///   返回反代路由（对外绑定 + 内部端口）。
fn prepare_ingress_entry(
    entry: &mut Value,
    internal_port: u16,
) -> Result<crate::proxy::ProxyRoute, PrepareError> {
    if entry.get(ENTRY_CA_FIELD).is_some() {
        return Err(PrepareError::IngressInvalid(
            "自定义入口 CA 尚未加载".to_string(),
        ));
    }
    let (out_host, out_port) = read_outward(entry);
    if out_host != crate::proxy::BIND_LOCALHOST && out_host != crate::proxy::BIND_ANY {
        return Err(PrepareError::IngressInvalid(format!(
            "反代对外绑定 host 仅支持 127.0.0.1/0.0.0.0，得到 {out_host:?}"
        )));
    }

    // 剥离 客户端 侧"反代对外绑定"——不进 tng 配置。
    if let Some(o) = entry.as_object_mut() {
        o.remove("client_outward");
    }

    // 注入内部本地监听 host（127.0.0.1）+ port（由调用方批探测供给，覆盖用户）。
    inject_ingress_listen(entry, internal_port);

    // 远端目标 host（转发 tng 时作 Host 头，避开 recursion 检测）。
    let remote_host = read_remote_host(entry);
    // 模型发现 direct capi origin；无法确定时置空，模型发现请求 fail-closed。
    let models_origin = read_models_origin(entry);
    let models_ca_files = if models_origin
        .as_deref()
        .is_some_and(|url| url.starts_with("https://"))
    {
        entry
            .pointer("/ohttp/tls_ca_certs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    } else {
        Vec::new()
    };

    Ok(crate::proxy::ProxyRoute {
        out_host: out_host.to_string(),
        out_port,
        internal_port,
        remote_host,
        models_origin,
        models_ca_files,
    })
}

/// 读 ingress 的反代对外绑定 `(host, port)`；`client_outward` 缺失时用默认值。
fn read_outward(entry: &Value) -> (String, u16) {
    let o = entry.get("client_outward").and_then(Value::as_object);
    let host = o
        .and_then(|x| x.get("host"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| crate::proxy::BIND_LOCALHOST.to_string());
    // 调用前 `validate_user_ports` 保证 outward 端口存在且有效。
    let port = o
        .and_then(|x| x.get("port"))
        .and_then(Value::as_u64)
        .map(|n| n as u16)
        .unwrap_or(0);
    (host, port)
}

/// 注入 ingress 的内部本地监听 `host=127.0.0.1` + `port`（覆盖用户任何 host/port）：
/// `mapping` 的 `rules[*].in` 与 legacy `mapping.in`、`http_proxy` 的 `proxy_listen`。
fn inject_ingress_listen(entry: &mut Value, port: u16) {
    let Some(obj) = entry.as_object_mut() else {
        return;
    };
    if let Some(m) = obj.get_mut("mapping").and_then(Value::as_object_mut) {
        if let Some(rules) = m.get_mut("rules").and_then(Value::as_array_mut) {
            for r in rules.iter_mut() {
                if let Some(in_ep) = r.get_mut("in").and_then(Value::as_object_mut) {
                    in_ep.insert("host".to_string(), Value::String(LOCALHOST.to_string()));
                    in_ep.insert("port".to_string(), Value::from(port));
                }
            }
        } else if let Some(in_ep) = m.get_mut("in").and_then(Value::as_object_mut) {
            in_ep.insert("host".to_string(), Value::String(LOCALHOST.to_string()));
            in_ep.insert("port".to_string(), Value::from(port));
        }
    } else if let Some(h) = obj.get_mut("http_proxy").and_then(Value::as_object_mut)
        && let Some(pl) = h.get_mut("proxy_listen").and_then(Value::as_object_mut)
    {
        pl.insert("host".to_string(), Value::String(LOCALHOST.to_string()));
        pl.insert("port".to_string(), Value::from(port));
    }
}

/// 读 ingress 的远端目标 host[:port]（转发给 tng 内部 ingress 时用作 Host 头，
/// 须为非本机地址以避开 tng 的 recursion 检测）：`mapping` 取首条规则 `out.host`
/// （不带端口——mapping 转发目标是 `out.host:out.port`，不依赖 Host 头），`http_proxy`
/// 取 `dst_filters` 数组首元素 `dst_filters[0].domain`（兼容遗留对象 `{domain}`），且其
/// `port` 为有效 1..=65535 时拼为 `domain:port`——tng 的 `http_proxy` 上游目标
/// **完全由请求 `Host` 头（含端口）决定**，`dst_filters.port` 仅参与 ingress 匹配；
/// 不带端口会被 tng 归一为 `:80`，https 端口（443 / 30090 等）均不可达。
/// `mapping` 的 `out.host` 已由 `validate_required_remote` 保证非空 IPv4；`http_proxy`
/// 的 domain 可能为空（tng 接受），此时返回空串（由调用方回退）。
fn read_remote_host(entry: &Value) -> String {
    if let Some(m) = entry.get("mapping").and_then(Value::as_object) {
        let host = m
            .get("rules")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(|r| r.get("out"))
            .and_then(Value::as_object)
            .and_then(|o| o.get("host"))
            .and_then(Value::as_str)
            .or_else(|| {
                m.get("out")
                    .and_then(Value::as_object)
                    .and_then(|o| o.get("host"))
                    .and_then(Value::as_str)
            });
        return host.unwrap_or("").to_string();
    }
    if let Some(h) = entry.get("http_proxy").and_then(Value::as_object) {
        // dst_filters 序列化为数组 [{domain, port}]；兼容遗留对象 {domain}。
        // Host 头须带 dst 端口（tng 以 Host 头 host:port 定上游）；端口
        // 0 或越界视为未配端口，回退裸 domain（与前端 serialize 省略非法端口同口径）。
        if let Some(df) = h.get("dst_filters") {
            let objf = df
                .as_array()
                .and_then(|arr| arr.first())
                .and_then(Value::as_object)
                .or_else(|| df.as_object());
            if let Some(d) = objf
                && let Some(dom) = d.get("domain").and_then(Value::as_str)
            {
                let port = d
                    .get("port")
                    .and_then(Value::as_u64)
                    .filter(|p| (1..=65535).contains(p));
                return match port {
                    Some(p) => format!("{dom}:{p}"),
                    None => dom.to_string(),
                };
            }
        }
    }
    String::new()
}

/// 从当前 ingress 读取 `/v1/models` direct capi origin。
///
/// - `http_proxy`：`ohttp.tls=true` 表示 HTTPS，否则 HTTP；端口缺省时使用 scheme 默认端口；
/// - `mapping`：现有配置没有 TLS 语义，保持 HTTP；
/// - 必须有 host/domain；端口缺省或为 null 时使用 scheme 默认端口，非空非法端口视为不可用。
pub(crate) fn read_models_origin(entry: &Value) -> Option<String> {
    if let Some(mapping) = entry.get("mapping").and_then(Value::as_object) {
        let out = mapping
            .get("rules")
            .and_then(Value::as_array)
            .and_then(|rules| rules.first())
            .and_then(|rule| rule.get("out"))
            .and_then(Value::as_object)?;
        let host = out.get("host").and_then(Value::as_str)?.trim();
        let port = out.get("port")?.as_u64()?;
        if host.is_empty() || !(1..=65535).contains(&port) {
            return None;
        }
        return Some(format!("http://{host}:{port}"));
    }

    if let Some(http_proxy) = entry.get("http_proxy").and_then(Value::as_object) {
        let dst = http_proxy.get("dst_filters")?;
        let dst = dst
            .as_array()
            .and_then(|items| items.first())
            .and_then(Value::as_object)
            .or_else(|| dst.as_object())?;
        let domain = dst.get("domain").and_then(Value::as_str)?.trim();
        if domain.is_empty() {
            return None;
        }
        let scheme = if entry
            .get("ohttp")
            .and_then(Value::as_object)
            .and_then(|ohttp| ohttp.get("tls"))
            .and_then(Value::as_bool)
            == Some(true)
        {
            "https"
        } else {
            "http"
        };
        let port = match dst.get("port") {
            None | Some(Value::Null) => None,
            Some(port) => Some(port.as_u64().filter(|p| (1..=65535).contains(p))?),
        };
        return Some(match port {
            Some(port) => format!("{scheme}://{domain}:{port}"),
            None => format!("{scheme}://{domain}"),
        });
    }
    None
}

/// 拦截 tng 加载期必然拒绝的 ingress 远端配置：`mapping` 每条规则（序列化形态
/// `{ rules: [{ in, out }] }`，也兼容遗留 `{ in, out }`）的 `out.host` 须为非空 IPv4——
/// 与 tng `mapping_rule::RuleEndpoint.host: Option<Ipv4Addr>` 一致，空串/非 IP 会被
/// `untagged enum MappingDe` 整体拒掉。`http_proxy` 的 `dst_filters` 即便 domain 为空 tng 也
/// 加载（仅匹配不到），故不拦。
fn validate_ingress_for_launch(root: &serde_json::Map<String, Value>) -> Result<(), PrepareError> {
    let Some(entries) = root.get("add_ingress").and_then(Value::as_array) else {
        return Ok(());
    };
    for (i, entry) in entries.iter().enumerate() {
        let Some(obj) = entry.as_object() else {
            continue;
        };
        // 仅拦客户端两种形态；其余形态序列化层不会产生，交 tng 自行处理。
        if let Some(m) = obj.get("mapping").and_then(Value::as_object) {
            let out_hosts: Vec<Option<&str>> = match m.get("rules").and_then(Value::as_array) {
                Some(rules) => rules
                    .iter()
                    .map(|r| {
                        r.get("out")
                            .and_then(Value::as_object)
                            .and_then(|o| o.get("host"))
                            .and_then(Value::as_str)
                    })
                    .collect(),
                None => vec![
                    m.get("out")
                        .and_then(Value::as_object)
                        .and_then(|o| o.get("host"))
                        .and_then(Value::as_str),
                ],
            };
            if out_hosts.is_empty() {
                // rules 为空数组：tng 接受（空规则不做事），不拦。
                continue;
            }
            for (j, out_host) in out_hosts.iter().enumerate() {
                let Some(h) = out_host.map(str::trim).filter(|s| !s.is_empty()) else {
                    return Err(PrepareError::IngressInvalid(format!(
                        "add_ingress[{i}] mapping rule {j} 缺少 out.host（须填网关 IPv4 地址）"
                    )));
                };
                if h.parse::<std::net::Ipv4Addr>().is_err() {
                    return Err(PrepareError::IngressInvalid(format!(
                        "add_ingress[{i}] mapping rule {j} out.host={h:?} 不是有效 IPv4（tng 仅接受 IP）"
                    )));
                }
            }
        }
    }
    Ok(())
}

/// 读出用户配置中各 ingress 的反代对外端口（`client_outward.port`，缺失用默认），按
/// `add_ingress` 顺序。供 `pick_launch_ports` 构成禁止集合（注入端口须避让对外端口）。
fn outward_ports(user_json: &str) -> Result<Vec<u16>, PrepareError> {
    let v = validate_user_config(user_json)?;
    let mut out = Vec::new();
    if let Some(arr) = v.get("add_ingress").and_then(|a| a.as_array()) {
        for entry in arr {
            let (_, port) = read_outward(entry);
            out.push(port);
        }
    }
    Ok(out)
}

/// 批探测一次取齐「1 个管控端口 + 各 ingress 内部端口」：用 `pick_free_ports(1 + N)`
/// 占住再放（保证两两互不相同），并对各 ingress 反代对外端口先验避让——任一批取结果
/// 命中对外端口即整批丢弃重取（有界重试，避免死循环）。重试耗尽则启动失败并明示。
/// 返回 `(control_port, internal_ports)`，供 `launch_tng` 经 `prepare_launch` 注入。
pub fn pick_launch_ports(user_json: &str) -> Result<(u16, Vec<u16>), PrepareError> {
    let n_ingress = ingress_count(user_json)?;
    let forbidden = outward_ports(user_json)?;
    let total = 1 + n_ingress;
    const MAX_RETRIES: usize = 64;
    for _ in 0..MAX_RETRIES {
        let ports = pick_free_ports(total)
            .map_err(|e| PrepareError::IngressInvalid(format!("无法分配端口: {e}")))?;
        if !ports.iter().any(|p| forbidden.contains(p)) {
            let (ctrl, internal) = ports.split_first().expect("total >= 1");
            return Ok((*ctrl, internal.to_vec()));
        }
        // 命中对外端口：整批丢弃重试
    }
    Err(PrepareError::IngressInvalid(
        "批探测端口反复命中对外端口、重试耗尽".to_string(),
    ))
}

/// 从（已收口的）配置读出控制端口。保留作诊断用途。
pub fn control_port(config: &Value) -> Option<u16> {
    let port = config
        .get("control_interface")?
        .get("restful")?
        .get("port")?;
    let n = if let Some(n) = port.as_u64() {
        n
    } else {
        let s = port.as_str()?;
        s.parse::<u64>().ok()?
    };
    if n > u16::MAX as u64 {
        return None;
    }
    Some(n as u16)
}

/// Render the finalized config into the string passed to `tng launch --config-content`.
///
/// The client never persists the tng config: this content is only an input to
/// `tng launch`, and writing it to disk would add an artifact whose lifecycle,
/// permissions and cleanup all need maintenance, so it is passed to the child
/// process as an argument instead.
pub fn render_runtime_config(config: &Value) -> io::Result<String> {
    serde_json::to_string(config).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn managed_ca_fixture() -> (tempfile::TempDir, String, String) {
        let profile = tempfile::tempdir().unwrap();
        let bytes = b"managed-entry-ca";
        let id = format!("{:x}", Sha256::digest(bytes));
        let directory = profile.path().join("entry-cas");
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join(format!("{id}.pem"));
        std::fs::write(&path, bytes).unwrap();
        (profile, id, path.to_string_lossy().into_owned())
    }

    #[test]
    fn pick_free_port_returns_loopback_usable_port() {
        let port = pick_free_port().expect("bind 127.0.0.1:0 should succeed");
        assert!((1..=65535).contains(&port), "port={port}");
        assert_ne!(port, 0, "OS 不应返回 0");
        // 释放后该端口应能被立即重新绑定（loopback 上窗口极小）
        let r = TcpListener::bind(("127.0.0.1", port));
        assert!(r.is_ok(), "reuse bind failed for port={port}: {r:?}");
    }

    #[test]
    fn validate_rejects_non_object_and_bad_json() {
        assert!(matches!(
            validate_user_config("{ not json }"),
            Err(PrepareError::InvalidJson(_))
        ));
        assert!(matches!(
            validate_user_config("[]"),
            Err(PrepareError::RootNotObject)
        ));
        assert!(matches!(
            validate_user_config("5"),
            Err(PrepareError::RootNotObject)
        ));
        // 合法对象通过
        assert!(validate_user_config(r#"{"control_interface":{"restful":{"port":5}}}"#).is_ok());
    }

    #[test]
    fn read_remote_host_picks_mapping_out_or_http_proxy_domain() {
        // mapping：首条规则 out.host
        let m = serde_json::from_str::<Value>(
            r#"{"mapping":{"rules":[{"in":{"port":1},"out":{"host":"10.0.0.1","port":2}}]}}"#,
        )
        .unwrap();
        assert_eq!(read_remote_host(&m), "10.0.0.1");
        // mapping 遗留 {in,out} 形态
        let m2 = serde_json::from_str::<Value>(
            r#"{"mapping":{"in":{"port":1},"out":{"host":"10.0.0.2","port":2}}}"#,
        )
        .unwrap();
        assert_eq!(read_remote_host(&m2), "10.0.0.2");
        // http_proxy：dst_filters 数组首元素 domain+port → Host 头带端口
        let h = serde_json::from_str::<Value>(
            r#"{"http_proxy":{"proxy_listen":{"port":1},"dst_filters":[{"domain":"inference.example","port":8443}]}}"#,
        )
        .unwrap();
        assert_eq!(read_remote_host(&h), "inference.example:8443");
        // 有效端口缺失/0/越界 → 裸 domain（与前端 serialize 省略非法端口同口径）
        let hn = serde_json::from_str::<Value>(
            r#"{"http_proxy":{"proxy_listen":{"port":1},"dst_filters":[{"domain":"inference.example"}]}}"#,
        )
        .unwrap();
        assert_eq!(read_remote_host(&hn), "inference.example");
        let h0 = serde_json::from_str::<Value>(
            r#"{"http_proxy":{"proxy_listen":{"port":1},"dst_filters":[{"domain":"inference.example","port":0}]}}"#,
        )
        .unwrap();
        assert_eq!(read_remote_host(&h0), "inference.example");
        let hbig = serde_json::from_str::<Value>(
            r#"{"http_proxy":{"proxy_listen":{"port":1},"dst_filters":[{"domain":"inference.example","port":70000}]}}"#,
        )
        .unwrap();
        assert_eq!(read_remote_host(&hbig), "inference.example");
        // http_proxy 遗留对象形态 {domain}：仍兼容（无端口 → 裸 domain）
        let h_obj = serde_json::from_str::<Value>(
            r#"{"http_proxy":{"proxy_listen":{"port":1},"dst_filters":{"domain":"legacy.example"}}}"#,
        )
        .unwrap();
        assert_eq!(read_remote_host(&h_obj), "legacy.example");
        let h_obj_port = serde_json::from_str::<Value>(
            r#"{"http_proxy":{"proxy_listen":{"port":1},"dst_filters":{"domain":"legacy.example","port":443}}}"#,
        )
        .unwrap();
        assert_eq!(read_remote_host(&h_obj_port), "legacy.example:443");
        // http_proxy 空 domain → 空串（调用方回退）
        let h2 = serde_json::from_str::<Value>(
            r#"{"http_proxy":{"proxy_listen":{"port":1},"dst_filters":{"domain":""}}}"#,
        )
        .unwrap();
        assert_eq!(read_remote_host(&h2), "");
    }

    #[test]
    fn prepare_creates_control_interface_when_absent() {
        // 无 control_interface → 注入 host=127.0.0.1、port=注入值
        let v = prepare_config(r#"{"add_ingress":[]}"#, 40001).unwrap();
        assert_eq!(v["control_interface"]["restful"]["host"], "127.0.0.1");
        assert_eq!(v["control_interface"]["restful"]["port"], 40001);
        // 缺 restful 对象也行
        let v = prepare_config(r#"{"control_interface":{}}"#, 40002).unwrap();
        assert_eq!(v["control_interface"]["restful"]["host"], "127.0.0.1");
        assert_eq!(v["control_interface"]["restful"]["port"], 40002);
    }

    #[test]
    fn prepare_overrides_user_host_and_port() {
        let v = prepare_config(
            r#"{"control_interface":{"restful":{"host":"0.0.0.0","port":99999}}}"#,
            40005,
        )
        .unwrap();
        assert_eq!(v["control_interface"]["restful"]["host"], "127.0.0.1");
        assert_eq!(v["control_interface"]["restful"]["port"], 40005);
        let v = prepare_config(
            r#"{"control_interface":{"restful":{"host":"10.0.0.1","port":7}}}"#,
            40006,
        )
        .unwrap();
        assert_eq!(v["control_interface"]["restful"]["host"], "127.0.0.1");
        assert_eq!(v["control_interface"]["restful"]["port"], 40006);
    }

    #[test]
    fn prepare_preserves_control_interface_siblings_and_other_keys() {
        let src = r#"{
            "control_interface":{"restful":{"host":"0.0.0.0","port":12345},"ttrpc":{"path":"/tmp/x"}},
            "add_ingress":[{"mapping":{"in":{"port":10001},"out":{"host":"127.0.0.1","port":30001}},"no_ra":true,"client_outward":{"host":"127.0.0.1","port":9443}}]
        }"#;
        let v = prepare_config(src, 40010).unwrap();
        assert_eq!(v["control_interface"]["restful"]["host"], "127.0.0.1");
        assert_eq!(v["control_interface"]["restful"]["port"], 40010);
        assert_eq!(v["control_interface"]["ttrpc"]["path"], "/tmp/x");
        assert_eq!(v["add_ingress"][0]["no_ra"], true);
        assert_eq!(control_port(&v), Some(40010));
    }

    #[test]
    fn prepare_rewrites_non_object_control_interface_or_restful() {
        let v = prepare_config(r#"{"control_interface":5}"#, 40020).unwrap();
        assert_eq!(v["control_interface"]["restful"]["port"], 40020);
        let v = prepare_config(r#"{"control_interface":{"restful":7}}"#, 40021).unwrap();
        assert_eq!(v["control_interface"]["restful"]["host"], "127.0.0.1");
        assert_eq!(v["control_interface"]["restful"]["port"], 40021);
    }

    #[test]
    fn invalid_json_is_error() {
        assert!(matches!(
            prepare_config("{ not json }", 7),
            Err(PrepareError::InvalidJson(_))
        ));
    }

    #[test]
    fn render_runtime_config_returns_localhost_json_without_touching_disk() {
        let v = prepare_config(
            r#"{"control_interface":{"restful":{"host":"0.0.0.0","port":7}}}"#,
            7,
        )
        .unwrap();
        let body = render_runtime_config(&v).unwrap();
        assert!(body.contains("\"127.0.0.1\""), "渲染内容: {body}");
        assert!(body.contains("\"port\":7"), "紧凑单行 JSON: {body}");
        assert!(
            !body.contains('\n'),
            "不得包含换行，便于作为单个 argv: {body}"
        );
    }

    #[test]
    fn prepare_drops_add_egress() {
        let src = r#"{"add_ingress":[{"mapping":{"rules":[{"in":{"host":"0.0.0.0","port":1},"out":{"host":"1.1.1.1","port":2}}]},"no_ra":true,"client_outward":{"host":"127.0.0.1","port":9443}}],"add_egress":[{"mapping":{"rules":[{"in":{"port":3},"out":{"host":"127.0.0.1","port":4}}]}}]}"#;
        let v = prepare_config(src, 40030).unwrap();
        assert!(v.get("add_egress").is_none(), "add_egress 应被丢弃");
        assert_eq!(v["control_interface"]["restful"]["port"], 40030);
    }

    #[test]
    fn prepare_forces_mapping_listen_host_loopback() {
        let src = r#"{"add_ingress":[{"mapping":{"rules":[{"in":{"host":"0.0.0.0","port":1},"out":{"host":"10.0.0.1","port":2}}]},"no_ra":true,"client_outward":{"host":"127.0.0.1","port":9443}}]}"#;
        let v = prepare_config(src, 40031).unwrap();
        assert_eq!(
            v["add_ingress"][0]["mapping"]["rules"][0]["in"]["host"],
            "127.0.0.1"
        );
        assert_eq!(
            v["add_ingress"][0]["mapping"]["rules"][0]["out"]["host"],
            "10.0.0.1"
        );
    }

    #[test]
    fn prepare_forces_http_proxy_listen_host_loopback() {
        let src = r#"{"add_ingress":[{"http_proxy":{"proxy_listen":{"host":"10.0.0.1","port":18443},"dst_filters":[{"domain":"x.example.com","port":8443}]},"no_ra":true,"client_outward":{"host":"127.0.0.1","port":9443}}]}"#;
        let v = prepare_config(src, 40032).unwrap();
        assert_eq!(
            v["add_ingress"][0]["http_proxy"]["proxy_listen"]["host"],
            "127.0.0.1"
        );
        // dst_filters 数组形态原样透传（host + port 分字段）
        assert_eq!(
            v["add_ingress"][0]["http_proxy"]["dst_filters"][0]["domain"],
            "x.example.com"
        );
        assert_eq!(
            v["add_ingress"][0]["http_proxy"]["dst_filters"][0]["port"],
            8443
        );
    }

    #[test]
    fn prepare_rejects_empty_mapping_out_host() {
        // 默认模板场景：out.host 留空 → tng 加载期 MappingDe 拒掉（host: Option<Ipv4Addr>）
        let src = r#"{"add_ingress":[{"mapping":{"rules":[{"in":{"host":"127.0.0.1","port":18443},"out":{"host":"","port":10000}}]},"verify":{"model":"passport","as_provider":"tpm"},"ohttp":{"header_passthrough":{"request_headers":["authorization"]}},"client_outward":{"host":"127.0.0.1","port":9443}}]}"#;
        let err = prepare_config(src, 40050).unwrap_err();
        assert!(matches!(err, PrepareError::IngressInvalid(_)), "{err}");
        assert!(err.to_string().contains("out.host"), "{err}");
        assert!(err.to_string().contains("ingress 配置不可启动"), "{err}");
    }

    #[test]
    fn prepare_rejects_non_ipv4_mapping_out_host() {
        let src = r#"{"add_ingress":[{"mapping":{"rules":[{"in":{"host":"127.0.0.1","port":1},"out":{"host":"example.com","port":2}}]},"client_outward":{"host":"127.0.0.1","port":9443}}]}"#;
        assert!(
            prepare_config(src, 40051)
                .unwrap_err()
                .to_string()
                .contains("IPv4")
        );
    }

    #[test]
    fn prepare_rejects_legacy_mapping_missing_out_host() {
        let src = r#"{"add_ingress":[{"mapping":{"in":{"host":"127.0.0.1","port":1}}}]}"#;
        assert!(matches!(
            prepare_config(src, 40052).unwrap_err(),
            PrepareError::IngressInvalid(_)
        ));
    }

    #[test]
    fn prepare_accepts_valid_mapping_out_host_rules_and_legacy() {
        assert!(prepare_config(
            r#"{"add_ingress":[{"mapping":{"rules":[{"in":{"host":"127.0.0.1","port":1},"out":{"host":"10.0.0.1","port":2}}]},"client_outward":{"host":"127.0.0.1","port":9443}}]}"#,
            40053
        )
        .is_ok());
        assert!(prepare_config(
            r#"{"add_ingress":[{"mapping":{"in":{"port":10001},"out":{"host":"127.0.0.1","port":30001}},"client_outward":{"host":"127.0.0.1","port":9443}}]}"#,
            40054
        )
        .is_ok());
    }

    #[test]
    fn prepare_accepts_http_proxy_empty_domain() {
        // http_proxy 空 domain 也能加载（tng 接受）→ 不拦
        let src = r#"{"add_ingress":[{"http_proxy":{"proxy_listen":{"host":"127.0.0.1","port":18443},"dst_filters":[{"domain":""}]},"client_outward":{"host":"127.0.0.1","port":9443}}]}"#;
        assert!(prepare_config(src, 40055).is_ok());
    }

    #[test]
    fn prepare_accepts_no_ingress() {
        assert!(prepare_config(r#"{"control_interface":{}}"#, 40056).is_ok());
    }

    #[test]
    fn prepare_launch_returns_routes_and_injects_internal_port() {
        let src = r#"{"add_ingress":[{"mapping":{"rules":[{"in":{"host":"0.0.0.0","port":1},"out":{"host":"10.0.0.1","port":2}}]},"client_outward":{"host":"0.0.0.0","port":8443},"no_ra":true}]}"#;
        let ports = pick_free_ports(1).unwrap();
        let (v, routes, _) = prepare_launch(src, 40100, &ports).unwrap();
        assert_eq!(routes.len(), 1);
        assert_eq!(routes[0].out_host, "0.0.0.0");
        assert_eq!(routes[0].out_port, 8443);
        let in_port = v["add_ingress"][0]["mapping"]["rules"][0]["in"]["port"]
            .as_u64()
            .unwrap() as u16;
        assert!(in_port > 0, "应注入非 0 内部端口");
        assert_ne!(in_port, 1, "应覆盖用户端口 1");
        assert_eq!(
            v["add_ingress"][0]["mapping"]["rules"][0]["in"]["host"],
            "127.0.0.1"
        );
        assert!(
            v["add_ingress"][0].get("client_outward").is_none(),
            "client_outward 应被剥离"
        );
    }

    #[test]
    fn prepare_launch_http_proxy_route() {
        let src = r#"{"add_ingress":[{"http_proxy":{"proxy_listen":{"host":"10.0.0.1","port":1},"dst_filters":{"domain":"x.example.com"}},"client_outward":{"host":"127.0.0.1","port":18443}}]}"#;
        let ports = pick_free_ports(1).unwrap();
        let (v, routes, _) = prepare_launch(src, 40101, &ports).unwrap();
        assert_eq!(routes[0].out_host, "127.0.0.1");
        assert_eq!(routes[0].out_port, 18443);
        // http_proxy 无端口 → remote_host 裸 domain；有端口 → domain:port
        assert_eq!(routes[0].remote_host, "x.example.com");
        assert_eq!(
            v["add_ingress"][0]["http_proxy"]["proxy_listen"]["host"],
            "127.0.0.1"
        );
        assert_ne!(
            v["add_ingress"][0]["http_proxy"]["proxy_listen"]["port"]
                .as_u64()
                .unwrap(),
            1
        );
    }

    #[test]
    fn prepare_launch_rejects_invalid_outward_host() {
        let src = r#"{"add_ingress":[{"mapping":{"rules":[{"in":{"host":"127.0.0.1","port":1},"out":{"host":"10.0.0.1","port":2}}]},"client_outward":{"host":"8.8.8.8","port":1}}]}"#;
        let ports = pick_free_ports(1).unwrap();
        let err = prepare_launch(src, 40102, &ports).unwrap_err();
        assert!(matches!(err, PrepareError::IngressInvalid(_)), "{err}");
        assert!(err.to_string().contains("host 仅支持"), "{err}");
    }

    #[test]
    fn prepare_launch_rejects_missing_outward_port() {
        // 用户配置不含 client_outward → 不静默回退；启动前明确报错。
        let src = r#"{"add_ingress":[{"mapping":{"rules":[{"in":{"host":"127.0.0.1","port":1},"out":{"host":"10.0.0.1","port":2}}]}}]}"#;
        let ports = pick_free_ports(1).unwrap();
        let err = prepare_launch(src, 40103, &ports).unwrap_err();
        assert!(err.to_string().contains("client_outward.port"), "{err}");
    }

    #[test]
    fn validate_ports_rejects_required_zero_small_and_big_values() {
        let zero_outward = r#"{"add_ingress":[{"mapping":{"rules":[{"in":{"host":"127.0.0.1","port":1},"out":{"host":"10.0.0.1","port":2}}]},"client_outward":{"host":"127.0.0.1","port":0}}]}"#;
        let err = validate_user_config(zero_outward).unwrap_err();
        assert!(err.to_string().contains("client_outward.port"), "{err}");
        assert!(err.to_string().contains("1~65535"), "{err}");

        let big_mapping = r#"{"add_ingress":[{"mapping":{"rules":[{"in":{"host":"127.0.0.1","port":1},"out":{"host":"10.0.0.1","port":65536}}]},"client_outward":{"host":"127.0.0.1","port":9443}}]}"#;
        let err = validate_user_config(big_mapping).unwrap_err();
        assert!(
            err.to_string().contains("mapping.rules[0].out.port"),
            "{err}"
        );
        assert!(err.to_string().contains("1~65535"), "{err}");
    }

    #[test]
    fn validate_ports_accepts_boundaries_and_rejects_bad_number_types() {
        let ok = r#"{"add_ingress":[{
            "mapping":{"rules":[{"in":{"host":"127.0.0.1","port":1},"out":{"host":"10.0.0.1","port":65535}}]},
            "http_proxy":{"proxy_listen":{},"dst_filters":[{"domain":"x.example.com","port":1},{"domain":"y.example.com"}]},
            "client_outward":{"host":"127.0.0.1","port":65535}
        }]}"#;
        assert!(validate_user_config(ok).is_ok());

        for port in [
            serde_json::json!(5.2),
            serde_json::json!(-1),
            serde_json::Value::Null,
            serde_json::json!("443"),
        ] {
            let src = serde_json::json!({
                "add_ingress": [{
                    "mapping": {"rules": [{"in": {}, "out": {"host": "10.0.0.1", "port": port}}]},
                    "client_outward": {"host": "127.0.0.1", "port": 9443},
                }],
            })
            .to_string();
            let err = validate_user_config(&src).unwrap_err();
            assert!(
                err.to_string().contains("mapping.rules[0].out.port"),
                "{port}: {err}"
            );
            assert!(err.to_string().contains("1~65535"), "{port}: {err}");
        }
    }

    #[test]
    fn validate_ports_accepts_missing_http_proxy_port() {
        let src = r#"{"add_ingress":[{"http_proxy":{"proxy_listen":{},"dst_filters":[{"domain":"x.example.com"}]},"client_outward":{"host":"127.0.0.1","port":9443}}]}"#;
        assert!(validate_user_config(src).is_ok());
    }

    #[test]
    fn prepare_launch_multiple_ingress_each_gets_internal_port() {
        let src = r#"{"add_ingress":[
            {"mapping":{"rules":[{"in":{"host":"127.0.0.1","port":1},"out":{"host":"10.0.0.1","port":2}}]},"client_outward":{"host":"127.0.0.1","port":18443}},
            {"http_proxy":{"proxy_listen":{"host":"127.0.0.1","port":3},"dst_filters":{"domain":"y"}},"client_outward":{"host":"127.0.0.1","port":18444}}
        ]}"#;
        let ports = pick_free_ports(2).unwrap();
        let (v, routes, _) = prepare_launch(src, 40104, &ports).unwrap();
        assert_eq!(routes.len(), 2);
        assert_ne!(
            routes[0].internal_port, routes[1].internal_port,
            "各 ingress 内部端口应不同"
        );
        assert_eq!(routes[0].out_port, 18443);
        assert_eq!(routes[1].out_port, 18444);
        for i in 0..2 {
            assert!(v["add_ingress"][i].get("client_outward").is_none());
        }
    }

    #[test]
    fn ra_required_false_when_all_ingress_no_ra() {
        let src = r#"{"add_ingress":[{"mapping":{"rules":[{"in":{"host":"127.0.0.1","port":1},"out":{"host":"10.0.0.1","port":2}}]},"no_ra":true,"client_outward":{"host":"127.0.0.1","port":9443}}]}"#;
        let ports = pick_free_ports(1).unwrap();
        let (_, _, ra_required) = prepare_launch(src, 40200, &ports).unwrap();
        assert!(!ra_required, "全部 no_ra=true 时应使用普通版");
    }

    #[test]
    fn ra_required_true_for_verify_entry_without_no_ra() {
        // 前端序列化 RA 开的形态：verify 存在、无 no_ra
        let src = r#"{"add_ingress":[{"mapping":{"rules":[{"in":{"host":"127.0.0.1","port":1},"out":{"host":"10.0.0.1","port":2}}]},"verify":{"model":"passport","as_provider":"tpm"},"client_outward":{"host":"127.0.0.1","port":9443}}]}"#;
        let ports = pick_free_ports(1).unwrap();
        let (_, _, ra_required) = prepare_launch(src, 40201, &ports).unwrap();
        assert!(ra_required, "verify 条目应要求 RA 版");
    }

    #[test]
    fn ra_required_true_when_no_ra_and_verify_both_missing() {
        // 高级 JSON 双缺省：与前端 parse 一致，默认视为 RA 开
        let src = r#"{"add_ingress":[{"mapping":{"rules":[{"in":{"host":"127.0.0.1","port":1},"out":{"host":"10.0.0.1","port":2}}]},"client_outward":{"host":"127.0.0.1","port":9443}}]}"#;
        let ports = pick_free_ports(1).unwrap();
        let (_, _, ra_required) = prepare_launch(src, 40202, &ports).unwrap();
        assert!(ra_required, "双缺省条目默认 RA 开");
    }

    #[test]
    fn ra_required_true_for_false_or_mixed_ingress() {
        // no_ra:false 显式写 false 仍视为开（前端仅 no_ra === true 才算关）；混合条目任一开即开
        let src = r#"{"add_ingress":[
            {"mapping":{"rules":[{"in":{"host":"127.0.0.1","port":1},"out":{"host":"10.0.0.1","port":2}}]},"no_ra":false,"client_outward":{"host":"127.0.0.1","port":18443}},
            {"mapping":{"rules":[{"in":{"host":"127.0.0.1","port":3},"out":{"host":"10.0.0.2","port":4}}]},"no_ra":true,"client_outward":{"host":"127.0.0.1","port":18444}},
            {"mapping":{"rules":[{"in":{"host":"127.0.0.1","port":5},"out":{"host":"10.0.0.3","port":6}}]},"verify":{"model":"passport","as_provider":"tpm"},"client_outward":{"host":"127.0.0.1","port":18445}}
        ]}"#;
        let ports = pick_free_ports(3).unwrap();
        let (_, _, ra_required) = prepare_launch(src, 40203, &ports).unwrap();
        assert!(ra_required, "任一条 RA 开即须 RA 版（混合场景）");
    }

    #[test]
    fn prepare_launch_strips_client_rvs_url_for_tng_schema() {
        let src = r#"{"client_rvs_url":"https://private-rvs.example.com:8443","add_ingress":[{"mapping":{"rules":[{"in":{},"out":{"host":"10.0.0.1","port":2}}]},"verify":{"model":"passport","as_provider":"tpm"},"ohttp":{"header_passthrough":{"request_headers":["authorization"]}},"client_outward":{"host":"127.0.0.1","port":9443}}]}"#;
        let ports = pick_free_ports(1).unwrap();
        let (v, _, ra_required) = prepare_launch(src, 40206, &ports).unwrap();
        assert!(ra_required);
        assert!(
            v.get(CLIENT_RVS_URL_FIELD).is_none(),
            "tng-runtime.json 不允许携带 GUI 侧 RVS 字段"
        );
        assert_eq!(
            v["add_ingress"][0]["verify"]["model"], "passport",
            "严格 schema 样本的既有 TNG 字段应原样保留"
        );
    }

    #[test]
    fn sanitize_user_config_for_tng_strips_gui_rvs_and_evidence_ca_fields() {
        let src = serde_json::json!({
            "client_rvs_url": "https://private-rvs.example.com:8443",
            "client_evidence_ca_id": "/obsolete/selection.pem",
            "add_ingress": [],
            "custom": 1
        });
        let v = sanitize_user_config_for_tng(&src.to_string()).unwrap();
        assert!(v.get(CLIENT_RVS_URL_FIELD).is_none());
        assert!(v.get("client_evidence_ca_id").is_none());
        assert_eq!(v["custom"], 1);
    }

    #[test]
    fn ra_required_false_when_add_ingress_missing_or_empty() {
        let (v, routes, ra_required) = prepare_launch(r#"{"add_ingress":[]}"#, 40204, &[]).unwrap();
        assert!(!ra_required, "空 add_ingress 应使用普通版");
        assert!(routes.is_empty());
        assert_eq!(v["add_ingress"].as_array().map(Vec::len), Some(0));

        let (_, _, ra_required) =
            prepare_launch(r#"{"control_interface":{}}"#, 40205, &[]).unwrap();
        assert!(!ra_required, "缺失 add_ingress 应使用普通版");
    }

    #[test]
    fn pick_free_ports_returns_n_distinct_loopback_ports() {
        let ports = pick_free_ports(5).expect("批取 5 个应成功");
        assert_eq!(ports.len(), 5);
        assert!(ports.iter().all(|p| *p > 0), "端口应非 0: {ports:?}");
        let mut sorted = ports.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 5, "批取端口应两两不同: {ports:?}");
    }

    #[test]
    fn pick_launch_ports_avoids_outward_port() {
        let src = r#"{"add_ingress":[{"mapping":{"rules":[{"in":{"host":"127.0.0.1","port":1},"out":{"host":"10.0.0.1","port":2}}]},"client_outward":{"host":"127.0.0.1","port":18443}}]}"#;
        let (ctrl, internal) = pick_launch_ports(src).unwrap();
        assert_ne!(ctrl, 18443);
        assert_eq!(internal.len(), 1);
        assert_ne!(internal[0], 18443);
        assert_ne!(ctrl, internal[0], "管控与内部端口应不同");
    }

    #[test]
    fn pick_launch_ports_multiple_distinct_and_avoid_outward() {
        let src = r#"{"add_ingress":[{"mapping":{"rules":[{"in":{"host":"127.0.0.1","port":1},"out":{"host":"10.0.0.1","port":2}}]},"client_outward":{"host":"127.0.0.1","port":18443}},{"http_proxy":{"proxy_listen":{"host":"127.0.0.1","port":3},"dst_filters":{"domain":"y"}},"client_outward":{"host":"127.0.0.1","port":18444}}]}"#;
        let (ctrl, internal) = pick_launch_ports(src).unwrap();
        let mut all = vec![ctrl];
        all.extend(internal.iter());
        assert_eq!(all.len(), 3);
        let mut sorted = all.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 3, "管控+内部端口应两两不同: {all:?}");
        assert!(
            !all.contains(&18443) && !all.contains(&18444),
            "应避让对外端口: {all:?}"
        );
    }

    #[test]
    fn prepare_launch_rejects_unresolved_entry_ca_reference() {
        let src = serde_json::json!({
            "add_ingress": [{
                "http_proxy": {"proxy_listen": {}, "dst_filters": [
                    {"domain": "inference.example.com", "port": 30733}
                ]},
                "ohttp": {"tls": true},
                "client_outward": {"host": "127.0.0.1", "port": 18080},
                "client_entry_ca": {
                    "id": "a".repeat(64),
                    "name": "inference.crt",
                    "origin": "https://inference.example.com:30733"
                }
            }]
        })
        .to_string();
        assert!(matches!(
            prepare_launch(&src, 40200, &[40201]),
            Err(PrepareError::IngressInvalid(_))
        ));
    }

    #[test]
    fn apply_entry_ca_injects_same_file_into_tng_and_model_discovery() {
        let (profile, id, path) = managed_ca_fixture();
        let mut config = serde_json::json!({
            "add_ingress": [{
                "http_proxy": {"proxy_listen": {}, "dst_filters": [
                    {"domain": "inference.example.com", "port": 30733}
                ]},
                "ohttp": {"tls": true},
                "client_outward": {"host": "127.0.0.1", "port": 18080},
                "client_entry_ca": {
                    "id": id,
                    "name": "inference.crt",
                    "origin": "https://inference.example.com:30733"
                }
            }]
        });

        apply_entry_cas(&mut config, profile.path()).unwrap();

        assert_eq!(
            config
                .pointer("/add_ingress/0/ohttp/tls_ca_certs/0")
                .and_then(Value::as_str),
            Some(path.as_str())
        );
        assert!(config.pointer("/add_ingress/0/client_entry_ca").is_none());
        let (_, routes, _) = prepare_launch(&config.to_string(), 40200, &[40201]).unwrap();
        assert_eq!(routes[0].models_ca_files, vec![path]);
    }

    #[test]
    fn apply_entry_ca_normalizes_default_https_port_for_matching() {
        let (profile, id, path) = managed_ca_fixture();
        let binding = |origin: &str| {
            serde_json::json!({
                "add_ingress": [{
                    "http_proxy": {"proxy_listen": {}, "dst_filters": [
                        {"domain": "inference.example.com"}
                    ]},
                    "ohttp": {"tls": true},
                    "client_outward": {"host": "127.0.0.1", "port": 18080},
                    "client_entry_ca": {"id": id, "name": "ca.crt", "origin": origin}
                }]
            })
        };

        for origin in [
            "https://inference.example.com",
            "https://inference.example.com:443",
        ] {
            let mut config = binding(origin);
            apply_entry_cas(&mut config, profile.path()).unwrap();
            assert_eq!(
                config
                    .pointer("/add_ingress/0/ohttp/tls_ca_certs/0")
                    .and_then(Value::as_str),
                Some(path.as_str())
            );
        }

        let mut wrong = binding("https://inference.example.com:8443");
        assert!(
            apply_entry_cas(&mut wrong, profile.path())
                .unwrap_err()
                .to_string()
                .contains("不匹配")
        );
    }

    #[test]
    fn apply_entry_ca_rejects_origin_change_and_missing_managed_file() {
        let (profile, id, _) = managed_ca_fixture();
        let binding = |origin: &str| {
            serde_json::json!({
                "add_ingress": [{
                    "http_proxy": {"proxy_listen": {}, "dst_filters": [
                        {"domain": "inference.example.com", "port": 30733}
                    ]},
                    "ohttp": {"tls": true},
                    "client_outward": {"host": "127.0.0.1", "port": 18080},
                    "client_entry_ca": {"id": id, "name": "ca.crt", "origin": origin}
                }]
            })
        };
        let mut changed = binding("https://inference.example.com:443");
        assert!(
            apply_entry_cas(&mut changed, profile.path())
                .unwrap_err()
                .to_string()
                .contains("不匹配")
        );

        std::fs::remove_dir_all(profile.path().join("entry-cas")).unwrap();
        let mut missing = binding("https://inference.example.com:30733");
        assert!(
            apply_entry_cas(&mut missing, profile.path())
                .unwrap_err()
                .to_string()
                .contains("重新选择")
        );
    }

    #[test]
    fn prepare_launch_derives_https_models_origin() {
        let src = r#"{"add_ingress":[{"http_proxy":{"proxy_listen":{},"dst_filters":[{"domain":"inference.cloud.misuan.com","port":443}]},"ohttp":{"tls":true},"client_outward":{"host":"127.0.0.1","port":18080}}]}"#;
        let ports = pick_free_ports(1).unwrap();
        let (_, routes, _) = prepare_launch(src, 40200, &ports).unwrap();
        assert_eq!(
            routes[0].models_origin.as_deref(),
            Some("https://inference.cloud.misuan.com:443")
        );
    }

    #[test]
    fn prepare_launch_derives_http_models_origin() {
        let src = serde_json::json!({
            "add_ingress": [{
                "http_proxy": {
                    "proxy_listen": {},
                    "dst_filters": [
                        {"domain": "inference.example.com", "port": 8080}
                    ]
                },
                "ohttp": {},
                "client_outward": {"host": "127.0.0.1", "port": 18081}
            }]
        })
        .to_string();
        let ports = pick_free_ports(1).unwrap();
        let (_, routes, _) = prepare_launch(&src, 40201, &ports).unwrap();
        assert_eq!(
            routes[0].models_origin.as_deref(),
            Some("http://inference.example.com:8080")
        );
    }

    #[test]
    fn prepare_launch_derives_mapping_models_origin() {
        let src = serde_json::json!({
            "add_ingress": [{
                "mapping": {
                    "rules": [
                        {"in": {}, "out": {"host": "10.0.0.1", "port": 80}}
                    ]
                },
                "ohttp": {},
                "client_outward": {"host": "127.0.0.1", "port": 18082}
            }]
        })
        .to_string();
        let ports = pick_free_ports(1).unwrap();
        let (_, routes, _) = prepare_launch(&src, 40202, &ports).unwrap();
        assert_eq!(
            routes[0].models_origin.as_deref(),
            Some("http://10.0.0.1:80")
        );
    }

    #[test]
    fn read_models_origin_derives_origin_without_explicit_port() {
        let https = serde_json::json!({
            "http_proxy": {"dst_filters": [{"domain": "inference.cloud.misuan.com"}]},
            "ohttp": {"tls": true}
        });
        assert_eq!(
            read_models_origin(&https).as_deref(),
            Some("https://inference.cloud.misuan.com")
        );

        let http = serde_json::json!({
            "http_proxy": {"dst_filters": [{"domain": "inference.example.com"}]},
            "ohttp": {}
        });
        assert_eq!(
            read_models_origin(&http).as_deref(),
            Some("http://inference.example.com")
        );

        let null_port = serde_json::json!({
            "http_proxy": {"dst_filters": [{"domain": "inference.cloud.misuan.com", "port": null}]},
            "ohttp": {"tls": true}
        });
        assert_eq!(
            read_models_origin(&null_port).as_deref(),
            Some("https://inference.cloud.misuan.com")
        );
    }

    #[test]
    fn read_models_origin_treats_invalid_metadata_as_absent() {
        let invalid_port = serde_json::json!({
            "http_proxy": {
                "dst_filters": [{"domain": "inference.example.com", "port": 70000}]
            },
            "ohttp": {"tls": true}
        });
        assert_eq!(read_models_origin(&invalid_port), None);

        let zero_port = serde_json::json!({
            "http_proxy": {
                "dst_filters": [{"domain": "inference.example.com", "port": 0}]
            },
            "ohttp": {"tls": true}
        });
        assert_eq!(read_models_origin(&zero_port), None);

        let missing_domain = serde_json::json!({
            "http_proxy": {"dst_filters": [{"port": 443}]},
            "ohttp": {"tls": true}
        });
        assert_eq!(read_models_origin(&missing_domain), None);

        let empty_domain = serde_json::json!({
            "http_proxy": {"dst_filters": [{"domain": "  "}]},
            "ohttp": {"tls": true}
        });
        assert_eq!(read_models_origin(&empty_domain), None);
    }

    #[test]
    fn prepare_launch_accepts_empty_models_origin() {
        let src = serde_json::json!({
            "add_ingress": [{
                "http_proxy": {
                    "proxy_listen": {},
                    "dst_filters": [{"domain": ""}]
                },
                "ohttp": {"tls": true},
                "client_outward": {"host": "127.0.0.1", "port": 18083}
            }]
        })
        .to_string();
        let ports = pick_free_ports(1).unwrap();
        let (_, routes, _) = prepare_launch(&src, 40203, &ports).unwrap();
        assert_eq!(routes[0].models_origin, None);
    }
}
