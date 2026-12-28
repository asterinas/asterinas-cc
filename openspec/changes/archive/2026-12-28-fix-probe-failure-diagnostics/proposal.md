# Proposal

## Why

当业务 API Key 余额不足（或凭据无效、限流等）时，点击「立即对比」仍会继续采集证明记录；由于推理请求被上游拒绝，TNG 没有产出证明记录，轮询 10 秒后收集到 0 跳，最终生成 `incomplete` 报告并写入历史，页面只显示「链路不完整，无法判定通过」，真实失败原因（HTTP 状态码与上游错误信息）被丢弃，用户无法定位问题。

## What Changes

- 探针请求读取并返回响应状态码与响应体摘要（截断、脱敏，不包含凭据）。
- 前端在探针响应非 2xx 时立即中止对比：不生成报告、不写历史记录，展示 HTTP 状态码与可识别的上游错误原因（如余额不足、凭据无效、限流、模型不存在、服务异常）。
- 探针响应 2xx 但未采集到任何证明记录时按对比失败处理：页面展示失败原因，不生成 `incomplete` 报告、不写历史记录（与现有 spec 的「探测失败」与「对比过程失败不落库」口径一致）。
- 手动对比与定期对比共用上述失败处理。

## Capabilities

### New Capabilities

无。

### Modified Capabilities

- `remote-attestation-report`: 「立即对比」与「定期对比前置条件与失败处理」明确探针非 2xx 与零证明记录均视为失败，展示准确原因且不落库。

## Impact

- Rust：`confidential-inference-chat` 的 `send_probe_request` 返回状态码与响应体摘要；`src/commands/attestation.rs` 的 `trace_probe` 与 `TraceProbeOutcome`；`src/commands/attestation.rs` 的 `trace_report`/`run_report_with_progress` 对零记录的处理。
- 前端：`frontend/src/tauri.ts`、`frontend/src/composables/useAttestationComparison.ts`、`frontend/src/views/RemoteAttestationReportView.vue` 及对应测试。
- 历史记录不新增条目，不影响既有历史数据。
