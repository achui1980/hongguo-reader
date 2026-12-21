# 栖读 desktop reader

The default desktop release is the Tauri 2 reader in `desktop/`; it reuses the
existing library and runtime data. The previous Rust `eframe/egui` reader is
packaged as a rollback helper and can be launched from the Tauri executable
with `--legacy-egui`. Both interfaces run guest registration, online request
signing, catalog/search/ranking queries, and chapter decryption natively in
pure Rust without any Java, JRE, Maven, or Unidbg sidecar. HTTP, identity/key
storage and decoding run on a background worker. Chapters are displayed as
inert text, not an embedded browser.

**Native 栖读:** 都市 / 悬疑 / 古风世情 / 古代言情 / 玄幻 / 奇幻 / 仙侠 / 武侠 / 传统玄幻 / 奇幻仙侠 / 东方玄幻 / 异世大陆 / 西方奇幻 categories, completed-only and
popular-first filters, server-cursor “加载更多”, book descriptions/catalogs and
default **全部 + 热门优先** browsing. “全部” is a local, deduplicated interleaving
of connected categories, not a server-wide catalogue or global ranking. Popular
mode combines eleven verified categories; comprehensive mode combines all thirteen.
The two remaining categories are still individually accessible, but their hot
sort requests returned business code 101116 during verification. Each aggregate
batch retains individual server cursors and commits only after all requests succeed.
The desktop toolbar switches between **发现**, **收藏**, and **沉浸阅读**.
Returning to the bookstore keeps the loaded list and filters. Horizontal book cards and their details
show real covers, scores, category, serialization status and explicitly labelled
14-day reader counts when available. Heat is omitted. Covers load on an independent background thread,
with a bounded memory cache and placeholders on failure; no reading signatures or
device headers are sent to image hosts. The home bookshelf persists history,
favorites, chapter IDs and scroll positions in local `library.json`; continuing
reading reloads the catalog and matches the saved chapter ID. The reader's **Aa**
panel preserves font size, line spacing, text-column width, paragraph gap,
night mode, auto-next, and next-chapter preload across restarts. The floating
chapter directory opens on demand and closes on selection or Escape, without
changing the text column width. Changing font size, column width, line spacing
or window width reflows virtualized rows around the current UTF-8 text anchor;
the nearest containing line stays visible instead of retaining a stale pixel
offset. Saved cross-session positions now include a text byte anchor and line
fraction alongside the chapter/pixel fallback. Older records remain readable and
gain an anchor on the next reading session; no chapter text is stored in the library.
**⌘K** opens quick search for titles and authors in favorites and offers an online
search. Online search retains the latest 20 queries and appends
relevance-ranked pages. Mixed non-novel entries are filtered, repeated books are
deduplicated, and pagination stops when a page adds nothing or reaches its bound.
The bookshelf can be sorted by recent reading, title or author.
The **发现 → 热搜** page loads the service's **番茄热搜榜**, preserving
its returned order and heat labels. Selecting a keyword opens search with that
query; refresh and explicit retry are supported. This is a search-trend list
(including topics and non-novel subjects), not a global novel reading leaderboard.
The bookshelf supports favorites-only filtering, title/author lookup, confirmed
removal and clearing uncollected history. Details and reading return to their
source page while preserving its search or bookstore state. **检查更新** compares
catalog chapter IDs against the last locally observed catalog: the first check
establishes a baseline, later checks show newly discovered unread chapters, and
reading those chapters clears their indicators. Checks are manual and preserve
the saved reading position. The Book ID input is hidden from the interface.

**Offline cache:** Online book details, catalogs, and opened chapters are kept in
`reader-cache.sqlite` in the app data directory. Reopen a cached book from the shelf
to resume reading without a connection; uncached content still needs the network.
**检查更新** fetches a fresh catalog. The cache keeps up to 64 MiB of content and
evicts older entries first. Use **清除阅读缓存** on the shelf to clear it without
removing books, reading positions, bookmarks, or imported files.

