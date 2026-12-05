# Spec Delta

## ADDED Requirements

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