## ADDED Requirements

### Requirement: 模型发现不依赖 TNG 运行状态

系统须（SHALL）由 客户端 自身按当前 ingress 结构派生 capi origin，直接向该 origin 的精确 `GET /v1/models` 发起模型发现请求，不经过本机反代，也不要求 tng 处于运行状态。origin 派生规则与反代直连分支一致：`mapping` 形态取首条规则远端 `host:port` 构成 HTTP origin；`http_proxy` 形态按 `ohttp.tls` 与 `dst_filters[0].domain[:port]` 构成 HTTP/HTTPS origin。

该发现请求须（SHALL）沿用当前入口的信任语义：绑定入口 CA 时只信任该 CA；未绑定时使用平台默认根。发现请求绝不（MUST NOT）携带推理 API Key、`Authorization` 或 `x-api-key` 业务凭证——推理凭证只用于推理请求，不进模型发现链路。

清单为空或请求失败时，系统须（SHALL）在保持页面可用的前提下按固定间隔自动重试，重试不得（MUST NOT）重复弹出错误提示、不得（MUST NOT）把状态切回加载态。页面从缓存中重新激活、或当前 ingress 配置发生变化时，系统须（SHALL）各补一次发现请求。重试只在清单为空或失败时进行；已取得非空清单后不得（MUST NOT）继续轮询。

当前配置尚无可派生 origin 的入口时，系统须（SHALL）把发现状态置为失败并保持无选项，不得（MUST NOT）把它当作空清单，也不得（MUST NOT）在首次尝试时弹出错误提示。

#### Scenario: tng 未运行时仍取得清单

- **WHEN** tng 处于关停状态，用户进入密态推理视图
- **THEN** 系统直接向当前 ingress 派生的 capi origin 请求 `GET /v1/models`，并据响应填充模型清单；本机反代端口未被使用

#### Scenario: 空清单在远端就绪后自动恢复

- **WHEN** 一次发现返回空清单，随后远端模型变为可用
- **THEN** 系统在下一次重试间隔到达后自动重新请求，取得非空清单并填充选项，期间不弹出错误提示

#### Scenario: 失败重试不刷屏

- **WHEN** 发现请求连续失败
- **THEN** 系统只在首次尝试时提示一次错误，后续后台重试不再重复提示

#### Scenario: 入口配置变化后补取

- **WHEN** 用户修改当前 ingress 并提交
- **THEN** 系统按新入口重新发起一次发现请求，并用新结果替换清单

#### Scenario: 入口不可用不伪装成空清单

- **WHEN** 当前配置无法派生 capi origin
- **THEN** 发现状态为失败、无可选模型，且首次尝试不弹出错误提示

## MODIFIED Requirements

### Requirement: 客户端 反向代理作为 pre-TNG path 注入代理

系统须（SHALL）在 tng 运行期间由 客户端 自身运行常驻 HTTP 反向代理作为推理对外入口。反代随 tng 启动/停止而启/停，并把推理请求转发到 tng 内部 ingress 本地监听，按本规格记录的 client-side pre-TNG path 注入行为执行模型 path 注入；客户端 不另设模型注册或授权语义，客户端 不定义、不判定、不重写远端授权或路由，实际行为由 TNG / 下游服务侧决定；响应回传给客户端。系统绝不（MUST NOT）把 tng ingress 本地监听端口直接暴露给外部客户端，也绝不（MUST NOT）链接任何 tng crate。

客户端 反代当前支持的模型 path 注入端点为 `POST /v1/chat/completions`、`POST /v1/messages` 与 `POST /v1/responses` 三类。对这三类端点，反代须（SHALL）将 body 按 UTF-8 JSON object 解析，读取顶层字符串 `model`，把该确切字符串做单一路径 segment percent-encoding，并把 path 改写为 `/models/{encoded-model-segment}{original-path}`。反代不得对 `body.model` 执行 trim、大小写转换或其他本地格式化。除“反代向推理端点注入 cache_salt”定义的顶层 `cache_salt` 注入外，请求 body 字节、query、method 以及 `Authorization`、`x-api-key`、`Content-Type` 须保留；加盐只新增该字段，不改动 body 其余字节、字段顺序、空白与转义。三者在 客户端 边界内都按无状态、自包含请求处理——反代不引入本地会话或后台任务，多轮上下文由调用方在请求体中完整携带。反代须（SHALL）在 `model` 缺失、不是字符串、为空字符串、或 body 不是合法 UTF-8 JSON object 时返回 400；超过 10 MiB 返回 413；以上失败均不得转发 TNG。

