# Design

## Context

设置页当前的卡片结构（`frontend/src/views/SettingsView.vue:544-601`）：

- 「TNG 配置」是默认尺寸的 `a-card`，`#extra` 里放配置锁定 toggle 与导入/导出按钮，body 内是「结构化 / 原始 JSON」两个选项卡。
- 结构化选项卡内嵌 `EntryEditor`，而 `EntryEditor` 自己又是一张 `<a-card size="small" title="入口配置">`（`frontend/src/components/EntryEditor.vue:110`），远程证明开关在它的 `#extra`。
- 「参考值服务配置」由 `RemoteAttestationServiceConfig` 渲染，是 `size="small"` 的卡片（`frontend/src/components/RemoteAttestationServiceConfig.vue:18`），带 `v-if="visible"`。

由此产生三处视觉不一致：卡片尺寸（默认 vs `small`，body padding 24px vs 12px）、嵌套层数（网关侧三层，RVS 侧两层）、标题实现方式（自定 inline `font-size:16px` vs antd `title` prop）。样式侧 `.settings-block`（`frontend/src/assets/theme.css:1212`）只有外边距，没有可复用的内边距与标题基线。

配置状态侧：`configLocked` 是 SettingsView 里单个 `ref(true)`（`SettingsView.vue:219`），同时传给 `EntryEditor`（`:570`）与 `RemoteAttestationServiceConfig`（`:600`）。参考值服务地址是 `model.rvsUrl` 单一字符串，被 `settingsCache`、`configmodel`、`traceRecheck` 与 `launch_tng` 多处消费。

约束：后端不改。`rvs_url` 仍以字符串经 `launch_tng` 独立参数传入，后端 `prepare_launch_strips_client_rvs_url_for_tng_schema` 继续在写 tng runtime 配置前剥离该字段。

## Goals / Non-Goals

**Goals:**

- 让锁定的归属与它实际控制的范围一致：一个外层分区、一个锁定点。
- 让两个子分区共享同一套尺寸/内边距/标题基线，消除输入框左边缘不齐。
- 让参考值服务地址与网关远端域名端口使用同一种「域名 + 端口」控件格式。
- 让「导入/导出 JSON 只管理 TNG 配置」在界面上可见、在数据上成立。

**Non-Goals:**

- 不改后端、不改 `launch_tng` 签名、不改设置缓存 schema 版本。
- 不把 `rvsUrl` 在配置模型里改成结构化字段。
- 不重构「密态推理」功能卡（`feature-card`）与「客户端信息」卡。
- 不支持参考值服务地址的路径前缀（本次明确降级为提示）。

## Decisions

### 1. 层级压到两层：`EntryEditor` 去掉 `a-card` 外壳

`EntryEditor` 只保留 `<a-form>` 与字段控件，远程证明开关上移到 SettingsView 中「可信网关配置」子框的 `#extra`，直接绑 `model.ingress.no_ra`（开=ra，关=`no_ra=true`）。

备选「保留卡片但改成无边框分组」被否决：仍会保留一层 DOM 容器和一层缩进，缩进问题只是被视觉掩盖而非消除。备选「保留三层不动」被否决：三层嵌套正是本次要解决的主要观感问题。

代价：`EntryEditor` 的 `raEnabled` computed 移到 SettingsView，组件测试需同步调整。

### 2. 统一子框基线：新增 `.settings-subblock` 一套样式

两个子框都用 `<a-card size="small" class="settings-subblock">`，由 CSS 统一：

- `.settings-subblock .ant-card-head`：固定 `min-height`，与标题行高度一致。
- `.settings-subblock .ant-card-head-title`：统一字号与字重，取代 inline `font-size:16px`。
- `.settings-subblock .ant-card-body`：统一 padding，两个子框输入框左边缘因此对齐。
- `.settings-subblock + .settings-subblock`：统一子框之间的垂直间距。

标题文案改为 `subblock-title` + `subblock-subtitle` 两个类，不再逐处写 inline style。外层大框仍用普通 `a-card`（保留 `settings-block` 类），body padding 与标题走 antd 默认值，形成「大框 > 子框」的清晰层级。

备选「两个子框都用默认尺寸卡片」被否决：默认尺寸的 head 过高，两个子框叠在大框里会显得臃肿。

### 3. 参考值服务地址：模型保持字符串，UI 层拆分

新增 `frontend/src/rvsAddress.ts`，导出两个纯函数：

- `splitRvsUrl(url)` → `{ host, port, hasPath }`：用 `URL` 解析，`host` 取 `protocol + "//" + hostname`，`port` 取显式端口（缺省为 `null`）。若 `pathname` 非空且不是 `/`，或带 query/hash，则 `hasPath = true`，此时 `host` 返回完整原值、`port` 返回 `null`，交给 UI 提示。
- `joinRvsUrl(host, port)` → `string`：`port` 为 `null` 时原样返回去尾斜杠的 `host`，否则拼 `host:port`。

`model.rvsUrl` 仍是单一字符串，`RemoteAttestationServiceConfig` 内部用这两个函数做「字符串 ⇄ 两控件」的转换，对外仍只暴露 `v-model:value` 一个字符串。

