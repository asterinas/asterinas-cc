# Spec Delta

## ADDED Requirements

### Requirement: 参考值服务地址拆分为域名与端口

系统 SHALL 把参考值服务地址呈现为“域名”与“端口”两个独立输入控件，与可信网关配置的远端域名端口格式保持一致。域名输入 SHALL 接受带 `http://` 或 `https://` 前缀的主机名，前缀决定请求使用的 scheme；端口输入 SHALL 允许留空，留空表示使用该 scheme 的默认端口。系统 SHALL 把两个控件的当前值拼装成单一地址字符串供启动与远程证明报告使用，且 SHALL NOT 支持路径前缀。

#### Scenario: 默认地址拆分呈现

- **WHEN** 参考值服务地址为默认值 `https://rvs.cloud.misuan.com`
- **THEN** 域名输入显示 `https://rvs.cloud.misuan.com`，端口输入留空

#### Scenario: 端口留空使用 scheme 默认端口

- **WHEN** 域名为 `https://rvs.example.com` 且端口输入留空
- **THEN** 拼装出的地址为 `https://rvs.example.com`，不附加端口

#### Scenario: 端口非空参与拼装

- **WHEN** 域名为 `https://rvs.example.com` 且端口输入为 `8443`
- **THEN** 拼装出的地址为 `https://rvs.example.com:8443`

#### Scenario: 已有值带路径前缀时降级

- **WHEN** 恢复出的参考值服务地址含路径前缀（例如 `https://rvs.example.com/prefix`）
- **THEN** 系统把完整原值放入域名输入、端口输入留空，并提示当前不支持路径前缀，且不静默丢弃该路径

### Requirement: 参考值服务配置与 RVS 地址一致性

系统须（SHALL）在“可信服务配置”分区内提供标题为“参考值服务配置”的独立子分区，承载参考值服务地址（域名与端口两个控件）与“RVS API Key”。该子分区须（SHALL）始终渲染，不随唯一 ingress 的远程证明开关状态隐藏。两个值须（SHALL）作为 GUI 侧设置状态随设置缓存跨会话保存，绝不（MUST NOT）作为字段写入 TNG 配置 JSON 或导入导出文件。参考值服务地址首次启动、设置缓存缺失/损坏或校验失败时须预填 `https://rvs.cloud.misuan.com`，端口留空；RVS API Key 须为空。存在有效设置时须直接恢复用户填写值，不得覆盖为默认值。

#### Scenario: 参考值服务配置子分区始终渲染

- **WHEN** 当前唯一 ingress 开启或关闭远程证明，且用户进入“设置”视图
- **THEN** “参考值服务配置”子分区都展示，包含参考值服务地址的域名与端口控件以及“RVS API Key”输入

#### Scenario: 参考值服务地址标签与说明

- **WHEN** 用户进入“设置”视图并查看参考值服务配置子分区
- **THEN** 地址控件的用户可见标签为“参考值服务地址”
- **AND** 界面不展示关于 `RATS_TEE_VERIFIER_URL`、`RVS_API_KEY`、设置缓存或 TNG 配置 JSON 的说明文案

#### Scenario: RVS API Key 控件与推理 API Key 一致

- **WHEN** 渲染“RVS API Key”输入
- **THEN** 该输入为掩码输入、带前置凭据图标，禁用自动大写、自动更正与拼写检查
- **AND** 可信服务配置锁定开启时该输入不可交互

#### Scenario: 首次启动预填默认 RVS 地址

- **WHEN** 应用首次启动或设置缓存缺失/无效
- **THEN** 参考值服务配置子分区的域名控件预填为 `https://rvs.cloud.misuan.com`，端口控件留空
- **AND** RVS API Key 为空

#### Scenario: 有效缓存优先恢复用户填写值

- **WHEN** 设置缓存有效且其中保存了用户修改后的参考值服务地址与 RVS API Key
- **THEN** 应用启动后参考值服务配置子分区恢复这两个缓存值，不会被默认值覆盖

#### Scenario: 关闭远程证明时保留配置值

- **WHEN** 当前唯一 ingress 关闭远程证明
- **THEN** “参考值服务配置”子分区仍展示并保留当前地址与 API Key 值，供后续开启远程证明时直接生效

#### Scenario: 不破坏 TNG runtime JSON

