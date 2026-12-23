# Spec Delta

## MODIFIED Requirements

### Requirement: 导入和查看单份文件

客户端 SHALL 通过唯一的「导入证书」入口接受点击选择或拖入一个非空文件，单个文件最多 1 MiB，且仅接受扩展名为 `.pem` 的文件：点击选择时文件对话框 SHALL 过滤 `.pem`，拖入非 `.pem` 文件时 SHALL 拒绝并提示。Rust SHALL 按内容识别 PEM／DER，其余展示扩展名或文本／二进制。保存成功 SHALL 显示「已导入」，已有记录时 SHALL 禁用导入入口。详情 SHALL 保留文本原文，DER 以 PEM 展示，其他二进制以可还原的 Base64 展示。内容仅以只读文本显示。

#### Scenario: 重复和并发导入

- **WHEN** 槽位已有有效记录，或两个导入同时确认
- **THEN** 只保留一份。单张 PEM／DER 按证书内容判重，其他文件按原始字节判重

#### Scenario: 非 PEM 文件被过滤

- **WHEN** 用户点击选择证书文件或拖入扩展名不是 `.pem` 的文件
- **THEN** 文件对话框只显示 `.pem` 文件，拖入的非 `.pem` 文件被拒绝并提示仅支持 `.pem` 格式
