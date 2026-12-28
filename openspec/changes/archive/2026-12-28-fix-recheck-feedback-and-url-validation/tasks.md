# Tasks

## 1. URL 格式校验与拆分逻辑

- [x] 1.1 在 `frontend/src/rvsAddress.ts` 新增 `validateServiceUrl`（绝对 URL、合法主机名、端口 1–65535、拒绝 userinfo、拒绝空白/控制字符；空值合法；不校验 scheme 与回环语义）并补充 `rvsAddress.test.ts` 覆盖合法与非法样例
- [x] 1.2 修复 `joinRvsUrl` 对带端口输入的处理：域名输入含端口时正确拆出端口并拼装，不静默吞端口；补充 `rvsAddress.test.ts` 用例
- [x] 1.3 修改 `frontend/src/components/RemoteAttestationServiceConfig.vue`：域名输入使用本地草稿、非法输入不 emit 并显示格式错误提示、端口正确回填；更新 `RemoteAttestationServiceConfig.component.test.ts` 覆盖非法拒绝保存、userinfo 拒绝、带端口拆分与不校验语义

## 2. 报告页证明服务地址拆分与校验

- [x] 2.1 修改 `frontend/src/views/RemoteAttestationReportView.vue` 证明服务配置区：证明服务地址改为域名 + 端口两个控件，复用 URL 拆分与校验逻辑，非法输入不更新 `traceRecheck.infravsUrl` 并显示格式错误
- [x] 2.2 更新 `RemoteAttestationReportView.component.test.ts` 与 `traceRecheckConfig.test.ts`，覆盖拆分显示、端口保存、非法地址拒绝与对比按钮阻止

## 3. 缓存恢复校验

- [x] 3.1 在 `frontend/src/settingsCache.ts` 的 RVS 地址恢复中增加格式校验，格式非法回落默认值，并更新 `settingsCache.test.ts`
- [x] 3.2 在 `frontend/src/traceRecheckConfig.ts` 的 `infravsUrl` 恢复中增加格式校验，格式非法回落空串，并更新 `traceRecheckConfig.test.ts`

## 4. 重放/复核操作反馈

- [x] 4.1 修改 `frontend/src/views/RemoteAttestationReportView.vue`：拆分重放/复核 loading 状态，操作期间同时禁用两个按钮；在详情弹窗内显示成功/失败结果提示，失败不清空详情；更新 `RemoteAttestationReportView.component.test.ts` 覆盖成功提示、失败保留详情与防重复提交

## 5. 整体校验

- [x] 5.1 运行前端测试套件（`npm test` 或项目现有测试命令）确认新增与既有用例全部通过
- [x] 5.2 运行 `openspec validate fix-recheck-feedback-and-url-validation --strict` 确认变更合法

## 6. 落盘时机统一与不符合项修复

- [x] 6.1 在报告页 `RemoteAttestationReportView.vue` 为证明服务地址绑定失焦落盘（`@change="persistReportSettings"`），并将证明服务凭据由逐键 `@change` 改为失焦 `@blur` 落盘；更新组件测试断言失焦前不写缓存、失焦后写一次缓存
- [x] 6.2 新增或抽出仅写设置缓存的落盘入口（构造快照调用 `flushSettingsCache`，不调用 `committer.commit()`、不改变 dirty 基线、不重启 TNG），供设置页纯缓存控件使用
- [x] 6.3 修改设置页 `SettingsView.vue`：推理 API Key 失焦时调用仅写缓存入口，不触发 TNG 重启；更新 `SettingsView.component.test.ts` 覆盖失焦落盘且不重启
- [x] 6.4 修改设置页缓存盐策略控件（模式、定时开关/分钟、定量开关/阈值）：变更或失焦时调用仅写缓存入口，不触发 TNG 重启；更新相关测试

## 7. 配置锁定禁用导入 JSON

- [x] 7.1 修改 `SettingsView.vue`：“导入 JSON”按钮绑定 `:disabled="configLocked"`，`onImport()` 开头增加锁定守卫；导出 JSON 保持可用
- [x] 7.2 更新 `SettingsView.component.test.ts`：锁定开启时导入按钮禁用且调用 `onImport` 不改变配置；解锁后导入可用；导出不受锁定影响

## 8. 整体校验

- [x] 8.1 运行前端测试套件（`npm test`）与类型检查（`npm run typecheck`），确认新增与既有用例全部通过
- [x] 8.2 运行 `openspec validate fix-recheck-feedback-and-url-validation --strict` 确认变更合法

## Workflow follow-up

- 代码审查通过后按项目流程归档本变更。
