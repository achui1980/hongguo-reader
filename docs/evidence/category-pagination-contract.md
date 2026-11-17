# Category browsing and pagination — live verification

## Result (2026-11-16)

Signed desktop GETs returned real novel lists for two categories through
`/reading/bookapi/new_category/landing/v/`. Two successive pages in category 6
each returned eight books, with no overlapping book IDs. A completed-books / hot
combination also succeeded. One category-7 result was independently checked
against the existing detail endpoint, with matching book ID and title.

These are bounded observations, not proof of an exhaustive novel inventory or
all categories and filters. Production browsing code has not been implemented.

## Evidence method

- Artifact: local Hongguo 7.4.3.32 APK, SHA-256
  `9e2dc80856f088e2f1184a13d05b0912931e5ddb54559f8a35f71131e7b3c141`.
- Static inspection: a temporary, read-only DEX parser inspected RPC operation
  annotations and request serialization names. This was ordinary local script
  inspection, not a REA/JADX decompilation or a runtime observation of the APK.
- Live inspection: a temporary Python probe used the existing Java/Unidbg signer,
  stable local runtime assets and saved desktop identity. Each exact URL received
  a fresh signature. A separate temporary signer-state directory avoided sharing
  the running reader's signer state. No new device was registered.
- HTTPS certificate verification remained enabled using the configured CA.
  HTTP timeout was 30 seconds; response admission was 8 MiB. Responses stayed in
  memory. Only structural observations and public book/category metadata are
  recorded here; identity values, signatures and raw responses are absent.
- Probe scripts were temporary investigation tools, not repository dependencies.
  This report records observations rather than a portable raw-response archive.

## Sufficient tested request

Host: `https://reading.snssdk.com`.

```text
GET /reading/bookapi/new_category/landing/v/
category_id=6
genre_type=0
query_gender=1
offset=0
limit=8
```

The DEX RPC operation uses `v:version/`; empty substitution (`v/`) succeeded.
The parameters above are sufficient for the tested requests; their individual
necessity was not established by omission testing.

Common parameters and input headers follow the existing detail request contract:
Android platform / OS, `ssmix=a`, fresh millisecond `_rticket`,
`channel=huawei_8662_64`, `aid=8662`, `app_name=novelread`,
`version_code=74332`, `version_name=7.4.3.32`,
`device_type=sdk_gphone64_arm64`, `os_api=34`, `os_version=14`,
`host_abi=arm64-v8a`, and saved `device_id` / `iid`.
Input headers include `User-Agent: com.phoenix.read/74332 (Linux; Android 14)`,
`Accept-Encoding: identity` and `Accept: */*`.

## Observed response and pagination

All successful requests below returned HTTP 200 and integer `code=0`.

```text
$.data                       object
$.data.book_info             array of book objects
$.data.offset                integer: next observed offset
$.data.has_more              boolean
$.data.category              object
$.data.rule                  object
```

Book fields include `book_id`, `book_name`, `author`, `abstract`, `thumb_url`,
`creation_status` and `word_number`. Numeric-looking book values are commonly
strings; observed `genre_type` values were the string `"0"`.
Do not reuse the older category-list response types for this endpoint.

| Request | Category returned | Books | Next offset | Has more |
|---|---|---:|---:|---|
| Category 6, offset 0, limit 8 | 奇幻 | 8 | 8 | true |
| Category 6, offset 8, limit 8 | 奇幻 | 8 | 16 | true |
| Category 6, offset 0, `book_status=0`, `sort_by=24` | 奇幻 | 8 | 8 | true |
| Category 7, offset 0, limit 8 | 玄幻 | 8 | 8 | true |

The first two pages had zero book-ID overlap. The second request used the
server-returned offset, rather than an assumed page-number conversion. End of
pagination, stable ordering across time and behavior during concurrent catalog
updates were not tested.

Public examples from the first category-6 page:

