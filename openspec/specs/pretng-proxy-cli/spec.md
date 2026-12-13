# pretng-proxy-cli Specification

## Purpose

在没有 GUI 与 webview 的环境中提供客户端 pre-TNG 反向代理能力：按 `body.model` 注入模型 path、按需向请求体注入 `cache_salt`，并把请求转发给调用方指定的上游。

## Requirements
### Requirement: 独立反代二进制入口

系统须（SHALL）提供名为 `cinfer-proxy` 的独立可执行入口，在不启动 GUI、不加载 webview、不依赖桌面环境的条件下提供 pre-TNG 反代能力。该入口启动后须（SHALL）立即在指定对外端点监听并保持运行，且不得（MUST NOT）要求存在 Tauri 运行时、GUI 数据目录或 GUI 配置文件。

#### Scenario: 无头环境启动

- **WHEN** 在无桌面环境的 Linux 容器中以完整的必需参数启动 `cinfer-proxy`
- **THEN** 进程保持运行，并在 `--listen` 指定端点接受连接

#### Scenario: GUI 未运行

- **WHEN** GUI 进程从未启动
- **THEN** `cinfer-proxy` 仍按参数提供反代，功能不因 GUI 缺席而缺失

### Requirement: 独立发布产物

`cinfer-proxy` 须（SHALL）作为独立产物发布，不随 GUI 安装包分发。发布产物须（SHALL）覆盖与 GUI 相同的平台目标（Windows x86_64、Linux x86_64、Linux aarch64、macOS aarch64），并以可执行文件加归档的形式提供。

#### Scenario: 下载即可运行

- **WHEN** 用户下载对应平台的发布归档、解压后执行 `cinfer-proxy --help`
- **THEN** 无需安装 GUI 或额外运行库即可获得用法输出

#### Scenario: GUI 安装包不含该二进制

- **WHEN** 检查任一 GUI 安装包的内容
- **THEN** 其中不包含 `cinfer-proxy` 可执行文件

### Requirement: 启动参数契约

系统须（SHALL）要求 `--listen <host:port>`、`--upstream <host:port>`、`--remote-host <host[:port]>` 三个参数。任一缺失或无法解析时，须（SHALL）以非零退出码终止，并在 stderr 给出指明参数名的错误，不得（MUST NOT）在参数不全时开始监听。`--listen` 的 host 仅接受 `127.0.0.1` 与 `0.0.0.0`。

#### Scenario: 缺少必需参数

- **WHEN** 只提供 `--listen` 与 `--upstream` 而缺少 `--remote-host`
- **THEN** 进程以非零退出码终止，stderr 指明缺少 `--remote-host`，且全程未监听任何端口

#### Scenario: 非法对外绑定 host

- **WHEN** `--listen 192.168.1.5:8080`
- **THEN** 进程拒绝启动并给出明确错误，不监听该地址

#### Scenario: 参数完整时开始服务

- **WHEN** 三个必需参数齐全且可解析
- **THEN** 进程在 `--listen` 端点监听，并把请求转发到 `--upstream`

### Requirement: 模型 path 注入与 GUI 入口同源

对 `POST /v1/chat/completions`、`POST /v1/messages`、`POST /v1/responses`，`cinfer-proxy` 须（SHALL）读取请求体顶层字符串 `model`，把该确切字符串编码为单一 path segment，并把请求路径改写为 `/models/{encoded-model-segment}{original-path}`；query、method 与凭据头须（SHALL）保留。该行为须（SHALL）与 GUI 入口一致，两者不得（MUST NOT）出现语义差异。

#### Scenario: OpenAI 端点注入模型路径

- **WHEN** 客户端 `POST /v1/chat/completions` 携带 JSON body `{"model":"provider/model"}` 与 `Authorization`
- **THEN** 上游收到路径 `/models/provider%2Fmodel/v1/chat/completions`，且 `Authorization` 原样保留

#### Scenario: 保留 query

- **WHEN** 客户端请求 `/v1/messages?trace=1` 且 `body.model` 为 `model-a`
- **THEN** 上游收到 `/models/model-a/v1/messages?trace=1`

#### Scenario: 非法 model 阻断

- **WHEN** 三类端点之一的 body 缺失 `model`、`model` 不是字符串、为空字符串，或 body 不是 JSON object
- **THEN** 返回 HTTP 400，且不建立到上游的连接

