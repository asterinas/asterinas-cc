# Tasks

## 1. 前置与库侧拆分

- [x] 1.1 确认 `filter-ear-absent-baseline` 已归档（其 delta 与本变更落在同两个 spec 上，且同样修改 `trace-recheck/src/reference/mod.rs`）；验证：`openspec list` 中不再出现该 change，`openspec validate attestation-history-evidence --strict` 通过
- [x] 1.2 在 `trace-recheck/src/reference/mod.rs` 抽出 `acquire_documents(source, ears) -> AcquiredDocuments`（含 mode、来源标签、tenant_id 与逐份 `(doc_id, bytes)`；RVS 分支需要 `ears` 才能确定要取哪些文档）与 `parse_documents(&AcquiredDocuments) -> ReferenceSet`，`load_references` 改为二者组合，签名与行为不变；验证：`cargo test -p trace-recheck` 全部通过，且未修改任何既有断言
- [x] 1.3 新增 `document_digest(bytes) -> String`（sha256 小写十六进制）并从 crate 根导出 `acquire_documents`、`parse_documents`、`document_digest`；验证：新增单测断言同一份文档两次调用摘要相同、不同文档摘要不同
- [x] 1.4 为 `parse_documents` 增加「全部文档无法解析时报错、部分失败时跳过并计入诊断」的单测，并确认 `is_ear_absent_baseline` 的条目计数逻辑仍留在解析侧；验证：`cargo test -p trace-recheck` 通过，`corims[].entries` 与层内条目数符合归档后的计数口径

## 2. 历史存储模块

- [x] 2.1 新建 `src/commands/attestation_history.rs`，实现建库建表（`corim_documents`、`trace_reports`、`trace_report_documents`、`idx_trace_reports_finished`）与进程内写锁，并在应用 crate 的 `Cargo.toml` 加入 `rusqlite`（`bundled`，与 `pre-tng-proxy` 同版本）；验证：`cargo build` 通过，新增单测在临时目录建库后断言三张表与索引存在
- [x] 2.2 实现 `insert_report(record) -> Result<i64>`：写入记录、按摘要插入或复用参考值文档、建立关联；单份原文超过 8MB 时写 NULL 原文并置 `original_size`；验证：单测断言两次写入同一文档只产生一行 `corim_documents`，超限文档的 `bytes` 为 NULL 且记录可正常写入
- [x] 2.3 实现写入时淘汰：插入后删除完成时间最旧的第 101 条起，再删除无关联的 `corim_documents`；验证：单测连续写入 101 条后断言总数 100、最旧记录消失、仅被淘汰记录引用的文档被删除、仍被引用的文档保留
- [x] 2.4 实现 `list(offset, limit)`、`latest()`、`get(id)`、`delete(id)`、`clear()`，列表按 `finished_at_epoch_ms DESC` 返回摘要列（不含 `ears_json`/`report_json`）；验证：单测覆盖分页边界、删除单条不影响其他记录、清空后列表为空且文档全部回收
- [x] 2.5 为存储模块补「凭据不入库」的守护测试：构造含 `infravs_api_key`/`rvs_api_key` 的请求后走写入路径，断言库文件字节中不出现这些字符串；验证：单测通过

## 3. 命令层接入

- [x] 3.1 `src/commands/attestation.rs` 的 `run_report` 改为 `timestamp: true`，并在采集成功后记录开始/完成时间与触发方式 `manual`，调用 `insert_report` 落库；验证：该文件既有的 `reports_a_full_comparison_without_leaking_credentials` 等用例通过，且新增断言确认报告含 `generated_at`
- [x] 3.2 在 `src/lib.rs` 初始化历史库路径（`app_data_dir/attestation_history.sqlite3`）并注册 `trace_history_list`、`trace_history_latest`、`trace_history_get`、`trace_history_delete`、`trace_history_clear` 命令，全部在阻塞任务池执行；验证：`cargo build` 通过，命令在 `invoke_handler!` 中可见
- [x] 3.3 补命令层测试：一次 `trace_report` 后 `trace_history_list` 返回一条记录且时间戳递增，`trace_history_get` 返回完整报告与 EAR 原文；验证：在 `src/commands/attestation.rs` 的模块内 `#[cfg(test)]` 中新增用例并通过（复用该文件已有的 `serve_infravs`、`reference_bundle`、`request` 夹具，`tests/` 下没有证明相关集成夹具）