- **WHEN** 系统构造传给 tng 的配置内容（经 `--config-content` 传入）
- **THEN** 该内容不包含 GUI 侧 RVS 地址与 RVS API Key 字段，TNG JSON 结构与现有 `deny_unknown_fields` schema 保持兼容

### Requirement: RVS 地址与凭据注入 tng 子进程

当远程证明开启并启动或重启 tng 进程时，系统须（SHALL）把界面当前提交的 RVS 地址放入 tng 子进程环境变量 `RATS_TEE_VERIFIER_URL`，并在 RVS API Key 非空时放入 `RVS_API_KEY`，注入值须与界面当前提交值完全一致。用户在 tng 运行期间修改任一值后离开设置或提交时，须（SHALL）按本规格的 commit 语义重启，使新值生效。

#### Scenario: RVS 地址变化触发重启

- **WHEN** 用户修改参考值服务地址或 RVS API Key 并离开设置视图，且 tng 正在运行
- **THEN** 系统按 commit 语义写设置缓存并重启 tng，使新值生效

#### Scenario: 启动进程使用的地址与界面一致

- **WHEN** 用户在参考值服务配置子分区中填写或恢复参考值服务地址与 RVS API Key，并触发 tng 启动或重启
- **THEN** tng 子进程环境变量 `RATS_TEE_VERIFIER_URL` 与 `RVS_API_KEY` 的值分别与界面当前提交的对应值完全一致

## RENAMED Requirements

- FROM: `### Requirement: 设置页 TNG 配置锁定`
- TO: `### Requirement: 设置页可信服务配置锁定`

## REMOVED Requirements

### Requirement: 远程证明服务配置与 RVS 地址一致性

**Reason**: 原要求把参考值服务配置定义为“仅当唯一 ingress 开启远程证明时展示在 TNG 配置内容下方”的配置块，地址为一个整串 URL 输入。新设计把该块改为“可信服务配置”分区下始终渲染的独立子分区，地址拆成域名与端口两个控件，因此原要求的展示条件、位置与控件形态整体失效。

**Migration**: 由“参考值服务配置与 RVS 地址一致性”“RVS 地址与凭据注入 tng 子进程”与“参考值服务地址拆分为域名与端口”共同替代。已保存的 RVS 地址与 API Key 继续从设置缓存恢复，无需用户迁移；整串地址在界面上自动拆成域名与端口。

## MODIFIED Requirements

### Requirement: 设置页分区与参考值服务配置

“设置”视图 SHALL 用一个外层分区“可信服务配置”承载可信网关配置与参考值服务（RVS）配置，外层分区内 SHALL 包含“可信网关配置”与“参考值服务配置”两个并列子分区，每个子分区各带标题与可见边界。配置锁定 toggle SHALL 只出现在外层分区标题行，SHALL NOT 出现在任一子分区内。两个子分区 SHALL 使用一致的卡片尺寸、内容内边距、标题字号与行距，同类信息 SHALL 使用一致的控件格式。参考值服务配置子分区 SHALL 说明它同时服务于 TNG 与远程证明报告页的在线参考值来源。配置锁定时两个子分区内的编辑控件 SHALL 一并禁用。

#### Scenario: 两个独立分区

- **WHEN** 用户打开“设置”视图并查看可信服务配置区域
- **THEN** 外层是一个标题为“可信服务配置”的分区框，其中“可信网关配置”与“参考值服务配置”各自处于独立的子分区框中，各有自己的标题与边界

#### Scenario: 说明 RVS 配置的服务对象

- **WHEN** 用户查看参考值服务配置子分区
- **THEN** 子分区说明该配置同时被 TNG 与远程证明报告页的在线参考值来源使用，而不只是 TNG 的配置

#### Scenario: 锁定联动

- **WHEN** 用户开启“配置锁定”
- **THEN** “可信网关配置”与“参考值服务配置”两个子分区里的编辑控件都被禁用

#### Scenario: 锁定只在外层分区出现

- **WHEN** 用户查看可信服务配置区域
- **THEN** 配置锁定 toggle 只出现在“可信服务配置”标题行，两个子分区标题行内都不出现锁定 toggle

#### Scenario: 两个子分区控件格式一致

- **WHEN** 用户对比“可信网关配置”与“参考值服务配置”两个子分区
- **THEN** 两者的卡片尺寸、内容内边距与标题字号一致，输入框左边缘对齐；域名与端口在两边都以独立的两个控件呈现

### Requirement: 设置页可信服务配置锁定

