# Tasks

## 1. 统一域名/端口控件布局与文案

- [x] 1.1 将 `EntryEditor.vue` 的远端类型选择与远端字段拆成上下两行，远端字段占满内容宽度；统一 `FieldRenderer.vue` 与 `RemoteAttestationServiceConfig.vue` 的域名/端口占位文案与宽度结构。验证：`npx vitest run src/components/EntryEditor.component.test.ts src/components/RemoteAttestationServiceConfig.component.test.ts src/components/FieldRenderer.component.test.ts` 通过，并补充断言两者结构/文案一致。
- [x] 1.2 在 `SettingsView.component.test.ts` 中补充「两个子分区域名端口控件左边缘/宽度/占位文案一致」的 DOM 结构断言并验证通过。

## 2. 自定义入口 CA 显示与 origin 规范化

- [x] 2.1 在 `configmodel.ts` 实现规范化 `httpsEntryOrigin`（HTTPS 且主机名合法时端口取显式有效端口或 443）、CA 禁用原因计算，以及解析时把旧的无端口 origin 迁移为 `:443`；更新/新增 `configmodel.test.ts` 覆盖端口留空、显式 443、HTTP、非法域名与旧引用迁移。
- [x] 2.2 更新 `EntryEditor.vue`：域名代理模式下始终渲染 CA 行；满足条件可选，不满足时禁用并显示原因；已绑定 CA 与当前 origin 不匹配时提示重新选择；清除逻辑保持删除受管文件。验证：`npx vitest run src/components/EntryEditor.component.test.ts` 通过，并新增上述场景用例。
- [x] 2.3 更新 `confidential-inference-core/src/config.rs` 的 `apply_entry_cas`，把 `https://host` 与 `https://host:443` 规范化后比较，并补充单元测试。验证：`cargo test -p confidential-inference-core apply_entry_cas` 通过。

## 3. 端口控件与输入反馈

- [x] 3.1 为 `PortInput.vue` 增加文字错误提示（必填为空、非法输入），调整根节点与样式以保持 compact 布局对齐；在 `PortInput.component.test.ts` 增加错误文案断言并验证通过。
- [x] 3.2 在 `RemoteAttestationServiceConfig.vue` 中对 `parts.hasPath` 禁用端口控件，并更新 `RemoteAttestationServiceConfig.component.test.ts` 验证禁用态。
- [x] 3.3 导出 `formspec.ts` 的 `isValidIpv4`，在 `FieldRenderer.vue` 为端点映射远端 IP 增加即时非法提示；在 `formspec.test.ts` / `FieldRenderer.component.test.ts` 覆盖合法与非法 IPv4。

## 4. 设置页布局、说明与交互细节

- [x] 4.1 修改 `theme.css` 中 `.feature-card .ant-form-item` 间距为 12px（末项为 0），在 `SettingsView.component.test.ts` 增加样式/结构断言验证行间距不再为 0。
- [x] 4.2 更新 `SettingsView.vue` 原始 JSON 说明文案，增加未应用草稿保留逻辑（切换选项卡不覆盖脏草稿，应用/导入后清理）；补充组件测试验证草稿保留与说明文案。
- [x] 4.3 更新 `SettingsView.vue`：锁定开启时显示可见提示；清理确认弹窗展示实际保留天数；`enabledFeatureCount` 由功能卡数量推导；盐模式说明与盐值失焦生效提示。补充/调整 `SettingsView.component.test.ts` 对应用例并验证通过。

## 5. 全量校验

- [x] 5.1 运行前端测试、类型检查与格式检查：`npm test`、`npm run typecheck`、`npm run lint`、`npm run format:check`（在 `frontend` 目录）全部通过。
- [x] 5.2 运行后端相关测试：`cargo test -p confidential-inference-core config` 通过。
- [x] 5.4 移除密态推理卡 API Key 下方的分割线；验证：设置页组件测试与格式检查通过。
- [x] 5.5 证书管理导入仅支持 `.pem`：文件选择框增加 `accept=".pem"`，拖入非 `.pem` 文件拒绝并提示；验证：`npx vitest run src/views/CertificateManagementView.component.test.ts` 通过。
- [x] 5.6 统一全站字号：所有页面与组件最小字号提升至 12px，其余小字号按比例上调（原 12/13px 调整为 13/14px），验证：全站 font-size 统计无低于 12px，前端全量测试通过。
- [x] 5.7 密态推理调试页模型加载失败时展示与远程证明报告页一致的横幅（含「重新加载模型」按钮），并取消重复错误 toast；验证：`npx vitest run src/views/InferenceView.component.test.ts` 通过。
- [x] 5.8 将在线 RVS 参考值拉取超时从 20s 提升到 120s，覆盖慢链路下载大 CoRIM 文档；验证：`cargo test -p trace-recheck reference::rvs` 通过。
- [x] 5.9 报告页对比过程展示四阶段进度横幅（发送追踪请求→采集证明记录→加载参考值→度量对比，蓝色进行中、绿色已完成，完成后收起），后端经 Channel 上报采集证明记录/加载参考值/度量对比阶段；验证：`npx vitest run src/views/RemoteAttestationReportView.component.test.ts src/composables/useAttestationSchedule.test.ts` 与 `cargo test -p confidential-inference-client --lib commands::attestation` 通过。
- [x] 5.3 启动前端开发服务手工检查设置页：两个域名/端口控件对齐一致；端口留空时 CA 行可见可选；非 HTTPS 时显示禁用原因；密态推理卡行间距正常；锁定提示、盐模式说明与错误提示可见。

## Workflow follow-up

- Archive the change after review and verification are satisfied.
