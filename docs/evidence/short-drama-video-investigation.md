# 短剧视频接口调查（2026-12-17）

## 结论与边界

已定位原版 App 使用的短剧播放模型接口，但尚未验证桌面端能够取得并播放视频。没有取得可用媒体 URL，也没有完成媒体字节读取测试。不能把接口存在或发出了请求当成调用成功。

目标 APK：`hongguo-7-4-3-32.apk`，包名 `com.phoenix.read`，SHA-256：`9e2dc80856f088e2f1184a13d05b0912931e5ddb54559f8a35f71131e7b3c141`。

## 实际请求观察

在现有模拟器中只读观察原版 App 的 Retrofit `Request.getUrl`，进入“真人剧”并切换内容，观察到：

- `POST https://reading.snssdk.com/novel/player/video_model/v1/`
- `POST /novel/player/multi_video_model/player/v1`
- `POST /novel/player/multi_video_model/preload/v1`
- `POST /novel/player/multi_video_detail/preload/v1`

同一条业务请求可能先出现无公共参数的 URL，后出现追加公共参数的 URL，不能按观察次数计算真实 HTTP 请求次数。公共参数包括版本、设备身份、`cdid`、`klink_egdi` 和其他运行时参数。观察点位于 Java 请求对象层，不证明最终签名、请求体、HTTP 状态或响应正文。

请求原始 URL 仅保留在权限为 `0600` 的临时文件中；本文不记录设备 ID、令牌、签名或带鉴权的媒体链接。尝试进一步观察请求体和视频模型未取得有效样本，不能据此判断服务器没有返回视频。临时观察进程已停止，设备上的临时 Frida 服务已移除。

## REA 静态证据

1. `ShortSeriesImpl.loadVideoModel` 委托给 `com.dragon.read.component.shortvideo.impl.v2.data.b.d`。
   - Evidence：`ev_2b3f57f39326f0d1ee5317f03ad1ae60a54100fdfed1115dee7651215ab4c869`
2. `b.d` 和 `b.e` 可从内存、磁盘、离线数据或网络加载视频模型，网络分支调用 `b.i`。因此单张播放画面不能证明新的网络调用成功。
   - Evidence：`ev_da53583dc7c74a695cafcdd993c5518eb24fd43ecbff0fb5bd23787f3ada8dc8`
   - Evidence：`ev_492b28d02735d2ce37439c638539e2c5eb89d5db0d092a3a1c4feca99aa5541e`
3. `seriessdk.com.dragon.read.saas.rpc.model.GetVideoModelRequest` 有 `videoId`、`videoContentType`、`bizParam`、`novelCommonParam`、`mixedVideoIdMap` 字段。字段定义不等于实际 JSON 编码、必填条件或运行时取值。
   - Evidence：`ev_970a00076c8f4a97dcccf02d0e386f78b80e5c14241d816a7775a7cad0adbd0e`
4. `GetVideoModelResponse.data` 类型为 `SaaSVideoModelData`；后者包含 `mainUrl`、`backupUrl`、`videoModel`、`expireTime`、`playAuthToken`、`isTrialVideo`、宽高和预加载信息。
   - Evidence：`ev_6b54eef0e84b6c7ede5db1b33a58baeb82e1ab50d225cb07da55ecc00f696cec`
   - Evidence：`ev_7e1004022bb61aa4ef0d7be69a95bcb75d7b6365f102d094a4e66be7a6689fb7`

独立的只读 DEX 注解扫描也发现 `seriessdk...rpc.d$a.getVideoModelRxJava` 的 `RpcOperation` 为 `$POST /novel/player/video_model/v1/`。旧的 `com.dragon.read.rpc.rpc.c$a` 则声明 GET `/reading/bookapi/video_tab/video_model/v:version/`。不能把旧 GET 接口当作当前原版短剧主播放接口。

## 尚需验证

- 同一条原版短剧请求的准确请求体、最终请求头和响应业务码。
- 用桌面端自己的身份、签名器发出同结构请求，是否能拿到有效播放模型。
- 对返回的媒体地址进行有界读取，确认获得视频数据，而不是仅有地址、封面或缓存画面。

本次未新增桌面短剧功能，也未更改正式身份、密钥、签名器或请求构造。

## 独立 App 可行性实测

验证标准为：自有程序独立获取播放模型 → 读取媒体 → 解码/播放；不把原版 App 的播放画面或转发链接作为全链路通过证据。

### 补齐请求样本

