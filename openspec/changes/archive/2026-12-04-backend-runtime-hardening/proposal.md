# Proposal

## Why

反代对上游使用单一 60 秒超时，同时作用于建连和每次读响应块；模型在 reasoning 阶段静默超过 60 秒就会被判为上游失败并断开，用户看到的是"响应超时"，实际链路仍然正常。同时 `src/lib.rs` 已增长到 2013 行，命令、状态、资源解析和测试混在一个文件里；clippy 门禁仍是"只报告不阻断"，主干上已有 7 条告警。

本轮重新扫描最新代码时还发现 6 处未处理的问题：超时语义变更后用户可见文案与规格没有对应能力承载、清理设置"先落盘再应用"会留下不一致状态、保留天数没有上限、`AgentCall` 在持锁状态下做阻塞写入、4 个保留请求头已成死契约、`jiff` 打开了全部时区特性。

## What Changes

- **反代上游超时分段**：建连 10 秒、首字节 300 秒、块间空闲 300 秒三段独立超时；取消响应总时长上限。超时通过可注入结构传入，测试用短时长验证阶段选择。
- **超时语义同步**：错误摘要不再写死"连续 60 秒"，改为区分首字节超时、块间空闲超时与建连失败；同步更新调用日志规格、界面文案、使用指南和对应测试。
- **命令层拆分**：`src/lib.rs` 按资源域拆为 `commands/{lifecycle,call_log,inference,settings,cache_salt,certificates}` 与 `state.rs`、`resources.rs`、`test_support.rs`；纯移动，公开符号与 IPC 契约不变。
- **clippy 阻断**：清零存量告警，CI 改为 `-D warnings` 阻断；在 Cargo.toml 声明最低 Rust 版本（MSRV 1.90）；CI 的 `cargo test` 改为 `cargo test --workspace`（当前命令只跑根 package，core 的 200 多个测试在 CI 中并未执行）。
- **清理设置应用顺序**：改为先应用到日志写线程、成功后再写设置缓存，避免"界面报失败、重启后却生效"。
- **保留天数上限**：前后端共同限制保留天数上限，越界时拒绝保存并提示；规格补上边界。
- **`AgentCall` 锁范围收敛**：把阻塞的 SQLite 建档移出状态锁，避免代理读循环在 `AgentAttempt::finish` 上阻塞 tokio worker。
- **删除死请求头**：移除已被内存发送标记取代的 3 个保留请求头（`agent-run-id`、`logical-call-id`、`attempt`、`attempt-id` 中无人发送的部分），保留日志来源与请求 ID 两个仍在使用的头。
- **`jiff` 特性收敛**：只保留 `tz-system` 与 `tzdb-bundle-platform`，去掉重复的时区数据源。
- **文档迁移说明**：把"旧开发库表结构会导致日志初始化失败"改为说明启动时自动迁移。

## Capabilities

### New Capabilities

无。

### Modified Capabilities

- `gui-shell`: 新增"反代上游超时分段"需求，明确建连、首字节、块间空闲三段超时与"不设响应总时长上限"。
- `client-call-log`: 修改错误摘要需求，使超时摘要不再绑定固定 60 秒，并区分建连失败、首字节超时与块间空闲超时；修改本机持久化需求，补充保留天数上限。

## Impact

- **代码**：`confidential-inference-core/src/proxy.rs`、`confidential-inference-core/src/call_log.rs`、`confidential-inference-core/src/certificates.rs`、`src/lib.rs` 及新增 `src/commands/*`、`src/state.rs`、`src/resources.rs`、`src/test_support.rs`。
- **前端**：`frontend/src/views/CallLogView.vue` 与其测试（仅超时摘要文案）、`frontend/src/views/SettingsView.vue`（保留天数上限）。
- **配置与依赖**：`.github/workflows/ci.yaml`、根 `Cargo.toml` 与各成员 manifest 的 `rust-version`、`confidential-inference-core/Cargo.toml`。
- **规格与文档**：`openspec/specs/gui-shell/spec.md`、`openspec/specs/client-call-log/spec.md`、`docs/confidential-inference-ui-guide.md`。
- **不涉及**：TNG 进程生命周期、keep-alive、模型发现连接复用、写方向超时。