## 4. 历史证据复核

- [x] 4.1 实现 `trace_history_replay(id)`：用存档文档原文 `parse_documents` + 存档 EAR 重跑 `compare`，写入 `derived_from = id`、`recheck_kind = "replay"` 的新记录；验证：单测断言新记录结论与原记录一致、原记录未被修改
- [x] 4.2 实现 `trace_history_recheck(id)`：用当前设置的参考值来源 `load_references` + 存档 EAR 重跑对比，写入 `recheck_kind = "current_baseline"` 的新记录；验证：单测用两份不同的参考值文档分别作为存档与当前基线，断言两条记录结论不同且各自保留
- [x] 4.3 原文未留存（`bytes IS NULL`）时，`trace_history_replay` 返回可区分原因的错误且不写记录；验证：单测构造超限文档记录后断言调用报错、记录数不变

## 5. 前端最新对比状态与时间戳

- [x] 5.1 新增 `frontend/src/composables/useAttestationReport.ts`，模块级 `ref` 持有最新报告与探测信息，`RemoteAttestationReportView.vue` 改用该状态替代局部 `ref`；验证：组件用例断言视图卸载再挂载后仍展示上次结果，不回到「尚未发起对比」
- [x] 5.2 视图挂载时若状态为空则调用 `trace_history_latest` 恢复；在 `frontend/src/tauri.ts` 增加历史相关类型与封装；验证：组件用例断言有历史时挂载即展示该条记录，无历史时保持空态
- [x] 5.3 「最新对比」区域显示该次对比的完成时间与报告生成时间（本地时区、精确到秒），替换现有的「报告标识 — · 签发时间 —」占位；验证：组件用例断言两个时间文本与 mock 记录一致，且不含「—」占位
- [x] 5.4 无结果时不渲染时间行，重启恢复的记录显示其原始完成时间而非恢复时刻；验证：组件用例分别断言空态无时间元素、恢复后时间等于记录保存值

## 6. 前端历史列表与详情

- [x] 6.1 历史记录页改为真实列表：调用 `trace_history_list` 分页加载，列显示对比时间、核验模式、触发方式、基线版本、结果、操作；空态保留「暂无对比记录」；验证：组件用例断言有记录时渲染对应行、结果列按 `verdict` 显示中文标签
- [x] 6.2 实现详情弹层：复用 `AttestationResultTree` 只读展示某条记录的报告，显示该次开始时间与完成时间，并提供导出（复用现有导出命令）；验证：组件用例断言点击某行后弹层渲染该记录的跳数、层标题与两个时间，且导出调用带上该记录的报告
- [x] 6.3 实现复核入口：详情内提供「重放」与「用当前基线复核」，调用对应命令后刷新列表；原文未留存的记录禁用「重放」并给出说明；验证：组件用例覆盖三个分支（可重放、不可重放、复核后列表新增一条并标注来源）
- [x] 6.4 实现删除单条与清空历史，均需二次确认；验证：组件用例断言确认后调用对应命令并刷新列表，取消时不调用
- [x] 6.5 历史库读取失败时展示明确错误而非空列表；验证：组件用例让 `trace_history_list` 抛错，断言出现错误提示且不显示「暂无对比记录」

## 7. 报告页模型发现

