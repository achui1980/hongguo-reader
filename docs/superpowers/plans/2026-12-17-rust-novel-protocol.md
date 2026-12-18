# Pure Rust Novel Protocol Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task in the current session. Do not dispatch subagents without explicit user authorization. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 用纯 Rust 独立获取真实小说章节密文及配套元数据，保持现有解密器、阅读界面和正式身份不变。

**Architecture:** 新建 `novel_protocol` 模块，隔离设备资料、注册、签名、传输和请求编排。固定 Go SDK 作为开发对照，不作为 Rust 探针的运行依赖。先通过离线协议测试，再进行两次真实获取验收，最后再讨论正式阅读器接入。

**Tech Stack:** Rust 2024；现有 serde/serde_json、reqwest blocking/rustls、AES/CBC、MD5/SHA-2、Base64、flate2、getrandom、fs2、zeroize。Go 仅用于导出非敏感对照数据。

**Spec:** `docs/superpowers/specs/2026-12-17-rust-novel-protocol-design.md`

## Global Constraints

- 参考实现固定为 `Sxuan-Coder/openhongguo` 的 `b6504425279a0a22714649d38e53825459f78063`，不随远程分支自动更新。
- 新 profile 和内容密钥状态使用显式指定的独立目录，不覆盖现有正式身份、密钥或运行配置。
- 同一章节、游客身份、Cookie 和内容密钥必须保持关联，不能混用旧设备的密钥。
- 不自动重试不确定结果的 POST，不通过设备轮换掩盖失败。
- HTTPS 验证保持开启；请求主机与路径使用允许列表，禁止未验证的重定向。签名后不得变更 URL、请求体或参与签名的头。
- 日志不打印设备 ID、Cookie、密钥、完整正文或签名值。固定输入测试只使用合成的非敏感数据。
- 不执行章节解密，不把挑战文本当成正文。
- HTTP 200、签名头齐全或单元测试通过均不能单独作为正文获取成功。
- 排除：正式阅读器接入、正文解密重写、短剧视频、设备池、外部签名服务、无关依赖升级以及对用户既有修改的清理。
- 所有 shell 命令以 `rtk` 开头；新增库 API 使用前检查当前文档。只格式化本次创建的文件，不顺带格式化已有用户代码。
- 不自动提交其他文件。用户未要求 Git 提交时保留可审查的工作区改动，任务之间通过测试和差异检查形成检查点。

## File Structure

| 文件 | 单一职责 |
|---|---|
| `src/novel_protocol/mod.rs` | 导出客户端、配置、错误和加密章节结果 |
| `src/novel_protocol/types.rs` | 设备资料、请求和响应类型 |
| `src/novel_protocol/query.rs` | 保序查询编码与公共设备参数 |
| `src/novel_protocol/registration.rs` | 注册 JSON、gzip、tt-data 封装和响应解析 |
| `src/novel_protocol/signing/{mod,primitives,proto,aes_v3,f13,gorgon,helios,medusa}.rs` | 按算法分解本地签名，不发送网络请求 |
| `src/novel_protocol/profile.rs` | 独立 profile、Cookie、pending 和互斥持久化 |
| `src/novel_protocol/transport.rs` | 允许列表、精确发送字节及有界响应 |
| `src/novel_protocol/client.rs` | 游客准备、目录、章节、内容密钥注册编排 |
| `examples/probe_novel_rust.rs` | 显式运行的真实密文获取探针 |
| `tests/novel_protocol_{query,registration,signing,profile,transport,client}.rs` | 各模块的离线验收 |
| `tests/fixtures/novel_protocol/` | 合成输入和固定版本 Go 输出 |
| `tools/export_novel_protocol_fixtures.py` | 从已验证 Go 源码导出开发对照，不访问生产接口 |
| `third_party/openhongguo/{LICENSE,PROVENANCE.md}` | 上游许可、归属、移植范围和固定修订 |

基线源码目录为 `/private/var/folders/ty/lylqjp495yz68yv3l69vn5n00000gn/T/opencode/hg-sdk-novel-ma1_kfze`。若临时目录不存在，按固定修订重新取得所需源码；不依赖远程 master。

