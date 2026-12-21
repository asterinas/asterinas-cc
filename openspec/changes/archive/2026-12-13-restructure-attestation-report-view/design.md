# Design

## Context

结果区当前直接映射 `TraceReport` 的结构：`hops[].layers[].checks[]`，前端再用 `row.source.class_id` 做二级分组（`RemoteAttestationReportView.vue:139`）。但 CoRIM 解析时度量项名就取自 `class_id` 的最后一段（`trace-recheck/src/reference/corim.rs:573`），所以一个类别通常只对应一个度量项，二级分组退化为「一项一表」。

本设计以一次真实采集（多层参考值与一份完整 EAR）为依据，结构如下。

参考值文档按 `class_id` 首段区分归属：

| 层 | `class_id` 首段 | 度量项 |
| --- | --- | --- |
| 平台 | `3.0.0.rc3-…` / `3.0.1.rc1-…`（hypercvm 版本串） | `mrtd`、`rtmr0`、`rtmr1`、`hypercvm` |
| 宿主 | `<TPM 实例标识>` | `pcr0:sm3_256`…`pcr9`、`pcr12`、`pcr13`、`pcr-baseline` |
| 应用 | `<应用名>` | `<registry>/<repo>:<tag>` 镜像摘要，`<image>//<容器内路径>` |
| GPU | `NVIDIA` | `NVIDIA/NVIDIA H20`（digest / version / opaque） |

证明结果（EAR）的 `claim_verification` 按层给出核验项：

```
platform      3 项    mrtd · rtmr0 · rtmr1
host         12 项    pcr_0 … pcr_9 · pcr_12 · pcr_13
application   3 容器  image + image_checks.image_digest + checks[path]
gpu           8 项    uuid · model · driver_version · fingerprint-verify-result
```

约束来自现有契约，本设计需要部分修改它：

- `Layer` 只有三个变体（`report.rs:16`），`Layer::from_name("gpu")` 返回 `None`，`ear.rs:112` 直接 `continue`，GPU 层核验项在解析阶段就消失。
- GPU 核验项没有 `name` 字段，`ear.rs:119` 的 `check.get("name")` 取不到值，即使枚举支持也会被跳过。
- `corim.rs:521` 的 `classify()` 对 `NVIDIA/NVIDIA H20` 不匹配任何规则，返回 `None`，整份 GPU 参考值文档被丢弃。
- `reference/mod.rs:159` 把文档按层合并，`compare.rs:62` 用同一份参考值遍历所有 hop，忽略了 `EarClaims.reference_corims`（来自 EAR 的 `reference_metadata`，已按层记录本 hop 使用的 CoRIM 标识）。
- `hops[].layers` 只包含有参考值的层，缺参考值的层不会出现，唯一信号是全局 `diagnostics` 里的 `layer_without_reference`，且无法归属到具体 hop。
- `Counts.total` 包含 `unsupported` 行；`has_failure()` 只统计 `failed / reference_mismatch / self_inconsistent`，`missing_claim` 不计入失败（`report.rs:226`）。因此「对比通过」可能伴随缺失核验项，概览不能把它们合并成「全部一致」。

## Goals / Non-Goals

**Goals:**

- 让用户在首屏读到：安全通道已建立、覆盖了几跳几层、核对了多少项、结论是什么。
- 把「一项一表」压成「一组一行」，使单 hop 明细在一屏内可读完。
- 一致时消除三份相同取值的重复呈现，不一致时保留完整三元信息。
- 让 GPU 层的核验项能进入报告并被展示。

**Non-Goals:**

- 不做跨 hop 的拓扑图或时序图（`TraceHopReport` 没有上下游关系）。
- 不实现定期对比、历史记录持久化（仍为空态）。
- 不改动「当前启用基线」卡片、TNG 快照、对比设置与基线管理弹窗。
- 不对参考值或证明结果做签名校验（沿用现有边界）。

## Decisions

### 1. 分组维度按层性质取不同维度

统一的「度量族」概念在真实数据上并不成立：应用层的自然单位是容器，GPU 层的自然单位是设备。因此引入「分组」作为通用概念，每层取自己的分组维度：

| 层 | 分组维度 | 分组示例 |
| --- | --- | --- |
| 平台 | 核验语义 | VMM 度量（mrtd / rtmr0 / rtmr1）、VMM 版本（hypercvm） |
| 宿主 | 核验语义 | TPM PCR（pcr_0…13，SM3-256）、PCR 基线（pcr-baseline） |
| 应用 | 容器 | `tng:00000000`、`envoy-epp:v0.2.14`、`vllm-openai:v0.35.0` |
| GPU | 型号 | `NVIDIA H20 × 8`，展开后按 `device_index` 列出每张卡 |

