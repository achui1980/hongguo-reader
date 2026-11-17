# Ranking and default bookstore investigation — 2026-11-17

## Evidence boundary

Static observations came from a read-only DEX table/annotation parser against
`hongguo-7-4-3-32.apk`, SHA-256
`9e2dc80856f088e2f1184a13d05b0912931e5ddb54559f8a35f71131e7b3c141`.
These are ordinary local parser observations, not REA/JADX decompilation evidence.
Live GET requests reused the existing identity and MetaSec sidecar with isolated
temporary signer state and verified TLS. No device was registered. Responses
remained in memory; credentials, tracking fields and signed image URLs are omitted.

## Default “全部 + 热门”

`/reading/bookapi/new_category/landing/v/` with no category ID, and the previously
tested category ID 0, returned business code 100103. Its meaning is unconfirmed.
Consequently, the desktop “全部” entry is explicitly a local federation rather
than a claim to enumerate the entire service.

Requests use the existing novel parameters `genre_type=0`, `query_gender=1`,
`limit=8`, `book_status=2` and `sort_by=24`. Categories 7, 6, 9, 16, 258, 259 and
511 each returned code 0 and eight books. Categories 512 and 1141 returned code
101116 for this hot-sort combination; the code's meaning is unknown. They remain
available as individual categories and participate in comprehensive, non-hot mode.

The aggregate interleaves category results, deduplicates book IDs, retains each
server cursor, and commits a batch token only after all constituent pages pass
validation. It does not impose a fabricated cross-category ranking. The real
Worker acceptance test loaded two default aggregate batches successfully.

### Broader genre coverage

The connected category table now also includes 都市 `1`, 悬疑 `10`, 古风世情
`1139` and 古代言情 `5`, ahead of the fantasy subcategories in the navigation.
All four returned code 0 and eight novels at both offsets 0 and 8 with the
same `query_gender=1`, `sort_by=24` parameters used by the desktop client.
古风世情 was additionally identified from novel category metadata, rather than
assuming that every search-trend keyword is a category. Popular federation now
uses eleven categories; comprehensive mode uses thirteen. The expanded real
Worker two-batch acceptance test passed. One earlier attempt returned 101116;
subsequent individual checks and the aggregate test succeeded, so transient
service failures remain visible and explicitly retryable rather than being
silently treated as empty categories.

## Actual ranking-related interfaces

DEX RPC annotations in `classes9.dex`, `com.dragon.read.rpc.rpc.c$a`, identify:

- `categoryDailyRankListRxJava`: GET `/reading/bookapi/category_daily_ranklist/v:version/`
- `getDetailBookRankRxJava`: GET `/reading/bookapi/detail/rank/v:version/`
- `searchRankListRxJava`: GET `/reading/bookapi/search/rank_list/v:version/`
- Sequence/random candidates under `/reading/bookapi/ranklist/`.

Request model annotations associate `rank_gender` and `category_id_list` with
category daily rank navigation; detail rank accepts `book_id`, `category`,
`category_id` and `query_gender`. The search-rank model declares no business fields.

### Observed live results

- Search rank, no business parameters: code 0, a cell named **番茄热搜榜** with
  50 search tags. Tags include generic queries and non-novel subjects, so this is
  a search-trend list, not a pure novel reading leaderboard.
- Category daily rank with `rank_gender=1` and category IDs: code 0, category
  navigation including 玄幻、都市、悬疑灵异、武侠. This response itself is not a book list.
- Detail rank with `book_id=7297316760233970688`, `category_id=7`,
  `query_gender=1`: code 0 and real novels including 九星霸体诀 and 极限武尊.
  `recommend_info` contains rank values, but the precise leaderboard name,
  ranking metric, scope and pagination have not been established.
- Sequence without business parameters: code 100103, no usable list.

**Conclusion:** the original APK and service do have ranking-related features.
There is sufficient evidence for search trends and a ranked book response, but
not yet a verified contract for a named global reading leaderboard.

## Desktop search-trend entry

The top navigation now includes **热搜**. It loads the search-rank endpoint,
displays the returned cell title, preserves entry order, and retains only public
keyword/heat fields. Selecting an entry starts the normal keyword search.
Refresh and explicit retry use the existing generation-gated worker pipeline.
The live `trends_load_and_selected_keyword_searches` acceptance test passed:
load the named trend cell, then search its first keyword. No global novel-reading
leaderboard is implied by this entry.
