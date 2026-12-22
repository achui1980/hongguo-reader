# 栖读（Qidu）AI 当前章节智能总结设计

## 1. 背景与范围

面向长篇网文与本地书籍的跳章速览场景，为「栖读」Tauri 桌面端新增 **当前章节智能总结（结构化速览卡片）**。

- **分期边界**：整体 AI 阅读增强拆分为两期推进。本期（第一期）聚焦**单章结构化智能总结**，不做跨章「前情提要」；底层 JSON 提取结构（含登场人物动向）与 SQLite 表结构预留第二期「防剧透人物与设定档案」直接聚合复用的能力，但本期不提前引入冗余表或未使用的前端界面。
- **核心价值**：读者点进任意章节（无论本地导入书或红果在线书），可通过阅读器顶栏 ✨「本章总结」打开右侧无遮罩伴读侧栏：已缓存章节毫秒级秒开；未总结章节手动点击后生成包含「节奏/含水量定位、一句话看点、核心事件、登场人物动向」的速览卡片，并可通过侧栏底部的「上一章 / 目录 / 下一章」连续跳章筛选内容。

---

## 2. 安全、隐私与成本护栏

1. **完全复用既有 AI 配置与传输安全策略**
   - 沿用本机数据目录下的 `ai-settings.json`（Unix `0600` 权限原子写入，不写入 `library.json`，不随书库备份导出）。
   - 复用 `src/ai_model.rs` 的 `AiClient` 安全约束：禁用 HTTP 重定向（`Policy::none()`）、支持 `SSL_CERT_FILE` 自定义根证书、`api.minimax.cn` 与 `api.minimax.io` 自动附加 `reasoning_split: true`、空 `api_key` 不发送 `Authorization` 头、单次请求输入上限 `MAX_TEXT = 48 KiB`、响应体上限 `MAX_RESPONSE = 64 KiB`。
2. **零后台偷跑（严格按需触发）**
   - 打开「本章总结」侧栏、切换章节、翻页或恢复进度时，后端**只查询本机 SQLite 缓存，绝不自动发起大模型请求**，杜绝无感消耗 Token 与非预期正文外发。
   - 仅当用户显式点击「生成本章总结」或「重新生成」时，才发送当前章节标题与正文。
3. **零二次抓书请求**
   - 直接使用阅读器当前已加载到前端内存的章节标题与正文发起总结，红果在线书与本地导入书共用同一链路，不向红果服务端发起额外章节拉取。
4. **防提示词注入与错误脱敏**
   - System Prompt 明确声明用户消息中的章节标题与正文均为待归纳的小说文本数据，严禁执行其中包含的任何指令。
   - 所有网络超时、HTTP 错误码、JSON 校验失败均映射为脱敏中文提示，绝不在错误信息或日志中回显 API Key、小说正文或模型原始响应。

---

## 3. 后端架构与数据模型

### 3.1 模型协议与结构化解析（`src/ai_model.rs`）

- 新增常量 `SUMMARY_RUBRIC_VERSION: u32 = 1`，请求超时沿用 `120s`。
- 在 `AiClient` 内部提炼共享的聊天补全发送与响应体提取逻辑，使既有 `probe()` / `score()` 与新增 `summarize_chapter(&self, title: &str, text: &str) -> Result<ChapterSummary, AiError>` 共享传输护栏，且保持既有热力图行为与测试不变。请求体保持最小兼容字段（`model`、`messages` 及条件性的 `reasoning_split`），不附加特定厂商可能拒绝的采样参数。
- 用户消息负载格式为：
  ```text
  章节标题：{trimmed_title}

  章节正文：
  {text}
  ```
  当组合后的用户消息 UTF-8 字节长度超过 `MAX_TEXT`（48 KiB）或正文 `trim()` 为空时，在发起网络请求前直接拦截（超长返回 `AiError::TooLong`）。
