# 栖读 Tauri 界面迁移 Implementation Plan

> **For agentic workers:** Use `superpowers:executing-plans` to implement the plan task by task. Checkboxes track the initial batch; later batches get separate implementation plans before execution.

**Goal:** 在保留现有功能和数据的前提下，把 栖读 的界面换成原型 A。

**Architecture:** 并行保留 egui 入口，Tauri 命令连接已有 Rust 业务模块与 React 页面。以现有 egui 入口逐项做行为对照，全部通过后才切换对外入口。

**Tech Stack:** Tauri 2、React、TypeScript、shadcn/ui、现有 Rust 业务层。

**Spec:** [栖读 Tauri 界面迁移设计](../specs/2026-12-01-qidu-tauri-reader-design.md)

## 全局约束

- Tauri 界面迁移的后续改动统一提交并推送到 `new-ui` 分支。
- 原型 A 只决定视觉和布局。功能、操作语义、现有数据格式和已支持平台以现有 egui 应用为准。
- 新入口独立验证；现有入口与发布链路在对齐完成前可照常使用。
- 正常启动沿用旧版 `HG_READER_DATA_DIR` / 默认数据目录及运行配置，不要求用户手动复制目录或设置预览变量。自动化及并行验证仍使用独立测试目录，禁止两个入口同时编辑同一书库。现有工作区和已发布版本的行为均作为对照，不能用早于现有工作的干净 `main` 代替工作区基线。
- 每个批次单独验证成功、失败、取消或重试等适用路径；为批次细化实现步骤后再改相关业务模块。

## 交付顺序

### 启动回归修正（用户明确要求只换界面、沿用旧版功能）

- [x] 回归测试证明：未配置预览变量时打开旧版数据目录，读取原有书架、进度及设置，不复制、重置或改写原文件；保留显式测试目录覆盖和错误提示。
- [x] 修复正常启动的数据目录选择，去掉面向正常用户的独立副本配置门槛及文案，更新当前规格与启动说明。
- [x] 运行 Rust/前端/浏览器回归，重新构建独立启动文件；测试使用临时目录而非在用书库，完成独立审查。
- [x] 提交并推送 `new-ui`（启动修复提交 `cee2cdd`）。

验证记录：4 项启动回归涵盖旧书架/位置/偏好读取且原文件不变、首次目录创建、错误路径与显式测试覆盖不得回退、选择自定义目录时仍保护原默认目录。根 Rust 测试 194 通过/11 忽略；Tauri Rust 27 通过/2 忽略；前端单测 9 通过；浏览器回归 13 通过；TypeScript/Vite/Tauri debug/no-bundle 构建通过。原生验收清除所有 `HG_*` 及 `QIDU_PREVIEW_LIBRARY_DIR`，仅将 `HOME` 定位到临时目录：实际窗口显示该目录旧默认路径下的书架和继续阅读，原 `library.json` 字节不变；未运行开发服务器，也未触碰用户在用书库。已更新 `standalone/qidu-desktop-preview`，SHA-256 为 `6df86d846203f78a9308b34dbcabe1e8978b9b8efe70f517dc5f315cd441e00c`。独立复审无 Critical/Important/Minor。原生书城点击及其他未迁移功能仍按后续清单验收，不将启动回归等同于全功能完成。

以下已完成的早期增量中的「必须手动配置副本」仅为历史记录，由本节修正覆盖，不再是正常使用要求。

| 批次 | 可独立验收的结果 | 依据 |
| --- | --- | --- |
| 1. 双入口与基线 | 原入口运行；Tauri 预览用独立数据目录打开；核对旧功能清单和原有测试 | `src/main.rs`、`src/lib.rs`、`Cargo.toml`、现有测试与发布脚本 |
| 2. 本地阅读与收藏 | 书架、目录、正文、排版、快捷键、书签、查找、恢复进度；导入、书架管理、备份恢复 | `library`、`local_books`、`reading_layout`、`app_import`、`app_tools`、`app_book_find` |
| 3. 在线发现与阅读 | 书城、热搜、搜索、详情与目录；在线读、检查更新、预加载和离线回退 | `worker`、`bookstore`、`search`、`rankings`、`covers`、`reader_cache` |
| 4. 听书与任务 | 听书控制和跟读；单章/整本正文、MP3 下载；取消、断点和恢复 | `read_aloud`、`book_download`、`app_view` |
| 5. 设置与辅助功能 | AI 设置、章节热度、阅读统计、周报、关于与剩余入口完成对照 | `app_ai_settings`、`app_heatmap`、`app_reading_report`、`app_reading_stats` |
| 6. 发布与旧数据回归 | 使用现有平台与发布物验证首次打开、升级数据、运行资源和回退；逐项记录核对结果 | `.github/workflows/package.yml`、`tools/package_*.py`、规格中的对齐清单 |

