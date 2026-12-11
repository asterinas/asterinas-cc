# Proposal

## Why

仓库直接入库 4 个平台共约 190MB 的 TNG 二进制（`resources/tng.exe`、`tng-linux-x86_64`、`tng-linux-aarch64`、`tng-aarch64-apple-darwin`）。用 git 管理二进制不可逆地膨胀历史、每次升级都新增整份文件，且无法评审。

更关键的是，当前没有任何机制保证"正在运行的就是预期的那份 TNG"。二进制文件名不含版本，`TNG_VERSION` 只服务于 CI 下载普通版，RA 版版本"由 git 提交钉定"。实测证据：

- 仓库内 RA 二进制自报 `tng 2.9.0`，而 `TNG_VERSION` 为 `2.9.2`；
- 四个平台二进制来自不同 commit：Linux/Windows 为 `2cc387f`，macOS 为 `2ae1768`。

即"预期版本"与"实际运行版本"已经不一致而无人察觉，因为没有任何代码去核对。

## What Changes

- **BREAKING** 从版本控制移除 `resources/` 下 4 个 TNG 二进制；安装包不再随带 TNG（`tauri.conf.json` 的 `bundle.resources` 移除 `resources/tng*`）。
- 新增**期望构建记录**：以结构化记录声明匹配的 TNG 构建（版本号 + 可选 branch/commit），编译期嵌入 GUI。现有单行 `TNG_VERSION` 退役或并入该记录。
- 设置页 TNG Gateway 的**"运行状态"卡**承载二进制状态（未安装 / 可用 / 校验失败）并提供"选择二进制"动作；不新增独立卡片（二进制未就绪与 tng 运行互斥）。
- **选择流程**：原生文件对话框选文件 → 以 `--version` 校验（版本号 + 记录中已声明的构建指纹）→ 通过则原子拷贝到应用数据目录并补齐执行位；不通过则不落盘，报"期望 vs 实际"。
- **启动复验**：GUI 每次启动在应用目录查找二进制并用 `--version` 复验。不一致**不删除**，标记"校验失败"并在设置页常驻显示，且不用它启动（fail closed）。用户传入新二进制并通过校验后覆盖旧文件。
- **概览启动控件**在二进制不可用（未安装 / 校验失败）时禁用，并给出可直接跳转设置页的引导——沿用"远端未配置时概览禁用启动并引导设置"的既有形态。
- **单槽位**：一份二进制承载远程证明开/关两种模式，RA 开关只改配置、不换程序。`TngSupervisor` 的双 bin 结构与两张平台映射表退役。
- **去掉 `PATH` 兜底**：开发态同样经设置页选择，消除绕过校验的隐式路径。
- CI 移除 TNG 下载、跨平台 RA 剪枝与存在性断言；release 说明改为"需自行提供 TNG 二进制"。

## Capabilities

### New Capabilities

（无）

### Modified Capabilities

- `gui-shell`：既有需求"tng 二进制随软件分发并从资源目录发现"整体改写为"TNG 二进制由用户提供并在启动时校验"——单槽位、期望构建记录、选择即校验即拷贝、启动复验、校验失败不删除且阻止启动、用户替换后恢复；同时新增"运行状态卡承载二进制状态与选择控件"的需求（并为"设置页三卡与概览同源"补例外），并把概览启动控件的禁用与引导扩展到"二进制不可用"场景。

## Impact

- **仓库与分发**：`resources/`（删除 4 个二进制）、`.gitignore`（移除 4 条白名单例外）、`tauri.conf.json`（`bundle.resources`）、`.github/workflows/ci.yaml`（下载/剪枝/断言步骤）、`TNG_VERSION`（→ 结构化构建记录）。
- **外壳**：`src/resources.rs`（双平台映射表与 `find_bin_under` 退役）、`src/lib.rs`（启动期复验替代一次性解析）、`src/state.rs`（`RA_BIN_MISSING` 文案与预检语义）、`src/commands/lifecycle.rs`（启动前可用性预检）、新增 `tng_binary_status` / `select_tng_binary` 命令。
- **核心**：`confidential-inference-core/src/process.rs`——`TngSupervisor` 收敛为单 bin；`prepare_launch` 的 `ra_required` 保留（仍用于 RVS 环境变量注入、`evidence_ca` 与 `wait_for_ready`），但不再决定用哪个二进制。
- **前端**：`frontend/src/views/SettingsView.vue`（运行状态卡承载二进制状态）、`frontend/src/views/Overview.vue`（启动禁用与引导）、`frontend/src/tauri.ts`（新命令封装）。
- **文档**：`README.md` 分发章节、`docs/confidential-inference-ui-guide.md` 的客户端信息与分发说明。
- **非目标**：`.git` 历史瘦身（既有 190MB 仍在历史中，需 filter-repo，另议）；自动下载或自动升级 TNG；多槽位或多版本并存。
