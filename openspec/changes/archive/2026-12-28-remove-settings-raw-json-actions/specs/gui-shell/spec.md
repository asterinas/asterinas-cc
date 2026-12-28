# Spec Delta

## MODIFIED Requirements

### Requirement: 带配置编辑器与启动控制的 GUI 窗口

系统须（SHALL）渲染带左侧导航栏、含“概览”“密态推理调试”“远程证明报告”“调用日志”“证书管理”“设置”六视图的桌面 GUI 窗口；配置编辑控件位于“设置”视图，启动/停止控件位于“概览”视图；“设置”视图不含启动/停止控件。

#### Scenario: 用户编写配置并启动 tng

- **WHEN** 用户在“设置”视图编辑 TNG 配置后，通过“概览”视图点击启动 OR 在“设置”视图离开时触发自动保存并重启
- **THEN** 系统将该配置写入文件并以该配置文件拉起 `tng launch`

#### Scenario: 重启时先终止既有进程

- **WHEN** GUI 启动的 tng 进程已在运行 AND 用户触发新启动/重启（概览启动按钮 或 设置页 dirty 时自动重启）
- **THEN** 系统在以新配置拉起新进程之前先终止既有 tng 子进程

#### Scenario: 六视图导航切换

- **WHEN** 用户点击导航的“概览”/“密态推理调试”/“远程证明报告”/“调用日志”/“证书管理”/“设置”
- **THEN** 右侧视图区切换为对应视图

#### Scenario: 启停控件位于概览

- **WHEN** 用户在概览视图操作启动/停止
- **THEN** 点击启动 = 以当前 TNG 配置写盘并拉起 `tng launch`；点击停止 = 终止 GUI 拉起的 tng 子进程

#### Scenario: 设置视图不含启停控件

- **WHEN** 用户处于设置视图
- **THEN** 该视图不显示启动/重启按钮，仅显示配置编辑控件 + 只读原始 JSON + 密态推理 API Key 输入框（模型名 `model` 不在“设置”视图配置，已移至“密态推理”视图的请求面板内编辑）

#### Scenario: 离开设置时按需自动重启

- **WHEN** 用户修改 TNG 配置后从设置视图切换到其他视图 AND tng 正在运行
- **THEN** 系统在切走前写盘并自动重启 tng（kill 旧 + spawn 新）

### Requirement: 设置页跨会话缓存

系统须（SHALL）在三个时机把设置页的已提交状态 flush 到本机应用数据目录内独立的设置缓存文件：用户离开“设置”视图时、主窗口失去焦点时、正常应用关闭流程完成前。缓存内容限定为当前结构化配置模型序列化出的用户侧 TNG 配置、RVS 地址、RVS API Key、设置页 apiKey 与本规格定义的缓存盐配置（盐模式、定时刷新参数、定量刷新参数）；系统绝不（MUST NOT）缓存 `model`、`control_interface.restful` 注入端口、tng 内部监听端口或其他推理 prompt。系统不得（MUST NOT）把该独立缓存文件用作 `tng-runtime.json`，也不得将 tng 内部注入值写入该缓存。

GUI 启动时系统须（SHALL）在渲染设置状态前读取该缓存，并仅恢复通过设置缓存校验的字段：TNG 配置须能按用户侧配置语义回填，且用户可编辑端口保持有效；apiKey 与 RVS API Key 须为字符串；缓存盐配置须为受支持模式且刷新参数为有效正整数，缺失或非法时回落默认值。若校验失败、缓存缺失、schema 不支持、文件损坏或字段不合法，对应字段使用默认模板或空值，GUI 不得（MUST NOT）因此无法启动。恢复缓存只初始化设置状态，绝不（MUST NOT）自动启动 tng、自动重启 tng 或改写控制端口。

#### Scenario: 离开设置页即落盘

- **WHEN** 用户编辑结构化设置或 RVS API Key 后切出设置视图
- **THEN** 系统在切出前把当前 TNG 配置模型序列化结果、RVS 地址、RVS API Key、apiKey 与缓存盐配置写入独立设置缓存文件

#### Scenario: 窗口失焦即落盘

- **WHEN** 用户在设置视图修改设置后主窗口失去焦点（例如切到其他应用）
- **THEN** 系统写入设置缓存文件，且不在原生文件对话框打开期间触发这次写入与随后的 tng 重启

