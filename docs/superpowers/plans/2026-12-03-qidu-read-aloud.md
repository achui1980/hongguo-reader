# 栖读 Tauri 听书控制、定时停止与跟读 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:executing-plans` and `superpowers:test-driven-development` to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在 `new-ui` 的 Tauri 阅读页对齐现有 egui 应用的听书控制（6 种音色选择与持久化、当前段落/选区起播、暂停/继续/停止、15 分钟/30 分钟/本章结束定时停止、朗读句段高亮与跟读滚动及防误触自动翻章），不改变启动目录与旧版 `library.json` 存储格式。

**Architecture:** 复用根 crate `src/read_aloud.rs` 的分段、Edge TTS 合成（含 `NoAudioReceived` 重试与运行时 CLI 查找）和播放状态机，补齐工作区基线中的 `SleepTimer` 与可注入的无声测试通道；在 `desktop/src-tauri/src/read_aloud_bridge.rs` 中将朗读会话绑定到当前 `(book_id, chapter_id)`，并在切章、删书、清理未收藏或恢复备份时自动停止；React 阅读页通过顶部听书栏与 `LocalReader` 的非侵入式句段高亮层实现跟读滚动。

**Tech Stack:** Rust (`rodio`, `serde`, `tempfile`), Tauri 2 IPC, React 19, TypeScript, Playwright, Node `node:test`.

**Spec:** [栖读 Tauri 界面迁移设计](../specs/2026-12-01-qidu-tauri-reader-design.md) · [总迁移计划](2026-12-01-qidu-tauri-migration.md)

## Global Constraints

- 所有代码与计划文档提交并推送到 `qidu/new-ui`，不修改 `origin` 或 `main`，不触碰 `/Users/portz/soft/hongguo-reader-demo` 原工作区。
- 正常启动继续沿用 `library::data_root()`，测试和原生探针一律使用隔离临时目录，禁止修改用户在用书库，测试中禁止通过物理扬声器外放声音。
- `save_reading_settings` 对 `read_aloud_voice` 与 `read_aloud_follow` 采用局部 JSON 更新，保留 `settings.ai`、`reading_stats` 等未知字段。

---

### Task 1: 根 crate `src/read_aloud.rs` 公开接口、睡眠定时与可测音频抽象

**Files:**
- Modify: `src/read_aloud.rs`

- [x] **Step 1: 编写失败单测（RED）**
  - 在 `src/read_aloud.rs` 增加 `sleep_timer_tests`（15 分钟到期在暂停态也会停止并清零定时、关闭定时保持播放、本章结束等待自然播完后清零）以及无扬声器驱动单测（验证 `ReadAloud` 从指定 UTF-8 锚点所在段落起播、推进 `active_range`、暂停/继续、中途切换音色重读当前小段、停止与错误上报）。
- [x] **Step 2: 运行单测确认失败（Verify RED）**
  - Run: `rtk cargo test --locked read_aloud`
- [x] **Step 3: 最小实现（GREEN）**
  - 公开 `Voice::ALL`、`Voice::label`、`Voice::provider_id`、`Voice::id`（snake_case 标识）、`SleepTimer`（`Off | Minutes15 | Minutes30 | ChapterEnd`）、`Status`（`Idle | Loading | Playing | Paused`）与 `ReadAloud`。
  - 抽出内部音频输出抽象（默认 `Rodio` 实现，无声测试可注入），保持现有 `ReadAloud::start(&mut self, text, anchor, voice)` 签名兼容 egui 入口。
- [x] **Step 4: 验证根项目全部测试通过（Verify GREEN）**
  - Run: `rtk cargo test --locked`

### Task 2: Tauri 听书桥接与偏好持久化 (`desktop/src-tauri`)

**Files:**
- Create: `desktop/src-tauri/src/read_aloud_bridge.rs`
- Modify: `desktop/src-tauri/src/local_reader.rs`
- Modify: `desktop/src-tauri/src/online_reader.rs`
- Modify: `desktop/src-tauri/src/shelf_tools.rs`
- Modify: `desktop/src-tauri/src/main.rs`

- [x] **Step 1: 编写失败的 Tauri Rust 单测（RED）**
  - 验证 `read_aloud_voice` / `read_aloud_follow` 持久化与重开恢复、非法音色拒绝且不改写 `library.json`、未知字段保留。
  - 验证本地章节与已加载红果章节的听书起播（段落锚点对齐）、暂停/继续、切换音色、定时停止、切到其他章节自动停止、删书/清理未收藏/恢复备份自动停止、空白正文或未加载章节报错。
- [x] **Step 2: 运行 Tauri 单测确认失败（Verify RED）**
  - Run: `rtk cargo test --manifest-path desktop/src-tauri/Cargo.toml --locked`
- [x] **Step 3: 实现桥接命令与生命周期清理（GREEN）**
  - 注册 `read_aloud_options`、`read_aloud_state`、`read_aloud_start`、`read_aloud_toggle_pause`、`read_aloud_set_voice`、`read_aloud_set_sleep_timer`、`read_aloud_stop`。
  - 在 `local_reader.rs`、`online_reader.rs`、`shelf_tools.rs` 关联切章/删书/清理/恢复备份的自动停止钩子。
