# Spec Delta

## MODIFIED Requirements

### Requirement: 设置页离开时自动保存并自动重启 tng

系统须（SHALL）在用户从“设置”视图切换到其他视图时执行一次原子 commit：先写设置缓存，再在需要时重启 tng。dirty 判定须（SHALL）同时覆盖 TNG 配置模型序列化结果与 RVS API Key，任一变化即需要重启；tng 正在运行 THEN 终止旧进程并拉起新配置下的 tng，未在运行 THEN 不 spawn，也不产生任何配置文件。系统绝不（MUST NOT）把 tng 配置落盘为文件，也绝不（MUST NOT）把它当作跨会话持久化状态：配置只在启动 tng 时以 `--config-content` 直接传给子进程。设置视图不得（MUST NOT）提供 TNG 配置保存按钮；自动提交成功或无需提交时绝不（MUST NOT）弹出成功、提示或确认弹窗，提交失败仍必须给出明确错误提示。修改推理 apiKey 与缓存盐配置不计入 dirty（前者每请求生效，后者即时下发反代）。

#### Scenario: dirty 且 tng 在跑 → 自动重启

- **WHEN** 用户改 TNG 配置或 RVS API Key 并切出设置 AND tng 正在运行
- **THEN** 系统先写设置缓存，再 kill 旧进程 + spawn 新进程，成功后不弹保存成功提示

#### Scenario: dirty 且 tng 未在跑 → 仅写盘

- **WHEN** 用户改 TNG 配置并切出设置 AND tng 未在运行
- **THEN** 系统只写设置缓存，不 spawn tng，也不生成任何配置文件，成功后不弹保存成功提示

#### Scenario: 未 dirty → 不动

- **WHEN** 用户切出设置且 TNG 配置、RVS API Key 均未变
- **THEN** 系统不写盘、不重启，也不显示“配置未变”或保存成功提示

#### Scenario: 保存失败仍可见

- **WHEN** 用户改 TNG 配置并切出设置 AND 设置缓存写入或自动重启失败
- **THEN** 系统显示明确错误提示，不声称保存成功

#### Scenario: 不提供保存按钮

- **WHEN** 渲染设置视图的 TNG 配置区域
- **THEN** 界面不存在“保存”“保存并验证”等 TNG 配置保存按钮；该区域标题为“TNG 配置”

#### Scenario: 推理凭据改动不触发 tng 重启

- **WHEN** 用户仅改推理 apiKey 或缓存盐配置并切出设置
- **THEN** 不触发 tng 重启，但改动仍随同一次 commit 写入设置缓存

#### Scenario: RVS API Key 变化触发重启

- **WHEN** 用户仅修改 RVS API Key 并切出设置 AND tng 正在运行
- **THEN** 系统写设置缓存并重启 tng，使新 Key 在下次远程证明时生效

### Requirement: 设置页跨会话缓存

系统须（SHALL）在三个时机把设置页的已提交状态 flush 到本机应用数据目录内独立的设置缓存文件：用户离开“设置”视图时、主窗口失去焦点时、正常应用关闭流程完成前。缓存内容限定为当前结构化配置模型序列化出的用户侧 TNG 配置、RVS 地址、RVS API Key、设置页 apiKey 与本规格定义的缓存盐配置（盐模式、定时刷新参数、定量刷新参数）；系统绝不（MUST NOT）缓存未点“应用回填表单”的原始 JSON 草稿、`model`、`control_interface.restful` 注入端口、tng 内部监听端口或其他推理 prompt。系统不得（MUST NOT）把该独立缓存文件用作 `tng-runtime.json`，也不得将 tng 内部注入值写入该缓存。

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

- **WHEN** 用户在原始 JSON 视图修改文本但未点击“应用回填表单”即退出应用
- **THEN** 该未应用草稿不写入设置缓存；下次启动按已提交的 TNG 配置模型或默认模板恢复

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

### Requirement: 远程证明服务配置与 RVS 地址一致性

