# Design

## Context

现状与约束（动机见 `proposal.md`）：

- `RemoteAttestationReportView.vue` 把 `report`/`probe` 放在组件局部 `ref`，而 `App.vue` 的 `KeepAlive include` 只有 `InferenceView`，切走即卸载，状态随之丢失。
- 历史记录区域是硬编码空表，没有数据源。
- `src/commands/attestation.rs` 以 `CompareOptions { timestamp: false }` 调用 `compare`，`TraceReport.generated_at` 恒为 `None`；`hops[].created_at` 是 EAR 在服务端的建档时间，不能当作对比时间。
- 采集到的原始 EAR（`CollectedEar.token`）与参考值文档原始字节在 `load_references` 内解析后即丢弃，`ReferenceSet` 只保留归一化条目与 `CorimInfo`。
- 已有持久化先例：`settings-cache.json`（设置快照，校验只要求 `schemaVersion: 1`）与 `call_logs.sqlite3`（调用日志，`rusqlite` + 按时间清理）。
- `bundle.rs` 对参考值容器设有上限：单条目 64MB、整包 512MB，因此留存原文必须自设更严格的上限。

## Goals / Non-Goals

**Goals:**

- 对比结果在切换页面与重启后仍然可见，历史可查、可复核、可清理。
- 存档的证据能独立支撑事后复核，不依赖当时的基线文件是否还存在。
- 证据留存不引入凭据落盘风险，不改变现有对比结论与报告结构。

**Non-Goals:**

- 不实现定期对比调度本身（`trigger` 字段为它预留，本次只写 `manual`）。
- 不改变 `compare` 的判定逻辑、条目计数口径与分组规则。
- 不做跨设备同步、上传或任何服务端存储。
- 不为历史记录提供按模型/结论的复杂检索（沿用简单列表 + 分页）。

## Decisions

### 1. 独立 SQLite 库，而不是复用 `call_logs.sqlite3` 或设置缓存

新建 `app_data_dir/attestation_history.sqlite3`。

- 不复用设置缓存：报告 JSON 体积可达数百 KB 至数 MB，且每次设置提交都会整体重写该文件，混入后写放大与损坏风险都不可接受。
- 不与调用日志同库：两者生命周期、清理策略与失败语义不同；独立库让「删除该文件 = 清空历史」成为可验证的回滚路径，也避免调用日志的清理任务触碰证据表。
- 选择 SQLite 而非「一记录一文件 + 索引」：需要按完成时间淘汰、按引用计数回收文档、事务性删除，这些用 SQL 表达最直接，也与项目已有依赖一致。

连接策略：每个命令在阻塞任务池中打开连接，配一个进程内写锁（与 `SETTINGS_CACHE_WRITE_LOCK` 同构），不新增 `AppState` 字段。理由：命令调用频率极低（人点一次按钮一次），避免把连接生命周期、`Send` 约束和测试替身引入状态层；代价是每次调用有一次打开开销，可忽略。

### 2. 存输入原文 + 报告快照，报告视为派生缓存

```
trace_reports            每次对比一行（列表页只读这张表）
  ├── ears_json          原始签名 EAR 数组（attestation_id / app_name / created_at / token）
  ├── report_json        当次展示与导出的报告（派生数据，省去重算）
  └── verdict/counts     列表页所需的摘要列
trace_report_documents   记录 ↔ 参考值文档 多对多
corim_documents          参考值文档原文，主键为原文 sha256
```

- 保留 `report_json` 而不是每次从原文重算：列表页需要摘要，详情页需要「当时看到的样子」，重算要解析全部 EAR 与 CoRIM，代价远高于存储。
- 保留原文的核心收益：可用新基线复核旧证明、可在对比逻辑修正后重算、可导出完整证据包。这是只存报告无法覆盖的。

### 3. 参考值文档按内容寻址去重，引用计数回收

`corim_documents.digest = sha256(原文)` 作主键。同一份基线被反复使用只占一份空间；删除记录时先删关联，再删除无任何关联的文档行。摘要按文档原文计算（而非按容器整包），因此 bundle、目录、RVS 三种来源里的同一份文档天然共享一行。

原文上限 8MB/份（远低于 `bundle.rs` 的 64MB 单条目上限）。超出时不写 `bytes`，保留 `corim_id`/`layer`/`entries` 与 `original_size`，并把该次记录标记为「原文未留存」；重放按钮据此禁用。

### 4. `trace-recheck` 拆分「获取文档」与「解析文档」

```
ReferenceSource + ears ──> acquire_documents() ──> AcquiredDocuments   [新增·公开]
                                                    （mode / 来源标签 /
                                                      tenant_id / 逐份原文）
                          ├──> parse_documents() ──> ReferenceSet      [新增·公开]
                          └──> 调用方留存（写 corim_documents）

load_references() = acquire + parse，签名与行为不变
```

`acquire_documents` 必须接收 `ears`：RVS 来源要靠 EAR 记录的 CoRIM 标识才知道要取哪些文档（`recorded_document_ids`），bundle 与目录来源忽略该参数。

