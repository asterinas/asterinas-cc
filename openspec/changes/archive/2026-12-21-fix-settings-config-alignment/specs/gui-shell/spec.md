# gui-shell Spec Delta

## ADDED Requirements

### Requirement: 导入与回填 JSON 保留用户当前 RVS 地址

设置页导入 TNG 配置 JSON 或应用原始 JSON 回填时，系统 SHALL 保留共享配置模型中的当前参考值服务地址（RVS 地址），不得用默认值覆盖；该保留规则 SHALL 对非默认地址同样生效。导入/回填完成后，TNG 配置 dirty 判定 SHALL NOT 因 RVS 地址被改写而成立，也 SHALL NOT 以默认 RVS 地址重启 tng。文件中出现的 `client_rvs_url` 仍 SHALL 被忽略并提示，参考值服务地址保持当前值。

#### Scenario: 回填原始 JSON 保留非默认 RVS 地址

- **WHEN** 用户当前 RVS 地址为 `https://private-rvs.example.com:8443`，在原始 JSON 视图应用一份不含 RVS 地址的合法 TNG 配置并回填
- **THEN** 结构化表单与共享配置模型中的 RVS 地址仍为 `https://private-rvs.example.com:8443`
- **AND** 系统不因 RVS 地址变化触发 tng 重启，后续设置缓存写入的 `rvsUrl` 仍为该值

#### Scenario: 导入 JSON 保留非默认 RVS 地址

- **WHEN** 用户当前 RVS 地址为 `https://private-rvs.example.com:8443`，导入一份含 `client_rvs_url: "https://other-rvs.example.com"` 的合法 TNG 配置
- **THEN** 系统忽略文件中的 `client_rvs_url` 并提示，共享配置模型与后续设置缓存中的 RVS 地址仍为 `https://private-rvs.example.com:8443`

#### Scenario: 默认 RVS 地址同样不被覆盖为其它值

- **WHEN** 用户当前 RVS 地址为默认值 `https://rvs.cloud.misuan.com`，导入或回填一份 TNG 配置
- **THEN** RVS 地址保持 `https://rvs.cloud.misuan.com`

### Requirement: http_proxy 远端端口留空时的 capi origin 派生

当当前唯一 ingress 为 `http_proxy` 形态且 `dst_filters[0].port` 缺省（用户留空）时，系统 SHALL 按 `ohttp.tls` 派生 `scheme://domain` 作为 capi origin（即使用 scheme 默认端口），不得视为 origin 缺失。仅当 `dst_filters[0].domain` 为空，或端口字段存在但不在 `1~65535` 范围内时，系统 SHALL 视为无法派生 origin 并返回明确的模型发现失败，而不是空清单。该口径 SHALL 与远端 `Host` 头推导及 README 的 `dst_filters[0].domain[:port]` 约定一致。

#### Scenario: 端口留空的 HTTPS 域名代理仍可派生 origin

- **WHEN** 用户配置 `http_proxy`、`dst_filters: [{domain: "inference.cloud.misuan.com"}]`（无端口）、`ohttp.tls: true` 并触发模型发现
- **THEN** capi origin 派生为 `https://inference.cloud.misuan.com`，模型发现请求发往该 origin 并返回模型清单

#### Scenario: 端口留空的 HTTP 域名代理仍可派生 origin

- **WHEN** 用户配置 `http_proxy`、`dst_filters: [{domain: "inference.example.com"}]`（无端口）、未启用 `ohttp.tls`
- **THEN** capi origin 派生为 `http://inference.example.com`

#### Scenario: 端口显式给出时保持带端口 origin

- **WHEN** 用户配置 `http_proxy`、`dst_filters: [{domain: "inference.cloud.misuan.com", port: 443}]`、`ohttp.tls: true`
- **THEN** capi origin 派生为 `https://inference.cloud.misuan.com:443`

#### Scenario: 非法端口或空域名视为无法派生

- **WHEN** `http_proxy` 的 `dst_filters[0].port` 为 `70000`，或 `domain` 为空字符串
- **THEN** 系统视为无法派生 capi origin，模型发现返回明确失败而不是空模型清单

### Requirement: 入口 CA 受管文件随引用清理

客户端 SHALL 在用户点击「自定义入口 CA」的「清除配置」、或导入/回填配置导致当前 ingress 不再引用某个受管入口 CA 时，删除应用数据目录 `entry-cas/` 中该受管 ID 对应的 PEM 文件；仍被当前配置引用的受管文件 SHALL NOT 被删除。删除 SHALL 校验受管 ID 格式（64 位小写十六进制）以防路径越界，删除失败 SHALL NOT 阻止配置应用或保存，并 SHALL 记录可诊断信息。该清理不影响远程证明「证书管理」的独立存储。

#### Scenario: 清除配置删除受管文件

- **WHEN** 当前 HTTPS 入口绑定了受管入口 CA（ID 为 64 位小写十六进制），用户点击「清除配置」
- **THEN** 配置模型不再携带 `client_entry_ca`，且 `entry-cas/<id>.pem` 被删除
- **AND** 再次导入同一证书时仍可重新生成同一受管文件

#### Scenario: 导入或回填替换配置后清理不再被引用的受管文件

- **WHEN** 当前入口引用了受管入口 CA，用户导入或回填一份不再包含该引用的 TNG 配置
- **THEN** 原受管 CA 文件被删除，新配置正常应用

#### Scenario: 仍被引用的受管文件不被删除

- **WHEN** 导入或回填的配置仍引用同一个受管入口 CA
- **THEN** `entry-cas/<id>.pem` 保留，配置引用继续有效

#### Scenario: 删除失败不阻塞配置应用

- **WHEN** 清除配置时受管文件删除失败（例如文件不可删除）
- **THEN** 配置引用仍被清除，界面不因此阻塞或回滚，并给出可诊断信息

### Requirement: RVS 地址的单一缓存恢复路径

GUI 启动时 RVS 地址 SHALL 仅通过设置缓存恢复出的配置模型初始化，不得再经独立的二次写入路径覆盖或重置 dirty 基线。恢复后设置页、概览启动与远程证明报告页在线来源 SHALL 使用同一恢复值；缓存缺失或非法时回落默认 `https://rvs.cloud.misuan.com`，且恢复过程 SHALL NOT 触发 tng 启动或重启。

#### Scenario: 缓存含自定义 RVS 地址时启动恢复

- **WHEN** 设置缓存含 `rvsUrl: "https://private-rvs.example.com:8443"` 且 GUI 启动
- **THEN** 设置页参考值服务地址输入框、概览启动参数与报告页在线来源均使用该值，且不会自动启动或重启 tng

#### Scenario: 缓存缺少或非法 RVS 地址时回落默认

- **WHEN** 设置缓存缺失或 `rvsUrl` 不是非空字符串
- **THEN** RVS 地址恢复为默认值 `https://rvs.cloud.misuan.com`
