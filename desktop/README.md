# 栖读桌面开发预览

从仓库根目录运行（需要 Rust、Node.js 22.12+ 及 [Tauri 2 系统依赖](https://v2.tauri.app/start/prerequisites/)）：

```sh
npm --prefix desktop ci
npm --prefix desktop run tauri dev
```

`npm --prefix desktop run build` 单独检查 TypeScript 并构建前端。

正常启动与旧版相同：自动读取 `HG_READER_DATA_DIR` 指定的目录，未指定时读取 `~/Library/Application Support/hongguo-reader-demo`，使用原有 `library.json`、`runtime.json`、身份、密钥及缓存。首次显示已有书架；打开「发现」即可使用旧版已配置好的红果书源。**不需要设置预览环境变量、复制书库或重新配置书源。** 请先关闭旧版或另一个新界面窗口，避免两个入口同时修改书库。

只有开发、自动化或并行验收需要独立测试目录时，才使用以下可选覆盖（目录必须已存在，不能指向在用目录）：

```sh
QIDU_PREVIEW_LIBRARY_DIR="/绝对路径/预览书库副本" npm --prefix desktop run tauri dev
```

测试副本需包含 `library.json`、`local-books/` 及所需的运行资源。如果副本的 `runtime.json` 含有签名脚本、证书、包装资源等绝对文件路径，需要将**所有引用的私有资源**复制到副本并相应调整路径，不能只复制 `keys/` 和 `signer/`。保持私有权限，不覆盖已有副本的进度，不把运行配置或密钥提交到 Git。这是开发隔离要求，不是正常用户的启动步骤。

打开「发现」可在「书城」「热搜」「小说搜索」之间切换：书城支持分类、完结筛选、热门/最新排序与分页；「全部」是旧版沿用的本地分类交错聚合，并非全站排行榜。热搜保留服务端分组、顺序及热度，支持刷新，点击关键词执行普通搜索。分页失败保留列表并重试原页；返回详情来源页、切换入口或返回发现时保留列表上下文及滚动位置。全部分类需要逐类请求，较慢时可选择具体分类。

搜索或书城中的小说可查看详情和目录、加入收藏并开始在线阅读；打开「收藏」，可在收藏和阅读历史中查看红果与已导入的 TXT、EPUB、MOBI，并从原有记录的章节和位置继续阅读。目录、左右方向键和章末按钮可切章。排行榜、封面、检查更新、预加载与离线下载等仍将在后续增量补齐。

阅读本地或红果在线书籍时点击顶部「书签」图标，可添加当前位置、跳转和删除书签；列表沿用旧书库的章节及 UTF-8 字节位置。同章节同锚点不重复，最多保留 200 条，超限移除最早一条。添加书签不改动阅读进度；红果书签根据当前已加载正文校验，不额外联网。旧书签章节失效时仍可删除。书签写入失败时保留操作，可关闭面板后使用底部「重试」，不要把未保存状态当作已保存。在线红果书籍的跨章搜索仍待迁移。

阅读章节时，点击顶部「查找」或按 `⌘/Ctrl+F` 打开正文查找：

- 「章内查找」支持本地与红果在线章节，按字面量、区分大小写匹配，去除查询首尾空白；`Enter` / `Shift+Enter` 或上下箭头按钮循环定位下一处 / 上一处。高亮不修改正文或书签锚点。
- 「跨章节」仅对本地书籍开放：点击「搜索」或按 `Enter`，搜索这本书已导入的本地正文，显示已扫描章数，按目录顺序最多列出 200 处。点击结果跳转；正文不再匹配时提示重新查找，不使用旧位置强行定位。不会联网拉取其他正文。
- 可取消正在进行的搜索；编辑查询、切换模式或关闭面板后忽略过期结果。失败后可重新搜索。`Esc` 关闭面板并清除高亮，阅读位置保留。

## 无需 npm 常驻的启动方式（macOS）

从仓库根目录构建内嵌前端资源的可执行文件，并复制到独立位置：

```sh
npm --prefix desktop run tauri build -- --debug --no-bundle
mkdir -p desktop/src-tauri/target/standalone
cp desktop/src-tauri/target/debug/qidu-desktop-preview desktop/src-tauri/target/standalone/qidu-desktop-preview
./desktop/src-tauri/target/standalone/qidu-desktop-preview
```

运行这份独立产物不需要 Node.js、Rust 或 Vite 服务；构建仍需开发工具。可直接打开 `standalone/qidu-desktop-preview`，自动读取旧版配置和书架。不要直接把 `target/debug/` 下的可执行文件当作稳定入口：后续 `tauri dev` 或普通 Cargo 构建可能将它替换成依赖端口 1420 的开发产物，导致脱离开发服务器时白屏。`standalone/` 下的副本只在手动更新时更换。

## 自动保存与兼容性

- 滚动、切章和离开阅读时保存进度；字号、行距、正文宽度、段落间距和夜间模式也会保存。状态栏显示保存状态，失败时保留待保存内容并提供「重试」。正常关闭窗口时暂时锁定操作并等待保存完成，保存失败则恢复操作、保持窗口打开。强制结束进程或系统异常不能保证最后一次保存完成。
- 正常启动写回旧版正在使用的数据目录，不做隐式复制或清空；显式指定测试覆盖时仅访问该测试目录，覆盖无效则报错，不偷偷回退到正式书库。
- 按字段修改 `library.json`，保留当前界面不认识的数据（如分组、AI 设置和阅读统计）。通过同目录临时文件原子替换，每次保存前在 `preview-backups/` 中轮换保留最近五份完整旧文件；这不是五个会话或五天的备份。
- 同一书库只允许一个新界面进程持有 `.qidu-preview.lock`。请勿同时用旧版 egui 或其他程序编辑该书库，旧版不识别此锁。锁文件在退出后可以保留，不代表仍有进程占用。
- 暂不支持在新界面中导入、管理书架或恢复备份；仍可通过原 egui 入口使用原有功能。整套迁移尚未完成。

## 验证

```sh
npm --prefix desktop test
npm --prefix desktop run test:browser
cargo test --manifest-path desktop/src-tauri/Cargo.toml --locked
```

浏览器测试需要本机 Google Chrome（可用 `PLAYWRIGHT_CHANNEL` 选择已安装的兼容通道），会启动并关闭随机端口的测试服务，不占用开发端口 1420。它验证真实 React 页面，但使用模拟 Tauri IPC；不能代替原生 WebView 的关闭、文件权限和真实 EPUB/MOBI 操作验收。
