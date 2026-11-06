# 红果小说 Rust 桌面 Demo 实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build a macOS-first Rust desktop Demo that loads a book by ID, displays its catalog, fetches and decrypts chapters, and renders readable text.

**Architecture:** Rust `eframe/egui` owns the UI, API client, device identity persistence, key registration, decryption, and reader state. A persistent local Java/Unidbg sidecar owns MetaSec initialization and returns security headers for the exact URL/header set Rust will immediately send. First independently verify detail/catalog endpoints, then connect the verified contracts through the Rust flow and UI.

**Tech Stack:** Rust stable (host already has Rust 1.99), Cargo, eframe 0.37, reqwest 0.12.28 blocking client with rustls, serde/serde_json, AES-CBC/PKCS7, gzip, Java source compiled with `--release 8` on the installed JDK, Maven, Unidbg 0.9.9, ARM64 MetaSec APK assets supplied locally.

**Spec:** `docs/superpowers/specs/2026-11-06-hongguo-reader-demo-design.md`

## Global Constraints

- Project root: `/Users/portz/soft/hongguo-reader-demo`; do not modify `/Users/portz/soft/fish-speech`.
- Target macOS first; Windows is outside this Demo's acceptance scope.
- The Rust client must never log device tokens, registration keys, chapter keys, signed headers, or raw sensitive request/response bodies.
- Keep APK, MetaSec native libraries, license/config, registered identity, and keys out of version control; require local paths or user app-data storage.
- Sidecar stdout is reserved for newline-delimited JSON protocol messages; diagnostics go to stderr.
- Sign each exact URL/header set and send that request immediately; never reuse security headers across requests.
- Do not claim arbitrary-book support until a second book succeeds end-to-end.
- Do not auto-replay a completed key-registration POST unless server idempotency is established.

---

## File map

| File | Responsibility |
|---|---|
| `Cargo.toml` | Rust package and pinned direct dependencies/features. |
| `src/main.rs` | Start eframe, create background worker, wire UI shell. |
| `src/app.rs` | UI state, book ID input, book metadata/catalog, reader pane, navigation and visible status/errors. |
| `src/model.rs` | Typed book/catalog/chapter/key/API response models. |
| `src/api.rs` | Endpoint URL/query construction, signed HTTP dispatch, response business-code validation. |
| `src/signer.rs` | Spawn and manage persistent Java sidecar; JSON-lines request/response protocol. |
| `src/identity.rs` | Fresh device registration and macOS user-data identity/key persistence. |
| `src/crypto.rs` | Legacy key unwrap and chapter AES-CBC/PKCS7/GZIP/plain-text processing. |
| `src/worker.rs` | Background command queue/results so network calls do not block egui. |
| `sidecar/pom.xml` | Java sidecar build and Unidbg dependencies. |
| `sidecar/src/main/java/.../SignerMain.java` | JSON-lines signer process; initialize MetaSec once and sign exact requests. |
| `tests/fixtures/*.json` | Sanitized API fixtures with IDs/tokens/content removed or replaced. |
| `tests/api_parsing.rs` | Response parser and business-error tests. |
| `tests/crypto.rs` | Key unwrap, chapter decrypt, compression, and failure tests. |
| `tests/signer_protocol.rs` | Sidecar protocol parsing and lifecycle tests using a fake child process. |
| `README.md` | Prerequisites, local APK/license setup, build/run commands, limitations. |

---

### Task 1: Verify real detail and catalog API contracts

**Files:**
- Create: `docs/evidence/detail-catalog-contract.md`
- Create: `tools/probe_detail_catalog.py`
- Inputs (local only; never commit): existing M0 APK/native assets/license and the fresh desktop identity kept under the investigation directory. For this probe, call the already-verified one-shot `m0/DesktopProbe.java` signer for each exact URL; the persistent sidecar is built in Task 3.

**Interfaces:**
- Produces a written sanitized contract for each endpoint: method, path, required query/body fields, business-code field, book metadata fields, chapter row fields, pagination behavior, and observed error shape.
- Probe reads API credentials/identity from local user-data files or env vars and only prints non-sensitive JSON paths/status/counts; suppresses request bodies, tokens, signatures, and encrypted chapter data.

