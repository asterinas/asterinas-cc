# Design

## Context

当前实现（见 proposal.md - Why）：

- `frontend/src/views/InferenceView.vue` 的 `.chat-toolbar` 放置“新会话”、模型 `a-select`、注入身份开关与编辑区、思考强度控件；`.chat-composer` 中为 `.run-mode-control`（`a-switch`）+ `a-textarea` + 发送按钮。
- `frontend/src/components/ReasoningControl.vue` 按 `control.kind` 直接渲染离散按钮组、`on/off` 按钮组或横向 `input[type=range]`，不可调时显示文本。
- `frontend/src/reasoning.ts` 已集中处理能力判定、选择归一与请求编码：`normalizeReasoningSelection` 对连续形态把 `default` 归一为 `50%`，`toWireReasoning` 据此发送 `0.5`；离散与开关的 `default` 不发送字段。
- `frontend/src/assets/theme.css` 定义浅色 token 与布局/控件样式；现有测试通过 CSS 文本匹配断言布局细节。
- 已有视觉参考：`docs/inference-layout-demo.html`。

## Goals / Non-Goals

**Goals:**

- 将运行模式、注入身份、思考强度、模型选择与发送按钮收进输入框下方操作栏，顺序与抽屉方向符合 `specs/gui-shell/spec.md`。
- 复用现有推理状态、能力判定、请求编码与身份注入逻辑，不改动后端/反代协议。
- 保持无障碍语义（可点击触发控件、菜单/对话框角色、Escape 关闭）与现有测试可维护性。

**Non-Goals:**

- 不改配色、字体与页面其余区域布局。
- 不改动思考强度请求编码、模型发现、身份注入请求语义与进程内状态保留规则。
- 不引入新的前端依赖或通用弹层组件库。

## Decisions

### 1. 在 `InferenceView.vue` 内维护单一 `openDrawer` 状态

用 `ref<"mode" | "identity" | "reasoning" | "model" | null>` 控制四个向上抽屉互斥展开；点击触发控件切换、点击外部或按 Escape 关闭。抽屉使用绝对定位在 `.control-anchor` 内（`bottom: calc(100% + 10px)`），沿用现有 `.identity-editor-overlay` 的弹层视觉与阴影。

- 备选：使用 Ant Design Vue `Dropdown`/`Popover`。放弃原因：默认向下展开，需额外覆盖方向与样式；自定义抽屉与 demo 结构一致，且能精确控制桌面端/窄屏对齐与测试断言。

### 2. 运行模式与模型选择改为自定义触发控件 + 抽屉

- 运行模式：`button` 显示当前模式文字（“对话模式”/“Agent 模式”）+ 上箭头，抽屉内两项带选中标记；选择后更新 `agentModeEnabled` 并关闭抽屉，不触碰共享会话。
- 模型选择：替换 `a-select` 为触发按钮（显示选中模型 ID，截断省略）+ 抽屉；抽屉内保留搜索输入框与 `modelOptions` 过滤，复用 `selectModel` 与 `canSelectModel`、`modelStateMessage` 语义。列表项只渲染模型 ID，不渲染能力类型。
- 备选：继续用 `a-select` 并通过 `:dropdown-match-select-width` 与样式强行向上。放弃原因：仍难以实现“列表项无类型标注 + 与操作栏统一的抽屉视觉”，且测试对 `Select` 组件的依赖需要重写。

### 3. 注入身份抽屉复用现有状态与编辑区

`identityPromptEditorOpen` 继续表示抽屉展开状态，抽屉内保留 `a-switch` 与 `a-textarea`（`autoSize: { minRows: 4, maxRows: 12 }`，宽度 `480px`，窄屏 `max-width: calc(100vw - 48px)`）。触发控件在 `identityPromptEnabled === false` 时用 `v-if` 隐藏图标，仅显示“未注入身份”。

### 4. 思考强度拆分为触发控件 + 向上抽屉，选择语义按形态区分

`ReasoningControl.vue` 改为渲染“触发按钮 + 抽屉内容”：

