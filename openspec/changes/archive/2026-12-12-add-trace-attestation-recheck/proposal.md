# Proposal

## Why

「远程证明报告」页面目前只能读本机 TNG 握手时缓存的那一份证明快照，无法回答客户真正关心的问题：**集群实际采纳的参考值，是否与用户自己期望的参考值一致**。

TNG 的按请求 trace 证明（U/Trace）已合入并进入本项目锁定的 `00000000` 基线：调用方在请求头带 `x-tng-trace-nonce`，每个能观察明文 HTTP 的 egress 会额外做一次证明，Attestation Agent 自动写入 InfraVS。InfraVS 侧按 nonce 查询已实测可用（`GET /api/v1/attestations?nonce=`，版本 `1.0.2`），签名 EAR 可通过 `GET /api/v1/attestations/{id}` 取回，InfraVS 自身签发公钥可通过 `GET /api/v1/keys/attest` 取回。

也就是说，「按单次请求拿到链路上每个 TEE hop 的远程证明报告」这条链路的外部依赖已经就绪，缺的是客户端侧的采集与对比能力。已有参考实现覆盖了远超本项目需要的能力，不能作为开源项目的依赖，只能按最小必要原则重写。

## What Changes

- 新增一个**业务中立的对比 crate**（暂名 `trace-recheck`），只承担三件事：
  - 生成 32 字节 nonce 与可直接附加到 HTTP 请求的 header（`x-tng-trace-nonce`）；
  - 按 nonce 从 InfraVS 采集该请求产生的全部签名 EAR；
  - 加载参考值（本地 CoRIM bundle 或在线 RVS）并与 EAR 逐条对比，输出结构化结论。
- 该 crate **不发送业务请求、不代理流量、不认识推理/模型/API Key 等业务概念**，也不与 `pre-tng-proxy` 产生任何代码耦合。
- 对比以 **CoRIM 条目为遍历驱动**，每条结论同时给出四个判断：`claim_value` 与本地期望值是否一致、**集群采纳的 `expected_value` 与本地期望值是否一致**、EAR 自称的 `matched` 与重算结论是否一致、以及「本地有参考值但集群未检查」的缺失项。
- 「远程证明报告」页面把原型的**七项固定基线**改为按 CoRIM 实际结构展示（`layer → class_id → measurement`），并新增覆盖度状态（完整 / 不完整）。
- 「设置」视图新增一张与「密态推理」并列、位于其上方的功能卡，承载 InfraVS 地址与凭据、参考值来源（本地 bundle / 在线 RVS）及其相关配置。
- 探针请求由 GUI 业务层发送（必须是一次能通过业务校验的真实推理请求），对比 crate 只提供 nonce header。
- 本期**不做任何密码学验签**：CoRIM 的 COSE 签名与 EAR 的 JWS 签名都跳过，报告显式标注 `verified=false`。签名校验、InfraVS 自证报告校验、每请求注入、历史持久化均不在本期范围。

## Capabilities

### New Capabilities

- `trace-attestation-recheck`: 业务中立的按请求远程证明采集与参考值对比能力，覆盖 nonce/header 生成、InfraVS 按 nonce 采集、本地 CoRIM bundle 与在线 RVS 两种参考值来源、逐条对比规则、覆盖度判定与结构化报告输出。

### Modified Capabilities

- `remote-attestation-report`: 报告页从「七项固定基线 + 占位对比」改为「按 CoRIM 结构展示的全链路对比结果 + 覆盖度状态」，保留原有本机 TNG 证明快照能力。
- `gui-shell`: 「设置」视图新增一张与「密态推理」并列的全链路远程证明功能卡，并承载其配置项与凭据处理约定。

## Impact

- **新增 crate**：`trace-recheck/`，加入 workspace members；依赖限于通用 crate（`serde`/`serde_json`/`ciborium`/`coset`/`tar`/`flate2`/`getrandom`/`hex`/`thiserror`）与 `reqwest`（rustls）。不引入外部参考实现，也不引入 `native-tls`、`openssl`。
- **后端**：新增 Tauri 命令模块（采集、对比、bundle 导入与列举），密集 IO/解析走 `spawn_blocking`。
- **前端**：`RemoteAttestationReportView.vue` 结构与数据源改造；`SettingsView.vue` 新增功能卡；新增配置模型与设置缓存字段。
- **不改动**：`pre-tng-proxy` 全部代码、TNG 子进程环境变量、TNG 配置 schema。
- **外部依赖**：InfraVS 需支持按 nonce 查询（已实测可用）；远端 egress 需配置 trace 所需的签名材料凭据。当前上游 egress 在特定版本上因证明材料查找失败而崩溃，端到端探针链路验证受此外部问题阻塞；采集与对比链路可先用 InfraVS 已有历史记录验证。
