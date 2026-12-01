# 栖读桌面开发预览

从仓库根目录运行（需要 Rust、Node.js 22.12+ 及 [Tauri 2 系统依赖](https://v2.tauri.app/start/prerequisites/)）：

```sh
npm --prefix desktop ci
npm --prefix desktop run tauri dev
```

`npm --prefix desktop run build` 单独检查 TypeScript 并构建前端。

预览从内置示例章节启动，支持在「发现」「收藏」「沉浸阅读」之间切换，以及日间／夜间切换。收藏页为空；本阶段没有书库读写。正式书库和 egui 应用仍由原有入口管理。
