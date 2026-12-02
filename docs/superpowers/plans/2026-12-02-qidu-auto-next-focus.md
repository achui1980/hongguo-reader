# 栖读自动翻章、专注模式与书库错误诊断增量计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:executing-plans` and `superpowers:test-driven-development` to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** 在 `new-ui` 分支对齐第 2 批阅读体验中的「触底自动下一章」与「专注阅读（F11 / Esc）」，同时增强书库读取 `invalid data` 诊断与 `PreviewStore` 写回后置校验，保持旧版 `settings.auto_next_chapter` 持久化与单章单次手势锁存语义，不触碰在用书库或原工作区改动。

**Architecture:**
- `desktop/src-tauri/src/local_reader.rs` 与 `preview_store.rs`：
  - `ReadingPreferences` 增加可选字段 `auto_next_chapter: Option<bool>`，与 `preload` 保持相同局部 JSON patch 写回语义，不丢失 `settings.ai` 等未知字段。
  - `PreviewLibrary::library()` 在 `Library::open` 返回 `InvalidData` 时输出具体文件路径及底层 `serde_json` 行列原因（或超 4 MiB 说明），不再只显示笼统的 `invalid data`。
  - `PreviewStore::update()` 在序列化修改后的 `document` 后再次通过 `Library` schema 校验，防止异常补丁落盘破坏 `library.json`。
- `desktop/src/bottom-latch.ts`：对齐旧版 `src/scroll_loading.rs::BottomLatch` 状态机（每章 revision 最多触发一次主动向下手势，忽略初始渲染、恢复定位、弹层开启、禁用状态及末章）。
- `desktop/src/LocalReader.tsx` 与 `desktop/src/app.tsx`：
  - 排版弹层加入「触底自动下一章」与「夜间模式」复选框（`auto_next_chapter` 默认 `true`），持久化到 `settings`。
  - 在正文滚动区监听向下滚轮（兼容 `DOM_DELTA_PIXEL` / `LINE` / `PAGE`，并过滤自动翻章后 140ms 内的跨章尾随惯性滚轮）及非连发、无修饰键的 `PageDown` / `End`（排除表单与按钮焦点，组件卸载时清理 `requestAnimationFrame`），在 `overlayOpen` 或设置变化时立即解除旧武装状态，到达章末阈值且存在下一章时自动请求下一章一次。
  - 阅读工具栏提供「专注阅读 (F11)」切换按钮；专注模式下同步关闭顶栏受控目录/书签弹层，隐藏顶部工具栏与底部状态栏，在阅读区右上角保留轻量悬浮条（「退出专注」与「排版」按钮，且为顶部查找栏预留右侧内边距避免遮挡），支持非连发 `F11` 切换、`Esc` 优先关闭排版弹层或查找栏后再退出专注模式，离开阅读场景自动重置专注与弹层状态；窄窗口断点上调至 `520px` 保证常规阅读顶栏不产生横向溢出。

**Tech Stack:** Rust (Tauri 2), React 19, TypeScript, Node test, Playwright + Chrome.

**Spec:** `docs/superpowers/specs/2026-12-01-qidu-tauri-reader-design.md`

---

## Checklist

- [x] 编写 `desktop/tests/bottom-latch.test.ts` 单测与 `desktop/src-tauri/src/local_reader.rs` / `preview_store.rs` 测试，先观察 RED 失败，再实现 `bottom-latch.ts`、`ReadingPreferences.auto_next_chapter`、具体错误诊断与写回后置校验。
- [x] 编写浏览器回归用例（触底自动下一章、跨章惯性滚轮隔离、`DOM_DELTA_LINE`、设置持久化、专注模式切换、打开目录时按 `F11` 不卡死、专注模式下点击关闭查找按钮不误触、排版内切换夜间模式、`480px` 窄窗不溢出），观察 RED 失败后完成前端实现。
- [x] 运行根项目 Rust 测试、Tauri Rust 测试、前端单测、浏览器全量回归、`tsc && vite build` 与 `tauri build -- --debug --no-bundle`。
- [x] 请求独立只读代码审查（`requesting-code-review`），按反馈修复全部 Critical/Important/Minor 项并完成复审。
- [x] 原子更新 `desktop/src-tauri/target/standalone/qidu-desktop-preview` 并在隔离临时 `HOME` 验证无 Vite 原生启动渲染，随后提交推送到 `qidu/new-ui`。

## 验证记录

- 根项目 Rust：`cargo test --locked` 201 通过、11 忽略。
- Tauri Rust：`cargo test --manifest-path desktop/src-tauri/Cargo.toml --locked` 43 通过、3 忽略。
- 前端单测：`npm --prefix desktop test` 10 通过。
- 浏览器回归：`npm --prefix desktop run test:browser` 27 通过（含自动翻章、惯性滚轮隔离、`DOM_DELTA_LINE`、专注阅读、打开目录按 `F11` 不卡死、专注模式点击关闭查找不误触、排版夜间模式与 `480px` 窄窗）。
- 独立原生启动：已原子更新 `desktop/src-tauri/target/standalone/qidu-desktop-preview`（SHA-256 `530a99374a8f8a4de38261d05a1f32ed4e7125cf030af1ba515df1c3da62c69c`），在无端口 1420、隔离临时 `HOME` 下验证正常读取旧格式 `library.json` 渲染书架且原文件字节不变；原生窗口内阅读滚轮/快捷键交互仍待人工验收。
