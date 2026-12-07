# 栖读书籍与书源导入 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 从文件或直链导入可离线阅读的 TXT／EPUB，并允许从 URL 导入、命名现有红果书源。

**Architecture:** 本地书和红果共用书架、目录与阅读页；本地文件使用可重建的内容标识，红果继续沿用原有 ID 和在线链路。导入和本地读取在独立于在线 worker 的后台队列中运行，确认后才将解析成功的文件登记到书架。

**Tech Stack:** Rust 2024、egui/eframe、serde、独立的 reqwest blocking 客户端、SHA-256、受限 ZIP/XML 解析。

**Spec:** [栖读：本地书籍与配置 URL 导入](../specs/2026-11-26-qidu-book-import-design.md)

## Global Constraints

- 仅支持 UTF-8（含 BOM）TXT、EPUB、HTTP(S) 单本直链和版本 1 的 `hongguo` ID／适配器组合；不接入批量书单、脚本书源、第三方阅读器或 MOBI。
- 保留现有在线书 ID、收藏、进度、书签、设置和 JSON 备份。书籍内容不进 JSON；源与书的显示名不参与身份计算。
- 新增测试使用临时目录、虚构书籍、回环 HTTP 和本地样本，不依赖红果凭据。
- 以 32 MiB 原文件、64 MiB EPUB 累计解压、2,048 个 ZIP 条目、256 KiB 书源配置、5 次重定向为首版上限；限额按实际读取计数。未经授权不提交，保留已有工作区改动。

## Review Focus

1. 旧备份没有来源字段、恢复的本地书又没有原文件：旧书仍关联红果，缺书可重新绑定原有进度（任务 1、3）。
2. TXT 解码失败或 EPUB 的章节读取失败：不能产生残留书卡（任务 2、4）。
3. EPUB 归档路径穿越、外部引用或超额解压：不出书库目录、不联网、受限终止（任务 2）。
4. 确认前取消、迟到的后台结果或同内容二次导入：不重开已关弹窗，不覆盖名字和进度（任务 3、4）。
5. 配置导入后再次导入并改名：同一源、标签更新、收藏位置不变（任务 1、5）。

## 文件职责

- `src/library.rs`：来源元数据、兼容读取、去重与备份合并。
- `src/local_books.rs`：格式、章节标识、受限解析和私有文件存储；`src/import_http.rs`：共用的独立受限下载。
- `src/local_worker.rs`：导入及本地读取后台请求和响应；`src/app_import.rs` / `src/app.rs` / `src/app_view.rs`：入口、预览、确认、读取和错误反馈。
- `src/source_config.rs`：红果配置校验；`src/lib.rs` 注册模块；`Cargo.toml` / `Cargo.lock` 跟踪依赖；`README.md` 记录入口与备份恢复。

### Task 1：兼容的来源元数据

**文件：** `src/library.rs`、`tests/book_import_library.rs`；更新使用 `SavedBook` 字面量的测试。

**接口：** `BookOrigin::{Hongguo, Local { format: LocalFormat }}`；`LocalFormat::{Txt, Epub}`；`Library::register_local(&mut self, book: Book, format: LocalFormat) -> bool`；`Library::hongguo_name(&self) -> &str`；`Library::set_hongguo_name(&mut self, name: String)`。

- [ ] 写 `legacy_entries_default_to_hongguo`（旧 JSON 读取后原 ID、收藏、位置、书签与设置不变）、`same_local_id_preserves_saved_metadata`（第二次注册返回 `false`，原书名、位置和书签不变）、`renaming_hongguo_keeps_saved_identity`（改名并重新加载后只改标签）。运行 `rtk cargo test --test book_import_library`，确认缺失行为后实现。
- [ ] `SavedBook` 新增默认 `Hongguo` 的来源字段；本地 `Book.book_id` 格式为 `local:<64 位小写 SHA-256>`，原有 ID 不变。`register_local` 插入已收藏新书，重复时不覆盖，恢复备份中的同一本地书时若未置顶则重新加入书架。书源显示名写入 `Library`，缺失时返回「红果」。保证正常保存与 JSON 备份往返包含新增元数据。
- [ ] 重跑任务测试，全部通过。