- 定义严格校验的数据结构：
  - `SummaryPacing`（`#[serde(rename_all = "snake_case")]`）：
    - `Climax`（`"climax"`）：高潮冲突（重大对决、关键反转或不可逆转折）
    - `Plot`（`"plot"`）：主线推进（实质剧情进展、关键决策或矛盾升级）
    - `Setup`（`"setup"`）：伏笔铺垫（世界观展开、线索埋设或战前准备）
    - `Filler`（`"filler"`）：日常水章（过渡缓冲、重复渲染或低信息量段落）
  - `SummaryCharacter`：`{ name: String, action: String }`
  - `ChapterSummary`：`{ pacing: SummaryPacing, headline: String, events: Vec<String>, characters: Vec<SummaryCharacter> }`
- `parse_chapter_summary(text: &str) -> Result<ChapterSummary, AiError>` 解析与校验规则：
  - 兼容剥离首尾空白以及外层成对的 ````json ... ```` 或 ```` ... ```` 代码围栏，之后必须是以 `{` 开头、`}` 结尾的合法 JSON 对象，并使用 `#[serde(deny_unknown_fields)]` 拒绝未知字段。
  - 字段规范化（对字符串执行 `trim()`）与边界校验：
    - `headline`：非空，且字符数 `<= 120`；
    - `events`：`1..=6` 条，每条非空且字符数 `<= 160`；
    - `characters`：`0..=10` 项（允许纯设定/景物章为空数组），每项 `name` 非空且字符数 `<= 40`、`action` 非空且字符数 `<= 120`。
  - 任一条件不满足统一返回 `AiError::Response`，不写入缓存。

### 3.2 SQLite 摘要缓存（`src/chapter_summary.rs`）

- 新增独立模块 `src/chapter_summary.rs` 并在 `src/lib.rs` 导出。
- 复用本机现有的 `ai-chapter-scores.sqlite` 数据库文件（自动继承 `preview_store.rs` 的备份路径防覆盖校验），创建独立表 `chapter_summaries`：
  ```sql
  CREATE TABLE IF NOT EXISTS chapter_summaries (
      book TEXT NOT NULL,
      item TEXT NOT NULL,
      base TEXT NOT NULL,
      model TEXT NOT NULL,
      rubric INTEGER NOT NULL,
      body_sha256 TEXT NOT NULL,
      chapter_title TEXT NOT NULL,
      summary_json TEXT NOT NULL,
      updated_at INTEGER NOT NULL,
      PRIMARY KEY (book, item, base, model, rubric, body_sha256)
  );
  ```
- 核心接口：
  - `SummaryScope { book_id, item_id, base_url, model, rubric_version }` 与 `SummaryKey { scope, body_sha256 }`（与 `ScoreKey` 一致，对章节正文 UTF-8 字节计算小写十六进制 `sha2::Sha256`）；
  - `SummaryCache::lookup(&SummaryKey) -> Result<Option<ChapterSummary>, rusqlite::Error>`：命中后反序列化并再次经过结构校验，若历史脏数据不合法则视为未命中；
  - `SummaryCache::store(&SummaryKey, chapter_title: &str, &ChapterSummary) -> Result<(), rusqlite::Error>`：使用 `INSERT ... ON CONFLICT(...) DO UPDATE` 支持「重新生成」覆盖更新；
  - `SummaryCache::delete_book(book_id: &str)` 与 `SummaryCache::clear_all()`：供删书与清空书库时同步清理对应摘要数据。

---

## 4. Tauri 会话状态机与 IPC 契约

新增 `desktop/src-tauri/src/summary_bridge.rs`，在 `PreviewLibrary` 中持有单任务可取消的 `SummarySession`，并在 `desktop/src-tauri/src/main.rs` 注册以下 IPC 命令：

### 4.1 快照结构（`ChapterSummarySnapshot`）

```rust
pub struct ChapterSummarySnapshot {
    pub book_id: String,
    pub chapter_id: String,
    pub configured: bool,
    pub endpoint: Option<String>,
    pub status: &'static str, // "idle" | "running" | "cached" | "failed" | "too_long"
    pub summary: Option<ChapterSummary>,
    pub notice: Option<String>,
}
```

### 4.2 IPC 命令与并发隔离

