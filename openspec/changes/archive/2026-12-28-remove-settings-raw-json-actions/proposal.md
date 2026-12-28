# Proposal

## Why

设置页「原始 JSON」选项卡同时承担编辑、导入、导出和回填职责，和「结构化」表单重复；用户容易把未应用的 JSON 草稿误当成已生效配置。用户希望设置页只保留结构化编辑作为唯一配置入口，原始 JSON 仅用于查看和复制当前配置。

## What Changes

- 删除设置页「原始 JSON」选项卡内的「导入 JSON」「导出 JSON」「应用回填表单」三个按钮。
- 删除该选项卡内的说明 label（`raw-json-hint` 文案）。
- 原始 JSON 文本框改为只读：不可编辑，但可以选中并复制文本。
- 移除与上述按钮绑定的前端处理逻辑（导入、导出、回填、草稿态）与对应测试。
- 同步更新 `docs/confidential-inference-ui-guide.md` 中对设置页原始 JSON 与导入导出的描述。
- **BREAKING**（UI）：设置页不再提供 JSON 导入/导出入口和原始 JSON 回填；TNG 配置只能通过结构化表单和设置缓存维护。

## Capabilities

### New Capabilities

（无）

### Modified Capabilities

- `gui-shell`：将「原始 JSON 高级视图」改为只读展示且可选中复制；移除「JSON 配置导入导出」需求；调整「设置页可信服务配置锁定」「设置页跨会话缓存」「单一 ingress 与默认远端配置」中与原始 JSON 编辑、回填、导入导出相关的描述；移除「导入与回填 JSON 保留用户当前 RVS 地址」需求。

## Impact

- 前端：`frontend/src/views/SettingsView.vue`、`frontend/src/views/SettingsView.component.test.ts`。
- 文档：`docs/confidential-inference-ui-guide.md`。
- 后端 Tauri 命令（`import_config` / `export_config`）与 `frontend/src/tauri.ts` 中的封装保留，不在本次变更中删除；本次只移除设置页入口与前端交互。`exportConfig` 仍被远程证明报告导出复用，`pickImportPath` / `pickExportPath` / `importConfig` 在设置页移除后前端暂无调用方。
- 设置缓存格式不变；配置模型与序列化格式不变。
