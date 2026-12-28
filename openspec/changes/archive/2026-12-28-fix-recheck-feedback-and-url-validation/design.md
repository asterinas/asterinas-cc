# Design

## Context

- 参考值服务地址（`model.rvsUrl`）由 `RemoteAttestationServiceConfig.vue` 编辑，经 `rvsAddress.ts` 的 `splitRvsUrl`/`joinRvsUrl` 在单一字符串与域名/端口两控件间转换，改动直接进入设置缓存并注入 TNG。
- 证明记录服务地址（`traceRecheck.infravsUrl`）在 `RemoteAttestationReportView.vue` 是单个文本输入框，缓存恢复见 `traceRecheckConfig.ts`。
- 详情弹窗内的重放/复核逻辑在 `RemoteAttestationReportView.vue:482-520`，`historyNotice` 只在历史列表 tab 渲染，两个按钮共用 `rechecking`。
- 当前 `joinRvsUrl` 通过 `new URL` 重建 `protocol//hostname`：会静默丢弃 userinfo、在端口控件为空时吞掉 host 中键入的端口；解析失败则原样保留，无任何校验。
- 设置落盘现状：`App.vue` 的 `committer.commit()` 在离开设置/报告视图、窗口失焦、关闭前统一写缓存，并在 TNG 配置 dirty 时重启 TNG；报告页 `persistReportSettings()` 只调用 `flushSettingsCache`，不重启 TNG。设置页表单控件多数只改内存，报告页证明服务凭据绑定 `@change`（ant-design-vue 每次输入触发）。
- 设置页“导入 JSON”按钮当前不随 `configLocked` 禁用，`onImport()` 也无锁定守卫。

## Goals / Non-Goals

**Goals:**
- 重放/复核操作在详情弹窗内给出清晰成功/失败反馈，操作期间防重复提交。
- 参考值服务地址与证明服务地址使用同一套 URL 格式校验与域名/端口拆分逻辑。
- 非法地址不落盘、不进入缓存、不传入后端；格式合法但语义特殊（http、回环、内网）的地址正常放行。
- 统一落盘时机：纯缓存类配置失焦/变更即落盘；会触发 TNG 重启的配置离开设置页时批量提交。
- 配置锁定开启时禁止通过导入 JSON 改写配置。

**Non-Goals:**
- 不修改后端接口与持久化结构（仍存单一地址字符串）。
- 不校验 URL 语义（不强制 https、不拦截回环/内网地址、不校验可达性）。
- 不把会触发 TNG 重启的配置改为逐控件提交。
- 不把草稿或会话内状态落盘。
- 不改动历史列表与报告展示逻辑。

## Decisions

**统一的 URL 校验函数 `validateServiceUrl(url)`。**
- 空串或全空白：视为未配置，返回合法（不显示格式错误）。
- 含空白或控制字符：非法。
- `new URL()` 解析失败（无 scheme、只有协议头）：非法。
- `username`/`password` 非空（`@` userinfo）：非法，避免拆分控件静默改写主机。
- hostname 为空或不含合法主机名字符：非法。
- 端口非空时须为 1–65535 的整数（`new URL` 本身拒绝越界端口）。
- 仅接受 `http`/`https` scheme；不检查回环/内网。
- 放在 `rvsAddress.ts` 中，供设置页、报告页与缓存恢复共用；`rvsAddress.ts` 同时承载两处地址的拆分/拼装。

**域名输入框使用本地草稿状态。**
- `RemoteAttestationServiceConfig.vue` 的域名输入保留本地 draft，外部 `value` 变化时同步；输入时先校验草稿，合法才 emit 拼装后的地址，非法只更新草稿并显示错误提示。
- 原因：受控输入若在非法时不 emit 会立即回退为旧值，用户无法继续编辑（如删除字符进入中间态）。草稿让用户可修正输入，同时保证非法值不落盘。
- 域名框输入带端口地址时，解析出 host 与 port，同时更新端口控件值，避免端口被吞。

**证明服务地址复用同一拆分/校验控件逻辑。**
- `RemoteAttestationReportView.vue` 的证明服务配置区把单个输入框替换为域名输入 + `PortInput`，与设置页形态一致；状态仍以单一 `infravsUrl` 字符串保存到 `traceRecheck`。
- 非法输入不更新 `traceRecheck.infravsUrl`、不落盘，显示格式错误；空值仍按未配置处理。