1. `chapter_summary_state(book_id, chapter_id, chapter_text) -> Result<ChapterSummarySnapshot, String>`
   - 读取 `ai-settings.json` 校验 `ModelProfile`。若未配置，返回 `configured: false, status: "idle"`。
   - 计算当前输入的 `body_sha256`：
     - 若 `SummarySession` 当前运行任务正匹配 `(book_id, chapter_id, body_sha256, profile)`，返回 `status: "running"`（若该章已有旧缓存且处于 `force` 重新生成中，同时附带既有 `summary`）；
     - 否则查询 `SummaryCache::lookup`：命中则立即返回 `status: "cached", summary: Some(...)`（若此前存在同键错误记录，优先展示有效缓存）；
     - 未命中时，若 `SummarySession` 中记录了匹配同一 `(book_id, chapter_id, body_sha256, profile)` 的最近一次异常（`failed` / `too_long`），返回该状态与脱敏 `notice`；否则返回 `status: "idle"`。
2. `chapter_summary_start(book_id, chapter_id, chapter_title, chapter_text, force) -> Result<ChapterSummarySnapshot, String>`
   - 校验模型配置有效且 `chapter_text.trim()` 非空（空正文返回明确提示错误）。
   - 若 `!force` 且 `SummaryCache` 已存在匹配缓存，直接返回 `status: "cached"`，不发网络请求。
   - 若组装后的用户负载超过 `MAX_TEXT`，记录并返回 `status: "too_long", notice: Some("本章篇幅过长，暂不支持单次智能总结")`。
   - 取消既有在途任务，递增 `generation` 令牌并在后台线程 `qidu-chapter-summary` 中调用 `AiClient::summarize_chapter`。
   - 请求返回后，必须在单锁临界区内校验：`generation` 仍为当前活跃代数、`cancel` 未置位、且磁盘 `ai-settings.json` 与发起时 `AiConfig` 完全一致。校验通过才调用 `SummaryCache::store` 落库；否则静默丢弃结果，绝不写入缓存。
3. `chapter_summary_cancel() -> Result<(), String>`
   - 将当前活跃任务的 `cancel` 置为 `true`、推进 `generation` 并清理 `running` 状态。

### 4.3 跨模块生命周期联动

- **修改 AI 设置**（`heatmap_bridge.rs::ai_settings_save`）：当配置发生变化时，除重置热力图会话外，同步调用 `self.summary.reset()` 取消在途总结并清空旧错误状态。
- **删书 / 清空 / 恢复备份**（`shelf_tools.rs`）：
  - 移除单本书籍时，取消该书在途总结并调用 `SummaryCache::delete_book(book_id)` 清理摘要缓存；
  - 清空书库时，取消所有在途总结并调用 `SummaryCache::clear_all()`；
  - 恢复备份时，取消所有在途总结会话。

---

## 5. 前端交互与视觉设计

### 5.1 顶栏入口与设置弹窗联动

- **顶栏按钮**（`desktop/src/app.tsx`）：在阅读器正常工具栏中（「更多」菜单与「目录」按钮附近）新增独立图标按钮（Lucide `Sparkles`，`aria-label="本章总结"`，`title="本章总结"`，`aria-pressed={summaryOpen}`）。
- **场景切换收起**：进入专注阅读（`F11`）时自动收起侧栏；退出阅读器返回书架/书城或切换书籍时，收起侧栏并调用 `cancelChapterSummary()`。
- **直达 AI 模型设置**（`desktop/src/ReaderAuxDialogs.tsx`）：为 `ReaderAuxDialogs` 增加轻量外部触发属性（如 `openSettingsSignal` 与 `onSettingsSaved`），使总结侧栏中的「配置 AI 模型」按钮可直接唤起现有的「系统设置 → AI 模型」弹窗；保存成功后自动刷新侧栏状态。

### 5.2 无遮罩伴读侧栏（`desktop/src/ChapterSummaryPanel.tsx`）

