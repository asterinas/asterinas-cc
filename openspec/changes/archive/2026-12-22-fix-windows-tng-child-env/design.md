# Design

## Context

`confidential-inference-core/src/process.rs:286` 的 `apply_child_env` 先 `env_clear()` 再只注入 `RUST_LOG`（RA 时再加 `RATS_TEE_VERIFIER_URL` / `RVS_API_KEY` / `TEE_USER_SDK_EVIDENCE_CA_FILE`）。该设计来自 2026-12-11 的变更，当时在 unix 上验证通过，Windows 侧没有任何真实断言（`child_env_is_cleared_to_whitelist_only` 带 `#[cfg(unix)]`）。动机与问题现象见 proposal.md。

已确认的运行时依赖（源码 + 本机实测，tng.exe v2.9.0 commit `3461fd6`，配置与客户端下发一致，含 `verify: passport/tpm` 与 `ohttp`）：

| 注入的系统变量 | 结果 |
|---|---|
| 无 | `Failed to bind http_proxy ingress listener ... (os error 10106)` |
| `SystemRoot` | 绑定通过，随后 `tee-user-sdk preflight failed: 写临时文件失败: 拒绝访问 (os error 5)` |
| `windir` / `SystemDrive` / `TEMP` 单个 | 仍 `os error 10106` |
| `SystemRoot` + `PATH` | 绑定通过，仍 `os error 5` |
| `SystemRoot` + `TEMP`（**不含 PATH**） | `/readyz` 2xx，`All services are ready service_count=2` |
| `SystemRoot` + `TMP`（**不含 PATH**） | 同上 |
| `SystemRoot` + `TEMP` + `PATH` / 再加 `USERPROFILE`、`LOCALAPPDATA`、`APPDATA` | 同上，无额外收益 |

对应源码位置：Winsock 在 `tng/src/tunnel/ingress/http_proxy.rs:291` 的 `TcpListener::bind` 首次初始化；内嵌 `tee_user_sdk.dll` 解压写临时文件在 `rats-cert/src/tee/tpm/rv.rs:115` 的 `preflight()`。

## Goals / Non-Goals

**Goals:**
- Windows 上 tng 能完成启动（控制面就绪 + 代理端口绑定）。
- 保持“不存在 GUI 不可见的业务/代理输入通道”这一安全不变量。
- 平台差异由封闭枚举表达，代码、规范、测试引用同一份清单。

**Non-Goals:**
- 不改 `TEMP` 的取值来源（仍继承父进程 `TEMP`/`TMP`，不改为应用专属目录）。
- 不改 unix 行为、不改业务白名单语义（`RUST_LOG`、`RATS_TEE_VERIFIER_URL`、`RVS_API_KEY`、`TEE_USER_SDK_EVIDENCE_CA_FILE`）。
- 不覆盖完整远程证明与推理往返的验收（本轮只验证到 `/readyz`）。

## Decisions

**D1 — Windows 枚举只放 `SystemRoot`、`TEMP`、`TMP`，不放 `PATH`。**
`SystemRoot` 是唯一不可替代项（`windir`、`SystemDrive` 实测均不能替代）；`TEMP`/`TMP` 任一存在即可让临时目录可用（Rust `std::env::temp_dir()` 与 Windows `GetTempPath` 均按 `TMP` → `TEMP` 顺序取值），两者都列是为了不依赖父进程具体设置了哪一个。
备选一：按早期设想列出 8 项（含 `PATH`、`windir`、`SystemDrive`、`USERPROFILE`、`LOCALAPPDATA`、`APPDATA`）——否决：实测 `SystemRoot` + `TEMP` 已完整就绪，其余 6 项无证据支撑，其中 `PATH` 是 DLL/可执行查找顺序的输入通道，正是 2026-12-11 变更 D6 明确要拦的那类变量。
备选二：把 `PATH` 一并列入以求稳妥——否决：多列一项就多一条 GUI 不可见输入，且该输入被证明不必要。

**D2 — 平台差异用 `#[cfg(windows)]` + 单一常量表达。**
在 `process.rs` 定义 `const WINDOWS_SYSTEM_ENV: [&str; 3] = ["SystemRoot", "TEMP", "TMP"];`，`apply_child_env` 在 `env_clear()` 之后按该常量逐个 `std::env::var_os` 取父进程值注入（父进程没有则跳过，不造值）。非 Windows 分支不编译这段代码，unix 行为与现状逐字节一致。

**D3 — 推翻 2026-12-11 变更 D6 的“否决透传基础设施变量”，并重述不变量。**
原决策把“基础设施变量”整体视为 GUI 不可见输入通道；本次区分：`SystemRoot`/`TEMP`/`TMP` 是 OS 位置变量，不承载业务凭证、代理配置或查找顺序；`PATH` 才属于查找顺序类，被显式排除。新的不变量是“不存在 GUI 不可见的业务/代理输入通道，且平台变量是封闭枚举”，取代原先“键集合大小等于 4”的写法。规范同步改写见 `specs/gui-shell/spec.md` 的 MODIFIED requirement。

**D4 — 测试形态：unix 保持 exact-set，Windows 改为“白名单 ∪ 存在的枚举项”。**
Windows 下 `apply_child_env` 作用于 `cmd /c set`，解析输出后断言键集合等于 `{RUST_LOG, RATS_TEE_VERIFIER_URL, RVS_API_KEY} ∪ {父进程中存在的 SystemRoot/TEMP/TMP}`，并显式断言 `PATH` 不在子进程环境中（测试进程必然带 `PATH`，泄漏即失败）。该断言不需要修改父进程环境变量，避免并行测试互相污染。unix 侧现有 `child_env_is_cleared_to_whitelist_only` 的 exact-set 断言保持原样，作为“非 Windows 不注入系统变量”的守卫。

## Risks / Trade-offs

- [只验证到 `/readyz`，完整 RA 证明与推理往返未在本轮 Windows 环境验证] → 实现后在有 RVS 与 TPM 的 Windows 机器上跑一次真实推理作为验收；若证明链路还依赖别的系统变量，按 D2 的枚举扩项并同步改规范与测试。
- [未来 tng 版本新增系统变量依赖] → 失败会以启动日志形式暴露（与本次 10106 / os error 5 同路径）；枚举扩项是单点改动（常量 + 规范 + 测试）。
- [`TEMP` 仍来自父进程，落盘目录不完全可控] → 本次明确列为 Non-Goal，保留为后续可选改进（应用专属临时子目录）。
- [Windows 侧断言依赖 `cmd /c set` 的输出格式] → 仅解析 `KEY=VALUE` 首段，值不参与比对（除 `RUST_LOG` 等白名单值由既有测试覆盖）。

## Open Questions

- 是否把 tng 的临时目录改为应用数据目录下的专属子目录（同时去掉对 `TEMP`/`TMP` 的依赖）？可在实现后单独评估，不阻塞本次变更。
