# Tasks

## 1. 前端：移除计数、保留两态状态

- [x] 1.1 删除 `InferenceView.vue` 中 `proxyDiagnosticCounters` 计算属性与模板里的计数渲染（`v-for` 循环），保留状态标签与容器；验证：页面源码中不再出现「身份通过」「被拒绝路由」等标签
- [x] 1.2 把 `proxyDiagnosticsState` 改为由 `proxyPort` 派生（非空 → 运行，否则停止），删除 `proxyDiagnosticsStateClass` 的错误分支；验证：`grep -n "proxy-stats-error" frontend/src/views/InferenceView.vue` 无结果
- [x] 1.3 删除 `diagnosticsSnapshot` ref、`fetchProxy()` 中的 `proxyDiagnostics()` 调用与相关 import，保留 `proxyEndpoint()` 与 `retryModelDiscovery()`；验证：`grep -rn "proxyDiagnostics\|diagnosticsSnapshot" frontend/src/views/InferenceView.vue` 无结果，且本机端点展示仍随 2 秒轮询更新
- [x] 1.4 删除 `frontend/src/tauri.ts` 中的 `ProxyDiagnostics` 接口与 `proxyDiagnostics()` 封装；验证：`npx tsc --noEmit`（frontend 目录）无相关报错

## 2. 前端测试：改写代理统计用例

- [x] 2.1 改写 `InferenceView.component.test.ts` 中断言计数标签与「错误」态的用例，改为断言只有「运行/停止」两态且不出现计数标签；验证：`npm test -- InferenceView` 通过
- [x] 2.2 删除 `proxyDiagnostics` 相关 mock（`vi.fn()` 定义与各用例的 `mockResolvedValue` / `mockRejectedValue`），确认 `proxyEndpoint` 的 mock 仍驱动状态展示；验证：`grep -n "proxyDiagnostics" frontend/src/views/InferenceView.component.test.ts` 无结果，且该测试文件全部用例通过

## 3. 后端：删除诊断命令与计数结构

- [x] 3.1 删除 `pre-tng-proxy/src/proxy.rs` 中的 15 处 `increment_*` 调用语句，只删自增语句，不改动分支、返回码与响应构造；验证：`cargo test -p pre-tng-proxy` 通过
- [x] 3.2 删除 `ProxyDiagnostics` 结构、`ProxyDiagnosticsSnapshot`、`conservative_snapshot()`、`Handle::diagnostics()` 及句柄内的 `diagnostics` 字段传递；验证：`cargo build -p pre-tng-proxy` 无未使用告警，且 `grep -rn "ProxyDiagnostics" pre-tng-proxy/src` 无结果
- [x] 3.3 删除 `pre-tng-proxy/src/lib.rs` 中的两个导出、`src/commands/lifecycle.rs` 中的 `proxy_diagnostics` 命令与相关 import、`src/lib.rs` 中的命令注册；验证：`cargo build` 通过，`grep -rn "proxy_diagnostics" src` 无结果
- [x] 3.4 清理 `pre-tng-proxy/src/proxy.rs` 中依赖诊断快照的单测断言（约 8 处），保留对应的行为断言（拒绝/失败响应本身）；验证：`cargo test -p pre-tng-proxy` 全量通过，且身份拒绝、413、403 拒绝路由、上游失败四类分支仍有行为断言覆盖

## 4. 规格与文档同步

- [x] 4.1 更新 `README.md`、`docs/confidential-inference-ui-guide.md`、`docs/confidential-inference-doc-boundaries.md` 中关于代理统计与诊断计数的描述，改为两态运行状态并说明调用日志页不覆盖本地拒绝类事件；验证：`grep -rn "身份通过\|诊断快照" README.md docs` 无结果（「被拒绝路由」等事件名在“日志页不覆盖”的说明句中保留）
- [x] 4.2 确认 `openspec validate remove-proxy-diagnostics-counters --strict` 通过，且归档后 `gui-shell` 主规格不再出现 `ProxyDiagnosticsSnapshot`；验证：`openspec validate remove-proxy-diagnostics-counters --strict` 返回有效

## 5. 集成验证

- [x] 5.1 启动应用验证调试页：反代未启动显示「停止」，启动后显示「运行」，右上角无任何计数；验证：本地运行客户端观察两个状态
- [x] 5.2 验证调用日志页统计不受影响：发起一次正常推理与一次失败推理，日志页窗口统计与性能概览正常更新；验证：日志页显示对应调用记录
