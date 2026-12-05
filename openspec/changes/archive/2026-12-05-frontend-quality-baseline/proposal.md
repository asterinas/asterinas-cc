# Proposal

## Why

前端目前只有 `vue-tsc` 和 vitest 两道门禁：没有 lint，也没有格式检查，代码风格靠人工 review 维持，`any` 与未使用变量会静默进入主干。Tauri 配置的 `csp` 为 `null`，WebView 对注入脚本没有任何限制，而界面会展示远端错误消息与模型返回内容。另外 `CallLogView.vue` 已达 1429 行，数据获取、筛选、错误摘要映射与列表/详情/性能三个视图混在一个单文件组件里，本轮远程改动又在这一个文件里加了两处逻辑。

## What Changes

- **Prettier 基线**：新增 `.prettierrc` 与 `.prettierignore`，覆盖 `frontend/src/**` 与前端根配置；`public/` 下的静态演示 HTML 排除在外，避免产生无意义的巨型 diff。全量格式化单独成一次提交，并记入 `.git-blame-ignore-revs`。
- **ESLint 基线**：引入 ESLint flat config（`vue` + `typescript` recommended），修复可直接修复的问题；对与现有组件契约冲突的规则做带注释的豁免，`no-explicit-any` 降为 warning 并保留遗留清单。
- **最小 CSP**：为生产 WebView 配置最小内容安全策略（`script-src 'self'`、`connect-src` 仅自身与 IPC），并单独提供开发用 `devCsp`；`style-src` 保留 `'unsafe-inline'`，因为 antd v4 在运行时注入样式且界面存在大量内联 style。
- **CI 前端质量门禁**：在 `npm ci` 之后、构建之前增加 `lint` 与 `format:check`，失败即阻断；本地脚本同步提供同名命令。
- **`CallLogView.vue` 拆分**：把查询与筛选抽成 composable，把列表、详情、性能三个视图拆成子组件；纯移动，渲染结果与行为不变，现有组件测试继续覆盖。

## Capabilities

### New Capabilities

- `webview-security`: 约束桌面 WebView 的内容安全策略，规定生产与开发环境各自允许的资源来源，以及策略收紧时不得破坏本地 IPC 与样式注入。

### Modified Capabilities

- `frontend-build`: 新增前端质量门禁需求，要求 CI 在构建前执行 lint 与格式检查并阻断失败；同时明确格式检查的覆盖范围与静态资产排除项。

## Impact

- **前端代码**：`frontend/src/views/CallLogView.vue`（拆分）、新增 composable 与子组件、`frontend/src/**` 全量格式化、少量 lint 修复（未使用变量、空对象类型、模板属性写法）。
- **前端配置**：`frontend/package.json`（新增脚本与开发依赖）、`frontend/package-lock.json`、新增 `.prettierrc`、`.prettierignore`、`eslint.config.js`。
- **桌面配置**：`tauri.conf.json`（`csp` 与 `devCsp`）。
- **CI**：`.github/workflows/ci.yaml` 增加前端 lint 与格式检查步骤。
- **仓库**：新增 `.git-blame-ignore-revs`。
- **不涉及**：后端 Rust 代码、反代行为、TNG 配置语义。