# Spec Delta

## ADDED Requirements

### Requirement: 服务地址格式校验

系统 SHALL 对参考值服务地址与证明服务地址做 URL 格式校验，仅校验格式合法性而不校验语义（不限制 scheme 必须为 https，不限制回环或内网地址）：非空输入须为含合法主机名的绝对 URL，主机名不得包含空白或非法字符，端口须为有效 TCP 端口；含 userinfo（`@`）的地址 SHALL 被拒绝，避免主机被静默改写。格式非法时 SHALL NOT 保存该值并在控件下方显示格式错误提示。空值视为未配置，不报格式错误。

#### Scenario: 格式非法的地址拒绝保存并提示

- **WHEN** 用户在服务地址中输入 `ht tp://bad host!!`、`capi.tsk.com` 或 `https://`
- **THEN** 系统不保存该值，并在地址控件下方显示格式错误提示

#### Scenario: userinfo 地址被拒绝

- **WHEN** 用户输入 `https://capi.tsk.com@evil.com`
- **THEN** 系统拒绝保存并提示地址格式非法，不把地址改写为 `https://evil.com`

#### Scenario: 不校验 scheme 与地址语义

- **WHEN** 用户输入 `http://capi.tsk.com:30524` 或 `https://127.0.0.1:19443`
- **THEN** 地址通过格式校验并可正常保存，不因明文 http 或回环地址被拒绝

#### Scenario: 空值视为未配置

- **WHEN** 用户清空服务地址
- **THEN** 不显示格式错误，按未配置处理

### Requirement: 设置项落盘时机

系统 SHALL 按配置类型区分落盘时机：仅写设置缓存、不触发 tng 重启的配置（报告页证明服务地址与凭据、设置页推理 API Key、缓存盐策略），输入类控件 SHALL 在失焦时落盘，选择与开关类控件 SHALL 在变更时落盘，不得逐键写缓存；会触发 tng 重启的配置（TNG 配置、RVS 地址与密钥）SHALL 在离开设置页、窗口失焦或正常关闭时批量提交，不在单控件失焦时提交；草稿与会话内状态 SHALL NOT 落盘。

#### Scenario: 纯缓存输入控件失焦落盘

- **WHEN** 用户在报告页修改证明服务地址或凭据，或在设置页修改推理 API Key 后使控件失焦
- **THEN** 系统将当前设置写入设置缓存，且不触发 tng 重启

#### Scenario: 纯缓存选择控件变更即落盘

- **WHEN** 用户在设置页修改缓存盐模式、定时或定量开关与参数
- **THEN** 系统将策略写入设置缓存，且不触发 tng 重启

#### Scenario: 不逐键写缓存

- **WHEN** 用户在证明服务地址或凭据输入框中逐键输入但未失焦
- **THEN** 系统不因每次按键写设置缓存

#### Scenario: TNG 配置离开设置页批量提交

- **WHEN** 用户修改 TNG 配置或 RVS 地址后离开设置页
- **THEN** 系统执行一次批量提交，按需重启 tng

#### Scenario: 草稿与会话状态不落盘

- **WHEN** 用户编辑未应用的原始 JSON 草稿，或在推理页修改模型与思考强度
- **THEN** 这些内容不写入设置缓存

## MODIFIED Requirements

### Requirement: 参考值服务地址拆分为域名与端口

系统 SHALL 把参考值服务地址呈现为“域名”与“端口”两个独立输入控件，与可信网关配置的远端域名端口格式保持一致。域名输入 SHALL 接受带 `http://` 或 `https://` 前缀的主机名，前缀决定请求使用的 scheme；端口输入 SHALL 允许留空，留空表示使用该 scheme 的默认端口。系统 SHALL 把两个控件的当前值拼装成单一地址字符串供启动与远程证明报告使用，且 SHALL NOT 支持路径前缀。当恢复出的地址含路径或非标准格式时，端口输入 SHALL 处于禁用态，不得表现为可编辑但不生效。在域名输入中键入带端口的地址时 SHALL 正确拆分端口到端口控件，不得静默丢弃端口。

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
- **THEN** 系统把完整原值放入域名输入、端口输入留空并禁用，提示当前不支持路径前缀，且不静默丢弃该路径

#### Scenario: 含端口的地址不丢端口

- **WHEN** 用户在域名输入中键入 `https://127.0.0.1:19443`
- **THEN** 域名与端口被正确拆分为 `https://127.0.0.1` 与 `19443`，保存值保留端口

### Requirement: RVS 地址的单一缓存恢复路径

GUI 启动时 RVS 地址 SHALL 仅通过设置缓存恢复出的配置模型初始化，不得再经独立的二次写入路径覆盖或重置 dirty 基线。恢复后设置页、概览启动与远程证明报告页在线来源 SHALL 使用同一恢复值；缓存缺失、非法或格式不合法的 RVS 地址时回落默认 `https://rvs.cloud.misuan.com`，且恢复过程 SHALL NOT 触发 tng 启动或重启。

#### Scenario: 缓存含自定义 RVS 地址时启动恢复

- **WHEN** 设置缓存含 `rvsUrl: "https://private-rvs.example.com:8443"` 且 GUI 启动
- **THEN** 设置页参考值服务地址输入框、概览启动参数与报告页在线来源均使用该值，且不会自动启动或重启 tng

