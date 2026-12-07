# 栖读阅读周报 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在书架展示本周和上周的阅读及朗读时长，重启和备份还原后可继续查看。

**Architecture:** 计时器根据前台正文活动与音频播放边界生成每日增量，`Library` 合并并持久化。周报是聚合数据的只读视图。可注入单调时钟和本地日期转换，独立验证跨日、休眠和重叠时段。

**Tech Stack:** Rust 2024、egui、serde、现有 Rodio 播放器；使用直接依赖 `chrono = "0.4"` 的本地日历，提交依赖改动时包含 `Cargo.lock`。

**Spec:** [栖读 · 阅读周报](../specs/2026-11-30-qidu-reading-weekly-report-design.md)

## Global Constraints

- 周一至周日按本地日历计算；默认本周，可切换上周。非零不足一分钟显示「不到 1 分钟」，空周显示「暂无记录」。
- 正文可用、前台且有正文活动时开启 5 分钟阅读窗口；失焦、离开阅读页或正文不可用时结束，重新聚焦后需操作正文才恢复。
- 只累计实际播放；同一段时间至多归入一项，重叠归朗读。后台播放仍累计。
- 单调时钟度量时长，本地日期归档；跨午夜拆分。休眠、事件循环长时间中断或时钟跳变不补记未知时间。
- 聚合键为「本地日期 × 书籍 ID」，记录阅读/朗读毫秒及书名快照；移出书架保留历史。沿用现有版本 1 存档和备份；旧数据默认空，保存失败保留内存统计。

## Review Focus

1. 正文程序化跟随滚动或仅重新聚焦不会续期 → Task 3 `weekly_programmatic_scroll_and_refocus_do_not_activate`。
2. 迟到的旧会话停止事件不能停止新书的朗读计时 → Task 3 `weekly_stale_playback_end_cannot_stop_new_book`。
3. 休眠或手调时钟后没有可证实的阅读时段 → Task 2 `weekly_gap_drops_interval_and_reading_window`。
4. 本地夏令时导致日长不是 24 小时，或周日跨到周一 → Task 2 `weekly_local_day_boundaries_do_not_use_fixed_days`。
5. 备份导入失败不截断当前阅读统计；成功不把旧时段写到新档案 → Task 3 `weekly_restore_changes_tracker_only_on_success`。

## 文件职责

- `src/reading_stats.rs`：聚合条目、周汇总、日历和纯计时器；`src/lib.rs` 注册模块。
- `src/library.rs`：读写聚合条目，并通过现有存档与备份保存；`tests/local_tools.rs` 验证兼容性。
- `src/read_aloud.rs`：报告音频实际播放的边界；`src/app_reading_stats.rs`：归并应用信号、检查会话身份并结算。
- `src/app.rs`、`src/app_view.rs`、`src/app_tools.rs`：提供书籍、正文、窗口、保存及备份信号；`src/app_tests.rs` 验证接线。
- `src/app_reading_report.rs`：书架周报视图及显示格式。

---

### Task 1：持久化每日记录并汇总一周

**Files:** Create `src/reading_stats.rs`; modify `Cargo.toml`, `Cargo.lock`, `src/lib.rs`, `src/library.rs`; test `tests/local_tools.rs`.

**Produces:** `ReadingDelta { date: chrono::NaiveDate, book_id: String, title: String, reading_ms: u64, listening_ms: u64 }`; `Library::add_reading_delta(&mut self, delta: ReadingDelta)`; `Library::weekly_report(&self, date: NaiveDate) -> WeeklyReport`. `WeeklyReport { start: NaiveDate, days: [DayTotals; 7], active_days: usize, totals: TimeTotals, books: Vec<BookTotals> }`; `DayTotals { date: NaiveDate, totals: TimeTotals }`; `TimeTotals { reading_ms: u64, listening_ms: u64 }` with `total_ms(&self) -> u64`; `BookTotals { book_id: String, title: String, totals: TimeTotals }`.

- [ ] 给 `Cargo.toml` 添加 `chrono` 依赖及 `serde` feature，以便测试和存档共用 `NaiveDate`。
- [ ] 写 `weekly_report_aggregates_by_book_across_dates`：周一 A 阅读 `1_000`、B 阅读 `500`，周日 A 朗读 `2_000`，下周一 A 阅读 `9_000`。断言本周 `start == 周一`、`days.len() == 7`、`active_days == 2`、`(reading_ms, listening_ms, total_ms()) == (1_500, 2_000, 3_500)`、书籍顺序 `[A, B]`、A 只出现一次。
- [ ] 写 `weekly_report_survives_reopen_backup_and_book_removal` 和 `weekly_report_is_empty_for_legacy_backup`：移除 A 后分别通过 `Library::open` 及备份还原确认 A 仍显示快照，新增 `1_000` 后累计继续增长；导入缺少统计字段的有效版本 1 备份后断言 `total_ms() == 0` 且 `books.is_empty()`。
- [ ] RED：`rtk cargo test --test local_tools weekly_report`，预期新接口不存在。
- [ ] 在 `Library` 添加 `#[serde(default)]` 统计记录；同日同书合并毫秒及非空最新书名；周起始用日历的 weekday 计算，七日逐日求和，书籍按总时长降序再按 ID 排序，书名用该周最新非空快照。使用饱和加法保护合法导入中的大数。保留现有备份大小校验和错误行为。
- [ ] GREEN：`rtk cargo test --test local_tools weekly_report`，预期 3 项通过。

