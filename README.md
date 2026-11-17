# Hongguo desktop reader demo

macOS-first Rust `eframe/egui` reader with a persistent local Java/Unidbg
MetaSec signer. Browse the native 栖读 bookstore or search for a title/author, load detail/catalog, select a chapter, and read
the decrypted text. HTTP, identity/key storage and decoding run on a background
worker. Chapters are displayed as inert text, not an embedded browser.

**Native 栖读:** 都市 / 悬疑 / 古风世情 / 古代言情 / 玄幻 / 奇幻 / 仙侠 / 武侠 / 传统玄幻 / 奇幻仙侠 / 东方玄幻 / 异世大陆 / 西方奇幻 categories, completed-only and
popular-first filters, server-cursor “加载更多”, book descriptions/catalogs and
default **全部 + 热门优先** browsing. “全部” is a local, deduplicated interleaving
of connected categories, not a server-wide catalogue or global ranking. Popular
mode combines eleven verified categories; comprehensive mode combines all thirteen.
The two remaining categories are still individually accessible, but their hot
sort requests returned business code 101116 during verification. Each aggregate
batch retains individual server cursors and commits only after all requests succeed.
The paper/forest-green reader includes font-size and night-mode controls. Returning
to the bookstore keeps the loaded list and filters. Book cards and their details
show real covers, scores, category, serialization status and explicitly labelled
14-day reader counts when available. Heat is omitted. Covers load on an independent background thread,
with a bounded memory cache and placeholders on failure; no reading signatures or
device headers are sent to image hosts. The home bookshelf persists history,
favorites, chapter IDs and scroll positions in local `library.json`; continuing
reading reloads the catalog and matches the saved chapter ID. Font size, night
mode, catalog visibility and next-chapter preload settings also survive restart.
The reader's **阅读排版** panel adds persistent line spacing, centered text-column
width and paragraph-gap controls. Changing font size, column width, line spacing
or window width reflows virtualized rows around the current UTF-8 text anchor;
the nearest containing line stays visible instead of retaining a stale pixel
offset. Saved cross-session positions now include a text byte anchor and line
fraction alongside the chapter/pixel fallback. Older records remain readable and
gain an anchor on the next reading session; no chapter text is stored in the library.
Search accepts book names or authors, retains the latest 20 queries, and appends
relevance-ranked pages. Mixed non-novel entries are filtered, repeated books are
deduplicated, and pagination stops when a page adds nothing or reaches its bound.
The bookshelf can be sorted by recent reading, title or author.
The top navigation's **热搜** page loads the service's **番茄热搜榜**, preserving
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

**Local reading tools:** multiple text-anchor bookmarks per book, literal in-chapter
find, chapter progress, F11 focus mode and Escape to leave focus. The bookshelf's
**备份与恢复** panel exports/imports library metadata, positions, bookmarks and settings
using the entered file path. Imports require confirmation and validation. Each save
keeps up to five previous library files under `backups/`; these files can also be
restored through the panel. Backups contain neither chapter bodies nor signer assets.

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

- macOS ARM64 and a working desktop session. Verified with Rust 1.99.1 and
  Corretto JDK 21.0.8. Cargo uses edition 2024; Java source targets release 8.
- Maven and a JDK (`java` on `PATH`; set `JAVA_HOME` and prepend
  `$JAVA_HOME/bin` to select a runtime). No Android emulator or adb is needed.
- Matching **Hongguo 7.4.3.32 ARM64** APK, `libmetasec_ml.so`, extracted
  `s4-constant.bin`, `signing-prefix.bin`, and license in an external directory.
  These private assets are not distributed by this repository.
- An externally supplied 16-byte **raw** wrapping-key file matching the key
  registration protocol. Hex text is not accepted.
- HTTPS access to `reading.snssdk.com` and the device-registration host
  `log.snssdk.com` for a genuinely new installation. Trust verification stays on;
  an enterprise interception CA may require `HG_CA_CERT`. Build downloads need
  access to Cargo/Maven repositories independently of runtime networking.

Run from the repository root (commands use the local RTK wrapper):

```sh
rtk mvn -f sidecar/pom.xml -B clean package
rtk cargo build --locked --bin hongguo-reader-demo
```

The runnable files are `target/debug/hongguo-reader-demo` and
`sidecar/target/signer-sidecar-0.1.0.jar`. The Java jar includes Unidbg runtime
dependencies, but no application APK, MetaSec library, license or user state.
Normal Maven packaging initially failed here because Central's TLS handshake
failed and cached artifacts had a different repository origin. The verified
local-cache build was:

```sh
rtk mvn -o -s /var/folders/ty/lylqjp495yz68yv3l69vn5n00000gn/T/opencode/hongguo-task3-maven-settings.xml -f sidecar/pom.xml -B clean package
```

That external settings file is environment-specific; it enables the repository
ID of this machine's already-cached dependencies. On other machines use normal
Maven settings with working trust/network access. Do not disable TLS validation.

## Runtime configuration

Export these variables in your shell or an external mode-0600 configuration file.
All asset/data paths should be absolute. `HG_READER_DATA_DIR` is created privately
by the application; its path must not traverse symlinks. Startup opens the local
bookshelf; entering the bookstore requests its initial page. Stable local `runtime.json` configuration is
also supported; see [runtime setup](docs/reader-runtime.md).