平台层的分组名取自参考值平台自身的术语：平台把这类参考值归为「平台固件」，制品角色为 `vmm` / `kernel` / `kata`，`mrtd` 与 `rtmr` 是对 VMM 的度量，TDX 只是底层 TEE 技术。因此分组名用「VMM 度量」而不是「TDX 度量」。参考值平台的 `corim_type` 取值 `platform / host / app / gpu` 与本设计的四层一一对应，可作为术语基准。

平台层与宿主层的语义分组用前端常量表实现，未命中归入兜底分组；应用层与 GPU 层的分组直接从数据推导，不需要常量表。

*备选：统一按语义族分组。* 否决——应用层的 3 个容器各自有独立的镜像摘要和文件核验项，按「镜像/文件」分族会把不同容器的同名文件混在一组，失去「哪个容器出问题」的信息。

*备选：给 `TraceCheckRow` 加 `group` 字段由后端计算。* 否决——分组是展示语义，写进报告契约会让导出 JSON 带上 UI 词汇。但应用层与 GPU 层的分组信息已经隐含在 `name` 与 `source.class_id` 里，前端可以无歧义还原。

### 2. GPU 层进入报告契约

- `Layer` 新增 `Gpu`，`ALL` 扩为 `[Platform, Host, Application, Gpu]`，`as_str` 返回 `"gpu"`，`from_name` 识别 `"gpu"`。
- `ear.rs` 对 GPU 层单独解析：`name` 取 `device_index`（如 `gpu_3`），`claim_value` 取 `model`，`expected_value` 取 `fingerprint-verify-result` 的期望（`pass`），`version` 取 `driver_version`。
- `corim.rs` 的 `classify()` 增加 GPU 规则：首段为厂商名且不是已知平台/宿主前缀时判为 GPU。GPU 度量项名取 `class_id` 末段（`NVIDIA H20`）。
- `MeasType` 增加 `Opaque`，用于 GPU 的 `other("opaque")` 条目，该类型不参与值比较，只作为存在性记录。

*备选：把 GPU 并进应用层。* 否决——实测 EAR 里 GPU 是独立层，有自己的 `claim_verification.gpu` 和 `summary.gpu_passed`，并入应用层会让「哪个容器」和「哪张卡」混淆。

### 3. 参考值按 hop 选取

`EarClaims.reference_corims` 已经保存了每跳的 `reference_metadata`，按层记录 CoRIM 标识。`compare()` 改为：

```
for ear in ears:
    let selected = references.select(&ear.claims().reference_corims);
    // 只用 selected 里的条目做该跳的对比
```

`ReferenceSet::select` 按 `corim_id` 过滤条目，保持层归属不变。某层没有记录标识时，该层回退为全量并追加 `reference_fallback_all` 诊断；整条 EAR 都没有记录时回退全量并给出 `reference_metadata_missing` 诊断。

*备选：按 `ear.app_name` 匹配 `class_id` 首段。* 否决——平台层与宿主层的 `class_id` 首段是机器标识，与 app 名无关；且 `app_name` 在同一应用多副本时不唯一。`reference_metadata` 是更权威的来源。

### 4. 分组结果按「不一致优先、中性兜底」聚合

```
组内存在 failed / reference_mismatch / self_inconsistent  -> 不一致（N 项）
组内全部为 unsupported                                    -> 不参与离线复核
组内存在 missing_claim 且无上述两类                          -> 缺失核验项（N 项）
其余（全部 pass，或 pass + unsupported 混合）               -> 一致
```

「无法离线复核」由 `CheckVerdict::Unsupported` 驱动，不再依赖硬编码的度量项名单。实测环境没有此类项，因此该分组只在出现时才渲染。

### 5. 取值呈现：一致时单列，不一致时三列

```
一致：  | 度量项 | 观测值 = 期望值 | 结果 |
不一致：| 度量项 | 观测 9c426bee… | 集群 9c426bee… | 本地 8cfa1996… | 结果 |
```

判定依据是 `claim_value`、`cluster_expected`、`local_expected` 三者归一化后相等。哈希统一小写并去算法前缀（与 `normalise_digest` 同口径），差异用字符级高亮。哈希默认显示「前 8 位 … 后 4 位」，行内提供展开与复制；点击展开显示全量与原始 `class_id`、`corim_id`。