### Task 2：解析 TXT 与 EPUB

**文件：** `src/local_books.rs`、`src/lib.rs`、`Cargo.toml`、`Cargo.lock`、`tests/local_book_formats.rs`。

**接口：** `parse_book(bytes: &[u8], fallback_name: &str) -> Result<ParsedBook, LocalBookError>`；`ParsedBook { format: LocalFormat, title: String, author: String, chapters: Vec<LocalChapter> }`；`LocalChapter { item_id: String, title: String, text: String }`。

- [ ] 写 `txt_bom_and_heading_or_single_chapter`（BOM 不进正文、有章标题按顺序切分、无章标题为单章）、`epub_spine_controls_order_and_text_stays_offline`（ZIP 顺序与 spine 相反、只按 spine 返回文本、保留段落、不输出脚本内容）、`malformed_and_oversized_books_are_rejected`（损坏 EPUB、无可读章节、危险归档路径、超额读取，以及非 UTF-8 TXT）。用 `rtk cargo test --test local_book_formats` 确认未实现。
- [ ] TXT 去 BOM，保留换行和章前内容；识别行首独立的常见「第…章／节／回／卷」，无标题按书名生成单章。EPUB 从 `META-INF/container.xml` 定位 OPF，按 spine 解析包内 XHTML；ZIP 留在内存中按条目读取，不解包到磁盘。规范化包内相对引用并拒绝越界、外部 URL、重复路径和不合法的 spine 项；仅提取可读文本。章 ID 按顺序生成 `local-chapter:<零基序号>`，同内容重新解析结果一致。锁定新增 ZIP/XML 依赖，只启用所需功能；将现有 SHA-256 依赖用于生产。
- [ ] 重跑格式测试，全部通过。

### Task 3：后台准备、确认、重开与直链下载

**文件：** `src/local_books.rs`、`src/import_http.rs`、`src/local_worker.rs`、`src/lib.rs`、`tests/local_book_import.rs`。

**接口：** `ImportInput::{File(PathBuf), Url(String)}`；`prepare_book(input: ImportInput) -> Result<PreparedBook, ImportError>`；`commit_book(root: &Path, draft: PreparedBook, title: String) -> Result<CommittedBook, ImportError>`；`open_local_book(root: &Path, id: &str, format: LocalFormat) -> Result<ParsedBook, ImportError>`；`download(url: &str, byte_limit: usize) -> Result<Downloaded, ImportError>`。`PreparedBook` 持有原始字节、摘要和解析结果；`CommittedBook` 提供 `Book` 与格式供 `register_local` 调用。

- [ ] 写 `file_and_loopback_url_reopen_without_origin`（本地和下载得到同一摘要，移走文件、停服务仍可读）、`missing_book_can_be_rebound_after_json_restore`（缺文件返回专用错误，重新导入不丢位置）、`cancel_and_reject_leave_no_book_file`（丢弃预览、HTTP 错误、协议不符、超过上限或无效内容不落成品）。用 `rtk cargo test --test local_book_import` 确认未实现。
- [ ] HTTP 独立客户端设置 5 秒连接、30 秒总时限，不携带源凭据；重定向每跳仅允许 HTTP(S)，限制次数。下载以最终 URL 的最后一段建议文件名；拒绝 HTML 响应，扩展名不得使无效内容获准导入。提交使用私有 `local-books/` 和经过校验的摘要为路径；同目录临时文件原子发布。不接受来自备份的任意路径；原文件缺失返回 `ImportError::MissingBook`。取消或失败释放暂存资源。
- [ ] 发布 `LocalRequest { ticket: u64, action: LocalAction }` 和 `LocalResult { ticket: u64, outcome: Result<LocalOutcome, ImportError> }`。`LocalAction` 提供 `Prepare(ImportInput)`、`Commit { draft: PreparedBook, title: String }`、`Open { id: String, format: LocalFormat }`；`LocalOutcome` 使用 `Prepared(PreparedBook)`、`Committed(CommittedBook)`、`Opened(ParsedBook)`。独立后台队列接收请求并提示 egui 重绘；在线 worker 不参与。
- [ ] 重跑导入测试，全部通过。

