# Design

## Context

动机见 `proposal.md`，行为契约见两份 delta spec（`specs/gui-shell/spec.md`、`specs/remote-attestation-report/spec.md`）。当前实现的关键约束：

- `frontend/src/configmodel.ts` 的 `parse()` 把 `rvsUrl` 固定设为 `DEFAULT_RVS_URL`；`settingsCache.ts` 解析缓存后会再覆盖回缓存值；`SettingsView.vue` 的 `applyRaw` / `onImport` 直接 `model.value = r.model!`，因此 RVS 地址被重置。
- `confidential-inference-core/src/config.rs` 的 `read_models_origin` 在 `http_proxy` 分支用 `port?` 把缺省端口当缺失返回 `None`，导致 `None => format!("{scheme}://{domain}")` 成为死代码；同文件的 `read_remote_host` 与 README 都把端口视为可选。
- `TraceRecheckSettings` 仍持久化 `acceptAnyCert` / `tenantId`，但报告页已无对应控件；`RemoteAttestationReportView.vue` 的 `importBundle` 只改内存未落盘。
- 入口 CA 受管文件存放在 `<app_data>/entry-cas/<id>.pem`，配置只保存引用；「清除配置」仅删引用，入口变化或导入/回填替换配置后旧文件留在磁盘。
- `useTngConfig` 同时暴露 `initialize`（含 rvsUrl）与 `initializeRvsUrl`，bootstrap 两条都调；缓存盐注释称「不写盘」，实际随统一 commit 写入 `tng.cacheSalt`。

## Goals / Non-Goals

**Goals:**
- 让「界面显示 / 允许的状态」「设置缓存」「后端消费」三处一致，覆盖 proposal 列出的 7 项。
- 修复均可回归测试覆盖，不改变设置缓存 `schemaVersion`、TNG 配置 JSON 结构与远程证明报告结构。

**Non-Goals:**
- 不新增入口 CA 的列表/管理页面，也不合并 `entry-cas` 与「证书管理」的 `certificates/cfca` 两套存储。
- 不回溯清理历史版本遗留的 `entry-cas` 孤儿文件（旧配置已无引用信息）。
- 不为 `acceptAnyCert` / `tenantId` 新增 UI 开关（报告页规范明确禁止证书校验开关与租户输入）。
- 不改变 `selectReferenceMode`、`toggleScheduleEnabled` 等既有落盘行为，仅补齐 `importBundle`。

## Decisions

### D1. 把 `rvsUrl` 作为 `parse()` 的显式入参，而非事后补丁

`parse(json, rvsUrl = DEFAULT_RVS_URL)`：调用方决定回退值。`settingsCache.parseSettingsCache` 传入已恢复的 `rvsUrl`（解析失败回退 `defaultModel()` 时同样写入该值）；`SettingsView` 的 `applyRaw` / `onImport` 传入 `model.value.rvsUrl`。

- 理由：把「RVS 地址不属于 TNG JSON、必须由调用方提供」写进函数签名，未来新调用点无法再次静默回退默认值。
- 备选：仅在 `SettingsView` 赋值时 `{ ...r.model!, rvsUrl: model.value.rvsUrl }`。实现更小，但 `parse` 仍会在任何新调用点埋同样的坑；否决。

### D2. `read_models_origin` 缺省或 null 端口派生 `scheme://domain`，显式非法端口仍 fail-closed

```rust
let port = match dst.get("port") {
    None | Some(Value::Null) => None,
    Some(port) => Some(port.as_u64().filter(|p| (1..=65535).contains(p))?),
};
return Some(match port {
    Some(port) => format!("{scheme}://{domain}:{port}"),
    None => format!("{scheme}://{domain}"),
});
```

- 缺省端口与 `read_remote_host`、README 的 `domain[:port]` 一致，使用 scheme 默认端口；`port: null` 与缺省同义（前端空端口即省略字段）。
- 端口非空但非法返回 `None`：与 `mapping` 分支和 `validate_user_ports` 的「非法端口拒绝」一致；正常路径下前端序列化已省略非法端口，只有手写 JSON 直接调用模型发现时才会命中。
- 备选：把非法端口也当缺省处理。会掩盖畸形配置且与 `mapping` 分支不一致；否决。

### D3. 从 `TraceRecheckSettings` 移除 `acceptAnyCert` 与 `tenantId`

- `traceRecheckConfig.ts` 删除两个字段及其恢复逻辑；`DEFAULT_TENANT_ID` 保留为模块常量。
- `useAttestationComparison.buildRequest` 与 `RemoteAttestationReportView.recheckHistory` 固定传 `acceptAnyCert: true` 与 `tenantId: DEFAULT_TENANT_ID`。
- 旧缓存字段在 `restoredTraceRecheck` 中被自然忽略，并在下一次写入设置缓存时消失（与 0.6.7 处理 `enabled` 的方式一致）。
- 理由：与 `remote-attestation-report` 现有规范（报告页不提供证书校验开关与租户输入、证书信任固定放行任何证书）一致；保留字段只会制造「持久化但不可改」的隐藏状态。