*备选：始终三列并排。* 否决——实测每个 hop 平台层 3 项、宿主层 12 项全部三者相同，三列并排会让整页充满重复内容。

### 6. 概览计数逐类展开，不做「全部一致」聚合

```
跳数     2 / 2 完整
层覆盖   平台 2/2 · 宿主 2/2 · 应用 2/2 · GPU 1/2
参考值   每跳按 reference_metadata 选取，共 N 个文档
核验项   46 项：43 一致 · 1 缺失核验项 · 2 不参与离线复核
```

`missing_claim` 单独列出，因为 `missing_claim` 不影响 `verdict`，合并呈现会让「对比通过」看起来覆盖完整。层覆盖的缺口只能从全局 `diagnostics` 取 `layer_without_reference`，因此表述为全局提示，不标注具体 hop。

### 7. 结论区先声明安全通道，再给对比结论

```
对比通过
安全通道已建立：本次探测取得 2 条证明记录，覆盖 2 跳全链路
```

`hops.length > 0` 即视为取得证明记录。该陈述与「对比通过」分开表述：前者是 RA 结果，后者是参考值比对结果。

### 8. 组件拆分

- `AttestationResultTree.vue`：概览 + hop 列表 + 层 + 分组 + 项级展开，纯展示。
- `attestationGroups.ts`：语义分组常量、分组推导、结果聚合、取值合并判定，纯函数。
- `RemoteAttestationReportView.vue`：保留数据获取、探测、导入导出、弹窗，结果区改为渲染结果树。

### 9. 明细项完整列出，不做聚合省略

分组摘要行是唯一的聚合层。一旦展开某个分组，必须逐条列出该组的全部项，不得出现「其余 N 项同样一致」这类占位行，即使全部一致也要完整呈现。GPU 设备、容器镜像这类标识通常很长，处理方式为：

- 明细表左侧缩进压到最小（`items-wrap` 仅保留与展开箭头的对齐量），把宽度让给内容列。
- 标识列不使用 `text-overflow: ellipsis` 截断，改为允许换行，并在元素上带 `title` 属性，鼠标悬停显示完整名称。
- 结果列固定宽度，不参与压缩，避免状态标签被挤掉。

*备选：长列表折叠为「其余 N 项」。* 否决——省略行会让「覆盖清单」失去可核对性，用户无法确认被省略的项是否真的核对过。

### 10. 静态 HTML 预览作为审阅手段

`preview/attestation-report.html` 用上述实测数据形状构造，覆盖四种状态（全部一致、含不一致、含缺失核验项、链路不完整），供确认视觉与信息层级。该文件只用于审阅，不进入 `frontend/` 构建产物，也不被 Tauri 打包。

## Risks / Trade-offs

- **GPU 度量项命名依赖 `class_id` 格式** → 命名规则集中在 `corim.rs`，格式变化时只需改一处；未识别时保留原始 `class_id` 显示。
- **`reference_metadata` 缺失或格式变化** → 回退全量并给出诊断，不静默降级；诊断在页面可见。
- **按 hop 选取后，同一层在不同 hop 的参考值不同** → 概览的「参考值文档数」改为按跳统计后求和，层块内显示该跳实际使用的文档标识。
- **`missing_claim` 不影响 verdict 容易被误读** → 概览逐类计数 + 分组行标注 + 渲染 `row.note`，三处同时提示。
- **`MeasType::Opaque` 不参与比较** → 只在 GPU 出现，作为存在性记录；若未来其他层出现 opaque，需要重新评估。
- **长哈希默认缩略可能妨碍排查** → 提供行内展开与复制，展开状态在本次会话内保持。

## Migration Plan

- Rust 侧改动向后兼容读取：旧报告 JSON 没有 `gpu` 层，前端按缺省处理；`TraceLayer` 增加 `gpu` 后旧数据仍可渲染。
- 参考值选取变化会改变同一环境下的报告行数与判定，属于行为修正而非回归；发布说明中需注明「此前报告中的大量缺失核验项源于参考值全量共享」。
- 回滚只需还原 `trace-recheck` 三个文件与前端视图；无数据迁移。

## Open Questions

- 语义分组的显示顺序是否允许用户配置？当前按「VMM 度量 → VMM 版本」固定顺序，实测环境只有这两组，顺序在实现时可再收敛。