系统须（SHALL）在设置页“可信服务配置”外层分区的标题行提供锁定 toggle。锁定 toggle 默认须（SHALL）为开启状态。锁定开启时，两个子分区内所有编辑控件须（SHALL）不可交互，包括远程证明开关、可信网关的远端类型选择、远端字段、本机绑定、端口输入、参考值服务的域名与端口输入、RVS API Key 以及原始 JSON 编辑。锁定关闭时，上述控件须（SHALL）恢复可交互。锁定 toggle 本身与“导入 JSON”“导出 JSON”按钮不因锁定而不可交互；该状态仅影响配置控件，不影响概览状态卡、报告导出或 tng 进程管理。

#### Scenario: 默认锁定开启

- **WHEN** 用户打开设置页
- **THEN** “可信服务配置”标题行的锁定 toggle 默认开启

#### Scenario: 锁定生效

- **WHEN** 锁定开启
- **THEN** 两个子分区内的远程证明开关、远端类型选择、远端字段、本机绑定、端口输入、参考值服务域名与端口输入、RVS API Key 与原始 JSON 编辑均不可交互

#### Scenario: 解锁恢复可编辑

- **WHEN** 用户关闭锁定
- **THEN** 上述配置控件恢复可交互

#### Scenario: 不影响导入导出与报告导出

- **WHEN** 锁定开启
- **THEN** “导入 JSON”“导出 JSON”按钮与远端证明卡右侧图标-only 导出动作仍可正常使用

#### Scenario: 锁定状态不写入 TNG JSON

- **WHEN** 用户切换锁定状态并导出配置
- **THEN** 导出的 TNG 配置 JSON 不包含锁定状态字段

### Requirement: ingress 控件按行分组呈现

系统须（SHALL）在设置页“可信网关配置”子分区内为当前唯一 ingress 呈现结构化编辑控件，子分区标题行显示“可信网关配置”标识与远程证明开关；内容第一行为本机端口/反代对外绑定（`host` 在 `127.0.0.1`（仅本机）/`0.0.0.0`（对外网卡）间 toggle + 对外 `port`，为 客户端 反代对外绑定、非 tng ingress 本地监听），独占一行；内容第二行为远端类型选择与其当前远端类型对应的远端字段，二者在同一横排依次出现。系统不得（MUST NOT）在这些字段外再套一层“入口配置”卡片，字段须（SHALL）直接位于“可信网关配置”子分区内。远端类型选项须（SHALL）为中文文案“端点映射”与“域名代理”，且不显示英文 `mapping` / `http_proxy`。系统默认须（SHALL）选中“域名代理”，并默认填写 `https://inference.cloud.misuan.com` 与远端端口 `443`。远端类型切换须（SHALL）即时生效，直接切换控件显示状态与对应字段值，绝不（MUST NOT）弹窗要求确认。系统绝不（MUST NOT）渲染独立的远程证明/verify 内容行，也绝不（MUST NOT）渲染 `verify.model` / `verify.as_provider` 输入框；设置页不得（MUST NOT）显示 `add_ingress` 管理层级、说明性文字 `（客户端 OHTTP 形态）`、新增 ingress 操作或删除 ingress 操作。

#### Scenario: 远端类型与远端字段同行

- **WHEN** 渲染当前唯一 ingress 的远端配置
- **THEN** 远端类型选择与当前类型对应的远端字段出现在同一横排

#### Scenario: 远端类型文案仅中文

- **WHEN** 渲染远端类型选择
- **THEN** 可选项显示为“端点映射”和“域名代理”，不显示英文 `mapping` 或 `http_proxy`

#### Scenario: 默认选中域名代理

- **WHEN** 用户未导入、未回填且无有效缓存配置
- **THEN** 远端类型默认选中“域名代理”，域名为 `https://inference.cloud.misuan.com`，远端端口为 `443`

#### Scenario: 远端类型切换即时生效无弹窗

- **WHEN** 用户在远端类型选择中从当前类型切换为另一类型
- **THEN** 控件即时切换为该类型的显示状态、当前远端字段更新为该类型默认值，且不出现任何确认对话框

#### Scenario: 远程证明开关表示 ra

- **WHEN** 渲染当前唯一 ingress 的远程证明配置
- **THEN** 远程证明开关位于“可信网关配置”子分区标题行，表示“是否启用远程证明”（ra）；开关开启（ra=on/`no_ra=false`）时序列化使用默认 verify，开关关闭（ra=off/`no_ra=true`）时不渲染 verify，内容区不出现独立远程证明行或 verify 输入框

