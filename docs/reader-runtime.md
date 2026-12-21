# Desktop reader runtime

Online guest registration, request signing, key registration, bookstore/search/ranking/catalog queries, and chapter decryption all run natively in pure Rust (`src/novel_protocol/`). No Java runtime, JRE, Maven build, Unidbg sidecar JAR, or external APK / native `.so` / license files are required.

Start the standalone Rust reader from the repository root:

```sh
rtk cargo run --locked --bin hongguo-reader-demo
```

Or launch the default Tauri desktop app during development:

```sh
npm --prefix desktop ci
npm --prefix desktop run tauri dev
```

Optional runtime variables:

| Variable | Contract |
| --- | --- |
| `HG_READER_DATA_DIR` | Absolute private application-data directory; default is `$HOME/Library/Application Support/hongguo-reader-demo`. |
| `HG_CA_CERT` | Optional absolute path to an additional trusted PEM CA bundle (maximum 1 MiB). TLS verification remains enabled. (`HG_NOVEL_CA_CERT` is also accepted by the protocol transport.) |
| `QIDU_EDGE_TTS` | Optional path to a compatible `edge-tts` executable when running an unpackaged build without `edge-tts` on `PATH`. |

For launches without a configured shell environment (including launching a packaged desktop app from Finder or Explorer), you may place a `runtime.json` object in the application-data directory (for example, `{"HG_CA_CERT":"/absolute/private/path/ca.pem"}`). Every configured value must be an absolute path; invalid JSON and files over 64 KiB are rejected. Environment variables override corresponding `runtime.json` entries. `HG_READER_DATA_DIR` selects the directory containing `runtime.json` and cannot be set inside it. Keep this directory and its files in private local storage.

Keep device identity, registered key state, and local library backups outside the repository. Initialization is lazy until the first online request: startup displays the local bookshelf without any network read. Entering **发现** (bookstore, hot trends, rankings, or online search), checking updates, or continuing an uncached online book initializes the pure-Rust client on demand using the persisted local profile (or performs one-time guest device registration on a fresh profile).

`library.json` stores book metadata, favorites, chapter IDs, scroll positions, bookmarks, and reader settings, with atomic replacement and a 4 MiB read/write limit. Corrupt files are preserved and reported rather than silently replaced. Chapter text is never written into `library.json`; cached and downloaded chapters live in `reader-cache.sqlite` under the same data directory. Continue-reading matches the saved chapter ID in the loaded catalog before restoring its text anchor or scroll offset.

Book and chapter requests execute serially on the background worker thread; generation-gated results prevent superseded selections from replacing current content. **Retry** reissues the failed read with fresh pure-Rust request signing. It does not clear durable uncertain-registration markers or repeat a key registration once blocked. A missing key is looked up using the exact chapter key version before a guarded registration attempt; a mismatched returned version fails closed before decryption.

Registration recovery remains operator-controlled: if a network failure leaves an uncertain registration marker in the local profile store, stop the app, inspect local state, and clear the pending marker only after establishing the remote outcome. There is no automatic pending-marker deletion or destructive identity-reset button.

Encrypted chapters require the verified format (`crypt_status=0`, `text_type=1/2`, `compress_status=0/1`, positive integer `key_version`). A live no-key response with `crypt_status=2`, `compress_status=0`, `text_type=1`, a bounded nonempty content marker, and no `key_version` is handled as a key-registration challenge rather than ciphertext: it permits one guarded key registration followed by a fresh chapter GET whose `key_version` must match the newly registered key before decryption.

Reader text is rendered as inert paragraphs without executing chapter HTML or loading embedded chapter URLs. Closing the window flushes pending library state and joins background workers cleanly.
