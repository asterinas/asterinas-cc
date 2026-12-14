# Tasks

## 1. 忽略名单与条目计数

- [x] 1.1 在 `trace-recheck/src/reference/mod.rs` 增加常量 `EAR_ABSENT_BASELINE`（`("platform", "hypercvm")`、`("host", "pcr-baseline")`）与判定函数 `is_ear_absent_baseline(layer, entry)`，并暴露给 `compare` 使用；验证：`cargo test -p trace-recheck` 通过，且新增单测覆盖「命中名单」与「未命中名单」两个分支
- [x] 1.2 `load_references()` 产出 `CorimInfo.entries` 时按「参与对比的条目」计数（跳过被忽略项，`layer.entries` 仍保留全部条目）；验证：新增单测构造含 `hypercvm` 的平台文档与含 `pcr-baseline` 的宿主文档，断言 `corims[].entries` 分别为 3 与 12，且 `layers[Platform].entries.len()` 仍为 4、`layers[Host].entries.len()` 仍为 13

## 2. 对比跳过与诊断

- [x] 2.1 `compare.rs` 遍历参考值时跳过被忽略条目；过滤后层内无剩余条目且无 policy 要求时，按「无参考值」处理（不产出空层，EAR 含该层核验项时推 `layer_without_reference`）；验证：新增单测断言该层不出现在 `hops[].layers`、`overall.counts.missing_claim` 为 0，且诊断含 `layer_without_reference`
- [x] 2.2 发生忽略时追加一条 `Info` 级诊断 `reference_entries_ignored`，消息含被忽略的层与名称及「EAR 不产出该项」的原因；验证：单测断言诊断存在且消息含 `hypercvm` 与 `pcr-baseline`，多跳重复出现时经既有去重后仅一条
- [x] 2.3 确认未引入回归：`missing_claim` 仍能对真正缺失的部署项生效；验证：单测构造一个未在忽略名单内的缺失条目，断言仍判 `MissingClaim`

## 3. 版本行三列取值

- [x] 3.1 `build_row()` 的 `MeasType::Version` 分支：`check.version` 存在时 `claim_value` 与 `cluster_expected` 均取该 tag 文本，不存在时保持原值；验证：单测用容器记录（`claim_value`/`expected_value` 为摘要、`version` 为 tag）断言三列均为 tag，另一单测用平台文本版本行断言取值与改动前一致
- [x] 3.2 确认判定逻辑未变：版本行的 `claim_matched` / `reference_matched` 仍按 tag 比较；验证：单测构造 tag 相等但摘要不同的容器记录，断言判定为 `Pass`，tag 不等时判 `ClaimMismatch`

## 4. 文档与前端口径

- [x] 4.1 更新 `docs/confidential-inference-ui-guide.md`（结果区一节）：说明 `hypercvm` 与 `pcr-baseline` 当前不参与对比、条目不计数、概览条目数与核验项行数同口径，并写明版本行集群期望值列对容器行取镜像引用携带的 tag；验证：文档改动后的描述与报告实际字段一致，人工核对一遍
- [x] 4.2 确认前端无需改动即可正确展示：`frontend/src/attestationGroups.ts` 分组常量保留，版本行三列相等时合并为单列；验证：`npm test`（前端单测）通过，且新增或调整一条组件用例覆盖版本行合并为单列

## 5. 参考值文档按分组显示

- [x] 5.1 `frontend/src/attestationGroups.ts` 给 `CheckGroup` 增加 `corimIds`：取组内各行 `source.corim_id` 去重排序，组内无来源时回退该层 `corimIds`；验证：单测覆盖「同层多文档按组归属」与「无来源分组回退层标识」两种情形
- [x] 5.2 `frontend/src/components/AttestationResultTree.vue` 层标题移除文档标识，分组摘要行下方新增全宽一行完整展示 `参考值 <标识> · <标识>`；`shortId()` 仅保留给跳头记录标识；验证：组件用例断言层标题不含文档标识、分组行渲染完整 UUID 且文本中不含 `…`
- [x] 5.3 分组内文档标识使用等宽字体并允许任意位置换行，不使用 `text-overflow: ellipsis`；窄窗口（响应式断点）下仍完整可见；验证：用例断言对应样式类，人工在窄窗口核对不出现截断
- [x] 5.4 更新 `docs/confidential-inference-ui-guide.md` 结果区：说明参考值文档标识按分组显示、完整展示不截断、无来源分组回退层标识；验证：文档描述与页面实际渲染一致，人工核对一遍

## 6. 真实数据回归

- [x] 6.1 用实测两跳记录（nonce `1bd93885…`，engine 记录 `f57cb42c`）与 RVS tenant `…0002` 重跑真实对比；验证：`loaded reference entries per layer` 中 platform 为 3、host 为 12，`counts` 为 `total 31 · passed 31 · failed 0 · missing_claim 0`，应用层 8 行与 GPU 层 8 行结论不变
- [x] 6.2 确认报告诊断包含 `reference_entries_ignored`，且平台层与宿主层的条目数分别为 3 与 12、与该两层行数一致（应用层存在跨文档去重、GPU 层按观测设备展开，文档条目数之和与总行数本就不等）；验证：对比运行输出中的层行数、诊断内容与 `references.corims[].entries`

## 7. 分组摘要改为三列布局

- [x] 7.1 分组表头与网格改为三列「分组 / 参考值 / 结果」，删除「项数」列与 `col-count` 相关样式；验证：组件用例断言表头为三列、分组行不再渲染项数列
- [x] 7.2 参考值列渲染：每份文档独占一行、完整 UUID、无省略号；多份文档时仍是同一分组行，分组名与结果在该行内垂直居中；验证：组件用例构造两份文档的分组，断言参考值单元格内两行文本、仍只有一个分组行、文本不含 `…`
- [x] 7.3 成员摘要行：摘要行下方全宽显示 `成员（N 项）：<摘要>`，展开后只保留 `成员（N 项）`；GPU 摘要去掉重复的「N 张」只保留驱动版本；验证：组件用例覆盖折叠/展开两态文案，单测断言 GPU 摘要不含「张」
- [x] 7.4 分组列宽度与窄窗口：分组列占比由 22% 上调至约 26%，窄窗口断点复核参考值列不溢出、分组名不被压成单字换行；验证：用例断言样式类，人工在窄窗口核对一次
- [x] 7.5 更新 `docs/confidential-inference-ui-guide.md` 结果区：说明三列摘要、参考值多份各占一行、成员摘要与展开态收起规则；验证：文档描述与页面实际渲染一致，人工核对一遍

## 8. 展开态隐藏成员摘要行

- [x] 8.1 展开分组时整行隐藏成员摘要（不再只收起文本、保留计数）；验证：组件用例断言展开后 `group-members` 不存在、明细表行数等于成员数
- [x] 8.2 同步 spec 场景、design 决策 7 与 ui-guide 口径；验证：`openspec validate --strict` 通过

## Workflow follow-up

- 变更实现完成并通过评审后归档，归档前确认 `openspec validate --change filter-ear-absent-baseline` 通过。
- InfraVS 侧补齐 `hypercvm` 与 `pcr-baseline` 的核验项后，另起变更移除忽略名单。