### Task 2：按可控时间结算并分配时段

**Files:** Modify `src/reading_stats.rs` with inline unit tests.

**Consumes:** `ReadingDelta`. **Produces:** `Sample { mono: std::time::Instant, utc: chrono::DateTime<chrono::Utc> }` with `Sample::now() -> Self`; `BookKey { id: String, title: String }`; `ActivitySignal::{ReaderContext(Option<BookKey>), ReaderActivity, Playback(Option<BookKey>)}`; `ReadingTracker::advance(&mut self, at: Sample, signal: Option<ActivitySignal>, date_at: impl Fn(DateTime<Utc>) -> NaiveDate) -> Vec<ReadingDelta>`. `ReaderContext(None)` 代表失焦、离开正文或正文不可用；`Some` 只设上下文，不激活；同书新章节由接线显式发出活动。

- [ ] 写 `weekly_reading_expires_and_human_activity_restarts`：活动后每秒采样 301 次，累计恰 `300_000`；再发活动并采样 1 秒，新增 `1_000`；发 `ReaderContext(None)` 后后续增量为空。写 `weekly_listening_has_priority_and_counts_in_background`：前台仅阅读、重叠、后台朗读、全停各 1 秒，断言累计为 `(1_000, 2_000)`；增加播放结束后、仍在有效阅读窗口的 1 秒，断言仅阅读增加。
- [ ] 写 `weekly_local_day_boundaries_do_not_use_fixed_days`：假日历用 UTC `+02:00`，周日 `23:59:59.500` 至周一 `00:00:00.500` 各 `500ms`，并确认分别汇入前后两周；另一用例在当地日内改变偏移，下一午夜距前一午夜 `23h`，断言按当地日期分段而非按 `24h`。
- [ ] 写 `weekly_gap_drops_interval_and_reading_window`：连续采样 1 秒先记 `1_000`，分别模拟 `60s` 无采样和单调走 `1s` 但 UTC 跳 `3600s`，断言都无增量且阅读需新活动。后台朗读可从恢复后的新可信样本继续，但不补记间隔。
- [ ] RED：`rtk cargo test --lib weekly_`，预期计时接口缺失。
- [ ] 实现 `advance`：先按旧状态结算至事件，再应用新状态；阅读截到活动后 `300s`，播放优先。超过 `3s` 未采样或 UTC 与单调增量相差超过 `1s`，丢弃该间隔并清阅读窗口；日期在可信间隔两端不同时，二分查找本地日期变化点，再按比例拆分单调毫秒，保留分段总量。非递增单调样本不回退已结算边界；仅统计确认的间隔，保留连续采样的亚毫秒余量。生产转换为 `utc.with_timezone(&chrono::Local).date_naive()`。
- [ ] GREEN：`rtk cargo test --lib weekly_`，预期 4 项通过。

### Task 3：接入正文交互、音频事件和存档生命周期

**Files:** Create `src/app_reading_stats.rs`; modify `src/app.rs`, `src/app_view.rs`, `src/app_tools.rs`, `src/read_aloud.rs`; test `src/app_tests.rs` and inline playback tests.

**Consumes:** `ReadingTracker::advance`, `Library::add_reading_delta`. **Produces:** `PlaybackEdge { session: u64, at: Sample, playing: bool }`, `ReadAloud::drain_playback_edges(&mut self) -> Vec<PlaybackEdge>`; `ReaderApp::flush_reading_stats(&mut self, at: Sample)`; `ReaderApp::observe_reader_body(&mut self, at: Sample, visible: bool, focused: bool, user_scrolled: bool)`. 朗读启动时绑定唯一会话身份及当时 `BookKey`，停播或替换会话先结算旧书。后台定时用 `request_repaint_after`，播放边界也唤醒 egui。

