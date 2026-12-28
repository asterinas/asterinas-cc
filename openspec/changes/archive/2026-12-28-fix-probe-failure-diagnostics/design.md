# Design

## Context

- 对比流程：`traceBegin` 生成 nonce → 前端 `traceProbe` 向本地反代发最小推理请求并附带 nonce 头 → `traceReport` 由 `InfravsClient::collect` 轮询证明记录 → 加载参考值 → `compare` 生成报告 → 写历史。
- `confidential-inference-chat::send_probe_request` 当前只解析响应状态行并返回 `u16`，丢弃响应体。
- `frontend/src/composables/useAttestationComparison.ts:91-97` 调用 `traceProbe` 后忽略返回值，继续 `traceReport`。
- `trace-recheck/src/infravs.rs` 中 `collect` 把轮询超时无记录当作空结果；`attestation.rs` 继续执行 `compare` 并落库，得到 `incomplete` 报告。
- 现有 spec 已要求「探测失败展示原因、允许重试」「对比过程失败不落库」，实现与 spec 不一致。

## Goals / Non-Goals

**Goals:**
- 探针非 2xx 时立即中止对比，展示状态码与可识别的上游错误原因，不落库。
- 探针 2xx 但未采集到证明记录时按失败处理，展示原因，不生成 `incomplete` 报告、不落库。
- 手动与定期对比行为一致。
- 错误信息不泄露 API Key。

**Non-Goals:**
- 不改变探针请求体、模型选择或证明采集轮询参数。
- 不修改历史记录结构与报告格式。
- 不新增系统通知或弹窗（沿用页面内失败提示）。

## Decisions

**探针返回状态码与响应体摘要。**
- `send_probe_request` 返回 `ProbeOutcome { status: u16, body_excerpt: String }`；读取响应体时限制最大字节（如 4 KiB）并截断，避免大响应阻塞；若响应体中出现传入的 API Key 则替换为 `***`。
- `TraceProbeOutcome` 增加 `bodyExcerpt` 字段（camelCase 序列化）供前端使用。
- 响应体解析放在前端：优先从 JSON 中提取 `error.message`、`message`、`detail`、`msg`，否则使用截断文本；状态码兜底文案（402/403 余额不足或权限不足、401 凭据无效、429 请求过于频繁、404 模型不存在、5xx 服务异常），确保上游未给出可读文本时仍有准确提示。

**前端在探针后立即判定。**
- `runComparison` 检查 `probe.status` 是否 2xx；非 2xx 直接抛出带状态码与原因的 Error，跳过 `traceReport`，由既有 `runError` 展示，不写历史。
- 保持探针命令本身不判断业务语义，由调用方决定失败处理。

**零证明记录按失败处理。**
- 在 `attestation.rs` 的 `run_report_with_progress` 中，`collect` 返回空列表时直接返回错误（如 `未采集到任何证明记录`），不执行 `compare`、不落库；`trace_report` 命令返回该错误，前端 `runError` 展示。
- 定期对比复用同一路径，自然满足「对比过程失败不落库」。

**错误展示。**
- 复用页面现有 `runError` 区域展示失败原因；`runComparison` 失败时 `progressStage` 归零，允许重试。

## Risks / Trade-offs

- [上游余额不足的 HTTP 状态码不固定] → 优先展示响应体中的上游错误文本，状态码映射仅作兜底，避免误判。
- [读取响应体增加耗时或内存占用] → 限制读取字节与超时，只保留摘要。
- [响应体可能含敏感信息] → 截断并对 API Key 做替换脱敏，且不写入日志或历史。
- [0 记录失败后历史不新增] → 符合现有 spec；失败原因在页面可见，用户修正后重试即可。

## Migration Plan

无数据迁移。既有历史记录与接口字段向后兼容（`TraceProbeOutcome` 仅新增字段）。