- [ ] **Step 1: Write a failing contract validator test** in `tools/test_detail_catalog_contract.py` using synthetic detail and catalog JSON. The test calls `validate_envelope(value)` and asserts it returns `data` for `code == 0`, raises `ProbeError("business", ...)` for nonzero code, and raises `ProbeError("shape", ...)` when `code` or `data` is missing.
- [ ] **Step 2: Run the validator test and confirm it fails** because the validator does not yet exist.

Run: `python3 -m unittest tools.test_detail_catalog_contract -v`
Expected: FAIL with missing contract validator module/function.

- [ ] **Step 3: Implement `ProbeError` and `validate_envelope(value)`** in `tools/probe_detail_catalog.py`. `validate_envelope` accepts only a JSON object with integer `code` and a `data` member; it returns `data` only for code zero and otherwise raises a business error containing the numeric code but not the raw response body.
- [ ] **Step 4: Run the validator tests** and confirm valid fixtures pass and business errors/missing fields fail distinctly.

Run: `python3 -m unittest tools.test_detail_catalog_contract -v`
Expected: PASS.

- [ ] **Step 5: Probe the known book and a second book through the signed host path.** Use the exact service paths discovered in the APK and the M0 one-shot signer; make no assumptions about query keys until confirmed by the captured request model. For each response, save only HTTP status, business code, parsed title/author, chapter count, first/last item IDs, and pagination-token presence. Do not write raw response bodies.

Run: `python3 tools/probe_detail_catalog.py --book-id 7520196476979399705`
Expected: successful detail and catalog business responses, nonempty title, and at least one chapter row; the probe reports no secrets/body.

- [ ] **Step 6: Add the sanitized observed contract and verification notes** to `docs/evidence/detail-catalog-contract.md`; list any endpoint or field that remains unknown rather than inventing a fallback.

**Gate:** Do not proceed to wire guessed detail/catalog fields into the app. If either endpoint cannot be verified independently, stop and report the exact missing evidence.

### Task 2: Scaffold Rust application and typed response models

**Files:**
- Create: `Cargo.toml`, `src/main.rs`, `src/model.rs`, `tests/api_parsing.rs`, `tests/fixtures/detail.json`, `tests/fixtures/catalog.json`.

**Interfaces:**
- `ApiEnvelope<T> { code: i64, message: String, data: T }` (adjust only if Task 1 observed a different envelope).
- `Book { book_id: String, title: String, author: String }`.
- `ChapterItem { item_id: String, title: String, chapter_index: u32 }`.
- `BookDetail` and `CatalogPage` model only fields observed in Task 1; optional fields use `Option<T>`.

- [ ] **Step 1: Create the minimal `Cargo.toml` and failing parser test scaffold** for sanitized observed detail/catalog fixtures. Assert book ID/title/author and ordered chapter IDs/titles; do not include real chapter prose, real keys, identity values, or signed headers in fixtures.
- [ ] **Step 2: Run tests to confirm they fail** before models/parsers exist.

Run: `cargo test --test api_parsing`
Expected: FAIL due to missing modules/types.

- [ ] **Step 3: Add the minimal binary and dependencies** with eframe 0.37 and serde/serde_json; define typed models matching only the observed contract.
- [ ] **Step 4: Implement response parsing and business-code errors** in `src/model.rs` (or a small parser module if parsing would otherwise make `model.rs` multi-purpose).
- [ ] **Step 5: Run parser tests and formatting/lint checks.**

Run: `cargo test --test api_parsing && cargo fmt --check && cargo clippy --all-targets -- -D warnings`
Expected: all tests pass, formatter clean, clippy has no warnings.

### Task 3: Build the persistent MetaSec signer sidecar

**Files:**
- Create: `sidecar/pom.xml`, `sidecar/src/main/java/local/hongguo/SignerMain.java`, `src/signer.rs`, `tests/signer_protocol.rs`.
- Read-only reference: `/var/folders/ty/lylqjp495yz68yv3l69vn5n00000gn/T/opencode/hongguo-novel/m0/DesktopProbe.java` and `m0/README.md`.

