# Proposal

## Why

1. 对比记录详情页的《重放》《用当前基线复核》按钮操作成功后没有任何可见提示：成功提示只渲染在被弹窗遮住的历史列表 tab，两个按钮共用 loading 状态导致按钮只轻微抖动；失败时还会直接替换详情内容。
2. 参考值服务地址与证明服务地址都缺少格式校验：非法地址（空格/非法字符、缺 scheme、只有协议头、userinfo `@` 绕过、带端口的地址被静默吞掉端口）会静默保存，导致后续对比或启动异常且无明确原因；报告页的证明服务地址仍是单输入框，与设置页的域名+端口两控件形态不一致。
3. 前端可落盘控件的落盘时机不统一：部分纯缓存配置（报告页证明服务地址、设置页推理 API Key、缓存盐策略）只在离开页面/窗口失焦时落盘，而报告页证明服务凭据却逐键写缓存；需要统一为「纯缓存类控件失焦/变更即落盘、会触发 TNG 重启的配置离开设置页时批量提交」。
4. 设置页「配置锁定」开启后，“导入 JSON”按钮仍可交互，能绕过锁定直接改写当前配置。

## What Changes

- 对比记录详情弹窗内增加重放/复核操作结果提示（成功带新记录信息，失败保留详情并显示原因）；拆分两个按钮的 loading 状态并在操作期间禁用，防止重复提交。
- 新增统一的 URL 格式校验：必须是合法绝对 URL（有 scheme 与合法 hostname、端口合法、拒绝含 userinfo 以避免静默改写主机）。只检查格式合法性，不检查语义（不限制必须 https，不限制回环/内网地址）。
- 设置页「参考值服务地址」与报告页「证明服务地址」均采用域名 + 端口两个独立控件；输入非法时不落盘并显示格式错误提示；host 输入框中内嵌的端口不再被静默丢弃。
- 设置缓存恢复时，格式非法的参考值服务地址回落默认值，格式非法的证明服务地址回落空值。
- 统一落盘时机并修复不符合项：
  - 报告页证明服务地址改为控件失焦落盘；证明服务凭据由逐键落盘改为失焦落盘。
  - 设置页推理 API Key 失焦时仅写设置缓存（不触发 TNG 重启）。
  - 设置页缓存盐策略控件变更/失焦时仅写设置缓存（不触发 TNG 重启）。
  - 会触发 TNG 重启的配置（TNG 配置、RVS 地址/密钥）保持离开设置页时批量提交。
- 设置页可信服务配置锁定开启时，禁用“导入 JSON”按钮并在导入处理函数中拒绝执行；导出 JSON 保持可用。

## Capabilities

### New Capabilities

无。

### Modified Capabilities

- `remote-attestation-report`: 「历史证据复核」增加操作成功/失败反馈与防重复提交；「证明服务配置区」的证明记录服务地址改为域名 + 端口两控件、校验 URL 格式，地址与凭据失焦落盘。
- `gui-shell`: 「参考值服务地址拆分为域名与端口」增加 URL 格式校验与非法输入拒绝保存；「RVS 地址的单一缓存恢复路径」明确格式非法时回落默认值；新增「设置项落盘时机」；「原始 JSON 高级视图」「JSON 配置导入导出」「设置页可信服务配置锁定」明确锁定时禁用导入 JSON。

## Impact

- 前端：`frontend/src/rvsAddress.ts`、`frontend/src/components/RemoteAttestationServiceConfig.vue`、`frontend/src/views/RemoteAttestationReportView.vue`、`frontend/src/views/SettingsView.vue`、`frontend/src/traceRecheckConfig.ts`、`frontend/src/settingsCache.ts`、`frontend/src/composables/useCacheSaltConfig.ts`、`frontend/src/App.vue` 及相关测试。
- 不改变后端接口；证明服务地址与参考值服务地址仍以单一字符串持久化与传递。
