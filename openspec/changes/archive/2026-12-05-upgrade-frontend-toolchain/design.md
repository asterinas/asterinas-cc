# Design

## Context

动机见 `proposal.md`。实现前需要知道的现状约束（均已实测）：

- `frontend/package.json` 当前：`vite ^5.4.0`、`vitest ^2.1.0`、`vue-tsc ^2.1.0`、`@vitejs/plugin-vue ^5.1.0`、`@vue/test-utils ^2.5.1`、`happy-dom ^20.14.5`、`unplugin-vue-components ^0.27.0`（解析为 0.27.5）。
- `frontend/vite.config.ts` 用 `test.environmentMatchGlobs` 把 `**/*.component.test.ts` 切到 happy-dom，其余走 node。
- 测试规模：25 个测试文件、273 个用例，其中 13 个是 `*.component.test.ts`。
- `main.ts` 用 `app.use(Antd)` 全局注册组件；`unplugin-vue-components` 在仓库内零引用，也没有 `components.d.ts` 产物。
- `.github/workflows/ci.yaml` 有两处 `node-version: '20'`（质量门禁 job 与出包 job 各一处），`package.json` 没有 `engines` 字段。
- 实测目标版本约束：`vite@8` engines `^20.19 || >=22.12`，依赖 `rolldown`（不再有 `esbuild`）；`vitest@5` engines `^22.12 || ^24 || >=26`，peer `vite ^6.4 || ^7 || ^8`；`vitest@4.1.11` peer 已含 `vite ^8`，但其 `@vitest/mocker` 仍有 moderate 告警。
- 本机 Node 为 v24.14.1，可直接承载目标工具链；CI 为 Node 20，是唯一硬卡点。

## Goals / Non-Goals

**Goals:**

- 依赖树在 audit 口径上清零，并且这条状态有门禁保护，不会再次无声退化。
- 迁移只触碰构建与测试工具链，应用运行时行为与打包产物语义保持不变。
- 迁移失败时能以一次 revert 回到当前可用状态。

**Non-Goals:**

- 不升级运行时依赖（`vue`、`ant-design-vue`、`@tauri-apps/*`）与 Rust 侧依赖。
- 不借机调整测试结构、不重写断言、不追求覆盖率变化。
- 不引入新的构建插件或替换 Tailwind 方案。
- 不改 `tauri.conf.json` 的 CSP 与打包配置。

## Decisions

### D1 vite 8 与 vitest 5 必须同批升级

`vitest@5` 的 peer 是 `vite ^6.4 || ^7 || ^8`，而 `vite@8` 只能由 `@vitejs/plugin-vue@6` 承载（5.x 的 peer 只到 `vite ^5`）。三者构成一条不可拆的升级链，任何中间态都会落到 peer 冲突或运行时不兼容。

- 备选：只升 vite 到 7 保留 vitest 2。否决——`vitest@2` 的 peer 上限是 `vite ^6`，且 vite 7 仍在 `esbuild <=0.24.2` 的告警链上，清不干净。
- 备选：升到 `vitest@4`。否决——`4.1.11` 的 `@vitest/mocker` 仍是 moderate，audit 无法清零。

### D2 测试环境切换改用 `test.projects`，不用逐文件 docblock

`environmentMatchGlobs` 在 Vitest 4 已被删除（不是废弃），必须迁移。改用 `test.projects` 声明两个项目：node 环境覆盖其余测试，happy-dom 环境覆盖 `**/*.component.test.ts`，两边共用同一份 `include` 语义。

- 备选：给 13 个组件测试逐个加 `// @vitest-environment happy-dom` 注释。否决——环境契约会散落到测试文件里，新增组件测试忘写注释时表现为难以定位的 DOM 缺失错误；`projects` 让规则留在配置中，且是官方推荐的替代路径。
- 备选：全局改用 happy-dom。否决——node 侧的纯逻辑测试（格式化、路径处理、配置解析）在 node 环境更快也更贴近真实运行条件，且会掩盖对 DOM 的意外依赖。

### D3 移除 `unplugin-vue-components`，不升级到 32

