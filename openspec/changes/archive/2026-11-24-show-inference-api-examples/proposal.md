## Why

请求调试页需要说明当前请求的协议和调用方式。通过本地代理接入的用户需要查看三类 API 的兼容范围和可直接调整的请求示例。

## What Changes

- 请求调试页显示固定的 OpenAI Chat Completions 流式调用说明。
- AI 客户端接入页列出三类 API，并提供三种协议各自的流式和非流式 cURL 示例。
- 示例使用当前本地代理地址和模型名称。值未获取时显示占位值，API Key 通过环境变量提供。

## Capabilities

### New Capabilities

无。

### Modified Capabilities

- `gui-shell` 增加请求调试说明和接入示例。

## Impact

涉及密态推理调试页面、前端测试和使用说明。推理请求继续经现有本地代理和 TNG 链路发送。