#### Scenario: 本地监听独立成行

- **WHEN** 渲染当前唯一 ingress 的内容第一行
- **THEN** 该行独占一行，呈现 客户端 反代对外绑定（`host` `127.0.0.1`/`0.0.0.0` toggle + 对外 `port`），不与远端类型/远端字段或远程证明开关同行；tng ingress 本地监听不在此行出现

#### Scenario: 不显示 add_ingress 管理层级

- **WHEN** 渲染设置页 ingress 配置
- **THEN** 界面在“可信网关配置”子分区内直接呈现当前唯一入口的字段，不出现“入口配置”卡片、`add_ingress` 管理标题、`（客户端 OHTTP 形态）` 说明文字、新增 ingress 按钮或删除 ingress 按钮

#### Scenario: 字段不再套内层卡片

- **WHEN** 渲染设置页 ingress 配置
- **THEN** 本机端口与远端字段直接位于“可信网关配置”子分区内，子分区与字段之间不存在第二层卡片边框

### Requirement: 原始 JSON 高级视图

系统须（SHALL）在“可信网关配置”子分区的“原始 JSON”选项卡中提供与结构化表单双向同步的原始 JSON 视图，供高级编辑与兜底，并须（SHALL）在同一选项卡内提供“导入 JSON”与“导出 JSON”按钮。该视图在进行编辑时须（SHALL）与结构化表单保持同步；当可信服务配置锁定开启时，原始 JSON 输入区域与“应用回填表单”操作须（SHALL）不可交互，而“导入 JSON”“导出 JSON”按钮须（SHALL）保持可交互。该视图的序列化结果不含 `control_interface.restful`、不含 `add_egress`、不含 `client_rvs_url`，且当前唯一 ingress 必含锁定 OHTTP 配置。对 RA 开启的 ingress，原始 JSON 中的自定义 `verify.model` / `verify.as_provider` 须（SHALL）在应用回填时被忽略并统一为默认值。

#### Scenario: 表单到 JSON 同步

- **WHEN** 用户在结构化控件中编辑
- **THEN** 原始 JSON 视图反映其序列化结果：结果不含 `control_interface.restful`、不含 `add_egress`、不含 `client_rvs_url`，当前唯一 ingress 含锁定的 `ohttp.path_rewrites` 和 credential 请求头白名单

#### Scenario: JSON 到表单回填

- **WHEN** 用户在原始 JSON 视图编辑为合法 JSON 并确认
- **THEN** 结构化控件按该 JSON 回填：`control_interface.restful` 的 `host`/`port` 被丢弃、`add_egress` 被丢弃、ingress 的 `ohttp` 被丢弃（回填用锁定值）、RA 开启条目的 `verify` 被重置为 `model=passport` 与 `as_provider=tpm`；仅第一条 `mapping`/`http_proxy` 形态 ingress 被保留，其余形态或多余条目被丢弃并提示

#### Scenario: 回填 JSON 中的 RVS 字段被忽略

- **WHEN** 用户回填的原始 JSON 含 `client_rvs_url`
- **THEN** 参考值服务地址保持当前值不变，系统给出该字段已被忽略的提示

#### Scenario: 导入导出入口位于原始 JSON 选项卡

- **WHEN** 用户查看“可信网关配置”子分区
- **THEN** “导入 JSON”与“导出 JSON”按钮出现在“原始 JSON”选项卡内、与原始 JSON 编辑区同区，不出现在“结构化”选项卡或分区标题行

#### Scenario: 锁定时原始 JSON 输入不可交互

- **WHEN** 可信服务配置锁定开启
- **THEN** 原始 JSON 输入区域与“应用回填表单”操作不可交互；关闭锁定后恢复可编辑

### Requirement: JSON 配置导入导出

