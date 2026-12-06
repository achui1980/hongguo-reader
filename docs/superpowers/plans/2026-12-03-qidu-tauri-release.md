# 栖读 Tauri 默认发布与 egui 回退 Implementation Plan

> **For agentic workers:** Follow `superpowers:executing-plans` and `superpowers:test-driven-development`. Checkboxes track completion.

**Goal:** 将正式 macOS、Windows、Linux 发布入口切换为 Tauri 桌面端；在每个平台的 Tauri 包中附带旧 egui 可执行文件，并通过 `--legacy-egui` 启动回退界面。

**Architecture:** `desktop/src-tauri` 是正式 Tauri 程序；启动参数中出现 `--legacy-egui` 时，从 Tauri resource directory 启动同包的 `qidu-legacy` 并转发其它参数。Python 平台打包脚本在临时资源路径中构建旧版辅助程序及可用的朗读组件，通过 Tauri CLI `--config` 注入逐文件资源映射并保留目录结构；CI 分别验证 NSIS、macOS app 与 Linux deb。日常 `tauri dev` 不需要这些发布资源。

**Safety:** 只在当前 `new-ui → qidu/new-ui` worktree 修改；不触碰正式书库、参考 checkout、`origin` 或 `main`。Tauri 与 egui 共用既有数据格式和目录，不执行数据迁移。

### Task 1: Tauri 启动身份与回退入口

- [x] 为参数解析添加单测：无 `--legacy-egui` 保持 Tauri 默认；有参数时剔除开关并保留其它参数。
- [x] 实现 resource-directory 中 `bin/qidu-legacy[.exe]` 的启动；无回退资源时返回明确启动错误。
- [x] 正常启动时显式显示主窗口；更新正式产品名称和包标识。
- [x] 运行 Tauri Rust 测试与 `cargo check`。

### Task 2: 平台打包脚本与资源打包

- [x] 为包构建增加共享 helper：独立构建 egui 回退程序、准备朗读资源、向 Tauri CLI 注入打包资源、拒绝覆盖遗留 staging 目录并在完成后清理。
- [x] 将 macOS/Windows/Linux 脚本切换为 Tauri app+DMG、NSIS、deb；保持 release/debug 参数的含义。
- [x] 增加共享打包 helper 的隔离 Python 单测；验证资源映射保留 PyInstaller 的嵌套运行时目录。
- [x] 完成本机 macOS 0.3.0 bundled/system `.app` 与 DMG 构建，检查 DMG 校验和、签名、arm64、回退程序、朗读资源及 Java 变体。DMG 采用 `--skip-jenkins` 跳过 Finder 外观 AppleEvent；镜像可挂载并包含应用与 Applications 快捷方式。
- [ ] 验证 Windows/Linux 归档；需要对应平台 runner。

### Task 3: CI、README 与发布核对

- [x] CI 安装 Node/Tauri Linux 系统依赖，运行根 crate、Tauri crate、Python packaging tests 和前端单测；对三个平台执行 Tauri bundling。
- [ ] 验证 Windows installer 和 Linux deb/rollback 文件均在归档中；macOS `.app` 与 DMG 已本机构建并校验。
- [x] 更新主 README、桌面说明和总迁移计划，说明 Tauri 默认发布与 `--legacy-egui` 回退。
- [x] 完成根 Rust、Tauri Rust、前端单测/浏览器测试/构建、Python packaging tests 和本机 Tauri app 资源验证；正式书库校验值与基线一致。完整 DMG、Windows/Linux 归档验证保持待办，见 Task 2。

2026-12-04/06 更新：版本统一为 0.3.0；构建前备份旧 macOS app。分别构建 bundled/system `.app` 和 DMG，验证代码签名、arm64、回退程序、朗读 helper、签名 JAR、DMG 校验和及镜像内容。bundled Java 在无额外环境变量的隔离环境中运行，system 变体不包含 Java；两版在隔离数据目录启动通过。前端浏览器回归 44 项通过。DMG 使用无 Finder 装饰模式，未验收实际在线书源或人工原生交互；Windows/Linux 归档仍需跨平台 runner。
