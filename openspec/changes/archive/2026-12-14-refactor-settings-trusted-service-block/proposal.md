# Proposal

## Why

设置页里「TNG 配置」卡上的配置锁定 toggle 实际同时锁住 TNG 配置与参考值服务配置，语义错位：用户看到锁定挂在 TNG 卡上，却不知道它也在管参考值服务。同时两块配置的视觉基线不一致——TNG 卡是默认尺寸卡片、内部还套了一层「入口配置」小卡（三层框），参考值服务卡是 `size="small"`，两块卡的 body padding、标题实现方式各不相同，输入框左边缘对不齐，读起来像两个不同来源拼在一起。参考值服务地址又是一个整串 URL 单输入框，而 TNG 远端是「域名 + 端口」两个控件，同类信息两种格式。

## What Changes

- 设置页把 TNG 配置与参考值服务配置收进一个新的外层大框「可信服务配置」，配置锁定 toggle 上移到该大框标题行，成为唯一锁定点；大框内是「可信网关配置」与「参考值服务配置」两个子框。
- 两个子框统一卡片尺寸、body padding、标题字号与行距，共用同一套样式类，不再各写 inline 样式。
- 去掉 TNG 卡内部那层「入口配置」小卡：层级从三层降到两层，「可信网关配置」子框标题行直接承载远程证明开关，字段平铺在子框内。
- 参考值服务地址拆成「域名（含 `http(s)://` 前缀）」+「端口（可留空）」两个控件，与 TNG 远端域名端口格式对齐。端口留空表示使用 scheme 默认端口；不支持路径前缀。
- 端口独立成控件后，参考值服务域名输入与网关域名输入一样扣除首尾空白，同页两个域名框行为一致。
- 参考值服务配置子框不再依赖远程证明开关才渲染：未开启远程证明时同样展示，只是其中的值此时不参与 tng 启动。
- 导入/导出 JSON 移入「可信网关配置」子框的「原始 JSON」选项卡，与原始 JSON 展示同区，语义上只管理 TNG 配置 JSON。
- **BREAKING** 导出的 JSON 不再包含 `client_rvs_url` 字段；导入或回填原始 JSON 时若出现该字段，忽略并提示，不再回填参考值服务地址。

## Capabilities

### New Capabilities

无。本次只调整既有设置页的呈现与配置边界，不引入新的系统能力。

### Modified Capabilities

- `gui-shell`: 「设置页分区与参考值服务配置」改为大框套两个子框的分区结构；「设置页 TNG 配置锁定」改为「设置页可信服务配置锁定」，锁定点移到外层大框；「远程证明服务配置与 RVS 地址一致性」的地址控件改为域名 + 端口，且关闭远程证明时仍渲染；「ingress 控件按行分组呈现」去掉「入口配置」内层卡片并把远程证明开关移到网关子框标题行；「原始 JSON 高级视图」与「JSON 配置导入导出」的入口移入原始 JSON 选项卡，且 JSON 不再携带 `client_rvs_url`。

## Impact

- `frontend/src/views/SettingsView.vue`：新增外层大框与两个子框，锁定 toggle 上移，导入/导出入口移入原始 JSON 选项卡。
- `frontend/src/components/RemoteAttestationServiceConfig.vue`：地址拆为域名 + 端口，去掉 `size="small"` 与 inline 标题样式，移除 `v-if` 渲染条件。
- `frontend/src/components/EntryEditor.vue`：去掉 `a-card` 外壳，远程证明开关移交外层子框标题行。
- `frontend/src/configmodel.ts`：`serialize()` 不再输出 `client_rvs_url`，`parse()` 读到时忽略并产生 warning。
- `frontend/src/formspec.ts` 或新增小模块：参考值服务地址的拆分/拼装纯函数，含端口留空与路径前缀的降级规则。
- `frontend/src/assets/theme.css`：新增子框统一样式类，调整既有 `settings-block` 定位。
- `frontend/src/views/SettingsView.component.test.ts`：锁定 toggle 的 `aria-label`、参考值服务地址输入的定位方式、`client_rvs_url` 导入断言、关闭远程证明时的渲染断言均需更新。
- 无后端改动：`rvs_url` 仍以字符串经 `launch_tng` 独立参数传给后端，后端继续在写 tng runtime 配置前剥离该字段。