**Interfaces:**
- JSON-lines request: `{"id":"<opaque request id>","url":"<exact URL>","headers":{"Header":"value"}}`.
- JSON-lines success: `{"id":"<same id>","headers":{"X-Gorgon":"…","X-Argus":"…"}}` (return all MetaSec headers produced by the library; names/values never logged).
- JSON-lines error: `{"id":"<same id>","error":{"kind":"init|sign|protocol","message":"sanitized diagnostic"}}`.
- Rust API: `Signer::start(config: SignerConfig) -> Result<Signer>` and `Signer::sign(&mut self, url: &str, headers: &HeaderMap) -> Result<HeaderMap>`.

- [ ] **Step 1: Add fake-sidecar protocol tests** for success, mismatched request ID, malformed JSON, EOF, and a structured error; ensure test logs contain no header values.
- [ ] **Step 2: Run tests and confirm failure** before `Signer` exists.

Run: `cargo test --test signer_protocol`
Expected: FAIL with missing signer implementation.

- [ ] **Step 3: Implement Rust JSON-lines child-process management** using piped stdin/stdout, stderr capture, request IDs, bounded response-line size, timeout, and child termination on app shutdown.
- [ ] **Step 4: Implement Java sidecar initialization** from explicit environment/config paths to the locally supplied APK/ARM64 libraries/license; adapt only the M0-verified JNI callbacks and fail startup on any unknown callback or false init result.
- [ ] **Step 5: Implement one sign request per line** and return only the native-produced header map; reserve stdout exclusively for protocol JSON and send diagnostics to stderr.
- [ ] **Step 6: Run fake-sidecar tests, build the sidecar, and manually sign one sanitized test URL.**

Run: `cargo test --test signer_protocol && mvn -f sidecar/pom.xml -B package`
Expected: protocol tests pass and Maven builds the sidecar. Manual signer check reports header names/count only.

### Task 4: Implement the signed HTTP client and response handling

**Files:**
- Create: `src/api.rs`, `tests/api_parsing.rs` (extend with request-construction tests).
- Modify: `src/signer.rs`, `src/model.rs`.

**Interfaces:**
- `ApiClient::get_json<T: DeserializeOwned>(&mut self, url: Url, headers: HeaderMap) -> Result<T, ApiError>`.
- `ApiClient::post_json<T: DeserializeOwned, B: Serialize>(&mut self, url: Url, headers: HeaderMap, body: &B) -> Result<T, ApiError>`.
- Endpoint builders expose only observed and Task-1-verified contracts: `book_detail_url(book_id)`, `catalog_url(book_id, pagination)`, `key_register_url()`, and `chapter_url(book_id, item_id, key_register_ts)`.

- [ ] **Step 1: Add request-builder tests** asserting exact methods, paths, query names, JSON body shape and deterministic common parameters. Detail/catalog expectations must come from Task 1 evidence.
- [ ] **Step 2: Run request-builder tests to confirm failure** before the client exists.

Run: `cargo test --test api_parsing`
Expected: new request-construction tests fail.

- [ ] **Step 3: Implement endpoint builders** from the observed detail/catalog contract and M0-verified registration/chapter request models; tests must assert exact serialized URLs and bodies.
- [ ] **Step 4: Implement sign-then-send transport**: build the complete URL and headers, call `Signer::sign`, merge returned security headers, then immediately send with reqwest. Do not change signed inputs after the signer returns.
- [ ] **Step 5: Add bounded connect/request timeouts and response size limits;** reject non-2xx, nonzero business code, and malformed JSON as distinct `ApiError` variants without attaching raw body or sensitive headers to Display/log output.
- [ ] **Step 6: Run request-builder tests and probe both books** through the Rust transport; compare parsed fields to the Task 1 contract.

Run: `cargo test --test api_parsing && cargo clippy --all-targets -- -D warnings`
Expected: tests pass; both independently verified books produce valid detail/catalog models or a precise unsupported/API error.

### Task 5: Implement identity, registration, and secure local persistence

