# 栖读第 2 批收尾：导入、书架管理、书源管理与备份恢复 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans and superpowers:test-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在不改动正常旧版数据目录启动与兼容性的前提下，补齐第 2 批收尾项：本地 TXT/EPUB/MOBI 文件与链接导入（预览、编辑书名、去重合并、落盘失败回滚新副本）、书架管理（排序持久化、分组增删改与移动、收藏开关、单本移除与清理未收藏确认）、红果书源管理（配置链接读取与显示名保存）以及书库备份导出与恢复确认。

**Architecture:** 在 `desktop/src-tauri/src/shelf_tools.rs` 通过 `PreviewStore` 的局部 JSON 事务承载分组、移除、收藏、书源名称、导入登记与备份恢复，完整保留未知字段（如 `reading_stats`、`read_chapters`、`settings.ai`）并在落盘前通过 `Library` 校验；本地导入草稿保存在进程内会话并通过 `local_books::prepare_book` / `commit_book` 处理 TXT/EPUB/MOBI，若书库保存失败则清理本次新写入的 `local-books` 原文副本但保留既有副本。前端将书架管理与导入/书源/备份弹窗拆分为独立受控组件，操作前刷新 `SaveQueue` 并在失败时保留重试能力。

**Tech Stack:** Rust (`PreviewStore`, `local_books`, `source_config`, `serde_json`), Tauri 2 IPC, React 19, TypeScript, Radix Dialog/Popover, Node `node:test`, Playwright.

**Spec:** `docs/superpowers/specs/2026-12-01-qidu-tauri-reader-design.md`

## 任务清单

- [x] **Task 1: Rust 后端导入、分组、书架移除、书源名称与备份恢复 (`desktop/src-tauri/src/shelf_tools.rs`、`local_reader.rs`、`preview_store.rs`、`main.rs`)**
  - 先写失败单测覆盖：
    1. TXT / EPUB / MOBI 本地文件与本地 HTTP 链接导入预览、自定义书名确认、重复导入固定收藏但不覆盖既有书名/进度/分组、以及 `library.json` 保存失败时自动回滚新写入的 `local-books` 原文但保留既有原文。
    2. 分组校验（1–40 字符、无控制字符、禁止保留词 `所有分组`/`未分组`、重名拒绝）、新建/重命名（联动更新书籍 `group`）/删除（联动清空书籍 `group`）与移动分组，及从磁盘读取时清理指向已删除分组的悬空 `group`。
    3. 书架 `shelf_sort`（0/1/2）持久化、本地/在线书架收藏切换、单本移除与清理未收藏记录（保留已收藏项与未知字段）。
    4. 红果书源配置读取（本地 HTTP `v1/hongguo` 校验）与显示名（1–80 字符）保存及书架返回 `hongguo_name`。
    5. 备份导出（`{"format":"qidu-library","version":1,"library":...}` 含完整未知字段）与恢复（兼容封装格式及裸旧版 `library.json`、归一化校验、轮换 `preview-backups`、拒绝损坏或符号链接路径且原文件不变）。
  - 实现最小 Rust 代码并通过测试。

- [x] **Task 2: 前端书架管理、导入/书源/备份弹窗与 Playwright 回归 (`desktop/src/ShelfTools.tsx`、`app.tsx`、`local-library.ts`、`styles.css`、`persistence.test.mjs`)**
  - 先写失败的 Playwright 浏览器回归测试覆盖：
    1. 书架排序（最近阅读 / 书名排序 / 作者排序）切换与持久化、分组筛选（所有分组 / 未分组 / 自定义分组）、新建/重命名/删除分组确认及单书移动分组。
    2. 书架收藏开关、单本「移除…」确认弹窗（取消保留、确认移除；若删除当前正在阅读的书籍则清理阅读请求避免残留）、以及「清理未收藏记录…」确认弹窗。
    3. 「导入书籍…」弹窗（选择文件 / 链接读取预览、修改书名、确认导入自动打开阅读、保存失败错误提示与重试）。
    4. 「书源管理…」弹窗（配置链接读取、修改显示名保存并反映在书架与发现页标签）与「备份与恢复…」弹窗（默认备份路径展示、导出备份、恢复确认及恢复后刷新书架与排版设置）。
    5. `520px` 窄窗下书架工具栏与各弹窗无横向溢出。
  - 实现前端组件与样式并通过全部单测、浏览器回归与生产构建。

- [x] **Task 3: 原生 TXT / EPUB / MOBI 验证、独立审查与提交推送**
  - 运行根项目与 Tauri 全部测试、前端单测、浏览器回归、`tauri build -- --debug --no-bundle`。
  - 发起独立 `general` 子代理审查本轮全部变更，修复所有 Critical / Important / Minor 问题。
  - 原子更新 `desktop/src-tauri/target/standalone/qidu-desktop-preview`，在无 Vite 端口 1420 的隔离临时 `HOME` 中包含真实 TXT、EPUB、MOBI 书库样本完成原生启动渲染验证并核对原文件字节不变。
  - 更新计划核对记录与 `desktop/README.md`，提交并推送到 `qidu/new-ui`。

## 验证记录

- 根项目 Rust：`cargo test --locked` 201 通过、11 忽略。
- Tauri Rust：`cargo test --manifest-path desktop/src-tauri/Cargo.toml --locked` 46 通过、3 忽略（覆盖 TXT/EPUB/MOBI 导入预览与自定义标题确认、重复合并、落盘失败回滚新副本、分组校验与悬空分组清理、书源 v1 校验与自定义名保留、备份导出旧版兼容与路径保护、裸旧版备份恢复归一化、并发在线请求 `state_epoch` 防复活）。
- 前端单测：`npm --prefix desktop test` 10 通过。
- Playwright 浏览器回归：`npm --prefix desktop run test:browser` 28 通过（覆盖排序持久化、超长分组 520px 无溢出、收藏开关失败回滚与弹窗 `saves.retry()` 恢复、书源改名联动发现页、删除与清理未收藏确认、导入中途关闭取消防泄漏、备份恢复清空旧阅读态并恢复主题设置）。
- 独立原生启动：已原子更新 `desktop/src-tauri/target/standalone/qidu-desktop-preview`（SHA-256 `503978fede8e770256a9c3c855df7017928da7e6a26752c32415a42d5d3fdbe7`），在无端口 1420、隔离临时 `HOME` 下包含 TXT、EPUB、MOBI 三种真实本地书籍与分组的书库样本正常渲染，原 `library.json` 字节不变。
