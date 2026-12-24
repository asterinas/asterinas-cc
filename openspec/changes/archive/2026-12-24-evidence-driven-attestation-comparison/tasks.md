# Tasks

## 1. 对比引擎按全部参考值与五态矩阵

- [x] 1.1 在 `trace-recheck/src/compare.rs` 移除 `ReferenceSet::for_hop` 调用与 `reference_metadata_missing` 逻辑，所有跳使用本次已加载的全部参考值（bundle 全部文档、RVS 已拉取文档）；验证：新增/更新单测覆盖两跳记录不同文档标识时仍使用同一份全量参考值，`cargo test -p trace-recheck` 通过
- [x] 1.2 按五态矩阵产出对比行：证明值有+参考值有按现有规则判定；证明值有+参考值无输出非授权项（复用 `missing_reference` 判定，红色，计入失败）；证明值无+参考值有恢复 `MissingClaim` 缺失核验项行（黄色，不计失败）；两侧都无不产出行；验证：单测覆盖五种状态及只有一致+缺失核验项时整体通过、存在非授权项时整体失败
- [x] 1.3 调整判定与计数：`CheckVerdict::MissingReference`（非授权项）计入 `is_failure` 与 `Counts::has_failure`；`MissingClaim` 恢复产出且不计失败；`hop_verdict` / `overall_verdict` 仅在一致、缺失核验项与不参与离线复核时判 `pass`；验证：单测断言计数与整体结论
- [x] 1.4 固定忽略名单在参考值侧与证明值侧同时生效（`platform/hypercvm`、`host/pcr-baseline`），并输出 `reference_entries_ignored` 诊断；验证：相关单测通过
- [x] 1.5 应用层容器核验项保留容器上下文，移除 matched-wins 覆盖，镜像完整引用与短名只保留一个可对比条目，行 id 唯一；验证：跨容器同名路径与镜像别名单测通过
- [x] 1.6 应用层参考值匹配补回 `app_name`：参考值 `class_id` 首段应用名与该跳 `CollectedEar.app_name` 相同的应用层条目才参与该跳对比；不同应用名条目不产出对比行也不计为缺失核验项；平台/宿主/GPU 不按 `app_name` 过滤；验证：单测覆盖网关跳忽略引擎应用基线、引擎跳忽略网关应用基线、同 app 匹配与平台/宿主/GPU 不受影响

## 2. 宿主占位与 GPU 层

- [x] 2.1 实现宿主层未度量占位：某一跳证明值不含宿主层且全部已加载参考值也不含宿主层条目时，不产出宿主对比行并在报告中保留空宿主层占位；参考值存在宿主层条目时按缺失核验项正常产出行；验证：单测覆盖两种情况
- [x] 2.2 GPU 层仅在证明值含观测设备时显示：观测设备型号未在参考值中判非授权项；参考值 GPU 型号无对应观测设备时不产出缺失核验项行且不显示 GPU 层；验证：GPU 单测覆盖有设备/无设备与参考值有无型号

## 3. 前端展示

- [x] 3.1 更新 `frontend/src/tauri.ts`、`attestationGroups.ts`、`AttestationResultTree.vue`：`missing_reference` 标签改为「非授权项」、红色并按不一致聚合；`missing_claim` 恢复「缺失核验项」黄色并按缺失聚合；保留旧报告兼容；验证：`npx vitest run src/attestationGroups.test.ts src/components/AttestationResultTree.component.test.ts src/views/RemoteAttestationReportView.component.test.ts` 通过
- [x] 3.2 更新概览、分组与跳摘要：非授权项计入不一致，缺失核验项单列不计失败；只有一致、缺失核验项与不参与离线复核时仍显示对比通过；验证：前端概览与聚合测试通过
- [x] 3.3 宿主层占位展示：渲染空宿主层框并显示「宿主白盒模式，未度量」；参考值有宿主条目时正常显示缺失核验项；验证：组件测试覆盖两种状态

## 4. 文档与集成验证

- [x] 4.1 更新 `docs/confidential-inference-ui-guide.md` 与 `trace-recheck/README.md`：说明全部已加载参考值、应用层 `app_name` 匹配、五态矩阵、非授权项/缺失核验项、宿主占位、GPU 无测量值不显示与固定忽略项；验证：文档与两份 spec 及实现一致（人工核对）
- [x] 4.2 用本机记录 44、45 与 48 回放验证：记录 44（RVS 10 份文档、无 host）应为 36 一致、0 缺失核验项、0 非授权项、整体通过，宿主层显示占位，网关跳不显示 GPU 层且仅引擎跳 GPU 8 项通过；记录 45（旧 bundle 16 份文档，含旧 host 文档）应出现旧文档缺失核验项、当前证明值非授权项与度量不一致，宿主层按参考值存在显示缺失核验项而非占位，网关跳不显示 GPU 层；记录 48（RVS 10 份文档）应用层按 `app_name` 匹配后应为 57 一致、0 缺失核验项、0 非授权项、整体通过，网关不再缺失 vllm，引擎不再缺失 vllm-cpu 与 epp；验证：回放输出与预期计数一致
- [x] 4.3 运行完整验证：`cargo test -p trace-recheck`、`cargo test --package confidential-inference-client --lib`、`cargo fmt --all -- --check`、`npx vue-tsc --noEmit` 以及前端相关 vitest 均通过，`openspec validate --strict` 通过

## Workflow follow-up

- 完成实现与评审后归档本变更，并同步 delta 到主规格。
