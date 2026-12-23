# Spec Delta

## MODIFIED Requirements

### Requirement: 密态推理模型清单驱动测试请求

系统须（SHALL）在密态推理视图提供当前 GUI 会话内的多轮对话请求面板。面板的“可发”门锁须（SHALL）同时满足：概览“运行状态”为“运行”、本机已配置 api-key、模型发现请求成功返回至少一个模型，且当前选中模型属于最新模型清单。

发送时按 OpenAI compatible 格式 POST 到 客户端 反代对外端点，携带 `Authorization: Bearer <apiKey>` 与 `{model, messages, stream: true}` body，并按当前模型能力与思考强度选择携带对应思考字段或省略思考字段。`stream` 恒为 `true`。`messages` 须（SHALL）逐字携带当前共享会话中此前已完整完成的 user 消息、assistant 最终 `content` 与其 `tool_calls`、以及 `role:"tool"` 的工具结果消息，并追加本轮用户输入原文；两种运行模式共用该上下文，不因模式切换清空或裁剪。assistant 的 `reasoning` 绝不（MUST NOT）进入后续请求上下文，失败、中断或用户主动停止的 assistant 消息也不得作为已完成上下文传给模型。系统不得（MUST NOT）对用户输入内容做 trim 或其他本地格式化。系统绝不（MUST NOT）在前端或反代中另发 `x-model` 头；模型身份由反代按 body.model 改写请求 path。

响应须（SHALL）按 OpenAI compatible SSE 数据流逐事件处理，并保留事件到达顺序：每节非空 `choices[0].delta.reasoning` 和每节非空 `choices[0].delta.content` 均须（SHALL）作为带类型的增量交给聊天 UI，`choices[0].delta.tool_calls` 增量须（SHALL）作为工具调用事件按到达顺序交给聊天 UI；不含 reasoning/content/tool_calls、或对应字段为空的事件须（SHALL）跳过。收到 `data: [DONE]` 时标记当次响应完整完成。推理流在 `[DONE]` 前中断（连接断开、提前 EOF 或事件解析失败）时，系统须（SHALL）保留已到达的 reasoning 与 content、标注当次响应不完整并给出失败摘要，绝不（MUST NOT）清空或改写已到达文本。失败诊断中的 Authorization 须（SHALL）脱敏。

密态推理请求面板的模型控件须（SHALL）是基于 `/v1/models` 响应创建的选项下拉菜单。系统须（SHALL）解析 OpenAI compatible 响应中的 `data[].id` 作为模型 ID，只允许用户在下拉选项之间切换，不得提供自由文本输入、创建新值、空选项或清除选择。GUI 进程内存中的模型清单、选中模型、对话消息与思考强度须（SHALL）在应用内页面导航之间保留；GUI 进程退出后不得保留，也绝不（MUST NOT）写入 tng 配置或设置缓存。RA 过程保持占位。

#### Scenario: 可发判定包含运行态、api-key 与清单内选中模型

- **WHEN** 用户处于密态推理请求面板
- **THEN** 面板仅在概览运行态、api-key、模型发现成功、模型清单非空与清单内选中模型同时满足时可发送

#### Scenario: 多轮请求携带完整消息上下文

- **WHEN** 上一轮 user 输入和 assistant 最终回答均已完成，用户发送下一轮输入
- **THEN** 请求 body 的 `messages` 依次包含此前 user 消息、此前 assistant 最终 `content` 与其 `tool_calls`、`role:"tool"` 工具结果消息和本轮 user 输入原文，并携带 `"stream": true`；思考字段按当前模型能力与选择生成

#### Scenario: 内部运行模式复用上下文

- **WHEN** 客户端内部切换运行模式后再次发起请求，且当前会话包含已完成的消息
- **THEN** 新的请求 `messages` 仍逐字包含此前完整会话（含 assistant `tool_calls` 与 `role:"tool"` 结果），不因模式切换被清空、裁剪或拍平

