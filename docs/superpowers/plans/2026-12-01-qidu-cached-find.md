# 红果已缓存章节查找

沿用已批准的功能对齐计划：复用当前目录顺序，仅扫描 reader-cache.sqlite 已有正文（下载正文优先），不发起网络请求、不创建缓存、不修改缓存访问时间或书库。沿用 UTF-8 定位、200 条上限、取消及跳转后正文校验。

- [x] Rust 回归：离线优先、缺失跳过、顺序、Unicode、无写入、损坏报错、取消和上限。
- [x] 前端回归：红果跨章节入口、范围说明、结果跳转和失效定位。
- [x] 完整测试、原生构建、独立审查。
- [x] 更新使用说明，提交并推送 new-ui（功能交付 `cbe292f`）。

## 验证记录

- Rust 扫描测试从空实现失败转为通过；浏览器测试从缺失「已缓存章节」入口失败转为通过。
- `cargo test --locked`：194 通过、11 忽略；桌面 crate：30 通过、2 忽略；Node：9 通过；浏览器：15 通过。
- TypeScript/Vite 与 `tauri build --debug --no-bundle` 通过，桌面格式检查和 `git diff --check` 通过。
- 独立审查未发现 Critical/Important，文档过期说明已修正。只读与不联网限定于扫描；点击结果沿用正常加载，缓存消失后可能重新联网读取，读取后校验原文。
- 已更新独立可执行文件 `desktop/src-tauri/target/standalone/qidu-desktop-preview`，SHA256 `7b76cbb615123fa421db8e472e31aafac4502fe287f4c2a4e49dacd971b23849`。
- 原生启动使用临时 HOME 下的旧版默认书库路径，验证书架正常渲染、读取既有书籍、书库字节不变、无需 Vite 1420；仅结束自建测试进程，未接触用户书库。截图保存在 `/private/var/folders/ty/lylqjp495yz68yv3l69vn5n00000gn/T/opencode/qidu-cached-find-native-recv2ao0/startup.png`。
- 原生查找点击尚未人工验证；搜索及跳转交互由浏览器模拟 IPC 回归覆盖，真正 SQLite 读取与不启动网络 Worker 由 Rust 临时库回归覆盖。未声称原生全流程已验收。
