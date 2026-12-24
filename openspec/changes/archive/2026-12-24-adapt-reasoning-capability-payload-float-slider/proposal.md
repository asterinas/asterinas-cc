# Proposal

## Why

capi v0.2.19 已精简 `/v1/models` 的思考能力载荷：删除 `status`、`mode` 与 `probe`，能力未知时直接省略整个 `capabilities` 字段，并在 `protocols.openai_chat` 中独立表达离散、开关与浮点三种能力。当前客户端解析强制要求 `status:"known"` 与 `mode`，升级后所有模型都会被归一为 `unknown`，思考强度控件全部不可调。

同时，服务端允许同一模型同时支持离散与浮点参数。客户端目前按 `mode` 二选一，且浮点仅显示探测样本按钮；需要改为按能力优先级选择控件，并把浮点强度做成连续可调的百分比滑块。

## What Changes

- **BREAKING**：模型发现解析不再读取 `capabilities.reasoning.status` 与 `mode`，改为解析 `protocols.openai_chat`（`values`/`default`/`toggle`/`float`）与顶层 `disable`。`capabilities.reasoning` 缺失或结构非法时归一为 `unknown`；合法但 `values` 为空且 `toggle`、`float` 均不支持时归一为 `none`（不支持思考强度）。
- 控件选择改为按协议能力优先级降级：`float.supported=true` → 浮点滑块；否则 `values` 非空 → 离散按钮；否则 `toggle.supported=true` → 开关；否则显示“思考强度不可调”。
- 浮点控件从 `probed_values` 按钮改为 0%～100%、每 5% 一档共 21 档的滑块；滑块始终有选中档位（初始 50%），不提供“未调整/默认”清除态，浮点控件生效时每次请求都通过 `chat_template_kwargs[float.via]` 发送当前档位对应的小数（0% → `0.0`，100% → `1.0`，步长 `0.05`）。
- 离散按钮与开关控件行为不变；Agent 模式仍只支持离散档位，浮点与开关能力在 Agent 模式下显示不可调（若同时存在离散能力则使用离散按钮）。
- 同步更新模型发现解析测试、前端控件测试、UI 文档与 `gui-shell` 规格。

## Capabilities

### New Capabilities

无。

### Modified Capabilities

- `gui-shell`: 更新模型发现能力解析契约（移除 `status`/`mode` 依赖，按 `protocols` 判定）、思考强度控件优先级与浮点百分比滑块行为。

## Impact

- 代码：`confidential-inference-core/src/models.rs`、`frontend/src/reasoning.ts`、`frontend/src/components/ReasoningControl.vue`、相关前端 composable/测试。
- 文档：`docs/confidential-inference-ui-guide.md`。
- 兼容性：仅影响客户端对 `/v1/models` 新载荷的解析；不涉及 TNG、反代或推理请求协议变更。