#### Scenario: reasoning 不进入后续上下文

- **WHEN** 上一轮 assistant 响应包含 reasoning 与最终 content，并作为已完成消息保留在聊天 UI 中
- **THEN** 下一轮请求 `messages` 中的 assistant 消息只包含最终 `content`，不包含 reasoning

#### Scenario: 失败响应不进入后续上下文

- **WHEN** 上一轮 assistant 响应失败或在 `[DONE]` 前中断
- **THEN** 该 assistant 消息仍可在聊天 UI 中展示失败或部分内容，但不作为已完成上下文进入下一轮请求 `messages`

#### Scenario: thinking 模型增量按类型分流

- **WHEN** SSE 流依次返回包含 `delta.reasoning`、空 `delta`、包含 `delta.content` 与 `data: [DONE]` 的事件
- **THEN** 系统按到达顺序把非空 reasoning 和 content 区分为两种增量交给聊天 UI，跳过空增量，收到 `[DONE]` 后标记当次响应完整完成

#### Scenario: 工具调用增量按顺序交给 UI

- **WHEN** SSE 流返回包含 `choices[0].delta.tool_calls` 的事件
- **THEN** 系统把工具调用增量按到达顺序作为工具调用事件交给聊天 UI，用于渲染工具调用步骤

#### Scenario: 断流保留部分文本并标注不完整

- **WHEN** SSE 流在 `[DONE]` 前已到达部分 reasoning 与部分 content 后中断
- **THEN** 聊天 UI 保留已到达的 reasoning 与 content，标注响应不完整，并显示含脱敏请求信息的失败摘要；不清空或改写已到达文本

#### Scenario: 模型发现返回空列表

- **WHEN** `/v1/models` 成功返回空模型清单
- **THEN** 模型下拉菜单不可交互并显示文本 `未检测到密态模型`；发送按钮不可交互，系统不以空模型发送请求

#### Scenario: 多模型默认选中且可切换

- **WHEN** `/v1/models` 成功返回多个模型 ID
- **THEN** 模型下拉菜单默认选中返回清单中的第一个 ID，用户可切换为清单内其他 ID；下拉菜单不提供空选项，也不允许清除选择或提交任意输入文本

#### Scenario: 模型清单刷新保留或回落选择

- **WHEN** `/v1/models` 成功返回新模型清单
- **THEN** 若当前选中 ID 仍在新清单中则保持选中；若不在新清单中则选中新清单第一个 ID；若新清单为空则清空选中并按空列表规则禁用

#### Scenario: 进程内状态跨页面保留且不落盘

- **WHEN** 用户进行多轮对话、调整思考强度并保留输入草稿后切换到概览或设置页，再返回密态推理页
- **THEN** 对话消息、模型清单、选中模型、思考强度、输入草稿和页面选项卡保持不变，且不写入 tng 配置或设置缓存

#### Scenario: 进程退出不恢复旧状态

- **WHEN** 用户关闭 GUI 进程后重新启动应用
- **THEN** 密态推理页回到默认状态，不从前次进程恢复模型清单、选中模型、思考强度或对话消息

#### Scenario: prompt 发送后不清空且可重发

- **WHEN** 用户发送推理请求后
- **THEN** 底部聊天输入框清空，输入原文立即保留为右侧用户气泡；上一轮 assistant 进入终态后可发送下一轮多轮请求

#### Scenario: prompt 按内容自动伸缩

- **WHEN** 用户在底部聊天输入框中增删内容
- **THEN** 输入框高度自动增高或收缩，最小 1 行、最大显示 8 行；超过 8 行后内部纵向滚动，且拖拽角不能改变其高度

#### Scenario: 发送按钮图标垂直居中且无遗留提示框

- **WHEN** 渲染可交互的发送按钮
- **THEN** 按钮内图标与文字垂直居中；按钮下方不出现单独的蓝色锁形提示框，且一轮请求未终态前不能再发起并行请求

#### Scenario: 真发送经 tng 透明代理

