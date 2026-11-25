## ADDED Requirements

### Requirement: 密态推理新会话控件

系统须（SHALL）把密态推理页顶部的模型下拉列表左侧的 `新会话` 按钮作为唯一的会话重置入口，替换原先位于聊天输入框左侧的红色 `重置` 按钮。点击 `新会话` 须（SHALL）在没有进行中请求时在聊天 transcript 末尾插入一条 `新对话` 分隔线并清空当前共享会话（即下一轮请求的上下文），使下一轮请求不携带任何此前上下文，同时分隔线之前的既有聊天记录须（SHALL）保留显示；系统不得（MUST NOT）为 `新会话` 弹出确认对话框，不得（MUST NOT）因 `新会话` 清除模型清单、选中模型、思考强度、身份注入设置或页面选项卡，也绝不（MUST NOT）把会话状态写入文件。`新会话` 在存在进行中请求时须（SHALL）不可交互，且界面绝不（MUST NOT）再渲染红色 `重置` 按钮；`新对话` 分隔线须（SHALL）继续作为 `新会话` 的生效标记渲染在消息流中。

#### Scenario: 新会话按钮位于模型下拉左侧

- **WHEN** 渲染密态推理页顶部工具条
- **THEN** `新会话` 按钮出现在模型下拉列表左侧，聊天输入框左侧不再出现 `重置` 按钮

#### Scenario: 新会话插入分隔线并清空请求上下文

- **WHEN** 用户在存在已完成对话且无进行中请求时点击 `新会话`
- **THEN** 聊天 transcript 末尾插入一条 `新对话` 分隔线、共享会话被清空，下一次请求 `messages` 只包含本轮用户输入，不弹出确认对话框

#### Scenario: 新会话保留既有聊天记录

- **WHEN** 用户点击 `新会话` 后查看聊天区域
- **THEN** 分隔线之前的既有用户气泡与 assistant 气泡仍按原样显示，只有请求上下文被切断

#### Scenario: 分隔线切段请求上下文

- **WHEN** 用户在点击 `新会话` 后发送新输入
- **THEN** 该轮请求 `messages` 不包含分隔线之前的任何消息，聊天区域仍同时显示分隔线前后的记录

#### Scenario: 末尾已是分隔线时不可重复插入

- **WHEN** 最近一次 `新对话` 分隔线之后没有新的用户或 assistant 消息
- **THEN** `新会话` 按钮不可交互，不会连续插入新的分隔线

#### Scenario: 新会话保留调试参数

- **WHEN** 用户点击 `新会话`
- **THEN** 模型清单、选中模型、思考强度、身份注入状态与页面选项卡保持点击前状态，且不为该动作写入任何文件

#### Scenario: 进行中请求禁用新会话

- **WHEN** 当前 assistant 轮次处于解密中、流式输出、Agent 工具循环或其他未终态
- **THEN** `新会话` 按钮不可交互；用户须先通过 `停止` 使本轮进入终态，才能开始新会话

#### Scenario: 不再渲染重置按钮但保留新对话分隔线

- **WHEN** 渲染密态推理页
- **THEN** 界面不出现红色 `重置` 按钮；`新对话` 分隔线仍作为 `新会话` 的生效标记渲染在消息流中

## MODIFIED Requirements

### Requirement: 带配置编辑器与启动控制的 GUI 窗口

系统须（SHALL）渲染带左侧导航栏、含“概览”“密态推理调试”“调用日志”“设置”四视图的桌面 GUI 窗口；配置编辑控件位于“设置”视图，启动/停止控件位于“概览”视图；“设置”视图不含启动/停止控件。

#### Scenario: 用户编写配置并启动 tng

- **WHEN** 用户在“设置”视图编辑 TNG 配置后，通过“概览”视图点击启动 OR 在“设置”视图离开时触发自动保存并重启
- **THEN** 系统将该配置写入文件并以该配置文件拉起 `tng launch`

#### Scenario: 重启时先终止既有进程

- **WHEN** GUI 启动的 tng 进程已在运行 AND 用户触发新启动/重启（概览启动按钮 或 设置页 dirty 时自动重启）
- **THEN** 系统在以新配置拉起新进程之前先终止既有 tng 子进程

#### Scenario: 四视图导航切换

- **WHEN** 用户点击导航的“概览”/“密态推理调试”/“调用日志”/“设置”
- **THEN** 右侧视图区切换为对应视图

#### Scenario: 启停控件位于概览

- **WHEN** 用户在概览视图操作启动/停止
- **THEN** 点击启动 = 以当前 TNG 配置写盘并拉起 `tng launch`；点击停止 = 终止 GUI 拉起的 tng 子进程

