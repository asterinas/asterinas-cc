# Design

## Context

动机见 `proposal.md`。实现前需要知道的现状约束：

- `confidential-inference-core/src/proxy.rs` 用单个 `UPSTREAM_TIMEOUT = 60s` 同时约束建连（`TcpStream::connect`）和每次 `up_rd.read`，因此 reasoning 阶段的静默与"上游挂死"无法区分。
- `handle_conn` 当前有 8 个参数（`client`、`internal_port`、`remote_host`、`models_origin`、`models_ca_files`、`diagnostics`、`salt`、`call_log`），已触发 `clippy::too_many_arguments`。
- `src/lib.rs` 2013 行，包含 Tauri 命令、`AppState`、取消注册表、资源解析、设置缓存读写与 23 个单元测试。
- `call_log.rs` 的 `AgentCall::begin_attempt` 在持有 `std::sync::Mutex` 时调用 `log.reserve_client()`（同步等写线程回包）；`AgentAttempt::finish` 由代理读循环调用并抢同一把锁。
- 清理设置保存路径为 `persist_call_log_cleanup_settings` → `log.set_retention_days`。
- `validate_retention_days` 只校验下限 7；前端允许到 `0xffff_ffff`。
- 代理剥离 6 个内部请求头，其中 4 个（`agent-run-id`、`logical-call-id`、`attempt`、`attempt-id`）全仓库无人发送。
- `jiff` 显式启用 4 个时区特性；`tzdb-concatenated` 只被 Android 的 `tzdata` 读取路径使用，`bundled` 与 `zoneinfo` 均不依赖它。
- CI 的 `cargo test` 未带 `--workspace`，实际只跑根 package；clippy 为 `continue-on-error`。

## Goals / Non-Goals

**Goals:**

- 让反代的上游等待语义与"模型可能长时间静默"这一事实一致，并且超时行为可被测试覆盖而无需真实等待分钟级时长。
- 把命令层拆到可按资源域定位的模块，同时保持 IPC 契约与外部集成测试的导入路径不变。
- 让 clippy 与测试在 CI 中成为真正的门禁，而不是报告。
- 修复本轮扫描发现的状态一致性与并发问题。

**Non-Goals:**

- 不引入超时的运行时可配置项（先固定常量，按观测结果再定）。
- 不为首字节超时与空闲超时新增独立错误码（见 D11）。
- 不改调用日志表结构，不做历史数据迁移。
- 不处理 TNG 进程生命周期、keep-alive、模型发现连接复用、写方向超时。

## Decisions

### D1 三段超时用可注入结构，而不是三个全局常量

定义 `Timeouts { connect, first_byte, idle }`，生产走 `DEFAULT_TIMEOUTS`（10s / 300s / 300s），测试传入毫秒级时长。

- 为什么不直接改 `UPSTREAM_TIMEOUT` 的值：无法验证"阶段选择"是否正确，测试只能靠真实等待。
- 为什么不用环境变量或 feature flag 注入：会泄漏到生产二进制，且 CI 与本地行为不一致。
- 为什么首字节与空闲取同一量级（300s）：两者都受模型侧排队与 reasoning 影响，没有证据支持给它们不同值；分开命名是为了将来可独立调整。

### D2 参数按来源打包

把路由目标打包成 `ConnTarget`（`internal_port`、`remote_host`、`models_origin`、`models_ca_files`），超时打包成 `Timeouts`，`handle_conn` 从 8 个参数收敛到 6 个。

- 备选：给 `handle_conn` 加 `#[allow(clippy::too_many_arguments)]`。否决，因为同文件里的 Tauri 命令用该 allow 是为了保持扁平 IPC 契约，`handle_conn` 是内部函数，没有这个理由。

### D3 命令层按资源域拆分，公开路径保持不变

`src/lib.rs` 只保留 `run()`、`Builder`、`generate_handler!` 与模块声明；命令分到 `commands/{lifecycle,call_log,inference,settings,cache_salt,certificates}.rs`，`AppState` 与取消注册表进 `state.rs`，tng 二进制解析进 `resources.rs`，测试辅助进 `test_support.rs`。

