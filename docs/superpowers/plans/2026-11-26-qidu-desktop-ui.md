# 栖读桌面版 UI 重构 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在原生应用中实现 B「留白」阅读体验、统一导航和横版书卡。

**Architecture:** `ReaderApp` 继续处理导航、书架和异步事件；工具栏、书卡、搜索结果与目录浮层由 egui 界面层渲染。保留现有 worker 及持久化格式；每个任务可独立运行回归测试。

**Tech Stack:** Rust 2024、eframe/egui 0.37、现有 worker 和本地 JSON 书架。

**Spec:** [2026-11-26-qidu-desktop-ui-design.md](../specs/2026-11-26-qidu-desktop-ui-design.md)

## Global Constraints

- 以 [B「留白」原型](../../qidu-ui-prototype.html?variant=B) 为视觉基准；“卡片里的模拟数据不作为功能验收依据”。
- “系统窗口按钮保留原生行为；工具栏避免覆盖原生控件区域。”
- “不为填满卡片额外逐本请求详情”；“重构不要求迁移书架、书签或进度数据”。
- 保留现有设置入口和行为：阅读页 `Aa` 复用字号、行距、正文宽度、段落间距、夜间模式、触底自动下一章及预载下一章；发现保留列表自动加载设置，收藏保留排序及备份恢复。继续读写既有设置，目录仍由独立入口按需打开。
- 来源切换、延迟探测、SQLite 正文全文索引、双页阅读、人物设定标签、朗读和迷你窗不在本计划内。
- 保留已有工作区改动；shell 命令使用 `rtk`；仅在用户明确要求时提交。测试使用模拟 worker 通道或临时书架，不写入个人书架。

## Review Focus

1. 最小窗口上从详情返回：筛选、结果和滚动位置仍在（任务 1）。
2. 中文超长书名、缺失封面和简介：操作完整可点击，不展示伪造元数据（任务 2）。
3. 已关闭的搜索面板收到旧查询结果：不能夺走当前场景或覆盖较新查询（任务 3）。
4. 目录打开期间选择当前章：正文几何、请求代数、阅读偏移均不变（任务 4）。
5. 末章、加载失败及旧版自定义宽度：禁用不可用操作，重试仍在当前章，自定义宽度保留（任务 4）。

---

## 文件分工

| 路径 | 职责 |
| --- | --- |
| `src/app.rs` | 场景映射、返回状态、阅读入口及 worker 事件联动 |
| `src/app_view.rs` | 统一工具栏、列表与阅读容器、搜索面板、目录浮层和 egui 验收测试 |
| `src/app_cards.rs`（新增，挂在 `app_view.rs` 下） | 共享横版卡片、列数、文本截断和卡片动作 |
| `src/library.rs` | 仅调整新设置的默认正文宽度 |
| `README.md` | 原生窗口入口、快捷键与目录行为 |

### 任务 1：统一工具栏与场景返回

**Files:** `src/app.rs`（`Screen`、`load_book`、`return_to_source`）、`src/app_view.rs`（`draw_qidu`、列表容器）。

**Interfaces:** 新增 `DesktopScene::{Discover, Collection, Reading}`、`ReaderApp::desktop_scene(&self) -> DesktopScene`、`ReaderApp::activate_scene(&mut self, scene: DesktopScene)`、`ReaderApp::desktop_toolbar(&mut self, ui: &mut egui::Ui)`。保留 `Screen` 与 `return_to_source(&mut self)`。

- [ ] 写 `desktop_toolbar_fits_default_and_minimum_windows`（1120×780 和 760×480，三段按钮都在约 48 pt 的同一工具栏内），以及 `return_from_detail_restores_filtered_list_and_scroll`（模拟已筛选列表、打开详情并返回，断言同一筛选、结果 ID 和实际滚动偏移）。补 `reading_scene_resumes_without_new_navigation_when_chapter_is_loaded`（选中章和偏移保持，无重复 worker 请求）及无进度空状态断言。
- [ ] 用 `rtk cargo test --lib desktop_` 和 `rtk cargo test --lib return_from_detail_restores_filtered_list_and_scroll` 见证新增用例失败；阅读入口用例运行 `rtk cargo test --lib reading_scene_`。
- [ ] 实现统一工具栏，原生标题栏和窗口按钮交给 eframe。发现保持书城、热搜与搜索子页面；用稳定 ScrollArea ID 按场景保留列表位置。详情及阅读返回沿用来源场景，热搜打开的列表也能返回。阅读入口优先显示已加载的章，再从现有书架顺序取首个有进度项恢复；均无则显示「去发现」「去收藏」入口。保留已有 F11 和错误/重试路由。
- [ ] 重跑三条命令，确认默认与最小窗口的场景切换和返回测试通过。

### 任务 2：发现与收藏共享横版书卡

**Files:** `src/app_cards.rs`（新建）、`src/app_view.rs`（`store_view`、`search_view`、`shelf_view`）、`src/app.rs`（`BookLoaded` 分支）。

**Interfaces:** `CardAction::{Details, Read, ToggleFavorite}`；`card_columns(width: f32, gap: f32) -> usize`；`book_card(ui: &mut egui::Ui, book: &Book, listing: Option<&ListingBook>, cover: Option<&egui::TextureHandle>, progress: Option<&ReadingPosition>, pinned: bool) -> Option<CardAction>`；`ReaderApp::open_book_for_reading(&mut self, book: Book, listing: Option<ListingBook>)`。