该包在 `vite.config.ts` 中没有注册，仓库内没有 `components.d.ts`，antd 组件由 `main.ts` 的 `app.use(Antd)` 全局注册。它对构建没有任何贡献，其传递依赖 `minimatch` 是本次 11 项 moderate 之一的来源。

- 为什么不用升级路径：升级到 32.x 能消掉同一条告警，但会保留一个无人使用、却在每次依赖更新时继续参与 peer 解析的包。
- 验证方式：移除后 `npm run build` 与 273 个测试必须全绿；若模板中存在依赖自动导入的组件，构建会直接报未解析组件，可立即发现。

### D4 `@vue/test-utils` 降级到 2.4.11，并用 `overrides` 抬升 `js-beautify` 的传递链

2.5.x 引入的 `editorconfig` / `glob` / `js-beautify` 依赖链带 moderate 告警，降级到 2.4.11 属于版本回退，需靠 273 个测试确认没有用到 2.5 才有的行为。

**实现时修正了这条决策的前提**：仅降级到 2.4.11 并不能清零，仍剩 4 项 moderate（`js-beautify` / `editorconfig` / `glob` / `minimatch`）。原因是 2.4.11 声明 `js-beautify: ^1.14.9`，解析到 1.15.4，而 1.15.4 钉死 `glob ^10.3.10`，其 semver 范围内没有修复版；只有 `js-beautify@2.x` 才带 `glob ^13`，而 13 仍落在 `<=14.0.5` 的告警区间内。`npm audit fix` 对此报 "up to date"。

因此增加 `overrides`：

```json
"overrides": {
  "glob": "^14.0.7",
  "minimatch": "^11.0.10",
  "editorconfig": "^4.0.3"
}
```

- 为什么覆盖是安全的：`@vue/test-utils` 把 beautify 源码**内联**进了自己的 dist，外部 `js-beautify` 包只被声明、运行时不会被加载；`glob` 与 `editorconfig` 只在 js-beautify 的 CLI 路径上使用，测试从不触发。覆盖后 audit 归零，147 个组件用例与 126 个 node 用例全部通过。
- 备选：接受这 4 项 moderate 并在规格里豁免。否决——会把本次变更的核心目标（全量 audit 为 0）缩水，且这 4 项与本次升级的是同一条依赖链。

### D5 CI 用 Node 22，不用 24

`vitest@5` 的下限是 `22.12`。Node 22 是当前 LTS，`setup-node` 的 `'22'` 会解析到最新的 22.x（已满足 22.12）；Node 24 虽然也在支持范围，但把 CI 推到更新的主版本对本次迁移没有收益，反而扩大与本地开发环境的差异面。

- `engines` 声明写成 `>=22.12`，与 CI 保持一致；同时**不**开启 `engine-strict`，让本地 Node 20 只得到警告而不是安装失败（仓库仍可能被旧环境打开）。

### D6 审计门禁只阻断生产依赖，全量清零作为变更期校验

CI 增加 `npm audit --omit=dev --audit-level=moderate`（阻断）；全量 `npm audit` 为 0 作为本次迁移的验收条件与依赖变更时的检查项，不进入 CI 阻断。

- 为什么不阻断全量：开发依赖的传递性告警会在**没有任何仓库改动**的情况下出现，历史 PR 会在重跑时突然变红，而修复动作属于计划性升级，不适合被动触发。
- 为什么仍要门禁生产依赖：`--omit=dev` 对应"是否随安装包发布"，这一维度一旦出现漏洞就是产品风险，必须阻断。
- 备选：完全不设门禁。否决——本次 15 项告警正是长期无人校验的结果。

### D7 接受 Rolldown 作为打包器，但把产物差异当作显式验收项

`vite@8` 的依赖列表里是 `rolldown` 而非 `esbuild`，即打包器已换。`build.target: "es2021"` 与 `dist` 产物结构需在迁移后复核，不能假定与 Rollup 时期一致。

- 处理方式：迁移后除跑测试外，还要检查 `npm run build` 产物能被 Tauri 的前端加载路径正常使用（`frontendDist` 指向 `frontend/dist`），并把"构建产物结构未变"作为一项独立验收。