系统须（SHALL）在“设置”视图的 TNG 配置区域中，为远程证明提供标题为“远程证明服务配置”的配置块；当唯一 ingress 开启远程证明时，该配置块展示在 TNG 配置内容下方，并依次承载“参考值服务地址”与“RVS API Key”两个可编辑输入。两个输入的用户可见名称须（SHALL）分别为“参考值服务地址”与“RVS API Key”，且系统不得（MUST NOT）在其下方显示关于 `RATS_TEE_VERIFIER_URL`、`RVS_API_KEY` 环境变量、设置缓存或 TNG 配置 JSON 的说明文案。参考值服务地址首次启动、设置缓存缺失/损坏、schema 不支持或校验失败时须预填 `https://rvs.cloud.misuan.com`；RVS API Key 在这些情况下须为空。存在有效设置时，系统必须直接恢复用户填写值，不得覆盖为默认值。两个值都必须被视为 GUI 侧设置状态并随设置缓存跨会话保存，绝不（MUST NOT）作为字段写入 TNG 配置 JSON 或导入导出文件。

当远程证明开启并启动或重启 tng 进程时，系统必须把界面中当前提交的 RVS 地址放入 tng 子进程环境变量 `RATS_TEE_VERIFIER_URL`，并在 RVS API Key 非空时放入 `RVS_API_KEY`；注入值必须与界面中当前提交的值完全一致。若用户在 tng 运行期间修改其中任一值，离开设置或提交时须按本规格的 commit 语义重启，使新值生效。

#### Scenario: 参考值服务地址标签与说明

- **WHEN** 当前唯一 ingress 开启远程证明，且用户进入“设置”视图
- **THEN** 地址输入的用户可见标签为“参考值服务地址”
- **AND** 界面不展示关于 `RATS_TEE_VERIFIER_URL`、`RVS_API_KEY`、设置缓存或 TNG 配置 JSON 的说明文案

#### Scenario: RA 开启时显示远程证明服务配置

- **WHEN** 当前唯一 ingress 开启远程证明，且用户进入“设置”视图
- **THEN** TNG 配置内容下方展示标题“远程证明服务配置”
- **AND** 配置块内自上而下为“参考值服务地址”与“RVS API Key”两个输入

#### Scenario: RVS API Key 控件与推理 API Key 一致

- **WHEN** 渲染“RVS API Key”输入
- **THEN** 该输入为掩码输入、带前置凭据图标，禁用自动大写、自动更正与拼写检查
- **AND** TNG 配置锁定开启时该输入不可交互

#### Scenario: 首次启动预填默认 RVS 地址

- **WHEN** 应用首次启动或设置缓存缺失/无效，且有任何 ingress 开启远程证明
- **THEN** “远程证明服务配置”中的参考值服务地址预填为 `https://rvs.cloud.misuan.com`
- **AND** RVS API Key 为空

#### Scenario: 有效缓存优先恢复用户填写值

- **WHEN** 设置缓存有效且其中保存了用户修改后的参考值服务地址与 RVS API Key
- **THEN** 应用启动后“远程证明服务配置”恢复这两个缓存值，不会被默认值覆盖

#### Scenario: RVS 地址变化触发重启

- **WHEN** 用户修改参考值服务地址或 RVS API Key 并离开设置视图，且 tng 正在运行
- **THEN** 系统按 commit 语义写设置缓存并重启 tng，使新值生效

#### Scenario: 启动进程使用的地址与界面一致

- **WHEN** 用户在“远程证明服务配置”中填写或恢复参考值服务地址与 RVS API Key，并触发 tng 启动或重启
- **THEN** tng 子进程环境变量 `RATS_TEE_VERIFIER_URL` 与 `RVS_API_KEY` 的值分别与界面当前提交的对应值完全一致

#### Scenario: 不破坏 TNG runtime JSON

- **WHEN** 系统构造传给 tng 的配置内容（经 `--config-content` 传入）
- **THEN** 该内容不包含 GUI 侧 RVS 地址与 RVS API Key 字段，TNG JSON 结构与现有 `deny_unknown_fields` schema 保持兼容

