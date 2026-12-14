# Spec Delta

## REMOVED Requirements

### Requirement: 远端证明报告导出

**Reason**: 概览“远端证明”卡上的图标-only 导出报告动作已按用户要求移除：该入口导出的是 TNG 缓存的 OHTTP keys 快照，与远程证明报告页的对比报告不是同一份数据，放在状态卡上容易与「远程证明报告」页的导出混淆。快照仍可在「远程证明报告」页的「本机 TNG 证明快照」区域查看并导出。

**Migration**: 需要导出本机 TNG 证明快照时，进入「远程证明报告」页，刷新后点击「查看快照」，在弹层内使用「导出快照」；该入口与原卡片动作导出同一份 `/status/ingress/{id}/ohttp/keys` JSON 快照。
