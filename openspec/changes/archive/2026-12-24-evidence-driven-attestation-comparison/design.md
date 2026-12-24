# Design

## Context

当前实现（`trace-recheck/src/compare.rs`）按每跳 `for_hop` 选取参考值并只产出证明值侧的行：证明值缺参考值被标成黄色 `MissingReference` 且不计失败，参考值独有条目被静默省略；宿主层两侧都缺失时整层不出现。工作区代码尚未对齐本规格确认的五态矩阵与全部参考值口径。

约束：
- 固定忽略 `platform/hypercvm` 与 `host/pcr-baseline`，参考值侧与证明值侧都不产出对比行也不计失败。
- 应用层容器核验项必须保留容器上下文，避免同名路径跨容器覆盖（`EarClaims.layers` 按容器保留条目、移除 matched-wins 覆盖已实现）。
- 前端 `AttestationResultTree.vue` 与 `attestationGroups.ts` 只渲染报告中的行，分组聚合按 `CheckVerdict` 与 `Counts` 计算。

## Goals / Non-Goals

**Goals:**
- 所有跳使用本次已加载的全部参考值，不再按 `reference_metadata` 二次筛选；应用层按本跳 `app_name` 与参考值 `class_id` 应用名前缀匹配，避免跨跳应用基线互相干扰。
- 按五态矩阵完整产出对比行，区分红色非授权项与黄色缺失核验项。
- 仅一致、缺失核验项与不参与离线复核时整体判定通过；非授权项计入失败。
- 宿主层在证明值与参考值都不存在时显示「宿主白盒模式，未度量」占位。
- GPU 层仅在证明值含观测设备时显示。
- 保持固定忽略名单与容器上下文语义。

**Non-Goals:**
- 不改变参考值文档解析与 CoRIM 格式识别。
- 不改变 RVS 按 EAR 记录标识拉取文档的来源行为。
- 不新增参考值签名校验。
- 不为历史记录做数据迁移。

## Decisions

### 1. 使用本次已加载的全部参考值

`compare` 不再调用 `ReferenceSet::for_hop`，每个跳直接使用 `references` 中全部层的全部条目（排除固定忽略项）。参考值来源的加载行为不变：bundle 加载全部文档，RVS 按 EAR 记录的文档标识拉取文档；加载完成后所有跳共用。移除 `reference_metadata_missing` 回退诊断。应用层参考值仍按 `app_name` 收敛到当前跳对应的应用（见第 2 条），平台层、宿主层与 GPU 层不做 `app_name` 过滤。

### 2. 五态矩阵与行生成

按层构建证据项与参考值条目索引：

- 证据项来自 EAR 全部层：平台/宿主按 `checks`，应用层按容器保留镜像与路径项（容器上下文），GPU 按观测设备。
- 参考值条目来自全部已加载文档：平台/宿主按 `meas_name`（支持 `alias_of`）；应用层按「应用名 + 归一化容器镜像 + 度量名」，其中应用名取参考值 `class_id` 首段（如 `conf-infer-gateway` / `conf-infer-engine`），当前跳的应用名取 `CollectedEar.app_name`，两者不同的应用层参考条目跳过且不产出缺失核验项；参考值条目缺少应用名前缀时仅按容器镜像与度量名匹配；GPU 按型号。
- 匹配到的（证明值有 + 参考值有）沿用现有 `claim_matched`、`reference_matched`、`self_matched` 判定，输出一致 / 度量不一致 / 参考值不一致 / EAR 自称不一致。
- 未匹配到的证明值（证明值有 + 参考值无）输出**非授权项**：复用现有 `MissingReference` 判定/序列化名 `missing_reference`，`Rule::ReferenceMissing`，红色、计入失败与整体不一致。
- 未被任何证明值命中的参考值条目（证明值无 + 参考值有）输出**缺失核验项**：恢复产出 `CheckVerdict::MissingClaim` 行，黄色、不计入失败与整体不一致；行 id 包含层、度量名与类别标识保证唯一。应用名与当前跳不同的应用层参考条目不参与缺失核验项产出。
- 两侧都不存在的条目不产出行；某层两侧都为空时不生成该层（宿主层占位见第 4 条，GPU 层见下方例外）。