- `run_logged_agent_turn` 在 crate 根 `pub use`，因为外部集成测试按 crate 路径导入它。
- 本轮新增的清理设置命令归入 `commands/call_log.rs`，与调用日志查询同域。
- 拆分是纯移动：不改变函数签名、可见性或 `generate_handler!` 顺序。逐函数比对确认，并用 `cargo test --workspace` 兜底。

### D4 clippy 清零后再开门禁

顺序固定为"拆分 → 修存量 → 开 `-D warnings`"。先拆是因为拆分本身会移动代码并可能带出新告警；先修后开是为了让门禁的第一次失败有明确归因。

CI 侧同时修正 `cargo test` → `cargo test --workspace`：当前命令只跑根 package，`confidential-inference-core` 的 200 多个测试在 CI 中从未执行（本地失败、CI 全绿即为证据）。

保留 SARIF 上传，但它不再是唯一的 clippy 出口。

### D5 声明最低 Rust 版本（MSRV）而不是固定工具链

在 `[workspace.package]` 声明 `rust-version = "1.90"`，各成员用 `rust-version.workspace = true` 继承。

- 下限怎么定：`tauri` 2.12 声明 `rust-version = "1.90"`，是全部 421 个带声明的依赖里最高的；代码侧还需要 edition 2024 的 let-chain 与 `slice::as_chunks`（两者在 1.88 稳定）。实测 `cargo +1.90 check --workspace --all-targets` 通过。
- 为什么不用 `rust-toolchain.toml` 固定到具体版本：固定版本会阻止开发者使用更新的 stable，每次升级都要改文件；MSRV 只声明下限，更高版本照常可用，低于下限时 Cargo 直接拒绝构建。
- 为什么不在 CI 里单独跑 MSRV 任务：本次只声明约束，不引入额外的 CI 矩阵；需要时再单独提案。

### D6 清理设置先应用、后持久化

`save_call_log_cleanup_settings` 改为：`set_retention_days(new)` → 成功则 `persist(new)` → 若 persist 失败，`set_retention_days(old)` 回滚并返回错误。

- 备选：先 persist 再 apply（当前实现）。否决，因为 apply 失败会留下"界面报失败、重启后生效"的脏状态。
- 备选：把两者做成事务。否决，文件写入与写线程状态无法纳入同一事务，回滚已足够。
- 已知残留：回滚本身失败时，后台按新值清理而缓存是旧值。概率极低（写线程刚接受过一次命令），且方向是"多保留"而非"多删除"。

### D7 保留天数限制在 7 到 3650 天

`validate_retention_days` 增加上限校验；前端 `validRetentionDays` 同步。读取历史缓存时，超过上限的值收敛到 3650 并回写，不回落默认 30。

- 为什么读时 clamp 而不是回落默认值：回落到 30 会让原本"几乎不清理"的用户突然开始删除 30 天前的日志，属于数据丢失风险；clamp 到 10 年等价于仍不清理。
- 为什么是 3650：远大于任何现实保留需求，同时避免用户输入 `0xffff_ffff` 这类无意义值。

### D8 `AgentCall` 的建档移出状态锁（两段式）

`begin_attempt` 改为：

1. 持锁：检查 `ended`，计算 `index` 与 `started_after_ms`，插入占位 attempt（`update: None`），标记 `need_reserve = record.is_none()`，释放锁。
2. 锁外：`need_reserve` 时调用 `reserve_client()` 取 id。
3. 再次持锁：回填 id；若期间 `end()` 已把 record 取走（本轮已结算），把刚建的行按取消处理，避免留下永久 `running` 行。

`finish_if_ready` 需要能处理"attempt 存在但 id 未回填"的中间态：该状态下不结算。