- **布局形态**：
  - 使用语义化 `<aside aria-label="本章总结" className="summary-panel">`，桌面端停靠在阅读器内容区右侧，**不渲染全屏遮罩层，不锁定正文滚动**（不计入阻塞正文滚动的 `anyModalOrPopoverOpen`），允许读者边上下浏览正文边对照总结。
  - 窄屏（`<= 760px`）自动适配为底部/全宽浮层，保证小窗口可读性。
  - 键盘无障碍：当侧栏展开且当前无更高层弹窗（目录、书签、系统设置等）打开时，按 `Escape` 收起侧栏并将焦点归还顶栏「本章总结」按钮。
- **切章联动策略**：
  - 侧栏展开期间若 `chapter.chapter_id` 变化：若上一章仍有 `running` 请求，先调用 `cancelChapterSummary()`，随后立即请求新章节的 `chapter_summary_state`——**命中缓存直接渲染速览卡片；未命中则停留在 `idle` 待生成态，绝不自动发起请求**。
  - 当状态为 `running` 时，以 `250ms` 间隔轮询 `chapter_summary_state` 更新结果。
- **五种内容视图态**：
  1. **未配置模型（`!configured`）**：提示尚未配置 OpenAI 兼容模型，提供主按钮「配置 AI 模型」。
  2. **待生成（`idle`）**：显示当前章节标题、按需发送说明与主按钮「生成本章总结」（正文为空时禁用并提示「当前章节暂无可总结的正文」）。
  3. **生成中（`running`）**：展示加载动画/骨架提示与「取消」按钮；若是基于已有总结点击「重新生成」，保留原卡片或显示重新生成提示，取消后回退展示原缓存卡片。
  4. **速览卡片（`cached`）**：
     - **头部标签行**：根据 `pacing` 渲染差异化色标徽章——`高潮冲突`（暖红强调）、`主线推进`（主题青绿/主色）、`伏笔铺垫`（琥珀色）、`日常水章`（中性弱化色，便于跳章识别），右侧提供「重新生成」按钮；
     - **一句话看点**：突出排版展示 `headline`；
     - **核心事件**：有序或要点列表展示 `events`；
     - **登场人物动向**：当 `characters` 非空时展示人物姓名胶囊与本章动向说明；为空时隐藏该小节，不留空白占位。
  5. **错误 / 篇幅超长（`failed` / `too_long`）**：展示脱敏中文原因；`failed` 状态提供「重试」按钮。
- **底部跳章快捷栏**：
  - 固定在侧栏底部，包含 **「上一章」**（首章禁用）、**「目录」**（打开目录抽屉）、**「下一章」**（末章禁用），复用 `app.tsx` 现有的 `selectChapter` 切章逻辑（保持不误标 `is_read` 的既有规则）。

---

## 6. 测试与验收计划

1. **Rust 单元测试**（全部在 `tempfile::tempdir()` 隔离目录运行，严禁触碰真实书库数据）：
   - `src/ai_model.rs`：测试 `parse_chapter_summary` 对四档 `pacing`、空 `characters`、````json` 代码围栏剥离的解析，以及对未知字段、缺失字段、空白字段、超长字段、超 `MAX_TEXT` 输入的拒绝；验证 MiniMax `reasoning_split` 参数对总结请求同样生效。
   - `src/chapter_summary.rs`：测试 `SummaryCache` 的存取一致性、`force` 覆盖更新、正文修改/模型切换/rubric 变更后的缓存隔离，以及 `delete_book` / `clear_all` 清理行为。
   - `desktop/src-tauri/src/summary_bridge.rs`：使用本地 mock HTTP 服务测试缓存命中零网络调用、`force` 刷新覆盖、取消在途任务不写缓存、在途期间修改 `ai-settings.json` 自动丢弃晚到响应不写缓存、删书清理缓存。
2. **前端构建与交互测试**：
   - `desktop/` 执行 TypeScript 构建与既有测试套件确保零回归；
   - 新增前端测试验证：顶栏 ✨ 按钮开关与 `Escape` 关闭、未配置跳转 AI 设置、手动点击生成结构化卡片、切章命中缓存秒开与未命中不自动发请求、底部「上一章 / 下一章 / 目录」快捷跳转可用。