对精确的 `GET /v1/models`，反代须（SHALL）作为模型发现例外直接发往按当前 ingress 结构派生的 capi origin——`mapping` 形态从首条规则远端 host:port 派生 HTTP origin，`http_proxy` 形态按 `ohttp.tls` 与 `dst_filters[0].domain[:port]` 派生 HTTP/HTTPS origin——不建立到 tng 内部 ingress 本地监听的连接，也不走 OHTTP/path-model 链路。该直连分支是 客户端 的本地模型发现例外，不是模型授权链路：反代须（SHALL）保留原始 `/v1/models` path 与 query，不做模型 path 注入，不生成、读取或使用 `x-model`，并把 capi 响应返回给客户端。该直连分支的本地请求头规则是确定的：本地剔除 hop-by-hop 头、`host`、`content-length` 与 `x-model`；若请求中已有 `Authorization` 或 `x-api-key`，按原样透传到 capi origin。客户端 不新增业务凭证，不校验业务凭证语义，也不剥离业务凭证；透传凭证头不表示 客户端 参与授权，剥离或校验授权凭证由服务端授权边界处理，不属 客户端 职责。客户端 不把凭证头用于模型授权。发现请求不属于模型授权链路；客户端 不得据此声明远端模型健康、可用性或授权能力。若无法从当前 ingress 得出有效 capi origin，或 capi 连接失败，反代须（SHALL）返回明确的模型发现失败响应，绝不（MUST NOT）静默改经 tng 转发。

反代绝不（MUST NOT）将 `x-model` 用作模型身份；客户端携带的 `x-model` 不得影响 path 注入结果。反代的路由集合是封闭的，只包含上述两类：精确 `GET /v1/models` 与三类推理端点。对不匹配这两类的任何 method/path 组合（包括 `POST /v1/models`、`GET /v1/models/{id}` 以及其它任意路径），反代须（SHALL）在本地直接以 403 拒绝，绝不（MUST NOT）建立到 tng 内部 ingress 的连接，也绝不（MUST NOT）转发到 capi origin。

#### Scenario: 反代随 tng 生命周期启停

- **WHEN** 用户启动或停止 tng
- **THEN** 反代随之启动或停止，并仅在运行期间监听对外绑定端点

#### Scenario: OpenAI 请求注入模型路径

- **WHEN** 反代收到 `POST /v1/chat/completions`，body 顶层 `model` 为非空字符串
- **THEN** 反代把 path 改写为 `/models/{encoded-model}/v1/chat/completions` 后转发给 tng 内部 ingress

#### Scenario: Anthropic 请求注入模型路径

- **WHEN** 反代收到 `POST /v1/messages`，body 顶层 `model` 为非空字符串
- **THEN** 反代把 path 改写为 `/models/{encoded-model}/v1/messages` 后转发给 tng 内部 ingress

#### Scenario: responses 请求注入模型路径

- **WHEN** 反代收到 `POST /v1/responses`，body 顶层 `model` 为非空字符串
- **THEN** 反代把 path 改写为 `/models/{encoded-model}/v1/responses` 后转发给 tng 内部 ingress

#### Scenario: 请求 path 与 query 保持可恢复

- **WHEN** 推理请求带有 query 字符串
- **THEN** 改写后的 path 保留原 query，调用方可据响应还原原始请求形态

#### Scenario: 客户端伪造 x-model 不影响身份

- **WHEN** 请求头携带 `x-model`，与 body 顶层 `model` 不一致
- **THEN** 反代只按 body 的 `model` 改写 path，`x-model` 不参与身份判定

#### Scenario: 非法 model 阻断在 pre-TNG proxy

- **WHEN** 推理端点收到缺失 `model`、`model` 非字符串、`model` 为空串或 body 非 JSON object 的请求
- **THEN** 反代返回 400，且不转发给 tng

#### Scenario: 超大请求返回 413

- **WHEN** 请求体超过 10 MiB
- **THEN** 反代返回 413，且不转发给 tng

#### Scenario: 模型发现直接发往 capi

- **WHEN** 反代收到精确 `GET /v1/models`
- **THEN** 反代直接向当前 ingress 派生的 capi origin 发起请求，不建立到 tng 内部 ingress 的连接

#### Scenario: 模型发现直连分支按原样透传业务凭证头

- **WHEN** 发现请求携带 `Authorization` 或 `x-api-key`
- **THEN** 反代按原样透传到 capi origin，不新增、不改写、不剥离

#### Scenario: 模型发现不构成授权判定

- **WHEN** 发现请求返回 2xx 与模型清单
- **THEN** 客户端不据此声明远端模型可用性、健康或授权能力

#### Scenario: 模型发现失败不伪装成空列表

- **WHEN** 无法派生 capi origin 或 capi 连接失败
- **THEN** 反代返回明确的发现失败响应，而不是空模型清单

#### Scenario: responses 寻址接口不改写

