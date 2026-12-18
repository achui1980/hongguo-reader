# 栖读 Tauri 单章/整本正文离线下载与听书 MP3 导出 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:executing-plans` and `superpowers:test-driven-development` to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在 `new-ui` 的 Tauri 阅读页对齐现有 egui 应用的 4 项下载/导出能力（单章正文离线下载、单章听书 MP3 导出、整本正文离线下载、整本听书 MP3 导出），完整支持进度展示、任务取消、已完成章节断点续传、文件防覆盖/防路径越界与书库变更生命周期联动。

**Architecture:** 复用并公开根 crate `src/book_download.rs`、`src/read_aloud.rs` 的 `Mp3Export` 与 `src/worker.rs` 的空闲 `DownloadChapter` 通道（含 SQLite `busy_timeout` 与可注入的无声/无网络合成测试桩）；在 `desktop/src-tauri/src/downloads_bridge.rs` 中提供单飞后台任务管理（`DownloadSession`）及路径安全校验；前端在阅读顶栏新增 `下载` 菜单（`Popover`）、MP3 路径/音色配置弹窗（`Dialog`）与跨场景非阻塞任务进度条（`.download-task-bar`），允许用户在长耗时下载/导出期间继续阅读、切章与取消。

**Tech Stack:** Rust (`rusqlite`, `sha2`, `tempfile`), Tauri 2 IPC, React 19, TypeScript, Radix Popover & Dialog, Playwright, Node `node:test`.

**Spec:** [栖读 Tauri 界面迁移设计](../specs/2026-12-01-qidu-tauri-reader-design.md) · [总迁移计划](2026-12-01-qidu-tauri-migration.md)

## Global Constraints

- 所有代码与计划文档提交并推送到 `qidu/new-ui`，不修改 `origin` 或 `main`，不触碰 `/Users/portz/soft/hongguo-reader-demo` 原工作区。
- 正常启动继续沿用 `library::data_root()`，所有单测与原生启动探针一律使用隔离临时目录，禁止修改用户在用书库，测试中禁止外放音频或发起真实公网 TTS 请求。
- 离线下载写回 `library.json` 时采用局部 JSON 更新并校验 `state_epoch`，保留未知字段且不复活并发删除的书籍；MP3 导出拒绝覆盖已有文件/符号链接或写入书库保护目录。

---

### Task 1: 根 crate 下载、缓存并发与 MP3 导出测试接缝公开 (`src/`)

**Files:**
- Modify: `src/lib.rs`
- Modify: `src/reader_cache.rs`
- Modify: `src/worker.rs`
- Modify: `src/read_aloud.rs`
- Modify: `src/book_download.rs`

- [x] **Step 1: 编写失败单测（RED）**
  - 在 `src/book_download.rs` 与 `src/read_aloud.rs` 增加单测：
    - `save_offline_chapter_persists_catalog_and_body_across_cache_clear`：验证单章离线保存写入 `offline_v1`，拒绝空白正文，且执行 `clear()` 后目录与正文仍可离线读取；
    - `mp3_export_reports_chunk_progress_creates_parent_dir_and_cleans_up_on_cancel`：通过可注入合成器验证 `Mp3Export::start_with` 分段进度、自动创建父目录、拒绝悬空符号链接/已存在目标文件，以及取消时不残留目标文件；
    - `book_download_job_supports_injected_synthesizer_and_worker_downloads_channel`：验证 `WorkerHandle::from_channels_with_downloads` + `Job::start_with_synthesizer` 的整本正文与整本 MP3 任务进度、取消保留已完成章节与断点恢复。
- [x] **Step 2: 运行单测确认失败（Verify RED）**
  - Run: `rtk cargo test --locked book_download`
- [x] **Step 3: 最小实现（GREEN）**
  - `src/reader_cache.rs`：`ReaderCache::open` 设置 `db.busy_timeout(Duration::from_secs(5))` 防止后台下载线程与阅读线程并发访问 `reader-cache.sqlite` 时触发瞬时 `SQLITE_BUSY`。
  - `src/worker.rs`：公开 `DownloadChapter`、`WorkerHandle::downloads_sender(&self)` 与 `WorkerHandle::from_channels_with_downloads`。
  - `src/read_aloud.rs`：公开 `ExportEvent`、`Mp3Export`、`Mp3Synthesizer` 类型别名与 `Mp3Export::start_with` / `export_mp3_with`；`write_mp3` 使用 `symlink_metadata().is_ok()` 检查目标冲突并自动 `create_dir_all(parent)`。
  - `src/book_download.rs` & `src/lib.rs`：公开 `pub mod book_download`（`ChapterSource`、`BookDownload`、`Destination`、`Event`、`Job`、`Job::start_with_synthesizer`、`save_offline_chapter`）。
