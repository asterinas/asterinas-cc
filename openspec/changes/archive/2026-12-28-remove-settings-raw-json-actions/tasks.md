# Tasks

## 1. 设置页原始 JSON 只读化

- [x] 1.1 修改 `frontend/src/views/SettingsView.vue`：删除「原始 JSON」选项卡内的「导入 JSON」「导出 JSON」「应用回填表单」按钮与 `raw-json-hint` 说明 label；删除 `rawDraftDirty`、`onRawInput`、`applyRaw`、`onImport`、`onExport`、`removeManagedEntryCa`、`cleanupReplacedEntryCa` 及相关未使用导入；`a-textarea` 改为 `readonly` 且不再绑定 `:disabled` 或 `@update:value`，保留 `:value="rawEditing"` 与表单/切换选项卡时的 `syncRaw()` 同步。验证：`npm run build` 通过，且模板中不再出现三个按钮与说明 label。
- [x] 1.2 更新 `frontend/src/views/SettingsView.component.test.ts`：删除依赖导入/导出/回填按钮的用例；锁定/解锁用例改为断言原始 JSON 始终只读且未禁用；新增断言原始 JSON 选项卡无按钮与 hint、只读文本可选中复制、随结构化表单同步；把凭据不进入配置导出用例改为断言凭据不进入原始 JSON 展示。验证：`cd frontend && npx vitest run src/views/SettingsView.component.test.ts` 全绿。

## 2. 文档与整体校验

- [x] 2.1 更新 `docs/confidential-inference-ui-guide.md` 5.3 节：删除原始 JSON 编辑/回填/导入导出按钮描述，改为只读、可选中复制、随结构化表单同步，并同步配置锁定范围与单 ingress/默认值相关表述。验证：文档中不再出现设置页“应用回填表单”或“导入 JSON/导出 JSON”按钮的操作说明。
- [x] 2.2 运行 `cd frontend && npx vitest run` 与 `openspec validate remove-settings-raw-json-actions --strict`。验证：全部前端测试通过，变更校验通过。

## Workflow follow-up

- 归档变更并同步 `gui-shell` 规格。