#### Scenario: 超大请求阻断

- **WHEN** 三类端点之一的请求体超过 10 MiB
- **THEN** 返回 HTTP 413，且不建立到上游的连接

#### Scenario: 非模型端点不改写

- **WHEN** 请求路径不是三类模型推理端点之一
- **THEN** 路径不做模型前缀改写，请求按通用反代规则转发

### Requirement: 默认不介入请求体

未提供任何盐参数时，`cinfer-proxy` 须（SHALL）完全不介入请求体：不得（MUST NOT）读取、新增或改写顶层 `cache_salt`，body 字节须（SHALL）原样转发。

#### Scenario: 无盐参数时 body 不变

- **WHEN** 未提供任何盐参数，且客户端请求体包含或不包含顶层 `cache_salt`
- **THEN** 上游收到的 body 字节与客户端发送的完全一致

### Requirement: 显式盐参数启用加盐

提供 `--cache-salt <value>` 时须（SHALL）进入添加模式：仅当请求体缺少顶层 `cache_salt` 时按最小侵入写入该值，已有值原样保留。提供 `--cache-salt-mode overwrite` 时须（SHALL）把已有值替换为该盐。盐只进入请求体，不得（MUST NOT）出现在任何请求头。

#### Scenario: 添加模式补齐缺失的盐

- **WHEN** 提供 `--cache-salt s1`，请求体为 `{"model":"m","messages":[]}`
- **THEN** 上游收到的 body 含 `cache_salt:"s1"`，其余字节与客户端发送的一致

#### Scenario: 添加模式保留已有盐

- **WHEN** 提供 `--cache-salt s1`，请求体已含 `cache_salt:"client"`
- **THEN** 上游收到的 body 保持 `cache_salt:"client"` 不变

#### Scenario: 覆盖模式替换已有盐

- **WHEN** 提供 `--cache-salt s1 --cache-salt-mode overwrite`，请求体已含 `cache_salt:"client"`
- **THEN** 上游收到的 body 中该字段值为 `s1`，其余字节不变

#### Scenario: 盐不进入请求头

- **WHEN** 任一带盐模式下的请求被转发
- **THEN** 上游收到的请求头中不存在 `cache_salt` 字段

### Requirement: 周期随机盐

提供 `--cache-salt-random [分钟]` 时，`cinfer-proxy` 须（SHALL）在进程内生成随机盐并按给定周期轮换（未给周期时缺省 30 分钟）。盐只存在于进程内存，不得（MUST NOT）写入磁盘、进程日志或任何对外输出。

#### Scenario: 周期到达后换新盐

- **WHEN** 以 `--cache-salt-random 1` 启动，并持续发送推理请求超过 1 分钟
- **THEN** 周期到达后的请求携带新的随机盐，之前的请求携带旧盐

#### Scenario: 盐不落盘

- **WHEN** `cinfer-proxy` 运行并处理过请求后退出
- **THEN** 磁盘上不存在任何包含当前盐值的文件，进程输出中也不出现该盐值

### Requirement: 上游转发与流式回传

`cinfer-proxy` 须（SHALL）把改写后的请求转发到 `--upstream` 指定的地址，用 `--remote-host` 的值作为 `Host` 头，剥离 hop-by-hop 头，并把上游响应按字节到达顺序流式回传给客户端，不得（MUST NOT）缓冲完整响应后再返回。

#### Scenario: SSE 响应逐块到达

- **WHEN** 上游以 `text/event-stream` 分多块发送响应
- **THEN** 客户端在响应结束前即可逐块收到数据，而非等到上游关闭后才一次性收到

#### Scenario: Host 头取 remote-host

- **WHEN** 以 `--remote-host 10.0.0.1:30090` 启动并转发请求
- **THEN** 上游收到的 `Host` 头为 `10.0.0.1:30090`，而不是 `127.0.0.1:<upstream 端口>`

#### Scenario: 上游不可达

- **WHEN** `--upstream` 指定的地址没有进程监听
- **THEN** 客户端收到失败响应，且 `cinfer-proxy` 不尝试拉起任何上游进程

### Requirement: 不接管 tng 生命周期

`cinfer-proxy` 绝不（MUST NOT）启动、重启、停止或监控 tng 进程，也不读取或写入 tng 配置文件。上游不可达时须（SHALL）向客户端返回失败响应，不得（MUST NOT）代为拉起上游或改写上游配置。

