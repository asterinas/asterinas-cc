# Design

## Context

见 `proposal.md` 的 Why。当前实现与约束：

- `GET /v1/models` 的 `capabilities.reasoning` 结构由 capi 提供：`status`（`known` / `unknown`）、`mode`（`discrete` / `continuous` / `toggle` / `none`）、`protocols.openai_chat.{values,default,aliases,toggle,float}`、`disable.{supported,via}`、`token_budget` 与 `probe`。1061 的 `glm-5-3-flash` 实测返回 `mode:"discrete"`、`values:["low","high","none"]`、`default:"none"`、`disable.supported:false`。
- vLLM 源码语义（已核对）：请求不传 `reasoning_effort` 与显式传 `"none"` 是两回事，缺省值由模型自己的 chat template/编码器决定（`vllm/entrypoints/openai/chat_completion/protocol.py` 不传时保持 `None`；`vllm/tokenizers/deepseek_v4.py` 等默认思考开启并给出默认档位）。capi probe 的 baseline 是“不传 `reasoning_effort`”，`default` 表示与 baseline 渲染等价的候选档；`none` 表示显式 `reasoning_effort:"none"`，`disable.supported` 才表达显式 `none` 是否真正关闭思考。因此 GUI 不得把 `default` 与 `none` 混同，也不得把 `none` 改称“默认”。
- `confidential-inference-core/src/models.rs` 的 `parse_model_list` 只返回 `Vec<String>`；`src/commands/inference.rs` 的 `discover_models` 返回 `Option<Vec<String>>`；前端 `useInferenceConfig` 只保存 `modelIds: string[]`，`InferenceView.vue` 与 `RemoteAttestationReportView.vue` 共用该清单。
- `InferenceView.vue` 固定渲染四档 `a-slider`（关/低/中/高，默认中）；对话模式与 Agent 模式都向 Tauri 命令传 `InferenceEffort`，请求恒带顶层 `reasoning_effort`。`confidential-inference-chat` 的 `send_inference_stream` 直接组装 `{model, messages, stream: true, stream_options: {include_usage: true}, reasoning_effort}`；`confidential-inference-agent` 用 rpi 的 `ThinkingLevelMap` 映射 `AgentEffort`，provider 只会写顶层 `reasoning_effort`，不能写 `chat_template_kwargs`。
- 本地 pre-TNG 反代按 `body.model` 注入模型 path，并对推理 body 注入 `cache_salt`；不解析或改写思考字段。
- GUI 的模型清单、选中模型、会话与思考强度只保存在进程内存，不写入设置缓存或 tng 配置。

## Goals / Non-Goals

**Goals:**

- 模型发现解析并缓存每个模型的 `capabilities.reasoning`，缺失/非法/`unknown` 归一为 `unknown` 且不影响模型发现。
- 思考强度区域按当前选中模型的能力与当前运行模式渲染对应控件，未知/不支持模型显示“思考强度不可调”且不发送思考字段。
- 对话模式支持离散、布尔开关、浮点样本三种参数形态的请求编码；Agent 模式只在 `mode:discrete` 时允许调整。
- 能力静默刷新、按模型记忆选择、切换/刷新后的回退规则与在途请求隔离均在 GUI 进程内存内完成。

**Non-Goals:**

- 不修改 capi / caretaker / probe 的能力探测逻辑或 `/v1/models` 契约。
- 不引入思考强度选择的持久化，不提供 `thinking_token_budget` 或任意 token 数值输入。
- 不改变模型发现直连 capi origin 的信任/认证规则，不改变 pre-TNG 反代的模型 path 注入与路由集合。
- 不按模型名硬编码支持集合或默认档。

## Decisions

### D1：模型发现返回结构化模型目录，能力解析容错归一为 unknown

- `confidential-inference-core` 新增 `ModelDescriptor { id, reasoning }` 与 `parse_model_catalog`，`discover_models` 改为返回 `Option<Vec<ModelDescriptor>>`；保留 `parse_model_list` 作为 ID 投影（现有契约测试与调用方继续可用），模型 ID 的去重、空白过滤与可见性规则不变。
- `reasoning` 解析只消费契约字段；`capabilities.reasoning` 缺失、不是对象、`status` 非 `known`、或 `known` 但关键结构非法时统一归一为 `unknown`，不使整个 `/v1/models` 解析失败。未知字段忽略，便于服务端向前扩展。
- Tauri `discover_models` 返回 `Option<Vec<ModelDescriptor>>`；`frontend/src/tauri.ts` 的 `discoverModels` 与 `useInferenceConfig` 的模型状态同步升级，`modelIds` 由目录派生，`RemoteAttestationReportView` 的模型下拉继续使用同一份清单与选中模型。
- 替代方案是新增第二个 Tauri 命令单独取能力；这会重复请求 `/v1/models` 并引入清单与能力不一致窗口，不采用。