- [x] **Step 4: 验证根项目全部测试通过（Verify GREEN）**
  - Run: `rtk cargo test --locked`

### Task 2: Tauri 下载/导出桥接、安全路径校验与生命周期清理 (`desktop/src-tauri`)

**Files:**
- Create: `desktop/src-tauri/src/downloads_bridge.rs`
- Modify: `desktop/src-tauri/src/find.rs`
- Modify: `desktop/src-tauri/src/local_reader.rs`
- Modify: `desktop/src-tauri/src/online_reader.rs`
- Modify: `desktop/src-tauri/src/shelf_tools.rs`
- Modify: `desktop/src-tauri/src/main.rs`

- [x] **Step 1: 编写失败的 Tauri Rust 单测（RED）**
  - 验证单章正文离线下载：仅允许红果已加载非空章节，写入 `offline_v1` 并局部更新 `library.json`（保留未知字段），`clear_online_cache` 后仍可读；本地书或未加载章节拒绝写入。
  - 验证单章 MP3 导出：支持本地书与红果书、自动补齐 `.mp3` 后缀、拒绝已有文件/符号链接与书库数据目录内保护路径、上报 `{done}/{total} 段` 进度、支持中途取消且不残留目标文件。
  - 验证整本正文离线下载与整本 MP3 导出：单飞互斥（运行中拒绝启动第二个批量/导出任务，包括 `cancelling` 收尾期间）、取消后保留已完成章节、再次以相同目录和音色启动跳过已完成章节（断点续传）、切换音色生成独立目录。
  - 验证删书、清理未收藏记录、恢复备份时自动取消关联下载任务，且 `state_epoch` 防止被删书籍在下载准备阶段复活。
- [x] **Step 2: 运行 Tauri 单测确认失败（Verify RED）**
  - Run: `rtk cargo test --manifest-path desktop/src-tauri/Cargo.toml --locked`
- [x] **Step 3: 实现桥接命令与安全守卫（GREEN）**
  - 注册 `download_task_state`、`download_offline_chapter`、`start_chapter_audio_export`、`start_book_text_download`、`start_book_audio_export`、`download_task_cancel`、`download_task_dismiss`、`download_task_shutdown`、`pick_audio_export_file`、`pick_audio_export_folder`。
  - 在 `online_reader.rs`、`shelf_tools.rs` 关联删书/清理未收藏/恢复备份时的下载取消钩子。
- [x] **Step 4: 验证 Tauri 单测全部通过（Verify GREEN）**
  - Run: `rtk cargo test --manifest-path desktop/src-tauri/Cargo.toml --locked`

### Task 3: 前端下载菜单、MP3 配置弹窗与跨场景任务进度栏 (`desktop/src`)

**Files:**
- Create: `desktop/src/ReaderDownloads.tsx`
- Create: `desktop/src/download-path.ts`
- Create: `desktop/tests/download-path.test.ts`
- Modify: `desktop/src/local-library.ts`
- Modify: `desktop/src/app.tsx`
- Modify: `desktop/src/styles.css`
- Modify: `desktop/tests/browser/persistence.test.mjs`

- [x] **Step 1: 编写失败的浏览器回归（RED）**
  - Playwright 浏览器回归覆盖：
    - 本地书：`下载` 菜单中 `本地正文已可离线阅读` 与 `下载整本正文` 处于禁用态；`导出本章听书 MP3`（默认路径 `栖读 - 第一章 起点.mp3` + 当前偏好音色）与 `导出整本听书 MP3` 可正常配置、启动、展示分段/分章进度、取消与完成提示；
    - 红果在线书：`下载本章正文` 保存离线正文并展示完成提示（切章自动清理提示）；`下载整本正文` 非阻塞运行，期间用户可继续切章或切到 `收藏` 场景查看进度、点击 `取消任务`（显示 `任务已取消，已完成的章节已保留。` 与断点续传说明），重新点击 `下载整本正文` 从断点继续完成；
    - 并发互斥：任务运行或 `正在取消…` 期间，菜单内其余批量/MP3 导出按钮禁用；关窗时自动取消进行中的后台任务；
    - 布局与窄窗：顶栏紧凑断点提升至 `660px`（与 egui 保持一致并留足跨平台字体余量），验证 `480px`、`520px`、`660px`、`661px`、`1024px` 宽度下工具栏与展开任务进度栏零横向溢出，专注模式与 `Escape` 分层及焦点恢复行为正确。
