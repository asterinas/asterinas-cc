# Proposal

## Why

远程证明报告页把对比失败提示拆成了两套：手动对比失败显示在「最新对比」区的 `runError`，定期对比失败显示在执行设置区下方的 `lastError`。两套状态互不清除，导致定期失败后手动对比已经成功、页面仍挂着旧的失败横幅；定期与手动在提示控件、清除时机上表现不一致，用户无法按同一规则理解失败反馈。

此外，`PortInput` 与 `ServiceAddressInput` 的校验错误文案在正常文档流中撑高字段，报告页「证明服务配置」的横向行使用底部对齐，端口报错后右侧「服务凭据」标签与输入框被推下，出现错位；其他使用这两个输入控件的表单也存在同类风险。

## What Changes

- 合并手动与定期对比的失败横幅为一个共享提示，不再按触发方式分两处展示。
- 任一手动或定期对比成功产出报告后，清除该共享失败提示；新的失败覆盖旧提示。
- 定期对比因前置条件不满足而跳过的原因与失败提示使用同一提示位，后续任一对比成功同样清除，避免残留过期提示。
- 定期与手动的区别只保留在报告标题与历史记录的触发方式列，其余控件与反馈不区分触发方式。
- 移除调度状态中独立的失败原因字段，统一由对比执行入口维护失败状态。
- 修复地址/端口校验错误导致的布局错位：错误文案显示在对应控件下方但不撑高字段、不移动同排标签与相邻控件；覆盖 `PortInput` 与 `ServiceAddressInput` 的全部使用位置（报告页证明服务配置、设置页参考值服务配置、入口编辑本机端口、远端地址表单）。

## Capabilities

### New Capabilities

无。

### Modified Capabilities

- `remote-attestation-report`: 对比失败/跳过提示统一为一个共享横幅，任一手动或定期对比成功都会清除该提示；触发方式不再影响除报告标题与历史记录列之外的控件行为。地址与端口校验错误不破坏相邻控件布局。

## Impact

- `frontend/src/composables/useAttestationComparison.ts`：作为手动与定期共用的失败状态来源。
- `frontend/src/composables/useAttestationSchedule.ts`：移除独立失败字段，仅保留跳过原因。
- `frontend/src/views/RemoteAttestationReportView.vue`：合并两处错误横幅为一个共享提示位；调整证明服务配置行对齐。
- `frontend/src/components/PortInput.vue`、`frontend/src/components/ServiceAddressInput.vue`、`frontend/src/assets/theme.css`：错误提示不再撑高字段或破坏相邻控件对齐。
- `frontend/src/components/EntryEditor.vue`、`frontend/src/components/FieldRenderer.vue`、`frontend/src/components/RemoteAttestationServiceConfig.vue`：核对并适配错误提示布局，覆盖全部 URL/端口输入位置。
- 前端组件与调度器测试、`docs/confidential-inference-ui-guide.md`。
