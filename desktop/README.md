# 栖读桌面开发预览

从仓库根目录运行（需要 Rust、Node.js 22.12+ 及 [Tauri 2 系统依赖](https://v2.tauri.app/start/prerequisites/)）：

```sh
npm --prefix desktop ci
npm --prefix desktop run tauri dev
```

`npm --prefix desktop run build` 单独检查 TypeScript 并构建前端。

预览从内置示例章节启动。要试用已有的本地书籍，请把书库的 `library.json` 和 `local-books/` **复制**到一个独立目录（不要用正式书库目录），再从仓库根目录运行：

```sh
QIDU_PREVIEW_LIBRARY_DIR="/绝对路径/预览书库副本" npm --prefix desktop run tauri dev
```

打开「收藏」，可在收藏和阅读历史中查找已经导入的 TXT、EPUB 或 MOBI，并从副本记录的章节和位置继续阅读。目录、左右方向键和章末按钮可切章。

## 自动保存与数据隔离

- 连接副本后，滚动、切章和离开阅读时保存进度；字号、行距、正文宽度、段落间距和夜间模式也会保存。状态栏显示保存状态，失败时保留待保存内容并提供「重试」。正常关闭窗口时暂时锁定操作并等待保存完成，保存失败则恢复操作、保持窗口打开。强制结束进程或系统异常不能保证最后一次保存完成。
- 仅写入 `QIDU_PREVIEW_LIBRARY_DIR` 指定的独立副本；拒绝默认正式书库目录以及 `HG_READER_DATA_DIR` 指定的目录。未配置副本时书架为空，外观设置仅当前会话生效，不写正式书库。
- 按字段修改副本的 `library.json`，保留预览不认识的数据（如分组、AI 设置和阅读统计）。通过同目录临时文件原子替换，每次保存前在 `preview-backups/` 中轮换保留最近五份完整旧文件；这不是五个会话或五天的备份。
- 同一副本只允许一个预览进程持有 `.qidu-preview.lock`。请勿同时用旧版 egui 或其他程序编辑该副本，旧版不识别此锁。锁文件在退出后可以保留，不代表仍有进程占用。
- 暂不支持在预览中导入、管理书架或恢复备份；仍可通过原 egui 入口使用原有功能。整套迁移尚未完成，不要把预览副本当作唯一书库。

## 验证

```sh
npm --prefix desktop test
npm --prefix desktop run test:browser
cargo test --manifest-path desktop/src-tauri/Cargo.toml --locked
```

浏览器测试需要本机 Google Chrome（可用 `PLAYWRIGHT_CHANNEL` 选择已安装的兼容通道），会启动并关闭随机端口的测试服务，不占用开发端口 1420。它验证真实 React 页面，但使用模拟 Tauri IPC；不能代替原生 WebView 的关闭、文件权限和真实 EPUB/MOBI 操作验收。
