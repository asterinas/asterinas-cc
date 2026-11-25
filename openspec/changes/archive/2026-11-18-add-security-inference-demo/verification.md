# 验证记录

- 前端 `npm test`：22 个测试文件、216 项通过。包含隔离框架、专注模式消息来源和页签接入测试。
- `npm run build`：类型检查及生产构建通过；Vite 提示主包超过 500 kB。
- `openspec validate add-security-inference-demo --strict` 和 `git diff --check`：通过。
- Chromium 在 1440×900 下分别运行产品原型与客户端前端，截取初始和 GPU 阶段画面；逐事件验证本地加密、API 授权、模型网关检查和 PCIe 双向流程，覆盖暂停、0.25×/0.5×、重置、分页、阶段定位、原始日志、TEE 展开、专注及密文篡改阻断。客户端使用 Tauri 命令测试替身；演示无真实推理或证明。
- 原生客户端进程曾在禁止写入现有应用数据及禁止访问其他网络的隔离条件下启动，但桌面自动化未能发现其窗口；原生 WKWebView 中的框架加载与交互尚待人工复核。当前 Python Playwright 未安装 WebKit 浏览器。