### D2：能力归一为前端控件模型，按能力与运行模式选择形态

前端将 `ReasoningCapability` 归一为控件描述，避免视图层直接解释原始 JSON：

| 条件 | 对话模式 | Agent 模式 | 初始选择 |
|---|---|---|---|
| 能力缺失 / `status:"unknown"` | 文本“思考强度不可调” | 同左 | 无 |
| `mode:"none"` | 文本“思考强度不可调” | 同左 | 无 |
| `mode:"discrete"` | `values` 英文原值标签 | 同左 | 未选中 |
| `mode:"toggle"` 且 `toggle.supported` | `on` / `off` 标签 | 文本“思考强度不可调” | 未选中 |
| `mode:"continuous"` 且 `float.supported` | `probed_values` 数值标签 | 文本“思考强度不可调” | 未选中 |

- `mode` 与 `toggle` / `float` 的优先级：`mode` 决定主控件；`discrete` 消费 `values`/`default`/`aliases`/`disable`，`toggle` 与 `continuous` 只消费各自 `supported`/`via`/`probed_values`。`toggle.supported=false` 或 `float.supported=false` 时不降级到其他形态，按不可调处理。
- 控件不提供单独的“默认（不传）”选项；所有标签初始均未选中，未选中即不发送思考字段。点击标签选中，再次点击已选中标签取消选中并回到不传状态。
- 离散标签直接使用 `values` 原始英文值（`low`、`high`、`none` 等），不做中文翻译；`none` 始终保留原值；与 `default` 相等的档位整个不显示（与未选中/不传等价），因此 `glm-5-3-flash`（`values:["low","high","none"]`、`default:"none"`）只显示 `low` 与 `high`；若 `disable.supported=true` 且 `values` 缺少 `none`，规范化时补上 `none` 标签（仍受 `default` 过滤）。`aliases` 只用于折叠重复行为，UI 不展示别名项，发送使用 `values` 中的代表值。
- 离散控件使用分段标签而非滑块，因为 `values` 可能是非单调子集（例如 `["low","high","none"]`），滑块会暗示不存在的连续顺序。浮点控件只提供 `probed_values` 数值标签，不提供任意数值输入。
- 控件容器沿用现有思考强度区域位置（模型选择与身份控件之间），保留 `.thinking-control` 类名；宽度与换行样式按分段控件调整并同步更新相关样式测试。

### D3：统一思考选择类型，按执行路径编码请求

- 定义跨 Tauri 边界的 `ReasoningSelection`（序列化带 `kind` 标签）：

```text
ReasoningSelection =
  | { kind: "discrete", value: string }
  | { kind: "toggle", key: string, enabled: boolean }
  | { kind: "float", key: string, value: number }
```

  命令参数改为 `reasoning: Option<ReasoningSelection>`：`None` 表示不发送任何思考字段（不可调、`unknown`、`mode:none`、各控件未选中/取消选中）；显式 `none` 档位通过 `Discrete { value: "none" }` 发送，与 `None` 区分。`key` 由能力 `via` 去掉 `chat_template_kwargs.` 前缀得到；若 `via` 不是该前缀或缺失，该能力视为不可编码并按不可调处理。
- 对话模式（`confidential-inference-chat`）：
  - `Discrete { value }` → body 顶层 `reasoning_effort: value`（含显式 `"none"`）
  - `Toggle { key, enabled }` → body 顶层 `chat_template_kwargs: { <key>: enabled }`
  - `Float { key, value }` → body 顶层 `chat_template_kwargs: { <key>: value }`
  - `None` → 不写 `reasoning_effort` 或 `chat_template_kwargs`
  - `stream: true`、`stream_options.include_usage`、`messages`、system prompt 与 Authorization 规则保持不变。
- Agent 模式（`confidential-inference-agent`）：
  - 仅接受 `Discrete { value }`；`AgentEffort` 扩展为 rpi 支持的 7 档（`none/minimal/low/medium/high/xhigh/max`），`thinking_level_map` 将各 `ThinkingLevel` 映射到对应小写字符串，用于显式档位；`None` 参数不设置 `reasoning_effort`（对应未选中/不传），其 `ThinkingLevel` 映射须让 provider 省略 `reasoning_effort`（例如 `Off → None`），不能与显式 `none`（`Off → Some("none")`）共用同一映射。
  - 命令层对非 `Discrete` 的 `Some` 选择返回明确错误（防御性；前端在 Agent 模式下已不会发送）；`None` 时不设置 `reasoning_effort`。
