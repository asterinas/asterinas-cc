# Design

## Context

动机与变更范围见 `proposal.md`。当前约束（已核实）：

- Rust workspace 含 6 个成员 crate；直接依赖跨主版本的清单由 `cargo update --dry-run --verbose` 给出：`base64 0.22→0.23`、`coset 0.3→0.4`、`jiff 0.2→1.1`、`rcgen 0.13→0.14`、`rpi-* 0.11→1.5`（`rpi-ai 2.0.0` 已 yanked，当前可用最新为 `1.5.0`）、`rusqlite 0.31→0.44`、`sha2 0.10→0.11`、`thiserror 1→2`、`windows-sys 0.60→0.101`，另有少量传递依赖（`generic-array`、`globset`、`target-lexicon`、`yaml_serde`）随 lockfile 刷新。
- 前端 `npm outdated` 给出：`typescript 5.9.3→7.1.2`、`@types/node 22.20.8→26.6.12`、`@vue/test-utils 2.4.11→2.6.0`、`vue-tsc 3.4.4→3.4.5`；其余直接依赖已是当前最新。TypeScript 7 原生编译器暂不提供 Vue 工具链（`vue-tsc`）与 `typescript-eslint` 所需的程序化 API，官方建议 Vue 项目继续使用 6.0 系列，因此前端实际采用最新兼容版 `typescript 6.0.3`。
- `rpi-ai 0.11.x` 的流式批处理存在思考过程尾段被排到回答之后的缺陷，`0.15.0` 起修复；本次升级 `rpi-*` 到 `1.5.x` 需适配 `confidential-inference-agent` 的装配与事件适配代码。
- CI 质量门禁（`.github/workflows/ci.yaml`）：`cargo fmt --all --check`、前端 `npm ci`、`npm audit --omit=dev --audit-level=moderate`、`npm run lint`、`npm run format:check`、`npm run build`、`npm test`、`cargo test --workspace`、`cargo check -p cinfer-proxy --no-default-features`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`。`frontend-build` 规格还要求全量 `npm audit` 为 0 且 lockfile 全部指向公共 npm registry。
- 当前工作区已有未提交的 `Cargo.lock` 改动（`pxfm 0.2.4→0.2.5`），随本次 lockfile 刷新一并保留/覆盖，不回退用户已有改动。

## Goals / Non-Goals

**Goals:**

- 把 Rust 与前端直接依赖升级到实现时的最新稳定版（Cargo 以 crates.io 最新未 yank 且满足 MSRV 的版本为准，npm 以 registry 最新版为准）。
- 保持既有公开行为、IPC/事件契约与 OpenSpec 规格不变，质量门禁全绿。
- lockfile 来源仍符合仓库规范：`Cargo.lock` 指向 crates.io，`package-lock.json` 的 `resolved` 全部指向 `https://registry.npmjs.org/`。

**Non-Goals:**

- 不升级 GitHub Actions 的 action 版本，不替换 TNG 外部二进制，不改业务逻辑或 UI 交互。
- 不顺手重构与升级无关的模块，不删除已有测试断言以换取通过。
- 不修改主规格（本次为工具链/依赖维护，无规格级行为变化）。

## Decisions

### D1 目标版本口径：最新稳定版 + 现有工具链下限

Rust 以 `cargo update --dry-run` 能解析到的当前最新非 yank 版本为目标，并遵守 `rust-version = "1.94"`；如某个目标版本强制要求更高 MSRV，则同步提升 workspace `rust-version` 并在变更说明中记录，而不是停留在旧版本。前端以 npm registry 的 `latest` 为目标，保持 `engines.node >= 22.12` 与 CI Node 22 不变。

- 备选：只升 semver 范围内的 patch/minor。否决——无法解决 `rpi`、`rusqlite`、`typescript` 等跨主版本落后，且不能消除 `rpi-ai` 已知流式顺序缺陷。

### D2 Rust 升级先改清单、再统一解析 lockfile、最后编译驱动适配

先修改各 `Cargo.toml` 的版本约束到目标主版本，再执行一次 `cargo update` 刷新 `Cargo.lock`，之后通过 `cargo check --workspace --all-targets` / `cargo test --workspace` / `cargo clippy` 的报错逐项适配调用点，不手改 `Cargo.lock`。`rpi-*` 四个 crate 必须同版本升级，避免 `rpi-agent` / `rpi-harness` / `rpi-ai` 之间类型不匹配。

- 备选：保留旧版本约束仅做 `cargo update`。否决——Cargo 的 `0.x` caret 语义会锁死在当前 minor（如 `^0.11.0` 只允许 `<0.12.0`）。
- 备选：逐个 crate 单独升级并提交中间态。否决——rpi 四件套与 `rusqlite` 等存在共享类型，拆开升级只会增加无法编译的中间状态。

### D3 前端以公共 registry 重新解析 lockfile，审计与 overrides 同批复核