| Variable | Value |
| --- | --- |
| `HG_SIGNER_APK` | Path to the local matching APK |
| `HG_SIGNER_LIBRARY` | Path to matching ARM64 `libmetasec_ml.so` |
| `HG_SIGNER_S4_CONSTANT` | Path to extracted `s4-constant.bin` |
| `HG_SIGNER_PREFIX_CONSTANT` | Path to extracted `signing-prefix.bin` |
| `HG_SIGNER_LICENSE` | Path to the UTF-8 MetaSec license file |
| `HG_WRAPPING_KEY_FILE` | Path to exactly 16 raw wrapping-key bytes |
| `HG_SIGNER_JAR` | Built jar; default `sidecar/target/signer-sidecar-0.1.0.jar` relative to the launch directory |
| `HG_READER_DATA_DIR` | Private data root; default `$HOME/Library/Application Support/hongguo-reader-demo` |
| `HG_CA_CERT` | Optional additional trusted PEM CA file, at most 1 MiB |

```sh
# After exporting your external configuration, from the repository root:
rtk cargo run --locked --bin hongguo-reader-demo
# Or run the already-built binary:
rtk proxy ./target/debug/hongguo-reader-demo
```

### Historical 2026-11-07 acceptance paths

The temporary paths below are historical and are no longer the current local
setup. This machine now uses private assets and `runtime.json` under
`~/Library/Application Support/hongguo-reader-demo`; the rebuilt binary reads
that configuration directly.

The external asset root is
`/var/folders/ty/lylqjp495yz68yv3l69vn5n00000gn/T/opencode/hongguo-novel`:
library/constants live in its `m0/`, license is `metasec-license.txt`, additional
CA is `temporary-zscaler-root.pem`. APK:
`/Users/portz/Downloads/hongguo-7-4-3-32.apk`.

Acceptance reused the existing data root
`/var/folders/ty/lylqjp495yz68yv3l69vn5n00000gn/T/opencode/task7-window/private-data`.
Do not point this run at a fresh default directory: that would create an
unnecessary device registration. The external ready-to-run launcher is
`/var/folders/ty/lylqjp495yz68yv3l69vn5n00000gn/T/opencode/task8-window/launch.py`.
It supplies those paths and a protected external wrapping file, invokes the normal
desktop binary, and suppresses diagnostic streams. Run it with:

```sh
rtk proxy python3 /var/folders/ty/lylqjp495yz68yv3l69vn5n00000gn/T/opencode/task8-window/launch.py
```

These `/var/folders` resources are temporary local assets, not a portable bundle;
move/provision them privately and update configuration for long-term use.

## Read and recover

1. Open **我的书架**, **搜索**, or one of the five verified bookstore categories;
   optionally select **只看完结 / 热门优先**, and
   open a book. Use the bookshelf's **继续阅读** to resume a saved position.
2. Click a catalog chapter. **Previous** is disabled at the first chapter;
   **Next** is disabled at the last. Scroll the catalog/body and resize the window.
3. Fixed stage/error messages distinguish selection, signing, HTTP timeout,
   business code, corrupt storage and decoding failures. **Retry** repeats the
   failed read with fresh signing; it restarts a failed signer when appropriate.

Identity and wrapped keys persist under the selected data directory. Book metadata,
favorites, chapter IDs, scroll position and reader settings persist in `library.json`;
readable chapter text is never persisted. Use **继续阅读** after restarting.
Left/right arrow keys switch chapters when no text field owns keyboard input;
Escape returns from reading to details. Optional next-chapter preload uses a
single in-memory chapter cache and starts only when the worker is idle. An already
started preload request cannot be interrupted and may delay a later foreground
request until its configured deadline. The worker controls DID/IID and
dedicated signer-state configuration; do not supply unrelated inherited identities.

Missing keys or the strictly validated registration challenge can cause **one**
guarded key-registration attempt per worker lifetime. A successful registration
is persisted before a refreshed GET; versions must match. No expiry interval is
assumed. Durable `registration-pending.json` blocks replay after an uncertain
outcome. Stop the app and establish the remote outcome before operator recovery;
Retry never deletes that marker. There is no destructive reset UI. Do not delete
the identity directory to troubleshoot a network error.

## Local macOS app bundle

```sh
rtk proxy python3 tools/package_macos.py --release
rtk proxy open "target/bundle/栖读.app"
```

The command above creates the optimized 0.3.0 bundle with the original Qidu icon.
Omit `--release` for a faster development/debug build.
It is locally ad-hoc signed, not notarized for distribution. It continues to use
this Mac's Java runtime and private Application Support configuration/assets;
those assets are not copied into the bundle.

## Verification commands

```sh
rtk cargo test --all-targets
rtk cargo fmt --check
rtk cargo clippy --all-targets -- -D warnings
rtk mvn -f sidecar/pom.xml -B package
rtk proxy python3 -m unittest discover -s tools -p 'test_*.py'
```

Historical 2026-11-07 offline fix-wave verification: 97 Rust tests passed, two explicitly ignored private/native
tests; seven Java tests and 18 Python tests passed. Maven on this machine needs
the external cache settings shown above. The ignored tests are not included as
passed acceptance. [Signer protocol](sidecar/README.md),
[runtime](docs/reader-runtime.md), and
[verified detail/catalog contract](docs/evidence/detail-catalog-contract.md)
describe the interfaces and their limits.

## Privacy and scope

Keep APK/native/license assets, wrapping files, identity/key records, signed
headers, raw service responses and readable chapters outside Git. The reader
does not log or write plaintext. Do not enable raw request/protocol tracing or
capture real chapter screenshots for repository evidence. Acceptance retains
only safe metadata and no prose, credentials or security-header values.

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
Shutdown may wait for the configured 30-second request/signing deadline. Windows,
offline chapter downloads, account login and pure-Rust MetaSec remain outside this app's scope.