- [ ] 写 `weekly_audio_edges_exclude_pause_synthesis_and_drain`：对播放器状态转换输入等待合成 → 有实际音频 → 暂停 → 恢复 → 队列耗尽 → 下一段合成，断言仅两对开始/结束事件，连续相同状态不重复发事件。
- [ ] 写 `weekly_programmatic_scroll_and_refocus_do_not_activate`：正文首次就绪后测得 `1_000ms`；失焦、复焦和程序化滚动后增量为零；一次真实正文滚动后新增 `1_000ms`。同一书切章加载期间为零，正文新就绪后重新开启窗口。
- [ ] 写 `weekly_stale_playback_end_cannot_stop_new_book`：A 启停后 B 开始，把 A 的迟到结束事件送入接线，断言次秒 B 仍新增 `1_000ms`，A 无新增。写 `weekly_restore_changes_tracker_only_on_success`：无效备份后旧档案仍继续累计；有效备份后保留其中统计，未活动的旧正文时段不补记。
- [ ] RED：`rtk cargo test --lib weekly_`，预期新增音频和应用接线接口缺失。
- [ ] 在 Rodio 输出路径检测真正进入播放、有无队列、暂停/恢复、停止、重试、耗尽以及错误退出；只有状态改变时用 `Sample::now()` 记录。停止操作立即结束当前会话计时，仍可能到达的旧事件按会话身份过滤。以输出事件唤醒界面；状态采样前先按时间顺序结算已收到的有效边界，对早于已结算时间的事件不回填。
- [ ] 在 `app_reading_stats.rs` 绑定书籍、章节身份与 `ReadingTracker`。从正文布局成功和 viewport 焦点取得状态；正文第一帧或切章就绪激活，滚动只接受正文中的用户滚轮/拖动/键盘翻页引起的位移。搜索跳转、滚动恢复和跟随朗读不激活；保留失焦前正文的身份避免复焦当新章。正文不可用、切换页面/书籍或停播时先结算旧状态。正文或朗读会话存续时每 `250ms` 请求采样；后台仍可接收播放事件，未知间隔走 Task 2 的丢弃规则。
- [ ] `flush_reading_stats` 先处理播放边界、再推进至当前样本；有增量时合并并设 `dirty`。在现有 `save_local` 前结算，关闭经 `Drop` 强制保存，备份导出前结算。导入成功后丢弃旧边界、清阅读窗口，但保留当前正文身份以等待新操作；若仍有音频实际播放，从导入完成时刻重新开始记录该会话。失败不替换档案或清追踪器。保存失败沿现有错误路径保留 `dirty`。
- [ ] GREEN：`rtk cargo test --lib weekly_`，预期 Task 2 和本任务的全部时段测试通过。用支持朗读的平台跑一分钟：确认合成不增加朗读、暂停不增加朗读、切到后台实际播放持续累计；记录实际验证的平台。

### Task 4：书架周报视图

**Files:** Create `src/app_reading_report.rs`; modify `src/app.rs`, `src/app_view.rs`; test the report module and existing egui test harness.

**Consumes:** `Library::weekly_report`, `WeeklyReport`, `TimeTotals::total_ms`, `ReaderApp::flush_reading_stats`. **Produces:** `format_duration(ms: u64) -> String`; `ReaderApp::reading_report_view(&mut self, ctx: &egui::Context, today: NaiveDate)`; report open flag and current/previous week selection owned by `ReaderApp`.

- [ ] 写 `weekly_duration_labels_cover_zero_subminute_and_minute`：`(0, 1, 59_999, 60_000, 3_900_000)` 依次显示「0 分钟」「不到 1 分钟」「不到 1 分钟」「1 分钟」「1 小时 5 分钟」。写 `weekly_report_view_switches_week_and_shows_empty_state`：注入周一及只在上周的记录，本周默认显示自身日期区间及「暂无记录」；选择上周后显示上周日期和书名、总时长和分类统计，七天仍全部可见。
- [ ] RED：`rtk cargo test --lib weekly_`，预期新增视图和格式化接口缺失。
- [ ] 在书架的工具区放「阅读周报」入口，打开时结算并选中本周。egui 窗口显示「本周」「上周」切换和实际日期范围，然后呈现总时长、阅读天数、阅读/朗读、周一至周日及按时长排序的书籍。空周用「暂无记录」；滚动区域容纳长书单。上周用日历减七日选取日期，系统日期由应用入口传入。
- [ ] GREEN：`rtk cargo test --lib weekly_`，预期所有周报单元测试通过。
- [ ] 回归：`rtk cargo test --all-targets`、`rtk git diff --check`、对新增和改动的 Rust 文件做格式检查。人工在书架切换周报、阅读并切章、朗读和暂停、重启后再次打开，以及备份导出后还原；核对日期、统计和快照。记录未覆盖的平台或场景。

每项通过验证后可单独审阅；只有收到提交指令时才按任务分别提交。