- REA 确认 `uu4.b.a` 构造 `bizParam`，设置平台、清晰度、ID 类型或内容类型、来源、设备等级和 DNS 选项，然后委托 `ShortSeriesApi.getRequestManager().g`。
  - Evidence：`ev_818f90ab540a98e04b9589d3aa0d8cef91d887b28ed6ebca8d6816c310329c2f`
- `ShortSeriesImpl.getRequestManager` 返回 `wb5.s0`；后者的 `g` 可委托宿主实现，否则调用 SaaS `getVideoModelRxJava`。
  - Evidence：`ev_333c9779830087a77a13a8b248aef4418d9edf6f9da9c12f29f6aaaec33392ca`
  - Evidence：`ev_6ea9dd657faa5e5f099586ecddbc7b7a0cc3a2f18d545d217611ded90b0339a5`
- 原版中切换“焕心”的不同集数，临时只读观察 `Request.getBody`，取得 `TypedByteArray` 请求体：215 字节，gzip 魔数 `1f8b0800`，MIME 为 `application/json; charset=utf-8`。解压后包含 `biz_param`、`content_type`、`video_id`。
- 普通 Gson 导出的 POJO 将部分枚举编码为字符串；实际线上请求将其编码为数字。因此 POJO 导出不能当作精确请求体。后续测试使用实际请求体解压后的 JSON，而非猜测的 ID 或最简请求。
- 实际样本的 `biz_param` 包含 `video_platform=3`、`source=4`、`device_level=2`、`need_all_video_definition=true`、`need_mp4_align=false`、`use_os_player=false` 等，`content_type=1`。未公开真实视频 ID、签名、设备身份或令牌。

### 自有桌面程序结果

使用 `examples/probe_short_video.rs`，保留桌面自己的现有身份与签名器，不进行注册、不修改正式数据、不重试：

| 输入与传输 | 实测结果 |
| --- | --- |
| 实际请求体解压后的 JSON，普通 API 传输 | 空响应，未取得播放模型 |
| 同一 JSON 重新 gzip，按发送字节生成 MD5 stub 并签名，直连 | HTTP 200，正文 0 字节 |
| 同上，使用模拟器同款本机 HTTP 代理 | HTTP 200，正文 0 字节 |

可复测命令：

```sh
cargo run --locked --example probe_short_video -- REQUEST_BODY.json
cargo run --locked --example probe_short_video -- REQUEST_BODY.json --gzip
HG_VIDEO_PROBE_PROXY=http://127.0.0.1:7890 cargo run --locked --example probe_short_video -- REQUEST_BODY.json --gzip
```

`--gzip` 仅为 example 中的独立传输实验，不改变正式 `ApiClient` 禁止请求压缩的行为。签名后不改 URL、头或请求体；保留 TLS 验证、关闭重定向/重试并限制响应大小。

**当前判断：全链路未通过。** 现有自有调用方式在获取播放模型阶段失败，未进入媒体读取或解码测试。这不是证明所有自有 App 都不可能实现，也不是证明只需补设备 ID。最终公共参数、native 签名/运行时状态与原版的等价性仍未建立；原版是否成功返回同条请求的模型也未在本次响应观察点确认。

临时观察脚本已卸载、会话已分离，设备上的临时观察服务已移除。原始请求体仅保留在权限为 `0600` 的本地临时文件中。

## open-apex-drama 参考实现与隔离实验

参考版本：`open-apex-drama@55f81503dcd73817b838b824f72fa4c060c31184`，其 SDK 为 `openhongguo@b6504425279a0a22714649d38e53825459f78063`。这里只读分析源码，并在独立临时目录中运行自有实验程序；没有调用其公开远程签名服务，也没有发送身份或请求体给该服务。

### 已确认的源码差异

- 项目配置默认选择 `v5`，SDK 使用 `api5-normal-sinfonlinea.fqnovel.com` 上的 `/novel/player/multi_video_model/player/v1`。请求包含 `mixed_video_id_map`、`dr_scene=player` 和 gzip 编码的业务参数，不是我们的单视频接口及其请求结构。
- 默认远程 signer 的 `/feature-hash` 接收 URL 与实际请求体字节。它提供的 Java 实现取得 `0x04000002` 返回的 SDK handle，并通过 `0x02000006` 与实际 body 取签名；我们的正式 sidecar 使用 `0x03000001`、注册回调 handle 和头数组。不能把两个入口产生的签名视为等价。
- 参考 signer 还默认改写 `x-medusa` 中一处模拟器设备状态。其作者称状态 `377` 导致空正文，而真机状态为 `369`；这是作者的解释，不等于我们已确认的服务器规则。
- 参考 SDK 在 `ResolvePlayback` 中先调用 `ensureSearchGuest`。`loadOrRegister` 使用带 `req_id`、`tt_data=a` 的二进制注册请求，保存响应 Cookie 中的 `ttreq`、`store-region`、`store-region-src`；播放请求在档案有票据时携带这些 Cookie。我们的注册解析与身份存储没有保留这套 Cookie。缺口成立，但尚未证明它就是空正文原因。