#### Scenario: 关闭前 flush 已提交设置

- **WHEN** 用户编辑结构化设置或 API Key 后通过正常关闭流程退出应用
- **THEN** 系统在应用关闭完成前把当前 TNG 配置模型序列化结果、RVS 地址、RVS API Key、apiKey 与缓存盐配置写入独立设置缓存文件

#### Scenario: 原始 JSON 草稿不进入缓存

- **WHEN** 用户查看原始 JSON 后退出应用
- **THEN** 原始 JSON 为只读展示且不产生草稿，设置缓存仅保存已提交的结构化设置；下次启动按已提交的 TNG 配置模型或默认模板恢复

#### Scenario: 重启后恢复设置

- **WHEN** GUI 正常关闭前成功 flush AND 用户重新打开 GUI AND 缓存 schema 与内容均有效
- **THEN** 设置视图恢复关闭前的 TNG 配置（含 `client_outward`、ingress、no_ra/verify 状态）、RVS 地址、RVS API Key 与 API Key，且 tng 不会被自动拉起

#### Scenario: 不合理配置不恢复

- **WHEN** 设置缓存中的 TNG 配置无法回填、缺必需端口、端口非法、字段类型不匹配，或缓存文件损坏/schema 不支持
- **THEN** 该 TNG 配置不恢复，设置视图使用内置默认模板；界面仍可正常打开和编辑

#### Scenario: 非法 API Key 不恢复

- **WHEN** 设置缓存中的 apiKey 或 RVS API Key 非字符串
- **THEN** 系统不恢复该字段（回落为空），其余有效设置仍可恢复

#### Scenario: 关闭流程失败可感知但不阻塞既有控制流

- **WHEN** 应用关闭中设置缓存 flush 因文件系统错误失败
- **THEN** 系统记录可诊断的失败信息并继续既有关闭流程；下次启动按无有效缓存处理

### Requirement: 单一 ingress 与默认远端配置

系统须（SHALL）只允许配置一条 ingress。设置页不得（MUST NOT）展示 `add_ingress` 层级或多 ingress 列表，也不得（MUST NOT）提供新增 ingress 操作。恢复设置缓存时，系统须（SHALL）仅保留第一条 ingress；若不存在可识别的 `mapping` / `http_proxy` 条目，系统须（SHALL）回退到默认单 ingress 配置。序列化结果仍须（SHALL）使用 TNG 兼容的 `add_ingress` 数组，且仅含一个元素。默认远端类型须（SHALL）为“域名代理”，默认域名为 `https://inference.cloud.misuan.com`，默认远端端口为 `443`。参考值服务地址默认值须（SHALL）为 `https://rvs.cloud.misuan.com`，且仅在缺少有效缓存值时使用，不得（MUST NOT）覆盖用户显式配置。

#### Scenario: 仅保留一条 ingress

- **WHEN** 设置缓存中存在多条 ingress
- **THEN** 系统仅保留第一条 ingress，并在 UI 上仍只呈现一条配置

#### Scenario: 无可识别 ingress 时回退默认

- **WHEN** 设置缓存中没有可识别的 `mapping` / `http_proxy` ingress
- **THEN** 系统回退到默认单 ingress 配置，并选中“域名代理”，默认域名与端口按默认值填充

#### Scenario: 序列化仍为数组

- **WHEN** 系统序列化当前配置
- **THEN** 生成的 JSON 中 `add_ingress` 为数组且仅含一个元素，保持 TNG wire format 兼容

#### Scenario: RVS 默认值不覆盖用户配置

- **WHEN** 有效设置缓存中已有 RVS 地址
- **THEN** RVS 地址使用该显式值，不使用默认 `https://rvs.cloud.misuan.com`

### Requirement: 设置页可信服务配置锁定

系统须（SHALL）在设置页“可信服务配置”外层分区的标题行提供锁定 toggle。锁定 toggle 默认须（SHALL）为开启状态。锁定开启时，两个子分区内所有编辑控件须（SHALL）不可交互，包括远程证明开关、可信网关的远端类型选择、远端字段、本机绑定、端口输入、参考值服务的域名与端口输入与 RVS API Key。锁定关闭时，上述控件须（SHALL）恢复可交互。锁定开启时，系统须（SHALL）在分区内提供可见说明，告知当前配置已锁定及关闭锁定后才能编辑。锁定 toggle 本身不因锁定而不可交互。该状态仅影响配置控件，不影响概览状态卡、报告导出或 tng 进程管理。