## 第 1 批：基线与并行入口

**文件责任：** 根目录现有 `Cargo.toml` 与 `src/` 为 egui 基线；`desktop/` 放 React/Vite 预览入口和本地 UI 组件；`desktop/src-tauri/` 放 Tauri 开发窗口和配置。第一批不修改 egui 应用状态或既有打包入口。

- [x] 用 `git status --short --branch` 和 `git diff --stat` 记录工作区里已有的变更。用 `cargo test --locked` 记录 Rust 基线；联网及平台条件影响的测试单独标注。迁移读到的文件若含未提交修改，以其当前内容核对功能，在独立实现目录中完成改动，避免覆盖它们。
- [x] 在 `desktop/` 建立 React + TypeScript + Vite 入口，在 `desktop/src-tauri/` 建立 Tauri 2 窗口。开发命令为 `npm --prefix desktop run tauri dev`，静态构建命令为 `npm --prefix desktop run build`。引入 shadcn/ui Button，按 A 的顶部结构显示「发现／收藏／沉浸阅读」和主题切换；使用内置示例内容展示窗口尺寸、焦点和按钮层级。
- [x] Tauri 预览使用独立应用标识 `com.qidu.reader.preview`。当前没有书库入口。后续需要书库时通过显式指定的复制目录配置注入，缺少预览目录时显示空书架；不回退到现有 egui 默认目录。
- [ ] 运行 `npm --prefix desktop run build` 和 `npm --prefix desktop run tauri dev`，在实际窗口检查预览入口、主题切换、窄窗口及键盘焦点；再运行 `cargo test --locked`，对比基线。验收时确认当前目录及 egui 书库没有因预览启动产生写入。

验证记录：macOS 原生窗口已启动并显示示例正文；导航、主题、键盘焦点和 520px 宽度在 Chrome 验证，原生窗口内的交互尚待核对。工作树 `cargo test --locked` 前后均为 189 通过、11 忽略；原工作区一次并行验证有两项本地模拟请求超时，串行重跑为 216 通过、14 忽略。预览启动前后正式 `library.json` 校验值相同。

## 第 2 批：本地阅读与收藏

- [x] 初始增量使用已有 `Library` 和本地解析器，只读打开显式指定的书库副本；未指定目录时不访问旧书库。接入本地收藏、历史、书名/作者筛选、目录、正文、首末章边界、左右方向键，以及读取既有章节和位置。副本中字号、主题和排版设置生效。该增量最初仅保持会话内变更，后续写回见下项。
- [x] 对齐副本中的进度及五项阅读偏好写回。以局部 JSON 事务保留当前分支暂不认识的字段（例如原工作区中的分组、AI 设置和阅读统计），串行、原子保存并轮换五份完整备份。增加保存失败重试与正常关窗等待。详见 [写回增量](2026-12-01-qidu-preview-persistence.md)。
- [x] 对齐本地书签：读取旧书签、添加当前位置、去重/200 条上限、同章和跨章跳转、删除和保存失败重试。详见 [书签增量](2026-12-01-qidu-preview-bookmarks.md)。
- [x] 对齐本地正文查找：章内字面量搜索、前后循环定位；跨章节后台搜索、200 条上限、取消/过期结果/失败重试，UTF-8 跳转校验及非侵入式高亮。详见 [查找增量](2026-12-01-qidu-preview-find.md)。
- [x] 对齐自动翻章与专注模式：排版「触底自动下一章」持久化、单章单次主动触底手势锁存、`F11` / 按钮进入专注阅读、隐藏顶栏与底栏并保留排版悬浮入口及 `Esc` 分层退出。详见 [自动翻章与专注模式增量](2026-12-02-qidu-auto-next-focus.md)。
- [x] 对齐导入及书架管理、备份恢复 UI：支持 TXT / EPUB / MOBI 文件与下载链接导入预览、标题修改、重复导入合并及落盘失败回滚新原文副本；书架排序（最近阅读/书名/作者）、分组筛选与增删改移、收藏开关、单书移除确认与清理未收藏记录确认；红果书源配置链接读取与显示名改名；书库备份导出与确认恢复。详见 [导入、书架管理与备份恢复增量](2026-12-02-qidu-shelf-import-backup.md)。
- [ ] 在原生窗口逐个验证 TXT、EPUB、MOBI 的打开和恢复，核对副本及正式书库的写入行为（自动化已在 Tauri Rust 单测与原生隔离启动中包含 TXT/EPUB/MOBI 样本核验，原生窗口内人工交互仍待验收）。

