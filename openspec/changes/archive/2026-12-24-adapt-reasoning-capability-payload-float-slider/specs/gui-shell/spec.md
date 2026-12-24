# Spec Delta

## MODIFIED Requirements

### Requirement: 模型发现解析模型思考能力

`GET /v1/models` 响应解析须（SHALL）保留既有 `data[].id` 模型 ID 规则，同时读取每个模型可选的 `capabilities.reasoning`。该字段缺失或结构非法时，须（SHALL）归一为 `unknown`；字段存在且 `protocols.openai_chat` 合法时，须（SHALL）按其中 `values`、`toggle.supported`、`float.supported` 与顶层 `disable.supported` 得出能力结论，不依赖 `status`、`mode` 或 `probe`。`unknown` 与“已知但不支持思考”不得混淆。解析失败不得（MUST NOT）使模型发现失败或改变模型清单可见性。静默刷新须（SHALL）按最新响应更新能力并保留当前模型、会话与草稿。

#### Scenario: 解析已知能力

- **WHEN** `/v1/models` 返回的模型条目带有 `capabilities.reasoning` 与合法的 `protocols.openai_chat`（`values` 为非空字符串数组，或 `toggle.supported` / `float.supported` 为 `true`）
- **THEN** GUI 为该模型保存对应的离散、开关与浮点能力，并据其渲染思考强度控件与请求字段

#### Scenario: 已知但不支持思考

- **WHEN** 模型条目带有合法的 `capabilities.reasoning`，但 `values` 为空且 `toggle.supported`、`float.supported` 均为 `false`
- **THEN** GUI 将该模型归一为“不支持思考强度”，显示“思考强度不可调”且不发送思考字段；模型仍正常出现在清单中

#### Scenario: 能力缺失或非法归一为 unknown

- **WHEN** 模型条目缺少 `capabilities.reasoning`，或其结构非法（如 `protocols.openai_chat` 缺失、`values` 非数组、`default` 不在 `values` 中、`disable.supported` 非布尔）
- **THEN** 该模型仍出现在模型清单中且思考能力归一为 `unknown`，模型发现不失败

#### Scenario: toggle 或 float 的 via 非法时仅该形态不可用

- **WHEN** 模型 `toggle.supported=true` 或 `float.supported=true`，但对应 `via` 缺失或不是合法的 `chat_template_kwargs.<key>`，且 `values` 非空
- **THEN** 该形态视为不可用，能力仍按其余合法协议判定，不整份归一为 `unknown`

#### Scenario: unknown 不产生已知能力结论

- **WHEN** 模型思考能力为 `unknown`
- **THEN** GUI 不展示任何具体档位、开关或浮点滑块，不把模型当作已知支持或不支持思考强度

#### Scenario: 静默刷新更新能力

- **WHEN** 模型发现成功后静默刷新返回新的能力描述
- **THEN** 当前模型的思考能力按最新响应更新，选中模型、会话与草稿不被重置

#### Scenario: 静默刷新失败保留旧清单

- **WHEN** 已加载模型清单后的静默刷新请求失败
- **THEN** 保留当前模型清单与能力，不显示发现失败横幅，不中断进行中请求或会话

### Requirement: 思考强度不可调状态

当当前选中模型的思考能力缺失、`unknown`，或已知但不支持任何思考参数（`values` 为空且 `toggle`、`float` 均不支持）时，系统须（SHALL）在思考强度区域显示文本“思考强度不可调”，不渲染任何思考强度调整控件，且请求不携带思考相关字段（包括 `reasoning_effort` 与 `chat_template_kwargs`）。能力刷新后若变为可调，须（SHALL）恢复对应控件。

#### Scenario: unknown 显示不可调且不发送思考字段

- **WHEN** 当前选中模型的能力缺失或为 `unknown`
- **THEN** 思考强度区域显示“思考强度不可调”，不出现滑块、开关或档位选项；下一次请求 body 不含 `reasoning_effort` 或 `chat_template_kwargs`

#### Scenario: mode none 显示不可调

- **WHEN** 当前选中模型能力合法但 `values` 为空且 `toggle`、`float` 均不支持（已知但不支持思考）
- **THEN** 思考强度区域显示“思考强度不可调”，不出现调整控件；下一次请求 body 不含思考相关字段

#### Scenario: 能力变为可调后恢复控件

- **WHEN** 静默刷新使当前模型能力从 `unknown` 或“不支持思考”变为支持浮点、离散或开关
- **THEN** 思考强度区域切换为对应控件，不重置选中模型、会话或草稿

### Requirement: 离散思考强度控件与请求编码

当模型能力支持离散思考且未被更高优先级控件接管时，思考强度控件须（SHALL）只显示 `protocols.openai_chat.values` 中不与 `default` 相等的英文原值标签（如 `low`、`high`、`none`），初始不选中任何标签；点击标签选中后请求 body 顶层须（SHALL）携带 `reasoning_effort` 为该值；再次点击已选中标签须（SHALL）取消选中，未选中时不发送 `reasoning_effort`。与 `default` 相等的档位须（SHALL）整个不显示；`none` 保留原值不翻译；`aliases` 不在界面展示，发送时使用 `values` 中的代表值。