**Local reading tools:** multiple text-anchor bookmarks per book, literal in-chapter
find, chapter progress, F11 focus mode and Escape to leave focus. The bookshelf's
**备份与恢复** panel exports/imports library metadata, positions, bookmarks and settings
using the entered file path. Imports require confirmation and validation. Each save
keeps up to five previous library files under `backups/`; these files can also be
restored through the panel. Backups contain neither chapter bodies nor local device/key state.

**Read aloud (macOS and Windows):** Open a chapter and click **听书**. The packaged
app includes the [Edge TTS](https://github.com/rany2/edge-tts) runtime; no separate
installation or terminal is needed. Playback starts at the current paragraph, supports
pause/resume and stop, and ends when changing chapters or leaving the reader.
Choose a Mandarin voice under **朗读声音**, such as **晓晓** (the default), **晓伊**,
or **云希**. The app remembers your choice. Changing it rereads the current short
passage in the new voice; paused playback stays paused. The reader highlights the
current passage and scrolls to keep it visible. Turn off **跟读滚动** to keep the
highlight without automatic scrolling.
Read aloud requires internet access and sends the text being read to Microsoft's
online synthesis service, including text from local books. Mobile playback is
not available yet.

**Chapter downloads:** Open **下载** in the reader. **下载正文** saves the current
online chapter for offline reading from **收藏**; clearing the regular cache keeps
it. **导出听书 MP3** uses the selected voice to synthesize the entire current
chapter, starting at its beginning. Choose a destination and track or cancel the
export without interrupting playback. MP3 export requires internet access.

**Whole-book downloads:** In the same menu, **下载整本正文** saves every chapter
in the current catalog for offline reading. **导出整本听书** creates a folder
with one numbered MP3 per chapter in the selected voice. Both show chapter
progress and keep completed chapters if cancelled or interrupted. To resume,
start the same download again; for audio, select the same voice and destination.

**Import books and sources:** In **收藏 → 导入书籍…**, choose a UTF-8 TXT, text EPUB,
or DRM-free UTF-8 MOBI file, or paste an HTTP(S) download link for a single book.
MOBI import supports classic MOBI with uncompressed or PalmDOC-compressed text.
Confirm the title to add
it to the shelf. Imported books are copied into the app's local library and remain
readable offline. Reimporting identical bytes keeps the existing title, position,
and bookmarks. JSON backups do not include imported book files; on another Mac,
reimport the original file to reconnect it to the restored progress.

In **收藏 → 书源管理…**, rename the built-in Hongguo source directly or load a JSON
configuration link, review the name, and save it. A supported configuration is
`{"version":1,"id":"hongguo","name":"红果","adapter":"hongguo"}`. This changes the
source display name while keeping the existing connection and reading records.

**Bottom loading:** bookstore/search lists offer automatic append and the reader
offers automatic next chapter, each with a persistent switch. A deliberate downward
wheel/trackpad gesture (or PageDown/End while hovering the content) is required.
Initial layout, restored positions and trackpad momentum alone do not trigger it.
Only one request is queued per content revision; loading, errors, last chapters and
exhausted lists suppress further automatic requests. Failed requests use explicit retry.
The live worker acceptance
passed two category pages → book detail/catalog → first-chapter decryption;
see [category contract](docs/evidence/category-pagination-contract.md).

**Verified 2026-11-07:** both approved books passed live native-window acceptance,
including first/next/previous/last chapters. The known first chapter exactly
matches all 123 M0 baseline paragraphs. The second book displays 133 first-chapter
paragraphs; it has no independent M0 paragraph baseline. This establishes the two
tested books, not universal compatibility. See [acceptance](docs/evidence/task-8-acceptance.md).

## Prerequisites and build

- Rust (Cargo edition 2024) for the core reader crate and `--legacy-egui`
  fallback binary.
- Node.js 22.12+, Python 3.12+, and the platform dependencies documented in the
  [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/) for the
  default Tauri desktop app (`uv` on macOS and Windows when packaging the
  bundled `edge-tts` read-aloud helper).
- No Java, JRE, Maven, Unidbg sidecar, Android emulator, or external APK /
  `libmetasec_ml.so` / license files are required.
- HTTPS access to `reading.snssdk.com` and the guest device-registration host
  `log.snssdk.com` for online browsing and chapter fetches. TLS verification
  stays enabled; an enterprise interception CA may be configured via
  `HG_CA_CERT`.

Build from the repository root (commands shown with the optional `rtk` wrapper):

```sh
rtk cargo build --locked --bin hongguo-reader-demo
npm --prefix desktop ci
npm --prefix desktop run build
```

## Runtime configuration

All online signing and device/key state management run in pure Rust inside the
application data directory. `HG_READER_DATA_DIR` is created privately by the
application; its path must not traverse symlinks. Startup opens the local
bookshelf without network traffic; entering **发现** initializes online requests
lazily. Local `runtime.json` configuration in the data directory is also
supported; see [runtime setup](docs/reader-runtime.md).

| Variable | Value |
| --- | --- |
| `HG_READER_DATA_DIR` | Private data root; default `$HOME/Library/Application Support/hongguo-reader-demo` |
| `HG_CA_CERT` | Optional additional trusted PEM CA file, at most 1 MiB (`HG_NOVEL_CA_CERT` is also accepted) |
| `QIDU_EDGE_TTS` | Optional path to a compatible `edge-tts` executable for unpackaged development runs |

```sh
# Run the default Tauri desktop app in development:
npm --prefix desktop run tauri dev
# Or run the standalone legacy egui binary:
rtk cargo run --locked --bin hongguo-reader-demo
```

## Read and recover

1. Open **我的书架**, **搜索**, or one of the verified bookstore categories;
   optionally select **只看完结 / 热门优先**, and
   open a book. Use the bookshelf's **继续阅读** to resume a saved position.
2. Click a catalog chapter. In the reader, **目录** opens the sidebar at the
   current chapter; picking a chapter closes it. **Previous** is disabled at
   the first chapter; **Next** is disabled at the last.
3. Fixed stage/error messages distinguish selection, signing, HTTP timeout,
   business code, corrupt storage and decoding failures. **Retry** repeats the
   failed read with fresh pure-Rust signing.

Device profile and registered key state persist under the selected data directory. Book metadata,
favorites, chapter IDs, scroll position and reader settings persist in `library.json`;
readable chapter text is never written into `library.json`. Use **继续阅读** after restarting.
Left/right arrow keys switch chapters when no text field owns keyboard input;
Escape closes an open catalog, exits focus mode, or returns to details.
Optional next-chapter preload uses a
single in-memory chapter cache and starts only when the worker is idle. An already
started preload request cannot be interrupted and may delay a later foreground
request until its configured deadline.

Missing keys or the strictly validated registration challenge can cause **one**
guarded key-registration attempt per worker lifetime. A successful registration
is persisted before a refreshed GET; versions must match. No expiry interval is
assumed. A durable pending-registration marker blocks replay after an uncertain
outcome. Stop the app and establish the remote outcome before operator recovery;
Retry never deletes that marker. There is no destructive reset UI. Do not delete
the identity directory to troubleshoot a network error.

## Tauri release packages

The platform scripts install the locked desktop dependencies, build the Tauri
reader, and bundle the legacy egui executable (`qidu-legacy`) as a rollback
helper. macOS and Windows also bundle the `edge-tts` read-aloud runtime.
Online signing and requests run in pure Rust, so each OS produces a single
self-contained package without any Java runtime or `signer/` sidecar. The macOS
app is ad-hoc signed, not notarized.

```sh
python3 tools/package_macos.py --release --bundles app
python tools/package_windows.py --release
python3 tools/package_linux.py
```

The macOS and Windows scripts require [`uv`](https://docs.astral.sh/uv/) on
`PATH` to stage the read-aloud helper, along with Rust, Node.js, and platform
build tools. On Linux, launch the installed 「栖读」 app from the desktop menu.
To roll back, start the packaged executable with `--legacy-egui` (for example,
`"栖读.app/Contents/MacOS/qidu" --legacy-egui` on macOS, or `qidu.exe --legacy-egui`
on Windows). The switch starts the bundled egui reader with the same data
directory; omit it for the default Tauri interface.

When running an unpackaged development binary, install `edge-tts` with
`pipx install edge-tts` or point `QIDU_EDGE_TTS` at a compatible helper.

## GitHub Actions packaging and releases

[Package Qidu](.github/workflows/package.yml) runs automatically on every push
to `main`, on `v*` version tags, and via manual **Actions → Package Qidu → Run
workflow** dispatches. Each run builds, tests, and uploads one self-contained
artifact per operating system (no Java or external sidecar needed):

| Platform | Archive | How to start |
| --- | --- | --- |
| Windows x64 | `qidu-windows-x64.zip` | Extract and run the included Tauri NSIS setup installer. |
| macOS Apple Silicon | `qidu-macos-arm64.zip` | Extract and open `栖读.app`. The app is ad-hoc signed, not notarized. |
| Linux x86_64 | `qidu-linux-x86_64.tar.gz` | Extract and install the included `.deb` package. Ubuntu 24.04 is the build baseline. |

### Opening the macOS app

After extracting `栖读.app` from `qidu-macos-arm64.zip`, note that the macOS
package is ad-hoc signed and has not been notarized by Apple. Depending
on how it was downloaded, macOS may block it on first launch. If you have
verified that the app came from a trusted source, try opening it once, then use
**System Settings → Privacy & Security → Open Anyway**. See [Apple's guidance on
opening apps safely](https://support.apple.com/en-us/102445).

If needed, you can instead remove the quarantine attribute from this app only.
For example, after moving it to Applications:

```sh
xattr -dr com.apple.quarantine "/Applications/栖读.app"
```

Removing quarantine bypasses an important security check; it does not notarize
the app or guarantee that it will open. Do this only for an app whose origin and
integrity you trust. Apps distributed with an Apple Developer ID signature and
Apple notarization avoid relying on this workaround.

### Publishing a release

Pushes to `main` and manual workflow runs upload the three Actions build
artifacts without creating a GitHub Release. To publish a GitHub Release, tag a
commit and push the `v*` tag (for example, `git tag v0.3.0 && git push origin v0.3.0`).
Once all three platform jobs succeed, the `release` job publishes
`qidu-windows-x64.zip`, `qidu-macos-arm64.zip`, and `qidu-linux-x86_64.tar.gz`
to GitHub Releases. User library state and local configuration are never
bundled into release archives.

For a local Linux release build on Ubuntu 24.04, install the Tauri WebKit,
AppIndicator, GTK and build dependencies documented by the
[Tauri prerequisites](https://v2.tauri.app/start/prerequisites/), then run
`python3 tools/package_linux.py`. The archive is written under `target/bundle`.

## Verification commands

```sh
rtk python3 -m unittest discover -s tools -p 'test_package*.py'
rtk cargo test --locked
rtk cargo test --manifest-path desktop/src-tauri/Cargo.toml --locked
rtk cargo fmt --check
rtk cargo clippy --all-targets -- -D warnings
```

See [runtime](docs/reader-runtime.md) and
[verified detail/catalog contract](docs/evidence/detail-catalog-contract.md)
for runtime configuration and protocol contract boundaries.

## Privacy and scope

Keep local device/key state, custom CA files, raw service responses and
readable chapters outside Git. The reader does not log or write plaintext
outside your local application cache. Do not enable raw request/protocol
tracing or capture real chapter screenshots for repository evidence. Acceptance
retains only safe metadata and no prose, credentials or security-header values.

Known limits: encrypted HTML text types 1 and 2 are verified; other formats fail
closed. Catalog admission rejects duplicate exact string `item_id` values and
explicit continuation fields by presence (including null/false/empty values):
`has_more`, `has_next`, `cursor`, `next_cursor`, `next_page`, `page_token`,
`next_page_token`, `continuation_token` at the response root or directly in catalog
`data`. Root-level detection applies to all shared reading-API success envelopes.
Absent metadata remains accepted, as in both proven live catalogs. This finite
rule does not recognize arbitrary aliases or nested pagination objects and cannot
prove server-side completeness; no count comparison, token semantics or follow-up
pagination requests are invented. See the [contract boundary](docs/evidence/detail-catalog-contract.md#pagination-and-errors).
CBC is unauthenticated; padding
success does not prove authenticity. Native resize/scroll checks show continued
rendering, not a frame-time SLA (first glyph/layout draws reached about 160 ms).
Shutdown may wait for an in-flight request deadline. Account login remains
outside this app's scope.
