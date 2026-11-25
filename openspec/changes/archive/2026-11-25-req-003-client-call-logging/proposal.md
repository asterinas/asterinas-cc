## Why

1230 迭代的 REQ-003 需要让用户在密态推理客户端查看本机调用结果、实际 Token 用量、耗时和失败原因。

## What Changes

- 记录经本机代理发出的 Chat Completions、Responses、Messages 推理调用，覆盖流式和非流式。
- 为每轮模型推理保存一条调用记录，按真实终态展示结果，并提供筛选、分页及详情。
- 请求调试页默认使用对话模式。保留内置 Agent 的运行能力和日志采集，隐藏界面的 Agent 切换入口。

## Capabilities

### New Capabilities

- `client-call-log` 记录并查询本机调用。

### Modified Capabilities

- `gui-shell` 增加调用日志导航，调整请求调试模式和新会话控件。
