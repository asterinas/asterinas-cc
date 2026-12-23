# Design

## Context

见 proposal.md。当前实现中：

- `EntryEditor.vue` 把「远端类型」下拉与 `FieldRenderer` 远端字段放在同一 flex 行，远端字段被压缩且左边缘缩进；`RemoteAttestationServiceConfig.vue` 的地址控件独占全宽，两者观感不一致。
- `configmodel.ts` 的 `httpsEntryOrigin` 仅在 `http_proxy` + 派生 TLS 为真 + 域名匹配 + 端口为显式有效端口时返回 origin；`EntryEditor.vue` 用 `v-if="caOrigin"` 决定整行是否渲染，导致端口留空、编辑中间态或非 HTTPS 时整行消失。
- 后端 `confidential-inference-core/src/config.rs` 的 `apply_entry_cas` 要求 origin 形如 `https://host:port`（`split_once(':')`），而 `read_models_origin` 在端口缺省时返回 `https://host`，两者口径不一致，这是端口留空时 CA 不可用的根因。
- 其余易用性问题分散在 `theme.css`、`PortInput.vue`、`SettingsView.vue`、`FieldRenderer.vue`。

## Goals / Non-Goals

**Goals:**

- 两个子分区的域名/端口控件在布局、宽度与文案上统一。
- CA 行在域名代理模式下始终可见；端口留空按 443 规范化 origin，前后端一致。
- 端口错误、锁定状态、盐模式、原始 JSON 说明等提供可见反馈。
- 保持配置 JSON 格式与现有后端校验语义不变。

**Non-Goals:**

- 不改变 ingress 序列化/解析结构，不新增配置字段。
- 不引入新的 UI 组件库或全局样式框架。
- 不改变设置页跨会话缓存 schema。
- 不重构其他视图（推理、报告、日志）的交互。

## Decisions

### 1. 远端类型与远端字段改为上下两行

把 `EntryEditor.vue` 第二行的 flex 容器拆成两个独立表单项：先「远端类型」独占一行，再 `FieldRenderer` 独占一行并占满内容宽度。与 `RemoteAttestationServiceConfig.vue` 的 `a-input-group compact` + `calc(100% - 112px)` + `PortInput 112px` 使用相同结构与占位文案（域名占位统一为带 scheme 前缀示例，端口占位统一为「端口（可留空）」或「端口（必填）」）。

- 备选：保持远端类型与远端字段同行，只改 RVS 布局去对齐。缺点是 RVS 需伪造 150px 缩进且仍受窄容器影响，不能真正对齐，因此放弃。

### 2. CA 行常驻 + 规范化 origin

- `EntryEditor.vue` 中 CA 行渲染条件改为 `entry.mode === "http_proxy"`（不再依赖 `caOrigin`）。
- 新增纯函数（放在 `configmodel.ts`）计算 CA 状态：
  - `caOrigin`：协议为 https、主机名合法时，端口取「显式有效端口或 443」，返回 `https://<host>:<port>`；否则 `undefined`。
  - `caDisabledReason`：区分「仅 HTTPS 入口可配置」「域名格式无效」「协议为 HTTP」等，供禁用态说明。
- `selectedCa` 按规范化 origin 匹配；若 `entry.entryCa` 存在但与当前 origin 不匹配，显示「原证书绑定 <origin>，当前入口已变化，请重新选择」提示。
- 后端 `apply_entry_cas` 与前端共用规范化语义：把 `https://host` 视为 `https://host:443` 后比较；`read_models_origin` 输出保持不变（模型发现仍用无端口 origin），仅 CA 匹配时规范化。旧缓存中 origin 为 `https://host` 的引用在解析时按规范化值迁移为 `https://host:443`，避免已有 CA 被丢弃。
- 备选：只在 UI 层放宽显示、不改后端。缺点是端口留空时保存/启动仍会因 origin 不匹配被拒，体验更差，因此必须前后端一起改。

### 3. PortInput 显示文字错误

`PortInput.vue` 增加内部错误文案（必填为空 →「端口必填」；非法输入 →「端口范围 1~65535」），在输入框下方渲染提示元素。因 `PortInput` 位于 `a-input-group compact` 内，根节点改为带固定宽度的容器，通过 CSS 保证仍按 inline-block 顶部对齐，错误文案换行显示且不撑坏相邻输入框。

- 备选：用 `title` 或 tooltip。不可见、发现性差，放弃。

### 4. 原始 JSON 草稿保留

`SettingsView.vue` 增加 `rawDraftDirty` 标记：textarea 编辑时置真，`applyRaw`/导入成功后置假；`onTabChange` 仅在切到 raw 且草稿不脏时调用 `syncRaw()`，离开 raw 不清空草稿。同步更新说明文案，准确描述 `verify` 会被重置、`add_egress`/`ohttp` 会被替换，按钮名与文案一致。

### 5. 样式与文案修正

- `theme.css`：`.feature-card .ant-form-item` 改为 `margin-bottom: 12px`，最后一个为 0；保留卡片整体紧凑目标。
- `SettingsView.vue`：锁定开启时在分区内显示提示条；清理确认文案使用 `pendingCleanup.retentionDays`；`enabledFeatureCount` 由功能卡列表长度推导；盐模式增加简短说明与「失焦后生效」提示。
- `RemoteAttestationServiceConfig.vue`：`parts.hasPath` 时端口控件 `disabled`。
- `formspec.ts`：导出 `isValidIpv4`；`FieldRenderer.vue` 在 mapping 远端 IP 非空且非法时显示即时提示。

## Risks / Trade-offs

- [已有 CA 引用 origin 为无端口形式] → 解析时规范化迁移，并保留后端对两种写法的兼容；补迁移测试。
- [PortInput 根节点变化影响 compact 布局] → 用固定宽度容器与 CSS 对齐，组件测试断言 DOM 结构与宽度样式。
- [原始 JSON 草稿保留可能与表单修改产生歧义] → 仅在草稿未应用时保留，应用或导入后立即以最新表单同步；文案明确提示。
- [锁定提示与 spec 既有「标题行只有 toggle」约束冲突] → 提示放在分区内容顶部，不改变标题行结构。
- [mapping IP 即时提示与启动前校验语义漂移] → 复用同一 `isValidIpv4` 实现，测试覆盖边界值。
