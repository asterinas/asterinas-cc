# Proposal

## Why

Windows 上客户端启动 tng 会立刻失败：`apply_child_env`（`confidential-inference-core/src/process.rs:286`）先 `env_clear()` 再只注入 `RUST_LOG`，把 `SystemRoot` 与 `TEMP` 一并清掉。tng 第一次绑定端口时 Winsock 找不到 provider DLL，报 `Failed to bind http_proxy ingress listener on 127.0.0.1:2205 ... (os error 10106)`；即使端口绑定通过，内嵌 `tee-user-sdk.dll` 解压也会因临时目录不可写报 `os error 5`。0.6.8 现网可复现。

现有规范「tng 子进程环境隔离与注入白名单」要求“白名单外的父进程环境变量绝不进入 tng 子进程”，按字面与补系统变量互斥，因此必须同步修订，否则修复会被规范判为违规。

## What Changes

- Windows 上在 `env_clear()` 之后按**封闭枚举**注入最小系统变量集：`SystemRoot`、`TEMP`、`TMP`。不注入 `PATH`、`windir`、`SystemDrive`、`USERPROFILE`、`LOCALAPPDATA`、`APPDATA`。
- 该枚举在代码中作为单一常量定义，规范逐项列出同名集合；业务白名单（`RUST_LOG`、`RATS_TEE_VERIFIER_URL`、`RVS_API_KEY`、`TEE_USER_SDK_EVIDENCE_CA_FILE`）语义不变。
- 修订 `gui-shell` 规范「tng 子进程环境隔离与注入白名单」的措辞：区分业务白名单与 Windows 平台必需系统变量枚举，并明确不变量是“不存在 GUI 不可见的业务/代理输入通道”。
- 新增 Windows 侧单测：断言子进程环境包含枚举系统变量，且不包含任何白名单外的父进程业务/代理变量；unix 侧“键集合恰等于业务白名单”的断言保持不变。

## Capabilities

### New Capabilities

（无）

### Modified Capabilities

- `gui-shell`: 修订 requirement「tng 子进程环境隔离与注入白名单」——把“只注入显式白名单、白名单外一律不进入”改为“业务白名单 + Windows 平台必需系统变量封闭枚举”，并新增 Windows 启动场景。

## Impact

- `confidential-inference-core/src/process.rs`：`apply_child_env` 增加 Windows 分支与枚举常量；新增 Windows 测试。
- `openspec/specs/gui-shell/spec.md`：修订该 requirement 的正文与场景。
- 不影响 unix 行为、tng 配置序列化、反代逻辑与前端。