系统须（SHALL）通过原生文件对话框支持导入与导出 TNG 配置 JSON，入口位于“可信网关配置”子分区的“原始 JSON”选项卡内。导入/导出的内容只包含 TNG 配置：不含 `control_interface.restful`、不含 `add_egress`、不含 `client_rvs_url`。导入时须（SHALL）丢弃文件中的 `add_egress` 与 ingress 自定义 `ohttp`，仅认 `mapping`/`http_proxy` 形态的 ingress，并将 RA 开启条目的自定义 `verify.model` / `verify.as_provider` 重置为默认值；系统须（SHALL）只保留第一条 ingress，多余条目须（SHALL）被丢弃并提示。文件含 `client_rvs_url` 时系统须（SHALL）忽略该字段并提示，参考值服务地址须（SHALL）保持当前值不变。导入/导出按钮本身须（SHALL）不受可信服务配置锁定影响。

#### Scenario: 导入填充

- **WHEN** 用户经原生打开文件对话框选择 JSON 文件并导入
- **THEN** 系统解析该文件并填充结构化控件与原始 JSON 视图；`control_interface.restful`、`add_egress`、ingress 自定义 `ohttp` 被丢弃或由锁定值回填；RA 开启条目的 `verify` 序列化为 `model=passport`、`as_provider=tpm`；仅第一条 `mapping`/`http_proxy` ingress 被保留，多余 ingress 被丢弃并提示；解析失败时显示错误且不改变当前配置

#### Scenario: 导入文件的 RVS 字段被忽略

- **WHEN** 导入的 JSON 含 `client_rvs_url`
- **THEN** 参考值服务地址保持当前值不变，系统提示该字段不属于 TNG 配置 JSON 且已被忽略

#### Scenario: 导出写入

- **WHEN** 用户经原生另存为对话框选择路径并导出
- **THEN** 系统将当前配置的 pretty JSON 写入该路径，其中不含 `control_interface.restful`、不含 `add_egress`、不含 `client_rvs_url`，当前唯一 ingress 含锁定 OHTTP 配置，RA 开启条目含默认 `verify`

#### Scenario: 导入导出不受锁定影响

- **WHEN** 可信服务配置锁定开启
- **THEN** “导入 JSON”与“导出 JSON”按钮仍可交互

### Requirement: 域名与模型身份文本语义

系统须（SHALL）对 ingress `http_proxy` 形态的域名 / 主机名输入框与参考值服务的域名输入框的字符串值执行首尾 trim。trim 须（SHALL）在值进入对应前端状态、配置序列化、参考值服务地址拼装或接入示例前完成，且仅删除前导与尾部空白字符；系统不得（MUST NOT）删除字符串内部字符、改变大小写或做其它格式化。系统不得（MUST NOT）把该 trim 行为扩展到 prompt textarea、API Key 或端口输入控件。

导入 JSON、原始 JSON 回填或设置缓存恢复得到的 `dst_filters.domain` 值也须（SHALL）按同一规则扣除首尾空白，避免隐藏空白状态。

`/v1/models` 返回的模型 ID 须（SHALL）原样作为显示、请求、cURL 示例与 Model ID 预览中的模型身份。系统不得（MUST NOT）对服务端模型 ID 应用 trim、大小写转换或其他本地格式化；模型清单中的空白/纯空白 ID 不得成为可选项。

#### Scenario: 域名输入去除首尾空白

- **WHEN** 用户在 `http_proxy` ingress 的域名输入框输入或粘贴包含首尾空白的值
- **THEN** 文本框提交到配置模型与序列化结果的域名不含首尾空白；字符串内部字符保持原样，`https://` 前缀仍按现有规则剥离并派生 `ohttp.tls: true`

#### Scenario: 参考值服务域名输入去除首尾空白

- **WHEN** 用户在参考值服务的域名输入框输入或粘贴包含首尾空白的值
- **THEN** 拼装出的参考值服务地址不含首尾空白，端口控件内容不受影响，字符串内部字符保持原样

#### Scenario: 导入或恢复的域名规范化

- **WHEN** 导入 JSON、应用原始 JSON 回填或恢复设置缓存时，某条 `http_proxy` ingress 的 `dst_filters.domain` 带有首尾空白
- **THEN** 结构化域名输入框和下一次用户侧序列化结果不保留这些空白

#### Scenario: 服务端模型 ID 原样保留

- **WHEN** `/v1/models` 返回模型 ID 后
- **THEN** 界面显示、推理请求、cURL 示例与 Model ID 预览使用与服务端返回一致的模型 ID；系统不对其执行首尾 trim、大小写改变或其它格式化

#### Scenario: Prompt 不被该规则处理

- **WHEN** 用户在 prompt textarea 中输入首尾空白
- **THEN** prompt 内容保持原样，不套用域名输入框的 trim 行为