- [ ] 写 `book_card_columns_follow_minimum_card_width`（内宽 916 pt、间距 16 pt 时两列；915 pt 一列），`book_card_keeps_actions_visible_for_long_title_and_missing_metadata`（最小窗口下长中文标题、无封面/简介，操作仍在卡片边界内；不显示暂无依据的延迟/最新章），以及 `book_card_read_opens_first_chapter_or_saved_position`（无进度选首章；有进度按章 ID 恢复既有锚点；空目录无 `LoadChapter` 请求）。
- [ ] `rtk cargo test --lib book_card_`：确认布局或入口行为失败。
- [ ] 实现最小 450 pt 双列卡片，两列不足时切单列。左侧竖封面经 `Covers::texture` 复用已有加载；无图用渐变占位。右侧显示书名、作者、可用元数据、最多两行简介及操作；截断只发生在列表。发现的书城和在线搜索、收藏列表均使用同一卡片，沿用收藏移除确认，收藏展示已有章进度。用 `open_book_for_reading` 调用现有 `load_book`；仅在该书对应的 `BookLoaded` 到达时直达首章或恢复进度，切书/返回时清除旧意图，重试仍指向同一书。若保存章节已不在目录，沿用详情提示供用户重新选择。
- [ ] 重跑书卡测试；用合成书目验证「发现 → 收藏 → 继续阅读 → 返回收藏」后卡片进度仍显示。

### 任务 3：⌘K 搜索面板

**Files:** `src/app.rs`（搜索入口和事件绑定）、`src/app_view.rs`（统一工具栏、搜索浮层与结果）。

**Interfaces:** `ReaderApp::spotlight_view(&mut self, ctx: &egui::Context)`、`ReaderApp::local_spotlight_matches(&self, query: &str) -> Vec<usize>`（书架索引，按标题或作者匹配已收藏项）。复用 `search(&mut self)`、`more_search_results(&mut self)`、`open_book_for_reading` 和已存在的 `WorkerCommand::Search`。

- [ ] 写 `spotlight_opens_from_command_k_and_separates_sources`（合成按作者命中的本地收藏和 online worker 结果，两组均可打开）；`spotlight_dismiss_ignores_stale_results`（关闭后投递旧事件，不改变场景；再提交查询时只显示新结果）；`spotlight_blank_and_no_matches_have_distinct_states`（空输入不发请求，无匹配显示空结果）。
- [ ] `rtk cargo test --lib spotlight_`：确认搜索面板或路由断言失败。
- [ ] 工具栏入口和 `⌘K` 打开居中面板并聚焦输入；打开与关闭面板本身不切换场景。本地实时匹配；按 Enter 提交非空在线查询时才切到发现的 Search 子页，用现有请求代数隔离章节和搜索请求。面板区分「本地收藏」「在线书目」，复用现有搜索校验、分页、加载、无结果与重试。迟到结果不重开面板或切换场景；打开任一结果后关闭面板，从详情返回保留来源列表。
- [ ] 重跑 `rtk cargo test --lib spotlight_`；验证搜索输入聚焦时左右键编辑文字，`Esc` 优先关闭当前最上层面板。

### 任务 4：B「留白」阅读器与原生验收

**Files:** `src/app_view.rs`（`reader_view`、`catalog`、`reader_settings_window`）、`src/library.rs`（`Settings::default`）、`README.md`。

**Interfaces:** `ReaderApp::reader_catalog_overlay(&mut self, ctx: &egui::Context, reader_rect: egui::Rect)`；复用 `focus_catalog`、`catalog`、`navigate`、`can_navigate`、`retry` 和现有字节锚点。

- [ ] 扩展 `reader_catalog_` 测试：用长章合成正文捕获同一行文本坐标和阅读偏移；目录开关前后比较 x、宽度、偏移，验证当前章高亮可见、选当前章不发请求、选另一章收起并发一次正确请求、`Esc` 收起。补 `reader_footer_handles_boundaries_and_load_retry`（首章/末章禁用对应按钮；失败重试原章、无旧正文）；`reader_width_preserves_saved_value`（新默认 720 pt、反序列化显式 840 pt 保持、窄屏收缩）。
- [ ] `rtk cargo test --lib reader_`：确认浮层几何、章末导航或宽度默认值断言失败。
- [ ] 先渲染全宽阅读区，再在前景层绘制约 270 pt 的左侧浮层，限制在 viewport 内，并截获浮层内的滚动/点击；把已有目录搜索和定位复用到浮层。暖底深字，夜间主题沿用设置；章节标题和正文居中，保留虚拟行及排版锚点。720 pt 仅用于新默认，保持已有设置范围 400–1000 pt。章末两按钮放在虚拟正文高度之后，不加入文本锚点；保留键盘翻章和触底判断。`Aa` 打开现有排版、主题、预载及翻章设置，书签和查找继续按需访问。加载、空章节和重试占阅读区域，工具栏位置固定。
- [ ] 重跑 `rtk cargo test --lib reader_`、`rtk cargo test --locked`、`rtk cargo build --locked --bin hongguo-reader-demo` 和 `rtk git diff --check`；预期均通过。
- [ ] 用临时书架验证 `Aa` 在普通和专注阅读均可打开，七项现有设置全部可操作；保存后重新加载并核对值。确认发现仍可切换自动加载，收藏仍可切换排序及打开备份恢复。然后在 macOS 原生窗口检查 1120×780 和 760×480，复核导航、卡片列数、主题、目录、键盘、搜索及失败重试。记录实际覆盖和任何阻塞；更新 README 的导航、`⌘K`、`Aa`、目录与 `Esc` 说明。