#### Scenario: 上游缺失时不代管

- **WHEN** 启动 `cinfer-proxy` 时上游尚未运行
- **THEN** 进程本身正常运行，请求返回失败响应，且进程内不存在任何 tng 子进程

#### Scenario: 不写配置文件

- **WHEN** `cinfer-proxy` 启动、处理请求并退出
- **THEN** 全程未创建或修改任何配置文件

### Requirement: 不记录调用日志

`cinfer-proxy` 须（SHALL）不记录调用日志：不创建日志数据库或任何请求元数据文件，也不向 stdout/stderr 输出单次请求的模型名、凭据或响应统计。该行为是编译期决定——调用日志代码不参与构建，不存在运行时开关。

#### Scenario: 不创建日志文件

- **WHEN** 启动 `cinfer-proxy`、处理多次推理请求后退出
- **THEN** 工作目录与数据目录下均不存在 sqlite 或等价的调用日志文件

#### Scenario: 进程输出不含请求元数据

- **WHEN** 转发一次携带 `model` 与 `Authorization` 的请求
- **THEN** 进程输出中不出现该模型名与该凭据内容

### Requirement: 不代理模型发现

`cinfer-proxy` 须（SHALL）不代理模型发现：模型清单由调用方绕过本进程、直接向 envoy-capi（capi origin）请求获得。对精确 `GET /v1/models`，本进程须（SHALL）返回明确的失败响应，不得（MUST NOT）返回空模型清单，也不得（MUST NOT）转发到上游。绕过本进程只适用于模型发现，推理请求仍须（SHALL）经本进程转发。

#### Scenario: 模型发现返回明确失败

- **WHEN** 客户端请求 `GET /v1/models`
- **THEN** 返回明确的失败响应，而不是 `{"data":[]}` 形式的空清单

#### Scenario: 模型发现不进上游

- **WHEN** 客户端请求 `GET /v1/models`
- **THEN** 上游未收到该请求

#### Scenario: 推理请求仍经本进程

- **WHEN** 调用方已通过直连 capi 取得模型清单，随后发起 `POST /v1/chat/completions`
- **THEN** 该推理请求仍经 `cinfer-proxy` 注入模型 path 后转发，不因模型发现绕过而直连上游

### Requirement: 信号驱动优雅退出

收到 SIGINT 或 SIGTERM 时，`cinfer-proxy` 须（SHALL）停止接受新连接、结束在途连接，并以退出码 0 终止。

#### Scenario: SIGTERM 正常退出

- **WHEN** 运行中的 `cinfer-proxy` 收到 SIGTERM
- **THEN** 进程在有限时间内退出，退出码为 0

#### Scenario: 退出后释放端口

- **WHEN** `cinfer-proxy` 因信号退出
- **THEN** `--listen` 指定的端口不再被占用，可被再次绑定

### Requirement: 非发现、非推理请求本地拒绝

`cinfer-proxy` 的路由集合须（SHALL）是封闭的，只包含两类请求：精确 `GET /v1/models`（按本规格既有要求返回明确的发现失败响应，不转发）与 `POST /v1/chat/completions`、`POST /v1/messages`、`POST /v1/responses` 三类推理端点（注入模型 path 后转发到 `--upstream`）。

对不匹配这两类的任何 method/path 组合（例如 `POST /v1/models`、`GET /v1/models/{id}`、`GET /health` 或其它任意路径），`cinfer-proxy` 须（SHALL）在本地直接以 403 拒绝，绝不（MUST NOT）建立到 `--upstream` 的连接。该拒绝不读取、不改写请求体，也不产生调用日志或单次请求元数据。

#### Scenario: 未知路径本地拒绝

- **WHEN** 客户端请求 `GET /health`
- **THEN** `cinfer-proxy` 在本地返回 403，且不与 `--upstream` 建立连接

#### Scenario: 发现端点方法不匹配也拒绝

- **WHEN** 客户端以 `POST /v1/models` 请求
- **THEN** `cinfer-proxy` 在本地返回 403，而不是转发给上游

#### Scenario: 推理端点仍正常转发

- **WHEN** 客户端以 `POST /v1/chat/completions` 请求，body 顶层 `model` 为非空字符串
- **THEN** `cinfer-proxy` 注入模型 path 后转发到 `--upstream`，行为与本规格既有要求一致