### D8 迁移顺序：依赖与配置先行，CI 版本后置

先在本地完成依赖升级、`vite.config.ts` 改造与 273 测试回归，再把 `ci.yaml` 的 Node 版本与 audit 步骤改掉。反过来会让 CI 在依赖尚未就绪时就因 Node 版本不匹配而失败，掩盖真实问题。

### D9 显式声明 `@types/node` 并把 `lib` 抬到 ES2022

升级后 `npm run build` 首次运行报出两类类型错误，都不是代码缺陷：

- `Cannot find module 'node:fs'` / `Cannot find name 'process'`：`tsconfig.json` 的 `types` 只放行 `vite/client`，而 Vitest 2 的声明文件会顺带把 node 类型拉进来。Vitest 5 按迁移指南移除了这个副作用，node 类型必须显式声明。
- `Property 'at' does not exist`：`lib` 是 `ES2021`，而 `Array.prototype.at` 属于 ES2022。之前同样是被顺带引入的 node 类型链把 lib 抬高了，属于隐式依赖而非有意配置。

处理：`types` 增加 `"node"`，`target` 与 `lib` 改为 `ES2022`，并在 `devDependencies` 显式加入 `@types/node@^22`（与 `engines` 的 Node 22 对齐，也满足 `vitest@5` 的 peer 要求）。

- 为什么不改 `vite.config.ts` 的 `build.target`：那是实际产物目标，改动会影响发布包；本次只修正类型检查的可见范围。源码早已使用 `.at()`，产物行为不变。
- 备选：只加 `@types/node` 不动 `lib`。否决——`@types/node@22` 只引用 `es2020`，`.at()` 的报错不会消失。

## Risks / Trade-offs

- **[Rolldown 与 Rollup 的产物差异]** 打包器更换可能改变 chunk 划分、CSS 提取顺序或 target 降级结果，而前端测试只覆盖组件行为、不覆盖打包产物 → 迁移后单独验证 `dist` 产物（文件结构、入口引用、体积量级）并确认 Tauri 能加载。
- **[happy-dom 20 → 21 的 DOM 行为变化]** 13 个组件测试依赖真实 DOM 语义，主版本升级可能改变布局属性、事件或 `innerHTML` 规范化 → 以 273 个测试全绿为准；若出现断言失败，先判断是实现缺陷还是断言过拟合，不允许为了让测试通过而放宽断言。
- **[`@vue/test-utils` 降级丢失 2.5 行为]** 属于版本回退，2.5 新增能力在 2.4.11 不存在 → 若测试失败，优先改用 2.4.11 支持的等价写法，而不是升回去。
- **[审计结果依赖 registry 与 advisory 数据库]** 同一份 lockfile 在不同时间可能得到不同 audit 结论 → 验收时记录当时的 audit 输出；CI 门禁只对生产依赖阻断，降低噪声触发面。
- **[Node 版本跃迁影响其他贡献者]** 从 20 跳到 22 会让仍用 Node 20 的本地环境无法运行测试 → `engines` 声明 + 在变更说明中写明最低版本，不使用 `engine-strict` 阻断安装。

## Migration Plan

1. 修改 `frontend/package.json` 依赖版本、移除 `unplugin-vue-components`、增加 `engines`；重新解析 `package-lock.json` 并确认所有 `resolved` 仍指向公共 registry。
2. 改造 `frontend/vite.config.ts` 的 `test` 配置（`projects` 取代 `environmentMatchGlobs`）。
3. 本地跑 `npm run lint`、`npm run format:check`、`npm run build`、`npm test`，全绿后检查 `dist` 产物。
4. 修改 `.github/workflows/ci.yaml`：两处 `node-version` 改为 22，插入生产依赖审计步骤。
5. 用临时探针验证 audit 门禁确实阻断（构造一个已知漏洞版本或验证退出码语义），随后移除探针。

**Rollback**：整批改动集中在 `package.json`、`package-lock.json`、`vite.config.ts`、`ci.yaml` 四个文件，一次 revert 即可回到当前可用状态；不涉及需要数据或配置迁移的持久状态。