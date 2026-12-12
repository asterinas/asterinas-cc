# Design

## Context

动机见 `proposal.md`。以下是塑造本设计实现的现状与约束。

**客户端现状**

- `frontend/src/views/RemoteAttestationReportView.vue` 目前是原型占位：七项固定基线、`立即对比` 按钮禁用、`基线管理` / `导入新基线` 全部禁用。唯一真实能力是读取 TNG 控制面 `GET /status/ingress/{id}/ohttp/keys` 得到的 `server_attestation` 快照，经 `confidential-inference-core/src/status.rs:59` 的 `fetch_status` 返回。
- 客户端没有任何 InfraVS 或 RVS 客户端；`confidential-inference-core` 只用 `reqwest` + `rustls` 做过模型发现直连。
- `pre-tng-proxy` 只在转发前设置 `host` / `connection` / `content-length` 并剥离 hop-by-hop 头，自定义请求头默认透传。
- 设置视图的功能配置区只有一张「密态推理」卡（`SettingsView.vue:428`），标题栏写死「已启用 1 个功能」。

**外部契约（已实测）**

- InfraVS `1.0.2`：`GET /api/v1/attestations?nonce=<64hex>` 可用且真实过滤；鉴权只认 `Authorization: Bearer`；列表项不含 `token`，必须逐条 `GET /api/v1/attestations/{id}`；查不到返回 `200` + `total: 0`；`GET /api/v1/keys/attest?nonce=` 返回签发公钥与自证材料。
- EAR 形态：逐条明细在 `annotations.claim_verification.{platform,host,application}.checks[]`，每项为 `{name, claim_value, expected_value, matched}`；`reference_metadata` 给出每层使用的 CoRIM 标识。
- TNG 基线 `00000000` 已包含按请求 trace：`x-tng-trace-nonce` 在 egress 解密后、转发前触发额外证明，失败 fail-open。

**约束**

- 本项目开源：不得引入仓库外部的依赖，也不得把实现细节（层判定启发式、参考值服务约定、完整诊断码表）铺进代码与文档。
- 现有 HTTP 栈统一 `reqwest` + `rustls`，不引入 `native-tls` / `openssl`。
- 当前上游 egress 在特定版本上因证明材料查找失败而崩溃，端到端探针链路验证被外部阻塞。

## Goals / Non-Goals

**Goals:**

- 一个业务中立的对比 crate，可在不涉及任何业务请求的情况下被独立测试与复用。
- 对比结论能直接回答「集群采纳的参考值是否等于用户期望的参考值」，并与「度量是否一致」区分开。
- 覆盖度（链路完整性）作为独立状态表达，缺失记录不伪装成通过。
- 开源仓库中不出现外部依赖，也不出现可反推方案细节的实现片段。

**Non-Goals:**

- 不实现 CoRIM 的 COSE 签名校验、EAR 的 JWS 签名校验与 InfraVS 自证报告校验。
- 不做每请求注入、不做与本地反向代理的调用关联、不做对比结果历史持久化。
- 不做 GPU 层比对与 rv-cache 层查询。
- 不改变 TNG 配置 schema、不改变 TNG 子进程环境变量。
- **不重做「远程证明报告」页的视觉与信息架构**：本变更只把该页从占位模板换成能承载真实对比结论的最小实现（层 / 类别 / 度量项三层、三列期望值、覆盖度与导出）。页面布局、分组方式与交互细节是临时形态，留待下一个变更重构 UI。

## Decisions

### D1：独立 crate 自研最小实现，不依赖参考实现

新建 `trace-recheck/`，加入 workspace members。EAR 解析、CoRIM 解析、bundle 读取、RVS 取数、对比引擎与报告全部在本仓实现，只使用通用底层 crate（`serde` / `serde_json` / `ciborium` / `coset` / `tar` / `flate2` / `getrandom` / `hex` / `thiserror` / `reqwest`）。

- **为什么不依赖外部参考实现**：它不在本仓库内，开源项目无法构建；且其公开面（`ReferenceSet` 派生 `Deserialize`、`build_reference_set`、完整诊断码）会把方案结构暴露出去。
- **为什么不 vendor 整个 crate**：全量约 5500 行，其中 CLI、在线 rv-cache、GPU 实验、fuzz、golden 与本需求无关；复制即引入无关代码。
- **取舍**：只保留能支撑四条对比判断的最小规则集（`digest_eq` / `required_true` / `svn_ge` / `version_eq` / `alias`），层判定只保留 `platform` / `host` / `application` 三条前缀规则。

