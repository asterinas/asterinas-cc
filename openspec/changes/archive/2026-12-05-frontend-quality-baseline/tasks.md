# Tasks

## 1. Prettier 基线

- [x] 1.1 新增 `frontend/.prettierrc` 与 `frontend/.prettierignore`（排除 `node_modules/`、`dist/`、`package-lock.json`、`*.html`），验证 `npx prettier --check .` 在格式化前按预期失败
- [x] 1.2 执行全量格式化，验证 `npx prettier --check .` 通过且 `npm run build`、`npm test` 仍全绿
- [x] 1.3 把纯格式化改动单独提交，并在 `.git-blame-ignore-revs` 记录该提交完整哈希，验证 `git blame --ignore-revs-file` 后该提交的归因行数由 1041/145/26 降到 10/1/0（残留仅为格式化新增的 `}`、`>` 等结构性行，父提交无对应行可映射）

## 2. ESLint 基线

- [x] 2.1 安装 ESLint 与 Vue 插件，新增 `frontend/eslint.config.js`，在 `package.json` 增加 `lint` 与 `format:check` 脚本，验证 `npm run lint` 能运行并输出问题清单
- [x] 2.2 运行 `eslint --fix` 处理可自动修复项，验证剩余问题数明显下降且 `npm run build` 不回归
- [x] 2.3 逐条处理剩余问题：删除 11 处死代码与未使用导入，对 `vue/no-mutating-props`（对象 prop 就地编辑）与 `*.d.ts` 空对象类型做带注释的豁免，验证 `npm run lint` 为 0 error、10 个 `any` warning
- [x] 2.4 运行 `npm run format:check`、`npm run build`、`npm test`，验证三项全绿

## 3. 内容安全策略

- [x] 3.1 在 `tauri.conf.json` 写入生产 `csp`（`script-src 'self'`、`style-src 'self' 'unsafe-inline'`、`connect-src 'self' ipc: http://ipc.localhost`），验证 JSON 合法且 `cargo check` 可解析该配置
- [x] 3.2 写入独立的 `devCsp`（额外允许 `http://localhost:5173` 与 `ws://localhost:5173`），验证生产 `csp` 中不含本地开发服务器来源
- [ ] 3.3 做 GUI 运行时回归：启动应用，确认界面渲染正常、`invoke` 调用不被拦截、控制台无 CSP 拦截记录；本机无法启动 GUI 时把该项标记为未验证，不得默认通过

## 4. 调用日志页拆分

- [x] 4.1 抽出 `composables/useCallLogQuery.ts`（时间窗口、分页、筛选、查询与错误状态）与共享格式化模块 `callLogFormat.ts`，验证 `CallLogView` 行为不变且 273 个组件测试通过
- [x] 4.2 抽出 `CallLogPerformance.vue`（731 行）、`CallLogTable.vue`（350 行）、`CallLogDetail.vue`（328 行）三个子组件，验证渲染结构、类名与文案不变、组件测试通过
- [x] 4.3 把 `CallLogView.vue` 从 1939 行收敛到 545 行，只保留页签、筛选栏、子组件组装与弹窗焦点管理，验证 `npm run build`、`npm test` 全绿

## 5. CI 前端门禁

- [x] 5.1 在 `.github/workflows/ci.yaml` 的 `npm ci` 之后、构建之前插入 `npm run lint` 与 `npm run format:check`，验证步骤顺序正确且无 `continue-on-error`
- [x] 5.2 用一个临时违规文件验证门禁确实阻断（违规时 `npm run lint` 退出码 1，删除后恢复 0）

## 6. 集成校验

- [x] 6.1 依次运行 `npm run lint`、`npm run format:check`、`npm run build`、`npm test`，验证四项全绿且 273 个测试与拆分前一致
- [x] 6.2 运行 `openspec validate frontend-quality-baseline --strict`，验证变更通过严格校验

## Workflow follow-up

- 把 `webview-security` 与 `frontend-build` 的增量同步进主规格，再归档本变更。
- 按"实现 + 归档"两次提交上限提交；格式化提交已独立，归档提交不得再夹带逻辑改动。