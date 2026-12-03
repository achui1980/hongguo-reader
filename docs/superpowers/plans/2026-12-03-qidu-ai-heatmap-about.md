# 栖读 Tauri AI 模型设置、章节张力热力图与「关于栖读」 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:executing-plans` and `superpowers:test-driven-development` to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在 `new-ui` 的 Tauri 桌面端完整对齐现有工作区的「系统设置 → AI 模型」（OpenAI 兼容接口草稿校验、不发送正文的连接测试、`0600` 权限独立落盘 `ai-settings.json`）、「章节热力图」（已读章节标记与章末推进自动标已读、仅本地/缓存正文按需串行分析、SQLite `ai-chapter-scores.sqlite` 评分缓存、取消/撤回已读/换模型隔离、同名章节按 `chapter_id` 精确跳转）以及「关于栖读」弹层。

**Architecture:** 在根 crate 新增并导出 `src/ai_model.rs`（`AiConfig`、`ModelProfile`、`AiClient`、`AiError`、`parse_score`、`RUBRIC_VERSION`）与 `src/chapter_heatmap.rs`（`CachedBodies`、`ScoreScope`、`ScoreKey`、`ScoreCache`），并在 `src/library.rs` 增加顶层 `read_chapters`（`BTreeMap<String, BTreeSet<String>>`）及 `chapter_is_read` / `set_chapter_read`；在 `desktop/src-tauri/src/heatmap_bridge.rs` 建立单任务串行 `HeatmapSession` 与 AI 设置/已读状态 IPC，联动 `preview_store.rs`（保护 `ai-settings.json` 与 `ai-chapter-scores.sqlite`，规范化恢复备份中的 `read_chapters`）和 `shelf_tools.rs`（删书/清理/恢复备份取消或重置热力图会话）；前端在 `desktop/src/ReaderAuxDialogs.tsx`、`LocalReader.tsx`、`app.tsx`、`local-library.ts`、`styles.css` 提供顶栏「更多」菜单（「章节热力图」「标记本章已读 / 撤销本章已读」「系统设置」「关于栖读」）、章末推进自动标记已读及完整交互无障碍与窄屏适配。

**Tech Stack:** Rust (`reqwest` blocking + `rustls-tls`, `rusqlite` bundled, `sha2`, `url`, `http`, `tempfile`, `serde_json`), Tauri 2 IPC, React 19, TypeScript, Radix Dialog & Popover, Playwright, Node `node:test`.

**Spec:** [栖读 Tauri 界面迁移设计](../specs/2026-12-01-qidu-tauri-reader-design.md) · [总迁移计划](2026-12-01-qidu-tauri-migration.md)

## Global Constraints

- 所有修改仅在 `/Users/portz/.local/share/opencode/worktree/bdf734/qidu-tauri-migration`（`new-ui → qidu/new-ui`）进行，绝不触碰 `/Users/portz/soft/hongguo-reader-demo`、`origin` 或 `main`。
- 所有单测与探针一律使用隔离临时目录，严禁触碰用户在用的 `~/Library/Application Support/hongguo-reader-demo/library.json`。
- `ai-settings.json` 单独保存在本机数据目录（Unix `0600` 权限原子写入），绝不写入 `library.json` 或备份导出；错误信息脱敏，绝不回显小说正文、响应原文或 API Key。
- `AiClient` 禁用 HTTP 重定向（`Policy::none()`），`api.minimax.cn` / `api.minimax.io` 自动启用 `reasoning_split: true`，空 `api_key` 不发送 `Authorization` 头；`probe()` 仅发送固定短句 `"天已亮。窗边有一杯温水。"`，绝不发送小说正文。
- 章节已读仅在满足「正文非空、无加载错误、存在下一章且视口已到底部（`scrollTop + clientHeight >= scrollHeight - 8`）」时由章末「下一章」按钮或「触底自动下一章」自动标记，或由阅读器菜单手动切换；目录跳转、热力图跳转、书签/查找跳转、`← / →` 切章及恢复进度均不自动标记已读。
- 热力图仅读取已读章节且本机已有正文（本地书读 `ParsedBook`，红果书只读 `reader-cache.sqlite` 中 `COALESCE(offline_v1, reading_v1)`，绝不联网拉取未缓存章节）；正文变化或模型/地址/rubric 变化使缓存失效，仅缓存淘汰但仍有同配置历史评分时回退显示 `latest` 评分；取消、切换书籍、修改已保存模型配置、删书/恢复备份或撤销章节已读时立即隔离并丢弃在途评分结果。

