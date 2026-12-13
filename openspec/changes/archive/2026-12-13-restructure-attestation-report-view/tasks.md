# Tasks

## 1. 视觉确认（实现前置）

- [x] 1.1 打开 `preview/attestation-report.html`，逐状态核对信息层级、行高与密度，记录需要调整的点；验证：用户明确确认预览，或把待改点回写到 `design.md` 并同步更新预览

## 2. GPU 层进入报告契约

- [x] 2.1 `report.rs` 的 `Layer` 新增 `Gpu`，`ALL` 扩为 4 项，`as_str` 与 `from_name` 支持 `"gpu"`；验证：`cargo test -p trace-recheck` 通过，且新增用例断言 `Layer::from_name("gpu") == Some(Layer::Gpu)`
- [x] 2.2 `ear.rs` 解析 GPU 层核验项，把 `device_index` 映射为 `gpu_<index>`、`model` 作为观测值、`driver_version` 作为版本、`fingerprint-verify-result` 作为判定；验证：新增单测用真实形状的 `claim_verification.gpu` 断言解析出 8 条核验项
- [x] 2.3 `corim.rs` 的 `classify()` 识别 GPU 类标识，`NVIDIA/NVIDIA H20` 判为 GPU 层且不再被整份丢弃；验证：新增单测断言该 class 解析出 GPU 层条目
- [x] 2.4 `MeasType` 新增 `Opaque` 并让 `other("opaque")` 条目不再被当作版本比较；验证：单测断言 opaque 条目产生 `unsupported` 判定而非值不一致
- [x] 2.5 用真实环境复核：取一条应用层 EAR，确认 GPU 层 8 项进入报告且判定为一致；验证：`cargo test -p trace-recheck` 通过并记录一次真实报告输出

## 3. 参考值按 hop 选取

- [x] 3.1 `reference/mod.rs` 为 `ReferenceSet` 增加按 `corim_id` 过滤的选取方法，保持层归属不变；验证：单测覆盖「全部命中」「部分命中」「零命中」
- [x] 3.2 `compare.rs` 改用每个 hop 的 `reference_corims` 选取参考值，未记录时回退全量；验证：新增单测构造两个 app 不同的 EAR，断言互不产生缺失核验项
- [x] 3.3 回退发生时追加 `reference_metadata_missing` 或 `reference_fallback_all` 诊断；验证：单测断言诊断存在且不重复
- [x] 3.4 用真实环境复核：确认此前跨 app 造成的缺失核验项消失；验证：对同一 tenant 运行一次对比，缺失核验项数量与 EAR 实际覆盖相符

## 4. 前端分组模块

- [x] 4.1 新建 `frontend/src/attestationGroups.ts`，实现平台层与宿主层的语义分组常量表、应用层按容器分组、GPU 层按设备分组；验证：`npx vitest run frontend/src/attestationGroups.test.ts` 通过
- [x] 4.2 实现分组结果聚合：不一致优先、全部 unsupported 归中性、pass 与 unsupported 混合归一致、missing_claim 单列；验证：单测覆盖这四种组合
- [x] 4.3 实现取值合并判定：`claim_value`、`cluster_expected`、`local_expected` 归一化后全等则合并，否则拆分；验证：单测覆盖全等、部分相等、任一缺失
- [x] 4.4 实现兜底分组：未登记的度量项归入「其他度量」并保留原始名称；验证：单测断言未知名度量项落在兜底分组
- [x] 4.5 从 `diagnostics` 提取 `layer_without_reference` 与参考值回退诊断供概览提示；验证：单测断言两类诊断被识别

## 5. 结果树组件

- [x] 5.1 新建 `frontend/src/components/AttestationResultTree.vue`，渲染跳数、层覆盖、参考值文档、核验项计数四组概览指标；验证：组件测试断言四组指标文案
- [x] 5.2 核验项计数按类别拆分，存在 `missing_claim` 时单独列出；验证：组件测试传入含缺失核验项的报告，断言文案包含该类计数
- [x] 5.3 概览对层覆盖缺口与参考值回退给出显式提示；验证：组件测试传入对应诊断，断言提示存在且措辞不含「已覆盖」
- [x] 5.4 渲染 hop 列表与层块，层块显示该跳实际使用的参考值文档标识与条目数；验证：组件测试断言 hop 数量与层块内容
- [x] 5.5 渲染分组摘要行（组名、成员、项数、聚合结果），逐项明细默认收起；验证：组件测试断言分组行数量，且默认不渲染项级行
- [x] 5.6 展开分组后渲染项级明细：一致时单列、不一致时三列并标出差异；验证：组件测试断言两种情形下的列数与差异标记
- [x] 5.7 GPU 层按设备分组渲染型号、驱动版本与指纹核验结果，某跳无 GPU 层时不渲染该层；验证：组件测试覆盖「有 GPU」「无 GPU」两种报告
- [x] 5.8 应用层按容器分组渲染镜像标识、镜像摘要与文件核验项数量；验证：组件测试断言三个容器各成一组
- [x] 5.9 无法离线复核的项以中性样式成组，不参与一致性判定；验证：组件测试断言中性类别文案，且整体结论不受其影响
- [x] 5.10 渲染 `row.note` 作为行内说明；验证：组件测试断言 note 文案出现在对应行
- [x] 5.11 结论区声明安全通道已建立与采集记录数；验证：组件测试断言有记录时出现该声明，无记录时不出现
- [x] 5.12 明细项完整列出，不出现「其余 N 项」这类聚合省略行；验证：组件测试断言 8 台 GPU 全部渲染出 8 行
- [x] 5.13 长标识不截断为省略号，鼠标悬停可看全名；验证：组件测试断言标识元素带完整文本的 `title` 属性
- [x] 5.14 压缩明细表左侧缩进，把宽度让给内容列；验证：组件测试或样式检查确认 `items-wrap` 仅保留与展开箭头的对齐量

## 6. 视图接入

- [x] 6.1 `frontend/src/tauri.ts` 的 `TraceLayer` 增加 `gpu`；验证：`cd frontend && npm run build` 通过
- [x] 6.2 `RemoteAttestationReportView.vue` 结果区改为渲染 `AttestationResultTree`，保留探测、导入导出、快照与弹窗逻辑；验证：`cd frontend && npm run test` 通过
- [x] 6.3 更新 `RemoteAttestationReportView.component.test.ts` 中依赖旧结构的断言（`layer-heading`、`class-heading`、`check-row` 的层级与列数）；验证：测试全绿且不再断言「一项一表」
- [x] 6.4 运行 `cd frontend && npm run lint` 与 `npm run build`；验证：均无错误

## 7. 文档与预览同步

- [x] 7.1 改写 `docs/confidential-inference-ui-guide.md` 2.4 节，按新结构描述概览、分组摘要、取值呈现、GPU 层与中性类别；验证：逐条对照 `specs/remote-attestation-report/spec.md` 的场景，无遗漏或矛盾
- [x] 7.2 处置 2.4 节末尾「本页当前是临时实现」一句，使其与实现状态一致；验证：该段落不再声称布局未打磨
- [x] 7.3 更新 `preview/attestation-report.html` 使其与最终实现一致；验证：浏览器打开预览，与实现页面截图逐项对照一致

## Workflow follow-up

- 项目评审通过后归档本变更，并确认 `openspec/specs/remote-attestation-report/spec.md` 已按增量更新。
- 归档前复核 GPU 层与按跳选取参考值两项行为修正是否需要单独的发布说明。
