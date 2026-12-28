# Proposal

## Why

Rust 与前端依赖已有多处落后于当前最新稳定版：Cargo 侧有 9 个直接依赖跨主版本（`rpi-* 0.11 → 1.5`、`rusqlite 0.31 → 0.44`、`jiff 0.2 → 1.1`、`sha2 0.10 → 0.11`、`base64 0.22 → 0.23`、`thiserror 1 → 2`、`coset 0.3 → 0.4`、`rcgen 0.13 → 0.14`、`windows-sys 0.60 → 0.101`），前端有 `typescript 5.9 → 6.0.3`（TypeScript 7 原生编译器暂无 Vue/ESLint 工具链所需的程序化 API，采用官方建议的最新 Vue 兼容版 TS6）、`@types/node 22 → 26`、`@vue/test-utils 2.4.11 → 2.6.0`、`vue-tsc 3.4.4 → 3.4.5` 等待更新项。其中 `rpi-ai 0.11.x` 的流式批处理会把思考过程尾段排到回答之后，升级到 `1.5.x` 可一并消除该问题。

## What Changes

- **Rust 依赖全量升级**：把所有 workspace 直接依赖更新到当前最新稳定版，并刷新 `Cargo.lock`；随依赖升级适配调用点与类型变化（重点：`rpi-*` 0.11 → 1.5 的 Agent 运行器 API、`rusqlite` 0.44、`jiff` 1.x、`sha2` 0.11、`thiserror` 2、`coset` 0.4、`rcgen` 0.14、`windows-sys` 0.101）。
- **前端依赖全量升级**：更新 `frontend/package.json` 中的直接依赖到当前最新稳定版（含 `typescript` 最新 Vue 兼容版 6.0.3、`@types/node` 26、`@vue/test-utils` 2.6、`vue-tsc` 最新），重新生成 `frontend/package-lock.json`，保持所有 `resolved` 指向 `https://registry.npmjs.org/`，并处理 `overrides` 与 `npm audit` 变化。
- **质量门禁回归**：确保 CI 定义的全套门禁本地通过：`cargo fmt --all --check`、`cargo test --workspace`、`cargo check -p cinfer-proxy --no-default-features`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、前端 `npm run lint` / `format:check` / `build` / `test`、`npm audit --omit=dev --audit-level=moderate` 与全量 `npm audit` 清零。
- **行为回归确认**：依赖升级不改变既有规格行为；重点回归 Agent 模式思考过程/回答展示顺序、调用日志 SQLite 读写、远程证明与证书相关逻辑。

## Capabilities

### New Capabilities

无。本次为依赖与工具链维护，不新增系统能力。

### Modified Capabilities

无。`frontend-build` 已规定 lockfile registry 来源、lint/format 阻断、依赖漏洞清零与 CI Node 版本要求；本次仅使实现继续满足这些既有要求，不改写规格语义。

## Impact

- **依赖清单**：`Cargo.toml` 与各子 crate `Cargo.toml`、`Cargo.lock`、`frontend/package.json`、`frontend/package-lock.json`。
- **Rust 源码**：`confidential-inference-agent`（rpi API 适配）、`pre-tng-proxy`（jiff / rusqlite / windows-sys）、`confidential-inference-core`（base64 / sha2 / rusqlite / windows-sys）、`trace-recheck`（base64 / coset / rcgen / sha2 / thiserror）。
- **前端**：TypeScript 7 与类型声明升级可能触发 `vue-tsc` 类型错误或测试断言调整；构建产物与现有 UI 行为保持不变。
- **范围外**：不升级 GitHub Actions 版本、不更换 TNG 外部二进制、不改动业务逻辑与 OpenSpec 主规格；当前工作区已有的 `Cargo.lock` 未提交改动（`pxfm` 小版本）随本次 lockfile 刷新一并处理。
