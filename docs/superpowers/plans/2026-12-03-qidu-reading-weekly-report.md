# 栖读 Tauri 阅读统计计时器与书架「阅读周报」 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:executing-plans` and `superpowers:test-driven-development` to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在 `new-ui` 的 Tauri 桌面端完整对齐现有工作区的阅读/朗读计时统计与书架「阅读周报」（本周/上周切换、周一至周日本地日历、前台 5 分钟阅读活动窗口、后台实际朗读播放优先去重、跨午夜拆分、休眠/时钟跳变防补记、移出书架保留书名快照、备份导出恢复与落盘失败容错）。

**Architecture:** 在根 crate 新增 `src/reading_stats.rs`（`ReadingTracker`、`ReadingStats`、`WeeklyReport`、`format_duration`），在 `src/library.rs` 持久化 `reading_stats` 字段，并在 `src/read_aloud.rs` 的通用 `drive_chunks` 路径记录真实音频输出边界（排除等待合成与暂停时段）；在 `desktop/src-tauri/src/reading_stats_bridge.rs` 以 `Condvar` 按需唤醒的 1 秒后台采样线程推进计时（避免 macOS WebView 后台节流丢失后台朗读时长），通过局部 JSON 更新与 `restore_epoch` 容错刷盘；前端在 `LocalReader.tsx` / `app.tsx` 接入前台焦点、正文就绪与真实人工滚动信号，并在书架工具栏提供 `WeeklyReportDialog`。

**Tech Stack:** Rust (`chrono` with `serde`, `serde_json`, `tempfile`), Tauri 2 IPC, React 19, TypeScript, Radix Dialog, Playwright, Node `node:test`.

**Spec:** [栖读 Tauri 界面迁移设计](../specs/2026-12-01-qidu-tauri-reader-design.md) · [总迁移计划](2026-12-01-qidu-tauri-migration.md)

## Global Constraints

- 所有代码与计划文档提交并推送到 `qidu/new-ui`，不修改 `origin` 或 `main`，不触碰 `/Users/portz/soft/hongguo-reader-demo` 原工作区。
- 正常启动继续沿用 `library::data_root()`；所有单测与原生启动探针一律使用隔离临时目录，禁止修改用户在用书库，测试中禁止外放声音。
- 周一至周日按本地日历计算；默认打开「本周」，可切换「上周」；整周无记录显示「暂无记录」，非零不足一分钟显示「不到 1 分钟」。
- 阅读仅在正文已成功展示、窗口在前台且有正文活动（首次/切章就绪或人工滚动/翻页）时开启 5 分钟窗口；失焦、离开阅读页或正文不可用立即结束窗口，重新聚焦后须再次操作正文才恢复计时；程序化恢复位置、查找跳转、朗读跟读滚动不得续期阅读窗口。
- 朗读仅累计实际音频输出播放时段（合成等待与暂停不计朗读），后台失焦播放仍计入朗读；同一时段同时满足阅读与朗读时归入朗读。
- 单调时钟度量时长、本地日期归档，跨午夜二分查找拆分；采样间隔超过 3 秒或单调时钟与墙钟偏差超过 1 秒时丢弃未知间隔并清空阅读窗口。
- `library.json` 写回失败时不得丢失内存中的待落盘累计增量；备份恢复仅在成功后清空旧内存增量与重置追踪器，旧备份无 `reading_stats` 字段时按空记录读取。

---

### Task 1: 根 crate `reading_stats`、`Library` 持久化与 `ReadAloud` 播放边界 (`src/`)

**Files:**
- Create: `src/reading_stats.rs`
- Modify: `Cargo.toml`
- Modify: `Cargo.lock`
- Modify: `src/lib.rs`
- Modify: `src/library.rs`
- Modify: `src/read_aloud.rs`
- Modify: `tests/local_tools.rs` (create if absent in worktree)

**Interfaces:**
- Produces:
  - `hongguo_reader_demo::reading_stats::{Sample, BookKey, ActivitySignal, ReadingTracker, ReadingDelta, TimeTotals, DayTotals, BookTotals, WeeklyReport, ReadingStats, format_duration}`
  - `Library::add_reading_delta(&mut self, delta: ReadingDelta)`
  - `Library::weekly_report(&self, date: chrono::NaiveDate) -> WeeklyReport`
  - `ReadAloud::start(&mut self, text: &str, anchor: usize, voice: Voice) -> Option<u64>`
  - `ReadAloud::playback_snapshot(&self) -> (Vec<(Sample, u64, bool)>, Sample, Option<u64>)`

