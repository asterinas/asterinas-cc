# Tasks

## 1. 模型发现与 tng 解耦（已实现，补验收）

- [x] 1.1 在核心层新增直连 capi origin 的模型发现：按当前 ingress 派生 origin、绑定入口 CA 时只信任该 CA、按调用方 api-key 透传 `Authorization`；无可派生入口时返回「未配置」而非失败。验证：`cargo test -p confidential-inference-core --lib discover_models` 三条用例通过（无入口返回 None、带 key 直连并校验请求头、5xx 报错）
- [x] 1.2 用 `discover_models` 命令替换经反代的 `list_models(port)`，并删除核心层对应函数与命令注册。验证：`cargo test -p confidential-inference-client` 通过，且 `grep -rn "list_models" src/ confidential-inference-core/src/ frontend/src/` 只剩调用日志同名方法
- [x] 1.3 推理页改为直连发现：空清单或失败时按 10 秒间隔静默重试，页面重新激活与入口配置变化各补一次，进行中请求单飞去重。验证：`npx vitest run src/views/InferenceView.component.test.ts` 通过，含「空清单后自动恢复」「成功不再重复发现」「后台重试不重复提示」三条用例
- [x] 1.4 真实环境验证 tng 关停时仍可发现模型。验证：GUI 实测记录（tng 关停、反代端口无监听时模型仍出现；启动 tng 后推理返回 200）

## 2. 反代路由封闭

- [x] 2.1 在发现分支判定与推理 path 解析之后增加本地拒绝分支：既非精确 `GET /v1/models`、也非三类推理端点的请求，直接返回 403，不建立到 tng 内部 ingress 的连接。验证：新增单测用本地监听充当 upstream，断言 `POST /v1/models`、`GET /v1/models/x`、`GET /health` 均返回 403 且 upstream 未收到连接
- [x] 2.2 确认拒绝分支对 GUI 反代与 `cinfer-proxy` 同时生效，且不改变推理端点与发现分支行为。验证：`cargo test -p pre-tng-proxy` 全绿，含既有 path 注入、发现直连与 413/400 用例
- [x] 2.3 403 响应体说明本机反代只服务模型发现与三类推理端点，便于调用方排障。验证：单测断言响应体包含该说明文案
- [x] 2.4 在 `cinfer-proxy` 侧补充集成覆盖：未知路径 403、`POST /v1/models` 403、推理端点仍转发。验证：`cargo test -p pre-tng-proxy --features cli` 或既有 CLI 集成测试通过

## 3. 诊断快照与 UI 计数

- [x] 3.1 诊断快照新增固定类别「被拒绝路由」，在本地 403 时自增；不携带任何业务载荷。验证：单测断言拒绝后计数加一、其它计数不变
- [x] 3.2 密态推理页「代理统计」展示该类别，文案与既有固定类别一致。验证：组件测试断言标签与数值渲染
- [x] 3.3 确认发现计数口径：GUI 自身发现不经反代，反代在无代理流量时发现计数保持为零。验证：单测或集成断言「仅 GUI 发现」场景下反代快照计数不变

## 4. 文档

- [x] 4.1 更新 `docs/confidential-inference-ui-guide.md`：反代只服务模型发现与三类推理端点，其它请求本地 403；GUI 模型发现不经反代。验证：文档描述与实现一致，且不含内部实现细节
- [x] 4.2 同步 README 中 pre-TNG 反代与模型发现段落。验证：README 描述与实现一致

## 5. 集成验证

- [x] 5.1 端到端走查：tng 关停时进入推理页可取得模型；启动 tng 后发送请求返回 200；外部客户端对未知路径请求返回 403。验证：实测记录三项结果
- [x] 5.2 契约一致性：同一 origin 配置与同一份 `/v1/models` 响应，反代直连分支与核心发现产出相同模型集合。验证：新增契约测试通过

## Workflow follow-up

- 评审通过后归档本变更。
- 归档后复核 `openspec/specs/gui-shell` 与 `openspec/specs/pretng-proxy-cli` 的主 spec 已包含本次增量。