## Task 1: Query Encoding and Reproducible Reference Inputs

**Files:** Create `src/novel_protocol/{mod,query}.rs`, `tests/novel_protocol_query.rs`, `tools/export_novel_protocol_fixtures.py`, `third_party/openhongguo/{LICENSE,PROVENANCE.md}`; modify `src/lib.rs` 仅增加模块导出。

**Interfaces:** `pub fn encode_query(pairs: &[(String, String)]) -> String`。编码严格复现 Go `sign/request.go:86-104`：按 UTF-8 字节处理，保留 `-_.!~*'()` 和字母数字，其他字节用大写 `%XX`；不排序、不去重、不把空格改成 `+`。

- [ ] 写入仅拼接未转义参数的初始函数，再写以下行为测试，确保失败原因是编码缺失，而不是模块不存在：

```rust
#[test]
fn query_preserves_order_duplicates_and_sdk_escape_rules() {
    let pairs = vec![
        ("x".into(), "a b+".into()),
        ("x".into(), "中文".into()),
        ("punct".into(), "-_.!~*'()".into()),
    ];
    assert_eq!(encode_query(&pairs),
        "x=a%20b%2B&x=%E4%B8%AD%E6%96%87&punct=-_.!~*'()");
}
```

- [ ] 运行 `rtk cargo test --locked --test novel_protocol_query`，观察断言失败。
- [ ] 按 Go 字节循环移植编码函数；增加空参数、空值、`&=/` 的独立测试。
- [ ] 导出器接收 `--source-dir` 和 `--output-dir`。仅在临时复制的 Go 源码中运行合成测试，使用固定时间 `1700000000123`、固定随机字段、合成数字 ID `1234567890123456`，禁止读取正式 identity 或访问网络。输出记录参考修订和输入，不包含实际设备 Cookie/密钥。
- [ ] 保存上游完整 Apache-2.0 LICENSE，PROVENANCE 列出固定修订、源路径、改动模块及对照生成命令；不复制 Flutter App。
- [ ] 运行测试和 `rtk git diff --check`，审查只新增计划范围的文件。

## Task 2: Registration Envelope and Response Parsing

**Files:** Create `types.rs`, `registration.rs`, `tests/novel_protocol_registration.rs`，更新导出器和合成注册 fixtures。

**Interfaces:**

```rust
pub struct DeviceProfile {
    pub model: String, pub brand: String, pub channel: String,
    pub os_api: u32, pub os_version: String,
    pub resolution: String, pub dpi: u32,
}
pub struct RegistrationIdentity {
    pub cdid: String, pub openudid: String, pub clientudid: String,
    pub oaid: String, pub req_id: String, pub device: DeviceProfile,
}
pub struct RegisteredIdentity { pub device_id: String, pub install_id: String }
pub fn bootstrap_plaintext(p: &RegistrationIdentity, now_ms: i64)
    -> Result<Vec<u8>, ProtocolError>;
pub fn tt_encrypt(input: &[u8]) -> Result<Vec<u8>, ProtocolError>;
pub fn register_body(p: &RegistrationIdentity, now_ms: i64)
    -> Result<Vec<u8>, ProtocolError>;
pub fn parse_registration(raw: &[u8]) -> Result<RegisteredIdentity, ProtocolError>;
```

`ProtocolError` 在 `types.rs` 定义：InvalidInput、InvalidResponse、Business(i64)、EmptyResponse、TooLarge、Timeout、Transport、PendingRegistration、IdentityMismatch、KeyRegistrationRequired、KeyVersionMismatch、UnsupportedSignatureVariant、Storage；实现不携带私密原始响应的 Display/Error。

- [ ] 导出 Go `register.go` 的合成 bootstrap 明文和 `TTEncrypt([]byte("synthetic registration bytes"))` 结果；fixtures 保存输入、明文及封装字节，不使用正式设备。
- [ ] 写入返回 InvalidInput 的函数骨架，测试精确明文、tt-data 封装，以及注册响应的 numeric/string ID、缺失 ID、零 ID、损坏 JSON；运行并观察预期失败。