#### Scenario: 展示非默认原值标签且初始未选中

- **WHEN** 模型 `values` 为 `["low","high","none"]`，`default` 为 `"none"`，`disable.supported` 为 `false`，且不满足浮点优先条件
- **THEN** 控件只显示 `low`、`high` 两个英文原值标签，`none` 因与 `default` 等价而不显示，初始无任何选中项

#### Scenario: 未选中不发送 reasoning_effort

- **WHEN** 用户在离散模型上未选中任何标签或取消选中后发送请求
- **THEN** 对话模式与 Agent 模式请求 body 均不包含 `reasoning_effort` 或 `chat_template_kwargs`

#### Scenario: 点击选中发送 reasoning_effort

- **WHEN** 用户在离散模型上点击 `low`、`high` 或 `none` 标签并发送请求
- **THEN** 对话模式与 Agent 模式请求 body 顶层均携带 `reasoning_effort` 为该值；选择 `none` 时显式发送 `reasoning_effort: "none"`

#### Scenario: 再次点击已选中标签取消选中

- **WHEN** 用户点击一个已选中的标签
- **THEN** 该标签取消选中，控件回到无选中项状态；下一次请求不携带 `reasoning_effort`

#### Scenario: disable 支持时补充 none 原值标签

- **WHEN** 模型 `disable.supported` 为 `true` 且 `values` 缺少 `none`
- **THEN** 控件补充 `none` 英文原值标签；选择该档位时请求显式发送 `reasoning_effort: "none"`

#### Scenario: aliases 折叠不展示

- **WHEN** 模型能力 `aliases` 将某个候选值映射到 `values` 中的代表值
- **THEN** 控件不展示别名重复项，发送请求时使用代表值

### Requirement: 布尔开关与浮点强度控件（对话模式）

当模型能力支持布尔开关且未被更高优先级控件接管时，对话模式的思考强度区域须（SHALL）提供 `on` / `off` 标签，初始均未选中；选中后请求须（SHALL）通过 `chat_template_kwargs[toggle.via]` 发送对应布尔值，再次点击已选中标签须（SHALL）取消选中且不发送该字段。当模型能力支持浮点强度时，须（SHALL）提供 0%～100%、每 5% 一档共 21 档的滑块；滑块始终有选中档位（初始 50%），不提供未调整态或清除按钮；浮点控件生效时每次请求须（SHALL）通过 `chat_template_kwargs[float.via]` 发送当前档位对应的小数（0% 为 `0.0`，100% 为 `1.0`，步长 `0.05`）。

#### Scenario: toggle 标签与请求编码

- **WHEN** 对话模式选中仅支持开关（或浮点与离散均不支持）且 `toggle.supported=true` 的模型
- **THEN** 控件只显示 `on` 与 `off` 标签且初始均未选中；点击 `on` 或 `off` 后请求 body 携带 `chat_template_kwargs` 中对应键为 `true` 或 `false`；再次点击已选中标签取消选中后 body 不包含该键

#### Scenario: continuous 数值标签与请求编码

- **WHEN** 对话模式选中 `float.supported=true` 且 `float.via` 为 `chat_template_kwargs.reasoning_effort` 的模型
- **THEN** 控件显示 0%～100% 的滑块，可停靠档位恰为 0%、5%、10%……100% 共 21 档，初始停靠 50% 且请求 body 的 `chat_template_kwargs.reasoning_effort` 为数值 `0.5`；调整为 0% 时发送 `0.0`，100% 时发送 `1.0`，相邻档位差为 `0.05`；界面不提供未调整态或清除按钮

#### Scenario: 浮点滑块始终发送当前档位

- **WHEN** 对话模式选中浮点模型且用户未调整滑块直接发送请求
- **THEN** 请求 body 仍携带 `chat_template_kwargs[float.via]` 为 `0.5`（50% 默认档），不省略该字段

### Requirement: Agent 模式思考强度可调范围

Agent 模式仅在当前选中模型支持离散思考时允许调整思考强度，并沿用该能力的原值标签选中/取消选中语义：未选中时不发送 `reasoning_effort`，选中显式档位时发送 `reasoning_effort` 为该值。能力缺失、`unknown`、不支持思考、仅支持 `toggle` 或仅支持 `float` 时，系统须（SHALL）显示“思考强度不可调”，不渲染调整控件，且 Agent 模式请求不携带思考字段。Agent 模式与对话模式共享同一选中模型与能力判断。

#### Scenario: Agent 模式 discrete 允许调整

- **WHEN** Agent 模式选中的模型 `values` 非空
- **THEN** 思考强度区域显示英文原值标签控件；点击标签时 Agent 请求顶层携带 `reasoning_effort` 为该值，取消选中或未选中时请求不携带 `reasoning_effort`