#### Scenario: 默认锁定开启

- **WHEN** 用户打开设置页
- **THEN** “可信服务配置”标题行的锁定 toggle 默认开启

#### Scenario: 锁定生效

- **WHEN** 锁定开启
- **THEN** 两个子分区内的远程证明开关、远端类型选择、远端字段、本机绑定、端口输入、参考值服务域名与端口输入与 RVS API Key 均不可交互

#### Scenario: 锁定状态有可见说明

- **WHEN** 锁定开启且用户查看“可信服务配置”分区
- **THEN** 分区内显示可见说明，指出配置已锁定且需关闭锁定才能编辑

#### Scenario: 解锁恢复可编辑

- **WHEN** 用户关闭锁定
- **THEN** 上述配置控件恢复可交互

#### Scenario: 不影响导入导出与报告导出

- **WHEN** 锁定开启
- **THEN** 远端证明卡右侧图标-only 导出动作仍可正常使用，设置页不提供导入导出按钮

#### Scenario: 锁定状态不写入 TNG JSON

- **WHEN** 用户切换锁定状态并查看原始 JSON
- **THEN** 展示的 TNG 配置 JSON 不包含锁定状态字段

## ADDED Requirements

### Requirement: 原始 JSON 只读视图

系统须（SHALL）在“可信网关配置”子分区的“原始 JSON”选项卡中以只读文本区域展示当前配置序列化结果，供查看与复制。该文本区域须（SHALL）不可编辑，但须（SHALL）允许用户选中并复制文本，不得（MUST NOT）使用禁用态阻断选中。该视图须（SHALL）随结构化表单变化同步更新；切换选项卡或表单变更后重新序列化当前配置。该视图的序列化结果不含 `control_interface.restful`、不含 `add_egress`、不含 `client_rvs_url`，且当前唯一 ingress 必含锁定 OHTTP 配置。该选项卡不得（MUST NOT）提供“导入 JSON”“导出 JSON”“应用回填表单”按钮，也不得（MUST NOT）展示编辑、回填或导入导出的说明文案。

#### Scenario: 表单到 JSON 同步

- **WHEN** 用户在结构化控件中编辑
- **THEN** 原始 JSON 视图反映其序列化结果：结果不含 `control_interface.restful`、不含 `add_egress`、不含 `client_rvs_url`，当前唯一 ingress 含锁定的 `ohttp.path_rewrites` 和 credential 请求头白名单

#### Scenario: 原始 JSON 只读且可选中复制

- **WHEN** 用户查看“原始 JSON”选项卡的文本区域
- **THEN** 文本区域为只读且未禁用，用户可以选中并复制其中的 JSON 文本，输入不会改写配置

#### Scenario: 不提供导入导出与回填入口

- **WHEN** 用户查看“原始 JSON”选项卡
- **THEN** 选项卡内不存在“导入 JSON”“导出 JSON”“应用回填表单”按钮，也不存在说明编辑、回填或导入导出的文案

#### Scenario: 锁定时仍可查看复制

- **WHEN** 可信服务配置锁定开启
- **THEN** 原始 JSON 文本区域仍可查看、选中和复制，且保持只读

## REMOVED Requirements

### Requirement: 原始 JSON 高级视图

**Reason**: 设置页原始 JSON 不再承担编辑、回填和导入导出职责，改为只读展示与复制。

**Migration**: 使用设置页「结构化」表单编辑配置；原始 JSON 仅用于查看和复制当前序列化结果，见新增的「原始 JSON 只读视图」需求。

### Requirement: JSON 配置导入导出

**Reason**: 设置页不再提供 JSON 导入/导出入口，TNG 配置仅通过结构化表单与设置缓存维护。

**Migration**: 需要修改 TNG 配置时使用设置页「结构化」表单；配置持久化由设置缓存自动完成。后端文件对话框与导入导出命令保留，不再从设置页触发。

### Requirement: 导入与回填 JSON 保留用户当前 RVS 地址

**Reason**: 导入 JSON 与应用原始 JSON 回填入口已从设置页移除，不再存在会通过 JSON 改写配置模型并影响 RVS 地址的路径。

**Migration**: 参考值服务地址统一在「参考值服务配置」子分区编辑并随设置缓存持久化。