#### Scenario: 缓存缺少或非法 RVS 地址时回落默认

- **WHEN** 设置缓存缺失或 `rvsUrl` 不是非空字符串，或格式不是合法 URL
- **THEN** RVS 地址恢复为默认值 `https://rvs.cloud.misuan.com`

### Requirement: 原始 JSON 高级视图

系统须（SHALL）在“可信网关配置”子分区的“原始 JSON”选项卡中提供与结构化表单双向同步的原始 JSON 视图，并提供“导入 JSON”与“导出 JSON”按钮。锁定开启时，原始 JSON 输入区域、“应用回填表单”与“导入 JSON”须（SHALL）不可交互，“导出 JSON”须（SHALL）保持可交互。序列化结果不含 `control_interface.restful`、`add_egress`、`client_rvs_url`，当前唯一 ingress 必含锁定 OHTTP 配置；回填时 RA 开启条目的自定义 `verify` 被忽略并重置为默认值。说明文案与按钮名称须与实际行为一致。未应用的 JSON 草稿在切换选项卡时保留，且不进入设置缓存。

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
- **THEN** 原始 JSON 输入区域、“应用回填表单”操作与“导入 JSON”按钮不可交互，“导出 JSON”按钮保持可交互；关闭锁定后恢复可编辑

#### Scenario: 原始 JSON 说明文案准确

- **WHEN** 用户查看“原始 JSON”选项卡的说明文案
- **THEN** 文案说明自定义 `verify` 字段会被丢弃并重置为默认值，按钮名称与文案中的操作名称一致

#### Scenario: 切换选项卡保留未应用草稿

- **WHEN** 用户在原始 JSON 中修改文本但未点击应用，随后切到“结构化”再切回“原始 JSON”
- **THEN** 原始 JSON 编辑区仍保留用户未应用的草稿文本

### Requirement: JSON 配置导入导出

系统须（SHALL）通过原生文件对话框支持导入与导出 TNG 配置 JSON，入口位于“原始 JSON”选项卡内。导入/导出内容只含 TNG 配置：不含 `control_interface.restful`、`add_egress`、`client_rvs_url`。导入须（SHALL）丢弃 `add_egress` 与 ingress 自定义 `ohttp`，仅认 `mapping`/`http_proxy` 形态并只保留第一条 ingress，多余条目丢弃并提示；RA 开启条目的自定义 `verify.model` / `verify.as_provider` 重置为默认值；文件含 `client_rvs_url` 时忽略并提示，参考值服务地址保持不变。“导出 JSON”按钮须（SHALL）不受锁定影响；锁定开启时“导入 JSON”按钮须（SHALL）不可交互，且 SHALL NOT 通过导入改写当前配置。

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
- **THEN** “导出 JSON”按钮仍可交互，“导入 JSON”按钮不可交互

#### Scenario: 锁定开启时禁止导入

- **WHEN** 可信服务配置锁定开启
- **THEN** 导入处理函数被调用时也不执行导入、不改变当前配置

### Requirement: 设置页可信服务配置锁定

系统须（SHALL）在设置页“可信服务配置”外层分区的标题行提供锁定 toggle。锁定 toggle 默认须（SHALL）为开启状态。锁定开启时，两个子分区内所有编辑控件须（SHALL）不可交互，包括远程证明开关、可信网关的远端类型选择、远端字段、本机绑定、端口输入、参考值服务的域名与端口输入、RVS API Key 以及原始 JSON 编辑。锁定关闭时，上述控件须（SHALL）恢复可交互。锁定开启时，系统须（SHALL）在分区内提供可见说明，告知当前配置已锁定及关闭锁定后才能编辑。锁定 toggle 本身与“导出 JSON”按钮不因锁定而不可交互；“导入 JSON”按钮在锁定开启时须（SHALL）不可交互。该状态仅影响配置控件，不影响概览状态卡、报告导出或 tng 进程管理。

#### Scenario: 默认锁定开启

- **WHEN** 用户打开设置页
- **THEN** “可信服务配置”标题行的锁定 toggle 默认开启

#### Scenario: 锁定生效

- **WHEN** 锁定开启
- **THEN** 两个子分区内的远程证明开关、远端类型选择、远端字段、本机绑定、端口输入、参考值服务域名与端口输入、RVS API Key 与原始 JSON 编辑均不可交互

#### Scenario: 锁定状态有可见说明

- **WHEN** 锁定开启且用户查看“可信服务配置”分区
- **THEN** 分区内显示可见说明，指出配置已锁定且需关闭锁定才能编辑

#### Scenario: 解锁恢复可编辑

- **WHEN** 用户关闭锁定
- **THEN** 上述配置控件恢复可交互

#### Scenario: 不影响导入导出与报告导出

- **WHEN** 锁定开启
- **THEN** “导出 JSON”按钮与远端证明卡右侧图标-only 导出动作仍可正常使用，“导入 JSON”按钮不可交互

#### Scenario: 锁定状态不写入 TNG JSON

- **WHEN** 用户切换锁定状态并导出配置
- **THEN** 导出的 TNG 配置 JSON 不包含锁定状态字段
