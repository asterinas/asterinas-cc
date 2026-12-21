# Tasks

## 1. RVS 地址保留与恢复路径收敛

- [x] 1.1 修改 `frontend/src/configmodel.ts` 的 `parse(json, rvsUrl = DEFAULT_RVS_URL)`，让调用方显式提供回退 RVS 地址；同步调整 `frontend/src/settingsCache.ts` 调用并移除其事后覆盖 `config.rvsUrl` 的重复赋值。验证：`frontend/src/configmodel.test.ts` 与 `frontend/src/settingsCache.test.ts` 全部通过。
- [x] 1.2 修改 `frontend/src/views/SettingsView.vue` 的 `applyRaw` 与 `onImport`，调用 `parse` 时传入 `model.value.rvsUrl`。验证：`cd frontend && npm test -- SettingsView.component.test.ts` 通过。
- [x] 1.3 在 `frontend/src/views/SettingsView.component.test.ts` 补充自定义 RVS 地址（如 `https://private-rvs.example.com:8443`）下的「应用原始 JSON 回填」与「导入 JSON」用例，断言 RVS 地址保持且不因 RVS 变化触发 dirty/重启；修正现有「忽略文件中的 RVS 地址」用例使其在非默认值下有效。验证：上述用例通过且旧断言不再恒真。
- [x] 1.4 删除 `initializeRvsUrl` 双写路径：从 `frontend/src/settingsLifecycle.ts` 的 `SettingsRestoreTarget` 与 `bootstrapSettings`、`frontend/src/App.vue` 的 bootstrap 调用、`frontend/src/composables/useTngConfig.ts` 中移除；更新 `frontend/src/settingsLifecycle.test.ts`、`frontend/src/composables/useTngConfig.test.ts` 以及依赖 `initializeRvsUrl` 的测试夹具（改用 `model.value.rvsUrl = ...` + `markSaved()` 或 `initialize`）。验证：`cd frontend && npm test` 通过，`grep -rn "initializeRvsUrl" frontend/src` 无结果。

## 2. http_proxy 远端端口留空的模型发现 origin

- [x] 2.1 修改 `confidential-inference-core/src/config.rs` 的 `read_models_origin`：`http_proxy` 分支在 `dst_filters[0].port` 缺省或为 `null` 时返回 `scheme://domain`，端口非空非法或 domain 为空时返回 `None`。验证：`cargo test -p confidential-inference-core config::` 通过。
- [x] 2.2 在 `confidential-inference-core/src/config.rs` 测试模块补充用例：无端口 + `ohttp.tls: true` 派生 `https://domain`、无端口 HTTP 派生 `http://domain`、`port: null` 按缺省端口处理、显式端口保持带端口、非法端口与空域名返回 `None`，并保留既有 `prepare_launch_accepts_empty_models_origin`。验证：`cargo test -p confidential-inference-core config::` 通过。

## 3. 移除报告页无入口持久化字段

- [x] 3.1 修改 `frontend/src/traceRecheckConfig.ts`：从 `TraceRecheckSettings`、默认值与 `restoredTraceRecheck` 移除 `acceptAnyCert` 与 `tenantId`，保留 `DEFAULT_TENANT_ID` 常量；更新 `frontend/src/traceRecheckConfig.test.ts`（旧缓存字段忽略、完整缓存恢复不含这两个字段）。验证：`cd frontend && npm test -- traceRecheckConfig.test.ts` 通过。
- [x] 3.2 修改 `frontend/src/composables/useAttestationComparison.ts` 与 `frontend/src/views/RemoteAttestationReportView.vue` 的 `recheckHistory`，固定传 `acceptAnyCert: true` 与 `tenantId: DEFAULT_TENANT_ID`；更新 `useAttestationSchedule.test.ts`、`RemoteAttestationReportView.component.test.ts`、`SettingsView.component.test.ts` 中依赖这两个字段的夹具与断言（含旧缓存字段被忽略的迁移用例）。验证：`cd frontend && npm test` 通过。

## 4. 导入参考值容器后立即落盘

- [x] 4.1 修改 `frontend/src/views/RemoteAttestationReportView.vue` 的 `importBundle`：成功解析后记录原 `referenceMode` / `bundlePath` / `bundleInfo`，应用新来源并 `await persistReportSettings()`；失败时恢复原值并在基线区显示「保存设置失败」原因。验证：`cd frontend && npm test -- RemoteAttestationReportView.component.test.ts` 通过。
- [x] 4.2 在 `frontend/src/views/RemoteAttestationReportView.component.test.ts` 补充用例：导入成功后 `flushSettingsCache` 立即被调用且快照含 `referenceMode: "bundle"` 与容器路径；落盘失败时来源与路径回滚且显示错误。验证：上述用例通过。

