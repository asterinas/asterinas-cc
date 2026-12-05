# Design

## Context

动机见 `proposal.md`。实现前需要知道的现状约束：

- `frontend/package.json` 只有 `dev`、`build`（`vue-tsc --noEmit && vite build`）、`test`（`vitest run`）、`preview`、`typecheck`，没有 lint 与格式检查。
- `tauri.conf.json` 的 `app.security.csp` 为 `null`，`withGlobalTauri` 为 `false`；前端通过 `@tauri-apps/api` 的 `invoke` 走 IPC。
- 界面使用 ant-design-vue v4，运行时注入样式；`frontend/src` 下有 61 处内联 `style` 属性。
- `CallLogView.vue` 1429 行：查询状态、时间窗口、图表几何计算、错误摘要映射，以及概览/记录两个页签和列表/详情两种视图都在同一个 SFC 内；配套测试约 750 行。
- `.github/workflows/ci.yaml` 的前端步骤是 `npm ci` → `npm run build` → `npm test`。
- 仓库没有 `.prettierrc`、`.prettierignore`、`eslint.config.js`，也没有 `.git-blame-ignore-revs`。
- 全量格式化会触及约 56 个文件。

## Goals / Non-Goals

**Goals:**

- 让格式与 lint 成为可自动判定的门禁，而不是 review 时的口头约定。
- 在不破坏 antd 运行时样式注入与 Tauri IPC 的前提下，把 WebView 的脚本与连接来源收敛到最小。
- 让调用日志页的结构与它的职责边界一致，便于后续单点修改。

**Non-Goals:**

- 不引入 Tailwind 之外的样式方案，不重写 `theme.css` 的设计变量。
- 不把 `any` 一次性清零（会牵动 `FieldRenderer` 的类型收窄逻辑）。
- 不覆盖 `public/` 下的静态演示资产与 Markdown 文档。
- 不改后端 Rust 代码与 TNG 配置语义。

## Decisions

### F1 Prettier 覆盖范围只到前端源码与根配置

`printWidth 100`、`tabWidth 2`、`semi true`、`singleQuote false`、`trailingComma all`；覆盖 `frontend/src/**` 与 `frontend/*.{json,ts}`，排除 `node_modules/`、`dist/`、`package-lock.json`、`*.html`。

- 为什么排除 `public/*.html`：`security-demo.html` 是 2 万余行的静态演示资产，重排不会带来可维护性收益，只会产生无法审阅的 diff。
- 为什么不覆盖仓库根 Markdown 与 `openspec/**`：归档文档重排没有价值，且会让本次变更的 diff 从"前端几千行"膨胀到"全仓库上万行"。

### F2 全量格式化单独提交并记入 blame 忽略列表

纯格式化改动独立成一次提交，提交哈希写入 `.git-blame-ignore-revs`。

- 为什么必须独立：格式化 diff 会淹没同批次里的逻辑改动，审阅者无法分辨哪一行是行为变化。
- 为什么需要 blame 忽略：否则 `git blame` 会把绝大多数行归因到格式化提交，追溯失效。使用方需执行 `git config blame.ignoreRevsFile .git-blame-ignore-revs`。

### F3 ESLint 用 flat config，规则冲突处显式豁免

采用 `eslint` + `eslint-plugin-vue` 的 flat config，启用 `js.configs.recommended`、`typescript-eslint` recommended 与 `pluginVue.configs['flat/essential']`，并在 `package.json` 增加 `lint` 与 `format:check`。

实现时把 Vue 预设从 `flat/recommended` 降为 `flat/essential`：`recommended` 里的排版类规则（`html-indent`、`html-closing-bracket-newline`、`singleline-html-element-content-newline` 等）与 Prettier 直接冲突，首次运行产生 437 个可自动修复的 warning，`eslint --fix` 与 `prettier --write` 会反复改写同一批行。只保留优先级 A 的正确性规则，排版交给 Prettier 独占。

规则取舍：

- `vue/multi-word-component-names` 关闭：现有组件名与路由/视图约定一致，改名没有收益。
- `vue/attributes-order` 与 `vue/max-attributes-per-line` 关闭：与 antd 模板的书写习惯冲突，自动修复会产生大量无意义改动。
- `@typescript-eslint/no-explicit-any` 降为 `warning`：`FieldRenderer` 与 `outputIngress` 的 `any` 深度参与类型收窄，改成 `unknown` 会破坏 `vue-tsc`；先保留 warning 并在配置里注明原因。
- 真正的问题（未使用变量、空对象类型、模板属性连字符）按规则修复，不做豁免。

