# Hongguo comic module — static analysis

## Scope and artifact

This pass analyzes the manga/comic implementation in the local
`hongguo-7-4-3-32.apk`, without launching it or making network requests.
The SHA-256 is
`9e2dc80856f088e2f1184a13d05b0912931e5ddb54559f8a35f71131e7b3c141`,
matching the APK identity recorded by the novel-analysis documents. JADX
headless MCP 0.8.0 parsed 153,035 classes. The package is
`com.phoenix.read`, version `7.4.3.32` / `74332`.

The focus is the standard comic detail/reading path. Class-name matches also
show separate AI-comic, motion-comic, ranking, comments and bookstore-holder
code; those side paths are not fully traced here. All behavior below is static
code evidence, not proof of runtime execution or a live server contract.

## Main finding

The comic reader is a distinct image-page pipeline, not the novel chapter-text
pipeline documented elsewhere in this project. The Android integration hands
comic IDs and chapter state to a dedicated comic module; detail data is fetched
through a comic-specific RPC model, while chapter page content is read from the
comic data repository, decrypted/decoded, and projected into image-page objects.

## Entry points and module boundaries

- `NsComicModuleApi` exposes separate providers for comic bookstore dispatch,
  downloads, navigation, module pages, state handling, UI and configuration.
  `NsComicModuleApiImpl` supplies that integration surface. Evidence:
  `ev_60b162ee` and `ev_13e4239e`.
- `ComicNavigatorApi.startComicDetailPager` fills `enter_from` from the parent
  page when absent, reads `bookId`, starts a detail preload for a nonempty ID,
  timestamps the entry, and opens the `//comic_detail` route. Evidence:
  `ev_68a323a6`.
- `startComicReaderPager` accepts a bundle only when it has a `genre_type` that
  passes `BookUtils.isComicType`; it derives parent-page context, reads
  `bookId` and optional `comic_chapter_id_key`, and performs comic-specific
  preloading/state lookup. The using-node trace finds callers in the comic
  detail, widget and ViewModel packages. Evidence: retained method record
  `ev_bb9645cd` and reference trace `ev_9f99b22f`.
- The host detail UI is split between `ComicDetailActivity`,
  `ComicDetailFragment`, and `ComicModuleViewModel`; the reader library includes
  `com.dragon.comic.lib.view.ComicView` and the dynamic paging machine. These
  class inventories establish their presence, not the full UI behavior.

## Detail request and state flow

`ComicModuleViewModel.s1(bookId)` reuses a current detail object only when its
comic book ID matches; otherwise it launches `requestComicDetail`. Its response
handler `u1` accepts `code == SUCCESS` with non-null data, updates ViewModel
state and dispatches `PARENT_DISPATCH_DATA`. Empty data and non-success
responses are logged and surfaced through that state path. Evidence:
`ev_c90c6fca` and `ev_7d3acaf2`.

The request model is `ComicDetailRequest(bookId: long, lite: boolean)`;
the response contains `code`, `message`, and `data`. `ComicDetailData` separates
`bookData`, `comicData` (`ApiBookInfo`), and `recData`; `bookData` includes a
title and a list of book info. Evidence: `ev_8b42fad8`, `ev_893a970e`, and
`ev_2db63d16` (model field views).

`ComicDataRepo.g` rejects main-thread network reads, checks its comic-detail
cache, then selects cached or remote data according to repository source and
request flags. Successful responses are saved; one cache-hit branch also
starts a background refresh. The remote branch constructs the request from the
numeric book ID and the request's `lite` flag, then calls
`getComicDetailRxJava`. That API method is declared in the RPC interface, and
the static incoming-reference trace identifies two using classes in the comic
navigation and provider packages. Evidence: `ev_b465712a`, `ev_be821988`,
`ev_91fc3630`, `ev_e9782935`.

The detail endpoint's HTTP path, exact serialized wire format, and live response
were not established by this pass. Do not equate this RPC name with the novel
detail route from the existing novel report.

## Chapter and image-page data

`ComicCatalog` carries `chapterId`, `version`, `contentMd5`, `url`,
`loadType`, page data, and previous/next navigation handles. The reader's
`Comic` model tracks its catalog, progress and current/processed chapter-content
maps. Evidence: `ev_4de6b6cb`, `ev_39224ab9`.

`ComicDataRepo.f(bookId, catalog)` reads chapter records and associated
MD5-to-URL maps from its repository. For each `ComicChapterInfo`, it gets a key
by `keyVersion`, passes stored `content`, the key, compression flag, book ID and
chapter ID to the crypto component, then parses the resulting JSON as
`ComicChapterContentData`. That payload contains `encrypt`, `encryptKey`,
`itemId`, `picInfos` and `lowPicInfos`. The code fills image URLs by matching
each image's MD5 against the URL map, pairs normal and low-resolution image
records by index, and creates `EncryptImagePageData` entries for the reader.
Evidence: `ev_936022b1`, `ev_13730108`, `ev_bf8b0204`.

This establishes an encrypted/decoded image-page model and key-version-aware
local chapter read path. It does **not** establish the cryptographic algorithm,
remote image-fetch behavior, URL signing rules, image-cache policy, or how every
comic uses the same payload format.

## Follow-up: catalog loading and local image files

`HorizonCatalogViewModel.p1(comicId)` launches `prepareCatalog` on the IO
dispatcher. That coroutine calls the repository with request code `62`, the
comic ID, and a callback. When the returned `mn4.a` reports `a() == false` and
`f420681f == true`, its catalog map is dispatched immediately; the callback
also accepts later data only when its comic ID still matches the current
selection. The accepted map is wrapped as catalog state,
published to the widget, and dispatched to the parent as
`PARENT_CATALOG_READY`. This establishes the state/event handoff, but not the
server endpoint or the meaning of request code `62`. Evidence:
`ev_8e158d41`, `ev_422b5a8a`, `ev_faf69236`.

The call crosses `ComicDataRepo.e` into `on4.a.k1`; the inspected `on4.a`
declaration exposes that method as abstract. Its concrete implementation and
wire-level request remain unresolved. Evidence: `ev_1d8adc43`,
`ev_0e935b77`.

The image-page path is explicitly local-file aware. `ComicDBRepoImpl.e(bookId)`
reads a chapter row only when its stored status equals `3`, then loads image
records and their stored file paths. If an image status is not `3` and its file
does not exist, the method throws an `IllegalStateException`. `ComicDataRepo.f`
maps each content MD5 to that file path; `en4.b.a(path, false)` returns
`file://<path>` only when the path is nonempty and exists, otherwise null.
Normal- and low-resolution image records are then paired by list index to
build page objects. This confirms a local downloaded-file route in this
branch, not the remote image transport or its downloader. Evidence:
`ev_f37dccff`, `ev_df9ada12`, `ev_98f79811`.

## Additional comic surfaces observed

The class inventory includes comic bookstore holders for hot/infinite/rank/
history content, a comic download API, recommendation and comment models, and
AI/motion-comic components. These are bounded inventory observations only; their
request contracts and runtime activation were not investigated. Evidence:
class-search records `ev_559aa67d`, `ev_ad4804cf`, and
`ev_d9934864`.

## Relevance to existing novel analysis

The APK digest matches the novel-analysis artifact, so this is the same release.
The novel documents establish novel detail/catalog and text-decryption behavior.
This static comic trace instead reaches comic detail RPC and a chapter payload
that produces image pages. The two paths should remain separate in any
implementation or API model. The novel report's live endpoint contracts do not
by themselves establish comic endpoints.

## Runtime follow-up: one comic (2026-12-04)