- **WHEN** 用户点击发送 AND 概览显示“运行” AND api-key 已配置 AND 模型在下拉清单中被选中
- **THEN** 系统向 客户端 反代对外端点发 POST，不直连 tng 内部 ingress 端口；请求经 pre-TNG path 注入代理进入 TNG

#### Scenario: 请求体携带 stream true

- **WHEN** 用户点击发送且满足可发门锁
- **THEN** 发往反代的 JSON body 含 `"stream": true`，含当前多轮 `messages`，并按当前模型能力与选择携带对应思考字段或省略思考字段；系统不构造非流式请求

#### Scenario: 首个增量到达即开始渐进渲染

- **WHEN** 推理请求已发出且首个非空 reasoning 或 content 增量到达
- **THEN** 客户端立即接收并渲染该增量，不再有缓冲等待揭示的阶段；首个增量到达前气泡不显示空文本

#### Scenario: 后续增量逐节追加

- **WHEN** 输出已开始且 SSE 流继续返回 reasoning 或 content 增量
- **THEN** assistant 气泡按到达顺序分别追加到 reasoning 或 content 区域，不丢弃或重排事件

#### Scenario: 收到 DONE 标记完整完成

- **WHEN** SSE 流返回 `data: [DONE]` 事件
- **THEN** 系统停止追加并把当次响应在协议层标记为完整完成，assistant 气泡进入完成态且不显示空文本

#### Scenario: 无内容事件不产生空渲染

- **WHEN** SSE 事件不含非空 `delta.reasoning`、`delta.content` 或 `delta.tool_calls`（如首节仅含 role、终止节仅含 finish_reason）
- **THEN** 该事件被跳过，不向 assistant 气泡追加空文本或空占位内容，也不改变 `▶解密中` 指示

#### Scenario: 单模型自动选中

- **WHEN** `/v1/models` 成功返回一个模型 ID
- **THEN** 模型下拉菜单显示并选中该模型 ID；用户无需先手动选择即满足模型侧发送条件

#### Scenario: 模型发现失败区别于空列表

- **WHEN** `/v1/models` 请求失败或返回不能解析的响应
- **THEN** 请求面板显示明确的模型发现失败状态；发送按钮不可交互，且界面不得把失败状态显示为 `未检测到密态模型`

#### Scenario: 模型选项不允许自由输入

- **WHEN** 用户查看或操作模型下拉控件
- **THEN** 界面只允许选择 `/v1/models` 返回的模型 ID；搜索或输入行为只能用于过滤既有选项，不能创建、提交或把文本当作模型 ID

#### Scenario: 不保留历史请求

- **WHEN** 用户再次发送推理请求或关闭 GUI
- **THEN** 当前 GUI 会话的聊天 transcript 可继续显示既有对话并携带已完成上下文，但不写入任何持久化存储；失败或中断的 assistant turn 不进入下一轮请求上下文

#### Scenario: 失败响应框展示脱敏请求与响应调试内容

- **WHEN** 密态推理发送失败（连接失败、非 2xx、2xx 但响应不满足 SSE data 事件语义，或流中断）
- **THEN** assistant 气泡显示失败摘要、脱敏请求与响应原文；请求中的 `Authorization` 值必须脱敏；流中断场景已到达的 reasoning/content 保留显示

#### Scenario: RA 过程占位

- **WHEN** 渲染密态推理视图的 RA 过程区域
- **THEN** 仅显示占位 UI，不从 tng stdout 读取 `attested=` 数据

## ADDED Requirements

### Requirement: 模型发现解析模型思考能力

`GET /v1/models` 响应解析须（SHALL）保留既有 `data[].id` 模型 ID 规则，同时读取每个模型可选的 `capabilities.reasoning`。该能力字段缺失、结构非法或 `status` 非 `known` 时，须（SHALL）归一为 `unknown`，不得（MUST NOT）使模型发现失败或改变模型清单可见性；`unknown` 不得（MUST NOT）被解释为“不支持思考强度”。模型发现成功后须（SHALL）支持低频静默刷新，刷新失败不得（MUST NOT）清空已加载清单或打断当前状态，刷新成功须（SHALL）更新清单与能力并保持“选中模型属于最新清单”不变量。

