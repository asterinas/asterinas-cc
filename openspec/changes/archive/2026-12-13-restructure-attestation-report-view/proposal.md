# Proposal

## Why

远程证明报告的对比结果目前按「层 → 类别 → 度量项」渲染，但 CoRIM 的 `class_id` 末段就是度量项名（`trace-recheck/src/reference/corim.rs:573`），类别分组实际退化为「一个度量项一个类别」。页面因此变成几十张单行表：表头重复 N 次，类别标题是 `3.0.1.rc1-3.0.1.rc1-3.29.0/mrtd` 这类机器标识，三列里并排摆着三份相同哈希。

用真实采集结果核对后，还发现两个让页面结论失真的实质缺陷：

- **GPU 层整体丢失。** EAR 里 `gpu` 是独立一层（实测 8 张 NVIDIA H20），但报告模型的 `Layer` 枚举只有 `platform / host / application`，`Layer::from_name("gpu")` 返回 `None`，整层核验项被丢弃；GPU 的核验项也没有 `name` 字段（是 `uuid / model / driver_version / fingerprint-verify-result`），即使加了枚举也解析不出来。参考值侧的 `NVIDIA/NVIDIA H20` 文档同样匹配不到 `classify()` 的任何规则，整份文档被跳过。
- **参考值跨 hop 串味。** `reference/mod.rs:159` 把所有文档按层合并，`compare.rs:62` 再用同一份参考值遍历每个 hop。应用层混了多个 app 的条目，而每个 hop 的 EAR 只含自己容器的度量项，其余全部变成「缺失核验项」。EAR 的 `reference_metadata` 本来就按层记录了本 hop 使用的 CoRIM 标识，但 `compare.rs` 没有使用。

## What Changes

- 结果展示的心智模型从「错误报告」改为「覆盖清单」：默认呈现已核对的内容与覆盖范围，而不是以异常为中心。
- 结论区先陈述安全通道已建立，再给覆盖度与核验结论。
- 新增概览区：采集跳数、层覆盖、参考值文档与条目、核验项计数四组指标。
- 明细区组织方式改为「层 → 分组 → 度量项」。分组按层的性质取不同维度：平台层与宿主层按核验语义分族（VMM 度量、VMM 版本、TPM PCR、PCR 基线），应用层按容器分，GPU 层按型号分。分组术语对齐参考值平台自身的分类（`platform / host / app / gpu`，平台层即平台固件，制品角色为 `vmm` / `kernel` / `kata`）。
- 默认展示粒度为分组摘要（一组一行，含组名、成员、项数、聚合结果），按需展开到项级明细。
- 观测值、集群期望值、本地期望值在一致时合并为一列；不一致时拆成两列并高亮差异字符。
- 无法离线复核的度量项以中性类别成组，不参与一致性判定。
- 渲染 `TraceCheckRow.note` 作为行内说明。
- 某层存在核验项但无对应参考值时，在概览区显式说明。
- **新增 GPU 层**：扩展 `Layer` 枚举与 EAR 解析，使 `gpu` 层可被采集、比较和展示。
- **参考值按 hop 选取**：以每个 hop 的 `reference_metadata` 为准选取参考值文档，不再全量共享。
- 提案附带静态 HTML 视觉预览，用真实环境的数据形状构造，供审阅与调整显示效果后再进入实现。

**BREAKING**：`TraceReport` 的 `layer` 取值集合新增 `gpu`，`Layer::ALL` 由 3 项变 4 项；参考值不再全量共享而是按 hop 选取，同一份报告的行数与判定可能变化。`remote-attestation-report` 的「远程证明报告界面」与「全链路对比结果展示」两条 requirement 需要重写。

## Capabilities

### New Capabilities

无新增能力。分组规则与结果聚合属于本能力的展示规则，不单独立项。

### Modified Capabilities

- `remote-attestation-report`: 修订结果区域的组织结构（层、分组、度量项）、取值呈现（一致时合并、不一致时拆分）、结论陈述（先声明安全通道已建立）、中性类别的定位、层覆盖缺失的显式说明，并新增 GPU 层与按 hop 选取参考值的契约。

## Impact

- `trace-recheck/src/report.rs`：`Layer` 新增 `Gpu`，`ALL` 扩为 4 项。
- `trace-recheck/src/ear.rs`：解析 `gpu` 层核验项（`uuid / model / driver_version / fingerprint-verify-result`）。
- `trace-recheck/src/reference/corim.rs`：`classify()` 识别 GPU 类标识，GPU 度量项命名，`other("opaque")` 的处理。
- `trace-recheck/src/reference/mod.rs`：保留每个文档的归属层与标识，支持按 hop 选取。
- `trace-recheck/src/compare.rs`：按 hop 的 `reference_corims` 选取参考值，缺失时回退全量并给出诊断。
- `frontend/src/tauri.ts`：`TraceLayer` 增加 `gpu`。
- `frontend/src/views/RemoteAttestationReportView.vue`：结果区域整体重构。
- 新增结果树组件与分组聚合模块（纯函数，便于单测）。
- `docs/confidential-inference-ui-guide.md` 2.4 节需同步改写。
- 新增 `openspec/changes/restructure-attestation-report-view/preview/` 下的静态 HTML 预览，仅用于审阅，不进入产品代码与构建产物。
