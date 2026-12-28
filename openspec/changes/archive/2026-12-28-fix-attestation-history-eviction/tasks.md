# Tasks

## 1. 解除引用并修复淘汰/删除

- [x] 1.1 在 `src/commands/attestation_history.rs` 的 `SCHEMA` 中把 `derived_from` 外键改为 `REFERENCES trace_reports(id) ON DELETE SET NULL`，验证新库初始化测试仍通过
- [x] 1.2 在 `insert_report` 淘汰旧记录前，先将指向待淘汰记录的 `derived_from` 置空，再执行原有 DELETE，验证 `keeps_the_most_recent_records_only` 通过
- [x] 1.3 在 `delete` 删除单条记录前，将指向该记录的 `derived_from` 置空，验证 `deleting_one_record_keeps_the_others` 通过

## 2. 回归测试

- [x] 2.1 新增测试：最旧记录被 `derived_from` 引用时，插入第 101 条记录仍成功淘汰最旧记录，派生记录保留且 `derived_from` 为空（`cargo test -p confidential-inference-client attestation_history` 或项目现有 Rust 测试命令通过）
- [x] 2.2 新增测试：删除被 `derived_from` 引用的记录成功，派生记录保留且 `derived_from` 为空
- [x] 2.3 运行现有历史库相关测试与 `openspec validate fix-attestation-history-eviction --strict`，确认全部通过

## Workflow follow-up

- 代码审查通过后按项目流程归档本变更。
