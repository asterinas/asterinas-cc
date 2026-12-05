# Design

## Context

现状见 `proposal.md` — Why。实现侧的约束：

- `confidential-inference-core` 内部依赖是单向的：`config` 需要 `proxy::ProxyRoute`（`config.rs:293` 的 `prepare_launch` 返回值），而 `proxy` 只在测试里用到 `config::pick_free_port`（`proxy.rs:1414`）。因此 `proxy` 必须位于 `config` **之下**。
- `proxy.rs` 的调用日志耦合是点状的：`handle_conn` 里 `call.as_mut()` 共约 12 处，仅调用 `fail` / `observe_response` / `complete` 三个方法；`CallGuard::begin` 在 `spawn_blocking` 里构造。
- 外部 crate 依赖归属：`proxy` 只需 `tokio` / `reqwest` / `serde` / `serde_json`；`cache_salt` 只需 `getrandom`；`call_log` 需要 `rusqlite` / `jiff` / `libc`(unix) / `windows-sys`(windows)。
- `src/` 里有 20+ 处 `confidential_inference_core::{proxy, cache_salt, call_log}::...` 引用；`src/commands/*.rs` 依赖这些路径。
- 另一个并行变更正在改 `frontend/`，本变更不触碰前端与 `openspec/specs/gui-shell/spec.md`。

## Goals / Non-Goals

**Goals:**

- `cinfer-proxy` 的源码面收敛到「参数解析 + 组装 `ProxyRoute` + 启动 + 等信号」，不复制任何转发逻辑。
- GUI 入口与 CLI 入口共用同一份 path 注入与加盐实现，杜绝语义分叉。
- GUI 侧 `src/` 零改动（靠 `pub use` 兼容层）。
- 关闭 `call-log` 时 `cinfer-proxy` 的依赖树里不出现 `rusqlite` / `jiff`。
- `cinfer-proxy` 不产生任何请求元数据落盘：调用日志代码不参与编译。
- `cinfer-proxy` 作为独立产物随 `v*` tag 自动出包，不随 GUI 安装包分发。

**Non-Goals:**

- 不把 `cinfer-proxy` 打进 GUI 安装包（它是独立产物，`tauri.conf.json` 不新增该项）。
- 不为 CLI 提供多路由、守护化、pid 文件、status 子命令。
- 不重构 `config` / `process` / `status` / `certificates` 的现有边界。

## Decisions

### D1：`pre-tng-proxy` 只装 `cache_salt` + `proxy`（+ 可选 call log），不装启动管线

因为 `config` → `proxy::ProxyRoute` 是单向硬依赖，把 `config` 留在 core 是唯一能让 `proxy` 独立的选择。若把 `config` 一并搬入，`pre-tng-proxy` 就变成整条 tng 启动管线，与「CLI 只做反代」的目标冲突。

**备选**：把 `config`/`process`/`status` 全部搬入新 crate（则 CLI 可以顺带拉起 tng）— 被否，违背范围收缩。

### D2：call log 用 cargo feature 门控，不抽运行时 trait

耦合点少且集中在三个方法上，feature 门控的改动量最小。抽 `Session` trait 需要重排 `CallGuard` 的构造与 `Drop` 语义（约 200~300 行），换来的只是「更干净的抽象」，且引入虚调用开销。

**实现要点**：在 `pre-tng-proxy/src/proxy.rs` 顶部按 feature 选择 `CallGuard` 的来源——

```rust
#[cfg(feature = "call-log")]
use crate::call_log::CallGuard;
#[cfg(not(feature = "call-log"))]
use self::no_call_log::CallGuard; // begin 恒返回 None，其余方法为空实现
```

这样 `handle_conn` 内部的 `call.as_mut().is_some_and(...)` / `c.fail(...)` / `c.complete()` **一行都不用加 `#[cfg]`**。仅以下位置需要门控：

- `call_log` 参数的 `Option<CallLog>` 类型（关闭时用不可构造的占位类型）
- `x-confidential-inference-log-source` / `x-confidential-inference-request-id` 的读取与剥离（call log 专属语义）
- `start_proxy_with_log` 的签名（关闭时只导出 `start_proxy`）

`cinfer-proxy` 侧该 feature 恒关：`Cargo.toml` 里写死 `default-features = false`，不暴露为可选开关。因此 CLI 二进制里根本不存在调用日志代码路径——这是编译期事实，不是运行时开关，也就无从「打开」。