### D2：两阶段 API，探针由业务层发送

crate 只提供 `TraceSession`（生成 nonce 与 header）、`InfravsClient::collect`、`load_references`、`compare`。业务请求由 GUI 的推理链路发出，因为只有业务层知道「什么请求能通过业务校验」。

- **为什么不提供 `run()` 一站式接口**：那要求 crate 构造业务请求，必然引入推理、模型、API Key 等业务概念，破坏业务中立。
- **为什么不改 `pre-tng-proxy` 注入 nonce**：代理不区分业务，注入 nonce 会让每次业务请求都产生一次 TPM quote（约 0.3 秒）且当前无限流；且会把对比栈与代理生命周期绑在一起。
- **取舍**：crate 无法自行复现一次探测，必须由调用方按「取 header → 发请求 → 回传 nonce」编排。这一点在 crate 的公开 API 上必须显式体现。

### D3：对比以 CoRIM 条目为驱动，输出四项判断

遍历顺序由参考值决定，EAR 只作查找表：

```
for entry in reference.entries:
    check = ear.checks[entry.meas_name]        # 找不到 -> missing_claim
    claim_matched     = rule(check.claim_value, entry.expected)
    reference_matched = (check.expected_value == entry.expected)
    self_matched      = (check.matched == claim_matched)
```

- **为什么不是「以 EAR check 驱动」**：那样「用户期望了但集群没检查」的项会被静默丢弃，而这恰恰是用户最需要知道的信息。
- **为什么 `reference_matched` 要单列**：EAR 的 `expected_value` 来自集群采纳的参考值。度量一致但 `reference_matched` 为假，说明集群换了参考值而不是换了机器，这是与「度量不一致」完全不同的结论，必须分开呈现。
- **取舍**：不解析 `extracted_claims`，因此无法覆盖 EAR 未纳入核验的度量；这些项会以 `missing_claim` 出现，语义正确但粒度受集群策略限制。

### D4：两种参考值来源统一为同一结构

`ReferenceSource` 为 `Bundle { path }` / `CorimDir { dir }` / `Rvs { base_url, tenant_id, api_key, ca_pem }`，三者都产出 `ReferenceSet`，`compare` 不感知来源。

- **为什么在线 RVS 自实现**：参考实现的在线路径用 `ureq` + `native-tls`，会在桌面端引入第二套 TLS 栈；自实现可复用现有 `reqwest` + `rustls`。
- **为什么不复用外部参考实现的在线取数**：同 D1，且其取数逻辑包含参考值服务批量端点与回退策略等实现约定。
- **取舍**：需要自行确认 RVS 的取数端点契约（列为验证任务），并在取数失败时给出可区分原因。

### D5：v1 跳过全部密码学验签，报告显式标注

CoRIM 的 COSE 签名与 EAR 的 JWS 签名本期都不校验，报告固定输出 `verified: false`，并在诊断中给出 `signature_not_checked`。

- **理由**：CoRIM 验签需要 BLS12-381-G2、证书链与私有 OID 处理，是代码量与实现细节外泄最大的一块；本期目标是打通链路与对比语义。
- **取舍**：`verified=false` 意味着「用户期望的参考值」本身没有密码学保证，对比结论只在该 bundle 来源可信时有效。这一点必须写进页面与报告，不能只写在文档里。
- **替代方案**：先做 EAR JWS 验签（`/api/v1/keys/attest` 已实测可用，成本低）。列为后续项，不阻塞本期。

### D6：报告使用自有 schema

报告 schema 固定为 `tng-trace-report/v1`，字段只保留渲染与追溯需要的内容，不复用参考实现的 schema。

- **理由**：参考实现的 schema 包含大量实现语义（选择策略、诊断码、payload id 差异等），复用等于把这些约定固化成对外契约。
- **确定性**：层顺序固定 `platform → host → application`；条目按 (规则, 名称) 排序；摘要统一小写去前缀；不使用无序容器直接序列化。

### D7：覆盖度独立于判定

报告同时给出 `coverage { expected, observed, complete }` 与 `overall.verdict`。`expected` 由调用方声明，未声明时 `complete` 为 `unknown`。

