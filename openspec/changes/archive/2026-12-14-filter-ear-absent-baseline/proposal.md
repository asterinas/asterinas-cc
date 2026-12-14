# Proposal

## Why

InfraVS 产出的 EAR 不包含 `hypercvm`（平台层 VMM 版本）与 `pcr-baseline`（宿主层 PCR 基线）这两类核验项，而 RVS / CoRIM bundle 的参考值里有，导致每跳稳定出现 2 条「缺失核验项」。实测（nonce `1bd93885…` 的两跳记录，RVS tenant `…0002`）为 `total 33 · passed 31 · missing_claim 2 · failed 0`：这 2 条缺失既不是机器状态变化，也不是集群换了参考值，而是上游缺陷造成的口径不一致，会淹没真正需要关注的缺失。

同时，应用层镜像版本行把两个不同维度的量混在同一行：比较用镜像 tag，但观测值与集群期望值列展示的是镜像摘要哈希，本地期望值列展示 tag，出现「判定一致、三列却像不一致」的观感。

## What Changes

- 对比阶段忽略两类 EAR 不产出的参考值条目：平台层 `hypercvm`、宿主层 `pcr-baseline`；不再为它们产出「缺失核验项」行。
- 「当前启用基线」的条目数、层标题条目数、概览「共 N 个条目」按「参与对比的条目」统计，与对比行数口径一致。
- 报告新增一条诊断，说明这两类条目被有意忽略及其原因，使忽略行为在导出报告中可见、可回滚。
- 版本行（`version_eq`）三个取值列统一展示版本文本：观测值与集群期望值取 EAR 记录中的镜像 tag，本地期望值取参考值中的 tag。
- 分组摘要改为「分组 / 参考值 / 结果」三列：参考值文档标识按分组显示，每份文档独占一行且完整展示不截断；成员摘要移到摘要行下方，形如「成员（N 项）：…」，展开时收起名字只保留计数。
- 解析层不变：CoRIM 仍完整解析全部条目，忽略只发生在装配与对比环节。

## Capabilities

### New Capabilities

无。

### Modified Capabilities

- `trace-attestation-recheck`: 「逐条对比」新增「已知不参与对比的参考值条目」忽略规则；「结构化报告」新增忽略诊断与「参与对比条目数」口径。
- `remote-attestation-report`: 「参考值导入与列举」与「覆盖范围概览」的条目数改为参与对比的条目数；「全链路对比结果展示」新增版本行三列取值口径与忽略说明；「远程证明报告界面」把参考值文档标识改为按分组显示且完整展示。

## Impact

- 代码：`trace-recheck/src/reference/mod.rs`（装配与条目计数）、`trace-recheck/src/compare.rs`（跳过忽略项、版本行取值）、`src/commands/attestation.rs`（沿用 `ReferenceSet` 的条目计数，无独立改动）、`docs/confidential-inference-ui-guide.md`（口径说明）。
- 契约：报告 JSON 的 `references.corims[].entries` 语义变为「参与对比的条目数」；`diagnostics` 新增一个 code。两者都在既有 `tng-trace-report/v1` 结构内，不新增字段。
- 前端：`frontend/src/attestationGroups.ts` 的分组常量保持不变（无行则不渲染分组），无需改渲染逻辑。
- 安全性：被忽略的两项在 EAR 中从未被核验，忽略不降低任何已核验项的强度；应用层与 GPU 层对比结果不变。
- 回滚：删除忽略名单与诊断即可恢复原行为，无数据迁移。
