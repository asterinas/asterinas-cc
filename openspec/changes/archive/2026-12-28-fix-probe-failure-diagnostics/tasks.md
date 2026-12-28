# Tasks

## 1. 探针返回状态码与响应摘要

- [x] 1.1 修改 `confidential-inference-chat/src/lib.rs` 的 `send_probe_request`，读取并截断响应体（限制最大字节与超时、替换 API Key 为脱敏标记），返回状态码与响应体摘要；更新现有探针单测并新增截断与脱敏用例
- [x] 1.2 修改 `src/commands/attestation.rs` 的 `TraceProbeOutcome` 与 `trace_probe`，透传 `bodyExcerpt` 字段；更新 `frontend/src/tauri.ts` 中 `traceProbe` 返回类型
- [x] 1.3 运行 Rust 相关测试（`cargo test -p confidential-inference-chat` 及项目现有命令）验证探针单测通过

## 2. 前端非 2xx 中止对比并展示原因

- [x] 2.1 修改 `frontend/src/composables/useAttestationComparison.ts`：检查 `traceProbe` 返回状态，非 2xx 时解析响应摘要与状态码映射生成明确错误信息并抛出，跳过 `traceReport`，不写历史
- [x] 2.2 更新 `frontend/src/composables/useAttestationSchedule.test.ts` 与 `frontend/src/views/RemoteAttestationReportView.component.test.ts`，覆盖余额不足/401 等非 2xx 场景：页面展示状态码与原因、`traceReport` 未被调用、历史未新增

## 3. 零证明记录按失败处理

- [x] 3.1 修改 `src/commands/attestation.rs` 的 `run_report_with_progress`：采集到 0 条证明记录时返回明确错误，不执行对比、不写历史；补充后端测试覆盖空记录不落库
- [x] 3.2 确认定期对比复用同一路径并更新相关测试，验证定时触发遇到空记录时页面展示原因且历史不新增

## 4. 整体校验

- [x] 4.1 运行 Rust 与前端测试套件，确认新增与既有用例全部通过
- [x] 4.2 运行 `openspec validate fix-probe-failure-diagnostics --strict` 确认变更合法

## Workflow follow-up

- 代码审查通过后按项目流程归档本变更。