- 必要性：当前原始字节在 `reference/mod.rs` 的解析循环内被消费掉，不拆开就无法拿到原文。
- 兼容性：`load_references` 保持原签名，现有调用点与测试零改动。
- 备选方案「在应用层重新读取 bundle 文件」被否决：基线文件可能在两次对比之间被替换或删除，重读会得到不同内容，破坏「存档即当时证据」的语义。

### 5. 三处时间语义分开表达

| 字段 | 来源 | 用途 |
| --- | --- | --- |
| `hops[].created_at` | EAR 在服务端建档时间 | 仅溯源，不参与排序 |
| `report.generated_at` | `CompareOptions { timestamp: true }` | 报告自带生成时刻，随导出文件走 |
| `started_at_epoch_ms` / `finished_at_epoch_ms` | 后端在点击与落库时刻取值 | 历史列表「对比时间」取 `finished_at`，前端按本地时区格式化 |

`timestamp: true` 只在 `src/commands/attestation.rs` 的调用点开启；`trace-recheck` 的默认值保持 `false`，`compare.rs` 的确定性测试与 CLI 场景不受影响。

### 6. 两种复核，产出新记录而非覆盖

- **重放**：`parse_documents(存档原文)` + `compare(存档 EAR)`。结论与原记录不同即说明对比逻辑或存档有问题，是自检手段。
- **用当前基线复核**：`load_references(当前设置)` + `compare(存档 EAR)`。结论变化说明基线变了。

两者写入新记录并置 `derived_from = 原记录 id`、`recheck_kind` 区分来源；原记录不被修改或删除，避免「历史被复核结果篡改」的语义混乱。备选方案「复核结果覆盖原记录」被否决：会让审计链断裂，也无法对比前后差异。

### 7. 「最新对比」用模块级 composable，并从历史恢复

新增 `frontend/src/composables/useAttestationReport.ts`，用模块级 `ref` 持有最新报告（与 `useInferenceConfig` 同构），因此切换菜单不丢。视图挂载时若状态为空，调用 `trace_history_latest` 恢复；这与「最新对比 = 历史中最新一条」的语义统一，避免出现两套「最新」定义。

备选方案「给视图加 KeepAlive」被否决：只能解决切页，解决不了重启，且会让「最新」与「历史」仍然是两套状态。

### 8. 保留 100 条，写入时淘汰

插入新记录后在同一事务内删除完成时间最旧的第 101 条起，再回收无引用文档。不引入定时任务：写入时淘汰是 O(1) 的索引删除，比整点扫描简单，且体积上限可静态推算（100 条 × 单次证据量）。

### 9. 凭据零落盘

`infravsApiKey`、`rvsApiKey` 与探测请求携带的业务 `Authorization` 一律不入库；`reference_source` 只保存路径或 URL。落地手段：写入函数只接受显式构造的记录结构体，不接收请求结构体本身，从类型层面阻断把 `TraceReportRequest` 整体序列化的路径。

### 10. 时间戳在界面上的落点：最新对比 + 历史详情，不在列表重复

「最新对比」区域显示两个时间：`finished_at`（完成时间，本地时区到秒）与 `report.generated_at`（报告生成时间）。理由：用户问「这份结论是什么时候的」时看的是最新结果区，而历史列表已有「对比时间」列，列表不再重复展示生成时间。

- 时间来自记录本身，不在前端用 `Date.now()` 生成：重启恢复的历史必须显示原始完成时间，否则时间戳会随查看时刻漂移。
- 前端只做格式化（`Intl.DateTimeFormat` 本地时区），不做时区换算或补全缺失值；缺少时间字段时不渲染该行，不显示 `—` 占位（避免被误读为「时间未知」之外的含义）。
- 备选方案「相对时间（3 分钟前）」被否决：远程证明是审计场景，绝对时间可追溯性更重要。

### 11. 模型发现抽成共享 composable，而不是报告页各写一份

现状：`refreshModels`、`retryModelDiscovery`、在途锁 `modelDiscoveryInFlight`、节流时间戳都写在 `InferenceView.vue` 内，报告页无法复用，只能等用户先进推理页。改动：

```
useModelDiscovery.ts（新增）
  ├── refreshModels(silent)      状态迁移：loading → loaded-nonempty | loaded-empty | failed
  ├── retryModelDiscovery()      同一 10s 节流与在途锁
  └── 共享 useInferenceConfig 的 model / modelIds / modelDiscoveryState
        ├── InferenceView：保留自己的 2s proxy 轮询与配置 watch，仅调用共享函数
        └── RemoteAttestationReportView：挂载时 refreshModels()，空清单/失败时按同一节流重试
```

