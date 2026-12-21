# Design

## Context

See `proposal.md` — Why。影响设计的既有事实：

- 设置状态分两处：`ConfigModel`（`frontend/src/formspec.ts`，序列化为用户侧 TNG 配置，其中 `rvsUrl` 以 `client_rvs_url` 往返并在写 tng 配置前剥离）与模块级 ref（`useInferenceConfig.apiKey`、`useCacheSaltConfig`）。只有 `ConfigModel` 参与 `isDirty()`。
- 持久化只有一处真实产物：`settings-cache.json`（`tng` 段 + `client` 段，0600，原子 rename）。`tng-runtime.json` 无任何读者，唯一消费者是 `tng launch -c`；但当前 `save_config`（`src/commands/settings.rs:293`）在不起 tng 的情况下也写它。
- tng 的 `LaunchOptions` 同时支持 `--config-file` 与 `--config-content`，二者互斥且必须择一（二进制内文案：`Either --config-file or --config-content should be set` / `Cannot set both ...`），因此配置可以完全不落盘。
- tng 子进程由 `spawn_managed` 启动，未调用 `env_clear()`，因此继承 GUI 进程全部环境变量。`build_command`（`confidential-inference-core/src/process.rs:266`）目前只设 `RUST_LOG`，并在 RA 分支设 `RATS_TEE_VERIFIER_URL` 与 `TEE_USER_SDK_EVIDENCE_CA_FILE`。
- 二进制实测：`resources/tng-aarch64-apple-darwin` 内嵌 `00000000-0000-0000-0000-000000000002` 作为 `RATS_TEE_VERIFIER_TENANT_ID` 默认值；`RVS_API_KEY`、`RV_CACHE_RA_KEY` 的名字不在主二进制字符串表中（由 tee-user-sdk 组件读取），说明 tng 的环境变量面无法靠扫二进制穷举。

## Goals / Non-Goals

**Goals:**

- 让 RVS API Key 可配置、可持久化、可注入，且不出现在任何可导出或可分享的产物里。
- 把「落盘」与「重启 tng」收敛成一次原子 commit，消除「磁盘新、运行态旧」与「只保存不启动」两条中间路径。
- 让 tng 子进程环境由 GUI 完全决定，消除不可见的环境继承旁路。

**Non-Goals:**

- 不引入设置缓存加密或系统钥匙串。两个凭据继续以 0600 明文存放，与现状一致。
- 不实现 rv-cache 模式、ITA 证明、代理出网、外部 tee-user-sdk 库的配置入口。
- 不改变 `settings-cache.json` 的 `schemaVersion`，不改变缓存文件位置与写入方式。
- 不改变反代、盐注入、模型发现等与本次无关的链路。

## Decisions

### D1：RVS API Key 不进 `ConfigModel`

放在独立的模块级状态（与 `useInferenceConfig.apiKey` 同构），只进设置缓存 `tng.rvsApiKey`。

- 备选：在 `ConfigModel` 增加 `client_rvs_api_key` 并序列化进 JSON —— 否决，因为该 JSON 会被「导出 JSON」写盘、被「原始 JSON」标签页展示，等于把凭据放进可分享产物。
- 后果：它不参与 `serialize(model)`，因此 dirty 判定必须单独比较，见 D3。

### D2：commit 是唯一写盘入口，tng 配置完全不落盘

```
commit():
  1. flush settings-cache.json              // 唯一持久化
  2. if (needsRestart) launch_tng(...)      // 配置经 --config-content 传给子进程 → spawn → 起反代
```

删除 `save_config` 命令及其在 `beforeLeaveSettings` 中的 save 阶段，同时删除 `write_runtime_config` 的写盘职责：它退化为「生成配置字符串」的纯函数。

- 备选 1：保留 `save_config`，让「不启动 tng 时也写一份配置」—— 否决，这正是被纠正的概念错误。
- 备选 2：把配置文件挪到应用数据目录的 `run/` 子目录—— 否决，Windows 的 `app_data_dir()` 是 Roaming 目录，把运行期产物放进去语义错误，且仍需管理权限与残留。
- 备选 3：挪到 `std::env::temp_dir()` 并在启动后删除—— 否决，「启动后立即删除」存在竞态（Unix 上子进程可能尚未打开文件即 `ENOENT`，Windows 上句柄未释放导致删除失败），需要 `NamedTempFile` 随 supervisor 生命周期管理，复杂度高于直接不落盘。
- 后果：配置非法时的早期反馈只剩前端校验（`isRemoteConfigured`、端口域校验）与启动时的 `sanitize_user_config_for_tng`；`tng-runtime.json` 不再产生，旧版本遗留的文件不再被读取或更新。

### D3：dirty 覆盖 `ConfigModel` 与 RVS API Key，不覆盖 apiKey 与缓存盐

`needsRestart = serialize(model) !== lastCommittedSerialized || rvsApiKey !== lastCommittedRvsApiKey`。推理 apiKey 每请求生效、缓存盐即时下发反代，都不需要重启，但它们的改动仍随同一次 commit 写入设置缓存（因此 flush 不设 dirty 门槛）。

