# Design

## Context

动机见 `proposal.md - Why`，行为契约见 `specs/remote-attestation-report/spec.md` 与 `specs/gui-shell/spec.md`。

现状与约束：

- `frontend/src/views/SettingsView.vue` 的「全链路远程证明」卡直接绑定 `traceRecheck`：`traceEnabled`、`traceInfravsUrl/ApiKey`、`traceReferenceMode`、`traceBundlePath`、`traceRvsUrl/ApiKey`、`traceTenantId`、`tracePollTimeout`、`tracePollInterval`、`traceExpectedHops`、`traceAcceptAnyCert`，另有 `onImportTraceBundle()` 与 `enabledFeatureCount`。
- `frontend/src/traceRecheckConfig.ts` 的 `TraceRecheckSettings` 已覆盖全部字段，`restoredTraceRecheck` 逐字段规整，`isTraceRecheckReady` 以 `enabled` + 服务地址 + 来源是否填好判断可用性。
- 报告页已实现简化改造（工作区未提交）：删除基线管理与导入弹窗、执行设置行的启用开关与「定期对比」入口、配置弹窗关闭即保存。本变更在此之上继续搬配置。
- 设置缓存 schema 不变，`traceRecheck` 仍是同一份结构；`buildSettingsCacheSnapshot` 与 `flushSettingsCache` 不需要改动。
- 未提交的修复必须保留：`pickTraceBundlePath` 文件过滤、导入即切 `referenceMode: "bundle"`、`corims` 在 bundle 模式优先 `bundleInfo`、`referenceSourceText` 先反映当前配置。

## Goals / Non-Goals

**Goals:**

- 全链路远程证明只有一个配置入口（报告页），设置页彻底不再引用它。
- 三块配置区的排布与预览一致：无标题、证明服务在上、参考值居中、执行配置单行收尾。
- 凭据类输入统一具备明文切换能力，且切换状态不落盘。

**Non-Goals:**

- 不改 `trace-recheck` crate 与后端契约；库层仍支持平台信任库、附加根证书、放行任何证书三态，只是客户端固定选第三态。
- 不改设置缓存 schema 与 `buildSettingsCacheSnapshot` 的字段形状。
- 不改调度算法、历史库、模型发现逻辑。
- 不恢复「采集窗口 / 轮询间隔 / 证书校验」的 UI，即使将来需要也另起变更。

## Decisions

### 1. 三块配置区不加标题，靠间距与轻量容器分隔

三块都用同一层级的浅色卡片容器（`border-radius: 10px`、`background: #fff`），块间 12px 间距，不使用 `h2`。这样既满足「不要标题」，又保留视觉分组。

- 替代方案：三块合并成一张卡片加分隔线。拒绝原因：执行配置是常驻操作行，和两个配置块混在一起会让「立即对比」上方显得拥挤。

### 2. `enabled` 不再由 UI 控制，恒为 true

`restoredTraceRecheck` 固定返回 `enabled: true`，`isTraceRecheckReady` 去掉 `enabled` 判断，只判服务地址与参考值来源。旧缓存里的 `enabled: false` 会在恢复时被忽略。

- 替代方案：保留 `enabled` 字段但永远写 true。拒绝原因：留下一个永远为真的字段会让人误以为它可配置。
- 替代方案：直接把 `enabled` 从结构里删掉。拒绝原因：设置缓存 schema 与 Rust 侧序列化都带着该字段，删字段会破坏兼容；保留字段、固定取值成本更低。

### 3. 采集参数与证书信任下沉为常量默认值

`pollTimeoutSeconds` 与 `pollIntervalMs` 不再出现在 UI，`DEFAULT_TRACE_RECHECK` 仍是 10 秒 / 500 毫秒；`acceptAnyCert` 默认值改为 `true`，`restoredTraceRecheck` 对缺失字段回落该默认值。

- 取舍：这是明确的安全降级——连接仍加密，但不再校验服务端身份。已在 `specs/remote-attestation-report/spec.md` 的「证明服务配置区」要求里写明固定为放行任何证书，并在代码注释标注原因（部署环境普遍使用自签证书）。
- 替代方案：保留「接受任何证书」开关，只是默认打开。拒绝原因：用户明确要求去掉该开关。