- 备选：把锁换成 `tokio::sync::Mutex`。否决，`AgentAttempt::finish` 在同步路径（代理读循环的 `complete()`）调用，无法 `await`。
- 备选：保留持锁 reserve，只把 `finish` 改成 `try_lock` 重试。否决，会丢更新或引入忙等。

### D9 删除 4 个死请求头

从剥离列表中移除 `x-confidential-inference-agent-run-id`、`-logical-call-id`、`-attempt`、`-attempt-id`，保留 `-log-source` 与 `-request-id`（仍用于来源标记与取消关联）。

- 行为变化：这 4 个头不再被剥离，会按普通请求头透传。由于代理已不读取它们，不影响授权、路由或日志关联。
- 保留的 2 个仍必须剥离：它们参与来源判定与取消匹配，透传会破坏本地语义。
- 同步调整 `tests/call_log_proxy.rs` 中针对 `agent-run-id` 的断言，改为断言仍在使用的头被剥离。

### D10 `jiff` 去掉 `tzdb-concatenated`

保留 `tz-system`（本地时区）、`tzdb-zoneinfo`（Unix 的 IANA 数据库，也是时区测试的前提）、`tzdb-bundle-platform`（Windows 的打包数据库）。去掉 `tzdb-concatenated`：它只启用 Android `tzdata` 读取路径，而 `bundled` 模块直接解析 `jiff-tzdb` 数据，不依赖它。

- 验证门槛：`cleanup_schedule_tests` 的三个时区用例（含 Kathmandu +05:45 与纽约 DST）全绿，且 Windows 目标 `cargo check` 通过。任一失败则恢复该特性并把本项记为不做。

### D11 超时摘要不新增错误码

`client_response_wait_failed` 同时覆盖首字节超时与空闲超时，详情摘要改为「本地代理等待上游响应超时」，不再声明秒数。

- 备选：拆成 `client_response_first_byte_timeout` 与 `client_response_idle_timeout`。否决，会扩散到错误码契约、文档表格、前端映射与历史数据（老记录仍是旧码），收益只是诊断细节；需要时再单独提案。
- 之所以必须去掉"60 秒"：新实现下 60 秒不再对应任何超时值，保留会直接误导用户。

## Risks / Trade-offs

- **[300 秒仍不足以覆盖超长 reasoning]** → 先按常量上线，观察 `client_response_wait_failed` 的实际分布；需要时再提案把首字节与空闲做成可配置（见 Open Questions）。
- **[拆分引入可见性回归]** → 拆分后必须 `cargo test --workspace` 全绿，且外部集成测试 `tests/agent_log_group.rs` 不改一行即可编译。
- **[clippy 门禁因新代码反复变红]** → CI 与本地都跑 `-D warnings`；MSRV 声明保证低于下限的环境在构建阶段就失败，而不是在 clippy 阶段给出难以解释的告警差异。
- **[D7 的 clamp 会让少数用户的保留期从"无穷"变成 10 年]** → 实际不会删除任何现存数据（10 年），但会在缓存里改写该值；属于可接受的规范化。
- **[D8 的两段式增加中间态]** → 用"已 end 但 id 未回填"的测试覆盖，确保不留下 `running` 行。
- **[D9 让 4 个命名空间头透传到上游]** → 代理不再读取它们，无授权影响；若下游对未知头敏感，可回退为继续剥离。
- **[D10 去掉特性后 Windows 时区解析退化]** → 以 Windows 目标编译检查 + 单元测试为准，失败即恢复。

## Migration Plan

1. 无数据库迁移：`calls` 表结构与列不变。
2. 设置缓存：启动时读到越界 `retentionDays` 会 clamp 并回写，属于幂等规范化。
3. 回滚策略：三个任务组（超时 / 拆分 / 门禁）互相独立，可单独 revert；clippy 阻断若造成阻塞，可临时恢复 `continue-on-error` 而不影响前两组。

## Open Questions

- 首字节与空闲超时是否需要暴露为用户可配置项：需要观测一段时间的实际超时分布再定，不影响本次规格与任务拆分。