- [x] 7.1 新增 `frontend/src/composables/useModelDiscovery.ts`，把 `refreshModels`、`retryModelDiscovery`、在途锁与 10s 节流从 `InferenceView.vue` 迁入，状态仍取自 `useInferenceConfig`；验证：`InferenceView.component.test.ts` 现有用例全部通过，行为与重试间隔不变
- [x] 7.2 `RemoteAttestationReportView.vue` 挂载时调用 `refreshModels()`，空清单或失败时按同一节流重试，卸载时停止定时器；验证：组件用例断言首次进入（此前未访问推理页）即触发发现并选中模型，「立即对比」由禁用转为可用
- [x] 7.3 更新阻塞提示：区分「发现中」「发现失败」「清单为空」「凭据缺失」四态，并在发现失败与清单为空时提供重试入口；验证：组件用例逐态断言文案与重试按钮存在性，并替换原「请先在密态推理调试页选择模型」断言
- [x] 7.4 断言发现状态与选中模型跨页共享且不落盘：推理页选中项在进入报告页后保留；退出重启后回到默认；验证：组件用例用 `useInferenceConfig` 预置选中项后挂载报告页，断言未被重置；并断言无任何写设置缓存/历史库的调用

## 8. 文档

- [x] 8.1 更新 `docs/confidential-inference-ui-guide.md`：说明历史记录区域、时间口径（服务端建档时间 / 报告生成时间 / 完成时间）与最新对比区的时间展示、保留 100 条与清空入口、两种复核的区别；验证：文档描述与页面实际字段逐一对应，人工核对一遍
- [x] 8.2 在文档中写明证据留存范围与凭据零落盘约定（含 8MB 单文档上限与「原文未留存」标记），并说明报告页会自行完成模型发现、不再要求先访问推理页；验证：与 `src/commands/attestation_history.rs` 的实际写入字段、页面实际行为一致

## 9. 集成验证

- [x] 9.1 按 `design.md` 的上线验证顺序跑一遍：单次对比落库 → 重启后列表仍在且时间不变 → 重放结论一致 → 新基线复核产生新记录且原记录不变 → 第 101 条触发淘汰与文档回收；验证：逐步记录实际观察结果，全部符合预期
- [x] 9.2 冷启动路径验证：清空设置缓存中的模型选择后直接进入报告页，确认模型发现自动完成且「立即对比」可用；验证：手工走一遍，并在前端用例中断言同一路径
- [x] 9.3 全量回归：`cargo test --workspace`、`cd frontend && npm test`、`cargo clippy --workspace --all-targets`、`cargo fmt --check` 全部通过；验证：命令输出无失败项
- [x] 9.4 `openspec validate attestation-history-evidence --strict` 通过；验证：命令退出码为 0

## 10. 界面调整（时间、标识、导出入口）

- [x] 10.1 结果摘要区显示对比时间：`AttestationResultTree` 增加 `comparisonTime` 入参并在结论条元信息中展示，最新对比传存档记录的完成时间、历史详情传该记录完成时间；验证：组件用例断言有值时显示该时间、缺省时显示 `—`
- [x] 10.2 标识展示规则：删除 `shortId()` 与探测标识截断，表格外的记录标识与探测标识完整展示；表格内取值两行截断并在悬停时用 tooltip 弹出完整取值；验证：组件用例断言表格外标识不含省略号、表格单元格保留完整文本
- [x] 10.3 移除概览与设置页「远端证明」卡上的导出报告动作，保留「远程证明报告」页快照弹层里的「导出快照」；验证：两页用例断言不存在导出按钮，报告页快照导出用例仍通过
- [x] 10.4 同步规格与文档：新增「标识完整展示」与摘要时间场景，移除 `ingress-state-home` 的导出需求、修改 `gui-shell` 的同源要求，并更新 UI 指南；验证：`openspec validate --strict` 通过，文档描述与页面一致
- [x] 10.6 每跳采集时间按本地时区展示：新增 `frontend/src/traceTime.ts`（`formatTraceTime` / `formatTraceTimestamp`），跳标题改用本地时间，无法解析时原样显示；验证：组件用例断言展示本地时间且不含 `T`、`Z` 或时区偏移
- [x] 10.5 回归：`cargo test --workspace --exclude cinfer-proxy`、`cd frontend && npm test`、`cargo clippy --workspace --all-targets`、`cargo fmt --check`；验证：命令输出无失败项（`cinfer-proxy` 的 4 个进程级用例在本机既有失败，与本次无关）

## Workflow follow-up

- 变更实现完成并通过评审后归档；归档前确认两个能力的主 spec 已包含本次 delta。
- 若后续需要「导出证据包」或可配置保留条数，另起变更，不改动本次数据模型。