### D4. `importBundle` 先落盘，失败回滚

导入成功后记录原 `referenceMode` / `bundlePath` / `bundleInfo`，应用 `{ referenceMode: "bundle", bundlePath: path }`，`await persistReportSettings()`；失败时恢复三项并写入 `bundleError`（「保存设置失败: …」），成功才更新来源与基线展示。与 `toggleScheduleEnabled` 的「先应用再落盘、失败回滚」模式一致，保证内存与缓存不分裂。

### D5. 入口 CA 清理：新增按 ID 删除命令，由前端在引用解除时调用

- 后端：`entry_ca::remove_entry_ca(app_data, id)` 复用与 `resolve_entry_ca` 相同的 64 位小写十六进制 ID 校验，删除 `entry-cas/<id>.pem`；文件不存在视为成功（幂等）；其它 IO 错误返回可诊断信息。新增 Tauri 命令 `remove_entry_ca` 并在 `src/lib.rs` 注册。
- 前端清理触发点（均 best-effort，`console.error` 记录，不阻塞、不回滚配置）：
  1. `EntryEditor`「清除配置」：先取 `entry.entryCa.id`，删除引用后调用 `removeEntryCa(id)`。
  2. 统一 commit 成功落盘后（离开设置页、窗口失焦、关闭窗口）：按最终模型判断 `entry.entryCa.origin` 是否仍匹配当前入口 origin；不匹配时删除引用并清理旧文件。输入过程中的域名/端口中间态不触发清理，用户改回原地址后引用与文件仍可用。
  3. `SettingsView` 导入 / 回填替换配置：记录替换前 `model.value.ingress.entryCa?.id`，替换后若新配置未引用同一 ID 则调用清理。
- 理由：不引入「入口 CA 管理页」，保持 `entry-cas` 与「证书管理」相互独立的既有边界，同时保证单 ingress 约束下引用解除即释放文件。

### D6. 注释与恢复路径收敛

- 修正 `useCacheSaltConfig.ts` 顶部注释与 `SettingsView.vue` 盐配置注释：策略即时下发反代、不触发 TNG dirty 与重启，但会随统一 commit 写入设置缓存 `tng.cacheSalt`。
- 删除 `SettingsRestoreTarget.initializeRvsUrl`、`useTngConfig.initializeRvsUrl` 及 `App.vue` / `settingsLifecycle.ts` 对应调用；`parseSettingsCache` 已把 `rvsUrl` 写入恢复出的配置模型，`initialize(config)` 内部 `markSaved()` 同时重置 rvsUrl 基线。`initializeRvsApiKey` 保留（字段不在 `ConfigModel` 内）。

### D7. UI 调整遗留冗余代码的清理边界

只删除「无任何引用」的代码与样式：组件（`StatusCard.vue`）、前端封装与后端命令（`get_call_collection_status` 链路）、未使用类型导出、以及 `theme.css` 与组件 scoped 样式中既无模板字面量引用、也无动态类名前缀或 Vue 过渡名可生成的规则。Ant Design Vue 运行时生成的类名（`ant-*`，如 `.ant-card-body`、`.ant-tabs-content`）以及由模板字符串生成的动态类（`ingress-card-${state}`、`ingress-dot-${state}`、`tool-step-${status}`）即使源码中没有字面量也保留。

## Risks / Trade-offs

- [旧缓存 `acceptAnyCert: false` 被忽略，严格校验环境变为放行任何证书] → 这是报告页规范的既定行为（界面无开关、证书信任固定放行）；在迁移说明中写明，若有严格校验需求走后续显式配置设计而非保留隐藏字段。
- [导入/回填时清理旧入口 CA 文件，若用户随后回滚操作想再用旧 CA 需重新选择文件] → 清理只在引用确实解除时发生；重新选择同一证书会按内容摘要重建同一受管文件（幂等）。
- [将来若恢复多 ingress，按当前单 ingress 判断「不再引用」可能误删] → 代码中清理判断以「新模型中是否仍有任一 ingress 引用该 ID」实现，保留扩展余地。
- [用户逐字符编辑域名/端口时中间态触发 CA 清理] → 清理从响应式 origin 监听移到统一 commit 落盘成功后执行，输入过程只保留引用；最终 origin 仍不匹配才删除。
- [前端删除命令失败留下孤儿文件] → 记录诊断信息不阻塞；文件本身不参与运行，不影响功能。

## Migration Plan

- 无需数据迁移或 `schemaVersion` 变更：旧缓存里的 `traceRecheck.acceptAnyCert` / `tenantId` 被忽略并在下一次设置缓存写入时自然移除。
- 回滚：各修复相互独立，可单独回退；`remove_entry_ca` 命令新增不影响旧调用方。

## Open Questions

（无）
