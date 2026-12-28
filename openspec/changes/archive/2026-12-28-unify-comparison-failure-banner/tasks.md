# Tasks

## 1. 统一对比失败与跳过状态

- [x] 1.1 `useAttestationComparison.ts` 成功产出报告后显式清空 `runError`，保留新对比开始与新失败覆盖旧提示的行为；验证：新增或更新单测覆盖手动/定期成功清除 `runError`。
- [x] 1.2 `useAttestationSchedule.ts` 删除 `lastError` 字段与相关写入/重置逻辑，`fire()` 失败不再单独记录失败原因；新增清除 `lastSkipReason` 的入口供手动成功调用；验证：更新 `useAttestationSchedule.test.ts`，断言失败原因经 `runError` 暴露、跳过原因可被清除。
- [x] 1.3 补充跨触发清除用例：定期失败后手动成功清除、手动失败后定期成功清除、新失败覆盖旧失败；验证：`cd frontend && npx vitest run src/composables/useAttestationSchedule.test.ts` 通过。

## 2. 合并页面横幅并同步文档

- [x] 2.1 `RemoteAttestationReportView.vue` 删除「最新对比」标签页内的 `run-error` 块，把统一横幅放在执行配置行（目标模型框）与报告工作区（最新对比/历史记录框）之间，绑定 `runError ?? (schedule.enabled ? lastSkipReason : undefined)`，保留重试按钮；手动对比成功产出报告时清除跳过原因；验证：更新 `RemoteAttestationReportView.component.test.ts` 覆盖手动/定期失败同一横幅、跳过原因同处展示、任一方成功清除、切换选项卡横幅保持可见。
- [x] 2.2 调整统一横幅外边距，去掉 `.compare-hint` 的负上边距，使横幅与上方执行配置行、下方报告工作区的间距相等（均为 12px）；验证：核对计算样式或页面截图，上下间距一致且不影响其他 `compare-hint` 提示。
- [x] 2.3 确认触发方式文案只保留在报告概览与历史记录触发方式列，其他控件不按触发方式分支；验证：组件测试断言统一横幅与执行设置控件不含触发方式分支，`cd frontend && npx vitest run src/views/RemoteAttestationReportView.component.test.ts` 通过。
- [x] 2.4 更新 `docs/confidential-inference-ui-guide.md` 中失败/跳过提示位置与清除规则描述，与实现一致；验证：对照页面模板与组件测试逐条核对文档描述。

## 3. 修复地址与端口错误提示布局

- [x] 3.1 调整 `PortInput.vue` 与 `ServiceAddressInput.vue` 的错误/路径提示，使其不撑高字段并为提示预留显示空间；验证：组件测试覆盖错误出现与消除时字段高度不变、错误文案可见。
- [x] 3.2 调整报告页 `.config-row` 与 `EntryEditor.vue` 本机端口行对齐方式，并核对 `FieldRenderer.vue`、`RemoteAttestationServiceConfig.vue` 使用点；验证：组件测试或计算样式核对报错时同排标签、开关与输入框位置不变。
- [x] 3.3 更新 `docs/confidential-inference-ui-guide.md` 中地址/端口校验错误展示说明；验证：对照报告页、设置页、入口编辑与远端地址表单逐一核对文档描述。

## 4. 集成验证

- [x] 4.1 运行前端完整测试与类型检查；验证：`cd frontend && npm test && npm run typecheck` 通过。
- [x] 4.2 校验 OpenSpec 变更；验证：`openspec validate unify-comparison-failure-banner --strict` 通过。