- 触发按钮：`unavailable` 时禁用并显示“思考强度不可调”；`default` 显示“默认”；离散/开关显示当前值；连续形态在 `default` 时显示“默认”，调整后显示百分比。
- 连续形态：抽屉内为纵向 `input[type=range]`（`writing-mode: vertical-lr; direction: rtl`，0%～100%，步长 5%，初始 50%）与“默认”项。**保留现有请求语义**：`default` 与 `float(50%)` 都发送 `0.5`；点击“默认”把选择重置为 `{ kind: "default" }`，滑块回到 50%，触发控件显示“默认”。
- 离散形态：抽屉内为“默认”项 + 选项列；`visibleDiscreteValues` 继续过滤与 `default` 等价的档位；点击已选中选项不再取消，点击“默认”才回到 `{ kind: "default" }`。
- 开关形态：抽屉内为“默认”项 + `on` / `off` 选项列，保留点击已选项取消选中的既有语义。
- 为区分连续形态的“默认”与显式 50%，`ReasoningControl.vue` 接收原始选择（`reasoningSelectionFor(model)`）而不是已归一的选择；组件内部仍用 `normalizeReasoningSelection` 计算控件值，但触发控件在原始选择为 `{ kind: "default" }` 时显示“默认”。`normalizeReasoningSelection` 与 `toWireReasoning` 保持不变：连续形态的 `default` 仍归一为 50% 并发送 `0.5`，现有 `reasoning.test.ts` 断言无需改写。

### 5. 样式放在 `theme.css`

在现有 `.chat-composer` 上增加边框/圆角/内边距，形成“输入框卡片”；`.prompt-textarea` 在上，`.composer-footer` 在下。新增 `.control-anchor`、`.control-trigger`、`.drawer`、`.reasoning-drawer`、`.model-drawer`、`.identity-drawer` 等类，复用 `--primary`、`--text-secondary`、`--split` 等现有 token；移除或收敛旧 `.chat-toolbar` 中模型/身份/思考强度相关样式。保留 `--composer-control-size: 32px`，发送按钮仍为 32px 圆形并固定在操作栏最右。

### 6. 测试策略

更新 `frontend/src/views/InferenceView.component.test.ts` 中断言旧布局的用例，新增覆盖：

- 输入框下方控件 DOM 顺序与 `.chat-toolbar` 仅含“新会话”；
- 模式菜单展开/选择、模型抽屉搜索与列表项不含能力类型文字；
- 注入身份抽屉开关与关闭后图标不渲染；
- 思考强度抽屉：连续纵向滑块与“默认”、离散选项列与默认项、点击已选项保持选中、等价默认档位隐藏、Agent 模式不可调；
- 请求 body 编码保持不变（离散 `reasoning_effort`、浮点 `0.5`、默认不发送离散字段）。

## Risks / Trade-offs

- [抽屉遮挡输入框或聊天记录] → 抽屉绝对定位在触发控件上方，`z-index` 高于输入区；设置 `max-height` 与内部滚动，点击外部/Escape 可快速收起。
- [窄屏下抽屉超出视口] → 抽屉宽度使用 `min(固定宽度, calc(100vw - 48px))`，右侧抽屉右对齐。
- [连续形态“默认”显示与始终发送 0.5 的语义可能造成误解] → 触发控件仅在未调整时显示“默认”，抽屉内滑块始终显示 50% 档与数值；规格与测试明确默认态仍发送 0.5。
- [现有测试大量依赖 CSS 文本匹配，改动样式易导致断言失效] → 任务中同步更新相关断言，并补充行为级测试，避免只验证类名。
- [无障碍回归] → 触发控件使用 `button` 与 `aria-expanded`/`aria-haspopup`，菜单/对话框使用角色与 `aria-checked`，支持 Escape 关闭。

## Migration Plan

单次前端改动，无数据迁移。实现完成后运行前端类型检查与 Vitest；如出现回归可整体回退 `InferenceView.vue`、`ReasoningControl.vue`、`theme.css` 与测试文件改动。
