# Design

## Context

见 `proposal.md`。当前 `frontend/src/views/SettingsView.vue` 在「原始 JSON」选项卡内提供 `导入 JSON`、`导出 JSON`、`应用回填表单` 三个按钮与 `data-test="raw-json-hint"` 说明文案，并通过 `rawDraftDirty` 维护未应用草稿。文本框用 `:disabled="configLocked"` 控制交互，禁用态无法选中复制。

## Goals / Non-Goals

**Goals:**
- 设置页只保留结构化表单作为配置编辑入口。
- 原始 JSON 展示当前序列化结果，只读、可选中复制、随表单同步。
- 现有配置模型、序列化结果与设置缓存格式保持不变。

**Non-Goals:**
- 不删除后端 Tauri 命令（`import_config` / `export_config`）与 `frontend/src/tauri.ts` 导出封装；其中 `exportConfig` 仍供远程证明报告导出使用。
- 不改变 `configmodel.ts` 的解析/序列化规则，不删除相关单元测试。
- 不改动其他页面（如远程证明报告页）的导入导出功能。

## Decisions

- **只读用 `readonly` 而非 `disabled`**：`disabled` 的 textarea 无法聚焦、无法选中复制；`readonly` 保留键盘选择与复制能力，同时阻止输入。原始 JSON 文本框不再绑定 `:disabled="configLocked"`，锁定状态只控制结构化编辑控件。
- **删除草稿态与回填链路**：移除 `rawDraftDirty`、`onRawInput`、`applyRaw`、`onImport`、`onExport`、`removeManagedEntryCa`、`cleanupReplacedEntryCa` 及对应导入（`parse`、`pickImportPath`、`pickExportPath`、`importConfig`、`exportConfig`、`removeEntryCa`、`ImportOutlined`、`ExportOutlined`）。`syncRaw()` 只负责 `rawEditing.value = serializeCurrent()`；切换回「原始 JSON」选项卡以及结构化表单变化时（`watch(model, deep)`）重新序列化。
- **删除按钮与说明 label**：模板中整段移除 `a-space` 按钮组与 `data-test="raw-json-hint"` 的说明 div，`a-textarea` 保留 `:value="rawEditing"` 与 `readonly`。
- **测试改造**：删除依赖导入/导出/回填按钮的用例；保留并改写锁定用例（原始 JSON 始终只读且未禁用）；新增用例断言原始 JSON 选项卡无按钮、无 hint、只读可复制且随表单同步；把“凭据不进入配置导出”用例改为断言凭据不进入原始 JSON 展示。
- **文档同步**：更新 `docs/confidential-inference-ui-guide.md` 5.3 节中关于原始 JSON 双向编辑、回填按钮、导入/导出按钮和锁定时不可交互的描述。

## Risks / Trade-offs

- 用户失去设置页导出 JSON 的入口 → 如需排查配置可复制只读原始 JSON 文本；后端命令保留，后续若恢复入口无需改后端。
- `tauri.ts` 中 `pickImportPath` / `pickExportPath` / `importConfig` 在设置页变为未使用 → 本次不清理，避免扩大变更范围；`exportConfig` 仍被 `exportRemoteAttestationReport` 复用。
- 其他规格条目仍提到“导入/回填”的旧语义（如端口校验、域名规范化、verify 标准化、OHTTP 锁定、入口 CA 清理、自动大写禁用、默认远端端口） → 本次 delta 仅修改与设置页 UI 行为直接冲突的需求，后端校验与缓存恢复语义保持有效；归档时可再同步这些表述。
