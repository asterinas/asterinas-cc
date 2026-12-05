# Tasks

## 1. 依赖升级与 lockfile

- [x] 1.1 在 `frontend/package.json` 升级 `vite` 到 8.x、`vitest` 到 5.x、`vue-tsc` 到 3.x、`@vitejs/plugin-vue` 到 6.x、`happy-dom` 到 21.x、`@vue/test-utils` 降到 2.4.11，移除 `unplugin-vue-components`，新增 `engines`（`node: ">=22.12"`），验证 `npm install` 成功且 `npm ls vite vitest vue-tsc @vitejs/plugin-vue` 无 peer 冲突
- [x] 1.2 验证重新解析后的 `frontend/package-lock.json` 中所有 `resolved` 仍指向 `https://registry.npmjs.org/`，且不残留 `unplugin-vue-components` 条目
- [x] 1.3 在 `README.md` 的「开发」章节补充前端 Node 最低版本（≥22.12），验证按文档顺序执行 `npm install` 与 `npm test` 可正常完成

## 2. 测试环境配置迁移

- [x] 2.1 改造 `frontend/vite.config.ts`：用 `test.projects`（node 项目 + happy-dom 项目，后者覆盖 `**/*.component.test.ts`）替换已删除的 `environmentMatchGlobs`，验证 `npm test` 能正常收集并执行测试
- [x] 2.2 运行 `npm test`，验证 25 个测试文件、273 个用例全部通过，且 13 个组件测试确实在 happy-dom 下运行（不是被静默跳过）
- [x] 2.3 复核 13 个组件测试中依赖 DOM 语义的断言（布局属性、事件、`innerHTML` 规范化），验证 happy-dom 21 与 `@vue/test-utils` 2.4.11 下无需放宽断言即可通过；若失败，先判断是实现缺陷还是断言过拟合

## 3. 构建产物验证

- [x] 3.1 运行 `npm run build`（`vue-tsc --noEmit && vite build`），验证类型检查与 Rolldown 打包均成功
- [x] 3.2 检查 `frontend/dist` 产物：入口 HTML 的资源引用可解析、CSS 与 JS 均产出、目录结构与迁移前一致（`tauri.conf.json` 的 `frontendDist` 仍能定位）
- [x] 3.3 记录迁移前后 `dist` 的体积量级并确认无异常膨胀或资源缺失，验证 `build.target: "es2021"` 在 Rolldown 下仍生效

## 4. CI 与审计门禁

- [x] 4.1 把 `.github/workflows/ci.yaml` 中两处 `node-version: '20'`（质量门禁 job 与出包 job）改为 `'22'`，验证两处一致且与 `package.json` 的 `engines` 下限不矛盾
- [x] 4.2 在 `npm ci` 之后插入 `npm audit --omit=dev --audit-level=moderate` 阻断步骤，验证本地以同一命令执行时退出码为 0
- [x] 4.3 用一个临时探针验证 audit 门禁确实阻断（构造已知漏洞依赖或人为提升 audit-level），验证违规时退出码非 0，移除探针后恢复 0
- [x] 4.4 运行全量 `npm audit`，验证漏洞总数为 0（critical / high / moderate 均为 0），并记录该次输出作为验收依据

## 5. 集成校验

- [x] 5.1 依次运行 `npm run lint`、`npm run format:check`、`npm run build`、`npm test`，验证四项全绿且用例数与迁移前一致（273）
- [x] 5.2 运行 `openspec validate upgrade-frontend-toolchain --strict`，验证变更通过严格校验

## Workflow follow-up

- 把 `frontend-build` 的增量同步进主规格，再归档本变更。
- 归档后确认工作区只剩刻意保留的本地改动（`resources/tng-aarch64-apple-darwin` 执行位）。