On the Android 14 Pixel7 emulator, the installed app opened the comic
**妙手狂医** from the theater's 漫画 tab. The `ComicActivity` fragment arguments
reported `bookId=7012224788982664228` and `genre_type=110`. Its reader showed
the catalog, including first entry “我不是故意看到的”, and rendered the
chapter's artwork. The catalog UI reported 342 entries, including 340正文;
these are UI observations, not independently verified API totals.

The app's bounded process log recorded these host/path pairs around opening
the reader (21:36 local time):

| Host | Observed path |
|---|---|
| `reading.snssdk.com` | `/reading/bookapi/comic_tab/comic_detail/v` |
| `reading.snssdk.com` | `/reading/bookapi/directory/all_items/v` |
| `reading.snssdk.com` | `/reading/bookapi/directory/all_infos/v` |
| `reading.snssdk.com` | `/reading/reader/full/v` |
| `reading.snssdk.com` | `/reading/reader/comic/conf/v` |
| `reading.snssdk.com` | `/reading/reader/comic/item_tail/recommend/v` |

The same bounded log included requests to
`p3-reading-sign.fqnovelpic.com/novel-pic/...` during the reading session.
These log entries identify hosts and paths, not HTTP methods, query parameters,
responses or which image belongs to the displayed page. Temporal association
does not prove an individual endpoint produced the displayed chapter.
In particular, the `full/v` and directory paths overlap the novel flow, but
the comic request and response parameters, encryption and image handling must
be verified independently before reusing the novel client.

A consistent SQLite backup of the app's reader database exposed
`t_comic_detail_info`, `t_comic_download_chapter_info`,
`t_comic_download_item_info`, and `t_comic_read_progress_record`. A bounded
query for this title in the comic detail table returned no rows. This does not
contradict the displayed online chapter: the investigated local download branch
is not evidence that online reading populates that table. The SQLite backup
was inspected using a read-only local client because the connected REA SQLite
provider reported its Node.js runtime unsupported.

The screenshot and runtime logs establish the on-device rendering path only;
they do not establish that the desktop reader can render the comic.

## Desktop probe and image decryption

A signed desktop GET to `/reading/reader/full/v/` for book
`7012224788982664228` and first chapter `7012259784548155917`, using the
existing device identity and `key_register_ts=0`, `req_type=1`,
`unlock_mode=1`, returned HTTP 200 and `code=0`. The response had
`crypt_status=0`, `compress_status=0`, `text_type=1` and a locally cached
matching key version. The existing legacy AES-CBC chapter pipeline decoded
the content in memory as JSON with `encrypt=true`, a nonempty `encrypt_key`,
and 165 `picInfos` records containing image dimensions, MD5 and signed URLs.
This is one book and one chapter, not a general contract.

The REA trace of the base page class `hd2.q.getEncryptKey` finds two
image-stream adapters, which pass the input stream and page key to an injected
`dd2.g` implementation. The comic implementation delegates to
`comic.util.a`: it hex-decodes the key, takes the first 12 image bytes as the
nonce, and uses `AES/GCM/NoPadding` on the remaining bytes. Evidence:
`ev_5245a4e3`, `ev_8336c8bf`, `ev_4ab64139`, `ev_488199d2`,
`ev_3da8d211`, `ev_f89ee2a6`. This is static code evidence; the adapter
selection itself was not observed dynamically.

An independent in-memory probe downloaded the first two signed image URLs over
verified HTTPS. Both ciphertexts returned HTTP 200 and had no recognizable
JPEG/PNG/WebP header. Applying the static AES-GCM layout and authenticating the
tag yielded two decodable 800×600 JPEGs, matching the declared dimensions.
Neither ciphertext nor plaintext MD5 matched its corresponding metadata MD5;
its meaning remains unknown. No signed URL, image, key or chapter body was
persisted by the probe.

For catalog discovery, the comic network handler builds a
`GetDirectoryForItemIdRequest` with `bookType=1` and an unlock mode selected
from settings; `jp6.k` optionally merges cached fields using MD5 and passes the
request to `getDirectoryForItemIdRxJava`, associated with the `all_items`
trace path. Evidence: `ev_9914a3f0`, `ev_4942af02`, `ev_7445d10a`,
`ev_87b8674c`. This does not establish exact wire serialization or the
mode used by the observed device. Direct desktop `all_items` GETs with
`book_type=0`, `1`, and `110` plus `need_version=false` all returned
`code=101104`; the reason is unresolved. A desktop comic-detail GET returned
`code=0`, but its observed data had only `comic_data` and `rec_data`, so it
does not establish a complete detail contract.

The static request serializer also declares `filter_copyright_page` and
`ug_lock_mode`. A subsequent signed GET with `book_type=1`,
`need_version=false`, `filter_copyright_page=false`, and `ug_lock_mode=0`
still returned `101104`; it did not include `unlock_mode`. The actual wire
contract remained unresolved in that probe; the later cross-check below
identifies the APK's name for `101104`. Evidence: `ev_c83140d9`,
`ev_ad9b5289`.

The static comic handler then splits simple catalog item IDs into batches of
at most 100 and requests detailed records through
`getDirectoryForInfoRxJava`, associated with the `all_infos` trace path. Its
request model names `item_ids`, `directory_source`, `without_tone_infos`,
`with_chapter_abstract`, `with_virtual_directory`, and `ug_lock_mode`;
the latter four default to false, false, false and zero in the serialization
constructor. Evidence: `ev_c96fd82e`, `ev_f2726d5c`, `ev_e6055e09`.
This is static evidence, not a verified HTTP request; the actual enum wire
encoding and response remain unresolved.

The Flutter comic-reader project now has a separate experimental comic reader;
catalog and discovery integration remain unverified.

## Search and ranking follow-up (2026-12-04)

These are bounded observations for the same APK and one desktop identity.
No credentials, signatures or raw responses were retained. Desktop requests
used the existing signer, isolated temporary signer state and verified TLS.

### Search

- The existing desktop novel client uses
  `GET /reading/bookapi/search/search/v/` with `q`, `offset` and, on later
  pages, optionally `search_id`. REA confirms `SearchRequest` declares the
  corresponding three string fields and `SearchData` declares
  `searchResult`, `searchId` and `hasMore` (`ev_df0124ef`, `ev_f97bc423`).
  These model declarations alone do not prove a comic search contract.
- A desktop request with `q=妙手狂医&offset=0` returned HTTP 200 / `code=0`,
  two results, both with `genre_type="0"`; neither was the known comic
  `7012224788982664228`. `has_more=1` was observed, but further pages were
  not tested. This is **not** a successful comic search.
- In the emulator, entering `comic` in the main search showed tabs 综合、
  剧集、视频、讨论、小说、用户. Around the search, logs contained
  `/reading/bookapi/search/suggest/v` and `/reading/bookapi/search/tab/v`.
  This does not establish their HTTP method, request values or response.
  REA's RPC interface maps `getSearchTabRxJava` to `GetSearchPageRequest`
  and `GetSearchTabDataResponse`; request fields include `query`, `offset`,
  `count`, `tabType` and `searchId` (`ev_68f0c485`, `ev_22f187c4`).
  `SearchTabType` includes `Comic` and `DynamicComic`, but their integer
  values and whether either is enabled for this account are unknown
  (`ev_7606ef5b`, `ev_394e5601`: initializer disassembly unavailable).
- A desktop `GET /reading/bookapi/search/rank_list/v/` without business
  parameters returned HTTP 200 / `code=0` and one cell “番茄热搜榜” with
  50 search tags. It is a general search-trend list, **not** a verified
  comic leaderboard.

### Comic ranking

