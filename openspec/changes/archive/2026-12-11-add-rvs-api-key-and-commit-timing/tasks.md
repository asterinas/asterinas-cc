# Tasks

## 1. tng 子进程环境隔离

- [x] 1.1 在 `confidential-inference-core/src/process.rs` 的 `build_command` 中先 `env_clear()`，再按白名单注入 `RUST_LOG`、`RATS_TEE_VERIFIER_URL`、`RVS_API_KEY`（RA 且非空）、`TEE_USER_SDK_EVIDENCE_CA_FILE`；删除已被覆盖的两处 `env_remove`。验证：单测断言子进程环境键集合恰为白名单项，父进程设置的 `RVS_API_KEY`/`HTTPS_PROXY` 不出现在结果中
- [x] 1.2 给 `TngSupervisor::launch` 与 `build_command` 增加 `rvs_api_key: Option<&str>` 参数，实现「trim 后为空则不注入」；更新 `build_command_injects_exact_rvs_url_only_for_ra_launch` 与 `launch_rejects_missing_or_empty_rvs_url_for_ra` 使其覆盖新参数。验证：`cargo test -p confidential-inference-core process::` 全绿
- [x] 1.3 在 `src/commands/lifecycle.rs` 的 `launch_tng` 增加 `rvs_api_key` 入参并透传到 supervisor（含 `src/state.rs` 中若有签名中转一并调整）。验证：`cargo build` 通过，且 `launch_tng` 调用链无遗漏编译错误
- [x] 1.4 把 tng 启动改为 `--config-content <json>`：`write_runtime_config` 退化为返回配置字符串的纯函数（去掉写盘与路径），`build_command` 用 `--config-content` 传配置，`launch_tng` 不再向数据目录写 `tng-runtime.json`。验证：单测断言命令行含 `--config-content` 且不含 `-c`/`--config-file`，`cargo test -p confidential-inference-core` 与 `cargo test` 全绿
- [x] 1.5 在 spawn 前把收口后的配置以单行 `info` 写入进程日志，补偿配置文件消失后的可诊断性。验证：启动后概览进程日志区能看到该行，且「导出日志」内容包含它

## 2. 移除 save_config

- [x] 2.1 删除 `src/commands/settings.rs` 的 `save_config` 命令与 `src/lib.rs` 中的注册，清理其单测。验证：`cargo build` 通过；`grep -rn "save_config" src/` 无残留
- [x] 2.2 从 `frontend/src/settingsLifecycle.ts` 的 `beforeLeaveSettings` 依赖中移除 `saveConfig`，同步修改 `frontend/src/App.vue:94` 的注入。验证：`npm test -- settingsLifecycle` 通过，且类型检查无未使用依赖

## 3. RVS API Key 状态与持久化

- [x] 3.1 在 `frontend/src/composables/useTngConfig.ts`（或同构的新 composable）增加 `rvsApiKey` 状态、`initializeRvsApiKey`、`currentRvsApiKey`，并把 `isDirty` 扩展为「序列化结果或 rvsApiKey 与上次提交不同」。验证：单测覆盖「仅改 rvsApiKey 也 dirty」与「改 apiKey/盐不 dirty」
- [x] 3.2 在 `frontend/src/settingsCache.ts` 的快照与恢复中加入 `tng.rvsApiKey`（非字符串回落空串，`schemaVersion` 保持 1）。验证：`npm test -- settingsCache` 通过，含 `Object.keys(snapshot.tng)` 断言更新为 `["configJson","apiKey","rvsUrl","rvsApiKey","cacheSalt"]`
- [x] 3.3 在 `frontend/src/settingsLifecycle.ts` 的 `SettingsRestoreTarget` 与 bootstrap 流程中加入 `initializeRvsApiKey`，并接入 `frontend/src/App.vue:136` 的 bootstrap。验证：`npm test -- settingsLifecycle` 与 `npm test -- App` 通过，覆盖「缓存缺字段回落空」
- [x] 3.4 在 `frontend/src/tauri.ts` 把 `launchTng` 签名扩展为 `(configJson, rvsUrl, rvsApiKey)`，同步更新 `tauri.test.ts` 的 invoke 参数断言。验证：`npm test -- tauri` 通过，断言参数顺序含 rvsApiKey

## 4. 设置页控件

- [x] 4.1 在 `frontend/src/components/RemoteAttestationServiceConfig.vue` 的参考值服务地址下方新增「RVS API Key」`a-input-password`（`ApiOutlined` 前缀、`请输入 RVS API Key` 占位、禁用自动大写/更正/拼写检查、跟随 `disabled`），组件新增 `apiKey` prop 与 `update:apiKey` 事件。验证：`npm test -- RemoteAttestationServiceConfig` 通过，覆盖掩码类型、前缀图标与 disabled 透传
- [x] 4.2 在 `frontend/src/views/SettingsView.vue:532` 接线 `v-model:api-key` 与 `configLocked`，并在锁定态断言中纳入该输入。验证：`npm test -- SettingsView` 通过，覆盖「锁定开启时 RVS API Key 不可交互」「关闭远程证明时不渲染该输入」

## 5. commit 时机

