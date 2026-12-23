# Proposal

## Why

设置页存在明显的易用性问题：同一页面内「可信网关配置」与「参考值服务配置」的两个域名/端口控件布局与文案不一致；「自定义入口 CA」仅在 HTTPS 域名代理同时具备合法域名与显式端口时才显示，端口留空或编辑过程中会消失，且默认模板（端点映射）下完全不可见。前端代码复查还发现若干影响理解与操作的问题（密态推理卡表单行紧贴、含路径的参考值地址端口控件假可编辑、锁定与原始 JSON 说明不清、端口错误无文字提示等）。

## What Changes

- 统一设置页两个域名/端口控件的呈现：远端类型选择独占一行，远端域名端口与参考值服务地址均使用同宽、同占位文案、同左对齐的全宽两控件布局。
- 放宽「自定义入口 CA」显示条件：只要远端类型为「域名代理」就展示该行；HTTPS 且主机名合法时按「显式端口或 scheme 默认端口（443）」生成规范 origin，允许端口留空仍可选/保留 CA；当前配置不满足条件时展示禁用态与原因；已绑定 CA 与当前入口不匹配时明确提示需重新选择，而非静默显示「默认信任库」。
- 前后端 origin 规则对齐：`https://<host>` 与 `https://<host>:443` 视为同一 origin（前端 `httpsEntryOrigin` 与后端 `apply_entry_cas` 同步）。
- 修复密态推理功能卡各表单项零间距问题，恢复适度的行间距。
- 端口控件在必填为空或输入非法时显示文字错误提示，而非仅红框。
- 参考值服务地址含路径/非标准格式时禁用端口控件并保留降级提示，避免「可输入但不生效」。
- 修正「原始 JSON」选项卡说明文案（去掉已不存在的 RA 字段保留描述），切换选项卡时保留未应用的原始 JSON 草稿。
- 为「配置锁定」提供可见的锁定说明，说明关闭锁定才能编辑可信服务配置。
- 调用日志清理开启确认弹窗展示用户实际填写的保留天数，而非固定写死范围。
- 缓存盐模式增加简短说明，并提示盐值输入失焦后生效。
- 「已启用功能」计数由实际功能卡数量推导，不再硬编码。
- 端点映射远端 IP 增加即时合法性提示（与启动前校验同语义）。

## Capabilities

### New Capabilities

（无）

### Modified Capabilities

- `gui-shell`: 调整设置页结构化控件布局、HTTPS 推理入口自定义 CA 的展示与 origin 规则、参考值服务地址降级交互、密态推理卡布局与盐配置说明、原始 JSON 视图说明、配置锁定说明及端口输入错误提示等设置页行为要求。

## Impact

- 前端：`frontend/src/views/SettingsView.vue`、`components/EntryEditor.vue`、`components/FieldRenderer.vue`、`components/RemoteAttestationServiceConfig.vue`、`components/PortInput.vue`、`configmodel.ts`、`rvsAddress.ts`、`assets/theme.css` 及相关组件/单元测试。
- 后端：`confidential-inference-core/src/config.rs` 中 `apply_entry_cas` 的 HTTPS origin 匹配（默认端口 443 规范化）及对应测试。
- 无新增外部依赖，配置 JSON 格式不变。