**备选**：在 12 处调用点逐个加 `#[cfg]` — 可行但把 `handle_conn` 切碎，维护性更差。**备选**：保留两份转发实现 — 被否，path 注入语义会分叉，`gui-shell` 有十余个 scenario 描述这套语义。

### D3：core 用 `pub use` 保持模块路径不变

`confidential-inference-core/src/lib.rs` 改为：

```rust
pub use pre_tng_proxy::{cache_salt, proxy};
#[cfg(feature = "call-log")] // core 恒开该 feature
pub use pre_tng_proxy::call_log;
```

`src/` 里 `confidential_inference_core::proxy::start_proxy_with_log`、`::cache_salt::CacheSaltHandle`、`::call_log::CallLog` 等路径全部继续有效。这是让 GUI 零改动、并降低与并行前端变更冲突面的关键。

**备选**：改所有调用点指向新 crate — 无行为收益，纯增改动面。

### D4：CLI 只接受 `--upstream`，不接管 tng

「谁拉起 tng」交给调用方（shell 脚本、systemd、容器 entrypoint）。这样 `cinfer-proxy` 不依赖 `config` / `process` / `status` / `certificates`，源码面与依赖面同时最小。

**备选**：CLI 内部按配置文件拉起 tng — 等于把整条启动管线拖入新 crate，与目标冲突。

### D5：盐默认 Ignore，加盐必须显式 opt-in

CLI 的默认姿态应是「纯转发」：不带盐参数时完全不碰 body。GUI 默认是「添加」模式，因为 GUI 用户在设置页显式配置过盐；CLI 用户没有这个交互，静默改 body 违反最小惊讶。

**备选**：与 GUI 对齐默认 Add — 会让 `cinfer-proxy --listen ... --upstream ...` 这种最小命令悄悄改写请求体，被否。

### D6：不代理模型发现，调用方绕过本进程直连 envoy-capi

模型发现不属于反代职责：`cinfer-proxy` 不掌握 capi origin 的派生依据（那需要完整 ingress 结构，住在 `config::read_models_origin`），也不该由它替调用方决定发现目标。约定是调用方**绕过本进程**、直接向 envoy-capi（capi origin）请求模型清单；只有推理请求经本进程转发。

实现上 `ProxyRoute.models_origin` 固定 `None`，现有分支自动走 `write_model_discovery_failure`，**零新增代码**即满足「失败闭合、不伪装空清单」。

**备选**：新增 `--models-origin` 让 CLI 也代理发现 — 被否。这会把 ingress 派生语义拖进 CLI，且与「最纯粹反代」的目标冲突；调用方直连 capi 更简单也更准确。

### D7：参数解析手写，不引入 clap

参数面是 3 个必需 + 3 个可选，手写解析约 60~80 行；workspace 目前无 clap，为一个 bin 引入 derive 依赖不划算。

**备选**：clap derive — 更规范、`--help` 更完整，但增加一个依赖与编译时间。若后续参数继续增长可切换。

### D8：单路由，不支持多 ingress

`start_proxy` 接受 `Vec<ProxyRoute>`，但 CLI 先只构造一条。需要多个入口时用**多进程**替代：`cinfer-proxy` 无状态、纯转发，起两个进程与起两个路由没有功能差异，而 systemd template unit / docker compose 都能自然表达。重复参数组会让手写解析的错误定位（「第 2 组缺 `--remote-host`」）显著复杂化，收益不足以抵消。

**备选**：重复参数组（三个参数可多次出现）或单参形态（`--route listen=...,upstream=...,host=...`）— 数据结构已支持，留作后续增量，不影响本次实现。

### D9：信号处理用 tokio，Windows 只覆盖 Ctrl-C

`tokio::signal::unix::signal(SignalKind::terminate())` + `ctrl_c()` 覆盖 Unix 的 SIGTERM/SIGINT；Windows 没有 SIGTERM，只挂 `ctrl_c()`。收到信号后 `ProxyHandle::stop()` 会 abort 监听 task 并等待退出，端口随之释放。

### D10：CI 增加「关闭 call-log」的编译门禁

`cargo test --workspace` 会把 core 的 `call-log` feature 合并进 `pre-tng-proxy`（feature union），导致 `#[cfg(not(feature = "call-log"))]` 那条路径在现有 CI 中**从不编译**。必须显式增加：

```
cargo check -p cinfer-proxy --no-default-features
```

**备选**：把关闭路径排除出 CI — 被否，编译错误会推迟到首次实际构建 CLI 时才暴露。