更新 `frontend/package.json` 目标版本后，在 `NPM_CONFIG_REGISTRY=https://registry.npmjs.org/`（或等价显式参数）下重新生成 `package-lock.json`，确保所有 `resolved` 为公共 registry。升级后重跑全量 `npm audit`；现有 `overrides`（`glob`、`minimatch`、`editorconfig`）仅在确认不再需要且审计仍为 0 时移除，否则保留或按新依赖链调整。

- 备选：只跑 `npm update`。否决——`npm update` 不会跨出 `package.json` 的主版本范围，且可能沿用内网 registry 写入 lockfile。

### D3b TypeScript 采用 6.0.3 而非 7.1.2

TypeScript 7 是原生编译器，暂不提供 Vue 工具链与 `typescript-eslint` 所需的程序化 API（`vue-tsc` 报 `typescript/lib/tsc` 不可解析，`typescript-eslint` 明确拒绝 TS 7）。官方公告建议 Vue 项目继续使用 TypeScript 6.0；`typescript 6.0.3` 是当前最新兼容版本。备选方案（升级到支持 TS 7 的 `vue-tsc`）不存在，`vue-tsc` 最新 3.4.5 仍只支持 JS API；不采用 `npm:@typescript/typescript6` 别名方案，因为项目本身没有必须使用 TS 7 原生 `tsc` 的场景，直接使用 6.0.3 更简单且保持 `typecheck`/`build` 脚本不变。

### D4 质量门以 CI 命令逐条复现，不接受放宽门禁

实现完成后在本地逐条执行与 `.github/workflows/ci.yaml` 相同的命令，并额外执行全量 `npm audit`（规格要求为 0）。`cargo clippy -- -D warnings` 与 lint/format 必须真实通过；不得通过删除断言、放宽 lint 规则或忽略告警来过关。若 TypeScript 7 与当前 `vue-tsc` 存在 peer/类型不兼容，则同步升级到兼容的最新 `vue-tsc` 并修正类型，而不是降级 TypeScript。

- 备选：只跑测试不跑 clippy/audit。否决——CI 会阻断，且无法证明“质量门正常通过”。

### D5 行为回归聚焦依赖影响面

除既有单测外，重点确认：Agent 模式思考过程与回答的事件顺序（`rpi-ai` 升级的直接收益）、`pre-tng-proxy` 调用日志的 SQLite 读写与迁移、`confidential-inference-core` 证书/摘要与 Windows 进程逻辑、`trace-recheck` 的 COSE/CBOR 与证书解析。测试若暴露出旧实现依赖旧版行为的缺陷，按规格修正实现，不放宽断言。

## Risks / Trade-offs

- **[rpi 0.11 → 1.5 API 与行为变化]** 事件类型、harness 选项、provider 接口可能不兼容 → 编译错误驱动适配 `confidential-inference-agent/src/config.rs` 与 `runner.rs`，保持对前端暴露的 `InferenceEvent` 形状不变，并用现有 agent 测试与手工/单测验证思考过程顺序。
- **[rusqlite 0.31 → 0.44 bundled SQLite 升级]** SQL 行为或 API（`params`、`Row`、事务）变化可能影响已有调用日志与证明历史库 → 跑全量 workspace 测试与迁移测试，确认旧库文件可读、schema 迁移正常。
- **[jiff 0.2 → 1.1 时区 API 变化]** 调用日志本地时间格式化可能受影响 → 跑 `pre-tng-proxy` 相关测试并检查时间戳输出。
- **[TypeScript 7 与 vue-tsc/@types/node 26 兼容性]** 新类型检查可能报既有代码错误或工具链不兼容 → 优先升级到兼容最新版本并修正类型；若 `@types/node 26` 暴露 Node 22 不存在的 API，改为按实际运行时 API 调整代码而非降级。
- **[npm audit 新告警]** 升级后可能出现新的传递依赖告警 → 按 `frontend-build` 规格处理到全量 audit 为 0，必要时调整 `overrides`。
- **[Windows 专属依赖无法在 macOS/Linux 本机编译验证]** `windows-sys 0.60 → 0.101` 路径/常量可能变化 → 审查 `cfg(windows)` 代码并尽量用交叉 target check（若已安装 target）；CI 覆盖 Linux，必要时在任务中记录需 Windows/CI 验证的残余风险。

## Migration Plan

1. 修改 Rust 各 `Cargo.toml` 直接依赖到目标版本，刷新 `Cargo.lock`，按编译错误适配 `confidential-inference-agent`、`pre-tng-proxy`、`confidential-inference-core`、`trace-recheck`。
2. 修改 `frontend/package.json` 目标版本，使用公共 registry 重新生成 `package-lock.json`，按类型/测试错误适配前端代码与配置。
3. 逐条执行 CI 质量门命令与全量 `npm audit`，全部通过后检查 lockfile 来源与 diff 范围。
4. 回滚策略：本次改动集中在清单、lockfile 与少量适配代码，可按文件整体 revert；不涉及数据格式或外部协议不可逆变更。

## Open Questions

无阻塞问题。具体补丁版本与是否需要调整 `overrides` 在实现时按 registry 实际解析结果确定。