- **WHEN** 客户端 `GET /v1/responses/resp-123`、`POST /v1/responses/resp-123/cancel` 或其他 path 前缀不精确匹配 `POST /v1/responses` 的请求
- **THEN** pre-TNG path 注入逻辑不产生模型前缀；该请求既非精确 `GET /v1/models` 也非三类推理端点，因此在本地返回 403，不转发给 tng

#### Scenario: 非模型 path 不改写

- **WHEN** 客户端请求的 path 不是 `POST /v1/chat/completions`、`POST /v1/messages`、`POST /v1/responses` 或精确 `GET /v1/models`
- **THEN** pre-TNG path 注入逻辑不产生模型前缀，direct 模型发现分支不启用，请求在本地返回 403

#### Scenario: 其他请求在本地被拒绝

- **WHEN** 反代收到既非精确 `GET /v1/models`、也非三类推理端点的请求（例如 `POST /v1/models`、`GET /v1/models/{id}` 或任意其它路径）
- **THEN** 反代在本地返回 403，且不建立到 tng 内部 ingress 的连接、不向 capi origin 转发

#### Scenario: 对外绑定 host 可切换

- **WHEN** 用户把反代对外绑定 host 切到 `0.0.0.0`
- **THEN** 反代在该网卡上监听，其余路由与注入行为不变

#### Scenario: 不直连 tng ingress 端口

- **WHEN** 外部客户端尝试直接连接 tng ingress 本地监听端口
- **THEN** 该端口不对客户端暴露，客户端只能经反代对外端点访问

### Requirement: 反代本地诊断快照与 UI 状态

系统须（SHALL）在 客户端 进程内存中为当前 per-TNG 反代维护只读诊断快照，并在“密态推理”视图展示互斥的反代状态：反代未启动时显示“未运行”；反代监听器存在时显示“运行”；上游或本地处理出现失败计数大于零时同时显示“有失败”。快照须（SHALL）至少包含固定类别计数：身份通过、身份拒绝、请求过大、模型发现成功、模型发现失败、被拒绝路由和上游失败。反代随 tng 会话重启时，诊断快照须（SHALL）重置；系统不得（MUST NOT）把该快照持久化，不得（MUST NOT）把快照发送给外部 collector。

“模型发现成功”“模型发现失败”只统计经反代到达的发现请求（即外部客户端经本机反代发起的 `GET /v1/models`）；GUI 自身的模型发现不经反代，不计入该快照。“被拒绝路由”统计被反代本地以 403 拒绝的非发现、非推理请求。

快照的类别与 UI 标签须（SHALL）为固定诊断类别，不得（MUST NOT）携带 prompt、模型输出、raw API key、raw attestation token、模型名或其他业务载荷作为诊断标签。现有模型发现状态不得因诊断快照缺失而变成“空模型清单”；这些计数是本地物理观察，不得（MUST NOT）被 UI 或文档表达为模型授权结果、远端模型健康、TNG key rotation 或跨实例 key 一致性。

#### Scenario: 未启动显示保守状态

- **WHEN** 反代未启动
- **THEN** UI 显示“未运行”，所有计数为零

#### Scenario: 身份通过累计计数

- **WHEN** 推理请求携带有效模型身份并被转发
- **THEN** 身份通过计数加一

#### Scenario: 身份失败闭合计数

- **WHEN** 推理请求因模型身份无效被本地 400 拒绝
- **THEN** 身份拒绝计数加一

#### Scenario: 超大请求不进入身份用途

- **WHEN** 支持的模型推理端点请求体超过 10 MiB 并返回 413
- **THEN** 系统增加“请求过大”计数，不增加“身份拒绝”，不转发 TNG，也不使用 body 内容作为诊断标签

#### Scenario: 模型发现分类计数

- **WHEN** 精确 `GET /v1/models` 直达 capi origin 成功或失败
- **THEN** 反代分别固定增加“模型发现成功”或“模型发现失败”计数；失败状态保持明确的模型发现失败语义，不伪装成空模型清单；发现成功也不代表远端模型健康或授权能力

#### Scenario: 展示只读本地诊断

- **WHEN** 用户查看密态推理视图
- **THEN** UI 展示当前反代状态和只读固定类别计数，且不提供把快照导入外部 collector 的操作

#### Scenario: 重启反代重置快照

- **WHEN** tng 与 客户端 反代一起重启
- **THEN** 新反代会话的本地诊断计数从零开始，旧计数不出现在新 UI 快照中

#### Scenario: 发现计数只反映经反代到达的请求

- **WHEN** GUI 自身完成一次模型发现，且没有外部客户端请求 `/v1/models`
- **THEN** 反代诊断快照的模型发现成功/失败计数保持不变

#### Scenario: 被拒绝路由计入独立计数

- **WHEN** 反代本地以 403 拒绝一个非发现、非推理请求
- **THEN** “被拒绝路由”计数加一，且身份通过、身份拒绝与上游失败计数不变