### D4：三个触发点共用同一个 commit，失焦在原生对话框期间挂起

触发点：离开设置视图、主窗口失焦、应用关闭。关闭窗口时若已有 in-flight commit，先等待它完成再 destroy（沿用现有 `flushSettingsAndClose` 的等待语义）。commit 内部用单一 in-flight promise 串行化，避免失焦与关闭并发写盘。

原生文件对话框（导入 JSON、导出 JSON、选择入口 CA）在 macOS 上必然触发失焦，此时不存在待提交的用户改动，因此用挂起标志跳过这次 commit。

- 备选：改用「编辑停顿 debounce 自动落盘」—— 备选可行但改变了用户指定的触发语义，未采用。

### D5：活跃推理不推迟 commit

若失焦或离开设置时存在进行中的推理流，commit 照常执行，流以明确错误结束。推迟会引入「离开设置页但没有持久化」的窗口期，与 commit 语义冲突。

### D6：`env_clear()` + 显式白名单

`build_command` 先 `env_clear()`，再按条件注入：

| 变量 | 注入条件 |
| --- | --- |
| `RUST_LOG` | 总是 |
| `RATS_TEE_VERIFIER_URL` | `ra_required` |
| `RVS_API_KEY` | `ra_required` 且值 trim 后非空 |
| `TEE_USER_SDK_EVIDENCE_CA_FILE` | `ra_required` 且外部 CFCA 存在 |

原有的 `env_remove("TEE_USER_SDK_EVIDENCE_CA_FILE"/"_PEM")` 被 `env_clear()` 覆盖，可删除。

- 备选：白名单透传代理变量等基础设施变量 —— 否决，那等于保留一条 GUI 不可见的输入通道，与本次目标冲突。

### D7：租户 ID 使用内置常量，不做字段

二进制内嵌 `00000000-0000-0000-0000-000000000002`，与当前部署一致。GUI 不注入 `RATS_TEE_VERIFIER_TENANT_ID`；若未来出现多租户部署，再单独提出增加字段的变更。

### D8：commit 失败不回滚

`launch_tng` 的校验发生在 `kill_current` 之前，因此非法配置不会造成停机；反代绑定失败会停掉 tng。两种情况下磁盘上只有设置缓存（用户草稿），没有需要回滚的启动产物。界面按现有方式显示错误，不新增「配置已保存但未生效」的独立状态位。

### D9：用进程日志补偿 `--config-content` 失去的可诊断性

配置不再落盘后，无法再通过查看文件确认「上次启动到底传了什么」。启动前把收口后的配置以单行 `info` 写入 tng 进程日志（由现有 `spawn_managed` 捕获并展示在概览的进程日志区），并随「导出日志」一并保存。配置内容不含凭据，可安全记录。

## Risks / Trade-offs

- [失焦误触发] 原生对话框导致的失焦会触发无意义重启 → 用挂起标志覆盖三个对话框入口；其余失焦只在 dirty 时才会重启。
- [编辑中间态导致启动失败] 清空端口等瞬时非法状态在失焦时触发 commit → 启动校验先于 kill，不会停机，只弹错误；不额外做「配置可启动」预判，避免与后端校验产生两套判定。
- [能力回退] GUI 拉起的 tng 不再有代理、rv-cache、ITA、外部 SDK 库 → 在发布说明与设置页文案之外不做补偿；用户若依赖这些能力，只能回退到旧版本或直接使用 CLI。
- [凭据明文] 两个 Key 都存于 0600 明文的 `settings-cache.json` → 与现状一致，属已知限制；不因本次改动扩大暴露面（RVS API Key 不进 JSON 导出）。
- [环境面不可穷举] `RVS_API_KEY` 的名字不在主二进制里，说明可能存在未被发现的依赖变量 → `env_clear` 会让这类隐性问题在首次实测时立即暴露（启动失败或证明失败），比继续隐式继承更容易定位；本次已用真实链路（测试环境 + RVS 直连）作为验收手段。
- [argv 可见性] `--config-content` 让配置出现在进程命令行，同机其他用户可通过 `ps` 读到 ingress 域名/IP/端口与 CA 路径 → 内容不含凭据（RVS API Key 走环境变量），单用户桌面场景可接受；若未来要求进程参数不可见，可改回 `NamedTempFile` + 随 supervisor 生命周期删除，spec 行为不变。

## Migration Plan

- `settings-cache.json` 兼容：旧缓存缺 `tng.rvsApiKey` 时回落空串，`schemaVersion` 保持 1，无需迁移脚本。
- 删除 `save_config` 并改用 `--config-content` 后，`tng-runtime.json` 不再产生；旧版本遗留的文件留在数据目录里不会再被读取，可选择在启动时清理一次（非必需，不影响行为）。
- 回滚：改动集中在设置页、设置缓存与启动参数，回退版本后旧缓存仍可读（多出的 `rvsApiKey` 字段被忽略）。

## Open Questions

（无。`tng-runtime.json` 的去留已由 D2 决定为「不再产生」，原先的 `run/` 与临时目录方案均被否决。）