The emulator's 漫画 tab displayed 推荐榜 and 男生榜; “更多” opened a
ranking page with 推荐榜、男生榜、女生榜. Around that navigation, the log
contained `/reading/bookapi/bookmall/cell/change/v1/` and a public
`comic-rank-list/template.js` resource URL. The log does not expose a complete
request or response, so temporal association alone does not establish that
the logged request supplied the displayed rows.

The same public resource URL was fetched separately, over verified HTTPS.
Its SHA-256 is
`ce0b2451b8861983fd19cfad02eefa2cb34f4498678ba072f5990c6d1490f78b`.
It is a binary Lynx template with embedded JavaScript, not a plain JS file.
Byte-level inspection of the downloaded resource (not REA decompilation,
and not proof that its bytes match the device cache) found:

- The ranking code constructs `GET /reading/bookapi/bookmall/cell/change/v1/`,
  initially setting `limit=30`, `client_req_type=1`, `book_type=2`, and,
  when selected, `algo_type`. Its shared wrapper supplies `change_type=1`
  and `offset=0` defaults, merges page URL parameters, and asks the bridge
  for common parameters. Thus those five values are **not** the full request.
- Static constants label 159/160/161 as hot/male/female comic ranking
  algorithms. The observed page link contained `cell_id=7109734965792735240`,
  `algo_type=159` and `algo_type_ids=159,160,161`. These numbers are not
  interchangeable with Android `genre_type=110` or catalog `bookType=1`.
- The template reads `data.cell_view.book_data` and
  `rank_with_category_data.rank_algo_list`; the returned entries define
  `rank_algo` and `rank_name`. It also reads session and override parameters.
  Its UI uses a local page size of 20 over an initial 30-entry fetch; this
  does not establish server pagination semantics.
- REA independently identifies the related request model fields `algoType`,
  `cellId`, `bookType`, `changeType`, `clientReqType`, `offset`, `limit`
  (`ev_c73df85a`) and response model fields `cellView`, `hasMore`,
  `nextOffset` (`ev_df310fb2`). These model associations do not prove the
  exact template-to-RPC binding.

Desktop signed tests with the template's default five values, both without
`algo_type` and with `algo_type=160`, returned HTTP 200 / `code=100103`.
Adding the observed `cell_id` yielded HTTP 200 / `code=0` and 30 entries
with `has_more=true`, `next_offset=30` for both 159 and 160. A subsequent
161 request also included the observed `plan_id`, cell name and tab names;
it returned the same first entries, all 30 with `genre_type="0"`, while its
three returned tab labels were 159 推荐榜, 160 男生榜, 161 女生榜.
Those entries did not match the titles seen on the emulator's comic ranking
page. Therefore `code=0` is insufficient to claim comic ranking success;
the server-side cause and missing context are unresolved. No second page
was requested, and no global ranking or ranking metric is established.

### Ranking execution follow-up

Further byte-level inspection of the same separately downloaded template
shows that initialization reads `algo_type` from the page query, calls
`Ui(algo)` for the first list, and builds tab state from the response's
`rank_algo_list`. The request wrapper merges page parameters first and
explicit request parameters second, so the latter take precedence.

The template's `Ki` load branch calls `Ui` for a tab's first load; its
subsequent branch waits one second and updates local page state based on
the number of already fetched books and a page size of 20. This describes
that branch, not every possible network path or server pagination.

Runtime follow-up: after an initial Frida connection failure, a temporary
loopback-only service was started with user approval and REA attached to the
running app. Entering the ranking page produced URL-construction observations
with `book_type=2`, `client_req_type=1`, `change_type=1`, `offset=0`,
`limit=30`, and `algo_type=159` (`ev_9dc6e6f6`). Switching to the male and
female tabs produced corresponding observations for `algo_type=160` and
`161`. The URL also contained the page's cell, plan and tab parameters,
but their values were not recorded. Network interceptor and Cronet call
stacks were observed (`ev_ec825331`, `ev_a2920b88`). Common device/app
parameter names were present at a later interceptor; their values and headers
were not captured. The selected female ranking request reached
`CronetHttpURLConnection.getResponseCode` and returned HTTP 200
(`ev_a2920b88`).

The observation does not include the response's business code or book data;
the targeted `JSONObject` constructor hook emitted no matching response in
its observation window. URL constructions can repeat for one request and
must not be counted as separate requests. Thus neither the precise response
displayed by the UI nor the cause of the desktop/app mismatch is established.
The downloaded template's match to the device cache also remains unverified.
Frida was detached and the temporary service stopped and removed.
After cleanup, the launcher was foreground and the app process was no longer
observed; its exit time and cause were not established.

### Response-path and instrumentation follow-up

The emulator's retained crash buffer identifies the prior app process
(`4459`) with a `SIGSEGV` / null dereference in ART's `DeleteGlobalRef`;
the next frames are inside `frida-agent-64.so`. This links the observed
crash stack to Frida, but does not identify which script action caused it.

Static REA inspection found that `vl0.a.z` takes the Retrofit `Request`
and, for non-streamed responses, reads the response into bytes and returns a
`TypedByteArray` (`ev_7615c01f`, `ev_4c053bdd`). This is a candidate for a
path-scoped response summary, not proof that the ranking response uses this
branch at runtime.

A subsequent narrowly scoped hook failed to initialize with a Java bridge
null-pointer access violation (`ev_27926e57`); the app process then exited.
No response summary was captured. Further injection was stopped, the
temporary service was removed, and the app was relaunched successfully
(`ev_7c94092b`). Its process and main activity were subsequently observed
with adb. The simulator remains running with the existing proxy; the
previous IPv6-disable settings were already present.

### Ranking comparison and local paging (2026-12-05)

Three signed desktop GETs used the previously recorded cell and plan parameters
with verified TLS over IPv4. The `algo_type=159` and `algo_type=161` requests
each returned HTTP 200 / `code=0` and the **same 30 book IDs**, all with
`genre_type="0"`. A further `algo_type=159, offset=30` request returned those
same 30 IDs again, although it reported `next_offset=60` and `has_more=false`.
These observations apply only to this request context and identity; they do not
establish why the response differs from the app's comic page.

The separately downloaded Lynx template's `Ui`/`Hi` function requests the first
30 records for a selected algorithm. Its `Ki` load branch fetches when a tab
is first loaded but, on the subsequently observed branch, delays and advances
the local page using the already fetched array and a page size of 20; it does
not issue an offset request in that branch. The template reads `session_id` and
`override_params` during initialization, but this examination does not show
them being sent on this particular request path. Therefore neither the returned
`next_offset` nor the repeated desktop offset test establishes the app's server
pagination contract.

In the APK, `ComicRankListHolder.D4` supplies its adapter from the incoming
`BookListCellModel.bookList` (REA `ev_8849b088`), establishing a static
data-binding path for the homepage card, not the source HTTP response. The
exact current comic feed/cell context and the landing page response still need
runtime correlation; no app response body or account-specific request headers
were captured in this follow-up.

### App ranking comparison (2026-12-05)

The user opened the comic ranking page in the emulator. Its visible recommended
top three were `叛逆小厨娘`, `乒乓双子`, and `危险之恋` (REA screenshot
`ev_5e57716546610f6c30b4b3a6ff4091c4b1439eb471f3520fea31a65785bb23f7`).
After switching tabs, the male list began with `乒乓双子` and
`学弟总想要撩我`; the female list began with `叛逆小厨娘` and `危险之恋`
(`ev_54a19ffdafac9cfda2a4a1caf7ba4d69b6cf0a7e8f5fe2fdf38402806f3dd1e7`,
`ev_3e7e8f068f1858928a453ab2e43df8b975091f9ea3ea2f50c56d19106f95407c`).
These are observations of page labels and visible titles, not response bodies
or a classification of every item.