#### Scenario: 关闭远程证明时不展示配置块

- **WHEN** 当前唯一 ingress 关闭远程证明
- **THEN** “设置”视图不展示“远程证明服务配置”作为当前生效的配置块，同时已保存的参考值服务地址与 RVS API Key 仍留在设置缓存中供后续 RA 开启时恢复

## ADDED Requirements

### Requirement: tng 子进程环境隔离与注入白名单

系统须（SHALL）以清空继承环境的方式启动 tng 子进程，只注入显式白名单中的环境变量：`RUST_LOG`、`RATS_TEE_VERIFIER_URL`、`RVS_API_KEY`、`TEE_USER_SDK_EVIDENCE_CA_FILE`。白名单外的父进程环境变量绝不（MUST NOT）进入 tng 子进程。`RATS_TEE_VERIFIER_URL`、`RVS_API_KEY` 与 `TEE_USER_SDK_EVIDENCE_CA_FILE` 仅在当前唯一 ingress 开启远程证明时注入；RVS API Key 为空时不得（MUST NOT）注入该变量。租户 ID 使用 tng 内置常量，GUI 不得（MUST NOT）注入 `RATS_TEE_VERIFIER_TENANT_ID`。

#### Scenario: 父进程环境不透传

- **WHEN** GUI 进程自身环境含 `RVS_API_KEY`、`RATS_TEE_VERIFIER_TENANT_ID`、`RV_CACHE_RA_KEY`、`HTTPS_PROXY` 等变量，且界面中未配置对应值
- **THEN** GUI 拉起的 tng 子进程环境中不存在这些变量

#### Scenario: RA 开启时按界面值注入

- **WHEN** 唯一 ingress 开启远程证明且用户启动 tng
- **THEN** 子进程环境只含白名单项，且 `RATS_TEE_VERIFIER_URL`、`RVS_API_KEY` 与界面提交值一致

#### Scenario: RVS API Key 为空时不注入

- **WHEN** 唯一 ingress 开启远程证明、RVS API Key 字段为空，且用户启动 tng
- **THEN** 子进程环境中不存在 `RVS_API_KEY`

#### Scenario: RA 关闭时不注入 RA 变量

- **WHEN** 唯一 ingress 关闭远程证明且用户启动 tng
- **THEN** 子进程环境中不存在 `RATS_TEE_VERIFIER_URL`、`RVS_API_KEY` 与 `TEE_USER_SDK_EVIDENCE_CA_FILE`

### Requirement: 不支持的 tng 环境变量与能力回退

系统须（SHALL）不提供 `RV_CACHE_RA_KEY`、`TEE_USER_SDK_LIB`、`ITA_API_KEY`、`RATS_TEE_VERIFIER_CA` 以及代理类环境变量（`HTTP_PROXY`、`HTTPS_PROXY`、`ALL_PROXY`、`NO_PROXY` 及其小写形式）的配置入口，也不得（MUST NOT）从父进程透传这些变量；对应的 rv-cache 模式、Intel Trust Authority 证明、经环境代理出网与外部 tee-user-sdk 库因此不受支持。当用户把参考值服务地址指向 rv-cache 端点时，系统仍按原样注入该地址，失败由 tng 的启动输出呈现，系统不得（MUST NOT）静默改写地址或回落到默认值。

#### Scenario: rv-cache 地址不被静默改写

- **WHEN** 用户在参考值服务地址中填入 rv-cache 端点地址并启动 tng
- **THEN** 系统按原样注入该地址，不注入 `RV_CACHE_RA_KEY`，启动失败信息由 tng 进程输出呈现

#### Scenario: 代理变量不透传

- **WHEN** GUI 进程环境设置了 `HTTPS_PROXY` 且用户启动 tng
- **THEN** tng 子进程环境中不存在 `HTTPS_PROXY`，界面不提供该变量的配置入口