## 5. 入口 CA 受管文件随引用清理

- [x] 5.1 在 `confidential-inference-core/src/entry_ca.rs` 新增 `remove_entry_ca(app_data, id)`（64 位小写十六进制 ID 校验、文件不存在视为成功、其它 IO 错误返回可诊断信息）并补单元测试；在 `src/commands/certificates.rs` 新增 `remove_entry_ca` 命令并在 `src/lib.rs` 注册。验证：`cargo test -p confidential-inference-core entry_ca::` 与 `cargo test --lib commands::certificates` 通过。
- [x] 5.2 在 `frontend/src/tauri.ts` 新增 `removeEntryCa(id)` 封装；修改 `frontend/src/components/EntryEditor.vue`：「清除配置」先取 ID 再删引用并 best-effort 调用 `removeEntryCa`；入口 origin 输入中间态不清理，统一 commit 成功落盘后在 `App.vue` 按最终模型清理不再匹配的引用与受管文件。验证：`cd frontend && npm test -- EntryEditor.component.test.ts` 通过。
- [x] 5.3 修改 `frontend/src/views/SettingsView.vue` 的导入与回填流程：替换模型前记录旧 `entryCa.id`，新模型未引用同一 ID 时 best-effort 调用 `removeEntryCa`。验证：`cd frontend && npm test -- SettingsView.component.test.ts` 通过。
- [x] 5.4 补充前端用例：清除配置调用 `removeEntryCa`；入口 origin 中间变化不清理且恢复后仍可用；统一 commit 成功落盘后清理不匹配引用、匹配引用保留；导入/回填丢弃旧引用时清理、保留同一引用时不清理；删除失败不阻塞配置应用。验证：上述用例通过。

## 6. 注释修正与整体验证

- [x] 6.1 修正 `frontend/src/composables/useCacheSaltConfig.ts` 顶部注释与 `frontend/src/views/SettingsView.vue` 盐配置注释，说明改动即时下发反代、不触发 TNG dirty/重启，但随统一 commit 写入设置缓存 `tng.cacheSalt`。验证：注释内容与 `settingsCache.ts` 实际持久化字段一致。
- [x] 6.2 运行完整校验：`cd frontend && npm test && npm run typecheck && npm run lint && npm run format:check`，以及 `cargo test --workspace`（或项目约定的等价命令），确认全部通过。验证：命令退出码均为 0。

## 7. 清理 UI 调整遗留的冗余代码与死样式

- [x] 7.1 删除无引用的 `frontend/src/components/StatusCard.vue`，并移除 `frontend/src/assets/theme.css` 中对应的 `.status-card` / `.status-icon` / `.status-value` 规则。验证：`grep -rn "StatusCard" frontend/src` 无结果，`npm test` 通过。
- [x] 7.2 移除 `frontend/src/assets/theme.css` 中不再被模板或动态类名引用的旧 UI 规则（`.blocking-alert`、`.primary-card*`、`.endpoint-box` / `.endpoint-text`、`.secure-badge*` / `.pulse-ring` / `@keyframes pulse`、`.security-note`、`.connection-form`、`.advanced-config*`、`.feature-danger`、`.gateway-logs`、`.ingress-card-pos`、`.ingress-src-line*`、`.runtime-mini .ant-typography`）；保留 Ant Design Vue 运行时生成的 `ant-*` 规则、模板字符串动态类（`ingress-card-${state}`、`ingress-dot-${state}`、`tool-step-${status}`）以及 `identity-editor` 过渡规则；`.status-*` 随 `StatusCard.vue` 一并删除。验证：`npm run build` / `npm test` 通过。
- [x] 7.3 移除已随调用日志 UI 移除的采集状态链路：后端 `get_call_collection_status` 命令及注册、前端 `getCallCollectionStatus` / `CallCollectionStatus` 封装与测试夹具中的对应 mock；保留 core 侧 `CollectionStatus` 与 `CallLog::status()`。验证：`cargo check --workspace --all-targets` 与前端 `npm test` 通过。
- [x] 7.4 移除未使用的类型导出（`formspec.ts` 的 `MappingRule` / `ProxyListen` / `DstFilters`、`settingsLifecycle.ts` 的 `SettingsCloseSnapshot`、`tauri.ts` 的 `InferenceDeltaKind` / `InferenceDelta`）与 `CallLogTable.vue` / `CallLogView.vue` scoped 样式中未使用的规则（`.notice`、`.mono`、`.pagination`、`.list-tools`、`.metric-reasons`）。验证：`npm run typecheck && npm run lint && npm run format:check && npm test` 通过。