---

### Task 1: 根 crate `Library::read_chapters`、`ai_model` 与 `chapter_heatmap` (`src/`)

**Files:**
- Create: `src/ai_model.rs`
- Create: `src/chapter_heatmap.rs`
- Modify: `src/lib.rs`
- Modify: `src/library.rs`
- Modify: `tests/local_tools.rs`

**Interfaces:**
- `Library::chapter_is_read(&self, book_id: &str, item_id: &str) -> bool`
- `Library::set_chapter_read(&mut self, book_id: &str, item_id: &str, read: bool) -> bool`
- `Library::read_chapters_map(&self) -> &BTreeMap<String, BTreeSet<String>>`
- `ai_model::{AiConfig, ModelProfile, AiClient, AiError, RUBRIC_VERSION, parse_score}`
- `chapter_heatmap::{CachedBodies, ScoreScope, ScoreKey, ScoreCache}`

- [x] **Step 1: 在 `tests/local_tools.rs` 编写失败单测（RED）**
  - `heatmap_cache_tracks_text_and_profile`
  - `heatmap_model_rejects_non_integer_or_extra_fields_and_saves_0600`
  - `heatmap_read_flags_roundtrip`
- [x] **Step 2: 运行 `rtk cargo test --locked --test local_tools` 确认失败（Verify RED）**
- [x] **Step 3: 实现 `src/library.rs`、`src/ai_model.rs`、`src/chapter_heatmap.rs` 并在 `src/lib.rs` 导出（GREEN）**
- [x] **Step 4: 运行 `rtk cargo test --locked` 确认全部通过（Verify GREEN）**

---

### Task 2: Tauri `heatmap_bridge`、已读章节落盘与备份/书架生命周期联动 (`desktop/src-tauri`)

**Files:**
- Create: `desktop/src-tauri/src/heatmap_bridge.rs`
- Modify: `desktop/src-tauri/src/local_reader.rs`
- Modify: `desktop/src-tauri/src/online_reader.rs`
- Modify: `desktop/src-tauri/src/preview_store.rs`
- Modify: `desktop/src-tauri/src/shelf_tools.rs`
- Modify: `desktop/src-tauri/src/downloads_bridge.rs`
- Modify: `desktop/src-tauri/src/main.rs`

**Interfaces (IPC):**
- `ReaderChapter.is_read: bool`
- `set_chapter_read(book_id: String, chapter_id: String, read: bool) -> Result<bool, String>`
- `ai_settings_get() -> Result<AiSettingsPayload, String>`
- `ai_settings_save(config: AiConfigInput) -> Result<AiSettingsPayload, String>`
- `ai_settings_probe(config: AiConfigInput) -> Result<String, String>`
- `heatmap_state(book_id: String, origin: Option<String>) -> Result<HeatmapSnapshot, String>`
- `heatmap_start(book_id: String, origin: Option<String>) -> Result<HeatmapSnapshot, String>`
- `heatmap_cancel() -> Result<HeatmapSnapshot, String>`
- `heatmap_shutdown() -> Result<(), String>`

