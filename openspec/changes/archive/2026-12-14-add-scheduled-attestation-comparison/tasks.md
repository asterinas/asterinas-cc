# Tasks

## 1. 后端触发方式与定期记录查询

- [x] 1.1 `src/commands/attestation.rs` 的 `TraceReportRequest` 增加 `trigger` 字段（camelCase，缺失按 `manual`，只接受 `manual` / `scheduled`，其余返回明确错误），`build_record()` 改用请求值而不再硬编码。验证：`cargo test --lib attestation` 覆盖「缺省为 manual」「scheduled 落库为定期」「非法值被拒绝且不写库」三个用例。
- [x] 1.2 `src/commands/attestation_history.rs` 增加按完成时间取最近一条定期记录摘要的只读查询，并新增对应 Tauri 命令与 `frontend/src/tauri.ts` 封装；同时更新 `NewReport::trigger` 与表字段的注释（不再是预留）。验证：`cargo test --lib attestation_history` 覆盖「无定期记录返回空」「多条时取完成时间最新」「手动记录不参与选取」。

## 2. 调度配置与下次执行时间计算

- [x] 2.1 新增 `frontend/src/attestationSchedule.ts`：`AttestationScheduleSettings` 类型、默认值（停用 / 间隔 30 分钟 / 每日 09:00）、逐字段规整函数与 `nextRunAt(settings, now)` 纯函数（间隔以传入锚点为基准，每日按本地时区当天未过取当天、已过取次日）。验证：新增 `frontend/src/attestationSchedule.test.ts`，`cd frontend && npx vitest run src/attestationSchedule.test.ts` 覆盖两种方式、跨天、锚点推进与非法字段回落。

## 3. 共享对比执行入口

- [x] 3.1 把 `RemoteAttestationReportView.vue` 里的 `runComparison()` 提取为 `frontend/src/composables/useAttestationComparison.ts`：接收 `trigger` 参数并透传给 `traceReport`，保留 single-flight 标志与失败原因状态，视图改为调用该入口。验证：`cd frontend && npx vitest run src/views/RemoteAttestationReportView.component.test.ts` 现有用例全绿，且新增用例断言手动对比请求携带 `trigger: "manual"`。
- [x] 3.2 在 `frontend/src/tauri.ts` 的 `TraceReportRequest` 增加 `trigger: "manual" | "scheduled"`，并复用既有的 `TraceHistoryTrigger` 类型。验证：`cd frontend && npm run typecheck` 通过，且 `src/tauri.test.ts` 中请求封装用例仍通过。

## 4. 设置缓存持久化

- [x] 4.1 `frontend/src/settingsCache.ts` 与 `frontend/src/tauri.ts` 的缓存负载增加 `attestationSchedule` 字段：快照写入当前配置，恢复时逐字段校验回落、整块缺失用默认值，`schemaVersion` 保持 1。验证：`cd frontend && npx vitest run src/settingsCache.test.ts` 覆盖「往返一致」「字段缺失/非法回落」「旧缓存无该字段时默认停用」。

## 5. 调度器

- [x] 5.1 新增 `frontend/src/composables/useAttestationSchedule.ts`：模块级单例，暴露 `start()` / `stop()` / `apply(settings)` / `nextDueAt` / `lastOutcome` / `lastSkipReason`；内部用墙钟截止时间 + `setTimeout` 重算，到点执行前置条件检查（启用、参考值来源、网关端口、模型、业务凭据，模型为空先触发一次模型发现），不满足则记录跳过原因并顺延，满足则调用共享入口并以 `scheduled` 触发；进程内结果优先于历史恢复。验证：新增 `frontend/src/composables/useAttestationSchedule.test.ts`，用 vitest 假时钟覆盖「按时触发一次并重排」「前置条件不满足跳过且不调用对比」「对比进行中跳过」「停止后不再触发」。
- [x] 5.2 `frontend/src/App.vue` 在设置恢复完成后启动调度器、卸载时停止，并把 `attestationSchedule` 加入关闭流程的设置缓存快照。验证：`cd frontend && npx vitest run src/App.component.test.ts` 断言关闭快照包含该字段且默认停用；手工确认启动日志无调度器报错。

## 6. 报告页接线

- [x] 6.1 让「对比设置」面板可用：启用开关、执行方式、频率（15 / 30 / 60 / 自定义分钟数）、每日时刻、核验模式与启用基线回显，保存后写入共享配置并立即 flush 一次设置缓存，失败提示但不回滚。验证：`cd frontend && npx vitest run src/views/RemoteAttestationReportView.component.test.ts` 新增用例覆盖「保存后配置生效并调用 flush」「自定义间隔非法输入不保存」「取消不改变配置」。
- [x] 6.2 状态栏绑定调度状态：未启用显示「定期对比未开启」且频率/下次执行为占位；启用后显示执行频率、按本地时区精确到秒的下次执行、上次定期对比结论与跳过原因，非通过/不完整做视觉标注且不弹窗。验证：同一测试文件新增用例覆盖未启用、已启用、跳过原因、非通过标注四种渲染。

## 7. 文档

- [x] 7.1 更新 `docs/confidential-inference-ui-guide.md` 第 2.4 节：删除「定期对比待后续接入」，补充两种执行方式、状态栏四项含义、「客户端运行期间有效」边界、跳过与失败不落库的说明，以及触发方式「定期」已启用。验证：通读该节，确认与 `openspec/specs/remote-attestation-report/spec.md` 的措辞一致且无残留「待接入」。

## 8. 集成验证

- [x] 8.1 全量回归：`cargo test`、`cd frontend && npm run test`、`npm run typecheck`、`npm run lint` 全部通过。验证：四条命令退出码为 0。
- [ ] 8.2 端到端手测：启用每 1 分钟间隔，保持客户端运行并切到其他菜单，确认到点自动产出历史记录且触发方式显示「定期」；停用后不再产生新记录；关闭并重启客户端后配置仍在、状态栏显示上次定期结论。验证：历史列表与状态栏截图核对。

## Workflow follow-up

- 项目评审通过后归档该 change。
- 归档后确认主规格 `openspec/specs/remote-attestation-report/spec.md` 已合入新增与修改的需求。