#### Scenario: 解析已知能力

- **WHEN** `/v1/models` 返回的模型条目带有 `capabilities.reasoning.status:"known"` 及 `mode`、`protocols.openai_chat`、`disable` 等字段
- **THEN** GUI 为该模型保存对应的思考能力，并据其渲染思考强度控件与请求字段

#### Scenario: 能力缺失或非法归一为 unknown

- **WHEN** 模型条目缺少 `capabilities.reasoning`，或其结构非法、`status` 缺失或不是 `known`
- **THEN** 该模型仍出现在模型清单中且思考能力归一为 `unknown`，模型发现不失败

#### Scenario: unknown 不产生已知能力结论

- **WHEN** 模型思考能力为 `unknown`
- **THEN** GUI 不展示任何具体档位、开关或浮点数值选项，不把模型当作已知支持或不支持思考强度

#### Scenario: 静默刷新更新能力

- **WHEN** 模型发现成功后静默刷新返回新的能力描述
- **THEN** 当前模型的思考能力按最新响应更新，选中模型、会话与草稿不被重置

#### Scenario: 静默刷新失败保留旧清单

- **WHEN** 已加载模型清单后的静默刷新请求失败
- **THEN** 保留当前模型清单与能力，不显示发现失败横幅，不中断进行中请求或会话

### Requirement: 思考强度不可调状态

当当前选中模型的思考能力缺失、`status:"unknown"` 或 `mode:"none"` 时，系统须（SHALL）在思考强度区域显示文本“思考强度不可调”，不渲染任何思考强度调整控件，且请求不携带思考相关字段（包括 `reasoning_effort` 与 `chat_template_kwargs`）。能力刷新后若变为可调，须（SHALL）恢复对应控件。

#### Scenario: unknown 显示不可调且不发送思考字段

- **WHEN** 当前选中模型的能力缺失或 `status:"unknown"`
- **THEN** 思考强度区域显示“思考强度不可调”，不出现滑块、开关或档位选项；下一次请求 body 不含 `reasoning_effort` 或 `chat_template_kwargs`

#### Scenario: mode none 显示不可调

- **WHEN** 当前选中模型能力为 `status:"known"` 且 `mode:"none"`
- **THEN** 思考强度区域显示“思考强度不可调”，不出现调整控件；下一次请求 body 不含思考相关字段

#### Scenario: 能力变为可调后恢复控件

- **WHEN** 静默刷新使当前模型能力从 `unknown` 或 `none` 变为 `known` 的 `discrete`、`toggle` 或 `continuous`
- **THEN** 思考强度区域切换为对应控件，不重置选中模型、会话或草稿

### Requirement: 离散思考强度控件与请求编码

当模型能力为 `status:"known"` 且 `mode:"discrete"` 时，思考强度控件须（SHALL）只显示 `protocols.openai_chat.values` 中不与 `default` 相等的英文原值标签（如 `low`、`high`、`none`），初始不选中任何标签；点击标签选中后请求 body 顶层须（SHALL）携带 `reasoning_effort` 为该值；再次点击已选中标签须（SHALL）取消选中，未选中时不发送 `reasoning_effort`。与 `default` 相等的档位须（SHALL）整个不显示（与未选中/不传等价）；`none` 保留原值不翻译；`aliases` 不在界面展示，发送时使用 `values` 中的代表值。

#### Scenario: 展示非默认原值标签且初始未选中

- **WHEN** 模型能力为 `discrete`，`values` 为 `["low","high","none"]`，`default` 为 `"none"`，`disable.supported` 为 `false`
- **THEN** 控件只显示 `low`、`high` 两个英文原值标签，`none` 因与 `default` 等价而不显示，初始无任何选中项