验证记录：Tauri Rust 测试使用真实 TXT 副本，检查继续阅读、目录、有效章节 ID、原文件不变和正式目录拒绝；Chrome 使用模拟 IPC 核对目录、位置恢复、迟到响应、快捷键、窄窗排版和文件缺失重试。根项目 189 通过、11 忽略；前端构建通过。

写回增量记录：Rust 测试 9 项、前端单测 6 项、Chrome 浏览器回归 3 项通过；根项目仍为 189 通过、11 忽略。通过 Tauri debug/no-bundle 完整构建。浏览器回归覆盖空行及换行文本的 UTF-8 位置恢复、滚动后立即切章、离开/返回、重开设置、失败重试及模拟关闭，补充慢写入关窗期间阻止继续滚动/切章的回归；原生 WebView 的关窗交互、系统退出和真实 EPUB/MOBI 恢复仍待人工验收。未更改原入口或发布链路。

查找增量记录：Tauri Rust 测试累计 16 项、前端单测 9 项、Chrome 浏览器回归 7 项通过；根项目仍为 189 通过、11 忽略。真实 TXT 搜索与模拟 IPC 交互回归通过；独立审查提出的高亮重排和 Escape 焦点问题已有失败/通过回归。Tauri debug/no-bundle 构建通过并更新独立启动文件，无 Vite 时原生窗口显示工具栏和示例正文。原生查找交互与真实 EPUB/MOBI 仍待人工验收。

## 第 3 批：在线发现与阅读

- [x] 提前打通红果核心链路：独立目录 `WorkerHandle` 隔离启动、按书名/作者搜索与加载更多、书籍详情与目录、在线解密阅读、加入收藏及从书架恢复 UTF-8 阅读位置。详见 [红果主流程增量](2026-12-01-qidu-preview-hongguo.md)。
- [x] 对齐书城分类浏览与热搜，支持筛选/分页、热搜点击搜索及返回来源上下文（含滚动位置）；详见 `2026-12-01-qidu-preview-discovery.md`。
- [x] 改善全部书城首屏等待：首批书籍分批显示、汇总进度、完整页最终排序与游标保留、部分失败/重试与过期响应隔离；详见 `2026-12-02-qidu-progressive-browse.md`。不宣称缩短整轮网络耗时。
- [x] 接入分类高分榜、新书榜（具体分类，无全站聚合或推测分页）；详见 `2026-12-01-qidu-rankings.md`。
- [x] 对齐封面展示（书架、搜索、书城、排行榜、详情；旧版无签名 HTTPS/CA 和解码限制；详见 `2026-12-02-qidu-covers.md`）。
- [x] 对齐逐本检查更新、首次目录基线、新增未读提示、阅读后消除及失败重试；详见 `2026-12-02-qidu-updates.md`。
- [x] 对齐预加载和离线缓存回退（排版「预载下一章」持久化、空闲后台预载、离线缓存回退与书架「清除阅读缓存」；详见 `2026-12-02-qidu-preload-offline.md`）。
- [x] 对齐在线书籍的书签：读取旧数据、添加/去重/上限、同章与跨章跳转、删除和保存失败重试；详见 `2026-12-01-qidu-online-bookmarks.md`。
- [x] 对齐在线书籍的已缓存章节查找（见 `2026-12-01-qidu-cached-find.md`）。

在线书签增量记录：根 Rust 194 通过/11 忽略，Tauri Rust 28 通过/2 忽略，前端单测 9 通过，浏览器 14 通过；构建并更新无 Vite 的独立启动文件。验证旧书签、UTF-8 校验、正文缓存淘汰、去重/上限、不改动进度及未知字段、跨章跳转和失败重试。独立审查无 Critical/Important；原生书签点击仍待人工验收。

红果主流程增量记录：根项目 `cargo test --locked` 193 通过、11 忽略；Tauri Rust 测试 19 通过、1 忽略（另在隔离临时副本中通过真实红果搜索/详情/解密阅读/收藏/续读验收）；前端单测 9 项、Chrome 浏览器回归 8 项通过。独立审查指出的多书详情切换与慢搜索期间进度写回、失效章节回退、无效目录建库、备份轮换、来源路由及主题防抖覆盖均已补齐失败/通过回归。已更新 `standalone` 可执行文件；原生窗口内红果在线交互仍待人工验收。

书城与热搜增量记录：根项目 194 通过、11 忽略；Tauri Rust 23 通过、2 忽略；前端单测 9 项、浏览器 12 项通过，构建及无 Vite 独立原生启动通过。临时副本真实分类分页与热搜请求通过，正式库校验值未变。修复聚合续页超时重试、快速切换筛选的请求顺序及返回来源滚动位置；独立复审无剩余 Critical/Important，原生发现页点击交互仍待人工验收。