#### Scenario: 设置视图不含启停控件

- **WHEN** 用户处于设置视图
- **THEN** 该视图不显示启动/重启按钮，仅显示配置编辑控件 + 原始 JSON + 导入导出 + 密态推理 API Key 输入框（模型名 `model` 不在“设置”视图配置，已移至“密态推理”视图的请求面板内编辑）

#### Scenario: 离开设置时按需自动重启

- **WHEN** 用户修改 TNG 配置后从设置视图切换到其他视图 AND tng 正在运行
- **THEN** 系统在切走前写盘并自动重启 tng（kill 旧 + spawn 新）

### Requirement: 密态推理模型清单驱动测试请求

系统须（SHALL）在密态推理视图提供当前 GUI 会话内的多轮对话请求面板。面板的“可发”门锁须（SHALL）同时满足：概览“运行状态”为“运行”、本机已配置 api-key、模型发现请求成功返回至少一个模型，且当前选中模型属于最新模型清单。

发送时按 OpenAI compatible 格式 POST 到 tngui 反代对外端点，携带 `Authorization: Bearer <apiKey>` 与 `{model, messages, stream: true, reasoning_effort}` body。`stream` 恒为 `true`。`messages` 须（SHALL）逐字携带当前共享会话中此前已完整完成的 user 消息、assistant 最终 `content` 与其 `tool_calls`、以及 `role:"tool"` 的工具结果消息，并追加本轮用户输入原文；两种运行模式共用该上下文，不因模式切换清空或裁剪。assistant 的 `reasoning` 绝不（MUST NOT）进入后续请求上下文，失败、中断或用户主动停止的 assistant 消息也不得作为已完成上下文传给模型。系统不得（MUST NOT）对用户输入内容做 trim 或其他本地格式化。系统绝不（MUST NOT）在前端或反代中另发 `x-model` 头；模型身份由反代按 body.model 改写请求 path。

响应须（SHALL）按 OpenAI compatible SSE 数据流逐事件处理，并保留事件到达顺序：每节非空 `choices[0].delta.reasoning` 和每节非空 `choices[0].delta.content` 均须（SHALL）作为带类型的增量交给聊天 UI，`choices[0].delta.tool_calls` 增量须（SHALL）作为工具调用事件按到达顺序交给聊天 UI；不含 reasoning/content/tool_calls、或对应字段为空的事件须（SHALL）跳过。收到 `data: [DONE]` 时标记当次响应完整完成。推理流在 `[DONE]` 前中断（连接断开、提前 EOF 或事件解析失败）时，系统须（SHALL）保留已到达的 reasoning 与 content、标注当次响应不完整并给出失败摘要，绝不（MUST NOT）清空或改写已到达文本。失败诊断中的 Authorization 须（SHALL）脱敏。

密态推理请求面板的模型控件须（SHALL）是基于 `/v1/models` 响应创建的选项下拉菜单。系统须（SHALL）解析 OpenAI compatible 响应中的 `data[].id` 作为模型 ID，只允许用户在下拉选项之间切换，不得提供自由文本输入、创建新值、空选项或清除选择。GUI 进程内存中的模型清单、选中模型、对话消息与思考强度须（SHALL）在应用内页面导航之间保留；GUI 进程退出后不得保留，也绝不（MUST NOT）写入 tng 配置或设置缓存。RA 过程保持占位。

#### Scenario: 可发判定包含运行态、api-key 与清单内选中模型

- **WHEN** 用户处于密态推理请求面板
- **THEN** 面板仅在概览运行态、api-key、模型发现成功、模型清单非空与清单内选中模型同时满足时可发送

#### Scenario: 多轮请求携带完整消息上下文

- **WHEN** 上一轮 user 输入和 assistant 最终回答均已完成，用户发送下一轮输入
- **THEN** 请求 body 的 `messages` 依次包含此前 user 消息、此前 assistant 最终 `content` 与其 `tool_calls`、`role:"tool"` 工具结果消息和本轮 user 输入原文，并携带 `"stream": true` 与当前思考强度对应的 `reasoning_effort`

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
- **THEN** 系统向 tngui 反代对外端点发 POST，不直连 tng 内部 ingress 端口；请求经 pre-TNG path 注入代理进入 TNG

#### Scenario: 请求体携带 stream true

- **WHEN** 用户点击发送且满足可发门锁
- **THEN** 发往反代的 JSON body 含 `"stream": true`，含当前多轮 `messages` 和当前思考强度对应的 `reasoning_effort`；系统不构造非流式请求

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

