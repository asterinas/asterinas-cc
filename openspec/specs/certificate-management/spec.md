# certificate-management Specification

## Purpose

为密态推理客户端管理一份本机导入文件，支持查看原件、识别文件格式和移除证书，并约定远程证明版 TNG 在启动时如何使用这份文件。

## Requirements

### Requirement: 导入和查看单份文件

客户端 SHALL 通过唯一的「导入证书」入口接受点击选择或拖入一个非空文件，单个文件最多 1 MiB，且仅接受扩展名为 `.pem` 的文件：点击选择时文件对话框 SHALL 过滤 `.pem`，拖入非 `.pem` 文件时 SHALL 拒绝并提示。Rust SHALL 按内容识别 PEM／DER，其余展示扩展名或文本／二进制。保存成功 SHALL 显示「已导入」，已有记录时 SHALL 禁用导入入口。详情 SHALL 保留文本原文，DER 以 PEM 展示，其他二进制以可还原的 Base64 展示。内容仅以只读文本显示。

#### Scenario: 重复和并发导入

- **WHEN** 槽位已有有效记录，或两个导入同时确认
- **THEN** 只保留一份。单张 PEM／DER 按证书内容判重，其他文件按原始字节判重

#### Scenario: 非 PEM 文件被过滤

- **WHEN** 用户点击选择证书文件或拖入扩展名不是 `.pem` 的文件
- **THEN** 文件对话框只显示 `.pem` 文件，拖入的非 `.pem` 文件被拒绝并提示仅支持 `.pem` 格式

### Requirement: 固定存储和完整性检查

Rust SHALL 把原文件和元数据一并保存于应用数据目录的 `certificates/cfca/`。元数据包含原始字节的 SHA-256、原文件名、格式和导入时间。客户端读取记录和文件时 SHALL 检查完整性。原件缺失、内容被改写或 JSON 损坏时 SHALL 提示具体原因并开放重新导入。有效的新导入可修复整份记录。

#### Scenario: 受管文件损坏

- **WHEN** 证书原件缺失、内容被改写或元数据损坏
- **THEN** 客户端提示具体原因，并允许重新导入

### Requirement: 证书管理与 TNG 启动

证书管理 SHALL 作为唯一配置入口。启动远程证明版 TNG 时，客户端 SHALL 核对已导入文件的完整性，并把原件的绝对路径通过 `TEE_USER_SDK_EVIDENCE_CA_FILE` 传给子进程。没有导入记录时 SHALL 沿用 TNG 默认配置。TNG／SDK SHALL 负责加载与校验，启动失败时客户端展示 TNG 的原因。导入和移除在下次启动 TNG 时生效。

#### Scenario: 已导入证书

- **WHEN** 客户端启动远程证明版 TNG，且证书管理中存在一份完整的导入记录
- **THEN** 客户端将受管原件的绝对路径传给 TNG，TNG／SDK 负责加载和校验

#### Scenario: 没有导入证书

- **WHEN** 客户端启动远程证明版 TNG，且证书列表为空
- **THEN** TNG 沿用默认配置

### Requirement: 移除文件

用户确认后 SHALL 只移除本机受管文件及元数据。移除后 SHALL 允许重新导入同一文件。

#### Scenario: 确认移除已导入的证书

- **WHEN** 用户确认移除当前证书
- **THEN** 客户端删除受管副本和元数据，允许再次导入同一份文件
- **AND** 下次启动远程证明版 TNG 时沿用默认配置