- 替代方案是让本地反代按模型能力把统一字段改写为 `chat_template_kwargs` 以支持 Agent 的 toggle/float；这需要把能力状态同步进反代并扩大其职责，首期不采用，Agent 模式对非离散能力显示不可调。

### D4：选择按模型保存，静默刷新与在途请求隔离

- `useInferenceConfig` 增加按模型 ID 保存的思考选择映射（进程内存），并保存模型目录/能力；切换模型时若保存的选择仍受当前能力（且当前运行模式）支持则恢复，否则回退未选中状态。
- `useModelDiscovery` 在模型清单加载成功后启动低频静默刷新（60s 间隔，复用现有 `inFlight` 锁与直连 capi 发现链路）；静默刷新不切到 loading 态、不显示失败横幅、失败保留旧清单；成功时按最新清单/能力更新并保持选中模型不变量。`RemoteAttestationReportView` 与推理页共用该状态。
- 运行模式切换（`chat` ↔ `agent`）时按当前模型能力重新判断控件可用性：同一 `toggle`/`continuous` 模型在对话模式可调、Agent 模式显示不可调；从 Agent 切回对话模式恢复原选择（若仍受支持）。
- 发送时快照模型 ID、能力与 `ReasoningSelection`，后续调整控件或刷新能力不改变进行中请求 body；页面导航保留进程内存状态，GUI 退出清空。

### D5：按 vLLM 语义区分 default 与 none，不硬编码模型名

- 前端不维护模型名到能力的映射；所有控件形态、可选值、`default` 标识与 `via` 键都来自 `/v1/models` 当前响应。
- vLLM 中不传 `reasoning_effort` 与显式传 `"none"` 语义不同：`default` 字段只表示与 baseline（不传字段）渲染等价的候选档，`none` 是显式参数值，是否真正关闭思考由 `disable.supported` 表达。GUI 通过“未选中任何标签”表达不传，标签直接显示 API 原值（`none` 不翻译），与 `default` 等价的候选档不显示，不把 `default` 与 `none` 混同。
- 对 1061 `glm-5-3-flash` 的 `default:"none"` 且 `disable.supported:false` 组合：控件只显示 `low`、`high` 标签（`none` 因与 `default` 等价而隐藏），初始均未选中；选择 `low`/`high` 显式发送对应 `reasoning_effort`，再次点击取消选中则不发送 `reasoning_effort`。

## Risks / Trade-offs

- **[default 与 none 被前端误合并]** → 严格按 vLLM 语义区分：`default` 只标识 baseline 等价候选，未选中状态省略字段，`none` 是显式档位；不硬编码模型名，所有判断来自能力字段。
- **[旧版 capi 不返回 `capabilities.reasoning`]** → 按需求统一显示“思考强度不可调”且不发送思考字段；这是相对现有固定四档滑块的破坏性行为，已在 proposal 标注。
- **[能力静默刷新与用户操作竞争]** → 刷新只静默更新能力；选择按模型保留并在失效时回退未选中；进行中请求使用发送时快照。
- **[Agent 模式 rpi 只支持 `reasoning_effort`]** → Agent 仅开放 `mode:discrete`；`toggle`/`continuous` 显示不可调；离散值通过扩展后的 `ThinkingLevelMap` 覆盖 7 档，且未选中/不传与显式 `none` 使用不同的映射（省略字段 vs `"none"`）。
- **[能力字段异常导致发现失败]** → 能力解析容错归一为 `unknown`，不影响 `data[].id` 解析与模型可见性。
- **[现有测试与样式依赖固定四档滑块]** → 同步更新 `InferenceView` 组件测试、`tauri.test.ts`、`useInferenceConfig` 测试、Rust 模型发现/请求体测试及 `.thinking-control` 样式断言。

## Migration Plan

1. 本变更只影响 GUI 客户端，无服务端、数据库或配置迁移。
2. 发布后旧版 capi（无能力字段）的模型显示“思考强度不可调”；接入新版 capi 后随 `/v1/models` 能力自动出现对应控件，无需用户操作。
3. 回滚只需回退客户端版本，不涉及持久化数据；进程内存状态随重启清空。
