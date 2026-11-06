# Detail and catalog API contract — live verification

## Result (2026-11-06 UTC)

**Task 1 gate satisfied:** independently signed desktop GETs returned HTTP 200,
integer `code=0`, nonempty book metadata and chapter rows for two existing books.
All calls reused the saved M0 desktop identity. No registration or POST was run.
Only structural metadata and the explicitly permitted public verification fields
were retained; raw response bodies remained in memory.

| Book ID | Title | Author | Detail | Catalog | Rows | First / last item ID |
|---|---|---|---|---|---|---|
| `7520196476979399705` | 让你出狱，不是让你医武双绝 | 梁七少 | 200 / 0 | 200 / 0 | 1,429 | `7520577261032983614` / `7704712112269970494` |
| `7430102922739862553` | 碎苍天 | 喜欢二次元的宅熊 | 200 / 0 | 200 / 0 | 684 | `7435921796035002942` / `7679487885816381977` |

The second ID came from the existing local `0/reading_db_0` SQLite table
`t_video_history_record.book_id` (read-only query), then was confirmed by live
detail and catalog. It was not fabricated. A prior related-audio candidate
`7645284470072806425` returned a catalog business failure and was not counted as
the second successful book. No corpus scan was performed.

## Observed request contract

| Endpoint | Method | Exact path | Endpoint query used |
|---|---|---|---|
| Detail | GET | `/reading/bookapi/detail/v/` | `book_id=<existing ID>&book_type=0&need_version=false` |
| Catalog | GET | `/reading/bookapi/directory/all_items/v/` | `book_id=<existing ID>&book_type=0&need_version=false` |

Host: `https://reading.snssdk.com`. DEX path templates end in `v:version/`;
the empty replacement (`v/`) succeeded. DEX serializer snake-case keys and
defaults were supplied in the task handoff; nullable `directory_source` was
omitted. No request body. These are **sufficient tested queries**; necessity of
each parameter was not tested by omission and should not be claimed.

Common parameters follow the previously working M0 helper:
`device_platform=android`, `os=android`, `ssmix=a`, fresh millisecond `_rticket`,
`channel=huawei_8662_64`, `aid=8662`, `app_name=novelread`,
`version_code=74332`, `version_name=7.4.3.32`,
`device_type=sdk_gphone64_arm64`, `os_api=34`, `os_version=14`,
`host_abi=arm64-v8a`, and existing identity fields `device_id`, `iid`.
Identity values are deliberately absent here.

Input headers are `User-Agent: com.phoenix.read/74332 (Linux; Android 14)` and
`Accept-Encoding: identity`; M0 signs each exact URL and supplies the security
headers immediately before curl sends that URL. TLS verification stays enabled,
using the local trusted CA file. There are no redirects or automatic retries.

## Response shapes

### Envelope and detail

Both successful detail responses have exactly these observed root members:

```text
$                         object
$.code                    integer (0)
$.message                 string (value not retained)
$.data                    object (book fields directly here)
```

Core detail fields are strings, including seemingly numeric values:
`book_id`, `book_name`, `author`, `author_id`, `book_type`, `abstract`,
`thumb_url`, `thumb_uri`, `word_number`, `serial_count`, `creation_status`,
`update_status`, `first_chapter_item_id`, `second_chapter_item_id`,
`last_chapter_item_id`, `first_chapter_title`, `last_chapter_title`,
`last_chapter_update_time`, `related_bookids`, `related_audio_bookids`,
`related_audio_book_id`, `score`, `category`, `category_v2`, `tags`.
Do not treat string-encoded values as JSON numbers or booleans.

Other structural detail observations:

- `hide_listen_ball`: boolean.
- `ai_character_cards`, `directory_tags`, `title_page_tags`: null in both books.
- `read_count_show_strategy`: empty object in both books.
- `author_info`: object. Common boolean members `can_follow`, `is_author`;
  integer members `gender`, `profile_gender`, `relation_type`; string members
  `author_role`, `description`, `encode_user_id`, `user_avatar`, `user_id`,
  `user_name`.
- Known-book author additionally has boolean `is_cp`. Second-book author has
  booleans `has_medal`, `is_cancelled`, `is_official_cert`, `is_vip`, integers
  `ugc_read_book_count`, `user_type`, strings `fans_schema`, `follow_schema`.