- [x] **Step 1: 添加 `chrono` 依赖并编写失败单测（RED）**
  - 在 `Cargo.toml` 添加 `chrono = { version = "0.4", features = ["serde"] }`。
  - 在 `src/reading_stats.rs`、`src/read_aloud.rs` 与 `tests/local_tools.rs` 编写单测：
    - `weekly_reading_expires_and_human_activity_restarts`（5 分钟到期停止、再次人工活动恢复、`ReaderContext(None)` 立即停止）
    - `weekly_listening_has_priority_and_counts_in_background`（朗读优先于阅读、失焦后台朗读继续累计、停播后仍在 5 分钟阅读窗口内则切回阅读累计）
    - `weekly_local_day_boundaries_do_not_use_fixed_days`（周日午夜跨周一拆分到前后两周、夏令时 23 小时日按真实本地日期边界拆分）
    - `weekly_gap_drops_interval_and_reading_window`（超过 3 秒中断或 1 小时墙钟跳变不补记未知时长并清空阅读窗口）
    - `weekly_duration_labels_cover_zero_subminute_and_minute`（`0`、`1`、`59_999`、`60_000`、`3_600_000`、`3_900_000` 格式化断言）
    - `weekly_report_aggregates_by_book_across_dates`、`weekly_report_survives_reopen_backup_and_book_removal`、`weekly_report_is_empty_for_legacy_backup`
    - `weekly_playback_records_only_active_session_output_edges` 与 `headless_backend_playback_snapshot_excludes_pause_and_voice_retry_synthesis`（验证等待合成、暂停、切换音色重合成不计播放，仅真实 sink 播放期间记录活跃会话播放边沿）
- [x] **Step 2: 运行单测确认失败（Verify RED）**
  - Run: `rtk cargo test --locked weekly_`
- [x] **Step 3: 最小实现（GREEN）**
  - 完成 `src/reading_stats.rs` 并在 `src/lib.rs` 导出 `pub mod reading_stats;`。
  - 在 `src/library.rs` 为 `Library` 增加 `#[serde(default, skip_serializing_if = "ReadingStats::is_empty")] reading_stats: ReadingStats`、`add_reading_delta` 与 `weekly_report`。
  - 在 `src/read_aloud.rs` 接入 `PlaybackLog`，使 `drive_chunks` 与 `stop()` 精确记录当前会话的真实音频输出起止边沿，公开 `playback_snapshot(&self)` 并让 `start` 返回 `Option<u64>`。
- [x] **Step 4: 验证根项目全部测试通过（Verify GREEN）**
  - Run: `rtk cargo test --locked`

### Task 2: Tauri 阅读统计桥接、后台防节流采样、容错落盘与生命周期联动 (`desktop/src-tauri`)

**Files:**
- Create: `desktop/src-tauri/src/reading_stats_bridge.rs`
- Modify: `desktop/src-tauri/Cargo.toml`
- Modify: `desktop/src-tauri/Cargo.lock`
- Modify: `desktop/src-tauri/src/local_reader.rs`
- Modify: `desktop/src-tauri/src/read_aloud_bridge.rs`
- Modify: `desktop/src-tauri/src/shelf_tools.rs`
- Modify: `desktop/src-tauri/src/main.rs`

**Interfaces:**
- Consumes: `ReadingTracker`, `ReadingStats`, `WeeklyReport`, `format_duration`, `ReadAloud::playback_snapshot`
- Produces Tauri commands:
  - `observe_reader_activity(request: ObserveReaderRequest) -> Result<(), String>`
  - `reading_stats_flush() -> Result<(), String>`
  - `reading_weekly_report(previous_week: Option<bool>) -> Result<WeeklyReportPayload, String>`

- [x] **Step 1: 编写失败的 Tauri Rust 单测（RED）**
  - 验证前台打开章节开启 5 分钟窗口、失焦立即终止阅读窗口、仅重新聚焦或程序化滚动（`human_scroll = false`）不恢复阅读计时、真实滚动（`human_scroll = true`）恢复计时、切章就绪重新开启计时窗口（`weekly_programmatic_scroll_and_refocus_do_not_activate`）。
  - 验证朗读会话绑定：启动朗读绑定 `(session_id, BookKey)`，后台失焦朗读继续累计 `listening_ms`，迟到的旧会话结束边沿不会终止新书朗读计时（`weekly_stale_playback_end_cannot_stop_new_book`）。
  - 验证局部 JSON 落盘与容错：写回 `library.json` 时保留 `groups` 与未知顶层/设置字段；当 `library.json` 临时不可写导致落盘失败时，内存 `pending_deltas` 不丢失，`reading_weekly_report` 仍能看到累计结果，权限恢复后再次 flush 成功落盘且不重复累计。
  - 验证备份导出/恢复与删书：`export_library_backup` 先刷盘最新统计；`restore_library_backup` 失败时不重置追踪器或内存增量，成功时清空旧内存增量并展示备份中的周报（旧版无统计备份展示空周报）；`remove_shelf_book` 删除书籍后历史周报仍保留书名快照。
- [x] **Step 2: 运行 Tauri 单测确认失败（Verify RED）**
  - Run: `rtk cargo test --manifest-path desktop/src-tauri/Cargo.toml --locked weekly_`