```rust
#[test]
fn tt_data_matches_pinned_go_bytes() {
    let expected = include_bytes!("fixtures/novel_protocol/tt-envelope.bin");
    assert_eq!(tt_encrypt(b"synthetic registration bytes").unwrap(), expected);
}
```

- [ ] 移植 `register.go:59-183` 的字段顺序、OAID 时间偏移、空数组和 `_gen_time`；使用固定版本常量 7.3.9.32/73932，不混用旧后端版本。
- [ ] 移植 `tt_encrypt.go`：SHA-512 派生、输入摘要前缀、PKCS#7、AES-128-CBC、固定协议前缀；上游公开算法常量保留出处，不从正式运行配置取替代常量。
- [ ] gzip 明确设置 mtime 和 OS=255。比较解压明文；若压缩实现输出不同，记录差异并对实际压缩字节进行 tt-data 和摘要对照，不以 Go 压缩字节完全相同为错误前提。
- [ ] 运行 `rtk cargo test --locked --test novel_protocol_registration`，保留能证明行为变化的红/绿结果。

## Task 3: Signature Primitives and Message Encoding

**Files:** Create `signing/{mod,primitives,proto,aes_v3,f13,gorgon,helios}.rs`，`tests/novel_protocol_signing.rs`，更新签名 fixtures。

**Interfaces:** 原语在 signing 模块内部可见；公共对照入口放在 `signing::conformance`，不泄漏运行身份。原语签名为 `sm3(input: &[u8]) -> [u8; 32]`、`varint(value: u64) -> Vec<u8>`、`zigzag(value: i64) -> u64`。各算法的输入/输出数组大小严格对应固定 Go 源码。

- [ ] 通过 Go 同包测试导出空串、`abc`、64 字节边界的 SM3，varint 0/127/128/u64::MAX，zigzag 0/-1/1/i64::MIN 的结果。
- [ ] 给原语写可编译的零值骨架，使用 fixture 断言观察失败；例如：

```rust
#[test]
fn proto_varint_crosses_single_byte_boundary() {
    assert_eq!(varint(128), vec![0x80, 0x01]);
    assert_eq!(zigzag(-1), 1);
}
```

- [ ] 逐项移植 `prim.go`、`sm3.go`、`proto.go`；所有固定宽度溢出用 wrapping 运算，明确大小端，不通过关闭溢出检查掩盖错误。
- [ ] 分别为 `aes.go` 的自定义 AES-V3、`f13.go/f13_v5.go`、`gorgon.go`、`helios.go` 导出合成固定输入与中间结果。每个算法独立红/绿，不把标准 AES 直接替代自定义 AES-V3。
- [ ] F13 只支持基线实现的分支；不支持时返回明确错误，不能生成看似完整的无效签名。
- [ ] 运行 `rtk cargo test --locked --test novel_protocol_signing`，逐算法检查数值、字节和长度，不能只检查头名称。

## Task 4: Complete Local GET/POST Signing

**Files:** Create `signing/medusa.rs`，完成 `signing/mod.rs`，更新签名 fixtures 和测试。

**Interfaces:**

```rust
pub struct Entropy {
    pub now_secs: i64, pub message_random: u32, pub key_random: u32,
    pub packed_random: u32, pub gorgon_random: u32, pub helios_random: u32,
}
pub struct SigningEnvironment {
    pub launch_ms: i64, pub pid: i64, pub ppid: i64, pub request_counter: u64,
}
pub struct SignedRequest {
    pub query: String,
    pub headers: std::collections::BTreeMap<String, String>,
}
pub fn sign_request(
    pairs: &[(String, String)], now_ms: i64, device_id: &str,
    body: Option<&[u8]>, entropy: &Entropy, env: &SigningEnvironment,
) -> Result<SignedRequest, ProtocolError>;
```

其余环境常量及设备块从固定 SDK 的 `DefaultMedusaEnv` 和实际查询参数构造；测试 Go 同包入口显式固定全局 environment 和请求计数，避免 PID/启动时间导致无意义差异。