#### Scenario: 未选中不发送 reasoning_effort

- **WHEN** 用户在 `discrete` 模型上未选中任何标签或取消选中后发送请求
- **THEN** 对话模式与 Agent 模式请求 body 均不包含 `reasoning_effort` 或 `chat_template_kwargs`

#### Scenario: 点击选中发送 reasoning_effort

- **WHEN** 用户在 `discrete` 模型上点击 `low`、`high` 或 `none` 标签并发送请求
- **THEN** 对话模式与 Agent 模式请求 body 顶层均携带 `reasoning_effort` 为该值；选择 `none` 时显式发送 `reasoning_effort: "none"`

#### Scenario: 再次点击已选中标签取消选中

- **WHEN** 用户点击一个已选中的标签
- **THEN** 该标签取消选中，控件回到无选中项状态；下一次请求不携带 `reasoning_effort`

#### Scenario: disable 支持时补充 none 原值标签

- **WHEN** 模型能力为 `discrete`，`disable.supported` 为 `true` 且 `values` 缺少 `none`
- **THEN** 控件补充 `none` 英文原值标签；选择该档位时请求显式发送 `reasoning_effort: "none"`

#### Scenario: aliases 折叠不展示

- **WHEN** 模型能力 `aliases` 将某个候选值映射到 `values` 中的代表值
- **THEN** 控件不展示别名重复项，发送请求时使用代表值

### Requirement: 布尔开关与浮点强度控件（对话模式）

当模型能力为 `mode:"toggle"` 且 `toggle.supported=true` 时，对话模式的思考强度区域须（SHALL）提供 `on` / `off` 标签，初始均未选中；选中后请求须（SHALL）通过 `chat_template_kwargs[toggle.via]` 发送对应布尔值，再次点击已选中标签须（SHALL）取消选中且不发送该字段。当模型能力为 `mode:"continuous"` 且 `float.supported=true` 时，须（SHALL）提供 `probed_values` 数值标签，初始均未选中；选中后请求须（SHALL）通过 `chat_template_kwargs[float.via]` 发送数值，再次点击已选中标签须（SHALL）取消选中且不发送该字段。

#### Scenario: toggle 标签与请求编码

- **WHEN** 对话模式选中 `mode:"toggle"` 且 `toggle.supported=true` 的模型
- **THEN** 控件只显示 `on` 与 `off` 标签且初始均未选中；点击 `on` 或 `off` 后请求 body 携带 `chat_template_kwargs` 中对应键为 `true` 或 `false`；再次点击已选中标签取消选中后 body 不包含该键

#### Scenario: continuous 数值标签与请求编码

- **WHEN** 对话模式选中 `mode:"continuous"` 且 `float.supported=true`、`probed_values` 为 `[0.0,0.5,0.9]` 的模型
- **THEN** 控件只显示 `0`、`0.5`、`0.9` 数值标签且初始均未选中；点击 `0.5` 后请求 body 携带 `chat_template_kwargs` 中对应键为数值 `0.5`；再次点击取消选中后 body 不包含该键

### Requirement: Agent 模式思考强度可调范围

Agent 模式仅在当前选中模型思考能力为 `status:"known"` 且 `mode:"discrete"` 时允许调整思考强度，并沿用该能力的原值标签选中/取消选中语义：未选中时不发送 `reasoning_effort`，选中显式档位时发送 `reasoning_effort` 为该值。能力缺失、`unknown`、`mode:"none"`、`mode:"toggle"` 或 `mode:"continuous"` 时，系统须（SHALL）显示“思考强度不可调”，不渲染调整控件，且 Agent 模式请求不携带思考字段。Agent 模式与对话模式共享同一选中模型与能力判断。

#### Scenario: Agent 模式 discrete 允许调整

- **WHEN** Agent 模式选中 `mode:"discrete"` 的模型
- **THEN** 思考强度区域显示英文原值标签控件；点击标签时 Agent 请求顶层携带 `reasoning_effort` 为该值，取消选中或未选中时请求不携带 `reasoning_effort`

