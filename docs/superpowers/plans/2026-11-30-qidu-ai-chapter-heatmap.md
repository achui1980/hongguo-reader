# 栖读 AI 章节张力热力图实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在阅读页展示已读章节的 1–5 级剧情张力，并允许从结果跳回原章节。

**Architecture:** 阅读存档记录已读 ID；独立 AI 设置、HTTP 客户端和 SQLite 分数缓存提供分析能力。应用在用户主动点击后按目录顺序派发单章任务，每次派发前重新检查授权范围；后台只处理当前单章，阅读线程接收和校验结果。

**Tech Stack:** Rust 2024、eframe/egui、reqwest blocking + rustls、serde_json、rusqlite、sha2。

**Spec:** [栖读 AI 章节张力热力图设计](../specs/2026-11-30-qidu-ai-chapter-heatmap-design.md)

## Global Constraints

- 只有用户点击「分析已读章节」后才提交本机已读正文。目录跳转、热力图跳转和恢复续读不补记已读；普通下一章和自动翻页仅在正文加载且到底时记已读。
- 模型接口为 OpenAI 兼容 Chat Completions；「测试连接」使用固定短文本；仅填写 Key 时才发送 Bearer。模型配置、Key 和分数缓存留本机，已读状态进入阅读备份。
- 依据「风险是否迫近、后果是否具体、压力是否持续」评 1–5。只接受严格整数 JSON；首版不展示剧情解释、摘要或段落定位，也不截断过长正文后假装全章评分。
- 评分依赖完整正文哈希、API 地址、模型、规则版本和书章 ID；缓存保留有效成绩，不存正文或原响应。切书、修改配置和取消停止后续请求，旧响应不更新当前视图。
- 使用指定小说和红果链路做真实验收，明确记录不可用项；第三方试评不算验收。未经明确请求不提交 git commit。

## Review Focus

1. 从目录直接打开第 8 章，前 7 章不会自动变为已读，也不会进入模型队列（任务 1、3）。
2. 撤销等待中的章节或在请求返回前换书、换配置，下一次提交及时停止或跳过，迟到事件不着色（任务 3）。
3. 错误响应带剧情或 Key、端点重定向到另一地址时，界面不泄露内容，客户端不跟随重定向提交正文（任务 2）。
4. 章节正文被淘汰后仍能看已评分数；正文重新可用且内容变了，旧成绩不再代表此版本（任务 3）。
5. 窗口重排、未加载正文和续读恢复不会制造自动已读；两个标题相同的章节按 ID 精确跳转（任务 1、4）。

---

### 任务 1：已读状态与阅读事件

**文件：** 修改 `src/library.rs`、`src/app.rs`、`src/app_view.rs`；测试 `tests/local_tools.rs`、`src/app_tests.rs`。

**接口：** `Library::chapter_is_read(&self, book_id: &str, item_id: &str) -> bool`、`Library::set_chapter_read(&mut self, book_id: &str, item_id: &str, read: bool) -> bool`（返回是否改变）；`ReaderApp::advance_from_reader_end(&mut self, at_end: bool) -> bool`（返回是否离开）。

- [ ] 写 `heatmap_read_flags_roundtrip`：两个书中同 ID 独立、撤销持久化、导出再恢复后保留标记，旧版备份默认未读。写 `heatmap_only_end_advance_marks_read`：第 8 章目录跳转前七章仍未读；未到底、未加载、末章无法前进、恢复定位和排版帧均不新增标记；加载且到底并成功前进只标记离开的章。
- [ ] RED：`rtk cargo test --test local_tools heatmap_` 和 `rtk cargo test --lib heatmap_`，确认缺读标记和离开接口。
- [ ] 在 Library 增加 serde-default 的书/章 ID 集合；手动操作用同一入口并标记 dirty。只把阅读页的下一章按钮与正常自动翻页接到新入口，使用当前已加载正文的底部判定；目录和续读保持原选择路径。自动翻页要有真实阅读触发，不能由恢复滚动或重排单独触发。
- [ ] GREEN：重跑两条命令，既有导航、备份测试仍通过。

### 任务 2：系统设置和兼容客户端

**文件：** 新建 `src/ai_model.rs`、`src/app_ai_settings.rs`；修改 `src/lib.rs`、`src/app.rs`、`src/app_view.rs`；测试放模块内。

**接口：** `AiConfig { base_url: String, model: String, api_key: String }`，`AiConfig::validate(&self) -> Result<ModelProfile, AiError>`，`ModelProfile::base_url(&self) -> &str`、`model(&self) -> &str`；`AiConfig::load(path: &Path) -> io::Result<Self>`、`save(&self, path: &Path) -> io::Result<()>`；`AiClient::new(config: &AiConfig) -> Result<Self, AiError>`、`probe(&self) -> Result<(), AiError>`、`score(&self, text: &str) -> Result<u8, AiError>`。

