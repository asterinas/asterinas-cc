# frontend-build Specification

## Purpose

约束前端构建与 CI 的依赖交付：npm lockfile 必须固定指向公共 npm registry，避免本地内网镜像 URL 进入仓库并导致公开 CI 安装失败或行为不一致。

## Requirements

### Requirement: lockfile 统一使用公共 npm registry

仓库在提交任何改动前，须（SHALL）确保 `frontend/package-lock.json` 中所有 `resolved` 字段都指向 `https://registry.npmjs.org/...`，并确保其中不包含内网或本地镜像 registry URL。生成、更新或重新解析该 lockfile 时，若本地环境配置了非公共 npm registry 的 `npm_config_registry`/`NPM_CONFIG_REGISTRY`，提交者仍须（SHALL）使用 `https://registry.npmjs.org/` 生成或规范化最终 lockfile。

#### Scenario: 本地使用内网镜像生成 lockfile

- **WHEN** 开发者在 `NPM_CONFIG_REGISTRY=https://registry.antgroup-inc.cn` 环境中更新 `frontend/package-lock.json`
- **THEN** 提交前该 lockfile 中所有 `resolved` URL 均为 `https://registry.npmjs.org/...`，不存在 `registry.antgroup-inc.cn` 或其他镜像 URL

#### Scenario: 提交前检查 lockfile

- **WHEN** 变更包含 `frontend/package-lock.json`
- **THEN** 提交前检查所有 `resolved` 字段，并在发现任何非 `https://registry.npmjs.org/` URL 时拒绝提交或先规范化该 lockfile

#### Scenario: CI 依据公共 lockfile 安装依赖

- **WHEN** CI 在干净环境中基于提交的 lockfile 运行 `npm ci`
- **THEN** 依赖解析 URL 来自 `https://registry.npmjs.org/`，且开发依赖（如 `vue-tsc`）与对应 bin link 正确安装

### Requirement: 前端质量门禁阻断构建

仓库的 CI 须（SHALL）在前端构建与测试之前执行静态检查（lint）与格式检查，任一检查失败即阻断该次流水线，不得（MUST NOT）以仅报告不阻断的方式运行。仓库须（SHALL）在本地提供同名命令，使提交者能在推送前复现同一套检查。

#### Scenario: lint 失败阻断流水线

- **WHEN** 前端源码中存在 lint 错误并推送
- **THEN** CI 在构建步骤之前失败，流水线不产出安装包

#### Scenario: 格式检查失败阻断流水线

- **WHEN** 前端源码不符合既定格式并推送
- **THEN** CI 在构建步骤之前失败，并输出需要重新格式化的文件清单

#### Scenario: 检查通过后继续构建

- **WHEN** lint 与格式检查均通过
- **THEN** CI 继续执行类型检查、构建与单元测试

#### Scenario: 本地复现同一套检查

- **WHEN** 提交者在本地运行与 CI 同名的检查命令
- **THEN** 得到与 CI 一致的通过或失败结果

### Requirement: 格式检查的覆盖范围

格式检查须（SHALL）覆盖 `frontend/src` 下的脚本、组件与样式文件以及前端根配置文件，并须（SHALL）排除依赖目录、构建产物、依赖锁定文件与静态演示资产。

#### Scenario: 静态演示资产不在检查范围

- **WHEN** `frontend/public` 下的静态演示页面未按统一风格排版
- **THEN** 格式检查不因该文件失败，也不产生针对该文件的重排改动

#### Scenario: 源码文件在检查范围

- **WHEN** `frontend/src` 下的组件或脚本存在缩进、引号或换行不一致
- **THEN** 格式检查失败并列出这些文件

### Requirement: 全量格式化提交可追溯

当变更包含一次全量格式化时，仓库须（SHALL）把纯格式化改动与逻辑改动分开提交，并须（SHALL）把该格式化提交记入版本控制的忽略列表，使代码追溯跳过纯格式重排。

#### Scenario: 追溯忽略格式化提交

- **WHEN** 开发者对格式化提交之后的代码行执行追溯
- **THEN** 追溯结果指向实际修改逻辑的提交，而不是纯格式化提交

#### Scenario: 格式化与逻辑改动分离

- **WHEN** 一次变更既包含全量格式化又包含逻辑修改
- **THEN** 变更历史中存在独立的格式化提交，审阅者可以单独跳过它

### Requirement: 开发依赖不得保留已知漏洞

仓库须（SHALL）保持前端依赖树中不存在已知安全漏洞：全量 `npm audit` 报告的漏洞总数为 0，且不区分运行时依赖与开发依赖。

#### Scenario: 依赖更新后审计清零

- **WHEN** 提交者新增、升级或移除前端依赖后运行 `npm audit`
- **THEN** 报告总数为 0，不存在 critical、high 或 moderate 级漏洞

#### Scenario: 生产依赖漏洞阻断流水线

- **WHEN** CI 在 `npm ci` 之后对生产依赖执行审计并检出 moderate 及以上漏洞
- **THEN** 流水线在构建之前失败，不产出安装包

#### Scenario: 仅开发依赖存在漏洞

- **WHEN** 全量审计检出漏洞但 `npm audit --omit=dev` 为 0
- **THEN** 该状态不被接受为长期现状，须在依赖变更时一并清退，且 CI 的生产依赖审计仍然通过

### Requirement: CI 的 Node 版本满足工具链下限

仓库须（SHALL）让 CI 与本地声明的前端工具链 Node 版本下限保持一致，且该下限须（SHALL）满足所用构建与测试工具的实际 engines 要求。

#### Scenario: 前端步骤使用的 Node 版本

- **WHEN** CI 执行前端安装、检查、构建或测试步骤
- **THEN** 所使用的 Node 版本不低于工具链要求的下限（当前为 22.12）

#### Scenario: 多个 job 版本一致

- **WHEN** 工作流中存在质量门禁 job 与出包 job
- **THEN** 两者的 Node 版本声明相同，不出现一处升级、另一处沿用旧版本的组合

#### Scenario: 本地环境低于下限

- **WHEN** 开发者使用低于下限的 Node 版本安装前端依赖
- **THEN** 依赖清单中的 `engines` 声明明确指出所需版本，使不满足条件的环境在安装阶段即暴露，而不是在构建或测试阶段以难以定位的方式失败
