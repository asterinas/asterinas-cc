# Proposal

## Why

前端开发工具链目前有 15 项 `npm audit` 告警（2 critical / 2 high / 11 moderate），全部落在 devDependencies：`vitest` 与其依赖的 `tinypool` 为 critical，`vite`（esbuild 传递依赖）与 `happy-dom` 为 high。这些包不随安装包发布（`npm audit --omit=dev` 为 0），但它们在本机与 CI 上处理仓库内外的不可信输入（测试夹具、第三方构建产物），且清退路径已收敛到一次大版本迁移——上一条变更（`frontend-quality-baseline`）已因 Node 20 承载不了修复版本而把这件事留作独立变更。

现在做这件事的时机是依赖刚随 0.6.0 统一升级完：再拖一次就要第二次触碰 `package-lock.json` 与同一批 peer 约束。

## What Changes

- **`vite` 5.4 → 8.4（BREAKING）**：Vite 8 用 Rolldown 取代 Rollup/esbuild 作为打包器（`vite@8` 的依赖里出现 `rolldown`，不再有 `esbuild`），构建产物与 `build.target` 语义需重新验证。
- **`vitest` 2.1 → 5.1（BREAKING）**：Vitest 4 起彻底移除 `tinypool`，同时删除 `environmentMatchGlobs` 与 `poolMatchGlobs` 两个配置项——当前 `vite.config.ts` 正用 `environmentMatchGlobs` 给 13 个组件测试切 happy-dom，必须改为 `test.projects`。
- **`@vitejs/plugin-vue` 5 → 6**：`vite@8` 的 peer 要求，`plugin-vue@5` 只声明到 `vite ^5`。
- **`vue-tsc` 2.1 → 3.3**：`@vue/language-core` 2.x 存在 moderate 告警，修复版本在 3.x。
- **`@vue/test-utils` 2.5.1 → 2.4.11（降级）**：2.5.x 引入的 `editorconfig` / `glob` / `js-beautify` 依赖链带 moderate 告警，2.4.11 是唯一无告警版本。
- **`happy-dom` 20 → 21**：修复 high 级告警。
- **移除 `unplugin-vue-components`**：该包在仓库内没有任何引用（未出现在 `vite.config.ts`，无 `components.d.ts` 产物），antd 组件通过 `main.ts` 的 `app.use(Antd)` 全局注册。直接移除比升级到 32.x 更小、更安全。
- **CI Node 20 → 22**：`vitest@5` 的 engines 为 `^22.12.0 || ^24 || >=26`，`ci.yaml` 里两个 job（`ci` 与 `release`）的 `node-version` 都要改；`package.json` 增加 `engines` 声明，让不满足下限的本地环境尽早暴露。
- **CI 增加依赖审计门禁**：`npm audit --omit=dev --audit-level=moderate` 阻断，避免运行时依赖的漏洞无声回归。

## Capabilities

### New Capabilities

无。本次变更不引入新的系统行为，只调整既有构建与 CI 约束。

### Modified Capabilities

- `frontend-build`: 新增「开发依赖不得保留已知漏洞」需求（全量 `npm audit` 为 0，生产依赖审计在 CI 阻断）与「CI Node 版本满足工具链下限」需求（Node ≥ 22.12、CI 各 job 一致、`engines` 声明与之一致）。

## Impact

- **前端依赖**：`frontend/package.json`（版本、移除 `unplugin-vue-components`、新增 `engines`）、`frontend/package-lock.json`（全量重解析，仍须全部指向公共 registry）。
- **前端配置**：`frontend/vite.config.ts`（`test.environmentMatchGlobs` → `test.projects`；构建目标需在 Rolldown 下复核）。
- **CI**：`.github/workflows/ci.yaml`（两处 `node-version`、新增 audit 步骤）。
- **测试**：273 个前端测试是唯一回归网；`@vue/test-utils` 降级与 happy-dom 主版本变化可能影响 13 个组件测试的 DOM 断言。
- **不涉及**：后端 Rust 代码、TNG 配置与反代行为、`tauri.conf.json`、应用运行时依赖（`vue`、`ant-design-vue`、`@tauri-apps/*` 版本不变）。