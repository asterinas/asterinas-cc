# Spec Delta

## MODIFIED Requirements

### Requirement: tng 子进程环境隔离与注入白名单

系统须（SHALL）以清空继承环境的方式启动 tng 子进程，只注入显式白名单中的环境变量：`RUST_LOG`、`RATS_TEE_VERIFIER_URL`、`RVS_API_KEY`、`TEE_USER_SDK_EVIDENCE_CA_FILE`。白名单外的父进程环境变量绝不（MUST NOT）进入 tng 子进程。`RATS_TEE_VERIFIER_URL`、`RVS_API_KEY` 与 `TEE_USER_SDK_EVIDENCE_CA_FILE` 仅在当前唯一 ingress 开启远程证明时注入；RVS API Key 为空时不得（MUST NOT）注入该变量。租户 ID 使用 tng 内置常量，GUI 不得（MUST NOT）注入 `RATS_TEE_VERIFIER_TENANT_ID`。Windows 上白名单另含封闭枚举的必需系统变量 `SystemRoot`、`TEMP`、`TMP`（仅继承父进程已有值）；`PATH` 等其余系统变量仍不得注入，非 Windows 平台不注入任何系统变量。

#### Scenario: 父进程环境不透传

- **WHEN** GUI 进程自身环境含 `RVS_API_KEY`、`RATS_TEE_VERIFIER_TENANT_ID`、`RV_CACHE_RA_KEY`、`HTTPS_PROXY` 等变量，且界面中未配置对应值
- **THEN** GUI 拉起的 tng 子进程环境中不存在这些变量

#### Scenario: RA 开启时按界面值注入

- **WHEN** 唯一 ingress 开启远程证明且用户启动 tng
- **THEN** 子进程环境只含业务白名单项与平台系统变量枚举项，且 `RATS_TEE_VERIFIER_URL`、`RVS_API_KEY` 与界面提交值一致

#### Scenario: RVS API Key 为空时不注入

- **WHEN** 唯一 ingress 开启远程证明、RVS API Key 字段为空，且用户启动 tng
- **THEN** 子进程环境中不存在 `RVS_API_KEY`

#### Scenario: RA 关闭时不注入 RA 变量

- **WHEN** 唯一 ingress 关闭远程证明且用户启动 tng
- **THEN** 子进程环境中不存在 `RATS_TEE_VERIFIER_URL`、`RVS_API_KEY` 与 `TEE_USER_SDK_EVIDENCE_CA_FILE`

#### Scenario: Windows 启动保留最小系统变量

- **WHEN** 在 Windows 上 GUI 以清空继承环境的方式启动 tng
- **THEN** 子进程环境包含父进程已有的 `SystemRoot`、`TEMP`、`TMP` 原值，且不包含 `PATH`、`windir`、`SystemDrive`、`USERPROFILE`、`LOCALAPPDATA`、`APPDATA` 以及任何白名单外的业务或代理变量

#### Scenario: 非 Windows 平台不注入系统变量

- **WHEN** 在非 Windows 平台上 GUI 启动 tng
- **THEN** 子进程环境键集合恰为本次应注入的业务白名单项，不含任何平台系统变量
