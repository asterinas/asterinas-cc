# Tasks

## 1. 期望构建记录与 `--version` 校验

- [x] 1.1 新增仓库根 `TNG_BUILD.json`（`version` 必填，`branch`/`commit` 可选），在 `src/resources.rs` 以 `include_str!` 编译期嵌入并解析为期望构建结构体；单测覆盖"完整记录 / 仅 version / 字段缺失 / JSON 非法"四种输入，`cargo test -p confidential-inference-client` 通过
- [x] 1.2 实现 `--version` 执行与解析：只传 `--version`、清空继承环境、不经 shell、stdout/stderr 采集上限 64 KiB、5 秒超时即 kill；解析首行 `tng <version>` 与 `key:value` 行，未知行与缺失行忽略；单测用桩脚本覆盖"多行标准输出 / 行序打乱 / 缺首行 / 输出超限 / 超时"，`cargo test -p confidential-inference-client` 通过
- [x] 1.3 实现比对规则：`version` 字符串全等；`branch`/`commit` 仅在期望记录声明时比较；返回"匹配 / 不匹配（含期望与实际）/ 无法解析"三态；单测覆盖"版本不同 / 同版本但 commit 不同 / 记录未声明指纹 / 记录声明指纹但输出缺失该行"，`cargo test -p confidential-inference-client` 通过

## 2. 应用目录二进制管理与命令

- [x] 2.1 实现应用数据目录落点解析 `<app_data_dir>/tng/tng`（Windows 为 `tng/tng.exe`），替换 `src/resources.rs` 中 `tng_nora_resource_name_for` / `tng_ra_resource_name_for` / `find_bin_under` / `resolve_resource_bin`；单测断言平台命名与路径拼接，`cargo test -p confidential-inference-client` 通过
- [x] 2.2 实现选择与替换：先就地校验，通过后写 `tng.tmp`、Unix 置 `0o755`、`rename` 覆盖目标；校验不通过时目标文件与目录内容不变；单测覆盖"首次安装 / 覆盖已有失败文件 / 校验失败不落盘 / 替换后旧文件不残留"，`cargo test -p confidential-inference-client` 通过
- [x] 2.3 在 `AppState` 增加二进制状态（`NotInstalled` / `Ready` / `Invalid`，含期望与实际构建），实现状态计算函数；单测覆盖三种状态的构造与"Invalid 保留 actual 为 None 的情况"（无法执行），`cargo test -p confidential-inference-client` 通过
- [x] 2.4 新增并注册 `tng_binary_status`（返回状态、路径、期望构建、实际构建）与 `select_tng_binary`（校验 → 安装 → 返回新状态）两个命令；手工调用验证返回值结构与失败文案，`cargo build` 通过
- [x] 2.5 安装流程改为「拷为临时文件 → 补执行位 → 校验临时副本 → 原子替换」（取代 2.2 的就地校验），使无执行位的源文件（如 `git show > file` 或解压所得）也能安装，且源文件不被修改；单测覆盖"源文件 0644 仍可安装并保持 0644""校验失败不留临时文件"，`cargo test -p confidential-inference-client` 通过

## 3. 单二进制化与启动复验

- [x] 3.1 将 `confidential-inference-core` 的 `TngSupervisor` 收敛为单 bin：`new(bin, cap)`，删除 `ra_bin()` 与 `select_bin` 的双选择；保留 `launch(config, ra_required, ...)` 签名与 `ra_required` 驱动的 RVS 环境变量注入、`evidence_ca`、`wait_for_ready`；更新 `process.rs` 现有单测，`cargo test -p confidential-inference-core` 通过
- [x] 3.2 改写 `src/lib.rs` 启动装配：去掉 `resolve_resource_bin` 双解析，改为在 setup 中执行一次复验并把三态写入 `AppState`，再用该二进制构造 supervisor；`cargo build` 通过
- [x] 3.3 改写 `src/commands/lifecycle.rs` 与 `src/state.rs` 的启动预检：状态不是"可用"时在停反代/杀旧进程之前拒绝启动并返回明确错误（区分未安装与校验失败），当前运行中的会话不被终止；更新 `state.rs` 单测断言两种失败态均拒绝且成功态放行，`cargo test -p confidential-inference-client` 通过
- [x] 3.4 在 `launch_tng` 拉起 tng 之前增加一次复验，使启动后文件被替换时本次启动被拒绝；用桩脚本替换应用目录二进制后触发启动验证被拒，`cargo test -p confidential-inference-client` 通过
- [x] 3.5 确认复验失败不删除文件：单测断言 `Invalid` 状态下目标文件仍存在，`cargo test -p confidential-inference-client` 通过

## 4. 设置页运行状态卡承载二进制状态

