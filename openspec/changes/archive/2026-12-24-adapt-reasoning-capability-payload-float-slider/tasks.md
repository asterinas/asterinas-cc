# Tasks

## 1. 模型发现能力解析

- [x] 1.1 重构 `confidential-inference-core/src/models.rs` 的 `ReasoningCapability` 与 `parse_reasoning_capability`：按 `protocols.openai_chat` 的 `values`/`default`/`toggle`/`float` 与顶层 `disable` 解析为 `unknown`/`none`/`known`，不读取 `status`、`mode`、`probe`；`via` 非法只使对应形态不可用。验证：更新并运行 `cargo test -p confidential-inference-core models`，覆盖新载荷（无 `status`/`mode`/`probe`、能力未知时省略 `capabilities`）、旧载荷兼容、非法字段归一 `unknown`、空能力归一 `none`。
- [x] 1.2 更新 `confidential-inference-core` 的 `ModelDescriptor` 序列化契约与 `lib.rs` 导出，确认前端收到的归一结构与设计一致。验证：`cargo test -p confidential-inference-core` 全部通过。
- [x] 1.3 补充模型发现契约测试：新载荷下已知离散/浮点/开关/不支持、缺 `capabilities` 的模型均能正确发现且不失败。验证：`cargo test -p confidential-inference-core --test model_discovery_contract` 通过。

## 2. 前端控件选择与浮点滑块

- [x] 2.1 更新 `frontend/src/reasoning.ts` 的归一类型与 `reasoningControlFor`：保留全部协议形态；对话模式按浮点 > 离散 > 开关 > 不可调选择，Agent 模式仅离散；新增 21 档百分比校验、默认 50% 始终发送与 `percent / 100` 编码。验证：更新并运行 `npm --prefix frontend test -- reasoning.test.ts`。
- [x] 2.2 改造 `frontend/src/components/ReasoningControl.vue` 的浮点分支为 0%～100%、每 5% 一档的滑块（初始 50%、显示当前百分比、不提供默认/清除按钮），离散与开关分支行为不变。验证：组件测试覆盖 21 档、默认 50% 发送、0%/50%/100% 请求编码、优先级降级；`npm --prefix frontend test` 通过。
- [x] 2.3 更新 `useInferenceConfig.test.ts`、`useModelDiscovery.test.ts`、`InferenceView.component.test.ts` 的能力 fixture 与断言以匹配新归一结构和滑块交互。验证：`npm --prefix frontend test` 与 `npm --prefix frontend run typecheck` 通过。
- [x] 2.4 更新 `docs/confidential-inference-ui-guide.md` 中 `capabilities.reasoning` 解析、控件优先级与浮点滑块的描述，移除 `status`/`mode`/浮点样本按钮的旧说明。验证：文档中不再出现 `status:"known"`、`mode:` 与 `probed_values` 旧控件描述，且与 spec 行为一致。

## 3. 整体验证

- [x] 3.1 运行完整质量门：`cargo test --workspace`、`npm --prefix frontend test`、`npm --prefix frontend run typecheck`、`npm --prefix frontend run lint`、`npm --prefix frontend run build`，确认全部通过；`cinfer-proxy --test cli` 进程级用例因本机 AppleSystemPolicy 阻断二进制执行，按用户确认跳过。验证：其余命令退出码均为 0。
- [x] 3.2 用本机可用的 `/v1/models` 响应或测试 fixture 复核新载荷端到端解析与控件渲染：浮点模型显示 21 档滑块，离散模型显示按钮，仅开关模型显示开关，无能力模型显示不可调。验证：对应测试或手动检查结果符合预期。

## Workflow follow-up

- 评审通过后归档该 change，并确认 `openspec validate --specs` 通过。
