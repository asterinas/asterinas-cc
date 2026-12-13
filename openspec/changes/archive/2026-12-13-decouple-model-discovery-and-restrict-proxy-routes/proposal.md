# Proposal

## Why

模型发现曾复用反代的 `/v1/models` 直连分支，于是 GUI 的模型清单被动依赖反代进程；而反代随 tng 启停，导致「远端模型尚未就绪时取到空清单」成为终态——远端恢复后没有重试路径，页面又被 keep-alive 缓存、不会重新挂载，用户只能重启应用才能恢复。模型发现只需要入口地址与入口 CA，不参与加密链路，本不该受 tng 生命周期约束。

同时，反代当前把非发现、非推理的请求原样透传给 tng，再由 capi 入口以 403 拒绝。这段透传没有产品需求支撑，却让本机代理成为任意路径的入口，扩大攻击面，也让「本地拒绝」与「远端拒绝」难以区分。

## What Changes

- 模型发现与 tng 生命周期解耦：GUI 由核心层按当前 ingress 派生 capi origin 直连 `GET /v1/models`，沿用入口 CA（仅信任该 origin 的 CA）与业务凭证头透传；tng 未启动时仍能取得清单。
- 模型发现增加自动重试：清单为空或请求失败时按固定间隔静默重试，页面重新激活、入口配置变化时各补一次；空清单不再成为终态。重试不弹重复错误提示。
- **BREAKING**：反代路由收敛为两类——精确 `GET /v1/models` 直连 capi、三类推理端点注入模型 path 后转发 tng；其余请求在本地直接以 403 拒绝，不再透传给 tng。该行为对 GUI 反代与独立 `cinfer-proxy` 一致。
- 反代诊断快照中的「模型发现成功 / 失败」计数口径收窄：只统计经反代到达的发现请求（即外部 OpenAI 兼容客户端），GUI 自身发现不再计入。
- 删除 GUI 侧经反代的发现路径（`list_models(port)` 命令与核心层对应函数），避免同一行为保留两套实现。

## Capabilities

### New Capabilities

无。

### Modified Capabilities

- `gui-shell`: 反代路由要求从「其余请求按通用规则转发」改为「其余请求本地 403」；模型发现改为 GUI 直连 capi origin 并具备空清单/失败重试；反代诊断快照的发现计数口径收窄为「经反代到达」。
- `pretng-proxy-cli`: 独立反代对非发现、非推理请求本地 403，不再透传给上游。

## Impact

- **Rust / Tauri**
  - `pre-tng-proxy/src/proxy.rs`: 路由分流后新增本地 403 分支；发现与推理分支保持不变。
  - `confidential-inference-core/src/models.rs`: 新增直连 capi origin 的发现实现（入口 CA + 凭证透传），删除经反代的 `list_models(port)`。
  - `src/commands/inference.rs`、`src/lib.rs`: 以 `discover_models` 命令替换 `list_models`，并更新命令注册。
- **Vue 前端**
  - `frontend/src/views/InferenceView.vue`: 发现调用改为直连命令；新增空清单/失败重试、页面激活与配置变化补取。
  - `frontend/src/tauri.ts`: 新增 `discoverModels`，移除 `listModels`。
- **对外行为**
  - 本机反代的 `/v1/models` 与三类推理端点契约不变；其他路径由「透传后被远端 403」变为「本地 403」，依赖透传的调用方需要改为直连 capi。
