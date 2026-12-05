# Proposal

## Why

客户端 的 pre-TNG 反向代理能力（模型 path 注入 + `cache_salt` 注入）目前只能作为 Tauri GUI 进程的副产品使用：`launch_tng` 拉起 tng 后顺带起反代，二者生命周期互绑。在没有桌面环境、也不允许运行 webview 的场景（容器、无头 Linux 服务器、CI、纯终端调试）中，无法使用这套能力。

同时，反代实现位于 `confidential-inference-core` 中，与配置收口、tng 进程管理、证书存储、调用日志等 GUI 专属关注点混在同一个 crate 内，导致任何只想复现「改 URL + 加盐」语义的下游都必须整包引入。

## What Changes

- 新增 lib crate `pre-tng-proxy`：从 `confidential-inference-core` 迁出 `cache_salt` 与 `proxy` 两个模块，作为纯反代库。调用日志相关模块（`call_log`、`call_observer`）一并迁入，但置于可选 feature `call-log` 之下。
- `confidential-inference-core` 改为依赖 `pre-tng-proxy`（启用 `call-log`），并用 `pub use` 重新导出 `proxy` / `cache_salt` / `call_log` 模块路径。GUI 侧 `src/` 的既有引用路径保持不变。
- 新增 bin crate `cinfer-proxy`，以 `default-features = false` 依赖 `pre-tng-proxy`，只承担一件事：监听一个对外端口 → 对三类推理端点做 `/models/{model}` path 注入 → 按盐策略注入 `cache_salt` → 转发到指定上游 → 原样流式回传。
- `cinfer-proxy` 的参数契约固定为：`--listen`（对外绑定）、`--upstream`（上游 `host:port`）、`--remote-host`（转发时的 `Host` 头）、`--cache-salt` / `--cache-salt-mode` / `--cache-salt-random`（盐策略）。
- `cinfer-proxy` 的盐默认姿态为「忽略」：不给盐参数时完全不介入请求体；给出 `--cache-salt <value>` 才进入添加模式。
- `cinfer-proxy` 永远以 `default-features = false` 构建：调用日志代码**不参与编译**，因此不创建日志数据库、不记录任何请求元数据。这是编译期事实，不是运行时开关。
- CI 增加一条只针对 `cinfer-proxy` 的编译门禁，覆盖「关闭 `call-log` feature」的代码路径。
- CI 增加独立的 `release-cli` 发布 job：在 `v*` tag 上为 4 个平台产出 `cinfer-proxy` 归档与校验和，上传到与 GUI 相同的 GitHub Release。

**非目标（本变更不做）**：

- 不改变 GUI 的任何可观察行为，不修改 `openspec/specs/gui-shell/spec.md`（另有并行变更在改前端，避免规格文件冲突）。
- `cinfer-proxy` 不拉起、不管理、不监控 tng 进程；上游地址由调用方提供。
- `cinfer-proxy` 不做证书/入口 CA 管理、不做控制面状态轮询、不做诊断快照展示；不记录调用日志——调用日志代码不参与编译，而非运行时关闭。
- `cinfer-proxy` 不代理模型发现：模型清单须由调用方绕过本进程、直接向 envoy-capi（capi origin）请求；对 `GET /v1/models` 本进程只返回明确失败。
- `cinfer-proxy` 不随 GUI 安装包分发；本变更只让它成为独立发布产物，不改变 GUI 安装包内容。

## Capabilities

### New Capabilities

- `pretng-proxy-cli`: 一个不依赖 GUI/webview、独立分发的反代二进制入口。覆盖其启动参数契约、模型 path 注入与加盐语义（与 GUI 入口共用同一实现）、上游转发契约、不代理模型发现（须绕过本进程直连 envoy-capi）、不记录调用日志、独立发布产物、信号驱动的优雅退出，以及「不接管 tng 生命周期」的边界。

### Modified Capabilities

无。GUI 侧反代的可观察行为不变，`gui-shell` 的需求文本无需改动；本变更对该规格只是实现位置迁移。

## Impact

- 新增 crate：`pre-tng-proxy`（lib）、`cinfer-proxy`（bin）；根 `Cargo.toml` 的 `members` 增加两项。
- `confidential-inference-core`：`src/proxy.rs`、`src/cache_salt.rs`、`src/call_log.rs`、`src/call_observer.rs` 迁出；`src/lib.rs` 改为 `pub use` 兼容层；`Cargo.toml` 依赖调整（`getrandom`、`rusqlite`、`jiff` 下移，新增 `pre-tng-proxy`）。
- 依赖变化：`pre-tng-proxy` 必选依赖为 `tokio` / `reqwest` / `serde` / `serde_json` / `getrandom`；`call-log` feature 追加 `rusqlite` / `jiff` / `libc` / `windows-sys`。`cinfer-proxy` 不引入 `rusqlite`。
- CI：`cargo fmt` / `cargo clippy --workspace` / `cargo test --workspace` 覆盖面自动扩展到新 crate；额外增加一条 `cargo check -p cinfer-proxy --no-default-features` 编译门禁，以及一个独立的 `release-cli` 发布 job。
- 发布产物：GitHub Release 在 `v*` tag 上新增 4 个平台的 `cinfer-proxy` 归档（Windows x86_64 / Linux x86_64 / Linux aarch64 / macOS aarch64）与对应 sha256；GUI 安装包内容不变。
- 不受影响：`src/`（Tauri 外壳）、`frontend/`、`tauri.conf.json`、`confidential-inference-chat`、`confidential-inference-agent`。