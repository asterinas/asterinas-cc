# Design

## Context

现状（见 proposal.md - Why 说明动机，此处只列约束）：

- 二进制解析在启动期一次性完成并固化：`src/lib.rs:48-52` 用 `resolve_resource_bin` 取普通版（缺失回退 `PATH`）与 RA 版，传入 `TngSupervisor::new(nora, ra, 4000)`；此后不再重解析。
- 平台映射与查找逻辑集中在 `src/resources.rs`（`tng_nora_resource_name_for` / `tng_ra_resource_name_for` / `find_bin_under`）。
- RA 开关经 `prepare_launch` 返回 `ra_required`，`launch_tng` 用 `ra_launch_precheck(ra_required, sup.ra_bin())` 在杀旧进程前预检；`ra_required` 还决定是否注入 `RATS_TEE_VERIFIER_URL`/`RVS_API_KEY`、读取外部 CFCA、以及是否 `wait_for_ready`。
- 应用数据目录被强制覆盖为 `$DATA/confidential-inference-client`（`configure_app_data_directory`），已存放 `settings-cache.json`、`call_logs.sqlite3`、证书与 `tng-runtime.json`。
- 设置页已有"客户端信息"卡（`SettingsView.vue:574`）与"打开数据目录"动作；概览启动按钮经 `launchTng`（`Overview.vue:52`）调用后端。
- 已有可复用的 UX 先例："远端未配置时概览禁用启动并引导设置"——本变更沿用同一形态扩展到二进制不可用。

TNG `--version` 实测输出（本机 macOS aarch64 构建）：

```
tng 2.9.0
branch:fix-ohttp-tpm-client-claims
commit_hash:2ae1768
build_time:2026-12-11 12:02:40 +08:00
build_env:rustc 1.89.0 (29483883e 2025-08-04),1.89.0-aarch64-apple-darwin
```

## Goals / Non-Goals

**Goals:**

- 把"哪份 TNG 在跑"从不可验证的隐含事实变成可声明、可校验、可展示的状态。
- 二进制来源与安装包解耦：仓库不含二进制，安装包不含二进制，升级 TNG 不需要发客户端版本。
- 校验失败的处置对用户可解释：保留文件、说明期望与实际、给出唯一修复入口。

**Non-Goals:**

- 不做二进制签名或完整性证明（只做构建身份比对）。
- 不做 TNG 的自动下载、自动升级或多版本并存。
- 不做 `.git` 历史瘦身。
- 不改 TNG 配置 schema、反代行为、推理链路、远程证明参数语义。

## Decisions

**D1 — 单槽位单二进制，RA 开关只改配置。** 远程证明开/关不再对应两份程序：`no_ra` 与 `verify` 只是 TNG 配置字段，同一份二进制按配置执行。备选（保留双槽位、两套期望记录、两套 UI）否决：用户已确认单槽位；双槽位会把"哪份在跑"重新变成组合状态，与本次目标相反。

**D2 — 期望构建记录用结构化文件，编译期嵌入。** 新增仓库根 `TNG_BUILD.json`，形如 `{"version":"2.9.0","branch":"...","commit":"..."}`，`branch`/`commit` 可选。通过 `include_str!` 在编译期嵌入并由 GUI 解析；`TNG_VERSION`（单行版本号）退役。备选一：继续用 `TNG_VERSION` 扩展为 `key:value` 多行——可行但需要自造格式；备选二：写死为 Rust 常量——可读性差且 CI/文档无法直接引用。结构化文件同时被 CI 与文档引用，单一来源。该记录不含平台维度：客户端不关心 TNG 在哪些平台、以何种方式构建，只把用户提供的二进制与这一份记录比对，因此不引入平台映射或平台维度的指纹表。

**D3 — 二进制落点固定在应用数据目录的独立子目录。** 路径为 `<app_data_dir>/tng/tng`（Windows 为 `tng/tng.exe`）。选应用数据目录而非 `resource_dir`：`resource_dir` 位于安装包内部，macOS `.app` 与部分 Linux 包布局下不可写，且写入会破坏代码签名。独立子目录便于原子替换与清理。

**D4 — 拷到临时文件、补执行位、校验临时副本，再原子替换。** 用户选中的文件拷为 `<app_data_dir>/tng/tng.tmp`，Unix 下置 `0o755`，对临时副本执行 `--version`；通过后 `rename` 覆盖目标，不通过则删除临时文件、目标完全不动。备选一：先就地校验源文件——否决，`git show > file` 或解压得到的文件常常没有执行位，会把内容完全可用的文件误判为"无法执行"；备选二：直接覆盖目标再校验——否决，校验失败会破坏已有的可用二进制。源文件只被读取、不被修改。

**D5 — 校验只认 `--version` 的第一行版本与已声明的指纹。** 解析规则：首行匹配 `tng <version>`；其余行按 `key:value` 收集，只关心 `branch` 与 `commit_hash`。比较规则：`version` 字符串完全相等（不做 semver 语义比较，避免 `2.9` 与 `2.9.0` 的模糊匹配）；`branch`/`commit` 仅在期望记录声明时比较。未知行、缺失行一律忽略。备选：解析成严格结构体并在字段缺失时报错——否决，会让上游输出格式的微调变成硬失败。

