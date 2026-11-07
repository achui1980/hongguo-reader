# Hongguo desktop reader demo

macOS-first Rust `eframe/egui` reader with a persistent local Java/Unidbg
MetaSec signer. Enter a book ID, load detail/catalog, select a chapter, and read
the decrypted text. HTTP, identity/key storage and decoding run on a background
worker. Chapters are displayed as inert text, not an embedded browser.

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
by the application; its path must not traverse symlinks. A launch alone is lazy
and makes no service requests.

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

### Verified local paths on the acceptance machine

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

1. Enter `7520196476979399705` or `7430102922739862553`; click **Load book**.
2. Click a catalog chapter. **Previous** is disabled at the first chapter;
   **Next** is disabled at the last. Scroll the catalog/body and resize the window.
3. Fixed stage/error messages distinguish selection, signing, HTTP timeout,
   business code, corrupt storage and decoding failures. **Retry** repeats the
   failed read with fresh signing; it restarts a failed signer when appropriate.

Identity and wrapped keys persist under the selected data directory; book,
selection and readable text are not persisted. Restart reloads the saved identity
and exact-version key, not the previous chapter. The worker controls DID/IID and
dedicated signer-state configuration; do not supply unrelated inherited identities.

Missing keys or the strictly validated registration challenge can cause **one**
guarded key-registration attempt per worker lifetime. A successful registration
is persisted before a refreshed GET; versions must match. No expiry interval is
assumed. Durable `registration-pending.json` blocks replay after an uncertain
outcome. Stop the app and establish the remote outcome before operator recovery;
Retry never deletes that marker. There is no destructive reset UI. Do not delete
the identity directory to troubleshoot a network error.

## Verification

```sh
rtk cargo test --all-targets
rtk cargo fmt --check
rtk cargo clippy --all-targets -- -D warnings
rtk mvn -f sidecar/pom.xml -B package
rtk proxy python3 -m unittest discover -s tools -p 'test_*.py'
```

Final offline fix-wave verification: 97 Rust tests passed, two explicitly ignored private/native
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
search, bookshelf, downloads, login and pure-Rust MetaSec are outside this demo.
