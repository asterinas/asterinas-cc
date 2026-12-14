# Design

## Context

现状（见 proposal.md - Why）：

- 参考值解析在 `trace-recheck/src/reference/corim.rs::build()`，把每个 CoRIM 三元组展开成 `ReferenceEntry`，层归属由 `classify()` 决定。
- 装配在 `trace-recheck/src/reference/mod.rs::load_references()`，把各文档条目合并进 `LayerReference.entries`，同时产出 `CorimInfo { corim_id, layer, entries }`；`entries` 取 `parsed.entries.len()`。
- 对比在 `trace-recheck/src/compare.rs::compare()`，以 `reference.entries` 驱动遍历，逐条调 `build_row()`；查不到 EAR 核验项即落 `CheckVerdict::MissingClaim`。
- 展示的条目数有三个来源，全部来自同一份 `CorimInfo`：基线卡片（`RemoteAttestationReportView.vue:236-251`）、概览「共 N 个条目」（`attestationGroups.ts:391-406`）、导入预览（`src/commands/attestation.rs:145-164`）。

实测约束（本次变更的依据）：平台 CoRIM 条目为 `mrtd`、`rtmr0`、`rtmr1`、`hypercvm`，宿主 CoRIM 为 `pcr0…pcr9`、`pcr12`、`pcr13`、`pcr-baseline`，而 EAR 的 platform/host 层分别只有 3 项和 12 项，缺的正是 `hypercvm` 与 `pcr-baseline`。该环境的平台 CoRIM 不含 `platform_svn`，因此忽略名单不包含它。

## Goals / Non-Goals

**Goals:**

- 忽略行为集中在一处定义，且解析层保持「完整解析」不变，便于缺陷修复后一键回滚。
- 条目数与对比行数在任何展示位置都同口径。
- 版本行的三个取值列展示同一维度的值。

**Non-Goals:**

- 不尝试修复 InfraVS 侧不产出这两项的问题。
- 不按「EAR 是否真的缺少该项」动态推断忽略名单（会把真正缺失的部署项一并隐藏）。
- 不改变前端分组常量与渲染逻辑。

## Decisions

### 1. 忽略名单定义在装配层，解析层不裁剪

在 `reference/mod.rs` 引入常量与判定函数：

```
const EAR_ABSENT_BASELINE: &[(&str, &str)] = &[("platform", "hypercvm"), ("host", "pcr-baseline")];
fn is_ear_absent_baseline(layer: Layer, entry: &ReferenceEntry) -> bool
```

`load_references()` 装配时**保留** `layer.entries` 中的被忽略条目（`for_hop()` 的按文档裁剪逻辑不受影响），只在两处使用该判定：

1. 计算 `CorimInfo.entries` 时按「参与对比的条目」计数：遍历每个 corim_id 的条目，跳过被忽略项后再计数；
2. 通过 `ReferenceSet` 暴露给 `compare()`，由对比遍历跳过。

*备选：在 `corim.rs::build()` 里直接丢弃。* 否决——用户明确要求裁在对比与展示层；解析层丢弃会让「条目存在但被忽略」这一事实从数据里消失，也无法在不改解析代码的前提下回滚。

*备选：在 `compare()` 内联一个名字判断。* 否决——条目计数在装配层，两处各写一份名单必然漂移。

### 2. 对比时跳过被忽略条目，空层按「无参考值」处理

`compare()` 中，层内过滤后若无剩余条目且没有 `require_debug_disabled` / `require_crypto_verified`，按现有「该层没有参考值」分支处理：跳过该层，并在 EAR 含该层核验项时推 `layer_without_reference` 诊断。这样「某层有核验项但无参考值」的既有可见性要求继续成立，不会因为忽略而静默消失。

*备选：产出一个 0 行的空层。* 否决——空层块在 UI 上没有信息量，且违反「不为空层生成块」的既有约定（GPU 层已采用该约定）。

### 3. 忽略行为写入诊断

当本次装配确实跳过了至少一条条目时，报告 `diagnostics` 增加一条 `Info` 级 `reference_entries_ignored`，消息包含被忽略的层与名称以及「EAR 不产出该项」的原因。诊断已有排序与去重逻辑（`compare.rs:156-161`），多跳重复出现不会刷屏。

*备选：不加诊断。* 否决——导出报告的人无法区分「本来就没有」与「被工具忽略」，也无法在缺陷修复后自查。

### 4. 版本行三列统一取 tag

`build_row()` 的 `MeasType::Version` 分支当前用 `check.version`（镜像 tag）做比较，但行落的是 `check.claim_value` / `check.expected_value`（镜像摘要）。改为：

- `check.version` 存在时：`claim_value` 与 `cluster_expected` 都取该 tag 的字符串值；
- `check.version` 为空时：保持原样（平台层等文本版本行的 `claim_value` 本身就是版本文本，行为不变）。

语义说明需要写进文档：容器记录没有独立的「期望 tag」字段，集群期望值这一列填的是镜像引用携带的 tag。这与现有 `reference_matched` 的取值口径一致（`compare.rs:299-315` 已经优先用 `check.version` 作为集群采纳值），因此是让展示追上既有判定，而不是改变判定。

