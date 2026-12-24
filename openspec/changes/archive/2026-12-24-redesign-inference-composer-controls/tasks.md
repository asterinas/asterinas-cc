# Tasks

## 1. 思考强度触发控件与抽屉

- [x] 1.1 改造 `frontend/src/components/ReasoningControl.vue`：拆为触发按钮与向上抽屉，触发按钮按形态显示“默认”、当前档位、百分比、`on/off` 或禁用态“思考强度不可调”；组件接收原始选择以区分连续形态的“默认”与显式 50%，内部仍用 `normalizeReasoningSelection` 计算控件值；验证方式：新增/更新组件测试覆盖触发文案与抽屉展开收起。
- [x] 1.2 在抽屉内实现三种形态：连续形态为纵向 `input[type=range]`（0%～100%、步长 5%、初始 50%）与“默认”项；离散形态为“默认”项 + 选项列，点击已选项保持选中、仅“默认”项清除；开关形态为“默认”项 + `on/off` 选项列并保留点击取消；验证方式：组件测试断言 DOM 角色、选中态与 `update:selection` 事件序列。
- [x] 1.3 保持 `frontend/src/reasoning.ts` 的归一与编码契约不变，验证默认离散不发送字段、显式档位发送 `reasoning_effort`、连续默认/50% 均发送 `0.5`；验证方式：`npm test -- reasoning.test.ts` 通过。

## 2. 输入区布局与模式、身份、模型抽屉

- [x] 2.1 在 `frontend/src/views/InferenceView.vue` 中新增单一 `openDrawer` 状态与点击外部/Escape 关闭逻辑，将模型、注入身份、思考强度移出 `.chat-toolbar`，`.chat-toolbar` 只保留“新会话”；验证方式：组件测试断言输入框下方控件顺序与工具条内容。
- [x] 2.2 实现运行模式触发控件与向上抽屉：触发控件显示当前模式文字而非 `+`，抽屉列出“对话模式 / Agent 模式”并标记当前项，切换模式更新 `agentModeEnabled` 且不重置会话；验证方式：组件测试点击触发控件、选择 Agent 模式后断言 `runMode`、触发文字与消息上下文不变。
- [x] 2.3 将注入身份改为操作栏控件与向上抽屉：抽屉包含开关与 `autoSize` 4～12 行、`480px` 宽的提示词编辑区，关闭时隐藏图标仅显示“未注入身份”；验证方式：组件测试断言抽屉展开、开关切换后图标节点不存在、提示词值保持原样。
- [x] 2.4 将模型 `a-select` 替换为触发按钮与向上抽屉：保留搜索过滤、禁用态、`modelStateMessage` 占位与 `selectModel` 行为，列表项只渲染模型 ID；验证方式：组件测试断言搜索过滤、选择模型后抽屉收起、列表项文本不包含“连续/离散/开关/不可调”。
- [x] 2.5 将发送按钮放入输入框下方操作栏最右侧，保留发送/停止状态切换与禁用逻辑；验证方式：组件测试断言操作栏最后一项为 `.send-button`，发送后切换为停止按钮。

## 3. 样式调整

- [x] 3.1 在 `frontend/src/assets/theme.css` 中实现输入框卡片、`.composer-footer`、`.control-anchor`、`.control-trigger` 与向上 `.drawer` 样式，复用现有浅色 token 与 `--composer-control-size: 32px`，移除旧工具条/身份编辑区/思考强度横向控件的失效样式；验证方式：组件测试中的 CSS 断言更新并通过，`npm run typecheck` 通过。
- [x] 3.2 处理窄屏与溢出：抽屉宽度不超过视口、右侧抽屉右对齐、抽屉内容超高时内部滚动；验证方式：在 `npm run dev` 下用浏览器检查 640px 及桌面宽度下四个抽屉不溢出且可操作。

## 4. 回归与验证

- [x] 4.1 更新 `frontend/src/views/InferenceView.component.test.ts` 中依赖旧工具条布局、身份编辑区、横向滑块与点击取消离散选中的用例，使其覆盖新布局与新语义；验证方式：`npm test -- InferenceView.component.test.ts` 全部通过。
- [x] 4.2 运行完整前端检查：`npm run typecheck`、`npm test`、`npm run lint`，修复所有失败；验证方式：三条命令均退出码 0。
- [x] 4.3 对照 `docs/inference-layout-demo.html` 在浏览器中手工核对四个抽屉的展开方向、控件顺序、默认显示与关闭态图标隐藏；验证方式：桌面宽度下逐项操作并记录结果。

## Workflow follow-up

- Archive the change after the project's review requirements are satisfied.
- Verify the archived result.