### Task 4：导入书籍入口及阅读接线

**文件：** `src/app_import.rs`、`src/app.rs`、`src/app_view.rs`、`src/lib.rs`（按现有 app 模块布局注册）、`Cargo.toml`、`Cargo.lock`。

**接口：** `ReaderApp::open_saved_book(&mut self, id: &str)` 按来源选本地或现有 `resume_book`；`ReaderApp::book_import_dialog(&mut self, ctx: &egui::Context)` 绘制导入流程；使用任务 3 的后台协议。

- [ ] 在 app 测试中写 `local_import_uses_reader_without_online_worker`（打开本地章、恢复原位置、切下一章且无在线请求）、`cancelled_import_ignores_late_preview`（关闭后收到旧 ticket 不显示、不新增书）、`missing_local_file_offers_reimport`（显示缺文件提示且原位置仍在）。用 `rtk cargo test --lib local_` 确认未实现。
- [ ] 书架加「导入书籍」；使用原生文件选择器或粘贴直链，后台准备后优先预填文件内书名，其次用文件名。书名去除首尾空白后非空才能确认；确认写入期间禁用重复操作。仅匹配当前 ticket 的结果能更新弹窗或阅读状态。重复导入定位原条目；标注「本地」。区分下载／格式／存储／缺文件错误；对恢复的缺文件条目提供重新导入入口。
- [ ] 将本地目录映射到现有章节列表及 Reader 正文状态，沿用章节选择、位置／书签保存、Aa 和返回导航；本地切章不触发在线请求。书架更新检查只对在线书发请求。实际书架元数据和书文件的写入都成功后才报告导入完成；元数据写入失败撤销新增条目，保留可重试的已验证文件。
- [ ] 重跑任务测试，全部通过。

### Task 5：红果配置导入与重命名

**文件：** `src/source_config.rs`、`src/local_worker.rs`、`src/app_import.rs`、`src/app_view.rs`、`tests/source_config.rs`、`README.md`。

**接口：** `parse_source_config(bytes: &[u8]) -> Result<SourceConfig, ImportError>`；`SourceConfig { name: String }`；`LocalAction::PrepareSource(String)`、`LocalOutcome::SourcePrepared(SourceConfig)`；`ReaderApp::source_import_dialog(&mut self, ctx: &egui::Context)`。

- [ ] 写 `only_known_version_and_adapter_are_accepted`（`{"version":1,"id":"hongguo","name":"红果","adapter":"hongguo"}` 通过，未知版本、错配、空名和额外字段拒绝）；app 测试 `source_reimport_preserves_custom_name_and_positions`（再次导入时预填用户已改的名字，确认新名字更新书卡标签，收藏与位置不变）。分别运行 `rtk cargo test --test source_config`、`rtk cargo test --lib source_reimport`，确认未实现。
- [ ] 复用受限下载，解析严格 JSON；显示名 trim 后 1–80 个字符。书源管理支持粘贴 URL、预览、改名、确认，也支持直接重命名现有红果。首次导入默认配置名；存在已保存显示名时以该名字预填。只存显示名配置；确认不修改在线 worker、API 参数、书 ID 或凭据。
- [ ] 重跑任务测试；运行 `rtk cargo test --locked`、`rtk cargo build --locked --bin hongguo-reader-demo` 和 `rtk git diff --check`，全部通过。临时书库手动检查文件与直链导入、断开后继续读、恢复并重新导入、两种书同架和改名后标签；在 README 记录这两个入口及备份不包含原书。
