## ADDED Requirements

### Requirement: 非发现、非推理请求本地拒绝

`cinfer-proxy` 的路由集合须（SHALL）是封闭的，只包含两类请求：精确 `GET /v1/models`（按本规格既有要求返回明确的发现失败响应，不转发）与 `POST /v1/chat/completions`、`POST /v1/messages`、`POST /v1/responses` 三类推理端点（注入模型 path 后转发到 `--upstream`）。

对不匹配这两类的任何 method/path 组合（例如 `POST /v1/models`、`GET /v1/models/{id}`、`GET /health` 或其它任意路径），`cinfer-proxy` 须（SHALL）在本地直接以 403 拒绝，绝不（MUST NOT）建立到 `--upstream` 的连接。该拒绝不读取、不改写请求体，也不产生调用日志或单次请求元数据。

#### Scenario: 未知路径本地拒绝

- **WHEN** 客户端请求 `GET /health`
- **THEN** `cinfer-proxy` 在本地返回 403，且不与 `--upstream` 建立连接

#### Scenario: 发现端点方法不匹配也拒绝

- **WHEN** 客户端以 `POST /v1/models` 请求
- **THEN** `cinfer-proxy` 在本地返回 403，而不是转发给上游

#### Scenario: 推理端点仍正常转发

- **WHEN** 客户端以 `POST /v1/chat/completions` 请求，body 顶层 `model` 为非空字符串
- **THEN** `cinfer-proxy` 注入模型 path 后转发到 `--upstream`，行为与本规格既有要求一致
