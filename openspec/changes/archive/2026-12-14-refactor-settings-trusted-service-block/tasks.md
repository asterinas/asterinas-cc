# Tasks

## 1. 参考值服务地址拆分与拼装

- [x] 1.1 新建 `frontend/src/rvsAddress.ts`，实现 `splitRvsUrl(url)` 与 `joinRvsUrl(host, port)`：域名取 `protocol + "//" + hostname`，端口缺省为 `null`；`pathname` 非空且非 `/`、或带 query/hash 时返回 `hasPath: true` 并让 `host` 保留完整原值、`port` 为 `null`。验证：新增 `frontend/src/rvsAddress.test.ts` 覆盖默认值拆分、端口留空、端口非空、带路径降级四种情况，在 `frontend/` 下执行 `npm test -- rvsAddress` 通过
- [x] 1.2 让 `joinRvsUrl` 对含路径的 `host` 原样返回、不拼端口，避免生成畸形 URL；对尾部斜杠做去重。验证：`npm test -- rvsAddress` 中「带路径原样返回」「尾部斜杠不重复」用例通过

## 2. 配置模型剥离 client_rvs_url

- [x] 2.1 在 `frontend/src/configmodel.ts` 的 `serialize()` 中删除 `out[CLIENT_RVS_URL_FIELD]` 的写入，`parse()` 不再用该字段设置 `model.rvsUrl`；当输入 JSON 含该字段时仍从顶层 `extra` 删除，并 push 一条说明该字段不属于 TNG 配置 JSON 的 warning。验证：`frontend/src/configmodel.test.ts` 断言序列化结果不含 `client_rvs_url`、解析含该字段的 JSON 时 `rvsUrl` 为 `DEFAULT_RVS_URL` 且 `warnings` 含该提示；`npm test -- configmodel` 通过
- [x] 2.2 确认设置缓存恢复路径不受影响：`parseSettingsCache` 仍用独立缓存字段覆盖 `config.rvsUrl`。验证：`frontend/src/settingsCache.test.ts` 中「configJson 无效但独立 rvsUrl 有效仍保留用户值」用例保持通过，`npm test -- settingsCache` 通过

## 3. 卡片层级与统一样式

- [x] 3.1 在 `frontend/src/assets/theme.css` 新增 `.settings-subblock` 及 `.settings-subblock .ant-card-head`、`.ant-card-head-title`、`.ant-card-body`、子框间距规则，统一子框的 head 高度、标题字号与 body padding；保留 `.settings-block` 作为外层大框类。验证：`npm run build` 通过，且设置页两个子框的输入框左边缘对齐（`theme.css` 中不再有第二个 body padding 覆写来源）
- [x] 3.2 在 `frontend/src/components/EntryEditor.vue` 去掉 `<a-card size="small" title="入口配置">` 外壳，只保留 `<a-form>` 与字段控件，删除 `raEnabled` computed，并在组件顶部注释说明标题与远程证明开关由宿主提供。验证：`npm test -- EntryEditor` 通过，组件渲染结果中不再出现 `a-card`
- [x] 3.3 重构 `frontend/src/views/SettingsView.vue`：外层改为标题「可信服务配置」的 `a-card`，`#extra` 承载配置锁定 toggle（`aria-label` 改为「锁定可信服务配置」）；内部依次渲染「可信网关配置」与「参考值服务配置」两个 `settings-subblock` 子框，子框标题改用 `subblock-title` / `subblock-subtitle` 类而非 inline 样式。验证：`frontend/src/views/SettingsView.component.test.ts` 断言存在外层「可信服务配置」分区、两个子框各有标题、锁定 toggle 只出现在外层标题行且默认开启；`npm test -- SettingsView` 通过
- [x] 3.4 把远程证明开关移到「可信网关配置」子框的 `#extra`，直接绑 `model.ingress.no_ra`（开=ra，关=`no_ra=true`）。验证：`npm test -- SettingsView` 中「远程证明开关表示 ra」「开关位于网关子框标题行」用例通过，切换开关后 `model.value.ingress.no_ra` 与序列化结果的 `verify` / `no_ra` 互斥正确