- 备选：引入 `@vue/eslint-config-typescript` 预设。否决，预设会一次性引入大量与现有代码风格冲突的规则，本次目标是建立基线而不是重写风格。

### F4 生产 CSP 收敛脚本与连接来源

生产策略：

```
default-src 'self';
script-src 'self';
style-src 'self' 'unsafe-inline';
img-src 'self' data: asset: http://asset.localhost;
font-src 'self' data:;
connect-src 'self' ipc: http://ipc.localhost
```

- `script-src 'self'`：不放 `'unsafe-inline'` 也不放 `'unsafe-eval'`；界面没有 `v-html`，也没有动态 `eval`。
- `style-src` 保留 `'unsafe-inline'`：antd v4 运行时注入 `<style>`，且源码有 61 处内联 `style`。收紧到 `'self'` 会直接导致界面样式丢失，收益与风险不成比例。
- `connect-src` 含 `ipc:` 与 `http://ipc.localhost`：Tauri v2 在不同平台的 IPC 走自定义协议或本地 host，缺一会导致 `invoke` 被拦截。
- `img-src` 含 `asset:` 与 `http://asset.localhost`：为后续通过 asset 协议加载本地图片预留，避免再次改策略。

### F5 开发策略独立声明

`devCsp` 单独声明，额外允许 `http://localhost:5173` 与 `ws://localhost:5173`（Vite HMR）。生产策略中不得出现这两个来源。

- 为什么不用同一份策略加条件：CSP 是静态配置，无法在构建时按模式切换；分成两个字段最直接，也便于审查生产策略是否干净。

### F6 CI 步骤插在安装之后、构建之前

顺序：`npm ci` → `npm run lint` → `npm run format:check` → `npm run build` → `npm test`。

- 放在构建之前：静态检查失败时不必再付出 `vue-tsc` 与打包的时间。
- 放在 `npm ci` 之后：lint 依赖开发依赖，必须先安装。

### F7 `CallLogView` 按职责拆分，行为不变

- `composables/useCallLogQuery.ts`：时间窗口、分页、筛选、查询与错误状态。
- `components/CallLogPerformance.vue`：概览页签、指标卡、SVG 图表与图例。
- `components/CallLogTable.vue`：记录页签的列表、排序与分页。
- `components/CallLogDetail.vue`：详情抽屉与错误摘要展示。
- `views/CallLogView.vue`：保留页签切换、筛选栏与上述三者的组装。

拆分原则：只移动代码与提升 props/emit，不改变渲染结果、文案与交互时序；现有组件测试保持通过，必要时只调整挂载路径。

- 备选：一次性重写为组合式 API + 状态机。否决，本次的目标是结构可维护，不是行为重构。

## Risks / Trade-offs

- **[格式化 diff 淹没评审]** → 独立提交 + `.git-blame-ignore-revs`，并在提交信息里注明"纯格式化"。
- **[ESLint recommended 暴露大量问题]** → 先跑自动修复，再把与现有契约冲突的规则逐条豁免并写明理由，避免"为了过 lint 而改坏类型"。
- **[CSP 过严导致白屏或 IPC 失效]** → `style-src` 保留 `'unsafe-inline'`，`connect-src` 保留 IPC 来源；上线前必须做一次 GUI 运行时回归（本机无法启动 GUI 时，该项必须标记为未验证，不能默认通过）。
- **[拆分引入行为漂移]** → 拆分后先跑现有组件测试，再人工比对渲染结构；如测试需要大改，说明拆分越界，应回退。
- **[格式化与后端变更碰同一文件]** → 后端变更先落地（含 `CallLogView.vue` 的一行文案），前端格式化在其后执行，避免反向冲突。

## Migration Plan

1. 先格式化（独立提交），确认 `build` 与 `test` 全绿。
2. 再引入 ESLint，先自动修复，再逐条处理剩余问题。
3. 再改 CSP，做静态断言与 GUI 运行时回归。
4. 最后加 CI 步骤，并用一个临时违规文件验证门禁确实阻断。
5. 回滚：CSP 可回退为 `null`；CI 步骤可单独移除；格式化提交可整体 revert（`.git-blame-ignore-revs` 同步移除）。

## Open Questions

- 图表的坐标几何计算是否也抽成 composable：它当前只服务概览视图，留在组件内更内聚；等出现第二个使用方再抽，不影响本次拆分边界。