- [ ] 写 `heatmap_openai_wire_contract`：本地 HTTP fixture 收到 `POST /v1/chat/completions`、精确模型名、`messages`、正确存在或缺省的 Bearer；连接测试载荷不含正文；正文出现在分析消息而非系统评分指令中。写 `heatmap_rejects_bad_scores_and_redirects`：拒绝零、六、浮点、字符串、多字段、重复 score、尾随正文和跳转；错误只显示类别、无响应或凭据。另覆盖过长请求在发出前失败、设置往返且备份不含配置及 Key。
- [ ] RED：`rtk cargo test --lib heatmap_`，确认客户端与设置接口尚不存在。
- [ ] 实现设置：独立 `ai-settings.json` 原子写入，Unix 新文件权限 `0600`，其他平台使用本机用户数据目录；Key 输入遮蔽，不派生含 Key 的 Debug。规范化 URL 尾斜杠，允许 HTTP/HTTPS，拒绝 userinfo、query、fragment；统一目的地址为基础地址追加 `/chat/completions`。关闭重定向；连接测试超时 60 秒，评分超时 120 秒（红果实测中本地模型评分超过 60 秒），响应上限 64 KiB、正文上限 48 KiB UTF-8 字节；错误不回显请求、响应或凭据。按已批准五级尺构造指令，用 serde 对响应内层仅有的 `score` 字段作严格解析。系统设置里提供编辑、保存和后台连接测试；未提交的编辑不改变生效配置，保存后通知当前分析失效。
- [ ] GREEN：重跑模块测试，检查端点收到的请求次数和内容。

### 任务 3：本机章源、缓存与分析调度

**文件：** 新建 `src/chapter_heatmap.rs`、`src/app_heatmap.rs`；修改 `src/app_book_find.rs`、`src/app.rs`；测试放模块内。

**接口：** `LocalChapterSource::body(&self, item_id: &str) -> Result<Option<String>, BodyError>`；`ScoreCache::open(path: &Path) -> Result<Self, CacheError>`、`lookup(&self, key: &ScoreKey) -> Result<Option<u8>, CacheError>`、`latest(&self, scope: &ScoreScope) -> Result<Option<u8>, CacheError>`、`store(&self, key: &ScoreKey, score: u8) -> Result<(), CacheError>`。`ScoreScope { book_id, item_id, base_url, model, rubric_version }` 中字符串字段为 `String`，`rubric_version: u32`；`ScoreKey { scope: ScoreScope, body_sha256: [u8; 32] }`。`ReaderApp::start_heatmap(&mut self)`、`poll_heatmap(&mut self)`、`cancel_heatmap(&mut self)`。

- [ ] 写 `heatmap_uses_only_read_local_bodies`：用临时 ReaderCache 和本地导入 fixture，已读而缺正文无请求，未读即使有正文也无请求，离线优先于阅读缓存；准备后、派发前撤销的章无请求。写 `heatmap_cache_tracks_text_and_profile`：同正文重复运行零新请求；切模型、API 地址、规则或正文时不沿用旧成绩；淘汰正文仍可显示最近成功版本，正文恢复后按哈希验证。写 `heatmap_late_events_and_failures_are_isolated`：章节 2 无效不入库，章节 3 仍执行；取消和切书/配置后不派发后续章，正在飞行的旧结果不写入当前状态或缓存。
- [ ] RED：`rtk cargo test --lib heatmap_`，确认本机章源、缓存和调度接口缺失。
- [ ] 复用跨章节搜索的只读正文查询，兼容离线与阅读缓存，导入书读取已有 `Arc<ParsedBook>`；无正文时不调用红果网络。独立 SQLite 只存分数和键，`latest` 以该 scope 的最近成功写入为准。任务快照只存有序候选 ID 与生效配置；后台逐章读取正文并检查缓存。UI 线程收到准备结果后用当前书、任务代号、配置与已读标记重新核验，再派发网络请求；每次至多一章请求在飞行，后续章等待当前结果。不在 egui 帧内扫描全文或请求网络；取消、切书、配置保存、存档恢复时废弃代号，忽略迟到结果；撤销使对应格立即隐藏，未提交章跳过。独立累计成功、缓存/缺失等跳过和失败计数。
- [ ] GREEN：重跑模块测试，确认请求列表、正文变更判断和迟到事件处置。

### 任务 4：阅读页呈现与真实验收

**文件：** 修改 `src/app_heatmap.rs`、`src/app_view.rs`、`README.md`；测试 `src/app_view.rs` 的 headless egui 测试区。

**接口：** `ReaderApp::draw_heatmap(&mut self, ctx: &egui::Context)`，使用任务 1、3 接口；阅读工具栏增加「章节热力图」。

- [ ] 写 `heatmap_view_hides_unread_and_navigates_by_id`：按目录顺序显示未读、缺正文、待分析/失败和已评分；撤销后数字隐藏；同标题的结果点第二个时按 item ID 选择第二章。验证点击热力图跳转不触发自动记已读。
- [ ] RED：`rtk cargo test --lib heatmap_`，确认窗口、状态或跳转尚未实现。
- [ ] 实现可滚动色格列表及数字可访问标签，展示当前目的地址、待分析/缺正文/失败状态、运行计数和取消入口。打开窗口或本机章源变化时，在后台刷新已读章节的正文可用性和缓存匹配状态；该刷新只读本机数据，无需点击分析，也不发送模型请求。仅已读有有效分数的格可跳转。更新 README，说明配置、标记、范围、缓存和取消的行为。
- [ ] GREEN：`rtk cargo test --lib heatmap_`、`rtk cargo test --test local_tools heatmap_`，再运行 `rtk cargo test --all-targets -- --test-threads=1`、改动文件格式检查及 `rtk git diff --check`。
- [ ] 真实验收：用栖读红果书源搜索《开局酒色昏君，反手玩弄九恶妃》，核对作者溪九皇及目录；应用内打开并缓存少量有压力和有缓冲的样本，留一章有缓存但未读，留一章已读但缺正文。配置实际兼容端点，确认测试连接不携带正文，再验证只有已读且本机有正文的样本被提交、可见结果跳转 ID 正确、重复运行命中缓存且不再提交。同记来源、实际样本/结果和受阻项；没有可用红果正文或实端点时，如实标注本步骤未完成。记录不保留 Key 或小说正文。
