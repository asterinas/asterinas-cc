# Design

## Context

`src/commands/attestation_history.rs` 使用 SQLite 单库保存对比历史。`trace_reports.derived_from` 是指向 `trace_reports(id)` 的外键，没有删除动作；`PRAGMA foreign_keys = ON` 在每次打开连接时开启。重放与复核写入的新记录通过 `derived_from` 指向原记录，而淘汰逻辑（`insert_report`）与单条删除（`delete`）直接 `DELETE FROM trace_reports`。当被引用的旧记录被删除时外键约束失败，事务回滚，导致后续写入持续失败。

旧库已由 `CREATE TABLE IF NOT EXISTS` 创建，单纯修改 schema 不会影响已有用户数据库。

## Goals / Non-Goals

**Goals:**
- 淘汰最旧记录与删除单条记录在存在 `derived_from` 引用时成功执行。
- 派生记录保留，`derived_from` 置空。
- 新库 schema 与行为一致，旧库无需迁移或重建。

**Non-Goals:**
- 不改变历史记录保留上限、排序规则与文档回收逻辑。
- 不引入数据库迁移框架。
- 不修改前端展示与接口。

## Decisions

**删除前解除引用，而不是仅依赖 schema 的 `ON DELETE SET NULL`。**
- 在淘汰用的 `DELETE` 前执行 `UPDATE trace_reports SET derived_from = NULL WHERE derived_from IN (待删 id 子查询)`；单条 `delete()` 前执行 `UPDATE trace_reports SET derived_from = NULL WHERE derived_from = ?1`。
- 原因：旧库表已存在且无迁移机制，只改 `CREATE TABLE` 对旧库无效；删除前解除引用对旧库、新库都生效，改动最小。
- 新库 schema 同步改为 `derived_from INTEGER REFERENCES trace_reports(id) ON DELETE SET NULL`，保持声明与行为一致。

**不重建旧表做 schema 迁移。**
- 重建表涉及事务、索引重建与失败恢复，收益仅为让 schema 声明与行为一致；删除前解除引用已覆盖行为，风险更低。

**同事务内执行。**
- 解除引用与删除放在既有事务中，保持原子性，失败整体回滚。

## Risks / Trade-offs

- [引用被置空后丢失与原记录的关联] → 派生记录自身内容与结论保留，历史展示中不再显示原记录编号；这是被引用记录已不存在的必然结果。
- [旧库 schema 仍无 `ON DELETE SET NULL`] → 应用层所有删除路径（淘汰、单条删除）均先解除引用；若未来新增删除路径需沿用同一约定。
- [并发写入] → 既有全局历史库锁与事务已串行化写入，不引入新的并发问题。

## Migration Plan

无需数据迁移。发布后旧库在首次淘汰或删除被引用记录时自动按新逻辑成功执行。
