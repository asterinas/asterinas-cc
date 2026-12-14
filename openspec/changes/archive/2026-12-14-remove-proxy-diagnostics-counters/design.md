# Design

## Context

密态推理调试页在选项卡行右侧渲染「代理统计」框，数据来自 Tauri 命令 `proxy_diagnostics`（`src/commands/lifecycle.rs:163`）。该命令返回 `ProxyDiagnosticsSnapshot`：一个 `proxy_running` 布尔加 7 个固定类别计数。计数由 `pre-tng-proxy` 的 `ProxyDiagnostics`（`pre-tng-proxy/src/proxy.rs:118`，7 个 `AtomicU64`）在请求处理路径中自增，共 15 处调用点，分布在身份校验、413 超限、模型发现、403 拒绝路由与上游失败分支上。

前端 `InferenceView.vue` 每 2 秒调用一次 `fetchProxy()`，同时取三样东西：`proxy_endpoint`（对外端点 → `proxyPort` → 本机端点展示）、`proxy_diagnostics`（统计框）、以及触发一次模型发现重试。三态判定「停止 / 运行 / 错误」由快照派生：`proxy_running` 决定前两态，任一失败计数大于 0 决定「错误」。

`ProxyDiagnostics` 在本机没有第二个消费者：CLI、`trace-recheck`、调用日志页都不读它。调用日志页（`CallLogView.vue`）另有一套统计——窗口内调用次数、成功/失败、性能概览——数据源是 SQLite 调用记录，与反代进程内累计计数不同源。

约束：反代在 `AppState.proxy` 中以 `Option<(ProxyHandle, ProxyEndpoints)>` 持有，`proxy_endpoint` 与 `proxy_diagnostics` 读同一把锁、同一句柄，因此「端点非空」与「句柄存在」在当前实现中等价。

## Goals / Non-Goals

**Goals:**

- 调试页只保留反代是否在跑这一条事实，不再展示任何累计计数。
- 后端不再维护只为 UI 存在的诊断结构、命令与计数自增。
- 规格与文档不再出现已不存在的 `ProxyDiagnosticsSnapshot`。

**Non-Goals:**

- 不改变调用日志页的统计口径、数据源或界面。
- 不为「本地拒绝类事件」（身份拒绝、请求过大、被拒绝路由、发现失败）新建可见性通道。这些事件按 `client-call-log` 规格本就不建调用记录，本次接受它们在前端不可见。
- 不改动反代对外端点轮询、模型发现重试与反代请求处理分支逻辑。

## Decisions

### 用 `proxy_endpoint` 派生两态，不保留布尔诊断命令

状态判定改为 `proxyPort !== null` → 「运行」，否则「停止」。`fetchProxy()` 本来每 2 秒就在取 `proxy_endpoint`，不需要新增 IPC 往返，也不需要为一个布尔值保留 `proxy_diagnostics` 命令。

替代方案（已否决）：把命令瘦身为只返回 `proxy_running`。它保留了一个字段与一次 IPC 调用，却与 `proxy_endpoint` 表达同一事实——同一把锁下「端点非空」即「句柄存在」，属于冗余契约。

### 「错误」态取消，失败可见性交给调用日志页

三态降两态后，反代侧失败不再在调试页聚合显示。这是有意取舍：用户要看的是调用是否成功、慢在哪里，调用日志页按窗口给出成功/失败与耗时，比进程内累计计数更贴近这个用途。

需要说明的差异：日志页不覆盖被本地拒掉的请求（身份拒绝、413 超限、403 拒绝路由）与模型发现失败，因为 `client-call-log` 规格明确这些不建记录。若将来需要这类可见性，正确做法是扩展调用日志页的采集与口径，而不是在调试页恢复一份独立累计计数。

### 后端诊断结构整体删除，只做减法

删除范围：`ProxyDiagnostics`、`ProxyDiagnosticsSnapshot`、`Handle::diagnostics()`、`conservative_snapshot()`、`proxy_diagnostics` 命令与其注册、`pre-tng-proxy` 的两个导出，以及 15 处 `increment_*` 调用。

15 处调用点落在请求处理路径上，但每处都只是「记录一次观测」的独立语句，不参与分支判定、不改变返回码或响应体。删除它们属于纯减法：分支结构、错误响应、路由决策全部保持原样。因此风险集中在「改错位置」而非「改变行为」，靠 `pre-tng-proxy` 全量测试兜底即可。

替代方案（已否决）：保留结构只删 UI。会留下无人调用的命令与热路径上的原子自增，后续读者无法判断这些计数是否还有意义。

### 规格用 REMOVED + ADDED，而不是 MODIFIED 改名

原需求名「反代本地诊断快照与 UI 状态」与「盐不进入请求头、日志与诊断快照」都内嵌了「诊断快照」这一被删除的概念。用 MODIFIED 保留原名会让归档后的主规格继续出现不存在的快照；用 RENAMED 只解决名称、解决不了正文。因此把旧需求整体 REMOVED（写明 Reason / Migration），再 ADDED 收窄后的新需求。

「设置页网关状态卡与概览同源」只删去一句「与反代诊断快照」的并列描述，正文与全部场景不变，走 MODIFIED。

## Risks / Trade-offs

- [热路径删改引入回归] → 只删自增语句，不动分支与响应构造；改动后跑 `pre-tng-proxy` 全量测试，并重点覆盖身份拒绝、413、403 拒绝路由、上游失败四类分支的既有断言。
- [本地拒绝事件在前端彻底不可见] → 已确认取舍；在文档中写明调用日志页不覆盖这类事件，避免读者误以为日志页等价替代。
- [状态语义略弱] → 端点非空只能说明监听句柄存在，不能说明监听健康；这与删除前的 `proxy_running` 语义一致（同样只看句柄），不构成能力退化。
- [规格与文档残留旧表述] → 除 `gui-shell` 两处需求外，README、UI 指南、文档边界说明各有描述，需一并清理；`remote-attestation-report` 与 `gui-shell:2256` 中的「诊断快照」是泛指不得写入诊断类输出的通用约束，保留不改。

## Migration Plan

无持久化数据、无配置 schema 变化、无外部契约变化，因此无需迁移步骤。回滚即回退本次提交：诊断结构与命令会随代码一起恢复，前端统计框同步恢复。
