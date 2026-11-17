# Desktop reader runtime

Build the signer as described in `sidecar/README.md`, supply its external
`HG_SIGNER_APK`, `HG_SIGNER_LIBRARY`, `HG_SIGNER_S4_CONSTANT`,
`HG_SIGNER_PREFIX_CONSTANT`, and `HG_SIGNER_LICENSE` paths, then start:

```sh
rtk cargo run
```

Additional optional runtime variables:

| Variable | Contract |
| --- | --- |
| `HG_SIGNER_JAR` | Absolute path to the built sidecar jar; default is `sidecar/target/signer-sidecar-0.1.0.jar` relative to the launch directory. |
| `HG_READER_DATA_DIR` | Absolute private application-data directory; default is `$HOME/Library/Application Support/hongguo-reader-demo`. |
| `HG_WRAPPING_KEY_FILE` | Absolute path to an external file containing exactly 16 raw wrapping-key bytes. Required for key registration and chapter-key unwrap; no built-in secret. |
| `HG_CA_CERT` | Absolute path to an additional trusted PEM CA bundle (maximum 1 MiB). TLS verification remains enabled. |

For launches without a configured shell environment (including directly running
the built binary), save a `runtime.json` object in the application-data directory.
Its keys are the path variables above, plus `HG_SIGNER_APK`, `HG_SIGNER_LIBRARY`,
`HG_SIGNER_S4_CONSTANT`, `HG_SIGNER_PREFIX_CONSTANT`, and `HG_SIGNER_LICENSE`.
For example, `{"HG_SIGNER_JAR":"/absolute/private/path/signer-sidecar.jar"}`
selects a jar independently of the current working directory. Every configured
value must be an absolute path; unknown keys, invalid JSON, and files over 64 KiB
are rejected. Environment variables override the corresponding local paths.
`HG_READER_DATA_DIR` selects the directory containing this file and cannot be set
inside it. Keep this file and its referenced assets in private local storage.

Keep assets, identity, wrapped keys and the wrapping-key file outside the
repository. The worker overrides inherited DID/IID and signer state using the
saved identity, retains the exclusive signer-state lease for the child lifetime,
and restarts the child after first-run device registration. Initialization is
lazy until the first request. Startup displays the local bookshelf without a
network read. Entering the bookstore requests its initial category page using
the saved identity; search and continue-reading also initialize requests lazily.

`library.json` stores book metadata, favorites, chapter IDs, scroll positions and
reader settings, with atomic replacement and a 4 MiB read/write limit. Corrupt
files are preserved and reported rather than silently replaced. Chapter text is
never written into this file. Continue-reading matches the saved chapter ID in
the freshly loaded catalog before restoring its scroll offset.

Load a decimal book ID, then select a chapter. Previous/next respect catalog
boundaries. Book/chapter requests execute serially on the background thread;
generation-gated results prevent superseded selections from replacing content.
Retry reissues the failed read with fresh signing and restarts a failed signer.
It does not clear durable uncertain-registration markers or repeat a key
registration during the worker's lifetime. A missing key is looked up using the
exact chapter version before a single registration attempt. A different returned
version fails before decryption. The verified absent registration timestamp is
sent as `key_register_ts=0`.

Registration recovery is operator-controlled: stop the app, inspect successful
local state, and resolve the appropriate `registration-pending.json` only after
establishing the remote outcome. There is no automatic pending-marker deletion
or destructive identity-reset button in this task.

Encrypted chapters require the verified format (`crypt_status=0`, `text_type=1/2`,
`compress_status=0/1`, positive integer `key_version`). A live no-key response
with `crypt_status=2`, `compress_status=0`, `text_type=1`, a bounded nonempty
content marker and no `key_version` is handled as a registration challenge,
never ciphertext. It permits one guarded key registration followed by a fresh
chapter GET. The refreshed version must match the newly registered version
before exact-version cache lookup and decryption; missing/mismatched versions
fail closed. No uncertain POST is replayed.

On 2026-11-07 the saved M0 identity returned that challenge with both the original
M0 signer/request and Rust requests. One successful key registration for the
existing identity restored `crypt_status=0` and a real key version. The Rust
worker and native window then fetched, decrypted and displayed all 123 known
chapter paragraphs. Task 8 also verified the second book's `text_type=2` as
AES-CBC encrypted HTML using its exact cached key version, without registration
or plaintext bypass. Both books passed first/adjacent/last chapter native GUI
auto-harness acceptance; see `docs/evidence/task-8-acceptance.md` for the explicit
normal-entrypoint, synthetic-failure and OS-permission evidence boundaries.

Catalog and reader rows are virtualized. Reader text is inert, manually broken
at Unicode scalar boundaries to conservatively fit full-width Chinese glyphs;
it does not execute HTML, load chapter URLs, or persist plaintext. Native system
font fallback is provided by eframe's existing default features. Closing the
window drains events and joins the worker to reap its signer; an in-flight call
may delay shutdown until its configured deadline.
