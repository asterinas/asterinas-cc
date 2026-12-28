# Design

## Context

现状有两条互不相通的失败状态：

- `useAttestationComparison.ts` 的 `runError`：手动与定期执行共用 `runComparison`，失败时写入；视图渲染在「最新对比」标签页内，带重试按钮。
- `useAttestationSchedule.ts` 的 `lastError`：定期 `fire()` 在 `runComparison` 失败后再次写入；视图在执行设置区下方渲染为 `scheduleNotice`（`lastError ?? lastSkipReason`）。

`lastError` 只在定期成功时清除，手动成功不触碰它，因此定期失败后手动对比成功，旧横幅仍残留。跳过原因与失败原因也共用同一提示位，但优先级导致旧失败长期盖住新的跳过原因。

地址/端口输入方面，`PortInput.vue` 的 `.port-input-error` 与 `ServiceAddressInput.vue` 的 `.subblock-warning` 都在正常文档流中，出现时撑高字段。报告页 `.config-row` 使用 `align-items: flex-end`，左侧字段变高会把右侧「服务凭据」整体下移；`EntryEditor.vue` 本机端口行使用 `align-items: center`，报错时同排开关与说明文字也会偏移；`FieldRenderer.vue` 的 `outHostPort`/`domainHostPort` 与设置页 `RemoteAttestationServiceConfig.vue` 同属 `PortInput`/`ServiceAddressInput` 使用点，存在同类高度变化。

## Goals / Non-Goals

**Goals:**
- 页面只保留一处对比提示横幅，手动与定期失败、定期跳过原因都进入该横幅。
- 任一手动或定期对比成功产出报告后清除该横幅。
- 触发方式不再影响除报告概览与历史记录触发方式列之外的控件与反馈。
- 地址/端口校验错误出现或消失时不改变相邻标签与控件的对齐和位置，全部 `PortInput`/`ServiceAddressInput` 使用位置行为一致。

**Non-Goals:**
- 不改变定期调度的前置条件检查、排期逻辑与历史落库规则。
- 不改变报告内容结构与历史记录列定义。

## Decisions

1. **失败状态单一来源：`useAttestationComparison.runError`。**
   手动与定期都经过 `runComparison`，其 catch 已覆盖两种触发方式的失败。删除 `useAttestationSchedule.lastError`，`fire()` 不再单独记录失败原因。替代方案是保留两份状态并在成功时互相同步清除，但会继续留下两处写入点和潜在不一致。

2. **提示横幅统一渲染在执行配置行（目标模型框）与报告工作区（最新对比/历史记录框）之间，与原黄色横幅位置一致。**
   横幅绑定 `runError ?? (schedule.enabled ? lastSkipReason : undefined)`，不放在「最新对比」标签页内，因此切换选项卡不改变可见性，也不按触发方式分支。横幅保留「重试」按钮，重试走手动 `compareNow()`。原「最新对比」标签页内的 `run-error` 块删除。

   间距与卡片间一致：当前 `.compare-hint` 的 `margin: -6px 0 12px` 叠加 `.settings-row` 的 `margin-bottom: 12px`，导致上间距 6px、下间距 12px 不一致。统一横幅改为上下等距（上 12px、下 12px），与相邻卡片间隔一致，去掉负外边距。

3. **跳过原因继续由调度器持有，但共用横幅并在任一方成功时清除。**
   `lastSkipReason` 保留在 `useAttestationSchedule`，`fire()` 成功产出报告时清除；手动对比成功产出报告时由视图调用调度器的清除入口。`schedule.enabled` 关闭时不再展示跳过原因，但失败横幅仍展示。

4. **成功清除时机。**
   `runComparison` 成功产出报告后显式清空 `runError`；调度器成功时清空 `lastSkipReason`。新对比开始或新失败发生时覆盖旧失败，避免残留过期原因。

5. **地址/端口错误提示脱离文档流，横向行统一顶部对齐。**
   `PortInput` 的错误文案改为定位在输入框下方、不参与高度计算；`ServiceAddressInput` 的地址错误与路径提示同样不撑高字段。需要给错误文案预留显示空间（字段容器保留固定提示行高或由现有间距承载），避免覆盖下方控件。报告页 `.config-row` 由 `align-items: flex-end` 改为 `flex-start`，`EntryEditor` 本机端口行由 `center` 改为 `flex-start`，确保同排标签与输入框始终对齐。替代方案是仅在报告页改对齐，但设置页、入口编辑与远端地址表单仍会在报错时跳动，因此统一在共用控件层修复。

## Risks / Trade-offs

- 现有组件与调度器测试按 `run-error`、`schedule-notice`、`lastError` 断言 → 更新测试到统一横幅与新的状态归属，保留失败原因、重试、跳过原因与清除时机断言。
- 横幅从「最新对比」区移到工作区上方，用户可见位置变化 → 同步更新 `docs/confidential-inference-ui-guide.md`，保持「执行设置区下方显示跳过或失败原因」描述与实现一致。
- 手动成功清除跳过原因需要视图跨模块调用 → 调度器暴露单一清除入口，避免视图直接改 ref。
- 错误文案脱离文档流后可能与下方控件重叠 → 为错误提示预留固定空间，并在报告页、设置页、入口编辑、远端地址表单逐一验证报错/恢复两种状态。