## 4. 参考值服务子框

- [x] 4.1 在 `frontend/src/components/RemoteAttestationServiceConfig.vue` 删除 `visible` prop 与根节点 `v-if`，去掉 `size="small"` 与 inline 标题样式，改用 `settings-subblock` 统一类；同步删除 `SettingsView.vue` 中的 `showRemoteAttestationServiceConfig` computed 与对 `isRemoteAttestationEnabled` 的引用。验证：`npm test -- SettingsView` 中「关闭远程证明时仍渲染参考值服务子分区」用例通过
- [x] 4.2 把参考值服务地址拆成域名输入与端口输入两个控件，域名接受 `http(s)://` 前缀，端口复用 `PortInput`（可留空），对外仍以 `v-model:value` 暴露单一字符串，内部用 `rvsAddress` 的 `splitRvsUrl` / `joinRvsUrl` 转换；`hasPath` 为真时提示不支持路径前缀且不丢原值。验证：`npm test -- RemoteAttestationServiceConfig` 断言默认值显示为域名 `https://rvs.cloud.misuan.com` + 端口留空、填端口后 `update:value` 收到 `https://rvs.cloud.misuan.com:8443`、带路径值触发提示
- [x] 4.3 更新 `frontend/src/components/RemoteAttestationServiceConfig.component.test.ts`：删除 `visible` 相关用例，新增域名/端口两控件、锁定禁用、带路径降级提示的断言。验证：`npm test -- RemoteAttestationServiceConfig` 全部通过
- [x] 4.4 参考值服务域名输入按 `域名与模型身份文本语义` 扣除首尾空白后再参与拼装，与 ingress 域名输入行为一致；端口输入不套用该规则。验证：`npm test -- RemoteAttestationServiceConfig` 断言输入 ` https://rvs.example.com ` 后 `update:value` 收到 `https://rvs.example.com`，且端口控件内容不受影响

## 5. 导入导出入口迁移

- [x] 5.1 在 `frontend/src/views/SettingsView.vue` 把「导入 JSON」「导出 JSON」按钮从分区标题行移入「原始 JSON」选项卡，与 JSON 编辑区同区渲染，且不受锁定影响。验证：`npm test -- SettingsView` 断言两个按钮的最近 `.ant-tabs-tabpane` 为原始 JSON 选项卡、结构化选项卡与标题行内不存在这两个按钮、锁定开启时按钮仍可点击
- [x] 5.2 更新 `frontend/src/views/SettingsView.component.test.ts` 的导入用例：导入含 `client_rvs_url` 的 JSON 后 `model.value.rvsUrl` 保持原值不变，并断言出现「该字段已被忽略」的提示；删除原「显式 RVS 地址优先」断言。验证：`npm test -- SettingsView` 通过

## 6. 文档与整体校验

- [x] 6.1 更新 `docs/confidential-inference-ui-guide.md` 的 5.3 节：配置锁定改为「可信服务配置」外层分区的 toggle、锁定范围含两个子分区；参考值服务配置改为始终展示的子分区、地址为域名 + 端口两控件、关闭远程证明不再隐藏；导入/导出只管理 TNG 配置 JSON 且位于原始 JSON 选项卡、不含 `client_rvs_url`。验证：文档中不再出现「TNG 配置锁定」「入口关闭远程证明时不展示该配置块」「与 TNG 配置并列而不是嵌在它内部」等旧描述
- [x] 6.2 在 `frontend/` 下执行 `npm test`、`npm run typecheck`、`npm run lint`，确认全部通过
- [x] 6.3 在本地启动 GUI 手工核对：锁定 toggle 只出现在「可信服务配置」标题行、两个子框输入框左边缘对齐、关闭远程证明后参考值服务子框仍在、导入/导出按钮位于原始 JSON 选项卡内

## Workflow follow-up

- 评审通过后归档该变更，并确认归档后的 `openspec/specs/gui-shell/spec.md` 中 `远程证明服务配置与 RVS 地址一致性` 已被 `参考值服务配置与 RVS 地址一致性` 与 `RVS 地址与凭据注入 tng 子进程` 取代。
