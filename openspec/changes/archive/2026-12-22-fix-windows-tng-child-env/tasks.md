# Tasks

## 1. Windows 平台系统变量枚举

- [x] 1.1 在 `confidential-inference-core/src/process.rs` 定义 `const WINDOWS_SYSTEM_ENV: [&str; 3] = ["SystemRoot", "TEMP", "TMP"]`，并在 `apply_child_env` 的 `env_clear()` 之后用 `#[cfg(windows)]` 按该常量逐个注入父进程已有值（`std::env::var_os`，父进程缺失则跳过、不造值）。验证：本机 rustc 归档报 `os error 4395`（`remove_dir_all` 被环境拦截），`cargo check` 无法执行；已改用 `rustfmt --edition 2024 --check` 解析 + 人工核对，代码评审确认 `#[cfg(windows)]` 包裹且 unix 分支不含该段代码。
- [x] 1.2 更新 `apply_child_env` 的文档注释，说明注入分两类（业务白名单 + Windows 平台系统变量枚举），并写明 `PATH`、`windir`、`SystemDrive`、`USERPROFILE`、`LOCALAPPDATA`、`APPDATA` 不注入。验证：注释中的变量清单与 `openspec/changes/fix-windows-tng-child-env/specs/gui-shell/spec.md` 该 requirement 的枚举逐项一致（已人工逐项对照）。

## 2. Windows 侧测试与 unix 回归守卫

- [x] 2.1 新增 `#[cfg(windows)]` 单测：对 `cmd /c set` 应用 `apply_child_env`（RA 开启、带 RVS 地址与 API Key），解析输出键集合并断言等于 `{RUST_LOG, RATS_TEE_VERIFIER_URL, RVS_API_KEY} ∪ {父进程存在的 SystemRoot/TEMP/TMP}`。验证：测试已写入 `process.rs` 且通过 `rustfmt` 解析；本机构建环境阻塞（`os error 4395`），待可编译环境执行 `cargo test -p confidential-inference-core process`。
- [x] 2.2 在同一 Windows 测试中断言子进程环境不含 `PATH`（测试进程必然带 `PATH`，泄漏即失败）与 `windir`、`SystemDrive`、`USERPROFILE`、`LOCALAPPDATA`、`APPDATA`。验证：断言已含在 `child_env_keeps_windows_system_vars_only`；变异验证（临时把 `PATH` 加入 `WINDOWS_SYSTEM_ENV`）待可编译环境执行。
- [x] 2.3 保持 unix 侧 `child_env_is_cleared_to_whitelist_only` 的 exact-set 断言不变，覆盖规范中「非 Windows 平台不注入系统变量」场景。验证：`git diff` 确认该测试未改动，仍断言键集合恰为 `RATS_TEE_VERIFIER_URL`、`RUST_LOG`、`RVS_API_KEY`；测试执行待可编译环境。

## 3. 集成验证

- [x] 3.1 在 Windows 真机用客户端启动 tng，确认进程日志出现 `All services are ready`、控制面 `127.0.0.1:2204` 的 `/readyz` 返回 2xx，且不再出现 `os error 10106` 与 `写临时文件失败 ... (os error 5)`。验证：客户端无法构建，改用模拟客户端行为的独立程序（`env_clear` + `RUST_LOG` + 继承 `SystemRoot`/`TEMP`/`TMP` + `RATS_TEE_VERIFIER_URL`/`RVS_API_KEY`，配置与客户端一致）+ `C:\Users\mechdancer\Downloads\tng.exe`（v2.9.0 / 3461fd6）实测：`/readyz` 返回 2xx，日志出现 `All services are ready service_count=2`、`Restful Control interface listening host=127.0.0.1 port=2204`、`tee-user-sdk loaded ... C:\Users\...\Temp\tee-user-sdk-*.dll`，无 `os error 10106` 与 `os error 5`。
- [ ] 3.2 在有可达 RVS 的 Windows 环境跑一次真实推理请求，确认远程证明与推理链路未因枚举缺少其它系统变量而失败。验证：推理请求成功且证明状态正常；若失败则按设计 D2 扩项并同步规范与测试。当前阻塞：请求已进入 tng ingress，但 tng 解析上游域名失败——`POST key-config 到 https://capi.tsk.com:30524/models/qwen3-8-27b-fp8` 报 `dns error: 不知道这样的主机 (os error 11001)`。已排查为本机环境问题（与本次环境变量清空无关）：同一台机器上 `ping`/PowerShell/Node 能解析 hosts 里的 `capi.tsk.com → 30.239.162.11` 且 30524 端口可连，但独立的最小 Rust 程序（完整继承环境、不清空）与 `git` 解析同一域名都报 `os error 11001`，`example.com` 与 `localhost` 可正常解析。

## Workflow follow-up

- 评审通过后归档该变更，归档时 `specs/gui-shell/spec.md` 的 MODIFIED requirement 会覆盖主规范对应条目。