The non-injected process log showed the rank template URL with `cell_id`
`7109734965792735240`, `plan_id` `7301139578562281523`, `algo_type=159`
and an empty `tab_type`; it also contained the `cell/change/v1` path. The
endpoint log did **not** expose query values or responses, so the template URL
parameters must not be presented as a captured endpoint request.

Around the same time, a signed desktop request using that cell/plan and the
previously described parameters returned 30 entries with `genre_type=0`,
beginning with `我在精神病院学斩神`, `十日终焉`, and `我不是戏神`.
Adding the observed empty `tab_type` did not change those first three or the
genre counts. This narrow comparison does not establish equality of all 30
items or isolate the root cause. The actual endpoint parameters, headers,
response and possible identity/session or experiment differences remain
unverified; do not integrate this result as a comic ranking.

### User refresh observation (2026-12-05 16:56 +08:00)

During the user's refresh/navigation, a non-injected live logcat monitor
filtered to `/reading/` paths observed
`/reading/bookapi/bookmall/cell/change/v1/`. A subsequent screenshot showed
the `热门推荐` page with `古代言情` selected (REA
`ev_35f55b9f7e5e2eef7dfc5dcaf71eda01bb55b6059df107f8f4e87737ec931cd0`).
The monitor observed the path during the interaction, not the event that
initiated it, and did not capture the query, headers, or response. It therefore
cannot attribute the visible page's data to that request or exclude unlogged
endpoints. The monitor was stopped after the user confirmed the refresh.

### Hot recommendation category switch (2026-12-05 17:01 +08:00)

After the live monitor was ready, the user switched the `热门推荐` page to
`妖怪`. The monitor reported `/reading/bookapi/bookmall/cell/change/v1/`
during that interaction, without query parameters; it also reported the
unrelated-looking `/reading/media/play/strategy/` path. The screenshot confirms
the selected `妖怪` tab (`ev_45a22c4d68cf14b5d6608c84288719e733e98978053a66649d675f3751e6ee52`).
The association is temporal: no response or request body was observed, and
background activity or cached data cannot be excluded. These observations
strengthen the cell-change endpoint as a candidate, but do not establish which
call supplied the displayed comics or the category parameter.

### Hot-comic template and category request (2026-12-05)

Non-injected logs identify the `hot-comic/template.js` page resource. Its
separately downloaded public template has SHA-256
`145ba3119538966202b5cb9843d8e1d7136bfbf0ca38ecdaf09c8c6a2a357f94`;
matching it to the device's cached bytes remains unverified. Byte-level
inspection of that binary template's embedded JavaScript shows:

- The page calls `GET /reading/bookapi/bookmall/cell/change/v1/`. Its initial
  list call sets `bookType=2` and a limit of `24 - filter_ids.split(",").length`.
  The shared wrapper defaults to `change_type=1`, `offset=0`,
  `client_req_type=0`, and `book_type=2` for this call. It merges page URL
  parameters first, explicit request parameters second, and asks the bridge
  to add common parameters.
- When `filter_ids` is nonempty, initialization also requests
  `GET /reading/bookapi/multi-detail/v1/` with `book_id=filter_ids`,
  `from=1`, and `book_type=2`, then prepends the returned data to the
  cell-change book list.
- Before dispatch the wrapper prefixes relative paths with
  `https://reading.snssdk.com`, adds `X-Xs-From-Web: 1` by default, and
  selects between the `readingRequest` native bridge and `x.request` Lynx
  network/prefetch branch. The actual branch and bridge-added common
  parameters used by the emulator remain unverified.
- Selecting an uncached category calls the same wrapper with `category_id`,
  `bookType=2`, `limit=24`, `offset`, `filter_ids` and `session_id`, plus any
  response-provided `override_params`. The category list and list state come
  from the initial response; previously loaded category books can be reused.
- The template derives the displayed `categoryList` from the response's
  `genre_type_with_category_data.category_list`, falling back to
  `picture_data` entries (`category_id` or `sub_category_id` and `title`).
  Tapping a category reads its `category_id` and passes it to the category
  request. This is data-driven rather than evidence for a hard-coded
  妖怪-to-ID mapping in the examined template. A ZIP entry-name search found
  no path containing `hot-comic` in the APK; that search does not exclude
  packed or differently named resources.
- The observed page URL contained `cell_id=7028545632419708936`,
  `plan_id=7301139578562281523`, `category_id=1` and `tab_type=9`. It also
  contained six filter IDs; their values are intentionally not recorded here.
  The initial URL's category value is not proof of the later 妖怪 selection.

Separately, APK static analysis shows `ComicHotLabelHolder.E4` passes a
category model's `categoryId` and `genre` to `bookmall.b0.K`, which builds a
`GetBookMallCellChangeRequest` with cell, plan, tab, category, genre, offset,
limit, change scene and style fields (`ev_91da7f56`, `ev_a45ddd77`).
The request model's map uses wire-like names including `category_id`,
`genre`, `cell_id`, `plan_id`, `tab_type`, `change_type` and `limit`
(`ev_81d9f81f`). This is the native homepage-holder path; it is **not**
established as the implementation of the Lynx landing page.

Further APK static tracing identifies an upstream source for this native card:

- The bookstore-tab response handler parses the selected `BookstoreTabData`'s
  `cellData` into card models (`ev_b1a64f50`, `ev_10d562bf`). In two branches
  the card parser builds `ComicHotLabelModel` from `CellViewData.pictureData`
  (`ev_19de8ff7`). Its category conversion copies each `PictureData`'s title,
  category ID, genre and book list (`ev_9fa8e13f`). These are response-model
  fields, not evidence that the category IDs are hard-coded in the APK.
- The holder binds the first category's existing book list and marks it loaded;
  for an unloaded category, `E4` requests up to six items and caches the
  result (`ev_fa9ec041`, `ev_91da7f56`). This is native homepage behavior,
  not proof that the Lynx page uses the same cache.
- The card's URL is copied from `CellViewData.cellUrl` into the model
  (`ev_bf934a0c`). The base holder's navigation path reads that bound URL
  (`ev_505ab125`, `ev_01206791`); this does not establish how the server
  generated its query parameters or that the observed page always takes this
  path.
- In the native category request, the cell ID comes from the bound model;
  tab type and the value passed as `planId` come from the current bookstore
  context, with fallback to its tab data (`ev_7511c5de`, `ev_38ad44a3`,
  `ev_97d60d7d`, `ev_a45ddd77`). Do not assume one plan ID works for every
  tab.
- The bookstore-tab request builder includes tab, offset, session, client
  template, request type, style and other context fields. The dispatcher has
  RPC and protobuf branches, both yielding a bookstore-tab response
  (`ev_0f8e2e7b`, `ev_42c007f9`, `ev_92ec645d`, `ev_94a42d77`). The actual
  branch, wire endpoint, parameters and response for this emulator have not
  been captured.

Desktop signed GET probes using the observed cell/plan/tab context returned
HTTP 200 / `code=0` and a `热门推荐` cell. The initial response's `cell_view`
contained only category metadata in `picture_data`, including 妖怪, and no
nested `book_name`. A subsequent request using desktop response category ID
`784` for 妖怪 returned empty `book_data` and no `book_List` in those category
entries; other nested response fields were not exhaustively examined in that
request. The returned category set and order differed from the observed App
page. Thus `784` is a
desktop-response observation, not a confirmed App request value. These tests
did not reproduce every bridge/common/session or tracking parameter and do
not isolate the cause. The actual App request and response remain uncaptured;
do not treat the desktop result as a working comic discovery API.