*备选：不产出版本行。* 否决——tag 与基线不一致会从明确的「参考值不一致」退化为「行名对不上、落成缺失核验项」，可读性更差。

### 5. 分组常量保留

`frontend/src/attestationGroups.ts` 的 `vmm-version`（`hypercvm`、`platform_svn`）与 `pcr-baseline` 分组常量保留：分组由行数据生成，没有行就不会渲染分组。保留常量可在缺陷修复后自动恢复分组，不需要再改前端。

三个取值列合并判定（`rowValues()`，`attestationGroups.ts:340-355`）无需改动：版本行三列都变成 tag 后，三者相等即自动合并为单列。

### 6. 分组摘要改为「分组 / 参考值 / 结果」三列

现状是四列（分组、成员、项数、结果）加下方一行参考值。每组通常只对应一份文档，把参考值升为列、把成员降为摘要行，能让「哪一组、依据哪份文档、结论」在一行内读完。

改为：

- `CheckGroup` 增加 `corimIds`，由组内各行的 `source.corim_id` 去重、排序得到；组内行都没有 `source` 时（策略类核验项，如 `debug_disabled`）回退为该层的 `corimIds`；
- 摘要行网格改为三列 `分组 / 参考值 / 结果`，参考值列每份文档独占一行，其余列随整行垂直居中（沿用 `align-items: center`）；
- 标识使用等宽字体并允许任意位置换行（`overflow-wrap: anywhere`），禁止 `text-overflow: ellipsis`；
- 层标题不再显示文档标识，只保留层名与摘要；`shortId()` 仅保留给跳头的记录标识；
- 「项数」列删除，计数并入成员摘要。

*备选：参考值放在摘要行下方的全宽一行（上一版实现）。* 否决——每层多份文档时仍需按组对齐才能看出归属，而成员行占用整行宽度，把两个信息拆到了两行。
*备选：参考值列只显示「N 份」，展开后看全部。* 否决——默认收起时看不到依据哪份文档，违背「按组可追溯」的目的。

### 7. 成员摘要行随展开状态收起

成员摘要从摘要行的一列改为摘要行下方的全宽一行，形如 `成员（N 项）：<摘要>`：

- 折叠时展示完整摘要，回答「这一组核对了什么」；
- 展开时整行隐藏，成员名由明细表承担，避免同一份名字列表出现两次；
- 各层摘要文案沿用现有实现：平台/宿主为度量项名列表，应用为「镜像信息 · 文件路径」，GPU 为驱动版本；
- GPU 摘要需去掉重复计数：现有文案是 `8 张 · 驱动 570.133.20`，加前缀后会变成「成员（8 项）：8 张 · 驱动 …」，因此 GPU 摘要只保留 `驱动 <版本>`，无驱动时为空。

*备选：展开后只保留「成员（N 项）」计数行（上一版实现）。* 否决——实测展开后高度变化由明细表主导，保留一行计数没有布局收益，反而与表格重复。
*备选：成员行始终显示完整摘要。* 否决——展开后与明细表重复，长列表时页面显著变长。

## Risks / Trade-offs

- **忽略名单与真实数据漂移** → 名单集中为一个常量并带注释说明依据（实测 nonce 与层），诊断消息里带上名称，出现新类别时容易发现。
- **条目数语义变化影响导出报告的消费方** → `references.corims[].entries` 从「解析到的条目数」变为「参与对比的条目数」，属于口径修正；同一份报告里该数字与 `hops[].layers[].checks` 行数保持一致，反而更容易核对。
- **`platform_svn` 未来出现在平台 CoRIM** → 届时会重新出现缺失核验项；这是有意的（未确认 EAR 不产出前不忽略），诊断里不会出现它。
- **版本行集群期望值列可能被误读为服务端独立上报** → 在 UI 指南中写明该列对容器行取镜像引用携带的 tag。
- **参考值列挤压分组列** → 单份 36 字符 UUID 约 250px；三列布局下分组列占比需从 22% 上调（约 26%），并在窄窗口断点复核一次，避免分组名被压成两三个字一行。
- **多份文档抬高摘要行** → 参考值列内每份一行，两份即两行高；实测每层 1–4 份，最坏情况约 4 行，仍优于把 UUID 挤在窄列里换行。
- **展开态行高变化** → 展开时整行隐藏成员摘要；明细表展开本身已带来主要高度变化，收起一行不会造成额外跳动（实测确认）。

## Migration Plan

- 无数据迁移。旧报告 JSON 结构与新报告相同，只是 `entries` 数字与版本行取值不同；分组视图的 `corimIds` 由现有行数据推导，旧报告也能渲染。
- 回滚：删除忽略名单常量与两处调用、恢复 `build_row()` 的取值、恢复四列分组布局并把参考值文档标识移回层标题，即可回到当前行为。
- 回归基线：用实测两跳记录重跑，预期 `total 31 · passed 31 · failed 0 · missing_claim 0`，应用层 8 行与 GPU 层 8 行结论不变。

## Open Questions

无。
