# Proposal

## Why

capi 已随 `/v1/models` 返回 `capabilities.reasoning`，但 GUI 仍固定展示四档“关 / 低 / 中 / 高”滑块，既无法表达模型真实支持的思考参数形态（离散档位、布尔开关、浮点强度、不支持），也会把 `unknown` 误当作可调并在不支持思考的模型上发送无效字段。1061 的 `glm-5-3-flash` 已返回 `known` 能力（仅 `low` / `high` 与默认行为不同，且 `none` 不能关闭思考），需要 GUI 按模型能力切换对应的推理调试控件。

## What Changes

- 模型发现从只解析 `data[].id` 扩展为同时解析 `capabilities.reasoning`，并把缺失、非法或 `status:"unknown"` 归一为 `unknown`；保留既有模型 ID 解析与可见性行为。
- 推理调试页的“思考强度”控件按当前模型能力动态切换：
  - `unknown` 或能力缺失：不显示调整控件，显示“思考强度不可调”，请求不携带思考字段（**BREAKING**：不再回退旧四档滑块）。
  - `mode:none`：显示“思考强度不可调”，请求不携带思考字段。
  - `mode:discrete`：显示 `values` 中不与 `default` 相等的英文原值标签（如 `low`、`high`、`none`），初始不选中任何标签；点击标签选中并发送顶层 `reasoning_effort`，再次点击已选中标签取消选中，未选中时不发送 `reasoning_effort`；与 `default` 相等的档位整个不显示（与未选中/不传等价），`none` 保留原值不翻译。
  - `mode:toggle`：对话模式显示 `on` / `off` 标签；选中后通过 `chat_template_kwargs[toggle.via]` 发送布尔值，再次点击取消选中则不发送该字段。
  - `mode:continuous`：对话模式显示 `probed_values` 数值标签；选中后通过 `chat_template_kwargs[float.via]` 发送数值，再次点击取消选中则不发送该字段。
- Agent 模式仅在模型能力为 `mode:discrete` 时允许调整思考强度（支持选中与取消选中）；`toggle`、`continuous`、`none`、`unknown` 一律显示“思考强度不可调”，不发送思考字段。
- 模型发现成功后支持低频静默刷新，能力从 `unknown` 变为 `known` 或支持集合变化时更新控件，不重置选中模型、会话或草稿；思考强度选择按模型保存在 GUI 进程内存中，不落盘。
- 同步更新 `docs/confidential-inference-ui-guide.md` 与相关规格、单测。

## Capabilities

### New Capabilities

无。

### Modified Capabilities

- `gui-shell`: 密态推理模型发现需解析并暴露 `capabilities.reasoning`；思考强度控件由固定四档改为按模型能力驱动，并区分对话模式与 Agent 模式的可调范围与请求编码。

## Impact

- Rust：`confidential-inference-core` 的模型发现响应解析；`src/commands/inference.rs` 的 Tauri 命令返回结构；`confidential-inference-chat` 的请求体构造；`confidential-inference-agent` 的思考强度映射与 Agent 模式可调判定。
- 前端：`frontend/src/tauri.ts` 类型与封装；`frontend/src/composables/useInferenceConfig.ts` 的模型能力与按模型选择状态；`frontend/src/composables/useModelDiscovery.ts` 的静默刷新；`frontend/src/views/InferenceView.vue` 的思考强度控件与发送参数；`frontend/src/views/RemoteAttestationReportView.vue` 共用模型清单的适配。
- 文档与测试：`docs/confidential-inference-ui-guide.md`、`openspec/specs/gui-shell/spec.md`、前端/Rust 单测。