Additional signed desktop probes sent the six observed `filter_ids` to the
multi-detail endpoint with the template's relevant page parameters; HTTP 200 /
`code=0` returned an empty data array. Another category-784 cell-change probe
added `X-Xs-From-Web: 1` before signing and still returned an empty book list.
These results do not prove the header or filter IDs are irrelevant under other
identities and contexts; the actual App requests and responses were not
captured.

#### Category IDs observed by the desktop probe

On 2026-12-05, a signed cell-change GET using the observed cell/plan/tab values
but an empty `filter_ids` returned the following `picture_data` labels. This
is the complete 12-item list for that response, **not** a confirmed list for
the App page:

| Label | `category_id` |
| --- | ---: |
| 玄幻 | 7 |
| 都市 | 1 |
| 恐怖 | 314 |
| 都市脑洞 | 262 |
| 悬疑灵异 | 751 |
| 游戏体育 | 746 |
| 古风 | 182 |
| 热血/冒险 | 779 |
| 校园 | 4 |
| 妖怪 | 784 |
| 职场 | 127 |
| 公主 | 83 |

The captured App screenshot instead visibly includes 都市、古代言情、妖怪、
萌宝 and 小说漫改, so the probe's set cannot be substituted for the App's
list. For comparison, a signed GET to the APK-declared candidate
`/reading/bookapi/bookmall/tab/v1/` with `tab_type=9` returned tabs 2, 5 and 6
and no matching comic card. This neither proves the endpoint is the App's
runtime branch nor reproduces the App's request context.

The separate `/reading/bookapi/category/list/v1/` GET returned 13 generic
categories; its ID 7 is 历史穿越, while the cell-change response's ID 7 is
玄幻. The same number therefore cannot be assumed to have the same meaning
across these response contexts. The actual App response and category IDs
remain unobserved.

A follow-up desktop-only probe varied `genre` (1, 2 and 3),
`client_req_type` (0 and 1), and `category_id` (1 and 784), one field at a
time. Each response returned the same 12 `picture_data` categories, an empty
`genre_type_with_category_data.category_list`, and an empty `book_data`.
These limited probes do not establish that those parameters are irrelevant in
the App's context, or identify why its displayed labels differ.

#### Separate category API cross-check (2026-12-05)

The APK's `GetNewCategoryFrontPageRequest` also declares `newCategoryTab`,
`subCategoryTab` and `newCategoryType` fields (`ev_97fc8837`). Android SDK
`dexdump` of the enum initializers in `classes18.dex`, together with the REA
constructor bodies (`ev_5cb005fe`, `ev_8b092d0d`), identifies
`NewCategoryTabType.Comic.value=5` and
`NewCategoryFilterTabType.Comic.value=6`. These are **tab/filter type values**,
not the page's category IDs. REA could not recover the initializer bodies
(`ev_3dd138b`, `ev_1757818e`); the numeric assignments are independently
observed in the DEX disassembly.

Desktop signed requests to `/reading/bookapi/new_category/front/v/` using
`new_category_tab=5`, `sub_category_tab=5`, `category_new_page_715=1` and
`need_hot=1`, both with and without `new_category_type=6`, and a separate
`sub_category_tab=8` variant, returned code 0 but `category_tab_data.cell_data`
was null. They did not recover an App category list.

The separate `/reading/bookapi/new_category/landing/v/` endpoint with
`genre_type=110` returned category metadata 都市 `1`, 古代言情 `5`, and 妖怪
`784` for the tested requests, but each returned zero books. With
`genre_type=0`, those same IDs returned matching metadata and novel results;
the 古代言情 rule also listed 公主 `83`, and the 都市 rule listed 都市脑洞
`262`. This is a useful cross-check of these labels in the landing API and
consistent with some cell-change observations. It **does not demonstrate**
that the App's hot-comic page used those IDs or that the genre-110 route works
for comic discovery. The App page's full list is still unobserved.

## Search, metadata and catalog cross-check (2026-12-05)

This follow-up used bounded signed desktop GETs and static APK inspection.
It did not change emulator settings, install certificates, inject code, or
register a device or key. Static evidence and desktop observations below do
not reproduce the App's complete runtime request context.

### Confirmed chapter metadata lookup

The previously unresolved chapter-info request now returns a usable record:

```text
GET /reading/bookapi/directory/all_infos/v/
item_ids=7012259784548155917
directory_source=0
with_chapter_abstract=false
with_virtual_directory=false
without_tone_infos=false
ug_lock_mode=0
```

In addition to signed common parameters, this request returned HTTP 200,
`code=0`, and a root `data` array of one record:

| Field | Observed value |
| --- | --- |
| `book_id` | `7012224788982664228` |
| `item_id` | `7012259784548155917` |
| `title` | 我不是故意看到的 |
| `order` | `1` |
| `genre` | `1` |

The response also contains version, content-MD5 and image-size fields. This
confirms lookup of an already-known chapter ID, not discovery of the complete
chapter list. The record's `genre=1` must not be equated with reader media
`genre_type=110` or bookstore request `book_type=2`.
The request model has no `book_id` or `book_type` field
(`ev_65f6058f`, parent `ev_dbbd32a2`). A repeat of the same request confirmed
the chapter title and parent book ID. No raw response or content was saved.

### Catalog error and a successful novel control

The DEX initializer for `com.dragon.read.rpc.model.BookApiERR` maps:

| Code | APK enum name |
| ---: | --- |
| 101104 | `BOOK_NOT_EXIST_ERROR` |
| 101109 | `BOOK_REMOVE` |

These are static enum assignments, not proof of the server's reason for this
particular comic. In particular, they do not prove global removal: the known
chapter metadata remains retrievable as described above.

Comic `all_items` variants with unlock modes 0, 1 and 2, the `v1` route,
and an explicit `directory_source=0&unlock_mode=1` still returned `101104`.
The request constructor defaults `needVersion=false`,
`filterCopyrightPage=false`, and `ugLockMode=0`; the earlier false values
were not an accidental inversion of those defaults. Nullable source, unlock
and cache-MD5 fields remain distinct from zero or invented MD5 values.

A control using the same signer and identity against `all_items/v/` with
novel `book_id=7297316760233970688`, `book_type=0`, and
`need_version=false` returned `code=0`: both `catalog_data` and
`item_data_list` had 870 records, while `item_list` was empty. Therefore this
is not a universal directory/signing outage, and a parser must not interpret
empty `item_list` alone as an empty catalog. The comic full-catalog failure
is not yet isolated to a specific parameter or server condition.

### Exact search routes and missing comic results

Direct parsing of the APK DEX method annotations establishes the following
`RpcOperation` declarations on `com.dragon.read.rpc.rpc.c$a`:

```text
getSearchRxJava:              $GET /reading/bookapi/search/page/v:version/
getSearchTabRxJava:           $GET /reading/bookapi/search/tab/v:version/
getComicDetailRxJava:         $GET /reading/bookapi/comic_tab/comic_detail/v:version/
getDirectoryForItemIdRxJava:  $GET /reading/bookapi/directory/all_items/v:version/
```

This direct DEX observation is not a new REA Evidence record; the extraction
script is retained in the session files as `read-comic-annotations.py`.
The annotation alone does not determine the runtime replacement of `:version`.

The DEX enum initializer identifies `SearchTabType.Comic.value=8` and
`DynamicComic.value=19`. The search request serializer names `query`,
`offset`, `tab_type`, `count`, `bookstore_tab` and other context fields.
REA additionally traces the native linear-result path: it sets the query,
tab type/name, `bookshelfSearchPlan=4`, bookstore context, correction state,
pagination/search state and client AB info before calling `c.l`
(`ev_ff6f04f6`, parent `ev_9e18f7eb`). Pagination tokens are copied from prior
state, not constants. `ml4.e0.a` adds recent-consumption context
(`ev_52cfcd18`, parent `ev_06437c3c`); `wg4.a.n1` can merge a column-layout
AB field (`ev_a5e814bf`, parent `ev_49a77fad`). These static assignments do
not establish their actual values for the running App.