**D6 — 子进程执行受控。** 只传 `--version`，不经 shell，清空继承环境（与既有 tng 子进程启动方式一致），stdout/stderr 采集上限 64 KiB，整体超时 5 秒，超时即 kill。执行用户选定文件本身是用户的明确动作，不做额外沙箱；风险在 Risks 中记录。

**D7 — 状态为三态内存值，不持久化。** `NotInstalled | Ready { actual } | Invalid { reason, expected, actual? }` 由启动复验与选择动作重算；不写设置缓存。理由：每次 GUI 启动都会重算，持久化会引入"缓存与实际不符"的第二真相。同一会话内由 `AppState` 持有，供设置页与概览读取。

**D8 — 复验在两个时机执行：GUI 启动、每次拉起 tng 前。** 启动复验满足用户要求；拉起前复验成本仅一次进程执行（几十毫秒），能拦截"启动后文件被替换"的窗口，且让"启动控件可用"与"后端会接受"保持一致。

**D9 — 前端状态经独立命令获取，不并入状态轮询。** 新增 `tng_binary_status` 命令返回状态、路径、期望与实际构建；前端在应用挂载、选择动作完成后、启动失败后各取一次。不并入 `get_status` 轮询：二进制状态只在少数事件后变化，高频轮询是浪费。

**D10 — 后端预检与前端禁用判定同源。** `launch_tng` 在 `prepare_launch` 之后、停反代/杀旧进程之前调用同一个状态判定函数；前端禁用条件也读同一命令结果。备选：前端自行推断——否决，会产生"按钮可点但点击报错"，与该 UX 先例的既有约束冲突。

**D11 — `TngSupervisor` 收敛为单 bin，`ra_required` 保留。** `TngSupervisor::new(bin, cap)`；`ra_bin()`/`select_bin` 的双选择退役。`launch(config, ra_required, ...)` 签名不变——`ra_required` 仍驱动 RVS 环境变量注入、`evidence_ca` 与 `wait_for_ready`。备选：一并删除 `ra_required`——否决，会破坏远程证明运行时注入。

**D12 — 打包与 CI 收缩，不保留兜底。** `tauri.conf.json` 的 `bundle.resources` 移除 `resources/tng*`；`.gitignore` 移除 4 条白名单；CI 移除下载、跨平台 RA 剪枝与存在性断言，release 文案改为"需自行提供 TNG 二进制"。`src/resources.rs` 的平台映射表与 `find_bin_under` 退役，模块改为"应用数据目录路径 + 构建校验"。开发态同样经设置页选择，不保留 `PATH` 或环境变量兜底。

**D13 — 二进制状态并入「运行状态」卡，导出日志上移到 Gateway 标题栏。** 二进制未就绪与 tng 运行互斥（没有可用二进制不可能有运行中的 tng），因此设置页不新增独立卡片：TNG 未运行时「运行状态」卡改显二进制状态（未安装 / 校验失败 + 原因）并携带「选择二进制」动作，二进制可用或运行中时与概览完全同源。导出日志从卡片内容区动作行移到 TNG Gateway 标题栏右侧。备选（保留独立「TNG 运行时」卡）否决：会与运行状态并列展示两个本应互斥的状态，且多占一块版面。

## Risks / Trade-offs

- [用户拿到错误平台的二进制] → 执行 `--version` 直接失败，判为"校验失败"并提示无法读取构建信息；不会写入应用数据目录。
- [TNG `--version` 输出格式变更导致解析失效] → 解析容错（只认首行与已知 key，忽略未知行）；解析不出首行即判失败并给出原始输出摘要。
- [首次使用门槛提高：用户须自行获取 TNG] → 概览与设置页双处引导，README 说明获取与放置方式；首次启动即为"未安装"是预期状态而非错误。
- [用户提供的构建与期望记录不一致] → 客户端只比对、不裁决：不匹配即判"校验失败"并展示期望与实际，由用户提供匹配的构建；`TNG_BUILD.json` 的取值属于维护动作，不在客户端运行时职责内。
- [应用数据目录中的二进制可被本地篡改] → 每次启动复验降低风险；不做签名校验（非目标），因此不宣称防篡改。
- [超时误判为校验失败] → 超时不删除文件、不改变可用二进制，下次启动重试。
- [移除二进制使 `.git` 历史仍含约 190MB] → 接受；瘦身需 filter-repo，另立事项。
- [旧版本用户升级后无二进制] → 首次启动进入"未安装"，引导明确；不自动迁移旧 `resource_dir` 二进制（避免把未经校验的文件直接提升为可信）。

## Migration Plan

1. 同批提交：移除 `resources/` 4 个二进制、`.gitignore` 白名单、`tauri.conf.json` 资源条目、CI 下载步骤，新增 `TNG_BUILD.json` 与代码/UI 改动。
2. 发布说明注明：升级后需在设置页 TNG Gateway 的"运行状态"卡选择本平台 TNG 二进制；客户端不再随带 TNG。
3. 回滚 = `git revert` 本变更；旧行为（随包分发 + 按 RA 开关选二进制）由 git 历史完整恢复。
