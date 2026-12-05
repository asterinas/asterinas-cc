# Tasks

## 1. 新建 `pre-tng-proxy` crate 并整体迁移模块

- [x] 1.1 在根 `Cargo.toml` 的 `members` 增加 `pre-tng-proxy`，新建 `pre-tng-proxy/Cargo.toml`（`tokio` / `reqwest` / `serde` / `serde_json` / `getrandom`，`[target.'cfg(unix)']` 与 `cfg(windows)` 段先照搬），验证 `cargo check -p pre-tng-proxy` 通过
- [x] 1.2 把 `cache_salt.rs`、`proxy.rs`、`call_log.rs`、`call_observer.rs` 从 `confidential-inference-core/src/` 迁入 `pre-tng-proxy/src/`，建立对应 `lib.rs` 导出；验证 `cargo test -p pre-tng-proxy` 全绿
- [x] 1.3 修迁移引入的编译问题：`proxy.rs` 测试里的 `crate::config::pick_free_port()` 换成 crate 内 5 行本地实现（bind `127.0.0.1:0` 读端口），确认 `pre-tng-proxy` 不再反向依赖 `config`；验证 `cargo clippy -p pre-tng-proxy --all-targets -- -D warnings` 无告警

## 2. 为 call log 引入 `call-log` feature

- [x] 2.1 在 `pre-tng-proxy/Cargo.toml` 声明 `[features] default = []` 与 `call-log = ["dep:rusqlite", "dep:jiff", "dep:libc", "dep:windows-sys"]`，把 `rusqlite` / `jiff` / `libc` / `windows-sys` 改为 optional；确认该 feature 不暴露为 CLI 侧可选开关（`cinfer-proxy` 恒以 `default-features = false` 依赖）；验证 `cargo check -p pre-tng-proxy --no-default-features` 通过
- [x] 2.2 按设计 D2 加两套 `CallGuard` 定义（feature 开启用真实实现，关闭用 `begin` 恒返回 `None` 的空实现），使 `handle_conn` 内的 `call.as_mut()` 调用点无需加 `#[cfg]`；验证两种 feature 组合下 `cargo clippy -p pre-tng-proxy --all-targets -- -D warnings` 与 `--no-default-features` 版本均无告警
- [x] 2.3 门控 call log 专属代码：`x-confidential-inference-log-source` / `x-confidential-inference-request-id` 的读取与剥离、`wall_ms` 等仅供观测使用的辅助函数，以及 `start_proxy_with_log` 的签名（关闭时只导出 `start_proxy`）；验证关闭 feature 时无 `dead_code` 告警
- [x] 2.4 为关闭 `call-log` 的路径补最小集成测试：起 mock 上游，断言三类端点的 path 注入、加盐、非法 model 返回 400、超限返回 413 仍然成立；验证 `cargo test -p pre-tng-proxy --no-default-features` 全绿

## 3. `confidential-inference-core` 改为依赖并 `pub use`

- [x] 3.1 删除 core 中已迁出的四个源文件，把 `src/lib.rs` 改为 `pub use pre_tng_proxy::{cache_salt, proxy, call_log};` 并保留原有顶层 `pub use`（`CacheSaltHandle`、`start_proxy`、`ProxyRoute` 等）；`Cargo.toml` 移除 `rusqlite` / `jiff` / `getrandom`、新增 `pre-tng-proxy = { path = "../pre-tng-proxy", features = ["call-log"] }`；验证 `cargo check -p confidential-inference-core` 通过
- [x] 3.2 确认 GUI 侧 `src/` 一行未改仍可编译：验证 `cargo check --workspace` 通过，且 `git diff --stat src/` 为空
- [x] 3.3 验证行为未变：`cargo test --workspace` 全绿，重点确认 `tests/agent_log_group.rs` 与 `tests/call_log_ui_usage.rs` 不受影响

## 4. 新增 `cinfer-proxy` bin crate