Desktop `search/tab/v/` and `search/tab/v1/` requests with
`query=妙手狂医&tab_type=8` returned `code=0` but only two root-level
`search_tabs`, types 1 and 2, each with null `data`. There is no outer
`data` wrapper for that response. Adding `q`, `use_lynx`, bookstore tab 9,
tab name, or the native plan/half-screen fields did not produce comics.
The exact `search/page/v/` route with query, tab 8, bookstore tab 9 and
plan 4 returned two search cells, both containing `genre_type=0` novels,
not the requested comic. The old `search/search/v/` route likewise did not
become a comic search after adding tab 8 and genre 110.

### Details, recommendations and rankings remain incomplete

The dedicated comic-detail endpoint returned `code=0`, but its four-field
`comic_data` contained no target book ID or title. Its recommendation array,
despite being named `rec_comic_data`, contained sampled `genre_type=0`
novels. The generic detail endpoint for the comic with `book_type=2`
returned `101109`. Neither result establishes a usable full-detail response.

Adding `genre=110` to the observed recommendation cell/plan/tab context
still returned the 12 category labels without comic books. The observed rank
cell with algo 159 and genre 110 returned three rank-algorithm entries, but
empty category and sub-info lists and no comic books. Metadata labels,
success codes and comic-looking field names must not be treated as content
success.

**Current implementation boundary:** known chapter ID -> chapter metadata ->
previously verified chapter payload/image decoding is supported by individual
observations. Search -> comic work ID -> full detail/catalog -> every chapter,
and category/recommendation/ranking discovery, are still not established.
The repeated empty/novel fallback across these routes does not identify a
specific missing common parameter, feature assignment, identity difference or
server eligibility condition. A matching successful App request/response is
still needed to distinguish those possibilities without guessing.

### Live request-visibility test (2026-12-05, approximately 20:00)

A new read-only attempt found `emulator-5554` in ADB's `device` state
(`ev_63ab5248`). However, REA's window-focus read reached its 30-second
provider deadline with no output and reported termination by SIGTERM.
A separate bounded local `adb logcat -d -t 5000` attempt also produced no
result before its 12-second timeout; Python terminated and waited for its
owned ADB client. Device enumeration therefore did not establish usable
shell/log access. No fresh App request, response, cache or comic list was
obtained. The attempt changed no proxy, certificate, network configuration
or App state, and did not restart the emulator or ADB server.

At the user's request, a fresh check at approximately 20:19 produced the
same 12-second logcat timeout. New signed desktop requests still returned
`code=0` with 12 recommendation category entries but no comic works, and
three ranking-algorithm entries with empty category/sub-info lists and no
comic works. The known chapter-info control remained successful, returning
chapter `7012259784548155917`, parent book `7012224788982664228`, title
我不是故意看到的 and order 1. This recheck did not obtain a comic list or
isolate the missing App context; no device configuration was changed.

## Native request construction and SO follow-up (2026-12-05)

This follow-up used REA Android decompilation and JNI-table analysis, plus
focused local LLVM disassembly of extracted APK libraries. It did not operate
the emulator, change networking, install certificates, or execute native code.

### First-request and serializer findings

`CreateBookstoreTabRequestArgs` defaults to `ClientReqType.Open`, bottom
tab `BookStore`, and the non-PB RPC path (`ev_07732e6e`). Raw DEX enum
initialization confirms `Unknown=0`, `Refresh=1`, `LoadMore=2`, `Open=3`,
`Other=4`, and bottom-tab `BookStore=0`. These values are not interchangeable:
the earlier tab probe used request type 0, not the native initial-open value 3.
The task-parameter builder also explicitly accepts refresh types 1 through 4
(`ev_410796b5`). This is a demonstrated request difference, not a demonstrated
cause of empty comic results.

The established static path now extends through:

```
bookmall.b0.p -> rpc.rpc.c.d -> gg1.j.e/d -> gg1.d.invoke
    -> com.bytedance.rpc.c.j -> lg1.g.f
    -> com.bytedance.rpc.transport.ttnet.b.e -> RetrofitApi.get
```

RPC initialization is in `com.dragon.read.app.launch.task.g4.b`, not a
same-named class under `base.http`. It installs global header
`X-Xs-From-Web: 0` and TTNet transport (`ev_1d5fb2f0`).
`com.dragon.read.http.rpc.d.a` simply creates the TTNet client
(`ev_c18d990e`). `h4` only triggers one-time JSON pre-registration on this
send path (`ev_86725e72`); `e4.b` collects numeric community experiment
VIDs (`ev_0a8bccad`). The alternative `ph5.a.intercept` adds a
per-request `x-reading-request` value and verifies the returned response
signature when configured; it is not shown constructing comic category
parameters (`ev_bb2e910d`).

`com.bytedance.rpc.c.j` builds headers/query maps and resolves path
placeholders before transport (`ev_2d5dbdbe`, parent `ev_fb955076`).
For GET, `lg1.g.f` uses `SerializedName` field names, omits null fields,
joins list values with commas, and converts Wire enums to numeric values
through `getValue` (`ev_b685e159`, `ev_2b3f8d8d`). It is not encrypting a
hidden comic-list request body on this branch. Existing global/business
query maps can still contribute context (`ev_b66e37e0`).

For `v:version/`, the resolver removes `version` from the query map, then
tries public request fields; an absent value becomes the empty string,
and the final slash is trimmed. This establishes how `/v` can arise,
not that every runtime invocation has an absent version. The inspected
`BookstoreTabRequest` has `versionTag`, but no field named `version`, and
extends `Object`; the default RPC config query map starts empty.
An actual runtime common-parameter override has not been ruled out.

### Bounded desktop comparison

Five sequential signed GETs used the existing local identity and signer.
Only the selected path, request type, and native-header flag were changed;
no full App request was captured or reproduced.

| Path suffix | client_req_type | X-Xs-From-Web | Code | Unique book IDs across response | genre_type counts |
| --- | --- | --- | --- | --- | --- |
| `tab/v1/` | 0 | omitted | 0 | 56 | 0:55, 160:1 |
| `tab/v1/` | 3 | omitted | 0 | 64 | 0:63, 160:1 |
| `tab/v` | 3 | omitted | 0 | 64 | 0:63, 160:1 |
| `tab/v` | 3 | 0 | 0 | 64 | 0:63, 160:1 |
| `tab/v` | 4 | 0 | 0 | 66 | 0:65, 160:1 |

These are whole-response counts, not counts attributed to the requested
comic tab. No `genre_type=110` work appeared anywhere in these responses.
Recommendation content can vary between sequential calls; count changes do
not isolate a causal parameter effect. The observed corrections therefore
did not establish a working comic-list contract. Public-only results and
the reproducible probe are retained in the session files
`comic-native-open-results.json` and `probe-comic-native-open.py`.

### Native libraries and exact JNI addresses

REA inspected selected arm64 JNI candidates in `libcommon-logic.so`,
`libdragoncore.so` and `libdragon_crypt.so` (`ev_e1457e31`). The first
exposes file/path-size helpers; the second has advertising/VIP/visibility
candidates, without an established bookstore parameter call path in this
inspection. The crypt library exports `JNI_OnLoad`, but its static
registration candidates were not recovered. None of these bounded
observations proves that native comic-related logic is absent.