GPU 层例外：仅在证据包含 GPU 观测设备时生成 GPU 层与行。观测设备型号未在参考值 GPU 型号中 → 非授权项；本次已加载参考值存在 GPU 条目但证据完全不含 GPU 设备/核验项时，不生成 GPU 层，也不产出缺失核验项行。

固定忽略项在两侧生效：参考值中的 `platform/hypercvm`、`host/pcr-baseline` 跳过并记录 `reference_entries_ignored` 诊断；证据侧同名项同样跳过。

### 3. 判定与计数

- `CheckVerdict::MissingReference` 语义为「非授权项」，计入 `is_failure` 与 `Counts::has_failure`；前端标签改为「非授权项」、红色。
- `CheckVerdict::MissingClaim` 恢复产出为「缺失核验项」，不计入失败；前端黄色「缺失核验项」。
- `hop_verdict`：存在失败项判 `fail`；否则存在一致项或缺失核验项判 `pass`；其余（仅不支持）判 `inconclusive`。
- `overall_verdict`：任一失败或任一跳失败判 `fail`；覆盖不完整判 `incomplete`；存在一致项或缺失核验项判 `pass`；其余 `inconclusive`。
- 参考值条目数仍按全部已加载文档排除忽略项统计，不要求等于对比行数。

### 4. 宿主层未度量占位

当某一跳的证据层完全不含宿主层（`claims.layers` 无 `host` 或为空），且全部已加载参考值中也没有宿主层条目（排除固定忽略项后）时：

- 不生成宿主层对比行；
- 在报告的该跳层列表中保留宿主层占位：输出 `LayerReport { layer: Host, corim_ids: [], checks: [] }`（或等价可识别标记）；
- 前端遇到空 `checks` 的宿主层时显示宿主层框与文案「宿主白盒模式，未度量」。

若参考值存在宿主层条目而证据没有宿主层，则按五态矩阵产出黄色缺失核验项行，不显示占位文案。

### 5. 前端展示

- `attestationGroups.ts`：`missing_reference` 归入不一致（fail tone/红色），`missing_claim` 归入缺失（warn tone/黄色，不计失败）；分组摘要分别显示「不一致 N 项」与「缺失 N 项」。
- `AttestationResultTree.vue`：标签映射 `missing_reference → 非授权项`、`missing_claim → 缺失核验项`；跳摘要与概览分别统计；宿主层空占位渲染「宿主白盒模式，未度量」。
- 概览的核验项计数分别列出非授权项与缺失核验项；只有一致与缺失核验项（及不参与离线复核）时标题显示对比通过。

## Risks / Trade-offs

- [使用全部已加载参考值后，旧基线或其他环境的文档会产生大量黄色缺失核验项] → 应用层按 `app_name` 收敛到当前跳对应应用；平台/宿主/GPU 与当前跳不匹配的条目仍以缺失核验项呈现，与红色非授权项分色分列并在分组摘要中分别计数。
- [应用层 `app_name` 与参考值 `class_id` 首段命名不一致会造成漏匹配] → 统一取 `class_id` 首段为应用名；缺少应用名前缀的条目仅按容器镜像与度量名匹配，并补跨跳单测覆盖。
- [五态矩阵下同名跨容器匹配需稳定] → 归一化容器镜像与度量名后匹配，保留已实现的容器上下文与唯一行 id。
- [宿主占位需要报告与前端约定空层表示] → 报告保留空 `checks` 的宿主层，前端按层类型与空行识别占位，避免与「缺失核验项」混淆。
- [GPU 参考值存在但证明值无 GPU 设备时按缺失核验项显示会造成误导] → GPU 层仅在有观测设备时生成，无 GPU 证据时不输出该层也不产出缺失行。
- [旧历史报告判定集合不同] → 前端保留旧 `missing_claim` 兼容展示；旧报告中的 `missing_reference` 按非授权项渲染，不做数据迁移。

## Migration Plan

- 无数据迁移；历史记录中旧报告 JSON 仍可读取与渲染。
- 回滚：恢复 `for_hop` 按跳选取、移除全部参考值口径与宿主占位即可回到上一版行为。
