# Proposal

## Why

0.6.7 修复了「报告页在线参考值配置与设置页共享配置不对齐」的问题；随后全仓扫描发现仍有若干同类的配置 UI / 设置缓存 / TNG 配置 JSON / 后端消费点不对齐的情况：用户在设置页导入或回填 JSON 时 RVS 地址被静默重置为默认值并触发 tng 以错误地址重启；`http_proxy` 远端端口留空被 UI 明确允许、却让模型发现派生不出 origin；远程证明报告页仍持久化两个已无 UI 入口的字段；入口 CA 清除引用后受管文件成为孤儿。这些问题都会让「界面显示/允许的状态」与「实际生效/持久化的状态」不一致，需要在同一次变更里收口。

## What Changes

- **设置页导入 / 回填原始 JSON 保留当前 RVS 地址**：解析结果不再覆盖共享模型中的 `rvsUrl`，且不再因该覆盖把 tng 判定为 dirty 并以默认 RVS 地址重启。
- **`http_proxy` 远端端口留空时模型发现正常派生 origin**：`read_models_origin` 在端口缺省时返回 `scheme://domain`（使用 scheme 默认端口），与 UI「端口可留空」、README 的 `domain[:port]` 约定及 `read_remote_host` 口径一致；仅 domain 为空或端口存在但非法时视为无法派生。
- **移除报告页无 UI 入口的持久化字段**：`acceptAnyCert` 与 `tenantId` 不再进入 `TraceRecheckSettings` 与设置缓存；对比请求固定使用「放行任何证书」与默认租户标识，旧缓存中的这两个字段被忽略。
- **报告页导入参考值容器后立即落盘**：导入成功切换 `referenceMode`/`bundlePath` 后立即写入设置缓存；落盘失败时回滚来源切换并提示，保持内存与缓存一致。
- **入口 CA 受管文件随引用清理**：新增按受管 ID 删除入口 CA 的命令；「清除配置」以及导入 / 回填替换配置导致引用不再指向某受管 CA 时，删除对应 `entry-cas/<id>.pem`，不再遗留孤儿文件。
- **配置恢复路径收敛与注释修正**：RVS 地址只经设置缓存恢复到配置模型这一条路径（移除 `initializeRvsUrl` 双写）；修正缓存盐 composable 与设置页中「不写盘 / 不触发保存」的错误注释，使其与实际随统一 commit 落盘一致。
- 补齐上述行为的回归测试（含自定义 RVS 地址的导入 / 回填用例、端口留空的模型发现用例）。
- **清理 UI 调整遗留的冗余代码与死样式**：删除已无引用的旧组件（`StatusCard.vue`）及其样式、已移除 UI 对应的后端命令与前端封装（`get_call_collection_status` / `getCallCollectionStatus` / `CallCollectionStatus`）、无引用的类型导出（`MappingRule` / `ProxyListen` / `DstFilters` / `SettingsCloseSnapshot` / `InferenceDelta`）以及不再被模板或动态类名引用的样式规则。

## Capabilities

### New Capabilities

（无）

### Modified Capabilities

- `gui-shell`: 明确导入 / 回填原始 JSON 与 JSON 导入必须保留用户当前 RVS 地址（含非默认值）且不触发以默认 RVS 地址重启；明确 `http_proxy` 远端端口留空时 capi origin 派生为 `scheme://domain`（不得视为缺失）；明确清除入口 CA 配置或配置替换后不再被引用的受管 CA 文件须被清理；明确设置缓存恢复只经单一初始化入口恢复 RVS 地址。
- `remote-attestation-report`: 明确证明服务配置与参考值配置不再持久化证书校验开关与租户标识（旧缓存字段忽略、运行时固定为放行任何证书与默认租户）；明确导入参考值容器切换来源后须立即落盘并在失败时回滚。

## Impact

- 前端：`frontend/src/configmodel.ts`、`frontend/src/views/SettingsView.vue`、`frontend/src/views/RemoteAttestationReportView.vue`、`frontend/src/traceRecheckConfig.ts`、`frontend/src/composables/useAttestationComparison.ts`、`frontend/src/composables/useTngConfig.ts`、`frontend/src/settingsLifecycle.ts`、`frontend/src/App.vue`、`frontend/src/composables/useCacheSaltConfig.ts`、`frontend/src/components/EntryEditor.vue`、`frontend/src/tauri.ts`。
- 后端：`confidential-inference-core/src/config.rs`（`read_models_origin`）、`confidential-inference-core/src/entry_ca.rs`、`src/commands/certificates.rs`。
- 清理：`frontend/src/components/StatusCard.vue`（删除）、`frontend/src/assets/theme.css`、`frontend/src/views/CallLogView.vue`、`frontend/src/components/CallLogTable.vue`、`frontend/src/tauri.ts`、`frontend/src/formspec.ts`、`frontend/src/settingsLifecycle.ts`、`src/commands/call_log.rs`、`src/lib.rs`。
- 设置缓存：旧缓存中的 `traceRecheck.acceptAnyCert` / `traceRecheck.tenantId` 被忽略并在下次写入时移除；其余字段 schema 不变（`schemaVersion` 仍为 1）。
- 不影响 TNG 配置 JSON 结构、启动参数与远程证明报告 schema。