- [x] **Step 1: 在 `heatmap_bridge.rs` 与 `preview_store.rs` 编写失败单测（RED）**
  - 覆盖：`ai_settings` 校验、不落盘测试连接、`0600` 保存且不污染 `library.json`/备份；`preview_store` 禁止备份覆盖 `ai-settings.json` / `ai-chapter-scores.sqlite` 并校验规范化 `read_chapters`；`set_chapter_read` 局部更新 `library.json` 保留未知字段且 `ReaderChapter.is_read` 同步；本地书与红果缓存书热力图分析（优先离线正文、跳过未读、缺正文回退 `latest`、正文变更重算、超长标记 `too_long`、坏响应标记 `failed` 且预览刷新不抹除上次错误）；取消/切换模型/撤销已读/删书/恢复备份丢弃在途 HTTP 响应且不写入 `ScoreCache`。
- [x] **Step 2: 运行 `rtk cargo test --manifest-path desktop/src-tauri/Cargo.toml --locked` 确认失败（Verify RED）**
- [x] **Step 3: 实现 `heatmap_bridge.rs` 并接入 `local_reader`、`online_reader`、`preview_store`、`shelf_tools`、`downloads_bridge`、`main.rs`（GREEN）**
- [x] **Step 4: 运行 `rtk cargo test --manifest-path desktop/src-tauri/Cargo.toml --locked` 确认全部通过（Verify GREEN）**

---

### Task 3: 前端「更多」菜单、AI 模型设置、章节热力图、章末标已读与关于栖读 (`desktop/src` + Playwright)

**Files:**
- Create: `desktop/src/ReaderAuxDialogs.tsx`
- Modify: `desktop/src/local-library.ts`
- Modify: `desktop/src/LocalReader.tsx`
- Modify: `desktop/src/app.tsx`
- Modify: `desktop/src/styles.css`
- Modify: `desktop/tests/browser/persistence.test.mjs`

- [x] **Step 1: 在 `desktop/tests/browser/persistence.test.mjs` 编写失败浏览器回归测试（RED）**
  - 覆盖：
    1. 顶栏「更多 → 关于栖读」展示版本、隐私说明与快捷键，`Esc` 关闭并归还焦点。
    2. 未配置 AI 模型时打开「章节热力图」点击「设置 AI 模型」进入「系统设置 → AI 模型」，草稿未保存关闭不生效，「测试连接」显示 `"正在测试（不发送小说正文）…"` 与 `"连接测试通过"`，保存后更新热力图 `"发送到：<endpoint>"`。
    3. 阅读器章末「下一章」与触底自动下一章将刚读完的章节标为已读；目录跳转、`ArrowRight`、书签跳转、热力图跳转均不自动标已读；「标记本章已读 / 撤销本章已读」立即切换，撤销后立即隐藏热力图评分。
    4. 「章节热力图」显示全部章节顺序、5 档颜色与 `"张力 N/5"` 按钮、`"未读"` / `"待分析"` / `"缺正文"` / `"分析失败"` / `"正文过长，未分析"`、计数 `"完成 X · 跳过 Y · 失败 Z"`、运行中「取消」提示 `"已取消；已发送的请求无法撤回"`，以及同名章节按 `chapter_id` 精确跳转。
    5. `480px`、`520px`、`660px`、`661px`、`1024px` 纸色与夜间主题下 `.toolbar` 与各弹层零横向溢出，窗口关闭时调用 `heatmap_shutdown`。
- [x] **Step 2: 运行 `rtk npm --prefix desktop run test:browser` 确认新测试失败（Verify RED）**
- [x] **Step 3: 实现 `ReaderAuxDialogs.tsx`、`local-library.ts`、`LocalReader.tsx`、`app.tsx` 与 `styles.css`（GREEN）**
- [x] **Step 4: 运行 `rtk npm --prefix desktop test && rtk npm --prefix desktop run test:browser && rtk npm --prefix desktop run build` 确认全部通过（Verify GREEN）**
- [ ] **Step 5: 提交第 5.2 批代码与计划文档**