### Requirement: 新对话分隔提示

系统须（SHALL）在每次成功会话重置后在当前消息流末尾显示一条低对比度分隔线，并在分隔线上居中显示“新对话”提示。历史消息须（SHALL）保留在分隔线上方，新的 user / assistant 消息须（SHALL）在该分隔线下方继续按时间顺序渲染。分隔提示是 UI 专用标记，系统不得（MUST NOT）把它渲染为普通聊天消息、发送给模型或计入后续请求上下文。触发重置的控件是顶部工具条的 `新会话` 按钮（见"密态推理新会话控件"）；`对话模式` 与 `Agent 模式` 共用同一分隔线语义。

#### Scenario: 重置后立即显示分隔提示

- **WHEN** 用户点击可交互的 `新会话` 按钮
- **THEN** 既有聊天消息继续显示，消息流末尾展示低对比度分隔线，分隔线上居中显示“新对话”提示

#### Scenario: 新消息渲染在分隔线下方

- **WHEN** 用户点击 `新会话` 后发送新消息
- **THEN** 新 user / assistant 消息按正常聊天气泡渲染在最新分隔线提示下方；模型请求上下文（共享会话）只包含该分隔线之后的有效轮次

#### Scenario: 间隔新对话后可多次插入

- **WHEN** 用户先点击 `新会话`、在分隔线后完成或停止新一轮对话，然后再次点击可交互的 `新会话`
- **THEN** 每次 `新会话` 都在当时消息流末尾新增一条分隔线；早期分隔线和历史消息继续保留

### Requirement: 密态推理运行模式切换

密态推理请求调试页 SHALL 使用对话模式，暂时隐藏内置 Agent 模式入口。对话模式一次发送只触发一次推理请求。内部保留 Agent 运行能力和进程内模式状态。Agent 每轮模型推理纳入调用日志及性能统计，框架内部重发不增加调用数。

#### Scenario: 打开请求调试页

- **WHEN** 用户打开请求调试页
- **THEN** 聊天输入栏显示输入框及发送按钮，页面没有模式开关

#### Scenario: 对话模式一次发送一次请求

- **WHEN** 用户在请求调试页发送一轮输入
- **THEN** 系统只发出一次推理请求，不注册工具、不执行工具、不发起后续轮次

### Requirement: 密态推理共享会话上下文

`对话模式` 与 `Agent 模式` 须（SHALL）共用同一个 GUI 进程内存会话，并把它作为每一轮请求的上下文来源。会话消息须（SHALL）逐字携带此前已完整完成的 user 消息、assistant 最终 `content` 与其 `tool_calls`、以及 `role:"tool"` 的工具结果消息；系统绝不（MUST NOT）因模式切换而清空、裁剪或重写既有会话消息，也绝不（MUST NOT）把工具往来拍平成纯文本。assistant 的 `reasoning` 绝不（MUST NOT）进入后续请求上下文。共享会话只存在于进程内存，绝不（MUST NOT）写入设置缓存、tng 配置或任何文件。

#### Scenario: 两种模式共享同一上下文

- **WHEN** 客户端在对话模式完成一轮对话后，通过内部入口发起 Agent 请求
- **THEN** Agent 模式这一轮的请求 `messages` 逐字包含前一轮的 user 消息与 assistant 最终 `content`，再追加本轮用户输入原文

#### Scenario: 工具往来进入后续上下文

- **WHEN** Agent 模式一轮响应包含 `tool_calls` 与对应 `role:"tool"` 结果
- **THEN** 后续任意模式请求的 `messages` 按原顺序包含该 assistant `tool_calls` 消息与该工具结果消息

#### Scenario: reasoning 不进入上下文

- **WHEN** assistant 响应含 reasoning 与最终 content 并保留在聊天 UI 中
- **THEN** 后续请求 `messages` 中的 assistant 消息只含最终 `content` 与 `tool_calls`，不含 reasoning

#### Scenario: 失败或停止的消息不进入上下文

- **WHEN** 上一轮 assistant 以失败、中断或用户停止进入终态
- **THEN** 该消息仍可显示在聊天 transcript 中，但不作为已完成上下文进入后续请求 `messages`

#### Scenario: 共享会话不落盘

- **WHEN** 用户离开密态推理页、切换运行模式，或退出 GUI 进程
- **THEN** 系统不把共享会话消息写入设置缓存、tng 配置或其他文件；进程退出后会话内容全部丢弃

## REMOVED Requirements

### Requirement: 密态推理新会话与模式切换控件

**Reason**: 对话入口和新会话控件使用各自的需求条目。