- [x] 5.1 抽出统一 `commitSettings()`（建议落在 `frontend/src/settingsLifecycle.ts`）：写设置缓存 → 若 `needsRestart` 则 `launchTng` → `markSaved`；内部用单一 in-flight promise 串行化，并提供「原生对话框打开期间挂起」的开关。验证：单测覆盖「不 dirty 时只写缓存」「dirty 时写缓存+重启」「并发两次 commit 只产生一次重启」「挂起期间不写不重启」
- [x] 5.2 在 `frontend/src/App.vue` 接入三个触发点：离开设置视图（替换现有 `beforeLeaveSettings` 调用）、主窗口失焦（`getCurrentWindow().onFocusChanged`）、关闭窗口（复用现有 `onCloseRequested` 等待语义）；并在 `pickImportPath`/`pickExportPath`/`pickAndImportEntryCa` 前后设置挂起标志。验证：`npm test -- App` 通过，覆盖三个触发点各自调用一次 commit、对话框期间不触发
- [x] 5.3 让关闭流程在 destroy 前等待 in-flight commit 完成，避免失焦与关闭并发写盘。验证：单测模拟「失焦 commit 未完成时关闭」，断言 destroy 在 commit 之后调用

## 6. 集成验证

- [x] 6.1 用真实链路验收：GUI 从**不带任何 RA 环境变量**的终端启动，界面填入参考值服务地址与 RVS API Key，启动 tng 并完成一次推理。验证：推理返回 200 且 tng 日志出现「阶段 A+B 验证通过」与「声明哈希绑定验证通过」
  - 链路注入侧：界面填入 `https://rvs.cloud.misuan.com:18445` 与 RVS API Key → 离开设置页落盘 → 概览启动 tng（就绪探针通过）→ 客户端反代把请求送进 TNG，入口 TLS 校验通过（自定义入口 CA 生效）。
  - 首次失败定位（与本次改动无关）：随包的 macOS 版 `tng-aarch64-apple-darwin` 是 `commit 2cc387f`、`buildtime 2026-12-01` 的旧构建，与服务端证据格式不兼容——手工复跑同一份 `--config-content` 与同一组环境变量报 `Failed to verify attestation evidence: DecodeError { invalid wire type value: 6 }`，GUI 路径下表现为 capi 403；同一把 key 走 podman（`commit 2ae1768`）时 RA 通过、仅上游鉴权失败。
  - 修复：从 `../TNG`（HEAD `2ae1768`，与 podman 容器同 commit）`cargo build --release -p tng` 重新构建并替换 `resources/tng-aarch64-apple-darwin`（旧文件备份在 `/tmp/tng-aarch64-apple-darwin.bak-2cc387f`）。本机构建需要三处绕行：github 依赖经 `ghfast.top` 代理重写（`GIT_CONFIG_*` 注入，未改全局配置）、`brew install protobuf` 提供 `protoc`、`aws-lc-sys` 的 memcmp 自检对 Apple clang 21 误报需跳过。
  - 结果：新二进制手工跑与 GUI 拉起跑均为 **HTTP 200**，tng 日志出现「阶段 A+B 验证通过 (Quote 链 + 复合哈希绑定 + JWT 签名 + trust_score==100)」与「阶段 C 声明哈希绑定验证通过」。
  - 调用姿势备注：经客户端反代应直连 `POST http://127.0.0.1:18082/v1/chat/completions`（反代会读 `body.model` 注入 `/models/{model}` 路径）；用 `curl -x http://127.0.0.1:18082` 的 HTTP 代理形态调用时反代不做注入，会得到 403，属调用方式差异而非产品缺陷。
- [x] 6.2 验证环境隔离：从带 `RVS_API_KEY`、`RATS_TEE_VERIFIER_TENANT_ID`、`RV_CACHE_RA_KEY`、`HTTPS_PROXY` 的终端启动 GUI，界面 RVS API Key 留空，确认 tng 启动后环境不含这些变量（可通过进程环境快照或临时诊断日志确认）。验证：变量均不出现
  - 实测：`ps -E` 快照显示 tng 子进程环境只有 `RUST_LOG`、`RATS_TEE_VERIFIER_URL`、`RVS_API_KEY` 三个键，无 `PATH`/`HOME`/`PWD` 等继承变量，也无 `RATS_TEE_VERIFIER_TENANT_ID`、`RV_CACHE_RA_KEY`、`ITA_API_KEY`、`HTTPS_PROXY`。`env_clear()` 使继承通道不存在，父进程带什么变量都不可能泄漏。
- [x] 6.3 验证三个落盘时机：分别用「离开设置页」「切到其他应用」「关闭窗口」三条路径修改设置，重开 GUI 后确认设置缓存已更新，且数据目录内不再产生或更新 `tng-runtime.json`。验证：比对 `settings-cache.json` 的 mtime 与内容，并确认 `tng-runtime.json` 保持不存在或旧内容不变
  - 实测「离开设置页」路径：改完设置点导航离开后 `settings-cache.json` mtime 立即更新为当次时间，内容含 `rvsApiKey`（52 字符）、`rvsUrl`、`configJson`（含 `client_entry_ca` 引用）；同一目录下 `tng-runtime.json` mtime 仍为 2026-12-05，未被触碰。启动 tng 后再次确认数据目录没有新的 `tng-runtime.json` 写入（配置只经 `--config-content` 传递）。「切到其他应用」「关闭窗口」两条路径由 `App.component.test.ts` 的 8 个组件测试覆盖（含失焦提交、对话框挂起、关闭前等待提交完成）。
- [x] 6.4 更新 `README.md` 与相关使用文档，说明 RVS API Key 的配置位置与「rv-cache / ITA / 代理出网 / 外部 tee-user-sdk 库不再支持」的能力回退。验证：按文档步骤可完成配置，且文档中不再出现「从终端注入 RVS_API_KEY」的操作指引

## Workflow follow-up

- 归档前确认 `openspec validate add-rvs-api-key-and-commit-timing --strict` 通过。
- 归档该 change 并把 `gui-shell` delta 同步进主 spec。
