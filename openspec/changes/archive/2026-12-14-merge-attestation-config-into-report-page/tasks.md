# Tasks

前置说明（不在本次任务范围内，已在工作区实现）：基线管理与导入弹窗的移除、执行设置行的启用开关与「定期对比」入口、对比配置弹窗精简与关闭即保存，以及 `pickTraceBundlePath` / 导入切 `referenceMode` / `corims` 优先级 / `referenceSourceText` 四处修复。实现下列任务时不得回退这些行为。

## 1. 凭据明文切换组件

- [x] 1.1 新增 `frontend/src/components/SecretInput.vue`：`type` 在 `password` / `text` 之间切换，右侧眼睛按钮（`EyeOutlined` / `EyeInvisibleOutlined`），保留 `autocomplete="off"`、`spellcheck="false"`、`autocapitalize="off"`，并透传 `value` / `update:value` / `disabled` / `placeholder`；验证：新增组件单测覆盖「默认密文 → 点击变明文 → 再点回密文」
- [x] 1.2 确认明文状态为组件局部 `ref`，不写入设置缓存与日志；验证：测试断言切换后 `flushSettingsCache` 未被额外调用，且组件卸载重挂后 `type` 回到 `password`

## 2. 报告页三块配置区

- [x] 2.1 在 `RemoteAttestationReportView.vue` 顶部按「证明服务配置 → 参考值配置 → 执行配置」插入三块无标题卡片，替换现有执行设置行的位置；验证：测试断言三块的 DOM 顺序，且三块内都不存在 `h2`/标题元素
- [x] 2.2 实现证明服务配置区：服务地址与凭据两栏绑定 `patchTraceRecheck({ infravsUrl })` / `({ infravsApiKey })`，凭据使用 `SecretInput`；不渲染启用开关、采集窗口、轮询间隔与证书校验控件；验证：测试断言 `[data-test=trace-enabled]`、`[data-test=trace-poll-timeout]`、`[data-test=trace-poll-interval]`、`[data-test=trace-accept-any-cert]` 均不存在，输入服务地址后 `traceRecheck.infravsUrl` 更新
- [x] 2.3 实现参考值配置区的选项卡：`本地参考值容器` / `在线参考值服务`，切换写 `referenceMode`；本地分支为只读容器路径 + 「导入容器」（复用 `importBundle()`），在线分支**只渲染一行提示**说明该来源使用「设置」页的参考值服务配置，不再有地址 / API Key / 租户标识输入；验证：测试断言在线分支不存在 `[data-test=trace-rvs-url]`、`[data-test=trace-rvs-key]`、`[data-test=trace-tenant]`，提示文案指向设置页，点击导入容器触发 `pickTraceBundlePath`
- [x] 2.4 导入反馈按新规则落位：失败提示渲染在参考值配置区内，删除「导入成功：N 个参考值文档」提示；验证：测试断言导入失败时错误出现在参考值配置区、成功时不存在 `[data-test=import-success]` 且参考值文档清单已刷新
- [x] 2.5 把执行配置行按「目标模型 → 定期对比开关与状态」重排，不提供跳数输入（期望跳数固定 2）；验证：测试断言两者同一行且顺序正确，`[data-test=trace-expected-hops]` 不存在
- [x] 2.6 把「当前启用基线」从独立卡片改为参考值配置区内的子块：位置固定在选项卡内容下方，内容跟随当前来源——本地容器显示容器内文档清单，在线服务在未拉取时显示「尚未拉取」占位；同时删除其导入按钮；验证：测试断言切到在线后不再出现本地文档行、显示尚未拉取占位，`[data-test=import-baseline]` 不存在，导入入口只在本地容器选项卡里出现一次
- [x] 2.7 实现 RVS 基线生命周期：切到在线来源时清空已展示的 RVS 基线并置为未拉取，对比完成且报告 `references.mode === "rvs"` 时写入；验证：测试断言切到在线后未对比时为空态，完成一次 rvs 对比后显示该报告的参考值文档，再切到本地再切回在线时重新回到未拉取
- [x] 2.8 把配置弹窗底部两条说明合并成一行：`关闭即保存；仅客户端运行期间生效，重启后重新排期，不补跑。`；验证：测试断言弹窗内只有一条说明文本且包含「关闭即保存」，不再出现「周期非法时弹窗不会关闭」与「不补跑已错过的时点」两段长文案

## 3. 默认值与可用性判定