- [ ] 固定 Go 时间、随机字段、environment 和请求计数，分别导出无正文 GET、空字节 POST、合成 JSON POST 的 query、六个签名头和 Medusa 中间消息。
- [ ] 写入 UnsupportedSignatureVariant 骨架；测试完整 query/header fixtures，观察失败。
- [ ] 移植 `medusa.go`、`medusa_v5.go`、`medusa_device.go` 的环境、消息、密钥派生和封装；保留固定源代码出处。
- [ ] 移植 `request.go`：最多尝试 256 个毫秒 ticket，选择支持的 F13 分支；全部失败返回 UnsupportedSignatureVariant；GET 的 None 与 POST 的空字节正文必须区别处理。
- [ ] x-ss-stub 对实际 POST 字节计算，返回最终 query 后禁止调用方重新编码。每个请求的随机数由显式随机源生成，环境在同一个客户端进程中保持稳定。
- [ ] 运行签名测试；改变一个查询字节或正文字节必须改变相关结果，固定输入必须与 Go 一致。

## Task 5: Isolated Profile and Pending State

**Files:** Create `profile.rs`，`tests/novel_protocol_profile.rs`。

**Interfaces:** `ProfileStore::open(root: &Path) -> Result<ProfileStore, ProtocolError>`；`load()`、`begin_registration(kind)`、`finish_registration(kind, payload)`。RegistrationKind 为 Device/ContentKey；Profile 保存 RegistrationIdentity、可选 RegisteredIdentity、GuestCookies 和 KeyBinding。GuestCookies 仅包含 ttreq/store-region/store-region-src；KeyBinding 包含 device_id、key_version 和原始配套注册响应，私密字段不实现 Debug。

- [ ] 先测试独立目录、写入后恢复、重复 begin 被拒绝、成功 finish 可恢复、身份不匹配拒绝、进程中断留下 pending；实现骨架后观察失败。
- [ ] 使用文件锁、私有权限和临时文件原子替换保存。begin 在发送 POST 前持久化；finish 仅在完整有效响应验证后执行，不删除不确定 pending。
- [ ] 解析多个 Set-Cookie，只保存 SDK 对应三个游客字段，忽略无关 Cookie，不复制账户会话。
- [ ] 用临时测试目录验证 Unix 0600/目录权限；检查错误及 Debug 输出不包含合成私密标记。
- [ ] 运行 `rtk cargo test --locked --test novel_protocol_profile`。

## Task 6: Exact-Byte Transport and Read-Only Responses

**Files:** Create `transport.rs`，`tests/novel_protocol_transport.rs`。

**Interfaces:** `Transport::execute(&self, request: PreparedRequest) -> Result<WireResponse, ProtocolError>`。PreparedRequest 含 method、最终 URL、headers、body；WireResponse 含 status、body 和游客 Cookie 解析所需的 Set-Cookie。测试注入 loopback transport，不在生产配置开放任意主机。

- [ ] 写本地服务器测试：保序 query、准确 POST 字节、Host、Content-Length、允许的 Cookie、响应限额、超时、拒绝重定向和 POST 不重试。测试服务器统计实际连接/请求，不只断言 mock 调用。
- [ ] 生产只允许批准的两个 HTTPS 主机及 register、目录、chapter、registerkey 路径；拒绝凭证 URL、账户认证头和来源不明的 Cookie。
- [ ] 客户端连接超时 10 秒、总请求超时 30 秒、重定向 none、重试 never、响应最大 8 MiB。TLS 验证开启；签名后不补充会改变签名语义的业务头。
- [ ] 区分非 2xx、空响应、无效 JSON、业务码和大小错误；读取响应 Cookie 后不得将值记录到日志。
- [ ] 运行 `rtk cargo test --locked --test novel_protocol_transport`；服务端必须观察到每次 POST 仅一次。

## Task 7: Novel Client and Existing Key Registration Protocol

**Files:** Create `client.rs`，`tests/novel_protocol_client.rs`，完善公共类型。

**Interfaces:** `NovelClient::open(root: &Path) -> Result<NovelClient, ProtocolError>`；`prepare_guest()`；`catalog(book_id)`；`chapter(book_id, item_id)`；`register_content_key(wrapping_key: &[u8; 16])`。EncryptedChapter 含 content、key_version、compress_status、crypt_status、text_type 和原始响应；不包含明文。注册返回 KeyBinding，并与 profile 的 device_id 一致。