- [x] **Step 3: 实现阅读统计会话、1 秒按需后台采样与桥接命令（GREEN）**
  - 实现 `ReadingStatsSession`（含 `Condvar` 按需唤醒的 1s 后台线程，闲置时零轮询，阅读或朗读活跃时每秒采样一次避免 WebView 后台节流，关窗/Drop 时优雅退出）。
  - 在 `read_aloud_bridge.rs`、`shelf_tools.rs`、`local_reader.rs`、`main.rs` 完成朗读绑定、删书/清理/导出备份/恢复备份钩子与 IPC 命令注册。
- [x] **Step 4: 验证 Tauri 单测全部通过（Verify GREEN）**
  - Run: `rtk cargo test --manifest-path desktop/src-tauri/Cargo.toml --locked`

### Task 3: 前端阅读信号接线与书架「阅读周报」弹窗 (`desktop/src`)

**Files:**
- Create: `desktop/src/WeeklyReportDialog.tsx`
- Modify: `desktop/src/local-library.ts`
- Modify: `desktop/src/LocalReader.tsx`
- Modify: `desktop/src/app.tsx`
- Modify: `desktop/src/styles.css`
- Modify: `desktop/tests/browser/persistence.test.mjs`

**Interfaces:**
- Consumes: `observe_reader_activity`, `reading_stats_flush`, `reading_weekly_report`
- Produces: `WeeklyReportDialog`, `LocalReader` `onHumanScroll` callback, `app.tsx` focus/visibility/scene/close activity sync

- [x] **Step 1: 编写失败的浏览器回归（RED）**
  - Playwright 浏览器回归覆盖：
    - 书架工具栏显示 `阅读周报` 按钮（空书架但已连接书库时同样可用），点击默认打开 `本周`，无记录显示日期区间、`总时长 0 分钟`、`阅读天数 0 天`、`阅读 0 分钟 · 朗读 0 分钟` 与 `暂无记录`，同时列出 `周一` 至 `周日` 七天明细；切换到 `上周` 展示上周日期区间、总时长、`不到 1 分钟` / 小时分钟文案与按时长降序的书籍快照列表（含已移出书架的历史书籍）；`Escape` 关闭弹窗并将焦点归还 `阅读周报` 按钮；
    - 阅读信号接线：前台打开章节发送 `observe_reader_activity({ visible: true, focused: true, human_scroll: false })`；初始锚点恢复滚动与朗读跟读自动滚动**不会**发送 `human_scroll: true`；窗口 `blur` 立即发送 `focused: false`，重新 `focus` 仅发送 `focused: true, human_scroll: false`；用户真实滚轮或 `PageDown` 滚动正文发送 `human_scroll: true`；切回 `收藏` 发送 `visible: false` 并触发 `reading_stats_flush`；关窗在销毁窗口前调用 `reading_stats_flush`；
    - 响应式与主题：验证 `480px`、`520px`、`1024px` 宽度下书架工具栏与 `阅读周报` 弹窗在纸面/夜间双主题零横向溢出。
- [x] **Step 2: 运行浏览器回归确认失败（Verify RED）**
  - Run: `rtk npm --prefix desktop run test:browser`
- [x] **Step 3: 实现前端信号接线、`WeeklyReportDialog` 与样式（GREEN）**
  - 在 `local-library.ts` 封装类型与 IPC 调用；
  - 在 `LocalReader.tsx` 精确区分程序化滚动与用户主动滚动（滚轮、触控、滚动条/指针拖拽、正文翻页键），以前沿触发 + 1s 节流通知 `onHumanScroll`；
  - 在 `WeeklyReportDialog.tsx`、`app.tsx` 与 `styles.css` 完成焦点/可见性同步、书架入口、周报弹窗及响应式样式。
- [x] **Step 4: 验证前端单测、浏览器回归与静态构建全部通过（Verify GREEN）**
  - Run: `rtk npm --prefix desktop test && rtk npm --prefix desktop run test:browser && rtk npm --prefix desktop run build`

### Task 4: 全量验证、独立原生构建探针与推送

**Files:**
- Modify: `desktop/README.md`
- Modify: `docs/superpowers/plans/2026-12-01-qidu-tauri-migration.md`
- Modify: `docs/superpowers/plans/2026-12-03-qidu-reading-weekly-report.md`

- [x] **Step 1: 构建原生无 bundle 预览并原子替换 `standalone/qidu-desktop-preview`**
  - Run: `rtk npm --prefix desktop run tauri build -- --debug --no-bundle`
  - 使用隔离临时 `HOME` 验证无 Vite（1420 端口空闲）独立启动渲染正常，正式 `library.json` SHA-256 不变。
- [-] **Step 2: 独立只读代码审查（用户明确指令取消后续审查及第 5/6 批剩余项，直接提交并推送）**
- [x] **Step 3: 全量回归复核后提交并推送到 `qidu/new-ui`**