REA extracted only the selected `libsscronet.so` and
`libdragon_crypt.so` occurrences (`ev_646e3849`). Raw DEX calls resolve
the Cronet native owner to `J.N`; REA then linked these declarations to
static registration candidates in the exact arm64 `libsscronet.so`
(`ev_388cc5cf`, `ev_cfdafec6`):

| Java native method | Descriptor | Candidate code address |
| --- | --- | --- |
| `J.N.Mv2a151P` | `(JLjava/lang/Object;)V` | `0x2048a0` |
| `J.N.MhCyx70S` | `(JLjava/lang/Object;)V` | `0x2048dc` |
| `J.N.MjbEhTZs` | `(JLjava/lang/Object;)V` | `0x204a28` |

Local Xcode LLVM disassembly, not a REA decompiler result, confirms code
at those addresses. The first entry forwards through calls/branches to
`0x21eb5c` and `0x21c4b4`; the redirect entry loads a native object
pointer and branches to `0x21c988`. This small bridge inspection does not
recover their downstream semantics or identify a comic-specific field.
Nearest exported names printed by objdump are not reliable function names
for these stripped internal addresses. The complete RPC-to-Cronet adapter
chain has not yet been established.

The crypt library's `JNI_OnLoad` starts at `0x8f1c`; focused disassembly
shows indirect branch arithmetic, an initialization helper at `0x94b8`,
and a helper call at `0x90fc` with count 3. This suggests nontrivial
registration/initialization, but the registered class/method names and
their connection to comic discovery remain unresolved. It must not be
reported as a recovered comic-list algorithm.

**Historical tool boundary (superseded by the Ghidra follow-up below):**
at this stage the connected REA server reported no configured native
decompiler: Ghidra/Kuna/IDA are unconfigured and Hopper is missing.
REA's configured `objdump` symbol-disassembly call exited 1
(`ev_578372e5`); existing `xcrun llvm-objdump` successfully supplied the
focused assembly fallback. No software was installed and no shared REA
configuration was changed. Native pseudocode has not been obtained.
Assembly files are retained as `comic-crypt-jni-onload.asm` and
`comic-cronet-jni-bridges.asm`.

JNI declaration coverage remains partial (25 of 26 DEX entries).
Static table candidates do not prove runtime registration, invocation,
uniqueness, or completeness.

The full follow-up REA bundle is checkpointed as
`hongguo-comic-native-request-trace-evidence.json` in the session files.
Comic discovery and complete catalog retrieval remain unresolved.

## Ghidra and common-context follow-up (2026-12-05)

### Native decompiler is now working

The earlier native-engine blocker has been resolved. REA now uses the
existing Homebrew Ghidra 12.2 installation with the existing arm64 JDK
25.0.5. A smoke analysis actually produced `libdragon_crypt.so`
`JNI_OnLoad` pseudocode; it did not recover its obfuscated registration
targets. That smoke Evidence is saved in `ghidra-native-smoke-evidence.json`.
No new engine was installed.

The subsequent `libsscronet.so` analysis uses Ghidra image base `0x100000`.
The address-to-file-offset result confirms that Ghidra `0x3048a0`
corresponds to raw ELF/file offset `0x2048a0` (`ev_9ad2e9b9`).
Do not pass the earlier raw addresses directly as Ghidra procedure addresses.

REA decompiled the selected request-start bridge at Ghidra `0x3048a0`
(`ev_5839275e`). Its downstream `0x31c4b4` contains `"Start"` and
`components/cronet/cronet_url_request.cc` diagnostic strings and constructs
a scheduled task (`ev_f777c45e`). The other selected branch at `0x31eb5c`
contains `"CronetURLRequest::SetThrottleNetSpeed speed="` and
`"SetThrottleNetSpeed"` (`ev_94615c05`).

These are static observations of start/limit scheduling in the chosen
branches, not recovery of a comic-list algorithm or proof that the entire
library lacks business logic. The entry was decompiled on demand, and
inferred function boundaries/signatures and parameter counts remain
imperfect. The complete RPC-to-Cronet adapter chain remains unresolved.
The native session was closed after analysis.

### App-level interceptor registration and common parameters

The actual class is `com.bytedance.ttnet.utils.RetrofitUtils`.
`createRetrofit` installs default `ut1.a`, the global interceptor list,
and final `em0.b` (`ev_a9bafa24`). Its Java control-flow reconstruction
contains contradictory conditions; this result establishes referenced
components, not all precise branching conditions.

The app's `com.dragon.read.app.launch.task.h1.e` registers the interceptors
returned by `h1.c`, then configures `NetUtil.setExtraparams` with
`com.dragon.read.base.http.i` (`ev_7a502236`, `ev_7265600e`).
That callback delegates to `h1.a.a` (`ev_28787544`, `ev_b493df99`).
`ve3.a.putCommonParams`, installed as an API-process hook by TTNet
initialization, calls `NetUtil.putCommonParamsWithLevel(..., Level.L1)`
(`ev_56fac7f8`). The inspected legacy branch of that method merges
nonempty extra values without replacing existing keys
(`ev_edae1538`); a separate BD-tracker branch returns earlier.
Which branch and settings are active on the user's App are not observed.

The app callback includes `pv_player`, `player_so_load`,
`dragon_device_type`, `host_abi`, `compliance_status`, conditional
`gender`, `need_personal_recommend`, optional `active_schema_params`,
session counters and device/UI state. This is a demonstrated source of
context absent from the minimal desktop probe, not proof that every field
is mandatory for comics.

`h1.b` establishes the paired normal-mode states (`ev_d70ad5d7`):
recommendation enabled gives `compliance_status=0` and
`need_personal_recommend=1`; disabled gives `3` and `0`.
Basic/teen mode returns status `4`; it was not probed.

Selected registered interceptors were examined:

| Class/method | Static observation | Evidence |
| --- | --- | --- |
| `mh5.a.intercept` | Request frequency and server-ban handling | `ev_24881fc7` |
| `mh5.j.intercept` | Search-tab AB JSON, selected cold-start host rewrite, trace/region headers, bookmall callback | `ev_23709514` |
| `mh5.h.intercept` | Setting-driven query reporting/removal and ad-parameter branch; Java control flow has reconstruction artifacts | `ev_db9351cd` |
| `mh5.k.intercept` | Proceeds with the input request, then processes response/logging/metrics; no pre-send comic query addition in the inspected body | `ev_a5e25c96` |

`mh5.j` calls `NsBookmallApi.IMPL.dataService().r`.
`NsBookmallImpl.dataService` returns `k04.h` (`ev_d4e184d2`).
Its `r` implementation removes `app_launch_time=0` on selected
search/plan paths and, when its setting enables bookstore interception,
rewrites Base64-encoded `recommend_extra` to include recent dislike
information for `bookmall/tab` and `bookmall/cell/change`
(`ev_42c8ab2d`). The inspected method does not add a comic selector.
Its unrelated user-event/dislike handling does not establish a discovery
request. No runtime setting value or recent-dislike state was recovered.

`m5.run` could not be disassembled by the provider
(`ev_15445d2d`), so its registration logic remains unknown.
`qh5.d.run` registers the weak-network interceptor (`ev_15b2e8bc`);
that registration alone says nothing about its parameter behavior.

### Bounded recommendation-context comparison

Three signed GETs reused the existing local identity and signer with
`bookmall/tab/v`, `tab_type=9`, `offset=0`, `client_req_type=3`,
and `X-Xs-From-Web: 0`. Only the code-derived recommendation-state
pair was varied; no identity registration or device/network changes occurred.

