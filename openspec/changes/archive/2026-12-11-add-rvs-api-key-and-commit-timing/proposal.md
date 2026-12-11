# Proposal

## Why

GUI 无法配置 RVS API Key。tng 直接从父进程环境读取 `RVS_API_KEY`，因此只有从带该变量的终端启动 GUI 才能完成远程证明；从 Dock 双击启动时远程证明失败，且失败原因在界面上不可见、也无法通过界面修复。

同时，设置持久化与 tng 运行态不同步：设置缓存只在窗口关闭时落盘（崩溃或被强杀即丢失 apiKey、缓存盐与 RVS 地址），而 tng 配置却在离开设置页时就写入 `tng-runtime.json` 并重启。更根本的是 `save_config` 把 `tng-runtime.json` 当成持久化路径——这个文件只是 `tng launch` 的输入，写它本应是启动 tng 的副作用，不该存在「只保存不启动」的独立路径。

## What Changes

- 在设置页「远程证明服务配置」块内、参考值服务地址下方新增 **RVS API Key** 字段。控件效果与推理用 API Key 一致：掩码输入、前置图标、禁用自动大写/自动更正/拼写检查、锁定 TNG 配置时不可交互。该值持久化在设置缓存 `tng` 段，**不进入** TNG 配置 JSON、不进入导入导出。
- RVS API Key 参与 dirty：值变化时按 commit 语义重启 tng 才生效。
- **BREAKING**：设置落盘时机收敛为一次原子 commit，触发点为「离开设置页」「窗口失焦」「关闭窗口」。commit = 写设置缓存 + （需要时）拉起 tng；不再有独立的「保存配置」步骤。
- **BREAKING**：删除 `save_config` 命令，tng 配置不再落盘为文件。启动时改为用 `tng launch --config-content <json>` 直接传递配置（tng 的 `LaunchOptions` 本就支持 `--config-file` 与 `--config-content` 二选一），因此 `tng-runtime.json` 不再产生，也不存在临时文件的权限、残留与删除竞态问题。为补偿可诊断性，启动前把收口后的配置以单行 `info` 写入 tng 进程日志。
- tng 子进程以 `env_clear()` 启动，只注入显式白名单：`RUST_LOG`、`RATS_TEE_VERIFIER_URL`、`RVS_API_KEY`、`TEE_USER_SDK_EVIDENCE_CA_FILE`。租户 ID 使用 tng 内置常量，不做字段。
- 明确不支持并由 GUI 剥离：`RV_CACHE_RA_KEY`、`TEE_USER_SDK_LIB`、`ITA_API_KEY`、`RATS_TEE_VERIFIER_CA`、`HTTP_PROXY`/`HTTPS_PROXY`/`ALL_PROXY`/`NO_PROXY` 等代理变量。

## Capabilities

### New Capabilities

（无。本次改动修改既有 GUI 行为，不引入新的系统能力。）

### Modified Capabilities

- `gui-shell`: 远程证明配置块增加 RVS API Key 字段与其注入语义；设置缓存的 flush 时机从「仅关闭窗口」扩展为「离开设置页 / 窗口失焦 / 关闭窗口」，缓存内容增加 RVS API Key；「设置页离开时自动保存并自动重启」改为统一的原子 commit 语义；新增 tng 子进程环境隔离与注入白名单要求。

## Impact

- 前端：`views/SettingsView.vue`、`components/RemoteAttestationServiceConfig.vue`、`settingsCache.ts`、`settingsLifecycle.ts`、`composables/useTngConfig.ts`、`tauri.ts`、`App.vue`
- Rust：`src/commands/lifecycle.rs`（`launch_tng` 增参）、`src/commands/settings.rs`（删除 `save_config`）、`src/lib.rs`（注销命令）、`confidential-inference-core/src/process.rs`（`env_clear` + 白名单注入）、`src/state.rs`
- 测试：`settingsCache.test.ts`、`settingsLifecycle.test.ts`、`SettingsView.component.test.ts`、`RemoteAttestationServiceConfig.component.test.ts`、`App.component.test.ts`、`tauri.test.ts`、`process.rs` 与 `settings.rs` 单测
- 持久化数据：`settings-cache.json` 的 `tng` 段新增 `rvsApiKey`；`schemaVersion` 保持 1，缺失或非字符串时回落空串
- 能力回退（需在文档中明示）：GUI 拉起的 tng 不再继承父进程环境，因此 rv-cache 模式、Intel Trust Authority 证明、经环境代理出网、外部 tee-user-sdk 库均不再可用
