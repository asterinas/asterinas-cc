# Tasks

## 1. 模型发现与能力解析（Rust 核心层）

- [x] 1.1 在 `confidential-inference-core/src/models.rs` 定义 `ModelDescriptor` 与思考能力类型，新增 `parse_model_catalog` 解析 `data[].id` 与可选 `capabilities.reasoning`，缺失/非法/`status` 非 `known` 归一为 `unknown`，保留 `parse_model_list` 作为 ID 投影与既有去重/空白过滤规则。验证：`cargo test -p confidential-inference-core models`，覆盖 known discrete、unknown、缺失、非法结构、重复与空白 ID。
- [x] 1.2 将 `discover_models` 与 `src/commands/inference.rs` 的 Tauri `discover_models` 返回类型升级为 `Option<Vec<ModelDescriptor>>`，更新 `confidential-inference-core/tests/model_discovery_contract.rs` 用 ID 投影比较代理与核心发现结果。验证：`cargo test -p confidential-inference-core` 与 `cargo test --test model_discovery_contract` 通过。
- [x] 1.3 为 1061 `glm-5-3-flash` 实际 `/v1/models` 响应（`mode:"discrete"`、`values:["low","high","none"]`、`default:"none"`、`disable.supported:false`）补充解析测试，断言模型保留、能力字段完整且 `unknown` 不使发现失败。验证：该测试在 `cargo test -p confidential-inference-core` 中通过。

## 2. 对话模式与 Tauri 请求编码（Rust）

- [x] 2.1 在 `confidential-inference-chat` 定义带 `kind` 标签的 `ReasoningSelection`（`discrete` / `toggle` / `float`），将 `send_inference_stream` 的思考参数改为 `Option<ReasoningSelection>`，按能力编码：`discrete` 写顶层 `reasoning_effort`（含显式 `"none"`），`toggle`/`float` 写 `chat_template_kwargs[<key>]`，`None` 不写思考字段，其余请求字段与流式解析保持不变。验证：`cargo test -p confidential-inference-chat` 覆盖三种编码、`None` 省略字段、显式 `reasoning_effort: "none"` 与既有多轮/SSE 测试。
- [x] 2.2 更新 `src/commands/inference.rs` 的 `send_inference_stream` 与 `run_send_inference_stream` 参数为 `reasoning: Option<ReasoningSelection>`，移除对话模式对四档 `InferenceEffort` 的强制依赖，保持取消、事件流、调用日志与 `Authorization` 脱敏行为不变。验证：`cargo test --lib`（根 crate）与相关 Tauri 命令测试通过。

## 3. Agent 模式思考档位扩展与限制（Rust）

- [x] 3.1 在 `confidential-inference-agent` 将 `AgentEffort` 扩展为 `none/minimal/low/medium/high/xhigh/max` 七档，`thinking_level_map` 将各 `ThinkingLevel` 映射到对应小写 `reasoning_effort` 值，并区分未选中/不传与显式 `none`（前者省略 `reasoning_effort`，后者发送 `"none"`）；`build_model` 与 `thinking_level` 同步更新。验证：`cargo test -p confidential-inference-agent` 覆盖七档映射、省略字段与显式 `none` 两条路径及既有工具/流式测试。
- [x] 3.2 更新 `src/commands/inference.rs` 的 `run_agent_message` 接收 `reasoning: Option<ReasoningSelection>`：仅接受 `Discrete` 并映射到七档 `AgentEffort`，`None` 不发送思考字段，非 `Discrete` 的 `Some` 返回明确错误；保持会话上下文、工具循环、停止与调用日志行为不变。验证：`cargo test --lib` 覆盖 discrete 映射、显式 `none`、None 省略字段与非离散选择被拒绝。

## 4. 前端模型能力状态与静默刷新

- [x] 4.1 更新 `frontend/src/tauri.ts` 的 `discoverModels` 返回类型与 `sendInferenceStream` / `runAgentMessage` 的 `reasoning` 参数类型，并在 `useInferenceConfig.ts` 保存模型目录与按模型 ID 索引的思考能力，派生 `modelIds`，保持选中模型不变量与 `RemoteAttestationReportView` 兼容。验证：`npm --prefix frontend test -- tauri.test.ts useInferenceConfig.test.ts` 通过。
- [x] 4.2 在 `useModelDiscovery.ts` 为已加载清单增加 60 秒低频静默刷新（复用 `inFlight` 锁与直连 capi 发现链路），静默刷新不切 loading、失败保留旧清单，成功时更新模型与能力并保持选中模型/会话/草稿。验证：`npm --prefix frontend test -- useModelDiscovery` 或对应 composable 测试覆盖刷新成功、失败与选择保留。
- [x] 4.3 在 `useInferenceConfig.ts` 实现按模型 ID 保存的思考选择状态与回退规则：切换模型恢复仍受当前能力支持的选择，否则回退能力默认值；刷新后保留有效选择、失效选择回退默认；仅存于进程内存。验证：`npm --prefix frontend test -- useInferenceConfig.test.ts` 覆盖模型切换、能力刷新与进程状态规则。

## 5. 前端思考强度控件、页面集成与文档

- [x] 5.1 新增思考强度控件组件/适配逻辑，按能力与运行模式渲染：能力缺失/`unknown`/`none` 显示“思考强度不可调”且无控件；`discrete` 只显示 `values` 中不与 `default` 相等的英文原值标签且初始未选中，点击选中、再次点击取消选中，忽略 `aliases`；`toggle` 在对话模式显示 `on` / `off`；`continuous` 在对话模式显示 `probed_values` 数值标签；`toggle`/`continuous` 同样支持取消选中，Agent 模式仅 `discrete` 可调，其余显示不可调。验证：组件测试覆盖每种能力形态、选中/取消选中、运行模式切换与标签规则。
- [x] 5.2 在 `InferenceView.vue` 用能力驱动控件替换固定四档滑块，发送时快照模型能力与 `ReasoningSelection` 并调用更新后的命令：未选中/不可调不传思考字段，选中 `discrete` 档位（含 `none`）传 `reasoning_effort`，`toggle`/`float` 传 `chat_template_kwargs` 键与值；调整控件不影响进行中请求，页面导航保留状态。验证：`npm --prefix frontend test -- InferenceView.component.test.ts` 覆盖能力矩阵、未选中省略字段、取消选中、显式 none、在途隔离、切模型与跨页面保留。
- [x] 5.3 调整 `.thinking-control` 样式以容纳分段控件并更新样式断言；更新 `docs/confidential-inference-ui-guide.md` 的思考强度说明（能力驱动、不可调状态、Agent 限制、不暴露 token budget）。验证：`npm --prefix frontend test` 中相关样式测试通过，文档描述与规格一致。

## 6. 集成验证

- [x] 6.1 运行全量 Rust 与前端检查：`cargo test --workspace`、`npm --prefix frontend test`、`npm --prefix frontend run typecheck`、`npm --prefix frontend run build` 全部通过。
- [x] 6.2 使用 1061 `/v1/models` 真实响应或本地桩验证 GUI 行为：`glm-5-3-flash` 只显示 `low` / `high` 英文原值标签并初始未选中（`none` 与 `default` 等价故隐藏）；未选中或取消选中时对话与 Agent 请求不含 `reasoning_effort`，选中显式档位时请求顶层携带该值；能力为 `unknown`、缺失或 `mode:none` 时显示“思考强度不可调”且请求不含思考字段。验证：本地运行 GUI 或组件集成测试观察请求体与界面文本。

## Workflow follow-up

- 评审通过并完成实现后，按项目流程归档本 change。