**Files:**
- Create: `src/identity.rs`, `tests/identity.rs`.
- Modify: `src/api.rs`, `src/model.rs`.

**Interfaces:**
- `IdentityStore::load_or_register(client: &mut ApiClient) -> Result<DeviceIdentity, IdentityError>`.
- `DeviceIdentity { device_id: String, install_id: String, client_id: String, open_id: String, registered_at: i64 }` (retain only fields needed by observed request flow; omit absent fields rather than fabricate them).
- `KeyStore::load(key_version: i64) -> Result<Option<RegisteredKey>, StoreError>` and `KeyStore::save(key: &RegisteredKey) -> Result<(), StoreError>`; `RegisteredKey` has the observed legacy key, version, and optional key timestamp fields.
- Data directory: macOS user application-support directory for `hongguo-reader-demo`; create with owner-only permissions where supported.

- [ ] **Step 1: Write tests** for identity JSON round-trip, missing/corrupt file behavior, versioned key lookup, and redaction (Debug formatting must not expose key/token values).
- [ ] **Step 2: Run tests and confirm failure** before store implementation.

Run: `cargo test --test identity`
Expected: FAIL because persistence APIs are absent.

- [ ] **Step 3: Implement identity and key stores** with atomic temp-file write + rename, strict JSON parsing, and owner-only permissions; do not check generated state into the project.
- [ ] **Step 4: Implement fresh `device_register` request generation** using M0-observed fields and the signer; validate positive DID/IID from the server response before persisting.
- [ ] **Step 5: Implement key registration and key-version persistence** with the observed AES-wrapped identity body. Never log the body or returned key.
- [ ] **Step 6: Run store tests and a fresh registration integration**; verify saved fields exist without printing token/key values.

Run: `cargo test --test identity && cargo fmt --check`
Expected: all tests pass; integration receives a successful registration business code and saved identity/key files have owner-only permissions.

### Task 6: Implement chapter key unwrap and body decryption

**Files:**
- Create: `src/crypto.rs`, `tests/crypto.rs`, sanitized encrypted fixtures generated from locally captured responses.
- Modify: `src/identity.rs`, `src/api.rs`.

**Interfaces:**
- `unwrap_legacy_key(register_response: &RegisterKeyResponse) -> Result<ChapterKey>`.
- `decrypt_chapter(content_b64: &str, key: &ChapterKey, compressed: bool) -> Result<String>`.
- Java-branch algorithm: strict Base64 decode → first 16 bytes IV → AES-CBC/PKCS7 decrypt with key bytes parsed from hex pairs → GZIP only when response compression flag requires it → UTF-8.
- Reject malformed Base64, short/non-block-aligned ciphertext, invalid PKCS7, invalid GZIP, and invalid UTF-8 distinctly.

- [ ] **Step 1: Add tests** for a synthetic key/body fixture and negative cases (bad Base64, wrong key, invalid padding, invalid GZIP, invalid UTF-8). Generate ciphertext from a test-only key; do not check copyrighted chapter prose or live key material into the repository. The real M0 plaintext baseline stays outside the project and may be compared locally by paragraph hash/count only.
- [ ] **Step 2: Run tests to confirm failure** before crypto module exists.

Run: `cargo test --test crypto`
Expected: FAIL due to missing crypto functions.

- [ ] **Step 3: Implement legacy key unwrap** using AES-CBC/PKCS7 with the verified fixed wrapper key and response shape.
- [ ] **Step 4: Implement chapter body decrypt/decompress/UTF-8 conversion** using explicit compression metadata.
- [ ] **Step 5: Run crypto tests and compare an integration chapter's 123 paragraph texts** against the sanitized known M0 baseline; do not compare server `content_md5` to plaintext MD5 because its semantics are unknown.

Run: `cargo test --test crypto`
Expected: tests pass; known sample paragraphs match baseline exactly.

### Task 7: Connect background worker and desktop reader UI

**Files:**
- Create: `src/app.rs`, `src/worker.rs`.
- Modify: `src/main.rs`, `src/api.rs`, `src/model.rs`.