相关源码（均为上述固定 SDK 版本）：

- [`sdk/media.go:58–129`](https://github.com/Sxuan-Coder/openhongguo/blob/b6504425279a0a22714649d38e53825459f78063/sdk/media.go#L58-L129)
- [`internal/protocol/playback_v5.go:26–96`](https://github.com/Sxuan-Coder/openhongguo/blob/b6504425279a0a22714649d38e53825459f78063/internal/protocol/playback_v5.go#L26-L96)
- [`sdk/client.go:313–414`](https://github.com/Sxuan-Coder/openhongguo/blob/b6504425279a0a22714649d38e53825459f78063/sdk/client.go#L313-L414)
- [`sdk/catalog.go:238–249`](https://github.com/Sxuan-Coder/openhongguo/blob/b6504425279a0a22714649d38e53825459f78063/sdk/catalog.go#L238-L249)
- [`MetasecEmulator.java:110–179`](https://github.com/Sxuan-Coder/openhongguo/blob/b6504425279a0a22714649d38e53825459f78063/signer/src/main/java/com/openhongguo/signer/MetasecEmulator.java#L110-L179)
- [`MetasecEmulator.java:852–1005`](https://github.com/Sxuan-Coder/openhongguo/blob/b6504425279a0a22714649d38e53825459f78063/signer/src/main/java/com/openhongguo/signer/MetasecEmulator.java#L852-L1005)

### 原生签名隔离实验

参考资源与本机 `.so` 的大小及 Git blob 摘要相同；本机 SHA-256 为 `c6831ab265a0cb76dacfa3b7041e9ea0f706490106a74e12f39058671cc14fe3`，不是只比对文件名。

实验目录：`/private/var/folders/ty/lylqjp495yz68yv3l69vn5n00000gn/T/opencode/hg-status-observe-wbqdliv3`。复制 sidecar 与正式数据到该目录，正式身份、密钥、runtime 配置和 jar 未替换。

1. 在原入口上只读观察参考实现的原生位置，三次签名均命中标记，但没有发现其完整状态字节模式，未据此盲目改写。
2. 隔离 sidecar 取得独立 SDK handle，补上实际观察到的 `Long.valueOf` JNI 回调，以完整桌面请求 URL 调用 `0x02000006`；得到六种签名头，并观察到完整 `377` 模式。
3. 加入可关闭的精确状态改写，单元测试先失败后通过。线上实验日志确认每次实际改写一处，而非只安装了 hook。
4. 显式调用参考实现的设备 ID setter 会触发 SDKMonitor 初始化回调；REA 静态源码表明它涉及真实监控初始化。没有以猜测的成功返回值替代该回调。下表使用原有配置中的 ID、未额外执行此 setter 流程，因此仍不等价于参考实现全部初始化行为。

| 隔离调用 | 状态改写 | 实测结果 |
| --- | --- | --- |
| 章节接口，独立 SDK handle + 新签名入口 | 关闭 / 开启 | 两者均空响应，章节未恢复 |
| 单视频接口，实际捕获的完整请求 JSON + gzip + body 送入签名 | 关闭 / 开启 | 两者均 HTTP 200，正文 0 字节 |
| V5 批量播放接口，参考 body 结构与公共参数顺序 | 关闭 / 开启 | 两者均 HTTP 200，正文 0 字节 |

V5 使用此前原版请求中捕获的真实、19 位数字剧集 ID，没有使用仓库的虚构 fixture ID。设备 ID、安装 ID 和 `cdid` 来自同一份桌面身份；设备描述沿用桌面模拟设备配置。没有补齐参考 SDK 的匿名访客 Cookie、完整原生环境或全部初始化过程。故这些结果证明“已测试的局部移植不够”，不能证明参考项目本身当前不可用。

单视频与 V5 开启改写的聚合日志都确认：原生标记命中 1 次、完整 `377` 模式 1 处、实际改写 1 处、内存读取失败 0 次。仍未取得播放模型、媒体地址或媒体字节，独立播放验证未通过。

**后续应验证完整访客档案、注册 Cookie 与原生初始化链路，而不是把改状态、换路径或复制设备 ID 单独当作修复。** 若要进一步采用 SDK，需要在隔离环境中验证完整链路，并在得到模型及媒体读取证据后再修改正式程序。