备选「把 `rvsUrl` 改成 `{ host, port }` 结构化字段」被否决：消费方包括 `settingsCache` 的 `restoredRvsUrl`、`configmodel` 的 `client_rvs_url`、`traceRecheck.rvsUrl`、`launchTng` 的第二参数与后端 `RATS_TEE_VERIFIER_URL` 注入，全部要改且缓存 schema 要升版，而收益仅是呈现层。

备选「端口必填」被否决：用户把 scheme 从 `https` 改成 `http` 时必须手动把 443 改成 80，容易漏改；留空即默认端口更贴合直觉。

### 4. `client_rvs_url` 从序列化输出中剥离

- `configmodel.serialize()` 删掉 `out[CLIENT_RVS_URL_FIELD] = ...`。
- `configmodel.parse()` 不再用该字段设置 `model.rvsUrl`；当输入 JSON 含该字段时，`topExtra` 里仍然 `delete` 它，并额外 push 一条 warning。
- `model.rvsUrl` 的初值仍为 `DEFAULT_RVS_URL`，真实值由 `settingsCache.parseSettingsCache` 用独立字段覆盖（`frontend/src/settingsCache.ts:108` 已有 `config.rvsUrl = rvsUrl`）。

为什么安全：`settingsCache` 本来就在解析 `configJson` 之后用独立缓存的 `rvsUrl` 强制覆盖，`launchTng` 也走独立参数，后端还会再剥一遍。也就是说 `client_rvs_url` 在 JSON 里一直是「写了也会被覆盖」的装饰性字段，去掉它不改变任何运行时行为。

备选「保留输出但导入时忽略」被否决：JSON 里继续存在一个改了也不生效的字段，会持续误导用户。

### 5. 锁定仍由单个 `configLocked` 驱动

不引入「网关锁定 / 参考值锁定」两套状态。锁定的归属通过 UI 位置表达（toggle 在大框标题行），状态仍是 `SettingsView.vue:219` 的单个 `ref(true)`，同时传给两个子框。`aria-label` 从「锁定 TNG 配置」改为「锁定可信服务配置」。

### 6. 参考值服务子框去掉渲染条件

`RemoteAttestationServiceConfig` 删除 `visible` prop 与根节点的 `v-if`；SettingsView 删除 `showRemoteAttestationServiceConfig` computed 与对 `isRemoteAttestationEnabled` 的引用（该函数本身保留在 `formspec.ts`，仍有独立单元测试）。

理由：未开启远程证明时地址与 API Key 仍会被保存，隐藏它们会让用户以为值丢了；同时两个子框始终存在也让「可信服务配置」这个外层分区在结构上恒定，不会因为一个开关而塌缩成一个子框。

### 7. 参考值服务域名输入与网关域名输入同样 trim

端口从地址字符串里剥离成独立控件后，域名输入不再承载 `host:port` 整体，尾部空白不可能被误读成端口分隔的一部分，因此可以安全地套用与 ingress 域名完全相同的首尾 trim：`RemoteAttestationServiceConfig` 的域名输入在 `update:value` 时先 trim 再参与 `joinRvsUrl` 拼装。`域名与模型身份文本语义` 相应改为覆盖两处域名输入，排除项收窄为 prompt textarea、API Key 与端口输入控件。

备选「保持不 trim」被否决：同页两个域名框行为不一致，用户粘贴带空白的地址会得到畸形 URL，而端口已经独立，没有任何理由再区别对待。

## Risks / Trade-offs

- [去掉 `EntryEditor` 的 `a-card` 后，该组件在别处被复用时会失去标题与边界] → 该组件当前只有 SettingsView 一处使用；在组件顶部注释说明它是「无外壳的字段组」，标题由宿主提供。
- [导出的 JSON 少一个字段，用户已有的脚本或手工流程若依赖 `client_rvs_url` 会失效] → 在导入/回填时对该字段给出明确 warning，说明它不属于 TNG 配置 JSON；同时在 `docs/` 中同步该变化。
- [带路径前缀的 RVS 地址被降级成「整串塞进域名框」] → 这是显式选择：宁可让用户看到完整原值并收到提示，也不静默截断。拼装时若 `host` 含路径，`joinRvsUrl` 原样返回，不会产生畸形 URL。
- [两个子框共用一套样式后，任一子框的特例样式容易再次分叉] → 子框内只允许使用 `.settings-subblock` 及其子选择器，禁止在模板里写 `font-size` / `padding` 之类的 inline 样式；代码评审以此为准。

## Migration Plan

1. 前端改动一次性合入，无后端兼容期：`client_rvs_url` 的剥离不影响 tng 启动（后端本就剥离），也不影响设置缓存（独立字段仍存在）。
2. 回滚：还原前端四个文件与 `theme.css` 即可；设置缓存 schema 未变，回滚后旧缓存仍可读。
3. 用户侧影响：已保存的 RVS 地址与 API Key 无需迁移，界面自动拆成域名与端口；已导出的旧 JSON 文件仍可导入，只是其中 `client_rvs_url` 会被忽略并提示。

## Open Questions

无。