| Context pair | Code | Unique books across response | genre_type counts | Visible cell names |
| --- | --- | --- | --- | --- |
| Both omitted | 0 | 55 | 0:54, 160:1 | Rankings / recommendations |
| status 0, recommendation 1 | 0 | 66 | 0:65, 160:1 | Rankings / recommendations |
| status 3, recommendation 0 | 0 | 16 | 0:16 | Reputation ranking |

No response contained a `genre_type=110` work. The disabled-state response
has a visibly different layout, consistent with the code-derived state
meaning. These are sequential, unreplicated requests: recommendation
randomness is not controlled, and neither count changes nor the layout
difference isolate the individual parameter's effect or prove the server's
decision rule. This is not a full reproduction of the App's runtime request.
No speculative session IDs, schema attribution, or device-state values were
fabricated to fill the remaining fields.

The probe and public-only results are saved as
`probe-comic-common-context.py` and `comic-common-context-results.json`.
The complete 88-record REA follow-up bundle is saved as
`comic-ghidra-common-context-evidence.json` (1,088,791 bytes) in the session
files; the in-memory investigation was then reset.

**Remaining gap:** neither these additional common parameters nor the
selected native branches establish a working comic discovery contract.
The per-device/remote settings, actual selected comic-tab context, remaining
interceptors, and full transport adapter path still require evidence.
Comic discovery and complete catalog tasks remain open; the known chapter
reading result is unchanged.

## Comic entry, parent homepage and startup context follow-up

The APK defines `BookstoreTabType.comic=9` and
`ClientTemplate.ComicFlow=4`. `ComicTabProvider.provideFragment` selects
`ComicTabFragment` for that server-provided template. The fragment's `Si`
method forwards tab type, client template and image-shrink data to the
bookmall request builder. These values belong to different enum domains
from search tab 8 and reading media `genre_type=110`.

The comic-presence dispatcher receives the homepage response's tab list:
`NewVideoMallFragment.n4.run -> eg5.a.c -> cc3.b.c -> qm4.a.a`.
It does not prove that the client independently inserts a comic tab.
`NewVideoMallFragment.getHostInfo` returns `BookStore`, not
`VideoSeriesFeedTab` (`ev_aa9d377e`). The parent homepage goes through
`b0.l -> b0.e -> b0.m`; a first cold-start request can replace Open (3)
with `ClientReqType.FirstOpen=7` (`ev_8e87d360`).
The optional first-request OkHttp branch still uses
`/reading/bookapi/bookmall/tab/v` (`ev_ee48adcc`), not a newly discovered
comic endpoint.

Two previously unresolved hooks were inspected. The first-cold-start
preload hook applies to `video_feed` (`ev_628d5003`); the short-video
hook additionally requires video-series bottom/landing tabs
(`ev_fcf9d7f3`). Their inspected conditions do not establish an extra
parameter required by this BookStore/comic request.

### Remote startup configuration

The `ShortSeriesDistributeApi` implementation resolves through
`ShowSeriesDistributeImpl` to `z85.n1`. Its `topTabExtra` getter reads
cached `VideoSeriesFeedTopTabData`, while the migration flag is initialized
for the process. Static initialization reads MMKV
`id_video_series_feed_top_tab`, including
`key_video_series_feed_top_tab_data` and `key_user_active_data`
(`ev_d3729016`). Splash processing supplies later configuration from
`GET /reading/bookapi/common_ab_result/v:version/`
(`ev_15c29499`, `ev_4f115c2f`).
This establishes a persisted startup dependency, not that the live App
uses the same configuration as the desktop identity. Decompiled migration
control flow contains inconsistencies; its exact switch conditions remain
unresolved.

The desktop `common_ab_result` response succeeded but its
`video_series_feed_top_tab_data` contained only `landing_tab_type` and
`migration_top_tab_enable`; it contained neither `top_tab_extra` nor
`tab_item`. The follow-up request used the returned migration flag.
The public-only saved summary records key presence, not the opaque full
configuration or the flag value.

### Bounded code-derived request comparisons

All rows below reused the existing identity and signer. They are separate,
unreplicated observations, not proof of an individual parameter's effect.
All succeeded with code 0, selected index 0 and tabs 2/5/6
(recommendation/audio/publication), with no tab 9 or `genre_type=110`.

| Request context | Unique works | genre_type counts |
| --- | --- | --- |
| comic tab, template 0 | 56 | 0:55, 160:1 |
| comic tab, template 4 | 65 | 0:64, 160:1 |
| parent tab -1, Open 3 | 56 | 0:55, 160:1 |
| parent tab -1, FirstOpen 7 | 64 | 0:63, 160:1 |
| comic tab 9, FirstOpen 7 | 65 | 0:64, 160:1 |
| comic tab, returned startup migration flag | 58 | 0:58 |

The first two responses reported template 0 on the returned tabs.
These probes do not reproduce the successful App request context.
They neither prove comic removal nor isolate risk control, account
eligibility or a server experiment as the cause.

Public-only results are in `comic-template-results.json`,
`comic-parent-open-results.json` and `comic-startup-context-results.json`.
The 218-record checkpoint is
`comic-entry-startup-context-evidence.json` in the session files.

### Additional request mutations and remaining boundaries

`NsBookmallDependImpl.insertLocalPrefToServer` conditionally inserts
`coldStartGd`, `coldStartIsDoubleGd` and serialized `coldStartAgePreference`
from `NsMineApi`, then marks that one-shot preference submission consumed
(`ev_a374720c`). This is observed local-preference logic, not evidence that
inventing any preference value enables comics.

`handleBookMallRequest -> NsUgApi.getUtilsService ->
UtilsServiceImpl.tryAppendGdLabel` appends `rl6.d2.f` to `gdLabel` only
once per process (`ev_ad434850`, `ev_b69403ed`).
Raw DEX field-reference candidates identified the helper owner; subsequent
REA inspection confirmed its class and initializer. The initializer sets
the label to the empty string and reads an import-old-user attribution flag
(`ev_957687dd`); inspected helper logic concerns old-user import
(`ev_34d3f94b`, `ev_77aa02f5`). The writer of any later nonempty label
and the live App's value are not yet established. No label was fabricated
or used for another request sweep.

The expanded 242-record checkpoint, including these hook inspections, is
`comic-entry-request-hooks-evidence.json` (4,101,162 bytes) in the session
files. It was saved before clearing the in-memory evidence ledger.

APK getters confirm aid 8662, app name `novelread`, version code 74332,
version `7.4.3.32` and host `reading.snssdk.com`; these are not merely
borrowed from the novel project. Channel and complete runtime common
parameters still need reconciliation. `b0.q` can emit tab versions
`double_col` or `three_col_new_container`, gated by
`isDefaultDoubleColUser` and `DoubleColSwitchButton.enable`
(`ev_2f43794d`, `ev_218f9733`). Their live gate values were not recovered;
neither version was blindly tested.

**Status:** comic discovery, search and full catalog remain unresolved.
Known-chapter reading remains an experimental success, not completion of
the comic module. Static request construction cannot by itself identify
the server's reason for returning a different tab list.

## Coverage and open questions

**Answered statically:** module interfaces and entry routes; comic detail
request/response model; cache-aware detail request flow; comic catalog model;
catalog-state handoff; local chapter payload decoding and image-page
construction, including the existing-file check and `file://` conversion.

**Unresolved:** working desktop catalog wire contract; metadata MD5 meaning;
image transport and key rotation across other chapters; bookstore feed/rank
behavior and device-specific feature flags. JADX's method display names may
include obfuscated aliases. APK signatures were not verified.

## REA Evidence

The same-session Evidence bundle is exported separately for future paging and
re-import. Inline IDs are shortened prefixes; the bundle preserves their full
IDs, APK digest, provider identity, coverage, limitations and unknowns.
