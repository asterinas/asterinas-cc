# Proposal

## Why

定期对比开启后（最短 1 分钟一次），历史记录达到 100 条上限开始淘汰最旧记录时，若该旧记录被重放或复核产生的记录通过 `derived_from` 引用，SQLite 会报 `FOREIGN KEY constraint failed`（`淘汰旧证明记录失败`）。写入事务整体回滚，后续每次对比都失败，远程证明对比功能不可用。

## What Changes

- 淘汰旧记录与删除单条记录前，先解除指向待删记录的 `derived_from` 引用（置空），再执行删除。
- 新库 schema 为 `derived_from` 外键补充 `ON DELETE SET NULL`；已有用户库通过删除前解除引用的兼容逻辑生效，不要求重建数据库。
- 补充单测：最旧记录被重放/复核记录引用时仍可正常淘汰；被引用记录可正常删除，引用记录的 `derived_from` 置空。

## Capabilities

### New Capabilities

无。

### Modified Capabilities

- `remote-attestation-report`: 「历史记录保留与清理」需求补充被复核记录引用时的淘汰与删除行为，明确引用不会阻塞清理，删除后引用置空。

## Impact

- `src/commands/attestation_history.rs`：schema、`insert_report` 淘汰逻辑、`delete` 逻辑与测试。
- 无前端接口变更，无数据库文件格式破坏性变更。
