# Confidential-Inference-Client

Confidential-Inference-Client（密态推理客户端）是 TNG（可信网络网关）的桌面应用，提供配置编辑、启停、状态和日志查看。
与 tng **松耦合**——不链接任何 tng 代码，仅通过 (A) `tng launch` CLI、(B) 只读控制面 REST、(C) 子进程输出捕获 三条契约对接。客户端是图形操作系统上的 client-side pre-TNG 反向代理与 tng-ingress 本地包装器：它只写本地配置、启动子进程并把观测结果展示给用户，不定义服务端授权、全局模型注册或远端路由。


客户端自带本机 pre-TNG reverse proxy。对 `POST /v1/chat/completions`、`POST /v1/messages` 与 `POST /v1/responses` 三类端点，它读取请求体顶层字符串 `body.model`，把该确切模型字符串编码为单一 URI path segment 生成 `/models/{encoded-model-segment}{original-path}`，并保留 query、credential header 和原始 body 字节（唯一的 body 增量是下文的缓存盐注入）。path 生成不做本地认证或路由决策；`x-model` 不作为模型身份。例如：`{"model":"auto"}` 对应 `/models/auto/...`；`{"model":"provider/model"}` 对应 `/models/provider%2Fmodel/...`。`POST /v1/responses` 在当前边界中服务于无状态、自包含的模型请求形态：每次发送完整输入与模型身份，不引入客户端侧本地会话或后台任务；多轮上下文由调用方在请求体中自行携带。

对精确的 `GET /v1/models`，本地模型发现例外的请求头规则是确定的：本地剔除 hop-by-hop 头、`host`、`content-length` 与 `x-model`；若请求中已有 `Authorization` 或 `x-api-key`，按原样透传到 capi origin（`mapping` 形态派生的 origin 从远端 host:port 得出；`http_proxy` 形态按 `ohttp.tls` 与 `dst_filters[0].domain[:port]` 得出 HTTP 或 HTTPS origin）。客户端不新增业务凭证，不校验业务凭证语义，也不剥离业务凭证；透传凭证头不表示客户端参与授权，剥离或校验授权凭证由服务端授权边界处理。该直连分支不经 tng ingress，也不进入 OHTTP / RA 链路，不做模型 path 注入或 body 改写；发现请求不属于模型授权链路，模型清单也不构成远端可用性或授权能力。若 capi origin 缺失、无效或不可达，返回明确的模型发现失败响应，而不是空模型清单。推理请求仍通过 TNG 加密与远程证明链路转发；客户端不定义、不判定、不重写远端授权或路由，实际行为由 TNG / 下游服务侧决定。

对上述三类端点，反代默认在转发前（进入 TNG 链路加密之前）向请求体顶层写入字符串字段 `cache_salt`。它是本机侧持有的缓存分区键：只有盐相同的请求才可能复用彼此的前缀缓存。盐有三种模式——关闭、固定值、按周期自动刷新的随机值（默认 30 分钟）；默认不覆盖请求体里已有的 `cache_salt`，只在缺少时注入。

盐配置在“设置”视图的“密态推理”功能卡中编辑，随设置缓存持久化，改动即时生效且不重启 tng。盐只进请求体：不写入任何请求头，也不进入进程日志、错误详情或诊断快照；自动模式的当前随机盐只存在于进程内存。关闭盐模式、或已有盐且不覆盖时请求体保持原始字节；注入时只在顶层 JSON object 首个 `{` 之后新增一个成员，其余字节与 `body.model` 的 path 注入结果不变。无盐请求照常转发，不被拒绝或降级。


反代另有当前会话内的本地诊断快照（本地物理观察）：界面在选项卡行右侧以“代理状态”展示当前反代状态和身份通过/身份拒绝、请求过大、发现成功/发现失败、上游失败计数。固定计数语义是请求体中是否解析出可用模型身份，与认证、授权、凭证有效性或远端可访问性无关。快照只在客户端进程内存中随当前反代生命周期存在，重启重置，不发送到外部 collector；固定诊断类别不携带模型名、prompt、output、raw API key 或 attestation token，也不表示模型授权结果、远端模型健康、TNG key rotation 或跨实例 key 一致性。

上述反代行为是客户端本地定义；OHTTP/HPKE、远程证明、TNG path rewrite、远端密钥生命周期等语义是外部 TNG 系统行为，客户端只写本地配置并把观测结果展示给用户，不重新定义这些协议。