- 必须共享同一份状态与在途锁：两个页面各自实现会产生并发重复请求，并且出现两份「选中模型」，违反 gui-shell 关于模型清单与选中模型是单一内存态的要求。
- 报告页复用推理页的状态意味着：进入报告页触发的发现可能改变全局选中模型。行为上可接受——`replaceModelList` 只在当前选中项不在新清单时才改为首项，用户已选的模型会被保留；这一点在测试里显式覆盖。
- 失败提示分工：发现逻辑本身不弹窗，由消费方决定呈现。推理页保持现有 `message.error`；报告页用页面内状态提示（区分「发现中」「失败」「清单为空」「凭据缺失」），避免进入页面就弹错误。
- 备选方案「报告页自带一套独立发现状态」被否决：会与推理页状态分裂，且违反 gui-shell 的单一内存态约束。

### 12. 时间放摘要区、标识不截断、状态卡去掉导出

三处调整都围绕「用户在哪里看到什么」，逐条说明取舍：

- **对比时间进摘要区**：`AttestationResultTree` 增加 `comparisonTime` 入参，在结论条右侧的元信息里显示「对比时间」。时间由调用方传入（最新对比传存档记录的完成时间，历史详情传该记录的完成时间），组件不自己取当前时间——否则恢复的历史会显示成「刚刚」。缺省时显示 `—`，与既有「参考值来源 / 触发方式 / 探测标识」的占位风格一致。
- **表格外不截断**：删掉 `shortId()` 与探测标识的 `slice(0, 12)…`。跳标题的记录标识与摘要区的探测标识都是溯源用的完整值，截断后无法复制核对，收益（省一行宽）远小于代价。表格内改为两行截断（`-webkit-line-clamp`）加 `a-tooltip`：列宽不足时省略，指针指向弹出完整取值，兼顾可读与可回看。
- **移除状态卡导出动作**：概览与设置页「远端证明」卡上的导出按钮导出的是 TNG 缓存的 OHTTP keys 快照，与「远程证明报告」页的对比报告不是同一份数据，放在状态卡上容易被当成「导出对比报告」。快照导出在报告页的「查看快照」弹层里仍然保留（`RemoteReportExportAction` 组件继续服务于该入口），因此只删两处调用点，不删组件。

## Risks / Trade-offs

- **[与未归档 change 冲突]** `filter-ear-absent-baseline` 的全部任务已完成但未归档，其 delta 与本次落在同一批 spec 文件（`remote-attestation-report`、`trace-attestation-recheck`），并同样修改 `trace-recheck/src/reference/mod.rs` → 先归档它再实施本变更；若顺序相反，需要在归档时人工合并两处 delta。
- **[存档体积增长]** EAR 与 CoRIM 原文会让数据库显著大于只存报告 → 100 条上限 + 8MB 单文档上限 + 文档去重；详情页展示当前库占用，便于用户判断是否需要清空。
- **[重放结论与原文不一致]** 对比逻辑变更后重放可能给出不同结论，用户可能误读为「历史被篡改」→ 记录上标明 `recheck_kind`，并在详情页文案中区分「重放（自检）」与「当前基线复核（基线变化）」，同时保留原记录结论。
- **[数据库损坏或误删]** 历史库是唯一证据副本 → 单文件独立存储便于备份；读取失败时页面明确报错而非静默空列表，避免「以为没有记录」。
- **[启动恢复引入阻塞]** 启动时读库可能拖慢首屏 → 读取放在阻塞任务池，页面先渲染空态再回填。
- **[报告字节不再可复现]** GUI 报告带 `generated_at` 后，同一输入两次执行不再字节一致 → 可复现性只在库的默认配置下保证，符合既有 spec 对「未要求生成时间时字节一致」的表述。
- **[共享发现改变全局选中模型]** 报告页触发的发现可能改写推理页的选中模型 → `replaceModelList` 只在当前选中项不属于新清单时才回退首项；组件用例显式覆盖「推理页选中项被保留」。
- **[页面来回切换造成重复发现请求]** 报告页不在 KeepAlive 中，每次进入都会挂载 → 复用同一在途锁与 10s 节流；节流窗口内重复进入不发起请求。
- **[阻塞提示文案变化影响既有用例]** 报告页原提示「请先在密态推理调试页选择模型」与新行为矛盾 → 改为区分「发现中 / 失败 / 清单为空 / 凭据缺失」四态，并同步更新组件用例断言。

## Migration Plan

1. 首次启动时按需建库建表（`CREATE TABLE IF NOT EXISTS`），无需版本迁移脚本；库缺失等价于空历史。
2. 前端无历史数据可迁移；旧版本产生的报告本就没有原文，不做补录。
3. 回滚：移除命令注册与前端入口即可，遗留的 `attestation_history.sqlite3` 不影响其他功能；彻底回滚时删除该文件。
4. 上线后验证顺序：单次对比落库 → 重启后列表仍在 → 重放结论与原记录一致 → 用新基线复核产生新记录且原记录不变 → 第 101 条触发淘汰与文档回收。

## Open Questions

- 详情页是否需要「导出证据包」（EAR + CoRIM + 报告打包）？当前 spec 只要求导出报告与复核，证据包可作为后续增量，不影响本次数据模型。
- 保留条数是否需要在设置页暴露为可配置项？本次固定 100，若后续需要，只需在设置缓存增加一个字段。
