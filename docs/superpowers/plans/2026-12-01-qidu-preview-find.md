# Tauri 正文查找增量

**范围：** 执行已批准的第 2 批本地查找；仅 `new-ui`，不改旧入口、正式书库和数据格式。

**行为依据：** 原工作区 `app_tools.rs::refresh_chapter_find/find_in_chapter` 与 `app_book_find.rs`。查询去除首尾空白，区分大小写、按字面量非重叠匹配；章内循环定位，跨章节按目录顺序搜索本地正文，返回最多 200 条及已扫描章数，取消和更换查询不得显示过期结果。跳转后验证正文仍匹配，否则报错要求重新查找。

**实现边界：** 独立 Rust `find.rs` 复用已连接副本的本地解析缓存，后台搜索与取消代次；独立 React 查找区域，章内前/后匹配、跨章结果/取消/重试；纯函数计算 UTF-8 匹配位置。正文 DOM 保持原样，当前命中用非交互独立矩形高亮，测量真实 Range；切章先保存旧进度，加载后验证并定位。关闭查找保留阅读位置、清除结果/高亮。

- [x] Rust RED/GREEN：字面量、Unicode 字节位置、顺序、摘要、上限、取消、真实 TXT 副本、不写书库和错误路径。
- [x] 前端 RED/GREEN：字面量非重叠匹配、UTF-8 偏移、循环索引与空查询。
- [x] 浏览器 RED/GREEN：快捷键、章内/跨章、无匹配、失败重试、过期结果、取消、键盘和窄窗；高亮不改变正文与书签位置。
- [x] 完整回归、原生构建并更新 standalone；README 和迁移记录。
- [x] 独立审查修正问题。
- [x] 提交并推送 `qidu/new-ui`，核对远端。

## 验证记录

- 功能提交 `5ff3618ff27653eb807954ee95f6731cc8450d7c` 已推送 `qidu/new-ui`，`git ls-remote` 确认远端一致。
- 根 Rust 测试 189 通过、11 忽略；Tauri Rust 测试 16 通过；前端单测 9 通过；Chrome 浏览器回归 7 通过。`cargo fmt --check`、`git diff --check` 通过。
- 浏览器使用模拟 IPC 验证交互；Rust 使用真实 TXT 副本验证后台搜索、字节偏移和不改写书库。覆盖中文/emoji、过期查询、取消、200 条上限、正文变化、同章/跨章跳转、关闭/重新打开、手动切章不重放旧命中、阅读进度恢复和窄窗。
- 独立审查发现仅标题重排时高亮偏移及跳转后 Escape 焦点问题；均先增加失败回归再修复，复审无剩余阻塞问题。高亮随文章/窗口尺寸重新测量，弹层优先处理 Escape，不误关底层查找。
- `npm --prefix desktop run tauri build -- --debug --no-bundle` 通过；已更新 gitignored `desktop/src-tauri/target/standalone/qidu-desktop-preview`，SHA256 为 `ecd12272f8423c8c9657b02a9a3a39a15fb87ddd2275550d271f597f3e30732f`。1420 端口无开发服务时，原生窗口显示工具栏和示例正文；仅结束本次检查进程。
- 原生启动截图：`/private/var/folders/ty/lylqjp495yz68yv3l69vn5n00000gn/T/opencode/qidu-find-ready-wvwheqiq/startup.png`。原生 WebView 内的查找交互及真实 EPUB/MOBI 尚未人工验收；不以 Chrome 模拟 IPC 回归代替原生交互证明。