## 本机调用日志

侧栏的「调用日志」记录客户端界面和外部程序经本地代理发起的模型调用，支持 Chat Completions、Responses、Messages，并可按时间、模型、请求 ID、调用方式和结果查询。直连 TNG 的请求不经过采集。日志保存在客户端应用数据目录的 `call_logs.sqlite3`，重启后仍可查询；默认开启自动清理，按调用开始时间保留 30 天。可在「设置 → 功能配置 → 密态推理」调整保留天数（最少 7 天）或关闭自动清理；不跨节点汇总，也不按用户或 API Key 统计。

一次 Agent 操作可以发出多轮模型请求。每轮单独记录，同一轮的自动重试合为一条，记录最终状态和用量，总耗时包含重试等待。Token 用量取响应中的实际值，缺失时显示「未知」。日志只保存请求元数据与错误字段，采集异常不影响正常转发。

调用日志页也支持查看成功率、首 Token 时延（TTFT）及可计算的 TPS、ITL，并按时间、模型和调用方式查看历史趋势。计时和样本条件见[调用日志使用说明](docs/confidential-inference-ui-guide.md#23-调用日志)。

## 开发

前端需要 Node.js ≥ 22.12（`vitest` 5 的引擎下限，与 CI 一致）；低于该版本 `npm test` 无法运行。

```bash
# 前端
cd frontend && npm install        # Vue 3 + Vite + Ant Design Vue
# 核心 + 外壳（需 WebKitGTK/WebView2）
cargo test -p confidential-inference-core          # 核心逻辑单测
cargo test -p confidential-inference-chat          # 对话模式 SSE 客户端单测
cargo test -p confidential-inference-agent         # Agent 模式运行器单测
cargo tauri dev                   # 开发态开窗（开发期 tng 走 PATH 兜底）
```

### Rust crate 结构

| crate | 职责 | 依赖 rpi |
| --- | --- | --- |
| `pre-tng-proxy` | 客户端 pre-TNG 反向代理库：模型 path 注入、缓存盐注入、上游转发与流式回传。可选 `call-log` feature 提供本机调用日志（GUI 启用，CLI 恒不启用） | 否 |
| `confidential-inference-core` | 与 tng 的三条契约：配置准备、子进程生命周期、只读状态轮询、证书存储（纯逻辑，可脱离 webview 编译与测试） | 否 |
| `confidential-inference-chat` | 对话模式的手写 OpenAI 兼容 SSE 客户端，以及两种运行模式共享的消息模型（含 `tool_calls` 与 `tool` 角色） | 否 |
| `confidential-inference-agent` | Agent 模式：基于 rpi（`rpi-ai` / `rpi-agent` / `rpi-tools` / `rpi-harness`）的单次多轮工具调用运行器 | 是 |
| `confidential-inference-client` | Tauri 外壳、命令层与事件桥，组合 core / chat / agent（GUI 组合根） | 间接 |
| `cinfer-proxy` | 不依赖 GUI 的独立反代二进制：只做「监听 → 改 URL → 加盐 → 转发」，不拉起 tng、不记录调用日志 | 否 |

依赖方向：`confidential-inference-client → {confidential-inference-core, confidential-inference-chat, confidential-inference-agent}`，`confidential-inference-core → pre-tng-proxy`（启用 `call-log`），`cinfer-proxy → pre-tng-proxy`（`default-features = false`）。`confidential-inference-chat` 与 `confidential-inference-agent` **互为平行兄弟、互不依赖**，core 不链接 rpi，rpi 的整套依赖图只出现在 `confidential-inference-agent` 上。Agent 模式与对话模式的会话上下文互通由 `confidential-inference-client` 在命令层做机械转换完成。反代语义只有一份实现（`pre-tng-proxy`），GUI 与 CLI 共用，不各自维护。

### 独立反代二进制 `cinfer-proxy`

`cinfer-proxy` 在没有 GUI / webview 的环境（容器、无头 Linux、CI、纯终端）提供与 GUI 相同的 pre-TNG 反代能力：读 `body.model` 注入 `/models/{encoded-model}{original-path}`、按需注入 `cache_salt`、把请求转发到指定上游并流式回传。

```bash
# 最小命令：不介入请求体，纯转发
cinfer-proxy \
  --listen 127.0.0.1:8080 \
  --upstream 127.0.0.1:34567 \
  --remote-host 10.0.0.1:30090
```

三个必需参数：

| 参数 | 含义 |
| --- | --- |
| `--listen <host:port>` | 对外监听地址；host 仅 `127.0.0.1` 或 `0.0.0.0`，端口给 `0` 表示由系统分配（实际端口打印到 stderr） |
| `--upstream <host:port>` | 上游 tng 内部 ingress 地址；host 仅 `127.0.0.1` 或 `localhost` |
| `--remote-host <host[:port]>` | 转发时的 `Host` 头。**须填网关 `IP[:端口]`，不能填本机地址**，否则 tng 会判定为 recursion 并返回 400 |

盐参数（缺省完全不介入请求体）：

```bash
--cache-salt s1                        # 固定盐，添加模式（已有 cache_salt 时保留）
--cache-salt s1 --cache-salt-mode overwrite   # 覆盖已有盐
--cache-salt-random 30                 # 随机盐，每 30 分钟轮换（省略周期即 30 分钟）
```

边界：

- **不接管 tng**：`cinfer-proxy` 不启动、不监控、不重启 tng，也不读写 tng 配置。请先自行启动 tng，把它的内部 ingress 端口作为 `--upstream`；上游不可达时请求返回失败，不会代为拉起。
- **不代理模型发现**：模型清单请**绕过本进程**直接访问 envoy-capi（capi origin）。对 `GET /v1/models` 本进程返回明确的 502 失败，不伪装成空清单；推理请求仍照常经本进程转发。
- **不记录调用日志**：调用日志代码不参与该二进制编译，不创建日志数据库，也不输出单次请求的模型名或凭据。
- **独立分发**：不随 GUI 安装包分发。`v*` tag 的 GitHub Release 提供 4 个平台的 `cinfer-proxy-<version>-<target>` 归档（Windows x86_64 / Linux x86_64 / Linux aarch64 / macOS aarch64）与对应 sha256。
- **退出**：收到 `SIGINT` / `SIGTERM` 后停止监听并以退出码 0 退出。

### 密态推理调试页：对话模式与 Agent 模式

调试页把"密态推理"从"一次点击一次请求"扩展为两种运行模式，二者共用同一个**进程内共享会话**：会话逐字携带此前已完成的 user 消息、assistant 最终 `content` 与其 `tool_calls`、以及 `role:"tool"` 工具结果消息；assistant 的 `reasoning` 不进入后续上下文。模式**按请求生效**，切换只影响下一次发送，不清空也不改写既有会话。

- **对话模式**（默认）：一次点击恰好发出一次 `POST /v1/chat/completions`，不注册工具、不执行工具；SSE 增量按 `reasoning` / `content` 分流渲染。
- **Agent 模式**：一次点击内驱动"模型 ↔ 工具"多轮循环，直到模型不再请求工具或到达轮数上限；整轮交互渲染在同一个 assistant 气泡的内嵌时间线里（推理文本、工具步骤、最终回答），不按推理轮次拆分成多个气泡。

Agent 模式的行为边界：

- **只读工具集**：只注册 `read` / `ls` / `grep` / `find` 四个只读工具，不含任何写入、删除、修改或执行命令的工具。
- **不限制访问路径**：工具以进程工作目录为基准在宿主文件系统上执行，不因路径位于工作目录之外而拒绝。
- **轮数上限**：单次运行默认上限 `30` 轮，可由环境变量 `RPI_MAX_TURNS_PER_RUN` 覆盖；进程启动时若该变量未设置则写入 `30`。到达上限时保留已到达输出并给出"已达轮数上限"的终止摘要。
- **回环绕过代理**：Agent 模式的 provider 只连接本机反代（`http://127.0.0.1:<port>`），显式绕过 `HTTP_PROXY` / `HTTPS_PROXY`。
- **无持久化**：Agent 模式与会话都不做持久化——不写设置缓存、tng 配置或任何会话/工具记录文件，进程退出即丢弃。
- **失败不丢输出**：工具执行失败只把错误作为工具结果回填并标记该步骤失败，不中止整轮；推理链路出错时保留已到达的 `reasoning` / `content` 并给出可读摘要。

两种模式都通过同一套 `InferenceEvent`（`turnStart` / `reasoningDelta` / `contentDelta` / `toolStart` / `toolEnd` / `notice` / `done` / `error`）向前端推流：对话模式只用 `reasoningDelta` / `contentDelta` / `done` / `error` 子集，前端 reducer 按事件 `kind` 分派。本轮进行中且气泡尚无输出文本时，两种模式都在流式光标位置显示 `▶解密中`，首个非空增量到达即被取代。

> Ant Codespace 中直接运行 Rust 测试会遇到宿主 glibc 兼容性问题，请按 [docs/ant-codespace-testing.md](docs/ant-codespace-testing.md) 使用 Ubuntu chroot 并单线程运行 workspace 测试。

开发期普通版 `tng` 需自行编译并放到 `PATH`（运行时 `resource_dir` 无 `tng-nora` 时回退 PATH）；远程证明（RA）版已随仓库 `resources/` 直接可用。

## 分发（双套 tng：普通版 + 远程证明版 + CI）

启动/重启 tng 时按远程证明开关选择二进制：当前唯一 ingress 开启远程证明（`no_ra` 非 `true`）→ 用 RA 版；关闭远程证明 → 用普通版。RA 版缺失时拒绝启动并明确报错，绝不静默回退普通版。

- **普通版**（当前唯一 ingress 关闭 RA 时使用）：CI release 时从 [inclavare-containers/TNG](https://github.com/inclavare-containers/TNG) 官方 release 下载产物，放置为 `resources/tng-nora`（Unix）/`resources/tng-nora.exe`（Windows）——与 RA 版的 `tng.exe` 撞名规避；运行时从 `resource_dir` 解析，缺失回退 `PATH` 上的 `tng`（开发态）。
- **远程证明版（RA 版）**（当前唯一 ingress 开 RA 时使用）：直接储存在仓库 `resources/` 内（不入 CI 下载），按平台命名——Windows x64 为 `tng.exe`、Linux x86_64 为 `tng-linux-x86_64`、Linux aarch64 为 `tng-linux-aarch64`、macOS aarch64 为 `tng-aarch64-apple-darwin`；运行时从 `resource_dir` 按平台解析，不回退。
- 随包打包（Tauri `bundle.resources = ["resources/tng*"]`）同时收入两套；CI 每目标构建前移除其他平台的 RA 文件（防安装包跨平台死重），并断言本平台 RA 文件存在。
- CI（`.github/workflows/ci.yaml`）在 tag `v*.*.*` 触发：下载 TNG 官方普通版产物 → 放 `resources/tng-nora*` → `tauri-action` 打包上传草稿 release。
- 普通版 tng 版本由仓库根 `TNG_VERSION` 钉定（当前 2.9.2），与客户端版本解耦，升 tng 改这一处；RA 版版本由 git 提交钉定。

### 发布目标（4）

| 平台 | 目标 | 普通版 tng 来源 | 远程证明版 tng（仓库内置） |
|---|---|---|---|
| Windows x86_64 | `x86_64-pc-windows-msvc` | TNG `x86_64-pc-windows-gnu`（gnu 版自包含可运行） | `tng.exe` |
| Linux x86_64 | `x86_64-unknown-linux-gnu` | TNG 同名 | `tng-linux-x86_64` |
| Linux aarch64 | `aarch64-unknown-linux-gnu` | TNG 同名 | `tng-linux-aarch64` |
| macOS aarch64 | `aarch64-apple-darwin` | TNG 同名 | `tng-aarch64-apple-darwin` |

> macOS x86_64 已移除：该架构不再受支持，亦无远程证明版产物；旧文档/脚本若仍提及该目标，请勿沿用。

### 已知限制 / 后续

- [ ] **REQ-004 实环境验收**。待 1061 或等价测试环境可用后，用真实模型复核桌面客户端流式调用和日志统计，并通过 TNG 分别验证 Chat Completions、Responses 和 Messages。见[验收任务与本地证据](openspec/changes/archive/2026-11-25-req-004-client-performance/tasks.md)。
- **Windows ARM64** 未发布——TNG 无官方 win-arm64 产物，列为后续（等上游或单开自编 job）。
- **macOS 采用 ad-hoc 签名**。首次打开可能需要在「系统设置 → 隐私与安全性」选择「仍要打开」。
- 图标为占位（由 `icons/icon.ico` 放大生成）；建议日后用 `cargo tauri icon <高清源>` 重生一套。
