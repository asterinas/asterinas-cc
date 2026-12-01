## Why

1230 迭代的 REQ-004 需要根据本机调用记录查看成功率、首 Token 时延及可估算的输出速率，并识别缺失数据。

## What Changes

- 从本机调用记录计算成功率、TTFT、TPS 和 ITL，详情、卡片及趋势采用相同的采样边界和样本规则。
- 在调用日志内提供性能概览、可选趋势指标、时段数据和计算口径说明。

## Capabilities

### New Capabilities

- `client-performance` 统计并展示本机调用性能。