#### Scenario: Agent 模式 toggle 或 continuous 不可调

- **WHEN** Agent 模式选中 `mode:"toggle"` 或 `mode:"continuous"` 的模型
- **THEN** 思考强度区域显示“思考强度不可调”且无调整控件；Agent 请求不携带 `reasoning_effort` 或 `chat_template_kwargs`

#### Scenario: Agent 模式 unknown 或 none 不可调

- **WHEN** Agent 模式选中能力缺失、`unknown` 或 `mode:"none"` 的模型
- **THEN** 思考强度区域显示“思考强度不可调”且无调整控件；Agent 请求不携带思考字段

#### Scenario: 切回对话模式恢复对应控件

- **WHEN** 同一 `toggle` 或 `continuous` 模型从 Agent 模式切回对话模式
- **THEN** 思考强度区域显示该能力对应的开关或浮点样本控件

### Requirement: 思考强度选择作用域与刷新语义

思考强度选择须（SHALL）按模型 ID 保存在 GUI 进程内存中；切换模型时，若该模型已有仍受当前能力支持的保存值则恢复，否则回退到未选中状态（不发送思考字段）。能力刷新后，仍受支持的选择须（SHALL）保留，不再受支持的选择须（SHALL）回退未选中状态。调整控件不得（MUST NOT）修改已发出的进行中请求，只影响下一次发送；应用内页面导航须（SHALL）保留选择，GUI 进程退出后须（SHALL）重置，且绝不写入设置缓存、tng 配置或任何文件。

#### Scenario: 按模型记忆选择

- **WHEN** 用户在模型 A 选择某档位后切到模型 B 再切回模型 A，且 A 的能力未变化
- **THEN** 模型 A 恢复此前选择的档位

#### Scenario: 切换模型时选择不兼容则回退

- **WHEN** 用户从已选 `high` 的模型 A 切到不支持 `high` 的模型 B
- **THEN** 模型 B 处于未选中状态，不沿用 `high`

#### Scenario: 能力刷新保留或回退选择

- **WHEN** 静默刷新后当前模型能力集合变化
- **THEN** 原选择仍受支持时保留；不再受支持时回退到未选中状态，且不重置模型、会话或草稿

#### Scenario: 调整不影响进行中请求

- **WHEN** 一轮请求仍在解密中、流式接收或终态完成前调整思考强度控件
- **THEN** 只更新下一次请求使用的选择，不修改进行中请求已发送的 body，也不重启 TNG

#### Scenario: 跨页面保留且进程退出重置

- **WHEN** 用户切换页面后返回密态推理页，或关闭并重新启动 GUI 进程
- **THEN** 页面切换期间思考强度选择保持不变且不落盘；进程重启后不恢复前次进程的选择

### Requirement: 不暴露 thinking token budget

系统不得（MUST NOT）向用户提供 `thinking_token_budget`、token 数值输入或任何 token budget 编辑控件；思考强度区域只呈现模型能力声明的档位、开关或浮点样本。

#### Scenario: 不暴露 token budget

- **WHEN** 渲染任意能力形态的思考强度区域
- **THEN** 界面不提供 `thinking_token_budget` 文本框、滑块或数值显示作为用户可编辑配置

## REMOVED Requirements

### Requirement: 密态推理思考强度控制

**Reason**: 固定四档滑块无法表达模型实际支持的思考参数形态，且会在 `unknown`、`none` 或仅支持其他形态的模型上提供错误控件并发送无效字段。

**Migration**: 由新增的“思考强度不可调状态”“离散思考强度控件与请求编码”“布尔开关与浮点强度控件（对话模式）”“Agent 模式思考强度可调范围”“思考强度选择作用域与刷新语义”需求取代；`unknown`、能力缺失与 `mode:none` 模型显示“思考强度不可调”且不发送思考字段。
