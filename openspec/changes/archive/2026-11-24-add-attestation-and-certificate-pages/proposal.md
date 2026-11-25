## Why

把 v0.7 的 REQ-002 与 REQ-020 界面接入密态推理客户端，先交付页面和本机可用的操作。现有 TNG 缓存快照可以独立展示，正式 EAR 核验与证书选用需要后续接口。

## What Changes

- 侧栏提供「远程证明报告」与「证书管理」。
- 远程证明页面保留执行设置、固定七项基线、最新对比和历史记录布局，并支持预览和导出已有 TNG 快照。
- 证书页面从本地导入文件，保存记录和原始文件，并提供查重和只读详情。

## Capabilities

### New Capabilities

- `remote-attestation-report` 展示远程证明报告视图和本机证明快照。
- `certificate-management` 管理客户端本地导入的证书文件。

### Modified Capabilities

- `gui-shell` 侧栏导航增加两个视图。

## Impact

影响客户端 Vue 视图、侧栏和使用说明。证书原始文件和列表由 Rust 持久化在应用数据目录，页面通过 Tauri 命令读写。TNG 证书下发接口待接入。