- [x] **Step 2: 运行浏览器测试确认失败（Verify RED）**
  - Run: `rtk npm --prefix desktop run test:browser`
- [x] **Step 3: 实现前端组件与样式（GREEN）**
  - 完成 `ReaderDownloads.tsx`（`DownloadMenuPopover`、`Mp3ExportDialog`、`DownloadTaskBar`）、`app.tsx` 轮询与生命周期联动、`styles.css` 响应式样式。
- [x] **Step 4: 验证前端单测、浏览器回归与静态构建全部通过（Verify GREEN）**
  - Run: `rtk npm --prefix desktop test && rtk npm --prefix desktop run test:browser && rtk npm --prefix desktop run build`

### Task 4: 全量验证、独立构建探针、代码审查与推送

**Files:**
- Modify: `desktop/README.md`
- Modify: `docs/superpowers/plans/2026-12-01-qidu-tauri-migration.md`
- Modify: `docs/superpowers/plans/2026-12-03-qidu-downloads.md`

- [x] **Step 1: 构建原生无 bundle 预览并替换 `standalone/qidu-desktop-preview`**
  - Run: `rtk npm --prefix desktop run tauri build -- --debug --no-bundle`
  - 使用隔离临时 `HOME` 验证无 Vite（1420 端口空闲）独立启动渲染正常，正式 `library.json` SHA-256 不变。
- [x] **Step 2: 发起独立只读代码审查并修复全部发现项**
- [x] **Step 3: 全量回归复核后提交并推送到 `qidu/new-ui`**

## 验证与交付记录

- 功能提交：`7f20a53` (`feat: add chapter/book offline text download and MP3 audio export`)
- 根项目 Rust 单测：`210 passed, 11 ignored`（新增 `save_offline_chapter` 跨 `clear()` 保活、`Mp3Export::start_with` 分段进度/自动建父目录/符号链接与已有文件拒绝/取消清理临时文件、`Job::start_with_synthesizer` + `WorkerHandle::from_channels_with_downloads` 整本下载取消与断点续传，以及整本 MP3 导出拒绝符号链接子目录单测）
- Tauri 桌面端 Rust 单测：`53 passed, 3 ignored`（覆盖单章离线正文先写 `offline_v1` 再局部更新 `library.json` 保留未知字段且 SQLite 失败不污染 `library.json`、单章 MP3 导出分段进度与取消无残留、整本正文与整本 MP3 单飞互斥/取消保留已完成章节/断点续传/音色独立目录、先期路径祖先投影不产生越界空目录、删书/清理未收藏/恢复备份自动取消与 `state_epoch` 防书籍复活、关窗有界收尾清理 `NamedTempFile`）
- Node 前端单测：`13 passed`（新增 `suggestedChapterMp3Path` 非法字符净化与跨平台路径分隔符单测）
- Playwright 浏览器回归：`30 passed`（覆盖本地书离线正文禁用态、单章与整本 MP3 配置/回车提交/`htmlFor` 无障碍标签/分段与分章进度/取消收尾禁用/断点续传、红果单章离线保存与切章提示隔离、整本正文慢启动单飞防重与旧横幅关闭竞态隔离、跨场景进度栏、480px–1024px 零横向溢出、专注模式与 `Escape` 焦点恢复、关窗 `download_task_shutdown` 顺序）
- 独立原生启动探针：`desktop/src-tauri/target/standalone/qidu-desktop-preview`（SHA-256 `971a50b5df280ee7a57c6444db345833fe26f2b65a7f70e544c6aa5a560500f4`），清除 `HG_*` 与 `QIDU_PREVIEW_LIBRARY_DIR` 并在隔离 `HOME` 下无 Vite（1420 端口空闲）启动，正常建立预览书库锁并保持窗口存活，正式 `library.json` SHA-256（`b26085397fec1aa67caf04194e85ef7e670a1f8cd37916ea1376204b0b45d990`）未变。
- 独立代码审查（`ses_dc5051b1cffehtM5CN32X6ddCZ`）：首轮提出的 2 项 Important 与 2 项 Minor 均以 TDD 补齐回归并修复，二次复审 0 Critical / 0 Important / 0 Minor（Ready to merge: Yes）。
- 验收边界说明：自动化测试通过无声合成桩与模拟 IPC 验证，不发起公网 TTS 请求或外放声音；原生窗口内真实 Edge TTS 音频导出与批量下载仍保留在总计划人工验收项中。
