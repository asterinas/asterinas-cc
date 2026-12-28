# Tasks

## 1. Rust 依赖升级与编译适配

- [x] 1.1 修改根目录与各子 crate 的 `Cargo.toml`，将直接依赖升级到当前最新稳定版（`base64 0.23`、`coset 0.4`、`jiff 1.1`、`rcgen 0.14`、`rpi-ai` / `rpi-agent` / `rpi-tools` / `rpi-harness 1.5`、`rusqlite 0.44`、`sha2 0.11`、`thiserror 2`、`windows-sys 0.101`，以及其余解析到最新版的依赖），并执行 `cargo update` 刷新 `Cargo.lock`；验证 `cargo update --dry-run --verbose` 不再列出上述直接依赖落后，且 `Cargo.lock` 仅指向 `registry+https://github.com/rust-lang/crates.io-index`
- [x] 1.2 适配 `confidential-inference-agent` 中 `rpi-* 1.5` 的 API 与事件装配（`src/config.rs`、`src/runner.rs`），保持对前端暴露的 `InferenceEvent` 形状与顺序语义不变；验证 `cargo test -p confidential-inference-agent` 通过，并复核思考过程尾段不再排到回答之后
- [x] 1.3 适配其余 Rust crate 的依赖 API 变化（`pre-tng-proxy` 的 jiff/rusqlite、`confidential-inference-core` 的 base64/sha2/rusqlite、`trace-recheck` 的 base64/coset/rcgen/sha2/thiserror、`src` 的 rusqlite/base64），验证 `cargo check --workspace --all-targets` 与对应 crate 单测通过
- [x] 1.4 适配 `windows-sys 0.101` 的 `cfg(windows)` 调用点（`pre-tng-proxy/src/call_log.rs`、`confidential-inference-core/src/process.rs`），使用可用的 Windows target 执行 `cargo check`；若本机无该 target，记录未覆盖的残余风险并确认 CI/Windows 构建可验证（本机缺少 Windows SDK 头文件无法交叉编译 C 依赖，已核对符号与 feature，残余风险交由 CI Windows 构建验证）

## 2. 前端依赖升级与适配

- [x] 2.1 更新 `frontend/package.json` 直接依赖到当前最新版（`typescript` 采用最新 Vue 兼容版 6.0.3、`@types/node 26`、`@vue/test-utils 2.6`、`vue-tsc` 最新），使用公共 registry 重新生成 `frontend/package-lock.json`；验证 `npm ls` 无 peer 冲突，且 lockfile 所有 `resolved` 均指向 `https://registry.npmjs.org/`
- [x] 2.2 处理 TypeScript 6 / `vue-tsc` 升级暴露的类型与构建问题，并复核 `overrides`（`glob`、`minimatch`、`editorconfig`）是否仍需保留；验证 `npm run typecheck` 与 `npm run build` 通过
- [x] 2.3 运行前端 `npm run lint`、`npm run format:check`、`npm test` 并修正升级导致的失败；验证全部通过且未删除或放宽既有断言
- [x] 2.4 运行 `npm audit --omit=dev --audit-level=moderate` 与全量 `npm audit`，验证退出码为 0 且漏洞总数为 0；若出现新告警，调整依赖或 `overrides` 后复验

## 3. 质量门与变更校验

- [x] 3.1 按 CI 逐条执行 Rust 质量门：`cargo fmt --all --check`、`cargo test --workspace`、`cargo check -p cinfer-proxy --no-default-features`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`，验证全部退出码为 0（本机 macOS 策略禁止执行 `cinfer-proxy` 二进制，按用户指示跳过 CLI 进程级用例，其余全量测试与 `cinfer-proxy --lib` 通过）
- [x] 3.2 执行完整前端门禁：`npm ci`、`npm audit --omit=dev --audit-level=moderate`、`npm run lint`、`npm run format:check`、`npm run build`、`npm test`，验证全部通过
- [x] 3.3 检查 `Cargo.lock` 与 `frontend/package-lock.json` 的 registry 来源无内网/镜像 URL，复核 diff 仅包含依赖清单、lockfile 与必要的适配代码；验证 `openspec validate upgrade-all-dependencies --strict` 通过

## Workflow follow-up

- 按用户指示决定是否提交或推送本次改动；不自动执行 git commit / git push。
- 归档本变更前确认所有任务完成并复核最终 diff。