## 第 4 批：听书与任务

- [x] 对齐听书控制、睡眠定时与跟读：6 种 Edge TTS 音色选择与跟读偏好持久化、当前视口段落或非折叠选区起播、暂停/继续/停止、15 分钟 / 30 分钟 / 本章结束定时停止、非侵入式句段高亮、屏外跟读自动滚回视口及跟读期间抑制触底自动翻章，切章/离场/删书/恢复备份/关窗自动停播；详见 [听书增量](2026-12-03-qidu-read-aloud.md)。
- [x] 对齐单章/整本正文离线下载与单章/整本听书 MP3 导出、进度反馈、取消与断点恢复；详见 [下载与导出增量](2026-12-03-qidu-downloads.md)。
- [ ] 在原生窗口验证真实音频输出与批量下载任务（自动化已通过无声后端与模拟 IPC 覆盖状态机，原生扬声器实播与导出仍待人工验收）。

听书增量记录（`3d3d96e`）：根项目 Rust 206 通过 / 11 忽略，Tauri Rust 48 通过 / 3 忽略，Node 单测 12 通过，Playwright 浏览器回归 29 通过；Tauri debug/no-bundle 构建通过并原子更新 `standalone/qidu-desktop-preview`（SHA-256 `f29dbd875efb0674a7c1a115ec597aa0bf6a286d2fb463f51ace375781ffbbde`），隔离 `HOME` 无 Vite 原生启动渲染通过，正式书库校验值未变。独立审查三轮复核 0 Critical / 0 Important / 0 Minor。

下载与导出增量记录（`7f20a53`）：根项目 Rust 210 通过 / 11 忽略，Tauri Rust 53 通过 / 3 忽略，Node 单测 13 通过，Playwright 浏览器回归 30 通过；Tauri debug/no-bundle 构建通过并原子更新 `standalone/qidu-desktop-preview`（SHA-256 `971a50b5df280ee7a57c6444db345833fe26f2b65a7f70e544c6aa5a560500f4`），隔离 `HOME` 无 Vite 原生启动通过，正式书库 `library.json` SHA-256 未变。独立审查（`ses_dc5051b1cffehtM5CN32X6ddCZ`）两轮复核 0 Critical / 0 Important / 0 Minor。

## 第 5 批：设置与辅助功能

- [x] 对齐阅读/朗读时长统计与书架「阅读周报」（本周/上周切换、周一至周日本地日历、前台 5 分钟活动窗口、后台真实朗读输出优先去重、跨午夜拆分、休眠/时钟跳变防补记、移出书架保留书名快照、备份导出恢复与落盘容错）；详见 [阅读统计与周报增量](2026-12-03-qidu-reading-weekly-report.md)。
- [x] 对齐 AI 模型设置、章节已读标记与章节张力热力图，并新增「关于栖读」；详见 [AI 设置与章节热力图增量](2026-12-03-qidu-ai-heatmap-about.md)。
- [x] 将正式桌面发布入口切换为 Tauri，并保留 `--legacy-egui` 回退；详见 [Tauri 发布计划](2026-12-03-qidu-tauri-release.md)。
- [ ] 完成 macOS DMG 与 Windows/Linux 发布归档核验；macOS `.app` 中的回退与朗读资源已验证，DMG 创建在本机 Finder AppleEvent 阶段超时（`-1712`），Windows/Linux 产物待 CI。

阅读统计与周报增量记录：根项目 Rust 220 通过 / 11 忽略，Tauri Rust 58 通过 / 3 忽略，Node 单测 13 通过，Playwright 浏览器回归 31 通过，`npm --prefix desktop run build` 构建通过；Tauri debug/no-bundle 构建通过并原子更新 `standalone/qidu-desktop-preview`（SHA-256 `2a1c094576220404aba48a1ce97abf5f1dd13054aa8a11934e65c6c342282e40`），隔离 `HOME` 无 Vite 原生启动通过，正式书库 `library.json` SHA-256 未变。

AI 设置、章节热力图与 Tauri 发布增量记录：根项目 Rust 226 通过 / 11 忽略，Tauri Rust 64 通过 / 3 忽略，前端单测 13 通过、浏览器回归 35 通过、前端构建与 Python 打包 helper 测试通过。macOS release `.app` 已核验 arm64、签名、`qidu-legacy` 和主/回退朗读 helper 的目录结构及启动；完整 DMG 步骤因本机 Finder AppleEvent 超时而未完成。正式书库 `library.json` SHA-256 仍为基线 `028c5140ff3ba316175f2c54a9d83fd9429f677484d3b8ef957bb1996c6bee8a`。