### 4. 期望跳数固定 2 跳，界面不再提供调整入口

`DEFAULT_TRACE_RECHECK.expectedHops` 为 `2`，`restoredTraceRecheck` 一律返回 2：旧缓存里的 `null` 或其它取值都按 2 处理。报告页执行配置行只保留目标模型与定期对比，不再渲染跳数输入。

- 取舍：原先「留空 = 不判完整性」的口径随之取消，完整性一律按 2 跳判定。理由是该链路的跳数是固定的（网关 TEE + 引擎 TEE），做成可调只增加误配的可能。
- 替代方案：保留输入框但默认 2。拒绝原因：用户明确要求跳数固定、不用调。

### 5. 参考值来源用选项卡，直接绑定 `referenceMode`

选项卡复用报告页 `.report-tabs` 的下划线样式，`v-model` 直接写 `patchTraceRecheck({ referenceMode })`。两个分支都保留在 DOM 中、用 `v-if` 切换显示，未选中分支的已填内容留在 `traceRecheck` 里，切回即恢复。

- 替代方案：两个折叠面板或下拉。拒绝原因：选项卡与页面既有「最新对比 / 历史记录」一致，切换成本最低。

### 6. 导入反馈：失败就地提示，成功靠清单刷新

`importBundle()` 不变（保留既有的 `referenceMode: "bundle"` 切换）。失败时 `bundleError` 渲染在参考值配置区内；成功不再渲染「导入成功：N 个参考值文档」这类文字，改由「当前启用基线」卡片里的来源文本与文档清单刷新体现。

- 替代方案：保留成功提示行。拒绝原因：用户明确要求删掉「已读取 N 个参考值文档」那一行，成功提示与清单是同一份信息。

### 7. 凭据明文切换抽成可复用组件

新增 `SecretInput`（`frontend/src/components/SecretInput.vue`）：内部维护 `revealed` 局部 `ref`，`input[type]` 在 `password` / `text` 之间切换，右侧放眼睛按钮（`EyeOutlined` / `EyeInvisibleOutlined`）。三处使用：证明记录服务凭据、在线参考值服务 API Key。`revealed` 不写缓存、不进日志，组件卸载即丢失。

- 替代方案：在每个输入旁手写一份切换逻辑。拒绝原因：三处重复，且容易漏掉 `autocomplete="off"`、`spellcheck="false"` 这类既有属性。

### 8. 设置页删除按「模板 → 状态 → 导入逻辑 → 计数」顺序收敛

先删模板里的 `<a-card data-test="trace-recheck-card">` 整块与 `<RemoteAttestationServiceConfig>` 挂载点，再删只服务该卡的 `computed`（`traceEnabled`、`traceAcceptAnyCert`、`traceExpectedHops`、`tracePollTimeout`、`tracePollInterval`）、`onImportTraceBundle`、`traceBundleInfo/Error`、`showRemoteAttestationServiceConfig`，最后把 `enabledFeatureCount` 改为只按剩余功能卡计算。`RemoteAttestationServiceConfig.vue` 若不再被任何视图引用则一并删除。

- 替代方案：保留卡片但只读展示。拒绝原因：与「移除重复配置」的目标相悖。

### 9. 「当前启用基线」嵌进参考值配置区，并跟随选项卡切换来源

原来独立的基线卡片降级为参考值配置区内的子块：位置固定在选项卡内容下方，但内容按当前选中的来源渲染，两个来源各自一套数据源。

- 本地容器：展示刚导入容器里的文档清单（沿用现有 `bundleInfo` 优先级），导入成功后立即刷新。
- 在线服务：只展示「切到在线之后」的下一次对比从参考值服务拉回的那一份；在此之前展示「尚未拉取」占位。

RVS 那份基线不由选项卡切换时同步请求，而是跟着对比走：切到 `rvs` 时清空已展示的 RVS 基线并置为未拉取，对比完成且报告 `references.mode === "rvs"` 时写入并展示。

理由：切选项卡就发一次网络请求会让「切换来源」变成有副作用的操作，还会在服务不可达时把界面卡在错误态；而对比本身就是拉取基线的时机，用户对「下一次对比时拉」有明确预期。