#### Scenario: Agent 模式 toggle 或 continuous 不可调

- **WHEN** Agent 模式选中的模型不支持离散值，仅支持 `toggle` 或 `float`
- **THEN** 思考强度区域显示“思考强度不可调”且无调整控件；Agent 请求不携带 `reasoning_effort` 或 `chat_template_kwargs`

#### Scenario: Agent 模式 unknown 或 none 不可调

- **WHEN** Agent 模式选中的模型能力缺失、`unknown` 或已知但不支持思考
- **THEN** 思考强度区域显示“思考强度不可调”且无调整控件；Agent 请求不携带思考字段

#### Scenario: 切回对话模式恢复对应控件

- **WHEN** 同一浮点或开关模型从 Agent 模式切回对话模式
- **THEN** 思考强度区域显示该能力对应的浮点滑块或开关控件

### Requirement: 思考强度选择作用域与刷新语义

思考强度选择须（SHALL）按模型 ID 保存在 GUI 进程内存中；切换模型时，若该模型已有仍受当前能力支持的保存值则恢复，否则回退到默认状态：浮点滑块回退到 50% 档并始终发送，离散与开关回退未选中状态（不发送思考字段）。能力刷新后，仍受支持的选择须（SHALL）保留，不再受支持的选择须（SHALL）回退到对应默认状态。调整控件不得（MUST NOT）修改已发出的进行中请求，只影响下一次发送；应用内页面导航须（SHALL）保留选择，GUI 进程退出后须（SHALL）重置，且绝不写入设置缓存、tng 配置或任何文件。

#### Scenario: 按模型记忆选择

- **WHEN** 用户在模型 A 选择某档位后切到模型 B 再切回模型 A，且 A 的能力未变化
- **THEN** 模型 A 恢复此前选择的档位

#### Scenario: 切换模型时选择不兼容则回退

- **WHEN** 用户从已选 `high` 的模型 A 切到不支持 `high` 的模型 B
- **THEN** 模型 B 处于未选中状态，不沿用 `high`；若模型 B 使用浮点滑块则停在 50% 并发送 `0.5`

#### Scenario: 能力刷新保留或回退选择

- **WHEN** 静默刷新后当前模型能力集合变化
- **THEN** 原选择仍受支持时保留；不再受支持时回退到未选中状态或浮点滑块 50% 档，且不重置模型、会话或草稿

#### Scenario: 调整不影响进行中请求

- **WHEN** 一轮请求仍在解密中、流式接收或终态完成前调整思考强度控件
- **THEN** 只更新下一次请求使用的选择，不修改进行中请求已发送的 body，也不重启 TNG

#### Scenario: 跨页面保留且进程退出重置

- **WHEN** 用户切换页面后返回密态推理页，或关闭并重新启动 GUI 进程
- **THEN** 页面切换期间思考强度选择保持不变且不落盘；进程重启后不恢复前次进程的选择

### Requirement: 不暴露 thinking token budget

系统不得（MUST NOT）向用户提供 `thinking_token_budget`、token 数值输入或任何 token budget 编辑控件；思考强度区域只呈现模型能力声明的离散档位、开关或浮点百分比滑块。

#### Scenario: 不暴露 token budget

- **WHEN** 渲染任意能力形态的思考强度区域
- **THEN** 界面不提供 `thinking_token_budget` 文本框、滑块或数值显示作为用户可编辑配置

## ADDED Requirements

### Requirement: 思考强度控件按能力优先级选择

对话模式的思考强度控件须（SHALL）按以下优先级从模型 `protocols.openai_chat` 能力中选出唯一一种：`float.supported=true` 且 `float.via` 有效 → 浮点滑块；否则 `values` 非空 → 离散按钮；否则 `toggle.supported=true` 且 `toggle.via` 有效 → 开关；否则显示“思考强度不可调”。同时支持多种能力时只渲染优先级最高的控件，低优先级能力不产生第二套控件。

#### Scenario: 同时支持浮点与离散时优先浮点

- **WHEN** 模型 `float.supported=true`、`toggle.supported=true` 且 `values` 非空
- **THEN** 对话模式只渲染 0%～100% 浮点滑块，不渲染离散按钮或开关

#### Scenario: 无浮点但支持离散时显示离散按钮

- **WHEN** 模型 `float.supported=false`、`values` 非空
- **THEN** 对话模式只渲染离散英文原值标签按钮

#### Scenario: 仅支持开关时显示开关

- **WHEN** 模型 `float.supported=false`、`values` 为空、`toggle.supported=true`
- **THEN** 对话模式只渲染 `on` / `off` 开关

#### Scenario: 浮点 via 非法时降级

- **WHEN** 模型 `float.supported=true` 但 `float.via` 缺失或不是合法的 `chat_template_kwargs.<key>`，且 `values` 非空
- **THEN** 控件降级为离散按钮；若离散也不可用则按后续优先级或显示“思考强度不可调”