**缓存恢复时做格式校验。**
- `settingsCache.ts` 的 RVS 地址恢复：非字符串、空串或格式非法时回落默认 `https://rvs.cloud.misuan.com`。
- `traceRecheckConfig.ts` 的 `infravsUrl` 恢复：格式非法时回落空串，使页面按未配置处理。

**详情弹窗操作反馈。**
- 新增 `detailActionNotice` 与 `detailActionError`（或复用现有错误展示但不替换详情），成功时写入提示并刷新历史列表；失败时只设置操作错误，不清空 `historyDetail`。
- 拆分 `replayLoading` 与 `recheckLoading`，两个按钮任一操作进行中均禁用，避免并发提交。
- 保留历史列表 tab 的 `historyNotice` 不变，避免影响既有列表测试。

**落盘时机统一规则。**
- 仅写设置缓存、不影响 TNG 进程的配置（报告页 `traceRecheck`、设置页推理 API Key、缓存盐策略）：输入类控件在失焦时落盘，选择/开关类控件在变更时落盘；不得逐键写缓存。
- 会触发 TNG 重启的配置（TNG 配置、RVS 地址、RVS API Key）：保持离开设置页、窗口失焦、正常关闭时由 `committer.commit()` 批量提交；不在单控件失焦时提交，避免逐字段重启 TNG。
- 原始 JSON 草稿、配置锁定开关、推理页会话状态不落盘。

**本次要修改的控件（不符合落盘时机/锁定要求的项）。**

| 位置 | 控件 | 当前行为 | 本次修改 |
|---|---|---|---|
| 报告页·证明服务配置 | 服务地址 `infravsUrl` | 仅内存，靠 App 离开视图/窗口失焦/关闭时落盘 | 绑定 `@change="persistReportSettings"`，失焦即落盘 |
| 报告页·证明服务配置 | 服务凭据 `infravsApiKey` | `@change` 每次输入触发，逐键写缓存 | 改为失焦（`@blur`）落盘 |
| 设置页·密态推理 | 推理 API Key | 仅内存，靠 App commit | 失焦时仅写设置缓存，不触发 TNG 重启 |
| 设置页·密态推理 | 缓存盐策略（模式、定时开关/分钟、定量开关/阈值） | 即时下发反代，策略字段仅靠 App commit 写缓存 | 变更/失焦时仅写设置缓存，不触发 TNG 重启 |
| 设置页·可信网关配置·原始 JSON | “导入 JSON”按钮 | 配置锁定开启时仍可点击并改写配置 | 锁定时禁用按钮，`onImport` 增加锁定守卫；导出保持可用 |

**仅写缓存的落盘入口。**
- 复用报告页 `persistReportSettings` 的模式：构造完整设置缓存快照并调用 `flushSettingsCache`，不调用 `committer.commit()`，不改变 TNG dirty 基线，不重启 TNG。
- 设置页的推理 API Key 与缓存盐策略失焦落盘使用同一类 cache-only 入口（抽出共享函数或由 App 提供），写入完整快照但不触发 TNG 重启。
- 取舍：cache-only 写入的快照包含当前内存中的 TNG 配置序列化结果，因此可能提前持久化尚未离开设置页的 TNG 编辑；但 TNG 生效仍需后续 commit 重启，数据不会丢失。

**配置锁定禁用导入 JSON。**
- `SettingsView.vue` 的“导入 JSON”按钮绑定 `:disabled="configLocked"`，`onImport()` 开头检查 `configLocked` 并直接返回，双重保证锁定期间不能通过导入改写配置。
- “导出 JSON”仍可交互，用于只读导出当前配置。

## Risks / Trade-offs

- [路径地址仍按原值保留并禁用端口] → 与既有行为一致，属于合法 URL，不视为格式错误；仅提示不支持编辑路径部分。
- [非法草稿在失焦后仍显示但不落盘] → 页面显示错误提示；其他消费方（启动、对比）读取的仍是上一个合法值或空值。
- [缓存中已有历史非法地址] → 恢复时回落默认/空值，不阻断启动。
- [证明服务地址从单输入框改为两控件] → 现有组件测试与持久化格式需同步更新，保存值保持单一字符串不变。
- [cache-only 落盘提前写入未提交的 TNG 编辑] → 不触发 TNG 重启，且设置缓存本就用于跨会话恢复；TNG 生效仍由离开设置页的 commit 控制。
- [锁定只在前端禁用导入] → 导入为前端 UI 动作，按钮禁用加 `onImport` 守卫已覆盖现有入口。

## Migration Plan

无数据迁移。既有合法地址会被自动拆分显示；缓存中的非法地址在启动恢复时按回落规则处理。