- [x] 3.1 把 `DEFAULT_TRACE_RECHECK.expectedHops` 改为 `2`、`acceptAnyCert` 改为 `true`，`restoredTraceRecheck` 对 `enabled` 固定返回 `true`、`acceptAnyCert` 缺失时回落 `true`；验证：`traceRecheckConfig` 单测断言默认值，以及旧缓存 `{ enabled: false, acceptAnyCert: undefined }` 恢复后为 `true` / `true`
- [x] 3.2 恢复缓存时把 `expectedHops` 一律固定为 2；验证：单测断言 `{ expectedHops: null }` 与 `{ expectedHops: 3 }` 恢复后都是 `2`，缺字段时也是 `2`
- [x] 3.3 `isTraceRecheckReady` 去掉 `enabled` 判断，只判服务地址与当前来源是否填好；验证：单测覆盖「enabled 为 false 但地址与来源齐全时仍为 ready」

## 4. 设置页清理

- [x] 4.1 删除 `SettingsView.vue` 中 `data-test="trace-recheck-card"` 整块模板；验证：测试断言设置页不存在 `[data-test=trace-recheck-card]`、`[data-test=trace-enabled]`、`[data-test=trace-rvs-url]`
- [x] 4.2 删除只服务该卡的状态与逻辑（`traceEnabled`、`traceAcceptAnyCert`、`traceExpectedHops`、`tracePollTimeout`、`tracePollInterval`、`traceBundleInfo/Error`、`onImportTraceBundle`），把 `enabledFeatureCount` 改为只统计剩余功能卡；验证：`npm run typecheck` 无未使用符号报错，设置页测试断言计数不再随全链路远程证明变化
- [x] 4.3 确认 `RemoteAttestationServiceConfig.vue` 的归属：它承载的是 TNG 自身的参考值服务配置（`model.rvsUrl` / `rvsApiKey`），不属于全链路远程证明卡，因此保留组件与它在设置页的挂载；验证：设置页仍渲染「远程证明服务配置」卡，锁定/解锁用例继续通过
- [x] 4.4 把设置页的 TNG 配置与参考值服务配置拆成两个并列的独立分区：TNG 配置（标题 + 配置锁定 / 导入导出 + 结构化 / 原始 JSON 选项卡）一个框，`RemoteAttestationServiceConfig` 一个框，后者标题与说明写清「同时被 TNG 与远程证明报告页使用」；验证：测试断言两个分区各有标题且 RVS 卡不在 TNG 配置框内部，配置锁定时两处输入都被禁用

## 5. 文档

- [x] 5.1 重写 `docs/confidential-inference-ui-guide.md` 中设置页功能卡段落：删除全链路远程证明卡描述，改为指引到报告页；验证：文档中不再出现「设置」页配置该功能的步骤
- [x] 5.2 补充报告页配置段落：三块无标题区域、参考值选项卡、期望跳数固定 2 跳、固定采集参数与证书信任策略、凭据明文切换；验证：文档描述与页面一致，且明确写出证书校验固定放行任何证书
- [x] 5.3 文档同步本轮调整：报告页在线来源只有一行指向设置页的提示、不再有 RVS 输入；设置页把 TNG 配置与参考值服务配置分成两个独立分区并说明 RVS 同时服务两个页面；验证：文档中不再出现「在报告页填写参考值服务地址 / API Key」的描述

## 6. 控件一致性与对比结果展示

- [x] 6.1 统一同层级文本控件的高度与内边距：对比设置弹窗里的执行方式下拉与周期输入、报告页配置区输入、凭据输入统一为 32px 高并带 `box-sizing: border-box`，两处选项卡的内边距也对齐；验证：样式表里不再出现 34px / 28px 的控件高度，弹窗内两个控件渲染高度一致
- [x] 6.2 每跳的折叠开关从跳标号数字改成与分组一致的三角箭头：展开朝下、收起朝右；验证：组件测试断言 `[data-test=hop-toggle]` 的文本是箭头而不是数字，点击后 `aria-expanded` 翻转
- [x] 6.3 前两跳加固定标题「网关 TEE：<网关应用名>」与「引擎 TEE：<引擎应用名>」，第三跳及以后直接显示应用名；验证：组件测试断言两跳标题拼接正确

## 7. 集成验证

- [x] 7.1 跑完整前端校验：`npm run test`、`npm run typecheck`、`npm run lint`、`npm run format:check` 全部通过
- [x] 7.2 用 `git diff` 复核未提交修复仍在（`pickTraceBundlePath`、导入切 `referenceMode`、`corims` 优先级、`referenceSourceText` 优先反映配置），且简化改造（无基线弹窗、无 `schedule-save`）未被回退
- [x] 7.3 `openspec validate merge-attestation-config-into-report-page --strict` 通过