- [ ] 固定合成响应验证目录条目，不把 500 条当成总数；章节拒绝 content 为空、无效 Base64、crypt_status=2、缺失 key_version、未知压缩/文本状态；对应骨架观察红色失败。
- [ ] 移植 SDK 的游客注册头、设备参数及 anonymousHeaders/Cookie 流程。先恢复有效 profile，不通过自动设备重注册绕过失败。
- [ ] 目录 GET 使用 book_id/book_type=0/need_version=false；章节 GET 使用 book_id/item_id/key_register_ts=0，路径无末尾斜杠，不添加旧后端 req_type/unlock_mode。
- [ ] 按已验证 Go key probe 和现有 Rust `identity.rs` 的正常协议构造 key 注册请求：设备 ID 小端、填充、ASCII hex IV、AES-CBC、Base64、keyver=1；签名实际 JSON 字节。
- [ ] 首次挑战可在明确提供 wrapping key 的探针流程中受控注册一次；结果不确定时保留 pending，不自动重试。已注册同一版本正常读取不再次 POST。
- [ ] 使用真实实现配合本地模拟服务器完成设备注册→Cookie→目录→挑战→密钥注册→密文→第二次 GET 的端到端测试；第二次设备/密钥 POST 计数必须为零。
- [ ] 运行 `rtk cargo test --locked --test novel_protocol_client`，不调用 `crypto::decrypt_chapter`。

## Task 8: Pure Rust Probe and Real Retrieval Acceptance

**Files:** Create `examples/probe_novel_rust.rs`，更新 `docs/evidence/chapter-rea-investigation.md` 和设计检查清单。

**CLI:**

```text
cargo run --locked --example probe_novel_rust -- PROFILE_DIR OUTPUT_DIR BOOK_ID
cargo run --locked --example probe_novel_rust -- PROFILE_DIR OUTPUT_DIR BOOK_ID --register-key WRAPPING_KEY_FILE
```

注册选项仅在明确需要首次内容密钥注册时使用；读取现有 wrapping key 不覆盖原文件。输出目录保存 encrypted-chapter.json、配套 key 响应及脱敏摘要，权限 0600。

- [ ] 写 CLI 输入测试：缺少参数、错误选项、非独立 profile、错误 wrapping key 长度、pending 阻断和私密信息不泄漏。
- [ ] 实现 CLI，日志只输出 HTTP 状态、字节数、密文长度、crypt_status 和版本是否匹配，不输出实际身份、Cookie、密钥或全文。
- [ ] 跑离线全部相关测试和 `rtk git diff --check`，只检查本次新文件格式；已有全仓格式问题不顺带修复。
- [ ] 第一遍显式真实验收使用书籍 `6796531601942514691` 和新独立 Rust profile；必要时受控完成一次密钥注册，要求有效非空密文和匹配版本。失败必须按实际状态记录，不宣称完成。
- [ ] 第二遍复用同一 profile，不带 --register-key，要求再次取得有效密文且无设备/内容密钥 POST。正文长度不强制等于 Go 的 6060。
- [ ] 检查 Rust 运行不调用 Go、Java、Android 或外部签名；Go 基准的存在只用于开发比较。
- [ ] 保存脱敏证据，注明 Go/Rust 各自身份隔离及配套密钥；只在两次真实验收通过后宣布第一阶段完成。

## Self-Review and Execution Checkpoints

- [x] 每个设计模块有对应任务；注册、签名、会话、密钥、大小/超时/重定向、私有文件和真实验收均已覆盖。
- [x] 接口名称在相邻任务保持一致；ProtocolError 和状态类型由 types/profile 定义，调用方不复用旧后端身份。
- [x] 未将已有阅读器接入、视频或解密重写混入第一阶段。
- [ ] 第一批执行 Task 1–2 后检查对照结果；不跳过失败直接继续签名。
- [ ] 第二批执行 Task 3–4 后检查完整固定签名；不能只检查头字段。
- [ ] 第三批执行 Task 5–7 后检查离线状态机和 POST 计数。
- [ ] 最后执行 Task 8，依据真实证据决定完成或阻塞。
