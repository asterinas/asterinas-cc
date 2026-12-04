# Tasks

## 1. 命令层拆分（纯移动）

- [x] 1.1 建立 `src/state.rs`、`src/resources.rs`、`src/test_support.rs`、`src/commands/mod.rs` 骨架，验证 `cargo check` 通过且 `src/lib.rs` 只剩 `run()`、`Builder`、`generate_handler!` 与模块声明
- [x] 1.2 把生命周期、调用日志（含清理设置）、推理、设置、cache_salt、证书命令迁入 `src/commands/*`，验证 `generate_handler!` 的命令列表与拆分前逐项一致
- [x] 1.3 把 25 个单元测试随被测模块迁移，验证 `cargo test -p confidential-inference-client` 全绿且测试数与拆分前一致
- [x] 1.4 在 crate 根重新导出 `run_logged_agent_turn`，验证 `cargo test --workspace` 中 `tests/agent_log_group.rs` 一行未改即可编译通过

## 2. 反代上游超时分段

- [x] 2.1 引入 `Timeouts` 与 `ConnTarget` 替换 `UPSTREAM_TIMEOUT`，验证 `handle_conn` 参数降为 6 个且 `cargo clippy` 不再报 `too_many_arguments`
- [x] 2.2 建连用建连超时、响应读取按首字节与块间空闲分别计时，验证三个新增测试（首字节长静默保持、块间空闲超时、建连失败快速返回）通过
- [x] 2.3 补一条生产常量断言（首字节与空闲均大于 60 秒），验证该测试通过
- [x] 2.4 同步超时摘要文案：`CallLogView.vue` 与组件测试改为「本地代理等待上游响应超时」，`docs/confidential-inference-ui-guide.md` 错误码表同步，验证 `frontend/src`、`docs` 与核心代码中无 `连续 60 秒` 残留（主规格文案由归档同步替换）

## 3. 并发与状态一致性

- [x] 3.1 `AgentCall::begin_attempt` 改为两段式（锁内占位、锁外建档、回填 id），验证新增测试覆盖「已 end 但 id 未回填不结算」且不残留 `running` 行
- [x] 3.2 清理设置改为先 `set_retention_days` 再写缓存、persist 失败回滚，验证新增测试：apply 失败时设置缓存保持原值
- [x] 3.3 保留天数补上限 7 到 3650：后端校验、读缓存越界值 clamp 到上限、前端 `validRetentionDays` 同步，验证后端 clamp 测试与前端越界输入测试通过
- [x] 3.4 更新 `docs/confidential-inference-ui-guide.md` 的保留天数说明，验证文档描述与 `client-call-log` 增量规格一致

## 4. 依赖与死契约清理

- [x] 4.1 从剥离列表移除 4 个无人发送的内部请求头，验证 `tests/call_log_proxy.rs` 改为断言 `log-source` 与 `request-id` 被剥离且测试通过
- [x] 4.2 `jiff` 去掉 `tzdb-concatenated`，验证 `cleanup_schedule_tests` 三个时区用例全绿，且隔离的最小 crate 在 `x86_64-pc-windows-msvc` 下编译通过（仓库整体的 Windows 检查受阻于 `aws-lc-sys` 需要 Windows SDK，与 jiff 无关）
- [x] 4.3 修正 `docs/confidential-inference-ui-guide.md` 中「旧开发库表结构导致日志初始化失败」的说法，验证文档说明启动时自动迁移

## 5. clippy 与 CI 门禁

- [x] 5.1 清零 clippy 告警（`is_multiple_of`、`as_chunks`、`truncate`、`collapsible_if` 及 `--all-targets` 暴露的 11 条测试代码告警），验证 `cargo clippy --workspace --all-targets --all-features -- -D warnings` 输出 0 告警
- [x] 5.2 在 `[workspace.package]` 声明 `rust-version = "1.90"` 并由各成员继承，验证 `cargo metadata` 中四个 crate 的 `rust_version` 均为 1.90、`cargo +1.90 check --workspace --all-targets` 通过、`cargo +1.89 check` 因 `tauri-*` 要求 1.90 而失败
- [x] 5.3 CI 的 clippy 步骤改为阻断（保留 SARIF 上传）并把 `cargo test` 改为 `cargo test --workspace`，验证 `.github/workflows/ci.yaml` 中 clippy 步骤无 `continue-on-error` 且带 `set -o pipefail`
- [x] 5.4 运行 `cargo fmt --all --check`，验证格式检查通过

## 6. 集成校验

- [x] 6.1 依次运行 `cargo fmt --all --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo test --workspace`，验证三项全绿（273 个测试）且前端 273 个测试同时通过
- [x] 6.2 运行 `openspec validate backend-runtime-hardening --strict`，验证变更通过严格校验

## Workflow follow-up

- 把 `gui-shell` 与 `client-call-log` 的增量同步进主规格，再归档本变更。
- 按"实现 + 归档"两次提交上限提交，提交前确认工作区不含 `frontend-quality-baseline` 的改动。