- [x] **Step 4: 验证 Tauri 单测全部通过（Verify GREEN）**
  - Run: `rtk cargo test --manifest-path desktop/src-tauri/Cargo.toml --locked`

### Task 3: 前端听书控制栏、句段高亮、跟读滚动与防误触翻章 (`desktop/src`)

**Files:**
- Create: `desktop/src/ReaderAloud.tsx`
- Modify: `desktop/src/reading-position.ts`
- Modify: `desktop/src/local-library.ts`
- Modify: `desktop/src/LocalReader.tsx`
- Modify: `desktop/src/app.tsx`
- Modify: `desktop/src/styles.css`
- Modify: `desktop/tests/reading-position.test.ts`
- Modify: `desktop/tests/browser/persistence.test.mjs`

- [x] **Step 1: 编写失败的前端单测与浏览器回归（RED）**
  - Node 单测：验证选区/视口段落 UTF-8 锚点计算与跟读视口偏移判定。
  - Playwright 浏览器回归：
    - 从视口当前段落或选中文本起播、显示正在朗读高亮层、跟读自动滚动到屏外句段；
    - 跟读滚动触底时**不会**误触发 `触底自动下一章`；取消勾选 `跟读滚动` 后不再强制拉回视口，且偏好与音色写回 `save_reading_settings`；
    - 暂停/继续、切换音色立即通知后端、15 分钟/本章结束定时显示与关闭、合成失败错误展示；
    - 切换章节、离开阅读场景或关窗时立即停止朗读；专注模式与 520px 窄窗无横向溢出且不遮挡按钮。
- [x] **Step 2: 运行测试确认失败（Verify RED）**
  - Run: `rtk npm --prefix desktop test && rtk npm --prefix desktop run test:browser`
- [x] **Step 3: 实现前端组件与样式（GREEN）**
  - 完成 `ReaderAloud.tsx`、`LocalReader.tsx` 句段高亮层与跟读滚动、`app.tsx` 状态同步与生命周期停止、`styles.css` 浅色/夜间主题与窄窗样式。
- [x] **Step 4: 验证前端单测、浏览器回归与静态构建全部通过（Verify GREEN）**
  - Run: `rtk npm --prefix desktop test && rtk npm --prefix desktop run test:browser && rtk npm --prefix desktop run build`

### Task 4: 全量验证、独立构建探针、代码审查与推送

**Files:**
- Modify: `desktop/README.md`
- Modify: `docs/superpowers/plans/2026-12-01-qidu-tauri-migration.md`
- Modify: `docs/superpowers/plans/2026-12-03-qidu-read-aloud.md`

- [x] **Step 1: 构建原生无 bundle 预览并替换 `standalone/qidu-desktop-preview`**
  - Run: `rtk npm --prefix desktop run tauri build -- --debug --no-bundle`
  - 使用隔离临时 `HOME` 验证无 Vite（1420 端口空闲）独立启动渲染正常，正式 `library.json` SHA-256 不变。
- [x] **Step 2: 发起独立只读代码审查并修复全部发现项**
- [x] **Step 3: 全量回归复核后提交并推送到 `qidu/new-ui`**

## 验证与交付记录

- 功能提交：`3d3d96e` (`feat: add read-aloud controls, sleep timer and follow-along scroll`)
- 根项目 Rust 单测：`206 passed, 11 ignored`（新增 `SleepTimer` 暂停态到期清零/关闭保持播放/本章结束自然停播，以及注入无声测试后端的分段起播、暂停继续、音色重读、停止与合成错误传递单测）
- Tauri 桌面端 Rust 单测：`48 passed, 3 ignored`（覆盖 `read_aloud_voice` / `read_aloud_follow` 持久化与未知字段保留、本地与已加载红果章节起播、待决起播被停止或新起播抢占隔离、防抖设置不覆盖运行中音色、`positive_id` SQLite 目录行防护、切章清理空闲报错、删书/清理未收藏/恢复备份自动停止）
- Node 前端单测：`12 passed`（新增 `followScrollDelta` 与 `selectionStartUtf8` 多字节/跨段尾选区单测）
- Playwright 浏览器回归：`29 passed`（覆盖视口段落与选区起播、非侵入式句段高亮、跟读自动滚回视口、跟读期间抑制触底自动翻章、取消跟读与音色切换持久化、睡眠定时与错误展示、待决起播禁用控制及停止/重启抢占安全、切章/切场景/关窗自动停播、专注模式及 480px–591px 窄窗工具栏不溢出）
- 独立原生启动探针：`desktop/src-tauri/target/standalone/qidu-desktop-preview`（SHA-256 `f29dbd875efb0674a7c1a115ec597aa0bf6a286d2fb463f51ace375781ffbbde`），清除 `HG_*` 与 `QIDU_PREVIEW_LIBRARY_DIR` 并在隔离 `HOME` 下无 Vite（1420 端口空闲）启动，正常渲染暖纸色书架与连接状态，正式 `library.json` SHA-256 未变。
- 独立代码审查（`ses_dc60148b9ffeQgJApf22SBp2FM`）：三轮复核全部修复通过（0 Critical / 0 Important / 0 Minor）。
- 验收边界说明：自动化测试通过无声后端与模拟 IPC 验证，不触发物理扬声器外放；真实扬声器合成播放与下一增量的正文/MP3 批量下载导出仍保留在总计划人工验收项中。
