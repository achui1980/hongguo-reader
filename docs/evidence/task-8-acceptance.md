# Task 8 acceptance — 2026-11-07

Both approved books passed live Rust-worker/native ReaderApp acceptance after
fixing admission of the second book's encrypted HTML `text_type=2`. No plaintext,
chapter IDs, identity values, keys, signatures, bodies or screenshots are retained.

| Approved book ID | Detail / catalog | Chapter count | First selected index | First paragraphs | M0 paragraph match | Other readable indexes |
| --- | --- | --- | --- | --- | --- | --- |
| `7520196476979399705` | HTTP 2xx / business 0 | 1,435 | 0 | 123 | Exact full readable-text equality | 1, 0, 1434 |
| `7430102922739862553` | HTTP 2xx / business 0 | 684 | 0 | 133 | No independent baseline | 1, 0, 683 |

HTTP/business success is established by the actual ApiClient's strict success
gates; the exact HTTP status is not exposed by the worker, so no specific 200
claim is made for these runs. No raw transport dump was captured. Both catalogs fit one verified
response; future pagination is not inferred. Chapters used persisted exact-version
keys. **24 live GET dispatches**, including initial failing second-book acceptance,
three bounded metadata probes (one transport failure), both successful book runs
and a successful known-book restart. **Zero key POSTs, zero device POSTs**. Key
records were unchanged; no pending intent was created; identity bytes were equal
before/after every run.

## GUI evidence boundary

- The normal `src/main.rs` binary was built and launched with real external
  configuration; a four-second idle check found it alive. It was terminated by
  the launch check, not closed through an OS click.
- macOS `AXIsProcessTrusted()` and `CGPreflightPostEventAccess()` both returned
  false. No OS-level mouse/keyboard automation is claimed.
- External `task8-window` opens a real eframe native window and calls unchanged
  `ReaderApp::draw` with actual `WorkerHandle::start`. It injects pointer press /
  release and text/key/wheel events via eframe's `raw_input_hook`, targeting current
  rendered labels in memory. It does **not** call load/select/navigate methods to
  bypass the buttons. This is native GUI auto-harness acceptance, not manual
  normal-entrypoint interaction or a headless UI test.
- Input/load/catalog/next/previous buttons drove real freshly signed requests.
  Clicking disabled Previous at index 0 and Next at the last index left selection
  and loading unchanged. Catalog wheel scrolling exposed and clicked the last row.
  Body scroll and resize to 800×520 continued to render. Successful runs took
  about 11 seconds; recorded maximum draw times were 118–160 ms, including initial
  layout/font work. Frame counters are render callbacks, not a display FPS claim.
- The post-fix known-book run restarted the worker/signer on the identical saved
  state, fetched chapters again, and still matched the full M0 baseline.

## Visible safe failures

All five displayed a distinct fixed message and no readable/ciphertext body:

| Scenario | Source of failure / evidence |
| --- | --- |
| Invalid book input | Pointer/text interaction with actual ReaderApp validation; no HTTP |
| Unavailable sidecar | Actual worker with nonexistent external jar; child exits; signing error rendered; no HTTP |
| Network timeout | Synthetic typed timeout event through the public channel seam; message rendered. Actual deadline transport behavior is covered by automated loopback tests. |
| Business error | Synthetic typed business-code event; message rendered. Actual envelope rejection is covered by parsing/transport tests. |
| Corrupt key | Real KeyStore reads a mode-0600 synthetic corrupt record in a disposable external directory; its typed error is delivered through the UI seam. Real keys were not modified. |

The last three are visible native UI-state checks, **not live remote failure
experiments**. No uncertain registration was replayed.

## Checks and bounded conclusions

- Rust: 92 passed, 2 ignored; fmt and warning-denying Clippy passed.
- Java: clean package succeeded using existing external offline cache settings;
  7 tests passed. Plain Central build initially failed TLS, plain offline mode
  rejected cached artifacts' repository origin. No dependency downgrade used.
  **Build success is not warning-free:** the recorded run warned that Java
  source/target release 8 is obsolete, and Shade warned about overlapping
  `META-INF/MANIFEST.MF`, `META-INF/LICENSE[.txt]`, `META-INF/NOTICE[.txt]`, and
  multi-release `META-INF/versions/9/module-info.class`; it also warned that shading
  breaks module strong encapsulation. An offline clean package in the final fix
  wave reproduced these warnings and passed all seven Java tests.
  Inspection of `sidecar/pom.xml` confirms only dependency signature files
  (`META-INF/*.SF`, `*.RSA`, `*.DSA`) are excluded, and
  `ManifestResourceTransformer` sets `local.hongguo.SignerMain` as Main-Class.
  There is no license/notice/services merge transformer or module-descriptor
  handling. Other overlapping resources retain Shade's single-copy behavior;
  clean packaging avoids re-shading an old fat jar but does not resolve dependency
  resource overlaps. This acceptance does not establish complete notice/license
  aggregation or JPMS correctness. No warning suppression or POM change was made.
- Python: 18 tests passed.
- Two meaningful synthetic regressions reproduced parser/worker InvalidShape
  before the change, then passed while still enforcing CBC and HTML processing.
- Privacy review checked tracked/current/staged/history content against external
  private values without emitting matches; ignored runtime artifacts remain
  external. No raw body, screenshot or decrypted-text hash is committed.

This verifies both selected books and the documented macOS demo. It does not
establish arbitrary-book, new format, universal pagination, manual OS interaction,
registration expiry or cryptographic authenticity guarantees.
