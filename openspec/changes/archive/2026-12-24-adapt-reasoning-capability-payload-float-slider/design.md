# Design

## Context

当前客户端把 `capabilities.reasoning` 归一为带 `mode` 标签的单一枚举（`confidential-inference-core/src/models.rs` 的 `ReasoningCapability`，经 Tauri 序列化后由 `frontend/src/reasoning.ts` 消费），解析时要求 `status:"known"` 与 `mode` 字段，再按 `mode` 选择 `values`、`toggle` 或 `float.probed_values` 之一。capi v0.2.19 的新载荷删除了 `status`、`mode`、`probe`，能力未知时省略整个 `capabilities`，并在 `protocols.openai_chat` 中独立给出 `values`、`toggle`、`float` 与顶层 `disable`，多种参数形态可同时为真。

推理请求仍通过 Tauri 命令提交：对话模式接受离散（顶层 `reasoning_effort`）、开关与浮点（`chat_template_kwargs[key]`）；Agent 模式只接受离散档位并映射为 `reasoning_effort`。

## Goals / Non-Goals

**Goals:**

- 客户端按新 `/v1/models` 载荷解析能力，同时保留多种协议能力，由 UI 按运行模式选择控件。
- 对话模式控件优先级：浮点滑块 > 离散按钮 > 开关 > 不可调；Agent 模式仍只允许离散按钮。
- 浮点滑块 0%～100%、每 5% 一档共 21 档，编码为 `0.0`～`1.0`（步长 `0.05`）。

**Non-Goals:**

- 不修改 TNG、反代或推理请求协议；不新增 `thinking_token_budget` 控件。
- 不支持 Agent 模式使用 `chat_template_kwargs` 形态的浮点或开关参数。
- 不消费 `probe`、`token_budget`、`float.probed_values`。

## Decisions

### D1: 客户端归一能力保留全部协议形态

`ReasoningCapability` 改为三种形态：`unknown`（字段缺失或非法）、`none`（合法但无任何思考能力）、`known`（携带 `values`、`default`、`disable_supported`、`toggle_via?`、`float_via?`）。不再由解析层派生 `mode`。

理由：同一模型可同时支持浮点与离散，而对话模式优先浮点、Agent 模式只能用离散，必须由 `reasoningControlFor(capability, runMode)` 按运行模式选择，不能在解析时丢失低优先级能力。

替代方案：解析时按 `float > discrete > toggle` 折叠成单一 `mode`。会在 Agent 模式丢失同时存在的离散能力，不采用。

### D2: 解析与容错边界

- `capabilities.reasoning` 缺失、非对象、`protocols.openai_chat` 缺失或非对象 → `unknown`。
- `values` 非数组、含空白或重复字符串 → `unknown`；`default` 非空且不在 `values` 中 → `unknown`；`disable.supported` 非布尔 → `unknown`。
- `toggle` / `float` 只消费 `supported` 与 `via`：`supported:true` 且 `via` 为合法 `chat_template_kwargs.<非空 key>` 时记为该形态可用；`via` 缺失或非法只视为该形态不可用，不使整份能力变 `unknown`，以便继续降级到离散。
- `values` 为空且 `toggle_via`、`float_via` 均不存在 → `none`。
- `probed_values`、`token_budget`、未知字段忽略；旧载荷中残留的 `status`/`mode` 也不读取，因此新旧服务端响应都能按同一规则解析。

### D3: 控件选择按运行模式分派

`reasoningControlFor` 返回：

- `runMode === "agent"`：`values` 非空 → `discrete`；否则 `unavailable`。
- `runMode === "chat"`：`float_via` 存在 → `continuous`；否则 `values` 非空 → `discrete`；否则 `toggle_via` 存在 → `toggle`；否则 `unavailable`。

浮点 `via` 非法时已由 D2 置空，自然降级到离散或开关。

### D4: 浮点滑块以整数百分比为选择值

- UI 选择值 `{ kind: "float", percent: 0..100 }`，只允许 5 的倍数；滑块 `<input type="range" min="0" max="100" step="5">`。
- 滑块始终有选中档位，未保存选择时默认 50%；不提供未调整态或“默认”清除按钮，浮点控件生效时每次请求都发送当前档位。
- 编码为 `chat_template_kwargs[float_via] = percent / 100`，用两位小数避免浮点误差（如 `50` → `0.5`，`5` → `0.05`）。
- 能力刷新时，保存的百分比仍为 5 的倍数且模型仍有 `float_via` 则保留，否则回退到 50%。

### D5: 前端组件与测试

- `ReasoningControl.vue` 的 `continuous` 分支从按钮列表改为滑块 + 当前百分比，不提供清除按钮；离散与开关分支不变。
- 更新 `models.rs`、`reasoning.test.ts`、`useInferenceConfig.test.ts`、`useModelDiscovery.test.ts`、`InferenceView.component.test.ts` 的 fixture 与断言；补一条覆盖 21 档、默认 50% 始终发送、0%/50%/100% 编码、优先级降级的测试。
- 同步 `docs/confidential-inference-ui-guide.md` 中 `status`/`mode` 与浮点样本按钮的描述。

## Risks / Trade-offs

- [服务端只承诺浮点参数“接受且改变 token”，不承诺完整 0～1 范围] → 仅在 `float.supported=true` 时展示滑块；超出模型实际接受范围的档位由请求错误正常暴露，不静默改写。
- [旧客户端连接新服务端会把所有模型判为 unknown] → 客户端需先于或同批于 capi v0.2.19 发布；解析器同时兼容新旧载荷，回滚客户端即可恢复旧行为。
- [浮点滑块没有“不发送”状态，首次使用即发送默认 50%] → 由 50% 档位始终发送保证语义简单；用户可在发送前调整到任意 5% 档位，错误仍按正常请求诊断暴露。
- [同时支持浮点与离散时隐藏离散档位] → 按用户确认的优先级只渲染浮点滑块，切换运行模式（Agent）时仍可使用离散按钮。
