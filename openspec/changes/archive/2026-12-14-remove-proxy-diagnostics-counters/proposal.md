# Proposal

## Why

密态推理调试页选项卡行右侧的「代理统计」框展示 7 个进程内累计计数（身份通过、身份拒绝、请求过大、发现成功、发现失败、被拒绝路由、上游失败），与新增的「TNG 客户端调用」页面在用途上重叠。调用日志页已提供窗口内调用次数、成功/失败与性能概览，能覆盖用户查看调用统计的需求；调试页保留这份累计计数既占版面，又容易与日志页的窗口统计口径混淆。

## What Changes

- 从密态推理调试页移除 7 个固定类别计数，仅保留反代运行状态标识。
- 反代运行状态由三态（停止 / 运行 / 错误）降为两态（停止 / 运行），判定依据从诊断快照改为反代对外端点是否存在。
- **BREAKING** 删除 Tauri 命令 `proxy_diagnostics` 及其前端封装 `proxyDiagnostics()`。
- **BREAKING** 删除 `pre-tng-proxy` 的 `ProxyDiagnostics` / `ProxyDiagnosticsSnapshot` 结构与全部固定类别计数自增逻辑。
- 同步更新 `gui-shell` 规格中关于诊断快照与 UI 状态的需求，以及 README、UI 指南、文档边界说明中的相关描述。

## Capabilities

### New Capabilities

无。本变更只删除既有行为，不引入新能力。

### Modified Capabilities

- `gui-shell`: 「反代本地诊断快照与 UI 状态」需求改为仅要求展示两态反代运行状态，删除快照结构与 7 个固定类别计数的全部要求与场景；「盐不进入请求头、日志与诊断快照」需求删除对 `ProxyDiagnosticsSnapshot` 的引用，仅保留请求头与日志约束。

## Impact

**前端**
- `frontend/src/views/InferenceView.vue`：删除计数渲染与 `proxyDiagnosticCounters`、删除错误态派生、状态改由 `proxyPort` 派生。
- `frontend/src/tauri.ts`：删除 `ProxyDiagnostics` 接口与 `proxyDiagnostics()` 封装。
- `frontend/src/views/InferenceView.component.test.ts`：改写断言代理统计的三个用例，删除相关 mock。

**后端**
- `src/commands/lifecycle.rs`：删除 `proxy_diagnostics` 命令。
- `src/lib.rs`：删除命令注册。
- `pre-tng-proxy/src/proxy.rs`：删除诊断结构与 15 处计数自增调用，清理相关单测断言。
- `pre-tng-proxy/src/lib.rs`：删除 `ProxyDiagnostics` / `ProxyDiagnosticsSnapshot` 导出。

**文档**
- `README.md`、`docs/confidential-inference-ui-guide.md`、`docs/confidential-inference-doc-boundaries.md`：删除诊断计数相关描述。

**不受影响**
- 调用日志页与其统计口径；反代对外端点的刷新（2 秒轮询继续用于本机端点展示与模型发现重试）。