| Book ID | Title | Author |
|---|---|---|
| `7582902438680611865` | 在异世界肝熟练度的魔女 | wuyiuK |
| `7578123553401228350` | 序列：禁忌学者 | 三条河 |
| `7374039590476205118` | 从北境开始的领主之路 | 狗苍云白 |

Category 7 returned `7297316760233970688`, 《丹经，丹道，丹圣！》.
A subsequent `GET /reading/bookapi/detail/v/` with that ID,
`book_type=0&need_version=false` returned the same ID and title. This establishes
list-to-detail compatibility for that result; its catalog and plaintext were
not re-tested in this investigation.

## Server-provided filtering rules

The category-6 response supplied these options:

| Rule | Observed labels and values |
|---|---|
| `sort_by` | 综合 `0`, 热门 `24`, 最新 `76`, 评分 `12` |
| `book_status` | 全部 `2`, 完结 `0`, 连载中 `1`, 今日更新 `3` |
| `word_type` | 全部 `0`, 100万字以下 `1`, 100万–300万 `2`, 300万以上 `3` |

The combined query `book_status=0&sort_by=24` returned eight books, all with
`creation_status="0"`, and `rule.sort_choose="24"`. This verifies the completed
status and acceptance of the hot-sort selection; it does not independently
prove the service's popularity ranking algorithm. Other rule options were
observed as declarations, not exercised as filters.

The response also supplied 29 `sub_category` options, including 全部 `0`,
玄幻 `7`, 奇幻仙侠 `259`, 西方奇幻 `1141` and 异世大陆 `512`.
Their request mapping and filtering behavior remain unverified.

## Other endpoints and unresolved navigation

- `GET /reading/bookapi/category/list/v/` returned 13 legacy `{id,name}` rows:
  现代都市 1, 异世玄幻 2, 官场职场 3, 魔法奇幻 4, 武侠世界 5,
  仙侠修真 6, 历史穿越 7, 军事战争 8, 悬疑灵异 9, 科幻末世 10,
  游戏电竞 11, 体育竞技 12, 二次元 13.
  **These IDs are not interchangeable with landing IDs:** landing 6 returned
  奇幻 and landing 7 returned 玄幻. Do not combine these namespaces.
- `/reading/bookapi/category/newlist/v/` returned business code `101101` for
  the tested empty / gender / genre parameter combinations. Its meaning is
  unknown; no usable category list was established through this endpoint.
- `/reading/bookapi/category/newbooklist/v/` and the older `booklist/v/`
  returned successful but empty lists for the tested category-1 query
  (`genre_type=0&start_index=0&limit=8&need_rule=1`). Older-list `has_more`
  was a string, unlike landing's boolean. An empty successful response is not
  evidence of a complete inventory or a working novel-browsing route.
- `/reading/bookapi/new_category/front/v/` returned empty category cells
  without the tested newer tab arguments. With `new_category_tab=1` or `8`,
  `sub_category_tab=1&category_new_page_715=1&need_hot=1`, it returned category
  cells whose deep links declared `VIDEO_GENRE_TYPE` and gender 2. Those cells
  cannot be treated as the novel navigation tree. Static enum labels alone
  did not establish the returned media type.
- Landing with `category_id=0` returned business code `100103`, `data=null`.
  Its meaning is unknown. A universal “all novels” query is not verified.

## App integration boundary

The HTML mockup's browsing interaction is feasible with the tested landing
route: category selection → paged novel cards → existing detail flow.
Implementation should keep category IDs bound to their source contract, use
server-provided rules, reset pagination on a category/filter change, follow
returned offsets, and stop on `has_more=false`. Request failures and empty
results need separate UI states. Deduplicate IDs when appending pages without
claiming a stable global result set.

A complete dynamic novel-category navigation source and a cross-category
“all books” feed remain open. The mockup's “全部” label must not imply a verified
complete catalog. Search pagination is also separate and unverified by these
category tests. This investigation changes documentation only; native search,
bookstore UI and production list parsing still require implementation.