- **理由**：InfraVS 不提供 hop 序号，记录数少于 hop 数时无法区分「链路只有一跳」与「漏了一跳」。把完整性交给调用方声明，比 crate 猜测更诚实。
- **取舍**：`expected_hops` 配错会导致误判，因此该参数在设置中默认为空（不判完整性），由用户显式填写。

### D8：crate 采用同步 API

crate 全部接口同步，不引入 `tokio`。GUI 侧在 Tauri 命令中用 `spawn_blocking` 包裹。

- **理由**：`tar` 解包与 CBOR 解析是 CPU 密集；同步接口让 crate 可被 CLI、测试与其他调用方直接复用，也避免把运行时选择强加给调用方。
- **取舍**：并发调用由调用方负责，crate 内部不提供连接池或并发控制。

### D9：设置卡与凭据隔离

新增功能卡位于「功能配置」区、密态推理卡之上，样式与交互层级一致；「已启用 N 个功能」改为动态统计。

- **理由**：全链路远程证明与密态推理是并列的两项能力，而非其子配置。
- **凭据处理**：InfraVS 与 RVS 的凭据与现有 `RVS_API_KEY` 同等对待——不进配置导出、不进日志与错误详情、不进 TNG 子进程环境。

### D10：证书信任策略独立于来源选择

访问证明记录服务与参考值服务的连接共用一套 `TlsPolicy`（平台信任库 / 附加根证书 / 放行任何证书），默认平台信任库。

- **理由**：实测环境里 RVS 与 InfraVS 都可能用自签的 `CA:TRUE` 叶子证书，rustls 没有「信任任意 CA」开关，`add_root_certificate` 在平台验证器下也不生效，只有显式放行才能连通。两个来源遇到的是同一问题，不该各自实现一套。
- **取舍**：放行任何证书会关闭服务端身份认证，因此只作为调用方显式选择的可选项，默认关闭，并在设置卡里标注后果；连接本身仍然加密。
- **为什么不改用「信任任意 CA」的全局开关**：rustls 不提供该能力；即使提供，全局关闭也比逐连接显式选择更容易被误用。

## Risks / Trade-offs

- **`verified=false` 被误读为「已验证」** → 页面与报告双重显式标注；导出文件名与报告顶层字段都带未验签标记。
- **「接受任何证书」被长期开启** → 默认关闭并在设置卡标注后果；报告与文档都说明它只用于自签证书测试环境。
- **探针消耗一次真实推理** → 探针固定最小参数（单轮、`max_tokens` 取最小值、非流式）；失败时给出明确原因而非静默重试。
- **远端 egress 的 trace 缺失是静默的（fail-open）** → 覆盖度状态独立呈现；`observed=0` 与「业务成功」不得同时显示为通过。
- **RA-TLS 路径异步写入导致首查为空** → 采集阶段按可配置窗口轮询；窗口耗尽时返回已观测集合与 `complete=false`，而不是报错。
- **层判定规则不完整导致参考值归错层** → 只对三类前缀做判定，无法判定的条目进入 `unsupported` 并在诊断中列出，不猜测。
- **bundle 解析面对恶意输入** → 白名单路径、拒绝链接类条目、总量/单条目/条目数限额、CBOR 深度与元素数限额。
- **`expected_hops` 配置错误导致误判完整性** → 默认不判完整性；页面对「不完整」与「未声明」使用不同状态文案。

## Migration Plan

1. 新增 crate 与 workspace member，不改变任何既有行为。
2. 新增 Tauri 命令与设置字段；未配置时报告页保持现有占位状态，功能默认关闭。
3. 报告页切换到新数据源；旧的本机 TNG 证明快照区域保留不变。
4. 回滚策略：删除 crate 与新增命令、恢复报告页旧模板即可；不涉及数据迁移与 TNG 配置变更。

## Open Questions

- RVS 在线取数的精确端点与批量语义需实测确认（列为验证任务）；若与预期不符，只影响 `ReferenceSource::Rvs` 的内部实现，不改变 API 与报告结构。
- InfraVS 凭据的申请口径（是否可复用现有凭据、是否需要单独的 viewer key）需凭据 owner 确认；只影响设置项的默认值与文档说明。
- 探针请求的最小合法形态（是否必须带完整业务凭据、`max_tokens` 下限）需在目标环境实测；只影响探针构造参数，不影响 crate。
