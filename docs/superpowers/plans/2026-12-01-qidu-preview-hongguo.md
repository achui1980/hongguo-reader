# 红果主流程增量

**范围：** 按用户同意提前接通红果搜索、详情/目录、在线阅读、收藏与续读。第 2 批未完成的本地导入、书架管理、专注模式和备份恢复保留，不取消；书城、榜单、热搜、更新检查、预加载以及听书分别继续对齐。

**边界：** 复用 `WorkerHandle` 的现有签名、HTTP、解密和阅读缓存，不在前端重写协议；新增显式目录启动入口，绝不修改进程环境或回退正式目录。未连接 `QIDU_PREVIEW_LIBRARY_DIR` 时发现页显示配置说明。密钥、设备信息和 signer 状态只留在已验证的独立副本中，前端只收到公开书籍信息及用户请求的正文。

**文件责任与接口：**
- `src/worker.rs`：`WorkerHandle::start_in_directory(PathBuf)` 与阻塞事件接收；保留 egui 入口行为。
- `desktop/src-tauri/src/online_reader.rs`：串行 Worker 会话与超时、搜索分页 DTO、详情/目录、章节 DTO、校验已加载正文的进度写回、收藏局部事务。Tauri 命令 `online_search(query,offset,search_id)`、`online_book(book_id)`、`online_chapter(book_id,chapter_id)`、`online_pin(book_id,pinned)`、`save_online_position(book_id,position)`。
- `local_reader.rs`：复用副本路径/写入事务；书架显示两类来源，不改变本地读取契约。
- `desktop/src/HongguoDiscover.tsx` 与 `online-library.ts`：搜索、加载更多、详情/目录、收藏、开始/继续阅读；前台请求代次忽略迟到响应；显示错误与重试，不显示伪造结果。
- `app.tsx`、`local-library.ts`：章节/位置按来源路由，共用现有正文、目录、排版和章内查找。在线跨章全文查找与书签本批不伪装已接通。
- Rust 通道测试覆盖真实事件桥；Chrome 模拟 IPC 验证交互；联网验收单独记录，不以 mock 测试证明红果服务器可用。

- [x] Worker 目录隔离及阻塞事件接口 RED/GREEN。
- [x] Rust 红果桥与副本收藏/进度事务 RED/GREEN：分页、错误、无副本、章节 ID/UTF-8 校验、保留未知字段、重开恢复。
- [x] 前端搜索至续读 RED/GREEN；补充无配置、无结果、错误重试、过期响应与窄窗回归。
- [x] 尝试隔离目录下的实际红果请求，记录外部运行资源和联网限制，不触碰正式书库。
- [x] 完整回归、独立审查、原生构建及 standalone 更新，文档记录。
- [x] 提交并推送 `qidu/new-ui`，核对远端（功能提交 `04e7b73`）。

## 验证记录

- 独立复审确认前轮 9 项问题已修复，无 Critical / Important 遗留；另有轻微显示问题待后续优化：收藏操作成功后，详情按钮可能在异步书架刷新完成前短暂显示旧状态，刷新失败时也可能保留旧显示，不影响已保存的收藏数据。

- 临时目录复制 `runtime.json`、`identity.json`、`keys/`、`signer/`（权限 `700/600`）后运行 ignored 验收测试 `live_preview_searches_loads_reads_pins_and_resumes_in_copied_root` 通过：真实红果搜索「修仙」、打开详情与目录、解密章节正文、收藏、保存进度并重新打开书架与章节恢复，验证前后正式 `library.json` SHA256 完全一致，测试后删除临时目录。
- 独立代码审查修复并补齐失败/通过回归：`OnlineSession` 拆分 Worker 锁与已加载书籍/章节缓存（避免查看其他书籍详情或并发慢搜索阻塞/破坏在线进度写回与关窗刷新）、已移除章节续读自动回退首章、无效目录不提前创建 `reader-cache.sqlite`、无变化更新不轮换备份且保留嵌套未知字段、`LocalReader` 直接携带 `chapter.origin` 写回进度、书架刷新不覆盖防抖中的主题/排版设置、切回「发现」保留搜索与详情上下文。
- 回归与构建：根项目 `cargo test --locked` 193 通过、11 忽略；`desktop/src-tauri` 19 通过、1 忽略；前端单测 9 通过、Chrome 浏览器回归 8 通过；`tauri build -- --debug --no-bundle` 通过并更新独立启动文件（SHA256 `25f52a5c3917cd3bee25cb8387227f82d7230d7f67317c7c1915b53e7e3a2be6`），脱离 Vite 原生窗口渲染暖色纸张示例页且正式 `library.json` 校验值不变。原生窗口内红果交互仍待人工验收。
