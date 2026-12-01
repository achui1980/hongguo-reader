# 红果分类排行榜迁移

沿用已批准的界面迁移规格及旧版数据/运行配置，只接入已有 `rankings` 与 `category_cell_url` 契约：具体分类的高分榜、新书榜。没有「全站榜」或猜测的分页接口，不把书城聚合冒充排行榜。

- [x] 后端失败测试：Worker 分发/失败后重试、本地 HTTP 排名解析，分类/算法校验、顺序及元数据，不写书库。
- [x] 接入 Worker 与 Tauri 命令，复用签名/设备会话；书籍详情、收藏、阅读仍走既有入口。
- [x] 浏览器失败测试与实现：排行榜入口、分类与榜种、加载/失败重试/空榜/刷新、迟到响应隔离、详情返回和场景切换保留上下文、窄窗。
- [x] 全部自动化回归、构建独立启动文件、临时 HOME 原生启动核对；不操作在用书库或用户进程。
- [x] 独立审查、文档核对，提交并推送 `qidu/new-ui`。

## 验证记录

- 功能提交 `8c80f81` 已推送 `qidu/new-ui`；未合并或推送到 `main`。

- 根 Rust 测试 195 通过、11 忽略；桌面 Rust 31 通过、2 忽略；Node 9 通过；浏览器 16 通过。TypeScript/Vite 与 `tauri build --debug --no-bundle` 通过。
- Worker 本地 HTTP 覆盖高分/新书成功、混合音频过滤、分类/算法不匹配、业务错误、无效榜单结构；实际失败后 Retry 保持分类与榜种。Tauri 拒绝整个无效 ID 响应，禁止部分写入内存；书库 JSON 与备份目录无变更。
- 书籍顺序与展示小说序号、迟到响应、重试、空榜、来源滚动恢复和 520px 长英文标题内部横向溢出均有浏览器覆盖。新功能与两个审查修复的失败测试均先于实现运行；审查复核无遗留 Critical/Important/Minor。
- 独立文件 `desktop/src-tauri/target/standalone/qidu-desktop-preview` SHA256：`9f867a52aa2668b0a9a8569b64f49b0895374291d174beaf5fed3fca842c1b42`。
- 原生启动清除 HG/QIDU 覆盖环境，只使用临时 HOME 中旧版默认路径，观察到书架及「已连接书库」，原 JSON 字节不变、无需 1420 开发服务器。截图：`/private/var/folders/ty/lylqjp495yz68yv3l69vn5n00000gn/T/opencode/qidu-rankings-native-bs6c6d13/startup.png`。仅关闭自己的验收进程、删除自己的临时 HOME。
- 验证边界：本轮排行榜没有真实远端请求或原生交互点击验收；解析/签名链路采用本地 HTTP，界面采用 mock IPC。原生截图只证明启动和旧书库读取，不能替代真实排行榜端到端验收。未测试真实 EPUB/MOBI 导入；相关工作仍在总计划中。
