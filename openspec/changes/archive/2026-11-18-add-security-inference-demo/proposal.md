## Why

客户需要在密态推理调试中直观看到请求从可信建链到安全返回的过程，并能逐步查看模拟日志。

## What Changes

- 增加“安全验证”演示，按模拟事件播放、暂停、调速、定位步骤并展示日志和安全挑战。
- 按 PRD 展示 API 网关授权、模型网关配额与路由、CPU/GPU TEE 和 PCIe 加密链路。
- 明确演示数据不代表实际推理、证明、攻击实测或符合性结论。

## Capabilities

### New Capabilities

- `security-inference-demo`: 本地模拟安全推理的流程可视化与交互。

### Modified Capabilities

- `gui-shell`: 产品品牌标题使用“密态推理客户端”。

## Impact

影响前端推理调试页面及测试；不新增后端接口、采集或依赖。