- Ancillary book-field membership varies between the books. Numerous additional
  publishing, pricing, visibility, color, statistics and promotion fields are
  strings; no assumption that these are required is justified. The probe emits
  the complete sanitized path/type union for each response, including these
  fields, rather than putting them into an application model.

### Catalog

Both successful catalogs have root `code: integer`, `message: string`,
`data: object`, `ban_recover: boolean`. Inside `data`:

| Member | Known book | Second book |
|---|---|---|
| `item_list` | empty array | empty array |
| `item_data_list` | array of 1,429 objects | array of 684 objects |
| `book_info` | object | object |
| `additional_item_data_list` | null | null |
| `catalog_data` | null | array of 684 objects |
| `origin_chapter_ad_status` | integer | integer |

Every observed `item_data_list[]` row uses these types:

```text
item_id                 string
version                 string
title                   string
volume_name             string
chapter_type            string
first_pass_time         integer
chapter_word_number     integer
is_review               boolean
```

The second book's `catalog_data[]` rows contain `catalog_id`, `catalog_title`,
and `item_id`, all strings. The first book's null value demonstrates this is an
optional shape, not the primary chapter list. Consumers must read
`item_data_list`; treating empty `item_list` as an empty book is incorrect.

`book_info` contains the same core string metadata as detail but is a distinct
shape: `original_author_ids` is an array containing one integer;
`audio_enable_random_play` and `hide_listen_ball` are booleans;
`ai_video_aspect_ratio` is a JSON number; `para_match_infos` is null.
Additional string members include `real_chapter_order`, `sub_abstract`,
`use_square_pic`, and `isbn`. Detail-only `author_info` and
`read_count_show_strategy` were not present in catalog `book_info`.

### Pagination and errors

No cursor, `has_more`, next-page or page-token fields were observed in either
successful response. Both catalogs returned all observed chapter rows in one
request without a page query. This establishes single-response behavior for
these two books, not universal server-side completeness or future pagination.

The related-audio candidate's catalog request returned HTTP 200 and integer
`code=101104`. Exact observed error shape:

```text
$                         object
$.code                    integer (101104)
$.message                 string (not retained or interpreted)
$.data                    object
$.data.item_list           array, length 0
$.data.book_info           empty object
```

The probe classified it as `business`, not success. No detail business-error
shape was observed. Two detail attempts failed before HTTP with curl exit 35
(TLS handshake failure); no HTTP status or response shape exists for them.
The numeric business code alone does not establish its semantic meaning.

## Bounded request ledger

| Batch completion (UTC) | Book | Detail | Catalog |
|---|---|---|---|
| 12:46:54 | known | curl 35 | 200 / 0, 449,866 bytes |
| 12:48:04 | known (freshly signed retry) | 200 / 0, 30,859 bytes | 200 / 0, 449,872 bytes |
| 12:48:20 | related-audio candidate | curl 35 | 200 / 101104, 127 bytes |
| 12:48:41 | cached second book | 200 / 0, 33,062 bytes | 200 / 0, 315,094 bytes |

Eight signed GETs total. Six HTTP responses, two transport failures. No raw
bodies, response headers, device identifiers or signature values were saved by
this probe. Sanitized path/type/count snapshots are retained in the external M0
research directory (`task1-*-sanitized.json`). Sensitive-looking subtrees are
excluded by field-name filtering, and scalar response values are excluded
except numeric business codes and the allowlisted public book/chapter metadata.

## Reproduction and tests

Configure `HG_M0_DIR` to the existing external M0 directory;
`HG_IDENTITY_FILE` optionally overrides its existing `desktop-identity.json`;
`HG_CA_CERT` selects the local trust bundle. No default identity is generated.

```sh
rtk proxy python3 tools/probe_detail_catalog.py --book-id 7520196476979399705 --book-id 7430102922739862553
rtk proxy python3 -m unittest tools.test_detail_catalog_contract -v
rtk proxy python3 -m unittest discover -s tools -v
```

The tool locks its exchange directory, uses mode-0600 input files, suppresses
signer stdout/stderr, rejects unsupported endpoints, and restores the original
exchange files in `finally`. Curl receives credentials through stdin rather
than argv. Do not run independent M0 helpers concurrently: they do not honor
this tool's advisory lock. The subprocess adapter tests exercise request
construction, GET/TLS constraints, private-file restoration, and sanitized
success/business/shape/JSON/HTTP/transport paths without live service access.