### D11：独立发布产物，新增 `release-cli` job

`cinfer-proxy` 独立分发，不随 GUI 安装包走。新增 `release-cli` job，与现有 `release` job 并行，`needs: [ci, check_version]`，复用同一套 4 平台矩阵（Windows x86_64 / Linux x86_64 / Linux aarch64 / macOS aarch64）。

与 GUI 的 `release` job 相比刻意更轻：**不装 Tauri 系统依赖、不装 node、不下载 tng 二进制**，只做 `cargo build --release -p cinfer-proxy --no-default-features --target <target>`，随后归档为 `cinfer-proxy-<version>-<target>.tar.gz`（Windows 为 `.zip`）并附 sha256，上传到同一个 GitHub Release。版本号取自 `cargo metadata` 的 `confidential-inference-client` 版本，与 `check_version` 同源。

**备选**：复用现有 `release` job 顺带产出 CLI — 被否。会让 CLI 产物被 Tauri 构建链绑架（webkit 依赖、前端构建、tng 下载），任一环节失败即拖累 CLI 发布。

## Risks / Trade-offs

- **[关闭 call-log 的路径缺少测试覆盖]** → CI 编译门禁兜住编译错误；该路径的运行时行为由「默认不介入」类 scenario 在 `pre-tng-proxy` 内以 `--no-default-features` 跑一遍最小集成测试覆盖。
- **[`--remote-host` 语义对用户不直观，填错会收到 tng 的 400 recursion]** → `--help` 明确写「填网关 IP[:端口]，不能填本机地址」；启动时把生效的 `listen` / `upstream` / `remote-host` 打到 stderr，便于排查。
- **[feature 门控让 `proxy.rs` 出现两套 `CallGuard` 定义]** → 空实现的 `begin` 恒返回 `None`，并在注释里标注「仅用于关闭 call-log 时保持调用点无分支」；两套定义都放同一文件相邻位置，避免走失。
- **[`proxy.rs` 测试里的 `crate::config::pick_free_port()` 迁移后失效]** → 在新 crate 内提供 5 行本地实现（bind `127.0.0.1:0` 后读端口），不引入对 `config` 的反向依赖。
- **[workspace 级 clippy `-D warnings` 在 feature 关闭时可能报 dead_code]** → 关闭路径下所有仅供 call log 使用的辅助函数（如 `wall_ms`）一并纳入 feature 门控。
- **[与并行前端变更冲突]** → 本变更不触碰 `frontend/` 与 `openspec/specs/gui-shell/spec.md`。但两个变更都编辑 `.github/workflows/ci.yaml`，落在不相交区域：对方在 `ci` job 的前端步骤段，本变更在 `cargo test --workspace` 之后追加一步，并在文件末尾追加独立的 `release-cli` job。冲突风险低，合并时需确认两侧新增都保留。
- **[CLI 与 GUI 产物同 tag 但构建链独立]** → 两者都 `needs: [ci, check_version]`；任一失败则该 tag 的发布不完整，需在 tag 发布后核对两边产物齐全。产物名带 target 后缀，避免与 GUI 安装包混淆。
- **[独立产物缺少分发渠道说明]** → README 的 `cinfer-proxy` 用法一节给出最小命令与「模型发现须直连 capi」的指引，避免用户误以为 CLI 能列模型。

## Migration Plan

1. 新建 `pre-tng-proxy` crate，先整体搬入 `cache_salt` / `proxy` / `call_log` / `call_observer`（不加 feature），确认 `cargo test -p pre-tng-proxy` 通过。
2. 引入 `call-log` feature 与空 `CallGuard`，确认 `cargo check -p pre-tng-proxy --no-default-features` 通过。
3. 改 `confidential-inference-core` 为依赖 + `pub use`，确认 `cargo test --workspace` 与 GUI 编译全绿（此步是「GUI 无感」的验收点）。
4. 新增 `cinfer-proxy` bin crate，实现参数解析、`ProxyRoute` 组装、信号退出。
5. CI 增加编译门禁与 `release-cli` 发布 job。

回滚：每一步都是单次提交可回退；第 3 步之前 `src/` 未改动，回退成本最低。`release-cli` 是纯增量 job，删除即回滚，不影响 GUI 发布。

## Open Questions

- 多路由（多 ingress）是否作为后续增量支持？数据结构已支持 `Vec<ProxyRoute>`，本次以多进程替代；若纳入，仅需新增参数形态与解析，不改核心逻辑。