**Interfaces:**
- Worker command enum: `LoadBook { book_id }`, `LoadChapter { book_id, item_id }`, `LoadAdjacentChapter { direction }`, `Retry`.
- Worker event enum: `BookLoaded { book, chapters }`, `ChapterLoaded { chapter, plaintext }`, `Progress { stage }`, `Failed { stage, message }`.
- `ReaderApp` owns `book_id_input`, optional `Book`, ordered `Vec<ChapterItem>`, selected item index, current plaintext, loading state, and sanitized user-facing error.
- UI buttons only enqueue worker commands; HTTP/signature/decryption never runs on the egui UI thread.

- [ ] **Step 1: Add UI-state tests** for loading/error/selection transitions using a fake worker channel; assert a stale result for an old book ID cannot replace the newly selected book.
- [ ] **Step 2: Run tests and confirm failure** before app/worker modules exist.

Run: `cargo test --lib`
Expected: UI-state tests fail because state transitions are absent.

- [ ] **Step 3: Implement worker command/event channels** and serialize book/chapter requests through one worker so identity/key updates cannot race.
- [ ] **Step 4: Implement the eframe window** with book ID field/load button, title/author labels, chapter list, reader pane, previous/next buttons, progress and retryable error display.
- [ ] **Step 5: Add explicit chapter navigation boundaries**; disable previous/next when no adjacent chapter exists and preserve the selected book when a chapter fails.
- [ ] **Step 6: Run UI-state tests and manually verify the window** loads the known book and displays readable chapter text without freezing during network calls.

Run: `cargo test --lib && cargo run`
Expected: tests pass; window opens, book load and chapter load complete on worker thread.

### Task 8: End-to-end acceptance, privacy review, and user setup docs

**Files:**
- Modify: `README.md`, `docs/evidence/detail-catalog-contract.md`.
- Add sanitized acceptance results under `docs/evidence/` only; no raw sensitive responses.

**Interfaces:**
- README setup accepts local paths for APK, MetaSec libraries/license, Java runtime, and user data directory; it explains sidecar and network prerequisites.
- Acceptance record stores only book IDs chosen for testing, HTTP/business status, chapter count, selected chapter index, paragraph-match result, and non-sensitive output hashes.

- [ ] **Step 1: Run all automated tests and static checks.**

Run: `cargo test --all-targets && cargo fmt --check && cargo clippy --all-targets -- -D warnings && mvn -f sidecar/pom.xml -B package`
Expected: every command exits zero.

- [ ] **Step 2: Run known-book GUI acceptance** using book ID `7520196476979399705`; verify detail, catalog, first chapter display, and paragraph match against the M0 baseline.
- [ ] **Step 3: Run second-book GUI acceptance** with a different valid book ID; verify detail, catalog pagination if present, key registration, chapter fetch, decryption, and rendering. Record only sanitized fields.
- [ ] **Step 4: Exercise visible failures** with invalid book ID, sidecar unavailable, network timeout, business error, and corrupted local key file; confirm each shows a distinct safe message and no ciphertext appears as readable body.
- [ ] **Step 5: Review repository contents and logs** to ensure APK/native binaries/license, identity JSON, device token, keys, signed headers, raw response bodies, and plaintext are excluded; add ignore rules for local state/output if needed.
- [ ] **Step 6: Update README** with verified setup/run/test steps and state explicitly whether the second-book acceptance passed. Do not label arbitrary-book support complete if it failed.

---

## Self-review against the approved design

- Detail/catalog independent verification is Task 1 and a hard gate before using guessed response models.
- Rust request parsing, signed transport, identity/key persistence, decryption, worker/UI, errors, and privacy are covered by Tasks 2–8.
- Sidecar persistent JSON-lines protocol, lifecycle, unknown callback failures, and safe logging are covered by Task 3.
- Known-book and second-book end-to-end checks are required by Tasks 1, 5, and 8; second-book support is not assumed.
- No Windows, shelf, search/rank, downloads, or pure-Rust MetaSec rewrite is accidentally included.
- All sensitive APK/native/license/identity/key/raw-body artifacts remain outside version control.