- [x] 4.1 在 `frontend/src/tauri.ts` 增加 `tngBinaryStatus` / `selectTngBinary` 封装，并在 `SettingsView.vue` 的 TNG Gateway「运行状态」卡内接入二进制状态与「选择二进制」动作（二进制状态并入运行状态，不单独成卡）；`cd frontend && npm run typecheck` 通过
- [x] 4.2 补组件测试：未安装 / 可用 / 校验失败三种渲染，以及"客户端信息卡仍恰好两项"；`cd frontend && npm test` 通过
- [x] 4.3 更新 `docs/confidential-inference-ui-guide.md`：5.1 说明运行状态卡承载二进制状态，新增 5.5「TNG 二进制」小节（三态、选择与替换、校验失败语义），并修订 5.4 客户端信息说明保持两项
- [x] 4.4 把「导出日志」从卡片内容区动作行移到 TNG Gateway 卡标题栏右侧，删除原动作行；组件测试断言按钮位于 `.ant-card-head` 内且动作行不存在，`cd frontend && npm test` 通过
- [x] 4.5 同步 spec delta：把「独立 TNG 运行时卡」改写为「运行状态卡承载二进制状态」，并为既有需求「设置页网关状态卡与概览同源」补 MODIFIED（二进制未就绪时的唯一例外）；`openspec validate --strict` 通过

## 5. 概览启动禁用与引导

- [x] 5.1 在 `frontend/src/views/Overview.vue` 依据二进制状态禁用启动控件、保持停止控件可用，并给出区分"未安装 / 校验失败"的引导与直接跳转设置视图的动作；`cd frontend && npm run typecheck` 通过
- [x] 5.2 补组件测试：未安装禁用并引导、校验失败禁用并说明原因、可用时不禁用、运行中停止控件仍可用；`cd frontend && npm test` 通过

## 6. 移除随包分发与 CI 收缩

- [x] 6.1 `git rm` 移除 `resources/` 下 4 个 TNG 二进制，并从 `.gitignore` 删除 4 条白名单例外；`git status` 显示 4 个文件已删除且 `resources/` 无残留跟踪文件
- [x] 6.2 从 `tauri.conf.json` 的 `bundle.resources` 移除 `resources/tng*`；构建一次安装包并确认产物内不含任何 TNG 二进制
- [x] 6.3 从 `.github/workflows/ci.yaml` 移除 TNG 下载、跨平台 RA 剪枝与 `ra_keep` 存在性断言，并把 release 文案改为"需自行提供 TNG 二进制"；YAML 语法校验通过（如 `python -c "import yaml,sys;yaml.safe_load(open('.github/workflows/ci.yaml'))"`）
- [x] 6.4 改写 `README.md` 分发章节与发布目标表：删除双二进制/PATH 兜底/`TNG_VERSION` 说明，改为"单槽位 + `TNG_BUILD.json` 期望构建 + 用户自备二进制"，并说明首次启动的未安装状态；按 README 步骤可复现一次本地选择与启动
- [x] 6.5 全仓检索确认无残留引用（`tng-nora`、`tng-linux-`、`tng-aarch64-`、`resolve_resource_bin`、`tng_ra_resource_name`、`TNG_VERSION`），`grep` 结果只剩历史归档目录

## 7. 集成验证

- [x] 7.1 端到端走通：全新数据目录启动 → 未安装 → 概览引导跳转设置 → 选择正确二进制转为可用 → 启动 tng 成功（实测：概览显示"尚未提供 TNG 二进制，启动已禁用"并可跳转；设置页运行状态卡显示"未安装 TNG 二进制"；换入匹配构建后转为可用并成功拉起 tng。原生文件对话框的点击选取由用户手工验证，自动化环境无法向 NSOpenPanel 注入输入）
- [x] 7.2 校验失败场景（实测）：植入 `tng 2.8.0` 构建后重启 GUI → 概览红色告警"TNG 二进制校验失败，启动已禁用"并给出"版本: 期望 2.9.0，实际 2.8.0"、设置页运行状态卡同步、二进制文件仍在原处；改配置触发自动重启时后端拒绝（"自动重启 tng 失败: TNG 二进制校验失败，本次未启动"），进程列表中未新增 tng
- [x] 7.3 远程证明开关不影响二进制（实测）：同一份 `<数据目录>/tng/tng` 下，`no_ra":true` 与 `"verify":{"model":"passport","as_provider":"tpm"}` 两种配置均成功拉起 tng（pid 44505 / 46707），进程命令行二进制路径一致
- [x] 7.4 运行中保护（实测）：tng 运行中把二进制替换为 `tng 2.8.0` 构建后触发重启 → 重启被拒并提示"自动重启 tng 失败: TNG 二进制校验失败"，原会话（pid 44505）保持运行、概览仍显示"运行/就绪探针通过"