- [x] 4.1 在 `members` 增加 `cinfer-proxy`，`Cargo.toml` 以 `pre-tng-proxy = { path = "../pre-tng-proxy", default-features = false }` 依赖；验证 `cargo check -p cinfer-proxy` 通过
- [x] 4.2 实现参数解析（`--listen` / `--upstream` / `--remote-host` 必需，`--cache-salt` / `--cache-salt-mode` / `--cache-salt-random` 可选）；补单测覆盖「缺 `--remote-host` 以非零码退出且不监听」「`--listen 192.168.1.5:8080` 被拒」「`--listen` 仅接受 `127.0.0.1`/`0.0.0.0`」；验证 `cargo test -p cinfer-proxy` 全绿
- [x] 4.3 组装 `ProxyRoute`（`models_origin: None`、`models_ca_files: vec![]`）并按盐参数构造 `CacheSaltPolicy`（无盐参数时为 `Ignore`，`--cache-salt` 为 `Add`，`--cache-salt-mode overwrite` 为 `Overwrite`），调用不带日志的 `start_proxy`（不是 `start_proxy_with_log`）；验证端到端集成测试：起 mock 上游，断言 `/models/{encoded}` path 注入、无盐参数时 body 字节完全一致、`--cache-salt` 时注入成功、`GET /v1/models` 返回明确失败且上游未收到请求（进程内用例）；「不产生日志文件」由进程级用例覆盖
- [x] 4.4 实现信号处理：Unix 挂 `SIGTERM` + `SIGINT`，Windows 挂 `ctrl_c`，收到后调用 `ProxyHandle::stop()` 并以退出码 0 终止；验证方式：进程级集成测试 spawn 真实二进制，断言退出码为 0 且 `--listen` 端口在退出后可被重新绑定（由 `cargo test --workspace` 全量执行）
- [x] 4.5 实现 `--help` 与启动时向 stderr 打印生效参数，`--help` 中明确说明 `--remote-host` 须填网关 `IP[:端口]` 而非本机地址，并说明模型发现须绕过本进程直连 envoy-capi；验证手工执行 `cinfer-proxy --help` 输出包含这两条说明，且三个必需参数齐全时 stderr 出现生效值
- [x] 4.6 在 `README.md` 的「Rust crate 结构」表补 `pre-tng-proxy` 与 `cinfer-proxy` 两行、更新依赖方向描述，并新增一节 `cinfer-proxy` 用法（最小命令、三个必需参数含义、盐参数三态、不接管 tng 的边界、模型发现须直连 envoy-capi、不记录调用日志、独立分发与下载方式）；验证按文档给出的最小命令可实际启动并转发一次请求

## 5. CI 编译门禁与整体校验

- [x] 5.1 在 `.github/workflows/ci.yaml` 的 `ci` job 中增加 `cargo check -p cinfer-proxy --no-default-features`，位置在现有 `cargo test --workspace` 之后；验证本地以相同命令执行通过，并说明该步覆盖 feature 关闭路径
- [x] 5.2 跑一遍完整门禁：`cargo fmt --all --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo test --workspace`、`cargo check -p cinfer-proxy --no-default-features` 全部通过
- [x] 5.3 确认本变更的提交未触碰并行前端变更的范围：按本变更的提交范围校验 `git diff --stat <base>..HEAD -- frontend/ openspec/specs/gui-shell/spec.md` 为空（不要直接看工作区，工作区可能已被并行前端变更改动）

## 6. CI 独立发布产物

- [x] 6.1 在 `.github/workflows/ci.yaml` 新增 `release-cli` job：`if: startsWith(github.ref, 'refs/tags/')`、`needs: [ci, check_version]`，矩阵复用现有 4 个平台目标（Windows x86_64 / Linux x86_64 / Linux aarch64 / macOS aarch64），步骤只含 checkout、`dtolnay/rust-toolchain`（带 target）、`Swatinem/rust-cache` 与 `cargo build --release -p cinfer-proxy --no-default-features --target ${{ matrix.target }}`；不得安装 Tauri 系统依赖、node 或下载 tng；验证 YAML 可被 GitHub Actions 解析（本地可用 `actionlint`，否则在首个 tag 上观察 job 启动）
- [x] 6.2 在 `release-cli` job 中归档产物：Unix 打 `cinfer-proxy-<version>-<target>.tar.gz`、Windows 打 `.zip`，各自生成 `.sha256`；版本号取自 `cargo metadata` 的 `confidential-inference-client` 版本（与 `check_version` 同源）；验证在本地对当前平台执行同样的打包命令能产出归档与校验和，解压后 `./cinfer-proxy --help` 可运行
- [ ] 6.3 在 `release-cli` job 中把归档与校验和上传到该 tag 的 GitHub Release（与 GUI 产物同一个 Release）；验证首个 tag 发布后 `gh release view <tag> --json assets` 能看到 4 个平台各一组归档 + sha256
- [x] 6.4 确认 GUI 安装包不含 `cinfer-proxy`：验证 `tauri.conf.json` 的 `bundle.resources` 未新增该项，且现有 `release` job 的产物校验步骤未引入该二进制

## Workflow follow-up

- 按项目评审要求完成 review 后归档本 change。
- 归档后校验 `openspec/specs/pretng-proxy-cli/spec.md` 的 Purpose 与需求内容正确落盘。