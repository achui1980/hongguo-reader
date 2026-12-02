# 栖读 Tauri 界面迁移：预加载与离线缓存回退 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 对齐红果在线章节阅读的「预载下一章」开关、空闲后台预加载、离线缓存回退与书架「清除阅读缓存」操作，完成第 3 批最后一项功能闭环。

**Architecture:** 复用 `WorkerHandle::preload`（空闲单槽预载且不推进前台 generation）、`ReaderCache`（`reading_v1` 临时缓存与 `offline_v1` 永久下载层）和 `WorkerCommand::ClearCache`。`PreviewLibrary` 在在线章节读取成功后按最新 `settings.preload` 向同一 `OnlineWorker` 触发下一章预载；排版设置支持读写 `preload`（向后兼容缺省 `true`）；书架提供「清除阅读缓存」命令，只清空临时阅读缓存（内存与 `reading_v1`），保留 `library.json`、`offline_v1` 已下载章节及未知字段。

**Tech Stack:** Rust (`hongguo-reader-demo`、`tauri`、`serde_json`、`rusqlite`)、React 19、TypeScript、Playwright 浏览器回归。

**Spec:** `docs/superpowers/specs/2026-12-01-qidu-tauri-reader-design.md`

---

## Checklist

- [x] **Task 1: Rust 后端预载下一章、离线回退与清除阅读缓存（TDD RED → GREEN）**
  - 在 `desktop/src-tauri/src/local_reader.rs` 扩展 `ReadingPreferences`，支持可选布尔字段 `preload`（兼容仅传 5 项的旧调用，仅在显式提供时写回 `settings.preload`，保留 `settings.ai` 等未知字段）。
  - 在 `desktop/src-tauri/src/online_reader.rs`：
    - `online_chapter` 成功读取当前章后，若当前 `library.settings.preload` 为 `true` 且存在下一章，调用 `worker.preload_next(book_id, next_item_id)`（复用当前 `worker.generation`，不推进前台 generation、不阻塞当前章节返回）。
    - 新增 `clear_online_cache`（命令 `clear_online_cache`）：串行获取 `catalog_transaction` 与 `worker` 锁，发送 `WorkerCommand::ClearCache`（若 `disk` 句柄此前未打开则重试打开后再清理），重置 `worker.active_book_id = None` 以迫使后续目录/章节重新从缓存或远端读取，同时保留 `OnlineMemory` 中已渲染章节与目录快照以供待提交进度/书签校验（保留 `offline_v1` 已下载内容，下次打开自动从 `offline_v1` 回退读取；不修改 `library.json`，不轮换 `preview-backups`）。
  - 编写桌面端 Rust 单元测试（先写测试确认 RED，再实现至 GREEN）：
    1. `preload_setting_persists_and_triggers_idle_next_chapter_fetch`：`preload=true` 时读第 1 章自动空闲预载第 2 章，切到第 2 章命中预载不再重复请求后端；`preload=false` 时不触发预载；保存 `preload` 保留 `settings.ai` 等未知字段。
    2. `offline_fallback_and_clear_cache_preserve_downloaded_chapters_and_library`：断网后端下，`reading_v1` 与 `offline_v1` 均可离线打开目录和正文；执行 `clear_online_cache` 后，`reading_v1` 临时章节在断网下失效，而 `offline_v1` 已下载目录和正文仍可离线打开，且 `library.json` 字节完全不变、不产生 `preview-backups`。

- [x] **Task 2: 前端排版「预载下一章」开关与书架「清除阅读缓存」（TDD RED → GREEN）**
  - 在 `desktop/src/local-library.ts`、`desktop/src/online-library.ts`、`desktop/src/app.tsx`、`desktop/src/styles.css`：
    - `ReadingSettings` 增加 `preload: boolean`（默认 `true`），`saveSettings` 一并持久化 `preload`。
    - 阅读页「排版」弹层增加 `预载下一章` 复选框（对齐旧版文案），切换后防抖保存并在重开后保持。
    - 书架筛选栏增加 `清除阅读缓存` 按钮（对齐旧版文案与禁用态），点击先冲刷待写队列再调用 `clear_online_cache`，成功显示状态提示 `在线阅读缓存已清除。`，失败显示错误提示与 `重试清除缓存` 按钮。
  - 在 `desktop/tests/browser/persistence.test.mjs` 新增浏览器回归（先跑确认 RED，再实现至 GREEN）：
    - 验证排版弹层默认勾选 `预载下一章`、取消勾选后持久化写回 `preload: false` 并重开生效；
    - 验证书架 `清除阅读缓存` 失败告警与重试成功提示、窄窗 520px 不溢出、不丢失当前书架书籍与阅读进度。

- [x] **Task 3: 全量回归、独立代码审查、原生独立构建验收与提交推送**
  - 运行根 crate Rust 测试、桌面端 Rust 测试、Node 单元测试、Playwright 浏览器测试、TypeScript/Vite 构建及 `tauri build -- --debug --no-bundle`。
  - 派发只读 `general` 子代理执行代码审查，修复任何 Critical/Important 问题并补充对应回归测试。
  - 原子更新 `desktop/src-tauri/target/standalone/qidu-desktop-preview`，用隔离临时 `HOME` 启动无 Vite 原生窗口截图验证渲染正常且文件未被意外改写，随后仅终止探针进程并清理临时目录。
  - 更新 `docs/superpowers/plans/2026-12-01-qidu-tauri-migration.md`（勾选第 3 批「对齐预加载和离线缓存回退」）、本计划核对状态与 `desktop/README.md`，提交并推送到 `qidu/new-ui`。

## 验证与交付记录

- **测试结果**：根 crate `cargo test --locked` 201 通过 / 11 忽略；桌面端 `cargo test --manifest-path desktop/src-tauri/Cargo.toml --locked` 42 通过 / 3 忽略；前端 Node 单测 9 项通过；Playwright 浏览器回归 25 项通过；`npm --prefix desktop run tauri build -- --debug --no-bundle` 构建通过。
- **审查修复**：修复切章前未同步冲刷 350ms 防抖设置导致 `online_chapter` 读取旧 `preload` 的竞态、修复 `WorkerCommand::ClearCache` 在数据库句柄初始未打开或失败后无法在重试时重新打开并清理的问题，并补齐预载代际校验、零冗余 `LoadBook`、备份目录不轮换及前置失败写回联合重试回归。独立复审无剩余 Critical / Important / Minor。
- **原生独立产物**：已更新 `desktop/src-tauri/target/standalone/qidu-desktop-preview`（SHA-256 `cd8d1c9472d1e5c8e81ba31f0daa84c6180de0e74a5f41d1676ecc110b243e23`），隔离临时 `HOME` 无 Vite 启动显示「清除阅读缓存」与书架，原 `library.json` 字节不变。原生窗口内预载与清缓存点击交互仍由模拟 IPC 浏览器测试与真实 SQLite 单元测试覆盖。
