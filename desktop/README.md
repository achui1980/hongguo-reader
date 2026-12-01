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

打开「收藏」，可在收藏和阅读历史中查找已经导入的 TXT、EPUB 或 MOBI，并从副本记录的章节和位置继续阅读。目录、左右方向键和章末按钮可切章。未设置目录时显示空书架。预览当前只读；当次翻章、字号和主题变化不会写回副本。仍可通过原 egui 入口管理书库、导入新书和保存进度。