- 替代方案：两个选项卡分支各渲染一份基线块。拒绝原因：数据源相同、DOM 重复，切回时还要处理闪烁。
- 替代方案：在线来源直接展示历史里最近一条 rvs 记录。拒绝原因：那是旧来源的旧数据，会让用户以为当前生效的就是它；用户明确要求「对比之前显示尚未拉取」。

### 10. 报告页的在线来源不复刻 RVS 配置，只给一行指引

「在线参考值服务」选项卡不再渲染地址 / API Key / 租户标识，只渲染一行说明：该来源使用「设置」页里的参考值服务配置。报告页通过 `traceRecheck.referenceMode` 决定对比时用哪种来源，地址与凭据仍从设置页那份配置读取。

理由：RVS 是跨功能共享资源，TNG 自己的 RA 与报告页的参考值都指向它。如果在报告页再放一份输入，就会出现两处配置同一件事、且以哪份为准说不清的问题；凭据多存一份也多一处泄露面。

- 替代方案：报告页保留输入并与设置页双向同步。拒绝原因：同步语义（谁覆盖谁）没法向用户解释清楚，还要处理并发改动。
- 替代方案：报告页只读展示当前 RVS 地址。拒绝原因：既然不可编辑，展示一行「去设置页改」比展示只读值更直接。

### 11. 设置页把 TNG 配置与 RVS 配置拆成两个独立分区

现在的 RVS 卡（`RemoteAttestationServiceConfig`）紧贴在 TNG 配置的选项卡下方，没有自己的分区边界，读起来像是 TNG 配置的一部分。改成两个并列分区：TNG 配置（标题 + 锁定/导入/导出 + 结构化/原始 JSON 选项卡）一个框，参考值服务配置一个框，后者标题与说明明确写「同时被 TNG 与远程证明报告页使用」。

理由：RVS 配置的生效范围跨两个页面，把它塞在 TNG 配置里会让人以为改了只影响 TNG；报告页那边又刚把输入去掉、改成指向设置页，设置页更要把这件事讲清楚。

- 替代方案：只加一行说明文字、不拆框。拒绝原因：说明文字在 TNG 配置块内部，仍然读作「TNG 的一部分」。
- 替代方案：把 RVS 配置挪到「功能配置」区。拒绝原因：它不属于功能开关，是 TNG 与报告页共用的基础设施配置，放在 TNG 配置旁边更符合实际关系。

## Risks / Trade-offs

- [证书信任恒为放行任何证书，属于安全降级且界面无提示] → 在 spec 中显式记录该固定策略，在代码注释与 `docs/confidential-inference-ui-guide.md` 说明；后续要恢复校验需另起变更。
- [跳数默认 2 改变判定口径] → 只在全新默认值上生效，老缓存里的 `null` 原样保留；页面输入框留空仍等于「不判完整性」，可随时退回旧行为。
- [搬运配置时误覆盖工作区未提交的修复] → 改动前记录四处修复与已完成的简化改造，改完后逐一核对，相关断言（`referenceMode === "bundle"`、`baseline-source` 含新路径、`corims` 优先 `bundleInfo`）必须继续通过。
- [设置页删除牵连「设置页跨会话缓存」行为] → 只删该卡的控件与本地状态，缓存写入仍走统一的 `buildSettingsCacheSnapshot`，`traceRecheck` 字段照常落盘。
- [凭据明文切换引入泄露面] → 只改 `type` 属性，不复制值、不写缓存；组件卸载或页面切走即回到密文。

## Migration Plan

单次前端改动，无数据迁移：

1. 抽 `SecretInput` 组件并接入报告页两处凭据输入。
2. 报告页新增三块配置区与执行行跳数，删除基线卡片导入按钮。
3. 调整 `traceRecheckConfig.ts` 默认值（`expectedHops: 2`、`acceptAnyCert: true`）与 `isTraceRecheckReady`。
4. 清理设置页卡片与相关状态，删除不再引用的组件。
5. 重写受影响测试，更新文档。
6. 回滚策略：纯前端改动，`git revert` 即可；缓存字段未变，旧版本仍能读新缓存（`enabled` 会被旧版当作开关状态，取值 true 表示启用）。
